//! The plan protocol validator (B03).
//!
//! A model may only submit actions and candidate target aliases; the host
//! binds the real object ids, the session, the page, the revision and the
//! plan number (spec: 计划协议与可靠执行). This module is the single
//! validator every path goes through, local rules and model answers alike:
//! - [`parse`] reads the JSON plan strictly: unknown fields, missing
//!   fields, unknown operations, wrong types, non-finite numbers, zero or
//!   negative font factors, empty plans, more than 20 steps and more than
//!   200 distinct targets are all refused (never truncated);
//! - [`PlanSpec::bind`] checks the plan against the host's [`PlanContext`]:
//!   same session, page, revision and selection, every target alias in the
//!   alias table (the page's shapes and the snapshot's selection) and
//!   inside the plan's scope, and `scale_font` only on text objects;
//! - [`validate`] does both in one call and returns a [`BoundPlan`] whose
//!   steps carry real [`ShapeId`]s, ready for `batch::Plan` and
//!   `batch::execute` (A09/A10).
//!
//! The plan sample of the specification:
//! `{"schema":1,"plan":"p17","session":"d2","page":"pg1","revision":42,`
//! `"selection":["t1"],"scope":"selection",`
//! `"steps":[{"op":"move","ids":["t1"],"dx_mm":0,"dy_mm":-3},`
//! `{"op":"scale_font","ids":["t1"],"factor":1.2}]}`

use crate::app::App;
use crate::assistant::batch::{self, PlanStep as BatchStep, MAX_STEPS, MAX_TARGETS};
use crate::assistant::movement::MAX_DISTANCE_MM;
use crate::assistant::snapshot::{ObjectKind, SelectionSnapshot};
use crate::assistant::style::MAX_FONT_FACTOR;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::ShapeId;

/// The only protocol version this build understands.
pub const SCHEMA_VERSION: u64 = 1;
/// Longest accepted plan, session or page token, in bytes.
pub const MAX_TOKEN_LEN: usize = 64;
/// Longest accepted object alias, in bytes.
pub const MAX_ALIAS_LEN: usize = 32;

/// What a plan's targets are scoped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanScope {
    /// Only the objects of the current selection snapshot.
    Selection,
    /// Any object on the current page.
    Page,
}

impl PlanScope {
    /// The scope's name in the protocol.
    pub fn name(self) -> &'static str {
        match self {
            PlanScope::Selection => "selection",
            PlanScope::Page => "page",
        }
    }

    /// The scope named `text`, if it is one the protocol knows.
    pub fn parse(text: &str) -> Option<PlanScope> {
        match text {
            "selection" => Some(PlanScope::Selection),
            "page" => Some(PlanScope::Page),
            _ => None,
        }
    }
}

/// One action a plan step asks for, with its numbers already checked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanOp {
    /// Move the targets by `dx_mm` right and `dy_mm` down (mm, page
    /// origin at the top left).
    Move { dx_mm: f64, dy_mm: f64 },
    /// Scale the font size of the target texts by `factor` (+20% is 1.2).
    ScaleFont { factor: f64 },
}

/// One step of a plan as it arrives: candidate target aliases and the
/// action. The host binds the aliases to real ids later.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanStepSpec {
    pub ids: Vec<String>,
    pub op: PlanOp,
}

/// A plan as it arrives from a model or a local rule set, after the
/// structural checks of the protocol.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanSpec {
    pub schema: u64,
    /// Plan token, such as `p17`.
    pub plan: String,
    /// Session token the host chose.
    pub session: String,
    /// Page token the host chose, such as `pg1`.
    pub page: String,
    /// Drawing revision the plan was made at.
    pub revision: u64,
    /// The selection the plan was made for, by alias.
    pub selection: Vec<String>,
    pub scope: PlanScope,
    pub steps: Vec<PlanStepSpec>,
}

/// Why a plan was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// The text is not valid JSON.
    Json,
    /// A required field is missing.
    MissingField(&'static str),
    /// A field the protocol does not define was present.
    UnknownField(String),
    /// A field has the wrong JSON type.
    WrongType(&'static str),
    /// A field has a value the protocol does not allow.
    InvalidValue(&'static str),
    /// `schema` is not the supported version (1).
    UnsupportedSchema,
    /// A step's `op` is not supported.
    UnsupportedOp(String),
    /// A number is not finite.
    NonFinite(&'static str),
    /// A font factor is zero, negative or too large.
    InvalidFactor,
    /// A move with zero displacement.
    ZeroMove,
    /// The plan has no steps.
    NoSteps,
    /// More than [`MAX_STEPS`] steps.
    TooManySteps,
    /// More than [`MAX_TARGETS`] distinct targets.
    TooManyTargets,
    /// A step names no target.
    EmptyTargets,
    /// An alias appears twice in one target list.
    DuplicateTarget(String),
    /// An alias is not one the host offered (not on the page, not in the
    /// snapshot).
    UnknownTarget(String),
    /// The alias exists but lies outside the plan's scope (not in the
    /// selection for a selection plan, or not on the page).
    TargetOutOfScope(String),
    /// `scale_font` targets an object that is not text.
    UnsupportedTarget(String),
    /// The plan was made for another session.
    WrongSession,
    /// The plan was made for another page.
    WrongPage,
    /// The drawing changed since the plan was made.
    StaleRevision,
    /// The plan's declared selection is not the current selection.
    SelectionMismatch,
}

/// One object the host offers to a plan under a short alias.
#[derive(Debug, Clone, PartialEq)]
pub struct AliasEntry {
    pub alias: String,
    pub id: ShapeId,
    pub kind: ObjectKind,
    /// Whether the object is on the current page's own layers.
    pub on_page: bool,
}

/// The aliases the host offers for the current page and selection.
#[derive(Debug, Clone, PartialEq)]
pub struct AliasTable {
    entries: Vec<AliasEntry>,
    selection: Vec<String>,
}

impl AliasTable {
    /// Bind short aliases to the objects on the current page and in the
    /// current selection.
    ///
    /// Aliases are a kind letter and a counter in drawing order:
    /// `t` text, `r` rectangle, `e` ellipse, `p` polygon, `c` curve,
    /// `g` group, `f` clip frame, `b` bitmap, `s` other. The page's own
    /// objects (children of groups and clip frames included) come first;
    /// a selected object that is not on the page's layers (a master-layer
    /// object) still gets an alias so a selection plan can name it.
    pub fn take(app: &App) -> AliasTable {
        let mut entries: Vec<AliasEntry> = Vec::new();
        let mut counters: BTreeMap<char, usize> = BTreeMap::new();
        if let Ok(page) = app.doc().page(app.page) {
            for layer in &page.layers {
                for shape in &layer.shapes {
                    collect(shape, &mut entries, &mut counters);
                }
            }
        }
        let mut selection: Vec<String> = Vec::new();
        for id in app.selection.iter().copied() {
            if let Some(entry) = entries.iter().find(|e| e.id == id) {
                if !selection.contains(&entry.alias) {
                    selection.push(entry.alias.clone());
                }
                continue;
            }
            let Some(shape) = app.doc().find_shape(id) else {
                continue;
            };
            let kind = ObjectKind::of(&shape.kind);
            let alias = next_alias(kind, &mut counters);
            entries.push(AliasEntry {
                alias: alias.clone(),
                id,
                kind,
                on_page: false,
            });
            selection.push(alias);
        }
        AliasTable { entries, selection }
    }

    /// Every alias the host offers, in page order.
    pub fn entries(&self) -> &[AliasEntry] {
        &self.entries
    }

    /// The aliases of the objects selected right now, in selection order.
    pub fn selection(&self) -> &[String] {
        &self.selection
    }

    /// The entry of `alias`, if the host offers it.
    pub fn get(&self, alias: &str) -> Option<&AliasEntry> {
        self.entries.iter().find(|e| e.alias == alias)
    }

    /// The real object id of `alias`, if the host offers it.
    pub fn id_of(&self, alias: &str) -> Option<ShapeId> {
        self.get(alias).map(|e| e.id)
    }

    /// Whether `alias` is one of the objects selected right now.
    pub fn is_selected(&self, alias: &str) -> bool {
        self.selection.iter().any(|a| a == alias)
    }

    /// How many aliases the host offers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the host offers no alias at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The host's binding values a plan must agree with before it may run.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanContext {
    pub session: String,
    pub page: String,
    pub revision: u64,
    pub aliases: AliasTable,
}

impl PlanContext {
    /// Bind the context to the current drawing: the session token the
    /// host chose, the page token `pg<page number>` (the first page is
    /// `pg1`), the current revision, and the alias table of the page and
    /// the current selection.
    pub fn take(app: &App, session: &str) -> PlanContext {
        PlanContext {
            session: session.to_string(),
            page: format!("pg{}", app.page_index() + 1),
            revision: app.engine.revision(),
            aliases: AliasTable::take(app),
        }
    }
}

/// A plan whose aliases are bound to real object ids.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundPlan {
    /// The alias-level plan it was bound from.
    pub spec: PlanSpec,
    /// The steps with real ids, ready for `batch::execute`.
    pub steps: Vec<BatchStep>,
}

impl BoundPlan {
    /// The bound steps.
    pub fn steps(&self) -> &[BatchStep] {
        &self.steps
    }

    /// The distinct object ids the plan touches.
    pub fn target_ids(&self) -> BTreeSet<ShapeId> {
        batch::targets_of(&self.steps)
    }

    /// The bound steps, taking the plan apart.
    pub fn into_steps(self) -> Vec<BatchStep> {
        self.steps
    }

    /// Wrap the bound steps into an executable batch plan tied to `id`
    /// and `snapshot`; the A09/A10 rules (limits, one success per id,
    /// stale refusal, atomic rollback) then apply when it is executed.
    pub fn into_plan(
        self,
        id: u64,
        snapshot: SelectionSnapshot,
    ) -> Result<batch::Plan, batch::BatchError> {
        batch::Plan::new(id, snapshot, self.steps)
    }
}

/// Read a plan's JSON text strictly and check the protocol rules.
///
/// Unknown fields, missing fields, unknown operations, wrong types,
/// non-finite numbers, zero or negative font factors, a zero move, a
/// schema other than 1, an empty plan, more than 20 steps and more than
/// 200 distinct targets are refused; nothing is truncated. Target aliases
/// are only checked for shape here; whether the host offers them and
/// whether they are in scope is [`PlanSpec::bind`]'s part.
pub fn parse(json: &str) -> Result<PlanSpec, PlanError> {
    let value: Value = serde_json::from_str(json).map_err(|_| PlanError::Json)?;
    let map = value.as_object().ok_or(PlanError::WrongType("plan"))?;
    check_keys(
        map,
        &[
            "schema",
            "plan",
            "session",
            "page",
            "revision",
            "selection",
            "scope",
            "steps",
        ],
    )?;

    let schema_value = require(map, "schema")?;
    let schema = match schema_value.as_u64() {
        Some(n) => n,
        None if schema_value.is_number() => return Err(PlanError::UnsupportedSchema),
        None => return Err(PlanError::WrongType("schema")),
    };
    if schema != SCHEMA_VERSION {
        return Err(PlanError::UnsupportedSchema);
    }

    let plan = token_of(require(map, "plan")?, "plan")?.to_string();
    let session = token_of(require(map, "session")?, "session")?.to_string();
    let page = token_of(require(map, "page")?, "page")?.to_string();

    let revision_value = require(map, "revision")?;
    let revision = match revision_value.as_u64() {
        Some(n) => n,
        None if revision_value.is_number() => return Err(PlanError::InvalidValue("revision")),
        None => return Err(PlanError::WrongType("revision")),
    };

    let selection = parse_selection(require(map, "selection")?)?;
    let scope = PlanScope::parse(string_of(require(map, "scope")?, "scope")?)
        .ok_or(PlanError::InvalidValue("scope"))?;

    let steps_list = require(map, "steps")?
        .as_array()
        .ok_or(PlanError::WrongType("steps"))?;
    if steps_list.is_empty() {
        return Err(PlanError::NoSteps);
    }
    if steps_list.len() > MAX_STEPS {
        return Err(PlanError::TooManySteps);
    }
    let mut steps = Vec::with_capacity(steps_list.len());
    for item in steps_list {
        steps.push(parse_step(item)?);
    }

    let spec = PlanSpec {
        schema,
        plan,
        session,
        page,
        revision,
        selection,
        scope,
        steps,
    };
    spec.check()?;
    Ok(spec)
}

/// Parse and bind a plan's JSON text against the host context in one
/// call: the validator every local rule set and every model answer goes
/// through.
pub fn validate(json: &str, ctx: &PlanContext) -> Result<BoundPlan, PlanError> {
    parse(json)?.bind(ctx)
}

impl PlanSpec {
    /// The plan number a token like `p17` names, if it has that form.
    pub fn plan_number(&self) -> Option<u64> {
        self.plan
            .strip_prefix('p')
            .and_then(|rest| rest.parse().ok())
    }

    /// Check the protocol rules on the typed plan again, so a plan built
    /// in code is held to the same limits and ranges as one parsed from
    /// JSON.
    pub fn check(&self) -> Result<(), PlanError> {
        if self.schema != SCHEMA_VERSION {
            return Err(PlanError::UnsupportedSchema);
        }
        if !is_token(&self.plan) {
            return Err(PlanError::InvalidValue("plan"));
        }
        if !is_token(&self.session) {
            return Err(PlanError::InvalidValue("session"));
        }
        if !is_token(&self.page) {
            return Err(PlanError::InvalidValue("page"));
        }
        let mut selected: BTreeSet<&str> = BTreeSet::new();
        for alias in &self.selection {
            if !is_alias(alias) {
                return Err(PlanError::InvalidValue("selection"));
            }
            if !selected.insert(alias.as_str()) {
                return Err(PlanError::DuplicateTarget(alias.clone()));
            }
        }
        if self.steps.is_empty() {
            return Err(PlanError::NoSteps);
        }
        if self.steps.len() > MAX_STEPS {
            return Err(PlanError::TooManySteps);
        }
        let mut targets: BTreeSet<&str> = BTreeSet::new();
        for step in &self.steps {
            if step.ids.is_empty() {
                return Err(PlanError::EmptyTargets);
            }
            let mut in_step: BTreeSet<&str> = BTreeSet::new();
            for alias in &step.ids {
                if !is_alias(alias) {
                    return Err(PlanError::InvalidValue("ids"));
                }
                if !in_step.insert(alias.as_str()) {
                    return Err(PlanError::DuplicateTarget(alias.clone()));
                }
                targets.insert(alias.as_str());
            }
            match step.op {
                PlanOp::Move { dx_mm, dy_mm } => check_move(dx_mm, dy_mm)?,
                PlanOp::ScaleFont { factor } => check_factor(factor)?,
            }
        }
        if targets.len() > MAX_TARGETS {
            return Err(PlanError::TooManyTargets);
        }
        Ok(())
    }

    /// Bind the plan's aliases to real object ids and check it against
    /// the host context: the same session, page, revision and selection,
    /// and every target alias offered by the host and inside the plan's
    /// scope. `scale_font` may only target text objects.
    pub fn bind(&self, ctx: &PlanContext) -> Result<BoundPlan, PlanError> {
        self.check()?;
        if self.session != ctx.session {
            return Err(PlanError::WrongSession);
        }
        if self.page != ctx.page {
            return Err(PlanError::WrongPage);
        }
        if self.revision != ctx.revision {
            return Err(PlanError::StaleRevision);
        }
        let declared: BTreeSet<&str> = self.selection.iter().map(String::as_str).collect();
        let current: BTreeSet<&str> = ctx.aliases.selection().iter().map(String::as_str).collect();
        if declared != current {
            return Err(PlanError::SelectionMismatch);
        }

        let mut steps = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let mut ids = Vec::with_capacity(step.ids.len());
            for alias in &step.ids {
                let entry = ctx
                    .aliases
                    .get(alias)
                    .ok_or_else(|| PlanError::UnknownTarget(alias.clone()))?;
                let allowed = match self.scope {
                    PlanScope::Selection => ctx.aliases.is_selected(alias),
                    PlanScope::Page => entry.on_page,
                };
                if !allowed {
                    return Err(PlanError::TargetOutOfScope(alias.clone()));
                }
                if matches!(step.op, PlanOp::ScaleFont { .. }) && entry.kind != ObjectKind::Text {
                    return Err(PlanError::UnsupportedTarget(alias.clone()));
                }
                ids.push(entry.id);
            }
            let bound = match step.op {
                PlanOp::Move { dx_mm, dy_mm } => BatchStep::Move { ids, dx_mm, dy_mm },
                PlanOp::ScaleFont { factor } => BatchStep::ScaleFont { ids, factor },
            };
            steps.push(bound);
        }
        Ok(BoundPlan {
            spec: self.clone(),
            steps,
        })
    }
}

/// The kind letter and next counter of a new alias.
fn next_alias(kind: ObjectKind, counters: &mut BTreeMap<char, usize>) -> String {
    let letter = match kind {
        ObjectKind::Text => 't',
        ObjectKind::Rectangle => 'r',
        ObjectKind::Ellipse => 'e',
        ObjectKind::Polygon => 'p',
        ObjectKind::Curve => 'c',
        ObjectKind::Group => 'g',
        ObjectKind::ClipFrame => 'f',
        ObjectKind::Bitmap => 'b',
        ObjectKind::Other => 's',
    };
    let counter = counters.entry(letter).or_insert(0);
    *counter += 1;
    format!("{}{}", letter, *counter)
}

/// Add `shape` and its children to the alias table, in drawing order.
fn collect(shape: &Shape, entries: &mut Vec<AliasEntry>, counters: &mut BTreeMap<char, usize>) {
    let kind = ObjectKind::of(&shape.kind);
    let alias = next_alias(kind, counters);
    entries.push(AliasEntry {
        alias,
        id: shape.id,
        kind,
        on_page: true,
    });
    match &shape.kind {
        ShapeKind::Group { children } => {
            for child in children {
                collect(child, entries, counters);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            collect(frame.as_ref(), entries, counters);
            for child in contents {
                collect(child, entries, counters);
            }
        }
        _ => {}
    }
}

/// Refuse any key of `map` that is not in `allowed`.
fn check_keys(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), PlanError> {
    for key in map.keys() {
        if !allowed.iter().any(|a| *a == key.as_str()) {
            return Err(PlanError::UnknownField(key.clone()));
        }
    }
    Ok(())
}

/// The value of the required field `name`.
fn require<'a>(map: &'a Map<String, Value>, name: &'static str) -> Result<&'a Value, PlanError> {
    map.get(name).ok_or(PlanError::MissingField(name))
}

/// A JSON string field.
fn string_of<'a>(value: &'a Value, name: &'static str) -> Result<&'a str, PlanError> {
    value.as_str().ok_or(PlanError::WrongType(name))
}

/// A string field that must be a protocol token.
fn token_of<'a>(value: &'a Value, name: &'static str) -> Result<&'a str, PlanError> {
    let text = string_of(value, name)?;
    if !is_token(text) {
        return Err(PlanError::InvalidValue(name));
    }
    Ok(text)
}

/// A finite JSON number field.
fn number_of(value: &Value, name: &'static str) -> Result<f64, PlanError> {
    let number = value.as_f64().ok_or(PlanError::WrongType(name))?;
    if !number.is_finite() {
        return Err(PlanError::NonFinite(name));
    }
    Ok(number)
}

/// One step object: `op`, `ids` and the fields of its operation, nothing
/// else.
fn parse_step(value: &Value) -> Result<PlanStepSpec, PlanError> {
    let map = value.as_object().ok_or(PlanError::WrongType("steps"))?;
    let op = string_of(require(map, "op")?, "op")?;
    match op {
        "move" => {
            check_keys(map, &["op", "ids", "dx_mm", "dy_mm"])?;
            let ids = parse_ids(map)?;
            let dx_mm = number_of(require(map, "dx_mm")?, "dx_mm")?;
            let dy_mm = number_of(require(map, "dy_mm")?, "dy_mm")?;
            check_move(dx_mm, dy_mm)?;
            Ok(PlanStepSpec {
                ids,
                op: PlanOp::Move { dx_mm, dy_mm },
            })
        }
        "scale_font" => {
            check_keys(map, &["op", "ids", "factor"])?;
            let ids = parse_ids(map)?;
            let factor = number_of(require(map, "factor")?, "factor")?;
            check_factor(factor)?;
            Ok(PlanStepSpec {
                ids,
                op: PlanOp::ScaleFont { factor },
            })
        }
        other => Err(PlanError::UnsupportedOp(other.to_string())),
    }
}

/// The `ids` array of a step: at least one alias, none repeated.
fn parse_ids(map: &Map<String, Value>) -> Result<Vec<String>, PlanError> {
    let list = require(map, "ids")?
        .as_array()
        .ok_or(PlanError::WrongType("ids"))?;
    if list.is_empty() {
        return Err(PlanError::EmptyTargets);
    }
    let mut ids: Vec<String> = Vec::with_capacity(list.len());
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for item in list {
        let alias = item.as_str().ok_or(PlanError::WrongType("ids"))?;
        if !is_alias(alias) {
            return Err(PlanError::InvalidValue("ids"));
        }
        if !seen.insert(alias) {
            return Err(PlanError::DuplicateTarget(alias.to_string()));
        }
        ids.push(alias.to_string());
    }
    Ok(ids)
}

/// The header's `selection` array: aliases, none repeated.
fn parse_selection(value: &Value) -> Result<Vec<String>, PlanError> {
    let list = value
        .as_array()
        .ok_or(PlanError::WrongType("selection"))?;
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for item in list {
        let alias = item.as_str().ok_or(PlanError::WrongType("selection"))?;
        if !is_alias(alias) {
            return Err(PlanError::InvalidValue("selection"));
        }
        if !seen.insert(alias) {
            return Err(PlanError::DuplicateTarget(alias.to_string()));
        }
        out.push(alias.to_string());
    }
    Ok(out)
}

/// A move's displacement: finite, inside the distance limit, and not zero.
fn check_move(dx_mm: f64, dy_mm: f64) -> Result<(), PlanError> {
    if !dx_mm.is_finite() {
        return Err(PlanError::NonFinite("dx_mm"));
    }
    if !dy_mm.is_finite() {
        return Err(PlanError::NonFinite("dy_mm"));
    }
    if dx_mm.abs() > MAX_DISTANCE_MM {
        return Err(PlanError::InvalidValue("dx_mm"));
    }
    if dy_mm.abs() > MAX_DISTANCE_MM {
        return Err(PlanError::InvalidValue("dy_mm"));
    }
    if dx_mm == 0.0 && dy_mm == 0.0 {
        return Err(PlanError::ZeroMove);
    }
    Ok(())
}

/// A font-size factor: finite, above zero and within the B02 range.
fn check_factor(factor: f64) -> Result<(), PlanError> {
    if !factor.is_finite() {
        return Err(PlanError::NonFinite("factor"));
    }
    if !(factor > 0.0) || factor > MAX_FONT_FACTOR {
        return Err(PlanError::InvalidFactor);
    }
    Ok(())
}

/// A plan, session or page token: short printable ASCII without spaces.
fn is_token(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_TOKEN_LEN && text.chars().all(|c| c.is_ascii_graphic())
}

/// An object alias: letters, digits, `_` and `-`, at most
/// [`MAX_ALIAS_LEN`] bytes.
fn is_alias(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ALIAS_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A plan document built from its parts, for tests.
#[cfg(test)]
fn plan_json(
    session: &str,
    page: &str,
    revision: u64,
    selection: &str,
    scope: &str,
    steps: &str,
) -> String {
    format!(
        r#"{{"schema":1,"plan":"p17","session":"{session}","page":"{page}","revision":{revision},"selection":{selection},"scope":"{scope}","steps":{steps}}}"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "schema": 1, "plan": "p17", "session": "d2", "page": "pg1",
        "revision": 42, "selection": ["t1"], "scope": "selection",
        "steps": [
            {"op":"move", "ids":["t1"], "dx_mm":0, "dy_mm":-3},
            {"op":"scale_font", "ids":["t1"], "factor":1.2}
        ]
    }"#;

    fn entry(alias: &str, id: u64, kind: ObjectKind, on_page: bool) -> AliasEntry {
        AliasEntry {
            alias: alias.to_string(),
            id: ShapeId(id),
            kind,
            on_page,
        }
    }

    fn table(entries: Vec<AliasEntry>, selection: &[&str]) -> AliasTable {
        AliasTable {
            entries,
            selection: selection.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn context(aliases: AliasTable) -> PlanContext {
        PlanContext {
            session: "d2".to_string(),
            page: "pg1".to_string(),
            revision: 42,
            aliases,
        }
    }

    /// t1: a text in the selection; r1: a rectangle on the page but not
    /// selected; t2: an object off the page (not offered by the page).
    fn sample_context() -> PlanContext {
        context(table(
            vec![
                entry("t1", 1, ObjectKind::Text, true),
                entry("r1", 2, ObjectKind::Rectangle, true),
                entry("t2", 3, ObjectKind::Text, false),
            ],
            &["t1"],
        ))
    }

    /// The specification's sample passes and binds to real ids.
    #[test]
    fn the_specification_sample_passes() {
        let ctx = sample_context();
        let bound = validate(SAMPLE, &ctx).expect("the sample is valid");
        assert_eq!(bound.spec.schema, 1);
        assert_eq!(bound.spec.plan, "p17");
        assert_eq!(bound.spec.plan_number(), Some(17));
        assert_eq!(bound.spec.scope, PlanScope::Selection);
        assert_eq!(bound.steps().len(), 2);
        assert_eq!(
            bound.steps()[0],
            BatchStep::Move {
                ids: vec![ShapeId(1)],
                dx_mm: 0.0,
                dy_mm: -3.0
            }
        );
        assert_eq!(
            bound.steps()[1],
            BatchStep::ScaleFont {
                ids: vec![ShapeId(1)],
                factor: 1.2
            }
        );
        assert_eq!(bound.target_ids(), BTreeSet::from([ShapeId(1)]));

        let spec = parse(SAMPLE).expect("parsed");
        assert_eq!(spec.steps.len(), 2);
        assert_eq!(spec.steps[0].ids, vec!["t1".to_string()]);
        assert_eq!(
            spec.steps[0].op,
            PlanOp::Move {
                dx_mm: 0.0,
                dy_mm: -3.0
            }
        );
        assert_eq!(spec.steps[1].op, PlanOp::ScaleFont { factor: 1.2 });
        assert_eq!(spec.selection, vec!["t1".to_string()]);
    }

    /// Unknown operations, unknown fields and missing fields are refused.
    #[test]
    fn unknown_operations_and_fields_are_refused() {
        let ctx = sample_context();
        let op = SAMPLE.replace(r#""op":"move""#, r#""op":"delete""#);
        assert_eq!(
            validate(&op, &ctx).unwrap_err(),
            PlanError::UnsupportedOp("delete".to_string())
        );

        let top = SAMPLE.replace(r#""schema": 1,"#, r#""schema": 1, "note": "hi","#);
        assert_eq!(
            validate(&top, &ctx).unwrap_err(),
            PlanError::UnknownField("note".to_string())
        );
        let step = SAMPLE.replace(r#""dy_mm":-3}"#, r#""dy_mm":-3, "color":"red"}"#);
        assert_eq!(
            validate(&step, &ctx).unwrap_err(),
            PlanError::UnknownField("color".to_string())
        );
        let mixed = SAMPLE.replace(r#""factor":1.2"#, r#""factor":1.2, "dx_mm":0"#);
        assert_eq!(
            validate(&mixed, &ctx).unwrap_err(),
            PlanError::UnknownField("dx_mm".to_string())
        );

        let missing = SAMPLE.replace(r#""session": "d2", "#, "");
        assert_eq!(
            validate(&missing, &ctx).unwrap_err(),
            PlanError::MissingField("session")
        );
        let no_ids = SAMPLE.replace(r#""ids":["t1"], "dx_mm":0"#, r#""dx_mm":0"#);
        assert_eq!(
            validate(&no_ids, &ctx).unwrap_err(),
            PlanError::MissingField("ids")
        );
        let no_factor = SAMPLE.replace(r#", "factor":1.2"#, "");
        assert_eq!(
            validate(&no_factor, &ctx).unwrap_err(),
            PlanError::MissingField("factor")
        );
        let no_dy = SAMPLE.replace(r#", "dy_mm":-3"#, "");
        assert_eq!(
            validate(&no_dy, &ctx).unwrap_err(),
            PlanError::MissingField("dy_mm")
        );
    }

    /// Only protocol version 1 is understood.
    #[test]
    fn unsupported_schema_versions_are_refused() {
        let ctx = sample_context();
        let v2 = SAMPLE.replace(r#""schema": 1"#, r#""schema": 2"#);
        assert_eq!(
            validate(&v2, &ctx).unwrap_err(),
            PlanError::UnsupportedSchema
        );
        let v0 = SAMPLE.replace(r#""schema": 1"#, r#""schema": 0"#);
        assert_eq!(
            validate(&v0, &ctx).unwrap_err(),
            PlanError::UnsupportedSchema
        );
        let text = SAMPLE.replace(r#""schema": 1"#, r#""schema": "1""#);
        assert_eq!(
            validate(&text, &ctx).unwrap_err(),
            PlanError::WrongType("schema")
        );
        let none = SAMPLE.replace(r#""schema": 1, "#, "");
        assert_eq!(
            validate(&none, &ctx).unwrap_err(),
            PlanError::MissingField("schema")
        );
    }

    /// Targets outside the snapshot, outside the page, outside the scope
    /// or of the wrong type are refused; the host binding values must
    /// match.
    #[test]
    fn targets_outside_the_snapshot_or_page_are_refused() {
        let ctx = sample_context();
        let steps = |ids: &str| format!(r#"[{{"op":"move","ids":{ids},"dx_mm":1,"dy_mm":0}}]"#);

        // On the page but not in the selection: refused for a selection plan.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", &steps(r#"["r1"]"#));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::TargetOutOfScope("r1".to_string())
        );
        // Not on the page at all: an unknown alias.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", &steps(r#"["t9"]"#));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::UnknownTarget("t9".to_string())
        );
        // A page-scoped plan may target r1, but not an object off the page.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "page", &steps(r#"["r1"]"#));
        assert!(validate(&json, &ctx).is_ok());
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "page", &steps(r#"["t2"]"#));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::TargetOutOfScope("t2".to_string())
        );
        // scale_font only applies to text.
        let scale = r#"[{"op":"scale_font","ids":["r1"],"factor":1.2}]"#;
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "page", scale);
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::UnsupportedTarget("r1".to_string())
        );
        // The header selection must be the current selection.
        let json = plan_json(
            "d2",
            "pg1",
            42,
            r#"["t1","r1"]"#,
            "page",
            &steps(r#"["r1"]"#),
        );
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::SelectionMismatch
        );
        let json = plan_json("d2", "pg1", 42, r#"[]"#, "page", &steps(r#"["r1"]"#));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::SelectionMismatch
        );
        // The session, page and revision bind the plan to the host.
        let json = plan_json("zz", "pg1", 42, r#"["t1"]"#, "selection", &steps(r#"["t1"]"#));
        assert_eq!(validate(&json, &ctx).unwrap_err(), PlanError::WrongSession);
        let json = plan_json("d2", "pg2", 42, r#"["t1"]"#, "selection", &steps(r#"["t1"]"#));
        assert_eq!(validate(&json, &ctx).unwrap_err(), PlanError::WrongPage);
        let json = plan_json("d2", "pg1", 41, r#"["t1"]"#, "selection", &steps(r#"["t1"]"#));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::StaleRevision
        );
        // The right binding passes.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", &steps(r#"["t1"]"#));
        assert!(validate(&json, &ctx).is_ok());
    }

    /// More than 20 steps or more than 200 distinct targets are refused,
    /// never truncated; the limits themselves are accepted.
    #[test]
    fn oversized_plans_are_refused_not_truncated() {
        let step = r#"{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}"#;

        let ctx = sample_context();
        let steps21 = format!("[{}]", vec![step; MAX_STEPS + 1].join(","));
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", &steps21);
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::TooManySteps
        );
        let steps20 = format!("[{}]", vec![step; MAX_STEPS].join(","));
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", &steps20);
        assert!(validate(&json, &ctx).is_ok());

        let mut entries: Vec<AliasEntry> = (0..=MAX_TARGETS)
            .map(|i| entry(&format!("a{i}"), i as u64 + 10, ObjectKind::Text, true))
            .collect();
        entries.push(entry("t1", 1, ObjectKind::Text, true));
        let ctx = context(table(entries, &["t1"]));
        let build = |last_take: usize| -> String {
            let mut steps: Vec<String> = Vec::new();
            let mut next = 0usize;
            for index in 0..MAX_STEPS {
                let take = if index + 1 == MAX_STEPS { last_take } else { 10 };
                let ids: Vec<String> = (0..take)
                    .map(|_| {
                        let alias = format!("\"a{next}\"");
                        next += 1;
                        alias
                    })
                    .collect();
                steps.push(format!(
                    "{{\"op\":\"move\",\"ids\":[{}],\"dx_mm\":1,\"dy_mm\":0}}",
                    ids.join(",")
                ));
            }
            format!("[{}]", steps.join(","))
        };
        // 20 steps, 201 distinct targets: refused.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "page", &build(11));
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::TooManyTargets
        );
        // 20 steps, 200 distinct targets: accepted.
        let json = plan_json("d2", "pg1", 42, r#"["t1"]"#, "page", &build(10));
        assert!(validate(&json, &ctx).is_ok());
    }

    /// Non-finite numbers, out-of-range moves and bad font factors are
    /// refused, whether they come from JSON or from a plan built in code.
    #[test]
    fn non_finite_out_of_range_and_zero_numbers_are_refused() {
        let ctx = sample_context();
        let with_steps =
            |steps: &str| plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", steps);

        // An overflowing JSON number is refused by the JSON reader or by
        // the finite check, never let through as infinity.
        let big = r#"[{"op":"scale_font","ids":["t1"],"factor":1e999}]"#;
        assert!(matches!(
            validate(&with_steps(big), &ctx),
            Err(PlanError::Json) | Err(PlanError::NonFinite("factor"))
        ));
        let big = r#"[{"op":"move","ids":["t1"],"dx_mm":1e999,"dy_mm":0}]"#;
        assert!(matches!(
            validate(&with_steps(big), &ctx),
            Err(PlanError::Json) | Err(PlanError::NonFinite("dx_mm"))
        ));

        // Negative, zero and too large font factors.
        for factor in ["-1.2", "0", "11.5"] {
            let steps = format!(r#"[{{"op":"scale_font","ids":["t1"],"factor":{factor}}}]"#);
            assert_eq!(
                validate(&with_steps(&steps), &ctx).unwrap_err(),
                PlanError::InvalidFactor,
                "{factor}"
            );
        }
        for factor in ["1.2", "11", "0.5"] {
            let steps = format!(r#"[{{"op":"scale_font","ids":["t1"],"factor":{factor}}}]"#);
            assert!(validate(&with_steps(&steps), &ctx).is_ok(), "{factor}");
        }

        // A move that moves nothing, and moves past the distance limit.
        let zero = r#"[{"op":"move","ids":["t1"],"dx_mm":0,"dy_mm":0}]"#;
        assert_eq!(
            validate(&with_steps(zero), &ctx).unwrap_err(),
            PlanError::ZeroMove
        );
        let far = format!(
            r#"[{{"op":"move","ids":["t1"],"dx_mm":{},"dy_mm":0}}]"#,
            MAX_DISTANCE_MM + 1.0
        );
        assert_eq!(
            validate(&with_steps(&far), &ctx).unwrap_err(),
            PlanError::InvalidValue("dx_mm")
        );
        let far = format!(
            r#"[{{"op":"move","ids":["t1"],"dx_mm":0,"dy_mm":{}}}]"#,
            -(MAX_DISTANCE_MM + 1.0)
        );
        assert_eq!(
            validate(&with_steps(&far), &ctx).unwrap_err(),
            PlanError::InvalidValue("dy_mm")
        );

        // A plan built in code is held to the same rules.
        let mut spec = parse(SAMPLE).expect("parsed");
        spec.steps[1].op = PlanOp::ScaleFont { factor: f64::NAN };
        assert_eq!(spec.bind(&ctx).unwrap_err(), PlanError::NonFinite("factor"));
        let mut spec = parse(SAMPLE).expect("parsed");
        spec.steps[0].op = PlanOp::Move {
            dx_mm: f64::INFINITY,
            dy_mm: -3.0,
        };
        assert_eq!(spec.bind(&ctx).unwrap_err(), PlanError::NonFinite("dx_mm"));
        let mut spec = parse(SAMPLE).expect("parsed");
        spec.steps[0].op = PlanOp::Move {
            dx_mm: 0.0,
            dy_mm: f64::NEG_INFINITY,
        };
        assert_eq!(spec.bind(&ctx).unwrap_err(), PlanError::NonFinite("dy_mm"));
        let mut spec = parse(SAMPLE).expect("parsed");
        spec.steps[0].op = PlanOp::Move {
            dx_mm: MAX_DISTANCE_MM * 2.0,
            dy_mm: 0.0,
        };
        assert_eq!(
            spec.bind(&ctx).unwrap_err(),
            PlanError::InvalidValue("dx_mm")
        );
        let mut spec = parse(SAMPLE).expect("parsed");
        spec.steps[1].op = PlanOp::ScaleFont { factor: -1.2 };
        assert_eq!(spec.bind(&ctx).unwrap_err(), PlanError::InvalidFactor);
    }

    /// Malformed JSON, wrong types and invalid alias syntax are refused.
    #[test]
    fn malformed_plans_are_refused() {
        assert_eq!(parse("not json").unwrap_err(), PlanError::Json);
        assert_eq!(parse("[]").unwrap_err(), PlanError::WrongType("plan"));
        assert_eq!(parse("{}").unwrap_err(), PlanError::MissingField("schema"));

        let steps = |steps: &str| plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", steps);
        assert_eq!(
            parse(&plan_json("d2", "pg1", 42, r#"["t1"]"#, "selection", "[]")).unwrap_err(),
            PlanError::NoSteps
        );
        let bad_scope = plan_json(
            "d2",
            "pg1",
            42,
            r#"["t1"]"#,
            "document",
            r#"[{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}]"#,
        );
        assert_eq!(
            parse(&bad_scope).unwrap_err(),
            PlanError::InvalidValue("scope")
        );
        let bad_ids = r#"[{"op":"move","ids":"t1","dx_mm":1,"dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(bad_ids)).unwrap_err(),
            PlanError::WrongType("ids")
        );
        let no_ids = r#"[{"op":"move","ids":[],"dx_mm":1,"dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(no_ids)).unwrap_err(),
            PlanError::EmptyTargets
        );
        let twice = r#"[{"op":"move","ids":["t1","t1"],"dx_mm":1,"dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(twice)).unwrap_err(),
            PlanError::DuplicateTarget("t1".to_string())
        );
        let bad_alias = r#"[{"op":"move","ids":["t 1"],"dx_mm":1,"dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(bad_alias)).unwrap_err(),
            PlanError::InvalidValue("ids")
        );
        let bad_number = r#"[{"op":"move","ids":["t1"],"dx_mm":"1","dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(bad_number)).unwrap_err(),
            PlanError::WrongType("dx_mm")
        );
        let bad_step = r#"["move"]"#;
        assert_eq!(
            parse(&steps(bad_step)).unwrap_err(),
            PlanError::WrongType("steps")
        );
        let no_op = r#"[{"ids":["t1"],"dx_mm":1,"dy_mm":0}]"#;
        assert_eq!(
            parse(&steps(no_op)).unwrap_err(),
            PlanError::MissingField("op")
        );
        let steps_object = r#"{"op":"move"}"#;
        assert_eq!(
            parse(&steps(steps_object)).unwrap_err(),
            PlanError::WrongType("steps")
        );
        let dup_selection = plan_json(
            "d2",
            "pg1",
            42,
            r#"["t1","t1"]"#,
            "selection",
            r#"[{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}]"#,
        );
        assert_eq!(
            parse(&dup_selection).unwrap_err(),
            PlanError::DuplicateTarget("t1".to_string())
        );

        let base = r#"{"schema":1,"plan":"p17","session":"d2","page":"pg1","revision":42,"selection":["t1"],"scope":"selection","steps":[{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}]}"#;
        assert_eq!(
            parse(&base.replace("42", "4.5")).unwrap_err(),
            PlanError::InvalidValue("revision")
        );
        assert_eq!(
            parse(&base.replace("42", "-1")).unwrap_err(),
            PlanError::InvalidValue("revision")
        );
        assert_eq!(
            parse(&base.replace("42", r#""42""#)).unwrap_err(),
            PlanError::WrongType("revision")
        );
        assert_eq!(
            parse(&base.replace("p17", "p 17")).unwrap_err(),
            PlanError::InvalidValue("plan")
        );
        assert_eq!(
            parse(&base.replace(r#""plan":"p17""#, r#""plan":17"#)).unwrap_err(),
            PlanError::WrongType("plan")
        );
        let no_steps = base.replace(
            r#","steps":[{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}]"#,
            "",
        );
        assert_eq!(
            parse(&no_steps).unwrap_err(),
            PlanError::MissingField("steps")
        );
        assert!(parse(base).is_ok());
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Point;

    fn text(app: &mut App, size: f64) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", size)],
            origin: Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn font_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    /// The host binds aliases to real ids and page tokens, and the
    /// sample plan (move then scale_font) runs as one batch on the text.
    #[test]
    fn the_sample_plan_binds_to_the_text_and_runs_as_one_batch() {
        let mut app = App::headless();
        let text = text(&mut app, 24.0);
        let rect = rect(&mut app);
        app.select(vec![text]);
        let ctx = PlanContext::take(&app, "d2");
        assert_eq!(ctx.page, "pg1");
        assert_eq!(ctx.aliases.id_of("t1"), Some(text));
        assert_eq!(ctx.aliases.id_of("r1"), Some(rect));
        assert_eq!(ctx.aliases.selection().len(), 1);
        assert_eq!(ctx.aliases.selection()[0].as_str(), "t1");
        assert!(ctx.aliases.is_selected("t1"));
        assert!(!ctx.aliases.is_selected("r1"));
        assert_eq!(ctx.aliases.len(), 2);

        let json = format!(
            r#"{{"schema":1,"plan":"p17","session":"d2","page":"pg1","revision":{},"selection":["t1"],"scope":"selection","steps":[{{"op":"move","ids":["t1"],"dx_mm":0,"dy_mm":-3}},{{"op":"scale_font","ids":["t1"],"factor":1.2}}]}}"#,
            ctx.revision
        );
        let bound = validate(&json, &ctx).expect("a valid plan");
        assert_eq!(bound.steps().len(), 2);
        assert_eq!(
            bound.steps()[0],
            BatchStep::Move {
                ids: vec![text],
                dx_mm: 0.0,
                dy_mm: -3.0
            }
        );
        assert_eq!(
            bound.steps()[1],
            BatchStep::ScaleFont {
                ids: vec![text],
                factor: 1.2
            }
        );

        let before = app.doc().shape_on_page(text).expect("text").bounds();
        let plan = bound
            .into_plan(17, SelectionSnapshot::take(&app))
            .expect("a batch plan");
        assert_eq!(batch::execute(&mut app, &plan), Ok(1));
        assert!(
            (font_size(&app, text) - 28.8).abs() < 1e-6,
            "{}",
            font_size(&app, text)
        );
        let after = app.doc().shape_on_page(text).expect("text").bounds();
        assert!(
            after.y0 <= before.y0 - 3.0 + 0.01,
            "the text moved up 3 mm: {} -> {}",
            before.y0,
            after.y0
        );

        // One undo restores the position and the font size, one redo
        // applies the whole plan again.
        app.undo();
        assert!((font_size(&app, text) - 24.0).abs() < 1e-6);
        let restored = app.doc().shape_on_page(text).expect("text").bounds();
        assert!(close(restored.y0, before.y0));
        assert!(close(restored.x0, before.x0));
        app.redo();
        assert!((font_size(&app, text) - 28.8).abs() < 1e-6);
    }

    /// On a real drawing, an alias outside the selection or off the page
    /// is refused, and a changed selection or revision makes the plan
    /// stale.
    #[test]
    fn aliases_outside_the_selection_or_page_are_refused_on_a_real_drawing() {
        let mut app = App::headless();
        let text = text(&mut app, 24.0);
        let rect = rect(&mut app);
        app.select(vec![text]);
        let ctx = PlanContext::take(&app, "d2");
        let move_steps = |ids: &str| format!(r#"[{{"op":"move","ids":{ids},"dx_mm":1,"dy_mm":0}}]"#);

        // r1 is on the page but not selected.
        let json = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            r#"["t1"]"#,
            "selection",
            &move_steps(r#"["r1"]"#),
        );
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::TargetOutOfScope("r1".to_string())
        );
        // t9 is not offered at all.
        let json = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            r#"["t1"]"#,
            "selection",
            &move_steps(r#"["t9"]"#),
        );
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::UnknownTarget("t9".to_string())
        );
        // A page-scoped plan may target the rectangle, but cannot scale
        // its font: only text has a font size.
        let json = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            r#"["t1"]"#,
            "page",
            &move_steps(r#"["r1"]"#),
        );
        assert!(validate(&json, &ctx).is_ok());
        let scale = r#"[{"op":"scale_font","ids":["r1"],"factor":1.2}]"#;
        let json = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            r#"["t1"]"#,
            "page",
            scale,
        );
        assert_eq!(
            validate(&json, &ctx).unwrap_err(),
            PlanError::UnsupportedTarget("r1".to_string())
        );

        // The selection changed: the old header no longer matches.
        app.select(vec![text, rect]);
        let ctx2 = PlanContext::take(&app, "d2");
        assert_eq!(ctx2.aliases.selection().len(), 2);
        let json = plan_json(
            "d2",
            &ctx2.page,
            ctx2.revision,
            r#"["t1"]"#,
            "selection",
            &move_steps(r#"["t1"]"#),
        );
        assert_eq!(
            validate(&json, &ctx2).unwrap_err(),
            PlanError::SelectionMismatch
        );
        // With both selected, a selection plan may move the rectangle.
        let json = plan_json(
            "d2",
            &ctx2.page,
            ctx2.revision,
            r#"["t1","r1"]"#,
            "selection",
            &move_steps(r#"["r1"]"#),
        );
        let bound = validate(&json, &ctx2).expect("r1 is selected now");
        assert_eq!(bound.steps().len(), 1);
        assert_eq!(
            bound.steps()[0],
            BatchStep::Move {
                ids: vec![rect],
                dx_mm: 1.0,
                dy_mm: 0.0
            }
        );
        // scale_font on the selected text is fine.
        let json = plan_json(
            "d2",
            &ctx2.page,
            ctx2.revision,
            r#"["t1","r1"]"#,
            "selection",
            r#"[{"op":"scale_font","ids":["t1"],"factor":1.2}]"#,
        );
        assert!(validate(&json, &ctx2).is_ok());

        // The drawing changed after the plan was made: the host binds the
        // new revision, so the old plan is stale.
        app.run(tracedraw_core::Command::SetTitle {
            title: "changed".to_string(),
        });
        let ctx3 = PlanContext::take(&app, "d2");
        assert_ne!(ctx3.revision, ctx2.revision);
        let json = plan_json(
            "d2",
            &ctx3.page,
            ctx2.revision,
            r#"["t1","r1"]"#,
            "selection",
            &move_steps(r#"["t1"]"#),
        );
        assert_eq!(
            validate(&json, &ctx3).unwrap_err(),
            PlanError::StaleRevision
        );
    }
}
