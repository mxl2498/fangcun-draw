//! Plugin host API (E27): the checked read and mutation surface that one
//! plugin run sees on the host.
//!
//! A plugin is untrusted code. Every call here needs a valid manifest
//! identifier ([`plugin_manifest::valid_name`]) and a host-supplied
//! [`HostAuth`] built from the validated [`PluginManifest`], the user's
//! [`Grants`] and the capabilities granted for the run. Nothing in this
//! module can widen its own authorization: permissions are intersected
//! with the manifest's declarations, grants with the user's choices, and
//! capabilities with both. With no grant, every call is denied.
//!
//! The surface is deliberately small:
//! - read-only page and shape summaries ([`read_pages`], [`read_shapes`],
//!   [`read_shape`]) return plain bounded data, never `&mut Document` or a
//!   reference to a stored shape, never a file path or a secret;
//! - selection read and request ([`read_selection`],
//!   [`request_selection`]) go through `App::select` only after every id
//!   has been checked, so an invalid request leaves the selection intact;
//! - plan submission ([`submit_plan`]) takes the host-built
//!   [`SequencePreview`] and delegates to [`sequence::apply`], so the
//!   atomic batch (A09), duplicate-plan ledger (A10), target guard (A06)
//!   and one-step `App::undo` are never bypassed.
//!
//! The module is pure logic: no file system, no environment, no process,
//! no clock, no network and no threads, so it is safe for wasm32. The
//! caller is responsible for passing every call through
//! [`plugin_sandbox::Run::host_call`] first and for carrying out the
//! sandbox's recovery steps on failure.

use std::collections::BTreeSet;
use std::fmt;

use crate::app::App;
use crate::assistant::batch::{self, BatchError};
use crate::assistant::guard::layer_holding;
use crate::assistant::plugin_manifest::{valid_name, Permission, PluginManifest};
use crate::assistant::plugin_sandbox::Capability;
use crate::assistant::sequence::{self, SequencePreview};
use crate::assistant::tool_registry::{Grants, Tool};
use tracedraw_core::document::{spans_char_count, Document, Layer, Page, Shape, ShapeKind};
use tracedraw_core::geometry::Rect;
use tracedraw_core::{PageId, ShapeId};

/// Most pages a single [`read_pages`] call may return.
pub const MAX_PAGES: usize = 32;
/// Most shapes a single [`read_shapes`] call may return.
pub const MAX_SHAPES: usize = 256;
/// Most shape summaries one [`PageSummary`] may carry.
pub const MAX_SHAPES_PER_PAGE: usize = 64;
/// Most shape ids a selection read, selection request or id list may hold.
/// Matches `batch::MAX_TARGETS`.
pub const MAX_IDS: usize = 200;
/// Longest name kept in a summary or detail, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// The host-chosen tool that authorizes plan submission. The plugin never
/// chooses its own tool for a call.
pub const PLAN_TOOL: Tool = Tool::Impose;

/// Why a host API call was refused.
///
/// Messages are fixed English sentences: no caller input, shape name,
/// file path or secret is ever echoed back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    /// The plugin identifier is not a manifest identifier.
    InvalidPlugin,
    /// The authorization view belongs to another plugin.
    PluginMismatch,
    /// The capability was not granted to this plugin run.
    CapabilityDenied,
    /// The manifest does not declare the permission this call needs.
    PermissionDenied,
    /// The user has not given the grant this call needs.
    GrantDenied,
    /// A query has an empty limit or an offset past the available items.
    InvalidQuery,
    /// A query or id list exceeds the host API's bound.
    LimitTooLarge,
    /// The requested page does not exist in the document.
    UnknownPage,
    /// The requested shape id does not exist in the document.
    UnknownShape,
    /// The shape id is not a usable document id.
    InvalidShapeId,
    /// Too many shape ids were supplied in one request.
    TooManyIds,
    /// A shape id appeared twice in one request.
    DuplicateId,
    /// The shape, its layer or an enclosing object is locked.
    LockedShape,
    /// The shape does not belong to the current page.
    PageMismatch,
    /// The preview's snapshot no longer holds.
    StalePreview,
    /// This plan id already succeeded once.
    DuplicatePlan,
    /// The A06 guard blocks the plan, or the selection is empty.
    BlockedPlan,
    /// The plan has no steps.
    EmptyPlan,
    /// The plan's steps violate the batch protocol limits.
    InvalidPlan,
    /// A step failed; the atomic batch withdrew everything before it.
    PlanStepFailed,
}

impl HostError {
    /// A unique stable snake_case code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            HostError::InvalidPlugin => "invalid_plugin",
            HostError::PluginMismatch => "plugin_mismatch",
            HostError::CapabilityDenied => "capability_denied",
            HostError::PermissionDenied => "permission_denied",
            HostError::GrantDenied => "grant_denied",
            HostError::InvalidQuery => "invalid_query",
            HostError::LimitTooLarge => "limit_too_large",
            HostError::UnknownPage => "unknown_page",
            HostError::UnknownShape => "unknown_shape",
            HostError::InvalidShapeId => "invalid_shape_id",
            HostError::TooManyIds => "too_many_ids",
            HostError::DuplicateId => "duplicate_id",
            HostError::LockedShape => "locked_shape",
            HostError::PageMismatch => "page_mismatch",
            HostError::StalePreview => "stale_preview",
            HostError::DuplicatePlan => "duplicate_plan",
            HostError::BlockedPlan => "blocked_plan",
            HostError::EmptyPlan => "empty_plan",
            HostError::InvalidPlan => "invalid_plan",
            HostError::PlanStepFailed => "plan_step_failed",
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            HostError::InvalidPlugin => "invalid plugin identifier",
            HostError::PluginMismatch => "the authorization view belongs to another plugin",
            HostError::CapabilityDenied => "the capability was not granted for this run",
            HostError::PermissionDenied => "the manifest does not declare the required permission",
            HostError::GrantDenied => "the user has not given the required grant",
            HostError::InvalidQuery => "invalid read query",
            HostError::LimitTooLarge => "the requested limit exceeds the host API bound",
            HostError::UnknownPage => "unknown page",
            HostError::UnknownShape => "unknown shape id",
            HostError::InvalidShapeId => "invalid shape id",
            HostError::TooManyIds => "too many shape ids in one request",
            HostError::DuplicateId => "duplicate shape id in one request",
            HostError::LockedShape => "a locked shape cannot be selected",
            HostError::PageMismatch => "the shape is not on the current page",
            HostError::StalePreview => "the plan preview is stale",
            HostError::DuplicatePlan => "the plan id already succeeded once",
            HostError::BlockedPlan => "the target guard blocks the plan",
            HostError::EmptyPlan => "the plan has no steps",
            HostError::InvalidPlan => "the plan steps are invalid",
            HostError::PlanStepFailed => "a plan step failed and the batch was withdrawn",
        };
        f.write_str(text)
    }
}

impl std::error::Error for HostError {}

/// The authorization view the host hands to a plugin run.
///
/// Fields are private so plugin code cannot edit them. Construction
/// intersects the manifest's declared permissions with the user's grants
/// and the capabilities granted for the run; file system capabilities are
/// never exposed by this API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAuth {
    plugin: String,
    permissions: Vec<Permission>,
    grants: Grants,
    capabilities: Vec<Capability>,
    plan_tool: Option<Tool>,
}

impl HostAuth {
    /// Build a default-deny authorization view for `plugin` from a
    /// validated manifest, the user's grants and the run's capabilities.
    pub fn new(
        plugin: &str,
        manifest: &PluginManifest,
        user: &Grants,
        capabilities: &[Capability],
    ) -> Result<HostAuth, HostError> {
        if !valid_name(plugin) {
            return Err(HostError::InvalidPlugin);
        }
        if manifest.name.as_str() != plugin {
            return Err(HostError::PluginMismatch);
        }
        let mut permissions: Vec<Permission> = Vec::with_capacity(Permission::ALL.len());
        for permission in &manifest.permissions {
            if Permission::ALL.contains(permission) && !permissions.contains(permission) {
                permissions.push(*permission);
            }
        }
        permissions.sort_by_key(|permission| permission.name());
        let grants = manifest.effective_grants(user);
        let mut allowed: Vec<Capability> = Vec::with_capacity(capabilities.len());
        for &capability in capabilities {
            let Some(permission) = capability_permission(capability) else {
                continue;
            };
            if allowed.contains(&capability) || !permissions.contains(&permission) {
                continue;
            }
            if capability.grant().is_some_and(|grant| !grants.allows(grant)) {
                continue;
            }
            allowed.push(capability);
        }
        let plan_tool = if allowed.contains(&Capability::SubmitPlan)
            && permissions.contains(&Permission::LocalEdit)
            && manifest.covers_tool(PLAN_TOOL)
            && user.missing(PLAN_TOOL).is_empty()
            && grants.missing(PLAN_TOOL).is_empty()
        {
            Some(PLAN_TOOL)
        } else {
            None
        };
        Ok(HostAuth {
            plugin: plugin.to_string(),
            permissions,
            grants,
            capabilities: allowed,
            plan_tool,
        })
    }

    /// A valid plugin identifier with no permissions, grants or
    /// capabilities at all.
    pub fn none(plugin: &str) -> Result<HostAuth, HostError> {
        if !valid_name(plugin) {
            return Err(HostError::InvalidPlugin);
        }
        Ok(HostAuth {
            plugin: plugin.to_string(),
            permissions: Vec::new(),
            grants: Grants::none(),
            capabilities: Vec::new(),
            plan_tool: None,
        })
    }

    /// The validated plugin identifier this view belongs to.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// The declared permissions that survived the intersection.
    pub fn permissions(&self) -> &[Permission] {
        &self.permissions
    }

    /// The effective grants: declared by the manifest and given by the user.
    pub fn grants(&self) -> Grants {
        self.grants
    }

    /// The host API capabilities that survived the intersection.
    pub fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    /// The tool that may authorize plan submission, when it is allowed.
    pub fn plan_tool(&self) -> Option<Tool> {
        self.plan_tool
    }

    /// Whether a host API capability is allowed for this view.
    pub fn allows(&self, capability: Capability) -> bool {
        capability_permission(capability).is_some() && self.capabilities.contains(&capability)
    }

    fn authorize(&self, plugin: &str, capability: Capability) -> Result<(), HostError> {
        if !valid_name(plugin) {
            return Err(HostError::InvalidPlugin);
        }
        if plugin != self.plugin.as_str() {
            return Err(HostError::PluginMismatch);
        }
        if !self.allows(capability) {
            return Err(HostError::CapabilityDenied);
        }
        let permission = capability_permission(capability).ok_or(HostError::CapabilityDenied)?;
        if !self.permissions.contains(&permission) {
            return Err(HostError::PermissionDenied);
        }
        if capability
            .grant()
            .is_some_and(|grant| !self.grants.allows(grant))
        {
            return Err(HostError::GrantDenied);
        }
        Ok(())
    }
}

fn capability_permission(capability: Capability) -> Option<Permission> {
    match capability {
        Capability::ReadDocument | Capability::ReadSelection => Some(Permission::LocalRead),
        Capability::WriteSelection | Capability::SubmitPlan => Some(Permission::LocalEdit),
        Capability::ReadFileSystem | Capability::WriteFileSystem => None,
    }
}

/// The stable machine name of a shape's kind, with no interface text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeKindTag {
    Rect,
    Ellipse,
    Polygon,
    Path,
    Text,
    Group,
    ClipFrame,
    Bitmap,
    Other,
}

impl ShapeKindTag {
    /// The tag of `kind`.
    pub fn of(kind: &ShapeKind) -> Self {
        match kind {
            ShapeKind::Rect { .. } => ShapeKindTag::Rect,
            ShapeKind::Ellipse { .. } => ShapeKindTag::Ellipse,
            ShapeKind::Polygon { .. } => ShapeKindTag::Polygon,
            ShapeKind::Path { .. } => ShapeKindTag::Path,
            ShapeKind::Text { .. } => ShapeKindTag::Text,
            ShapeKind::Group { .. } => ShapeKindTag::Group,
            ShapeKind::ClipFrame { .. } => ShapeKindTag::ClipFrame,
            ShapeKind::Bitmap { .. } => ShapeKindTag::Bitmap,
            _ => ShapeKindTag::Other,
        }
    }

    /// The stable lower-case name of the tag.
    pub fn as_str(self) -> &'static str {
        match self {
            ShapeKindTag::Rect => "rect",
            ShapeKindTag::Ellipse => "ellipse",
            ShapeKindTag::Polygon => "polygon",
            ShapeKindTag::Path => "path",
            ShapeKindTag::Text => "text",
            ShapeKindTag::Group => "group",
            ShapeKindTag::ClipFrame => "clip_frame",
            ShapeKindTag::Bitmap => "bitmap",
            ShapeKindTag::Other => "other",
        }
    }
}

/// Bounded read-only summary of one shape. Contains no file path, link,
/// object data or text content.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeSummary {
    pub id: ShapeId,
    pub kind: ShapeKindTag,
    pub name: Option<String>,
    /// Page-space box in mm, or `None` when the stored edges are not finite.
    pub bounds: Option<Rect>,
    pub locked: bool,
    pub hidden: bool,
}

/// Bounded read-only detail of one shape, adding its page, layer name,
/// opacity and text character count (never the text itself).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeDetail {
    pub summary: ShapeSummary,
    pub page: PageId,
    pub page_index: usize,
    pub layer_name: Option<String>,
    pub opacity: f64,
    pub text_chars: Option<usize>,
}

/// Bounded page summary with its shape count and bounded shape summaries.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSummary {
    pub index: usize,
    pub count: usize,
    pub id: PageId,
    pub name: Option<String>,
    pub size_mm: (f64, f64),
    pub shape_count: usize,
    pub shapes: Vec<ShapeSummary>,
    /// True when the page has more shapes than the summary returned.
    pub truncated: bool,
}

/// The bounded result of [`read_pages`].
#[derive(Debug, Clone, PartialEq)]
pub struct PageSummaries {
    pub total: usize,
    pub pages: Vec<PageSummary>,
}

/// Read-only query for page summaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageQuery {
    pub offset: usize,
    pub limit: usize,
    pub shape_limit: usize,
    pub page: Option<PageId>,
}

impl PageQuery {
    /// All pages, with the default bounded shape summaries.
    pub const fn all() -> PageQuery {
        PageQuery {
            offset: 0,
            limit: MAX_PAGES,
            shape_limit: MAX_SHAPES_PER_PAGE,
            page: None,
        }
    }
}

/// Read-only query for shape summaries on one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeQuery {
    pub page: Option<PageId>,
    pub offset: usize,
    pub limit: usize,
}

impl ShapeQuery {
    /// The first bounded batch of shapes on the active page.
    pub const fn all() -> ShapeQuery {
        ShapeQuery {
            page: None,
            offset: 0,
            limit: MAX_SHAPES,
        }
    }
}

/// The bounded view of the current selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionView {
    pub page: PageId,
    pub ids: Vec<ShapeId>,
}

/// Read bounded summaries of the document's pages and their shapes.
pub fn read_pages(
    auth: &HostAuth,
    plugin: &str,
    app: &App,
    query: PageQuery,
) -> Result<PageSummaries, HostError> {
    auth.authorize(plugin, Capability::ReadDocument)?;
    check_range(query.limit, MAX_PAGES)?;
    check_range(query.shape_limit, MAX_SHAPES_PER_PAGE)?;
    let doc = app.doc();
    if query.page.is_some_and(|page_id| doc.page(page_id).is_err()) {
        return Err(HostError::UnknownPage);
    }
    let matched: Vec<(usize, &Page)> = doc
        .pages
        .iter()
        .enumerate()
        .filter(|(_, page)| query.page.is_none_or(|wanted| page.id == wanted))
        .collect();
    if query.offset > matched.len() {
        return Err(HostError::InvalidQuery);
    }
    let count = doc.pages.len();
    let mut pages = Vec::new();
    for &(index, page) in matched.iter().skip(query.offset).take(query.limit) {
        let ids = page_shape_ids(page);
        let shape_count = ids.len();
        let shapes: Vec<ShapeSummary> = ids
            .iter()
            .take(query.shape_limit)
            .filter_map(|id| summarize(doc, *id))
            .collect();
        pages.push(PageSummary {
            index,
            count,
            id: page.id,
            name: bounded_name(&page.name),
            size_mm: (page.size.width, page.size.height),
            shape_count,
            truncated: shape_count > shapes.len(),
            shapes,
        });
    }
    Ok(PageSummaries {
        total: count,
        pages,
    })
}

/// Read bounded shape summaries from one page of the document.
pub fn read_shapes(
    auth: &HostAuth,
    plugin: &str,
    app: &App,
    query: ShapeQuery,
) -> Result<Vec<ShapeSummary>, HostError> {
    auth.authorize(plugin, Capability::ReadDocument)?;
    check_range(query.limit, MAX_SHAPES)?;
    let doc = app.doc();
    let page_id = query.page.unwrap_or(app.page);
    let page = doc.page(page_id).map_err(|_| HostError::UnknownPage)?;
    let ids = page_shape_ids(page);
    if query.offset > ids.len() {
        return Err(HostError::InvalidQuery);
    }
    let mut out = Vec::new();
    for &id in ids.iter().skip(query.offset).take(query.limit) {
        if let Some(summary) = summarize(doc, id) {
            out.push(summary);
        }
    }
    Ok(out)
}

/// Read bounded detail of one shape by id, including its page and layer.
pub fn read_shape(
    auth: &HostAuth,
    plugin: &str,
    app: &App,
    id: ShapeId,
) -> Result<ShapeDetail, HostError> {
    auth.authorize(plugin, Capability::ReadDocument)?;
    if id.0 == 0 {
        return Err(HostError::InvalidShapeId);
    }
    let doc = app.doc();
    let shape = doc.find_shape(id).ok_or(HostError::UnknownShape)?;
    let summary = summarize(doc, id).ok_or(HostError::UnknownShape)?;
    let (page, page_index, layer) =
        locate_shape(doc, id, app.page).ok_or(HostError::UnknownShape)?;
    let text_chars = match &shape.kind {
        ShapeKind::Text { spans, .. } => Some(spans_char_count(spans)),
        _ => None,
    };
    let opacity = if shape.opacity.is_finite() {
        shape.opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Ok(ShapeDetail {
        summary,
        page,
        page_index,
        layer_name: layer.and_then(|found| bounded_name(&found.name)),
        opacity,
        text_chars,
    })
}

/// Read the current page and its bounded list of selected shape ids.
pub fn read_selection(
    auth: &HostAuth,
    plugin: &str,
    app: &App,
) -> Result<SelectionView, HostError> {
    auth.authorize(plugin, Capability::ReadSelection)?;
    if app.selection.len() > MAX_IDS {
        return Err(HostError::LimitTooLarge);
    }
    Ok(SelectionView {
        page: app.page,
        ids: app.selection.clone(),
    })
}

/// Request a selection change through `App::select`.
///
/// Every id is checked before any mutation: duplicates, invalid or
/// unknown ids, shapes on another page and locked shapes refuse the whole
/// request, leaving the existing selection untouched.
pub fn request_selection(
    auth: &HostAuth,
    plugin: &str,
    app: &mut App,
    ids: &[ShapeId],
) -> Result<SelectionView, HostError> {
    auth.authorize(plugin, Capability::WriteSelection)?;
    if ids.len() > MAX_IDS {
        return Err(HostError::TooManyIds);
    }
    {
        let doc = app.doc();
        let layers = doc.layers_for_page(app.page).unwrap_or_default();
        let locked = app.locked_ids();
        let mut seen = BTreeSet::new();
        for &id in ids {
            if !seen.insert(id) {
                return Err(HostError::DuplicateId);
            }
            if id.0 == 0 {
                return Err(HostError::InvalidShapeId);
            }
            let shape = doc.find_shape(id).ok_or(HostError::UnknownShape)?;
            let layer = layer_holding(&layers, id).ok_or(HostError::PageMismatch)?;
            if shape.locked || layer.locked || locked.contains(&id) {
                return Err(HostError::LockedShape);
            }
        }
    }
    app.select(ids.to_vec());
    Ok(SelectionView {
        page: app.page,
        ids: ids.to_vec(),
    })
}

/// Submit a host-built plan preview under `plan_id`.
///
/// Authorization is checked against the host's [`HostAuth`] and the
/// tool contract before anything touches the drawing. Execution is
/// delegated to [`sequence::apply`] so A09 atomic batches, A10 duplicate
/// plan ids, the A06 guard and one-step `App::undo` stay in force.
pub fn submit_plan(
    auth: &HostAuth,
    plugin: &str,
    app: &mut App,
    preview: SequencePreview,
    plan_id: u64,
) -> Result<usize, HostError> {
    auth.authorize(plugin, Capability::SubmitPlan)?;
    if auth.plan_tool() != Some(PLAN_TOOL) {
        return Err(HostError::PermissionDenied);
    }
    if preview.steps.is_empty() || preview.plan_steps.is_empty() {
        return Err(HostError::EmptyPlan);
    }
    if preview.steps.len() > batch::MAX_STEPS || preview.plan_steps.len() > batch::MAX_STEPS {
        return Err(HostError::InvalidPlan);
    }
    sequence::apply(app, preview, plan_id).map_err(from_batch)
}

fn from_batch(error: BatchError) -> HostError {
    match error {
        BatchError::Empty => HostError::EmptyPlan,
        BatchError::TooManySteps
        | BatchError::TooManyTargets
        | BatchError::EmptyTargets
        | BatchError::BadStep => HostError::InvalidPlan,
        BatchError::Blocked => HostError::BlockedPlan,
        BatchError::Stale => HostError::StalePreview,
        BatchError::AlreadyApplied => HostError::DuplicatePlan,
        BatchError::StepFailed(_) => HostError::PlanStepFailed,
    }
}

fn check_range(limit: usize, max: usize) -> Result<(), HostError> {
    if limit == 0 {
        return Err(HostError::InvalidQuery);
    }
    if limit > max {
        return Err(HostError::LimitTooLarge);
    }
    Ok(())
}

/// Shape ids in drawing order, including children of groups and clip
/// frames, gathered with an iterative walk so deep trees cannot overflow
/// the stack.
fn page_shape_ids(page: &Page) -> Vec<ShapeId> {
    fn push_children<'a>(shape: &'a Shape, stack: &mut Vec<&'a Shape>) {
        match &shape.kind {
            ShapeKind::Group { children } => {
                for child in children.iter().rev() {
                    stack.push(child);
                }
            }
            ShapeKind::ClipFrame { frame, contents } => {
                for child in contents.iter().rev() {
                    stack.push(child);
                }
                stack.push(frame);
            }
            _ => {}
        }
    }
    let mut ids = Vec::new();
    let mut stack: Vec<&Shape> = Vec::new();
    for layer in page.layers.iter().rev() {
        for shape in layer.shapes.iter().rev() {
            stack.push(shape);
        }
    }
    while let Some(shape) = stack.pop() {
        ids.push(shape.id);
        push_children(shape, &mut stack);
    }
    ids
}

fn summarize(doc: &Document, id: ShapeId) -> Option<ShapeSummary> {
    let shape = doc.find_shape(id)?;
    let on_page = doc.shape_on_page(id)?;
    let bounds = finite_bounds(on_page.bounds());
    Some(ShapeSummary {
        id,
        kind: ShapeKindTag::of(&shape.kind),
        name: shape.name.as_deref().and_then(bounded_name),
        bounds,
        locked: shape.locked,
        hidden: !shape.visible,
    })
}

fn finite_bounds(rect: Rect) -> Option<Rect> {
    if rect.x0.is_finite() && rect.y0.is_finite() && rect.x1.is_finite() && rect.y1.is_finite() {
        Some(rect)
    } else {
        None
    }
}

fn bounded_name(text: &str) -> Option<String> {
    let clean: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn locate_shape<'a>(
    doc: &'a Document,
    id: ShapeId,
    active: PageId,
) -> Option<(PageId, usize, Option<&'a Layer>)> {
    let mut order: Vec<PageId> = Vec::with_capacity(doc.pages.len());
    order.push(active);
    for page in &doc.pages {
        if page.id != active {
            order.push(page.id);
        }
    }
    for page_id in order {
        let Ok(layers) = doc.layers_for_page(page_id) else {
            continue;
        };
        if let Some(layer) = layer_holding(&layers, id) {
            let index = doc.pages.iter().position(|page| page.id == page_id)?;
            return Some((page_id, index, Some(layer)));
        }
    }
    let masters: Vec<&'a Layer> = doc.master.iter().collect();
    if let Some(layer) = layer_holding(&masters, id) {
        let index = doc
            .pages
            .iter()
            .position(|page| page.id == active)
            .unwrap_or(0);
        return Some((active, index, Some(layer)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::plugin_manifest::Version;
    use crate::assistant::snapshot::SelectionSnapshot;
    use tracedraw_core::geometry::{Rect, Size};
    use tracedraw_core::Command;

    const PLUGIN: &str = "helper-plugin";

    fn manifest(permissions: &[Permission]) -> PluginManifest {
        PluginManifest::new(
            PLUGIN,
            Version::new(1, 0, 0),
            "main.js",
            permissions,
            None,
        )
        .expect("valid manifest")
    }

    fn auth(
        permissions: &[Permission],
        capabilities: &[Capability],
        user: &Grants,
    ) -> HostAuth {
        HostAuth::new(PLUGIN, &manifest(permissions), user, capabilities).expect("auth")
    }

    fn full_auth() -> HostAuth {
        auth(
            &[Permission::LocalRead, Permission::LocalEdit],
            &[
                Capability::ReadDocument,
                Capability::ReadSelection,
                Capability::WriteSelection,
                Capability::SubmitPlan,
            ],
            &Grants::none(),
        )
    }

    fn rect(app: &mut App, x: f64, y: f64, w: f64, h: f64) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(x, y, x + w, y + h),
            radius: 0.0,
            corners: None,
        })
        .expect("a rect")
    }

    fn text(app: &mut App, content: &str) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new(content, "Arial", 24.0)],
            origin: tracedraw_core::Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        (a.x0 - b.x0).abs() < 0.01
            && (a.y0 - b.y0).abs() < 0.01
            && (a.x1 - b.x1).abs() < 0.01
            && (a.y1 - b.y1).abs() < 0.01
    }

    fn bounds_of(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn preview_up(app: &App) -> SequencePreview {
        sequence::from_text(app, "上移 3 毫米").expect("a preview")
    }

    /// With no permissions, grants or capabilities every call is denied.
    #[test]
    fn default_deny_refuses_every_call() {
        let denied = HostAuth::none(PLUGIN).expect("default deny view");
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        app.select(vec![id]);
        let preview = preview_up(&app);

        assert_eq!(
            read_pages(&denied, PLUGIN, &app, PageQuery::all()).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            read_shapes(&denied, PLUGIN, &app, ShapeQuery::all()).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            read_shape(&denied, PLUGIN, &app, id).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            read_selection(&denied, PLUGIN, &app).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            request_selection(&denied, PLUGIN, &mut app, &[id]).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            submit_plan(&denied, PLUGIN, &mut app, preview, 1).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(app.selection, vec![id]);
        assert!(!denied.allows(Capability::ReadDocument));
        assert!(!denied.allows(Capability::WriteFileSystem));
    }

    /// Only validated manifest identifiers are accepted, and an
    /// authorization view cannot be borrowed by another plugin.
    #[test]
    fn plugin_identifiers_and_auth_ownership_are_checked() {
        let long_name = "a".repeat(65);
        for name in ["", "Bad Name", "1plugin", "a/b", long_name.as_str()] {
            assert_eq!(
                HostAuth::new(name, &manifest(&[]), &Grants::none(), &[]).err(),
                Some(HostError::InvalidPlugin)
            );
            assert_eq!(HostAuth::none(name).err(), Some(HostError::InvalidPlugin));
        }
        let other_manifest =
            PluginManifest::new("other", Version::new(1, 0, 0), "main.js", &[], None)
                .expect("other manifest");
        assert_eq!(
            HostAuth::new(PLUGIN, &other_manifest, &Grants::none(), &[]).err(),
            Some(HostError::PluginMismatch)
        );

        let allowed = full_auth();
        let app = App::headless();
        assert_eq!(
            read_pages(&allowed, "Bad Name", &app, PageQuery::all()).err(),
            Some(HostError::InvalidPlugin)
        );
        assert_eq!(
            read_pages(&allowed, "other", &app, PageQuery::all()).err(),
            Some(HostError::PluginMismatch)
        );
        assert_eq!(
            read_selection(&allowed, "other", &app).err(),
            Some(HostError::PluginMismatch)
        );
    }

    /// Read queries return bounded summaries with no file path, link or
    /// customer text leaked from the document.
    #[test]
    fn authorized_queries_return_bounded_summaries_without_secrets() {
        let mut app = App::headless();
        app.file = Some(std::path::PathBuf::from(
            "C:/secret-folder/private-customer-name.tdraw",
        ));
        let rect_id = rect(&mut app, 10.0, 10.0, 40.0, 30.0);
        let text_id = text(&mut app, "confidential customer slogan");
        app.run(Command::SetShapeName {
            shape: rect_id,
            name: Some("Box A".to_string()),
        });

        let allowed = full_auth();
        let pages = read_pages(&allowed, PLUGIN, &app, PageQuery::all()).expect("pages");
        assert_eq!(pages.total, 1);
        assert_eq!(pages.pages.len(), 1);
        let page = &pages.pages[0];
        assert_eq!(page.index, 0);
        assert_eq!(page.count, 1);
        assert_eq!(page.id, app.page);
        assert_eq!(page.shape_count, 2);
        assert!(!page.truncated);
        assert_eq!(page.shapes.len(), 2);
        assert_eq!(page.shapes[0].id, rect_id);
        assert_eq!(page.shapes[0].kind, ShapeKindTag::Rect);
        assert_eq!(page.shapes[0].name.as_deref(), Some("Box A"));
        assert_eq!(page.shapes[0].locked, false);
        assert_eq!(page.shapes[0].hidden, false);
        assert!(same_rect(
            page.shapes[0].bounds.expect("finite bounds"),
            Rect::new(10.0, 10.0, 50.0, 40.0)
        ));
        assert_eq!(page.shapes[1].kind, ShapeKindTag::Text);
        assert_eq!(page.shapes[1].name, None);

        let shapes = read_shapes(&allowed, PLUGIN, &app, ShapeQuery::all()).expect("shapes");
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0], page.shapes[0]);

        let detail = read_shape(&allowed, PLUGIN, &app, text_id).expect("detail");
        assert_eq!(detail.summary.id, text_id);
        assert_eq!(detail.page, app.page);
        assert_eq!(detail.page_index, 0);
        assert!(detail.layer_name.is_some());
        assert_eq!(detail.text_chars, Some("confidential customer slogan".len()));
        assert!((detail.opacity - 1.0).abs() < 0.001);

        let debug = format!("{pages:?} {shapes:?} {detail:?}");
        assert!(!debug.contains("secret-folder"));
        assert!(!debug.contains("confidential customer slogan"));
        assert_eq!(ShapeKindTag::Rect.as_str(), "rect");
        assert_eq!(ShapeKindTag::Text.as_str(), "text");
        assert_eq!(ShapeKindTag::Other.as_str(), "other");
    }

    /// A read-only manifest may query but never change selection or submit plans.
    #[test]
    fn read_only_authorization_cannot_mutate() {
        let read_only = auth(
            &[Permission::LocalRead],
            &[
                Capability::ReadDocument,
                Capability::ReadSelection,
                Capability::WriteSelection,
                Capability::SubmitPlan,
            ],
            &Grants::none(),
        );
        let editor = auth(
            &[Permission::LocalEdit],
            &[
                Capability::ReadDocument,
                Capability::ReadSelection,
                Capability::WriteSelection,
                Capability::SubmitPlan,
            ],
            &Grants::none(),
        );
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        app.select(vec![id]);
        let preview = preview_up(&app);

        assert!(read_pages(&read_only, PLUGIN, &app, PageQuery::all()).is_ok());
        let selection = read_selection(&read_only, PLUGIN, &app).expect("read-only selection read");
        assert_eq!(selection.ids, vec![id]);
        assert_eq!(
            request_selection(&read_only, PLUGIN, &mut app, &[]).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            submit_plan(&read_only, PLUGIN, &mut app, preview.clone(), 1).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(
            read_pages(&editor, PLUGIN, &app, PageQuery::all()).err(),
            Some(HostError::CapabilityDenied)
        );
        assert_eq!(editor.plan_tool(), Some(PLAN_TOOL));
        assert_eq!(read_only.plan_tool(), None);
    }

    /// User grants intersect the manifest's declared grants; file system
    /// capabilities are never exposed by this API.
    #[test]
    fn user_grants_intersect_manifest_grants() {
        let with_disk = PluginManifest::new(
            PLUGIN,
            Version::new(1, 0, 0),
            "main.js",
            &[Permission::LocalRead, Permission::WriteDisk],
            None,
        )
        .expect("manifest");
        let caps = [Capability::ReadDocument, Capability::WriteFileSystem];
        let without_user = HostAuth::new(PLUGIN, &with_disk, &Grants::none(), &caps)
            .expect("auth without user grant");
        assert!(without_user.allows(Capability::ReadDocument));
        assert!(!without_user.allows(Capability::WriteFileSystem));
        assert_eq!(without_user.grants(), Grants::none());

        let user = Grants::none().with(crate::assistant::tool_registry::Grant::WriteDisk);
        let with_user = HostAuth::new(PLUGIN, &with_disk, &user, &caps).expect("auth with grant");
        assert!(with_user.grants().allows(crate::assistant::tool_registry::Grant::WriteDisk));
        assert!(
            !with_user.allows(Capability::WriteFileSystem),
            "this host API has no file system surface"
        );
        assert!(!with_user.capabilities().contains(&Capability::WriteFileSystem));
    }

    /// Invalid queries, unknown ids and oversized limits each have a
    /// typed error.
    #[test]
    fn invalid_queries_unknown_ids_and_oversized_limits_are_refused() {
        let allowed = full_auth();
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);

        assert_eq!(
            read_pages(
                &allowed,
                PLUGIN,
                &app,
                PageQuery {
                    limit: 0,
                    ..PageQuery::all()
                }
            )
            .err(),
            Some(HostError::InvalidQuery)
        );
        assert_eq!(
            read_pages(
                &allowed,
                PLUGIN,
                &app,
                PageQuery {
                    limit: MAX_PAGES + 1,
                    ..PageQuery::all()
                }
            )
            .err(),
            Some(HostError::LimitTooLarge)
        );
        assert_eq!(
            read_pages(
                &allowed,
                PLUGIN,
                &app,
                PageQuery {
                    shape_limit: MAX_SHAPES_PER_PAGE + 1,
                    ..PageQuery::all()
                }
            )
            .err(),
            Some(HostError::LimitTooLarge)
        );
        assert_eq!(
            read_pages(
                &allowed,
                PLUGIN,
                &app,
                PageQuery {
                    offset: 2,
                    ..PageQuery::all()
                }
            )
            .err(),
            Some(HostError::InvalidQuery)
        );
        assert_eq!(
            read_pages(
                &allowed,
                PLUGIN,
                &app,
                PageQuery {
                    page: Some(PageId(999_999)),
                    ..PageQuery::all()
                }
            )
            .err(),
            Some(HostError::UnknownPage)
        );
        assert_eq!(
            read_shapes(
                &allowed,
                PLUGIN,
                &app,
                ShapeQuery {
                    limit: 0,
                    ..ShapeQuery::all()
                }
            )
            .err(),
            Some(HostError::InvalidQuery)
        );
        assert_eq!(
            read_shapes(
                &allowed,
                PLUGIN,
                &app,
                ShapeQuery {
                    limit: MAX_SHAPES + 1,
                    ..ShapeQuery::all()
                }
            )
            .err(),
            Some(HostError::LimitTooLarge)
        );
        assert_eq!(
            read_shapes(
                &allowed,
                PLUGIN,
                &app,
                ShapeQuery {
                    offset: 2,
                    ..ShapeQuery::all()
                }
            )
            .err(),
            Some(HostError::InvalidQuery)
        );
        assert_eq!(
            read_shapes(
                &allowed,
                PLUGIN,
                &app,
                ShapeQuery {
                    page: Some(PageId(999_999)),
                    ..ShapeQuery::all()
                }
            )
            .err(),
            Some(HostError::UnknownPage)
        );
        assert_eq!(
            read_shape(&allowed, PLUGIN, &app, ShapeId(0)).err(),
            Some(HostError::InvalidShapeId)
        );
        assert_eq!(
            read_shape(&allowed, PLUGIN, &app, ShapeId(999_999)).err(),
            Some(HostError::UnknownShape)
        );
        assert_eq!(read_shape(&allowed, PLUGIN, &app, id).ok().map(|d| d.summary.id), Some(id));
        let paged = read_shapes(
            &allowed,
            PLUGIN,
            &app,
            ShapeQuery {
                offset: 1,
                limit: 1,
                ..ShapeQuery::all()
            },
        )
        .expect("offset past the end yields an empty list");
        assert!(paged.is_empty());
    }

    /// Page scoping, offsets and truncation work on multi-page documents.
    #[test]
    fn page_and_shape_queries_scope_and_truncate() {
        let allowed = full_auth();
        let mut app = App::headless();
        let first = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        app.run(Command::AddPage {
            name: Some("Second".to_string()),
            size: Size::new(210.0, 297.0),
            layer: None,
        });
        let second_page = app.doc().pages.get(1).map(|p| p.id).expect("second page");
        app.page = second_page;
        let second = rect(&mut app, 20.0, 20.0, 30.0, 10.0);

        let pages = read_pages(&allowed, PLUGIN, &app, PageQuery::all()).expect("pages");
        assert_eq!(pages.total, 2);
        assert_eq!(pages.pages.len(), 2);
        assert_eq!(pages.pages[1].index, 1);
        assert_eq!(pages.pages[1].id, second_page);
        assert_eq!(pages.pages[1].name.as_deref(), Some("Second"));
        assert_eq!(pages.pages[1].shape_count, 1);
        assert_eq!(pages.pages[1].shapes[0].id, second);

        let only = read_pages(
            &allowed,
            PLUGIN,
            &app,
            PageQuery {
                page: Some(second_page),
                ..PageQuery::all()
            },
        )
        .expect("one page");
        assert_eq!(only.pages.len(), 1);
        assert_eq!(only.pages[0].id, second_page);

        let detail = read_shape(&allowed, PLUGIN, &app, first).expect("first page shape");
        assert_eq!(detail.page_index, 0);
        assert_eq!(detail.page, app.doc().pages[0].id);

        let truncated = read_pages(
            &allowed,
            PLUGIN,
            &app,
            PageQuery {
                shape_limit: 1,
                ..PageQuery::all()
            },
        )
        .expect("truncated summaries");
        assert_eq!(truncated.pages[0].shape_count, 1);
        assert!(!truncated.pages[0].truncated);
        let many = read_shapes(&allowed, PLUGIN, &app, ShapeQuery::all()).expect("shapes");
        assert_eq!(many.len(), 1);
        assert_eq!(many[0].id, second);
    }

    /// Names are bounded and control characters are removed from summaries.
    #[test]
    fn names_are_bounded_and_sanitized() {
        let allowed = full_auth();
        let mut app = App::headless();
        let id = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let long = format!("{}\n\tsecret", "x".repeat(MAX_NAME_CHARS + 40));
        app.run(Command::SetShapeName {
            shape: id,
            name: Some(long),
        });
        let summary = read_shapes(&allowed, PLUGIN, &app, ShapeQuery::all())
            .expect("shapes")
            .remove(0);
        let name = summary.name.expect("a bounded name");
        assert_eq!(name.chars().count(), MAX_NAME_CHARS);
        assert!(!name.chars().any(char::is_control));
        assert!(!name.contains("secret"));

        app.run(Command::SetShapeName {
            shape: id,
            name: Some("\u{0007}".to_string()),
        });
        let summary = read_shape(&allowed, PLUGIN, &app, id).expect("detail");
        assert_eq!(summary.summary.name, None);
    }

    /// Reading selection reports the page and the bounded id list.
    #[test]
    fn selection_read_is_bounded() {
        let allowed = full_auth();
        let mut app = App::headless();
        assert_eq!(
            read_selection(&allowed, PLUGIN, &app),
            Ok(SelectionView {
                page: app.page,
                ids: Vec::new()
            })
        );
        let first = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let second = rect(&mut app, 20.0, 0.0, 10.0, 10.0);
        app.select(vec![first, second]);
        assert_eq!(
            read_selection(&allowed, PLUGIN, &app),
            Ok(SelectionView {
                page: app.page,
                ids: vec![first, second]
            })
        );

        let many: Vec<ShapeId> = (1..=(MAX_IDS as u64 + 1)).map(ShapeId).collect();
        app.selection = many;
        assert_eq!(
            read_selection(&allowed, PLUGIN, &app).err(),
            Some(HostError::LimitTooLarge)
        );
    }

    /// A valid selection request goes through App::select and can be cleared.
    #[test]
    fn selection_request_valid_ids_updates_selection() {
        let allowed = full_auth();
        let mut app = App::headless();
        let first = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let second = text(&mut app, "label");
        let revision = app.engine.revision();

        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[first, second]),
            Ok(SelectionView {
                page: app.page,
                ids: vec![first, second]
            })
        );
        assert_eq!(app.selection, vec![first, second]);
        assert_eq!(app.engine.revision(), revision, "selection is not a document edit");
        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[]),
            Ok(SelectionView {
                page: app.page,
                ids: Vec::new()
            })
        );
        assert!(app.selection.is_empty());
    }

    /// Invalid, duplicate, unknown and oversized id lists do not mutate
    /// the existing selection.
    #[test]
    fn selection_request_refuses_bad_ids_without_partial_mutation() {
        let allowed = full_auth();
        let mut app = App::headless();
        let kept = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let valid = rect(&mut app, 20.0, 0.0, 10.0, 10.0);
        app.select(vec![kept]);

        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[valid, valid]).err(),
            Some(HostError::DuplicateId)
        );
        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[valid, ShapeId(999_999)]).err(),
            Some(HostError::UnknownShape)
        );
        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[ShapeId(0)]).err(),
            Some(HostError::InvalidShapeId)
        );
        let too_many: Vec<ShapeId> = (1..=(MAX_IDS as u64 + 1)).map(ShapeId).collect();
        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &too_many).err(),
            Some(HostError::TooManyIds)
        );
        assert_eq!(app.selection, vec![kept], "no partial mutation");
    }

    /// Locked shapes and shapes from another page are refused before any
    /// selection change.
    #[test]
    fn selection_request_refuses_locked_and_foreign_page_shapes() {
        let allowed = full_auth();
        let mut app = App::headless();
        let free = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let locked = rect(&mut app, 20.0, 0.0, 10.0, 10.0);
        app.run(Command::SetLocked {
            shapes: vec![locked],
            locked: true,
        });
        app.select(vec![free]);

        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[free, locked]).err(),
            Some(HostError::LockedShape)
        );
        assert_eq!(app.selection, vec![free]);

        let other_page = rect(&mut app, 40.0, 0.0, 10.0, 10.0);
        app.run(Command::AddPage {
            name: None,
            size: Size::new(100.0, 100.0),
            layer: None,
        });
        let second = app.doc().pages.get(1).map(|p| p.id).expect("second page");
        app.page = second;
        assert_eq!(
            request_selection(&allowed, PLUGIN, &mut app, &[other_page]).err(),
            Some(HostError::PageMismatch)
        );
        assert_eq!(app.selection, vec![free]);
    }

    /// Submitting a valid preview commits one atomic plan that one undo
    /// restores.
    #[test]
    fn submit_plan_applies_and_one_undo_restores() {
        let allowed = full_auth();
        let mut app = App::headless();
        let id = text(&mut app, "title");
        app.select(vec![id]);
        let before = bounds_of(&app, id);
        let preview = preview_up(&app);
        let expected = preview.after;
        let undo_before = app.engine.undo_len();

        assert_eq!(submit_plan(&allowed, PLUGIN, &mut app, preview, 7), Ok(1));
        assert_eq!(app.engine.undo_len(), undo_before + 1);
        assert!(same_rect(bounds_of(&app, id), expected));
        assert_eq!(app.selection, vec![id]);

        app.undo();
        assert!(same_rect(bounds_of(&app, id), before));
        assert_eq!(app.engine.undo_len(), undo_before);
    }

    /// Stale previews and repeated plan ids are refused without mutation,
    /// preserving A10.
    #[test]
    fn submit_plan_refuses_stale_preview_and_duplicate_plan_id() {
        let allowed = full_auth();
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        app.select(vec![id]);
        let before = bounds_of(&app, id);

        let stale = preview_up(&app);
        app.select(vec![]);
        assert_eq!(
            submit_plan(&allowed, PLUGIN, &mut app, stale, 8).err(),
            Some(HostError::StalePreview)
        );
        assert!(same_rect(bounds_of(&app, id), before));

        app.select(vec![id]);
        let fresh = preview_up(&app);
        assert_eq!(submit_plan(&allowed, PLUGIN, &mut app, fresh, 9), Ok(1));
        let moved = bounds_of(&app, id);
        let again = preview_up(&app);
        assert_eq!(
            submit_plan(&allowed, PLUGIN, &mut app, again, 9).err(),
            Some(HostError::DuplicatePlan)
        );
        assert!(same_rect(bounds_of(&app, id), moved));
    }

    /// Guard-blocked targets and empty or malformed plans are refused.
    #[test]
    fn submit_plan_refuses_blocked_empty_and_malformed_plans() {
        let allowed = full_auth();
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        app.select(vec![id]);
        let before = bounds_of(&app, id);

        let mut empty = preview_up(&app);
        empty.steps.clear();
        empty.plan_steps.clear();
        assert_eq!(
            submit_plan(&allowed, PLUGIN, &mut app, empty, 10).err(),
            Some(HostError::EmptyPlan)
        );

        let mut too_many = preview_up(&app);
        too_many.plan_steps = vec![too_many.plan_steps[0].clone(); batch::MAX_STEPS + 1];
        assert_eq!(
            submit_plan(&allowed, PLUGIN, &mut app, too_many, 11).err(),
            Some(HostError::InvalidPlan)
        );

        let mut blocked_preview = preview_up(&app);
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        blocked_preview.snapshot = SelectionSnapshot::take(&app);
        assert_eq!(
            submit_plan(&allowed, PLUGIN, &mut app, blocked_preview, 12).err(),
            Some(HostError::BlockedPlan)
        );
        assert!(same_rect(bounds_of(&app, id), before));
        assert!(!app.assistant_plans.was_applied(12));
    }

    /// The read-only API surface takes `&App` and returns only plain
    /// bounded values; no mutable document or stored shape reference is
    /// exposed.
    #[test]
    fn read_api_signatures_have_no_mutable_document_access() {
        let _: fn(&HostAuth, &str, &App, PageQuery) -> Result<PageSummaries, HostError> = read_pages;
        let _: fn(&HostAuth, &str, &App, ShapeQuery) -> Result<Vec<ShapeSummary>, HostError> =
            read_shapes;
        let _: fn(&HostAuth, &str, &App, ShapeId) -> Result<ShapeDetail, HostError> = read_shape;
        let _: fn(&HostAuth, &str, &App) -> Result<SelectionView, HostError> = read_selection;

        let allowed = full_auth();
        let mut app = App::headless();
        let id = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        let before = bounds_of(&app, id);
        let revision = app.engine.revision();
        let dirty = app.engine.is_dirty();
        let _ = read_pages(&allowed, PLUGIN, &app, PageQuery::all()).expect("pages");
        let _ = read_shapes(&allowed, PLUGIN, &app, ShapeQuery::all()).expect("shapes");
        let _ = read_shape(&allowed, PLUGIN, &app, id).expect("detail");
        let _ = read_selection(&allowed, PLUGIN, &app).expect("selection");
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.is_dirty(), dirty);
        assert!(same_rect(bounds_of(&app, id), before));
    }

    /// Every error has a distinct stable snake_case code, an English
    /// Display and the standard Error trait.
    #[test]
    fn error_codes_and_display_are_stable() {
        fn assert_error<E: std::error::Error>() {}
        assert_error::<HostError>();
        let errors = [
            HostError::InvalidPlugin,
            HostError::PluginMismatch,
            HostError::CapabilityDenied,
            HostError::PermissionDenied,
            HostError::GrantDenied,
            HostError::InvalidQuery,
            HostError::LimitTooLarge,
            HostError::UnknownPage,
            HostError::UnknownShape,
            HostError::InvalidShapeId,
            HostError::TooManyIds,
            HostError::DuplicateId,
            HostError::LockedShape,
            HostError::PageMismatch,
            HostError::StalePreview,
            HostError::DuplicatePlan,
            HostError::BlockedPlan,
            HostError::EmptyPlan,
            HostError::InvalidPlan,
            HostError::PlanStepFailed,
        ];
        let mut codes: Vec<&str> = errors.iter().map(|error| error.code()).collect();
        assert_eq!(codes.len(), 20);
        for code in &codes {
            assert!(!code.is_empty());
            assert!(code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        }
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 20);
        for error in &errors {
            let message = error.to_string();
            assert!(!message.is_empty());
            assert!(!message.contains('\u{2014}'));
            assert!(message.is_ascii());
        }
    }

    /// Query limits and names are checked before any data is returned,
    /// and error messages never echo untrusted input.
    #[test]
    fn malformed_inputs_are_refused_with_safe_messages() {
        let allowed = full_auth();
        let app = App::headless();
        let secret = "sk-live-very-secret-value!";
        let err = read_pages(
            &allowed,
            secret,
            &app,
            PageQuery {
                limit: MAX_PAGES + 1,
                ..PageQuery::all()
            },
        )
        .err()
        .expect("an error");
        assert_eq!(err.code(), "invalid_plugin");
        assert!(!err.to_string().contains(secret));
        for code in [
            HostError::InvalidQuery.code(),
            HostError::LimitTooLarge.code(),
            HostError::UnknownPage.code(),
            HostError::UnknownShape.code(),
            HostError::LockedShape.code(),
            HostError::StalePreview.code(),
        ] {
            assert!(!HostError::InvalidQuery.to_string().contains(code));
        }
    }
}
