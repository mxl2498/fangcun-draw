//! The target guard (A06): before a plan runs, say which selected objects
//! cannot be edited and exactly why, never lumping every failure under
//! "permission denied" (spec: 源码接入与权限诊断).
//!
//! Rules carried over from the specification:
//! - An empty selection is a reason of its own. The guard never widens the
//!   scope to the page on its own (spec: 绝不因空选区自动扩大范围).
//! - Lock and visibility are checked on the object and on the layer that
//!   holds it (spec table: 锁定层), and group and clip-frame ancestry are
//!   reported separately from locks (spec table: 组、剪裁关系).
//! - A mixed selection with blockers never silently drops the blocked
//!   objects and applies to the rest: the whole batch is refused until the
//!   blockers are resolved, and the blocking objects are listed (T03:
//!   指明阻断对象，整批零修改).

use crate::app::App;
use crate::assistant::snapshot::ObjectKind;
use crate::i18n::{tr, trf};
use std::path::Path;
use tracedraw_core::document::{Layer, Shape, ShapeKind};
use tracedraw_core::ShapeId;

/// How the guard treats targets nested inside groups or clip frames.
/// Plain transforms of a whole group allow groups but not loose children;
/// a strict edit of selected objects allows neither by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GuardPolicy {
    pub allow_group_members: bool,
    pub allow_clip_members: bool,
}

impl GuardPolicy {
    /// A policy that allows group and clip-frame members as `Warn` notices
    /// rather than blockers (for operations that explicitly support them).
    pub fn permissive() -> Self {
        Self {
            allow_group_members: true,
            allow_clip_members: true,
        }
    }
}

/// Whether an issue stops the batch or only informs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardSeverity {
    Block,
    Warn,
}

/// Why a target (or the whole batch) cannot be edited as asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardReason {
    EmptySelection,
    ObjectLocked,
    LayerLocked,
    Hidden,
    LayerHidden,
    ReadOnly,
    GroupMember,
    ClipMember,
}

impl GuardReason {
    /// The language-file key for this reason.
    pub fn key(self) -> &'static str {
        match self {
            GuardReason::EmptySelection => "assistant.guard_empty_selection",
            GuardReason::ObjectLocked => "assistant.guard_object_locked",
            GuardReason::LayerLocked => "assistant.guard_layer_locked",
            GuardReason::Hidden => "assistant.guard_hidden",
            GuardReason::LayerHidden => "assistant.guard_layer_hidden",
            GuardReason::ReadOnly => "assistant.guard_read_only",
            GuardReason::GroupMember => "assistant.guard_group_member",
            GuardReason::ClipMember => "assistant.guard_clip_member",
        }
    }

    /// The severity of this reason under `policy`.
    pub fn severity(self, policy: &GuardPolicy) -> GuardSeverity {
        match self {
            GuardReason::GroupMember if policy.allow_group_members => GuardSeverity::Warn,
            GuardReason::ClipMember if policy.allow_clip_members => GuardSeverity::Warn,
            _ => GuardSeverity::Block,
        }
    }
}

/// One issue found on one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardIssue {
    pub reason: GuardReason,
    pub severity: GuardSeverity,
    /// The layer's name for layer reasons, so the user knows which layer
    /// to unlock or show.
    pub layer: Option<String>,
}

impl GuardIssue {
    /// The reason in the user's language, with the layer name filled in.
    pub fn message(&self) -> String {
        let layer = self.layer.as_deref().unwrap_or("");
        trf(self.reason.key(), &[("layer", layer)])
    }
}

/// What is true of one selected object before the guard looks at it.
/// Kept as plain data so every rule is tested without a window.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetFacts {
    pub id: ShapeId,
    pub name: Option<String>,
    pub kind: ObjectKind,
    pub locked: bool,
    pub layer_locked: bool,
    pub layer_name: Option<String>,
    pub visible: bool,
    pub layer_visible: bool,
    pub in_group: bool,
    pub in_clip: bool,
}

/// The guard's finding on one selected object.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectGuard {
    pub id: ShapeId,
    pub name: Option<String>,
    pub kind: ObjectKind,
    pub issues: Vec<GuardIssue>,
}

impl ObjectGuard {
    /// Whether any of this object's issues blocks the batch.
    pub fn blocks(&self) -> bool {
        self.issues
            .iter()
            .any(|i| i.severity == GuardSeverity::Block)
    }

    /// How the object is named to the user: its name, or its kind.
    pub fn label(&self) -> String {
        match self.name.as_deref().filter(|n| !n.trim().is_empty()) {
            Some(name) => name.to_string(),
            None => tr(self.kind.name()),
        }
    }
}

/// The guard's answer for a whole selection.
#[derive(Debug, Clone, PartialEq)]
pub struct GuardReport {
    /// Whether the drawing's source is read-only (a read-only file on disk).
    pub read_only: bool,
    /// How many objects were examined.
    pub total: usize,
    /// Every object examined, with its issues (empty for clean objects).
    pub objects: Vec<ObjectGuard>,
}

impl GuardReport {
    /// Whether the selection was empty when checked.
    pub fn is_empty_selection(&self) -> bool {
        self.total == 0
    }

    /// Whether the batch may be applied now. False on an empty selection,
    /// a read-only source, or any blocked object. Never widens the scope
    /// to the page and never drops blocked objects to run on the rest.
    pub fn can_apply(&self) -> bool {
        self.total > 0 && !self.read_only && self.blocked_count() == 0
    }

    /// How many objects have at least one blocking issue.
    pub fn blocked_count(&self) -> usize {
        self.objects.iter().filter(|o| o.blocks()).count()
    }

    /// The ids of objects without blockers, for diagnostics or a manual
    /// "select the editable ones" follow-up. Applying to only these
    /// automatically is forbidden (T03).
    pub fn clean_ids(&self) -> Vec<ShapeId> {
        self.objects
            .iter()
            .filter(|o| !o.blocks())
            .map(|o| o.id)
            .collect()
    }

    /// A short summary line for the panel.
    pub fn headline(&self) -> String {
        if self.total == 0 {
            return tr(GuardReason::EmptySelection.key());
        }
        if self.read_only {
            return tr(GuardReason::ReadOnly.key());
        }
        let blocked = self.blocked_count();
        if blocked > 0 {
            return trf(
                "assistant.guard_blocked_count",
                &[("n", &blocked.to_string())],
            );
        }
        trf(
            "assistant.guard_ready_count",
            &[("n", &self.total.to_string())],
        )
    }
}

/// Check one object's plain facts against `policy`, in a stable order.
pub fn inspect_target(facts: &TargetFacts, policy: &GuardPolicy) -> Vec<GuardIssue> {
    let mut out = Vec::new();
    let mut push = |reason: GuardReason, layer: Option<&str>| {
        out.push(GuardIssue {
            reason,
            severity: reason.severity(policy),
            layer: layer.map(str::to_string),
        });
    };
    if facts.locked {
        push(GuardReason::ObjectLocked, None);
    }
    if facts.layer_locked {
        push(GuardReason::LayerLocked, facts.layer_name.as_deref());
    }
    if !facts.visible {
        push(GuardReason::Hidden, None);
    }
    if !facts.layer_visible {
        push(GuardReason::LayerHidden, facts.layer_name.as_deref());
    }
    if facts.in_group {
        push(GuardReason::GroupMember, None);
    }
    if facts.in_clip {
        push(GuardReason::ClipMember, None);
    }
    out
}

/// Build a report from already gathered facts. Pure, so tests need no App.
pub fn check_facts(
    objects: Vec<TargetFacts>,
    read_only: bool,
    policy: &GuardPolicy,
) -> GuardReport {
    let total = objects.len();
    let objects = objects
        .iter()
        .map(|facts| ObjectGuard {
            id: facts.id,
            name: facts.name.clone(),
            kind: facts.kind,
            issues: inspect_target(facts, policy),
        })
        .collect();
    GuardReport {
        read_only,
        total,
        objects,
    }
}

fn target_facts(app: &App, layers: &[&Layer], shape: &Shape) -> TargetFacts {
    let layer = layer_holding(layers, shape.id);
    let mut in_group = false;
    let mut in_clip = false;
    for aid in app.doc().ancestors(shape.id) {
        if let Some(ancestor) = app.doc().find_shape(aid) {
            match &ancestor.kind {
                ShapeKind::Group { .. } => in_group = true,
                ShapeKind::ClipFrame { .. } => in_clip = true,
                _ => {}
            }
        }
    }
    TargetFacts {
        id: shape.id,
        name: shape.name.clone(),
        kind: ObjectKind::of(&shape.kind),
        locked: shape.locked,
        layer_locked: layer.is_some_and(|l| l.locked),
        layer_name: layer.map(|l| l.name.clone()),
        visible: shape.visible,
        layer_visible: layer.is_none_or(|l| l.visible),
        in_group,
        in_clip,
    }
}

/// Check the App's current selection. Reads state only; changes nothing.
pub fn check_app(app: &App, policy: &GuardPolicy) -> GuardReport {
    let read_only = source_file_read_only(app.file.as_deref());
    let layers: Vec<&Layer> = app.doc().layers_for_page(app.page).unwrap_or_default();
    let selected = app.selected_rc();
    let facts: Vec<TargetFacts> = selected
        .iter()
        .map(|shape| target_facts(app, &layers, shape))
        .collect();
    check_facts(facts, read_only, policy)
}

/// Check specific objects by id, reading state only: for a plan whose
/// targets are not the current selection (a page-scoped plan), lock and
/// visibility are still checked on each object and on the layer holding
/// it, exactly as [`check_app`] does for the selection.
pub fn check_ids(app: &App, ids: &[ShapeId], policy: &GuardPolicy) -> GuardReport {
    let read_only = source_file_read_only(app.file.as_deref());
    let layers: Vec<&Layer> = app.doc().layers_for_page(app.page).unwrap_or_default();
    let mut facts = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(shape) = app.doc().find_shape(*id) {
            facts.push(target_facts(app, &layers, shape));
        }
    }
    check_facts(facts, read_only, policy)
}

/// Whether the file on disk that the drawing came from is marked
/// read-only. A new unsaved drawing (`None`) is not read-only: it can be
/// edited and saved to a new file.
pub fn source_file_read_only(path: Option<&Path>) -> bool {
    path.and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.permissions().readonly())
        .unwrap_or(false)
}

/// The layer among `layers` (including master layers shown on the page)
/// that holds `id`, directly on the layer or nested in groups or clip
/// frames. `None` when the object is not on these layers.
pub fn layer_holding<'a>(layers: &[&'a Layer], id: ShapeId) -> Option<&'a Layer> {
    layers
        .iter()
        .copied()
        .find(|layer| layer.shapes.iter().any(|s| shape_tree_has(s, id)))
}

fn shape_tree_has(shape: &Shape, id: ShapeId) -> bool {
    if shape.id == id {
        return true;
    }
    match &shape.kind {
        ShapeKind::Group { children } => children.iter().any(|c| shape_tree_has(c, id)),
        ShapeKind::ClipFrame { frame, contents } => {
            shape_tree_has(frame, id) || contents.iter().any(|c| shape_tree_has(c, id))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::LayerId;

    fn facts(id: u64) -> TargetFacts {
        TargetFacts {
            id: ShapeId(id),
            name: None,
            kind: ObjectKind::Rectangle,
            locked: false,
            layer_locked: false,
            layer_name: Some("Layer 1".to_string()),
            visible: true,
            layer_visible: true,
            in_group: false,
            in_clip: false,
        }
    }

    fn reasons(report: &GuardReport, id: u64) -> Vec<GuardReason> {
        report
            .objects
            .iter()
            .find(|o| o.id == ShapeId(id))
            .expect("object in report")
            .issues
            .iter()
            .map(|i| i.reason)
            .collect()
    }

    #[test]
    fn an_empty_selection_is_blocked_and_never_expands_scope() {
        let report = check_facts(vec![], false, &GuardPolicy::default());
        assert!(report.is_empty_selection());
        assert_eq!(report.total, 0);
        assert!(!report.can_apply());
        assert_eq!(report.blocked_count(), 0);
        assert!(report.clean_ids().is_empty());
    }

    #[test]
    fn each_blocker_has_its_own_reason_and_layer_name() {
        let policy = GuardPolicy::default();
        let mut locked = facts(1);
        locked.locked = true;
        assert_eq!(inspect_target(&locked, &policy).len(), 1);
        assert_eq!(
            inspect_target(&locked, &policy)[0].reason,
            GuardReason::ObjectLocked
        );
        assert_eq!(
            inspect_target(&locked, &policy)[0].severity,
            GuardSeverity::Block
        );

        let mut layer_locked = facts(2);
        layer_locked.layer_locked = true;
        let issues = inspect_target(&layer_locked, &policy);
        assert_eq!(issues[0].reason, GuardReason::LayerLocked);
        assert_eq!(issues[0].layer.as_deref(), Some("Layer 1"));

        let mut hidden = facts(3);
        hidden.visible = false;
        assert_eq!(
            inspect_target(&hidden, &policy)[0].reason,
            GuardReason::Hidden
        );

        let mut layer_hidden = facts(4);
        layer_hidden.layer_visible = false;
        let issues = inspect_target(&layer_hidden, &policy);
        assert_eq!(issues[0].reason, GuardReason::LayerHidden);
        assert_eq!(issues[0].layer.as_deref(), Some("Layer 1"));
    }

    #[test]
    fn several_blockers_on_one_object_are_all_listed() {
        let mut f = facts(9);
        f.locked = true;
        f.layer_locked = true;
        f.visible = false;
        f.layer_visible = false;
        let issues = inspect_target(&f, &GuardPolicy::default());
        let found: Vec<GuardReason> = issues.iter().map(|i| i.reason).collect();
        assert_eq!(
            found,
            vec![
                GuardReason::ObjectLocked,
                GuardReason::LayerLocked,
                GuardReason::Hidden,
                GuardReason::LayerHidden,
            ]
        );
    }

    #[test]
    fn read_only_blocks_the_batch_even_when_every_object_is_clean() {
        let report = check_facts(vec![facts(1), facts(2)], true, &GuardPolicy::default());
        assert!(!report.can_apply());
        assert_eq!(report.clean_ids(), vec![ShapeId(1), ShapeId(2)]);
        assert_eq!(report.blocked_count(), 0);
    }

    #[test]
    fn group_and_clip_members_give_reasons_and_follow_policy() {
        let mut g = facts(1);
        g.in_group = true;
        let mut c = facts(2);
        c.in_clip = true;

        let strict = check_facts(vec![g.clone(), c.clone()], false, &GuardPolicy::default());
        assert_eq!(reasons(&strict, 1), vec![GuardReason::GroupMember]);
        assert_eq!(reasons(&strict, 2), vec![GuardReason::ClipMember]);
        assert!(!strict.can_apply());
        assert_eq!(strict.blocked_count(), 2);

        let open = check_facts(vec![g, c], false, &GuardPolicy::permissive());
        assert!(open.can_apply());
        assert_eq!(open.blocked_count(), 0);
        assert_eq!(open.objects[0].issues[0].severity, GuardSeverity::Warn);
    }

    #[test]
    fn mixed_selection_with_one_locked_object_blocks_the_whole_batch() {
        let mut bad = facts(2);
        bad.locked = true;
        let report = check_facts(vec![facts(1), bad], false, &GuardPolicy::default());
        assert!(
            !report.can_apply(),
            "T03: never apply to only the clean subset"
        );
        assert_eq!(report.blocked_count(), 1);
        assert_eq!(report.clean_ids(), vec![ShapeId(1)]);
        assert_eq!(reasons(&report, 2), vec![GuardReason::ObjectLocked]);
    }

    #[test]
    fn layer_holding_finds_nested_shapes_in_groups_and_clip_frames() {
        let inner = Shape::new(
            ShapeId(21),
            ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 5.0, 5.0),
                radius: 0.0,
                corners: None,
            },
        );
        let group = Shape::new(
            ShapeId(20),
            ShapeKind::Group {
                children: vec![inner.clone()],
            },
        );
        let frame = Shape::new(
            ShapeId(31),
            ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        let clip = Shape::new(
            ShapeId(30),
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![inner.clone()],
            },
        );
        let mut layer = Layer::new(LayerId(1), "Layer A");
        layer.locked = true;
        layer.shapes = vec![group, clip];

        let layers = vec![&layer];
        let found = layer_holding(&layers, ShapeId(21)).expect("nested shape found on layer");
        assert_eq!(found.id, LayerId(1));
        assert!(found.locked);
        assert!(layer_holding(&layers, ShapeId(20)).is_some());
        assert!(layer_holding(&layers, ShapeId(999)).is_none());
    }

    #[test]
    fn source_file_read_only_tracks_the_file_permission_bit() {
        assert!(!source_file_read_only(None));
        let path = std::env::temp_dir().join(format!("fc-guard-ro-{}.txt", std::process::id()));
        std::fs::write(&path, b"guard").expect("write temp file");
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("set readonly");
        assert!(source_file_read_only(Some(&path)));
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).expect("clear readonly");
        assert!(!source_file_read_only(Some(&path)));
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Command;

    fn app_with_rect() -> (App, ShapeId) {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        (app, id)
    }

    fn object_issues(app: &App) -> Vec<GuardReason> {
        check_app(app, &GuardPolicy::default()).objects[0]
            .issues
            .iter()
            .map(|i| i.reason)
            .collect()
    }

    #[test]
    fn headless_empty_selection_is_reported_and_refused() {
        let app = App::headless();
        let report = check_app(&app, &GuardPolicy::default());
        assert_eq!(report.total, 0);
        assert!(!report.can_apply());
    }

    #[test]
    fn a_clean_selected_rectangle_passes() {
        let (app, id) = app_with_rect();
        let report = check_app(&app, &GuardPolicy::default());
        assert_eq!(report.total, 1);
        assert!(report.objects[0].issues.is_empty());
        assert!(report.can_apply());
        assert_eq!(report.clean_ids(), vec![id]);
    }

    #[test]
    fn locking_after_selection_is_caught_by_the_guard() {
        let (mut app, id) = app_with_rect();
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        let report = check_app(&app, &GuardPolicy::default());
        assert!(!report.can_apply());
        assert_eq!(object_issues(&app), vec![GuardReason::ObjectLocked]);
    }

    #[test]
    fn hiding_after_selection_is_caught_by_the_guard() {
        let (mut app, id) = app_with_rect();
        app.run(Command::SetVisible {
            shapes: vec![id],
            visible: false,
        });
        assert_eq!(object_issues(&app), vec![GuardReason::Hidden]);
    }

    #[test]
    fn layer_lock_and_layer_hide_are_caught_with_the_layer_name() {
        let (mut app, id) = app_with_rect();
        let layer = app.active_layer().expect("active layer");

        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        let report = check_app(&app, &GuardPolicy::default());
        assert!(!report.can_apply());
        let issue = &report.objects[0].issues[0];
        assert_eq!(issue.reason, GuardReason::LayerLocked);
        assert!(issue.layer.is_some());

        app.run(Command::SetLayerLocked {
            layer,
            locked: false,
        });
        app.run(Command::SetLayerVisible {
            layer,
            visible: false,
        });
        assert_eq!(object_issues(&app), vec![GuardReason::LayerHidden]);
    }

    #[test]
    fn selecting_a_whole_group_is_not_a_group_member_block() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a");
        let b = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(40.0, 10.0, 60.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("b");
        app.run(Command::Group { shapes: vec![a, b] });
        let group_id = app
            .doc()
            .layers_for_page(app.page)
            .expect("layers")
            .iter()
            .flat_map(|l| l.shapes.iter())
            .find(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .map(|s| s.id)
            .expect("group exists");
        app.select(vec![group_id]);
        let report = check_app(&app, &GuardPolicy::default());
        assert!(report.can_apply(), "selecting the whole group is allowed");
    }
}
