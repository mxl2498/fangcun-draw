//! Smart selection (E19, issue #189): find the objects of the current
//! page that share a property with a reference object.
//!
//! Four conditions, one pure function each:
//! - [`same_fill_color`]: the same fill (a solid colour, no fill, or an
//!   identical gradient, pattern, texture, mesh or procedural fill);
//! - [`same_font_size`]: text whose largest span is the same size, in
//!   points, within [`FONT_SIZE_TOLERANCE_PT`];
//! - [`same_layer`]: the selectable objects of the layer holding the
//!   reference;
//! - [`same_kind`]: objects of the same kind ([`ObjectKind`]: rectangle,
//!   ellipse, text, group and so on).
//!
//! Every function takes the `&App` and the id of the reference object and
//! returns the matching ids in the drawing's order, without changing the
//! document, its history, the selection or the save state. The rules all
//! four share:
//!
//! - Only the current page is searched (`app.page`), in drawing order:
//!   the layers `Document::layers_for_page` gives (master layers behind,
//!   page layers, master layers in front), each layer's shapes bottom to
//!   top, a container before its contents.
//! - A candidate is selectable only when its layer is visible and
//!   unlocked, neither it nor any container holding it is hidden or
//!   locked, and it is not a group or clip frame that holds a locked
//!   object (the rules of Select All and core Select Same); locked and
//!   hidden objects, and anything inside them, are never listed.
//! - The reference must itself be a selectable, comparable object of the
//!   current page. If it is missing, on another page, hidden, locked,
//!   inside a hidden or locked object or layer, or not comparable for the
//!   condition (a group or clip frame for [`same_fill_color`], anything
//!   but a text with a finite font size for [`same_font_size`]), the
//!   result is empty.
//! - A selectable reference always satisfies its own condition, so a
//!   non-empty result always contains it, and an empty result means the
//!   reference could not be used.
//! - A matched group or clip frame stands for its contents: once it is
//!   listed, nothing inside it is listed on its own, and a container
//!   holding the reference is never listed beside the reference. A
//!   result therefore never holds an object together with one of its
//!   ancestors or descendants.
//! - A clip frame is visited through its `contents`; the `frame` shape
//!   inside it is not a candidate, as in core `Select Same`.

use crate::app::App;
use crate::assistant::snapshot::ObjectKind;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::{LayerId, ShapeId};

pub(crate) mod preview;

/// How far a text's font size may be from the reference's and still
/// count as the same size, in points (inclusive).
pub const FONT_SIZE_TOLERANCE_PT: f64 = 0.01;

/// One of the four smart-selection conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartSelectCondition {
    /// [`same_fill_color`].
    FillColor,
    /// [`same_font_size`].
    FontSize,
    /// [`same_layer`].
    Layer,
    /// [`same_kind`].
    Kind,
}

impl SmartSelectCondition {
    /// The four conditions, in the order a panel may offer them.
    pub const ALL: [SmartSelectCondition; 4] = [
        SmartSelectCondition::FillColor,
        SmartSelectCondition::FontSize,
        SmartSelectCondition::Layer,
        SmartSelectCondition::Kind,
    ];

    /// Run the condition for `reference`.
    pub fn matching(self, app: &App, reference: ShapeId) -> Vec<ShapeId> {
        match self {
            SmartSelectCondition::FillColor => same_fill_color(app, reference),
            SmartSelectCondition::FontSize => same_font_size(app, reference),
            SmartSelectCondition::Layer => same_layer(app, reference),
            SmartSelectCondition::Kind => same_kind(app, reference),
        }
    }
}

/// Every selectable object on the current page whose fill is the same as
/// `reference`'s, in drawing order.
///
/// Fills are compared as whole values, without a tolerance:
/// - a solid fill matches a solid fill of the very same colour (colour
///   model and components; no conversion or closeness);
/// - no fill (`Fill::None`) matches objects without a fill;
/// - a gradient (fountain), pattern, texture, mesh or procedural fill
///   matches only an identical fill of the same kind, never a solid
///   colour, even one equal to one of its stops.
///
/// Transparency (`Shape::opacity`), outlines and blend modes are not
/// part of the comparison. Groups and clip frames have no fill of their
/// own: they are never listed and cannot serve as the reference, though
/// the objects inside them are compared normally.
///
/// Returns an empty vector when `reference` is not a selectable object of
/// the current page as described in the module documentation.
pub fn same_fill_color(app: &App, reference: ShapeId) -> Vec<ShapeId> {
    let candidates = selectable_objects(app);
    let Some(wanted) = candidates
        .iter()
        .find(|c| c.shape.id == reference && !is_container(c.shape))
        .map(|c| &c.shape.fill)
    else {
        return Vec::new();
    };
    candidates
        .iter()
        .filter(|c| !is_container(c.shape) && &c.shape.fill == wanted)
        .map(|c| c.shape.id)
        .collect()
}

/// Every selectable text on the current page whose font size is the same
/// as `reference`'s, in drawing order.
///
/// A text's font size is the largest `size_pt` among its spans (the same
/// measure the selection snapshot uses); spans with a non-finite size are
/// ignored. Sizes within [`FONT_SIZE_TOLERANCE_PT`] (0.01 pt, inclusive)
/// count as equal; the font family, weight and the text itself are not
/// compared. Objects that are not text never match, and neither does a
/// text with no span of a finite size.
///
/// Returns an empty vector when `reference` is not a selectable text of
/// the current page with a finite font size.
pub fn same_font_size(app: &App, reference: ShapeId) -> Vec<ShapeId> {
    let candidates = selectable_objects(app);
    let Some(wanted) = candidates
        .iter()
        .find(|c| c.shape.id == reference)
        .and_then(|c| font_size_pt(c.shape))
    else {
        return Vec::new();
    };
    candidates
        .iter()
        .filter(|c| {
            font_size_pt(c.shape)
                .is_some_and(|size| (size - wanted).abs() <= FONT_SIZE_TOLERANCE_PT + 1e-9)
        })
        .map(|c| c.shape.id)
        .collect()
}

/// Every selectable object on the current page that lies on the same
/// layer as `reference`, in drawing order.
///
/// An object's layer is the layer holding its outermost group or clip
/// frame (itself for a top-level object), so objects inside a group
/// belong to the group's layer. A matched group or clip frame stands for
/// its contents, and a container holding `reference` is left out:
/// - for a top-level reference, the result is the layer's selectable
///   top-level objects (what Select All would take from that layer);
/// - for a reference inside a group or clip frame, the containers holding
///   it are omitted, and the reference, its siblings and the layer's other
///   selectable objects are listed (the contents of other matched
///   containers still stay with their container).
///
/// Returns an empty vector when `reference` is not a selectable object of
/// the current page (for example when its layer is hidden or locked).
pub fn same_layer(app: &App, reference: ShapeId) -> Vec<ShapeId> {
    let candidates = selectable_objects(app);
    let Some((layer, reference_ancestors)) = candidates
        .iter()
        .find(|c| c.shape.id == reference)
        .map(|c| (c.layer, c.ancestors.clone()))
    else {
        return Vec::new();
    };
    let mut matched_containers: Vec<ShapeId> = Vec::new();
    let mut out: Vec<ShapeId> = Vec::new();
    for candidate in &candidates {
        if candidate.layer != layer {
            continue;
        }
        if reference_ancestors.contains(&candidate.shape.id)
            || candidate
                .ancestors
                .iter()
                .any(|id| matched_containers.contains(id))
        {
            continue;
        }
        if is_container(candidate.shape) {
            matched_containers.push(candidate.shape.id);
        }
        out.push(candidate.shape.id);
    }
    out
}

/// Every selectable object on the current page of the same kind as
/// `reference`, in drawing order.
///
/// The kind is [`ObjectKind::of`]: rectangle, ellipse, polygon, curve,
/// text, group, clip frame or bitmap; everything else (tables, symbol
/// instances and any later kind) shares `ObjectKind::Other`. Artistic and
/// paragraph text are both `ObjectKind::Text`, and every path is
/// `ObjectKind::Curve`.
///
/// A matched group or clip frame stands for its contents, so a container
/// of the same kind inside a listed container is not listed on its own; a
/// container holding `reference` is left out in place of the reference
/// itself, so the reference is listed and what it holds is not.
///
/// Returns an empty vector when `reference` is not a selectable object of
/// the current page.
pub fn same_kind(app: &App, reference: ShapeId) -> Vec<ShapeId> {
    let candidates = selectable_objects(app);
    let Some((kind, reference_ancestors)) = candidates
        .iter()
        .find(|c| c.shape.id == reference)
        .map(|c| (ObjectKind::of(&c.shape.kind), c.ancestors.clone()))
    else {
        return Vec::new();
    };
    let mut matched_containers: Vec<ShapeId> = Vec::new();
    let mut out: Vec<ShapeId> = Vec::new();
    for candidate in &candidates {
        if ObjectKind::of(&candidate.shape.kind) != kind {
            continue;
        }
        if reference_ancestors.contains(&candidate.shape.id)
            || candidate
                .ancestors
                .iter()
                .any(|id| matched_containers.contains(id))
        {
            continue;
        }
        if is_container(candidate.shape) {
            matched_containers.push(candidate.shape.id);
        }
        out.push(candidate.shape.id);
    }
    out
}

/// One selectable object met on the page walk.
struct Candidate<'a> {
    /// The object itself.
    shape: &'a Shape,
    /// The layer holding the top-level object it lies on (or is).
    layer: LayerId,
    /// The groups and clip frames holding it, outermost first.
    ancestors: Vec<ShapeId>,
}

/// Whether `shape` is a group or clip frame: a container that has no fill
/// or text of its own.
fn is_container(shape: &Shape) -> bool {
    matches!(
        shape.kind,
        ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. }
    )
}

/// Walk the current page and collect its selectable objects in drawing
/// order.
fn selectable_objects(app: &App) -> Vec<Candidate<'_>> {
    let doc = app.doc();
    let Ok(layers) = doc.layers_for_page(app.page) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for layer in layers {
        if !layer.visible || layer.locked {
            continue;
        }
        let mut ancestors = Vec::new();
        for shape in &layer.shapes {
            collect(shape, layer.id, &mut ancestors, &mut out);
        }
    }
    out
}

/// Collect `shape` and what it holds when it is selectable: neither it
/// nor an enclosing container is hidden or locked, and it is not a
/// container holding a locked object (the unlocked contents of such a
/// container are still walked).
fn collect<'a>(
    shape: &'a Shape,
    layer: LayerId,
    ancestors: &mut Vec<ShapeId>,
    out: &mut Vec<Candidate<'a>>,
) {
    if !shape.visible || shape.locked {
        return;
    }
    if !crate::select_similar::holds_locked(shape) {
        out.push(Candidate {
            shape,
            layer,
            ancestors: ancestors.clone(),
        });
    }
    ancestors.push(shape.id);
    match &shape.kind {
        ShapeKind::Group { children } => {
            for child in children {
                collect(child, layer, ancestors, out);
            }
        }
        ShapeKind::ClipFrame { contents, .. } => {
            for child in contents {
                collect(child, layer, ancestors, out);
            }
        }
        _ => {}
    }
    ancestors.pop();
}

/// The font size of a text: the largest finite `size_pt` of its spans, or
/// `None` when `shape` is not a text or has no finite size.
fn font_size_pt(shape: &Shape) -> Option<f64> {
    let ShapeKind::Text { spans, .. } = &shape.kind else {
        return None;
    };
    let mut largest: Option<f64> = None;
    for span in spans {
        if span.size_pt.is_finite() && largest.is_none_or(|best| span.size_pt > best) {
            largest = Some(span.size_pt);
        }
    }
    largest
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{Color, Command, Fill, Point, Rect, Shape, ShapeKind, TextSpan};

    fn red() -> Color {
        Color::rgb8(230, 20, 20)
    }

    fn blue() -> Color {
        Color::rgb8(20, 20, 230)
    }

    fn solid(color: Color) -> Fill {
        Fill::Solid(color)
    }

    fn rect(app: &mut App, x: f64, fill: Fill) -> ShapeId {
        app.new_shape_styled(
            ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 10.0, 20.0),
                radius: 0.0,
                corners: None,
            },
            |shape| shape.fill = fill,
        )
        .expect("a rectangle")
    }

    fn ellipse(app: &mut App, x: f64, fill: Fill) -> ShapeId {
        app.new_shape_styled(
            ShapeKind::Ellipse {
                rect: Rect::new(x, 10.0, x + 10.0, 20.0),
                arc: None,
            },
            |shape| shape.fill = fill,
        )
        .expect("an ellipse")
    }

    fn text(app: &mut App, x: f64, spans: Vec<TextSpan>) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans,
            origin: Point::new(x, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    /// Select `first` and `second` and group them; the new group's id.
    fn group(app: &mut App, first: ShapeId, second: ShapeId) -> ShapeId {
        app.select(vec![first, second]);
        app.group_selection();
        *app.selection.first().expect("a group")
    }

    #[test]
    fn preview_extends_the_first_reference_without_selecting_parents_twice() {
        use preview::Preview;
        use SmartSelectCondition::*;
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, solid(red()));
        let b = rect(&mut app, 30.0, solid(blue()));
        let c = ellipse(&mut app, 50.0, solid(red()));
        let group = group(&mut app, b, c);
        let d = rect(&mut app, 70.0, solid(red()));
        app.select(vec![a, b]);
        let plan = Preview::new(&app, FillColor);
        assert_eq!(plan.additions, vec![c, d]);
        assert!(plan.all);
        assert_eq!(Preview::new(&app, Layer).additions, vec![c, d]);
        assert_eq!(Preview::new(&app, Kind).additions, vec![d]);
        assert!(!Preview::new(&app, FontSize).available);
        assert_eq!(app.selection, vec![a, b]);
        assert!(plan.apply(&mut app));
        assert_eq!(app.selection, vec![a, b, c, d]);
        assert!(!plan.apply(&mut app));
        app.select(vec![a, group]);
        assert_eq!(Preview::new(&app, FillColor).additions, vec![d]);
    }

    #[test]
    fn preview_keeps_matching_sibling_groups_beside_a_selected_child() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, Fill::None);
        let b = rect(&mut app, 30.0, Fill::None);
        let reference = group(&mut app, a, b);
        let c = rect(&mut app, 50.0, Fill::None);
        let d = rect(&mut app, 70.0, Fill::None);
        let sibling = group(&mut app, c, d);
        let selected = rect(&mut app, 90.0, Fill::None);
        group(&mut app, selected, sibling);
        app.select(vec![reference, selected]);
        let plan = preview::Preview::new(&app, SmartSelectCondition::Kind);
        assert_eq!(plan.additions, vec![sibling]);
        assert!(plan.apply(&mut app));
        assert_eq!(app.selection, vec![reference, selected, sibling]);
    }

    #[test]
    fn preview_rechecks_focus_clip_scope_and_document_before_applying() {
        use preview::Preview;
        use SmartSelectCondition::Kind;
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, solid(red()));
        let b = rect(&mut app, 30.0, solid(red()));
        let g = group(&mut app, a, b);
        let c = rect(&mut app, 50.0, solid(red()));
        app.select(vec![a]);
        let plan = Preview::new(&app, Kind);
        assert_eq!(plan.additions, vec![b, c]);
        app.focus.push(g);
        assert!(!plan.apply(&mut app));
        assert_eq!(Preview::new(&app, Kind).additions, vec![b]);
        app.focus.clear();
        app.clip_frame_edit = Some((c, Default::default()));
        assert!(!plan.apply(&mut app));
        app.clip_frame_edit = None;
        app.select(vec![b]);
        assert!(!plan.apply(&mut app));
        app.select(vec![a]);
        app.run(Command::SetLocked {
            shapes: vec![c],
            locked: true,
        });
        assert!(!plan.apply(&mut app));
        assert_eq!(app.selection, vec![a]);
    }

    #[test]
    fn preview_respects_active_layer_and_preserves_dirty_document_history() {
        use preview::Preview;
        use SmartSelectCondition::FontSize;
        let mut app = App::headless();
        let label = || vec![TextSpan::new("Hello", "Arial", 12.0)];
        let a = text(&mut app, 10.0, label());
        let first = app.active_layer();
        app.run(Command::AddLayer {
            page: app.page,
            name: "Second".into(),
        });
        app.picked_layer = app.page_layers().last().map(|layer| layer.id);
        let b = text(&mut app, 30.0, label());
        app.picked_layer = first;
        app.settings.edit_across_layers = true;
        app.select(vec![a]);
        let plan = Preview::new(&app, FontSize);
        assert_eq!(plan.additions, vec![b]);
        app.settings.edit_across_layers = false;
        assert!(!plan.apply(&mut app));
        assert!(Preview::new(&app, FontSize).additions.is_empty());
        app.settings.edit_across_layers = true;
        let before = app.doc().clone();
        let history = app.engine.history_labels();
        let revision = app.engine.revision();
        assert!(app.engine.is_dirty());
        assert!(plan.apply(&mut app));
        assert_eq!(app.selection, vec![a, b]);
        assert!(app.engine.is_dirty());
        assert_eq!(app.doc(), &before);
        assert_eq!(app.engine.history_labels(), history);
        assert_eq!(app.engine.revision(), revision);
    }

    #[test]
    fn same_fill_color_matches_equal_solid_fills_only() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, solid(red()));
        let b = ellipse(&mut app, 30.0, solid(red()));
        let c = rect(&mut app, 50.0, solid(blue()));
        let none = rect(&mut app, 70.0, Fill::None);
        let same = rect(&mut app, 90.0, solid(red()));
        let locked = rect(&mut app, 110.0, solid(red()));
        let hidden = rect(&mut app, 130.0, solid(red()));
        app.run(Command::SetLocked {
            shapes: vec![locked],
            locked: true,
        });
        app.run(Command::SetVisible {
            shapes: vec![hidden],
            visible: false,
        });
        app.select(vec![a]);
        app.engine.mark_saved();
        let revision = app.engine.revision();
        let before = app.doc().clone();

        assert_eq!(same_fill_color(&app, a), vec![a, b, same]);
        assert_eq!(same_fill_color(&app, c), vec![c]);
        assert_eq!(same_fill_color(&app, none), vec![none]);
        // A reference that is locked, hidden or gone cannot be used.
        assert_eq!(same_fill_color(&app, locked), Vec::<ShapeId>::new());
        assert_eq!(same_fill_color(&app, hidden), Vec::<ShapeId>::new());
        assert_eq!(
            same_fill_color(&app, ShapeId(999_999)),
            Vec::<ShapeId>::new()
        );
        // The query ignores the selection and leaves everything as it was.
        app.select(Vec::new());
        assert_eq!(same_fill_color(&app, a), vec![a, b, same]);
        assert_eq!(app.selection, Vec::<ShapeId>::new());
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.doc(), &before);
        assert!(!app.engine.is_dirty());
    }

    #[test]
    fn gradients_and_unfilled_objects_compare_only_with_the_same_fill() {
        let mut app = App::headless();
        let warm = Fill::linear(red(), Color::WHITE, 0.0);
        let warm_again = Fill::linear(red(), Color::WHITE, 0.0);
        let turned = Fill::linear(red(), Color::WHITE, 90.0);
        let red_rect = rect(&mut app, 10.0, solid(red()));
        let warm_a = rect(&mut app, 30.0, warm);
        let warm_b = ellipse(&mut app, 50.0, warm_again);
        let turned_gradient = rect(&mut app, 70.0, turned);
        let unfilled = rect(&mut app, 90.0, Fill::None);
        let unfilled_ellipse = ellipse(&mut app, 110.0, Fill::None);

        // A solid colour equal to the first stop is not the gradient.
        assert_eq!(same_fill_color(&app, red_rect), vec![red_rect]);
        assert_eq!(same_fill_color(&app, warm_a), vec![warm_a, warm_b]);
        assert_eq!(
            same_fill_color(&app, turned_gradient),
            vec![turned_gradient]
        );
        assert_eq!(
            same_fill_color(&app, unfilled),
            vec![unfilled, unfilled_ellipse]
        );
    }

    #[test]
    fn fill_skips_containers_but_matches_leaves_inside_them() {
        let mut app = App::headless();
        let unfilled = rect(&mut app, 10.0, Fill::None);
        let red_a = rect(&mut app, 30.0, solid(red()));
        let red_b = ellipse(&mut app, 50.0, solid(red()));
        let inner_group = group(&mut app, red_a, red_b);
        let unfilled_child = rect(&mut app, 70.0, Fill::None);
        let red_c = rect(&mut app, 90.0, solid(red()));
        let leaf_group = group(&mut app, unfilled_child, red_c);
        let outer_group = group(&mut app, inner_group, leaf_group);

        // Drawing order: unfilled, outer_group(inner_group(red_a, red_b),
        // leaf_group(unfilled_child, red_c)).
        assert_eq!(
            same_fill_color(&app, unfilled),
            vec![unfilled, unfilled_child]
        );
        assert_eq!(same_fill_color(&app, red_a), vec![red_a, red_b, red_c]);
        // A group has no fill of its own, so it cannot be the reference.
        assert_eq!(same_fill_color(&app, inner_group), Vec::<ShapeId>::new());
        assert_eq!(same_fill_color(&app, leaf_group), Vec::<ShapeId>::new());
        assert_eq!(same_fill_color(&app, outer_group), Vec::<ShapeId>::new());
    }

    #[test]
    fn same_font_size_uses_the_largest_span_within_a_tolerance() {
        let mut app = App::headless();
        let title = text(&mut app, 10.0, vec![TextSpan::new("Title", "Arial", 24.0)]);
        let mixed = text(
            &mut app,
            30.0,
            vec![
                TextSpan::new("Small", "Arial", 12.0),
                TextSpan::new("Large", "Arial", 24.0),
            ],
        );
        let edge = text(
            &mut app,
            50.0,
            vec![TextSpan::new("Edge", "Georgia", 24.01)],
        );
        let close = text(
            &mut app,
            70.0,
            vec![TextSpan::new("Close", "Georgia", 24.005)],
        );
        let other = text(&mut app, 90.0, vec![TextSpan::new("Body", "Arial", 24.03)]);
        let small = text(&mut app, 110.0, vec![TextSpan::new("Note", "Arial", 12.0)]);
        let no_size = text(
            &mut app,
            130.0,
            vec![TextSpan::new("Broken", "Arial", f64::NAN)],
        );
        let empty = text(&mut app, 150.0, Vec::new());
        let shape = rect(&mut app, 170.0, solid(red()));
        let locked = text(
            &mut app,
            190.0,
            vec![TextSpan::new("Locked", "Arial", 24.0)],
        );
        let hidden = text(
            &mut app,
            210.0,
            vec![TextSpan::new("Hidden", "Arial", 24.0)],
        );
        app.run(Command::SetLocked {
            shapes: vec![locked],
            locked: true,
        });
        app.run(Command::SetVisible {
            shapes: vec![hidden],
            visible: false,
        });

        let expected = vec![title, mixed, edge, close];
        assert_eq!(same_font_size(&app, title), expected);
        assert_eq!(same_font_size(&app, mixed), expected);
        assert_eq!(same_font_size(&app, close), expected);
        assert_eq!(same_font_size(&app, edge), expected);
        assert_eq!(same_font_size(&app, other), vec![other]);
        assert_eq!(same_font_size(&app, small), vec![small]);
        // Not a text, no spans, no finite size or not selectable: nothing.
        assert_eq!(same_font_size(&app, shape), Vec::<ShapeId>::new());
        assert_eq!(same_font_size(&app, empty), Vec::<ShapeId>::new());
        assert_eq!(same_font_size(&app, no_size), Vec::<ShapeId>::new());
        assert_eq!(same_font_size(&app, locked), Vec::<ShapeId>::new());
        assert_eq!(same_font_size(&app, hidden), Vec::<ShapeId>::new());
    }

    #[test]
    fn same_layer_lists_the_selectable_objects_of_that_layer_only() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, solid(red()));
        let t = text(&mut app, 30.0, vec![TextSpan::new("First", "Arial", 12.0)]);
        let child_a = rect(&mut app, 50.0, solid(blue()));
        let child_b = rect(&mut app, 70.0, solid(blue()));
        let g = group(&mut app, child_a, child_b);
        let top_after = ellipse(&mut app, 90.0, solid(red()));

        app.engine
            .run(&Command::AddLayer {
                page: app.page,
                name: "Second".into(),
            })
            .expect("a second layer");
        let second_layer = app
            .doc()
            .page(app.page)
            .expect("the page")
            .layers
            .last()
            .expect("the new layer")
            .id;
        app.picked_layer = Some(second_layer);
        let b = rect(&mut app, 110.0, solid(red()));
        let c = ellipse(&mut app, 130.0, solid(red()));

        // First layer in drawing order: a, t, g (child_a, child_b), top_after.
        let first_layer = vec![a, t, g, top_after];
        assert_eq!(same_layer(&app, a), first_layer);
        assert_eq!(same_layer(&app, top_after), first_layer);
        assert_eq!(same_layer(&app, g), first_layer);
        // The second layer holds only b and c.
        assert_eq!(same_layer(&app, b), vec![b, c]);
        assert_eq!(same_layer(&app, c), vec![b, c]);
        // A nested reference belongs to the layer of its outer group; the
        // group holding it is left out so the reference itself is listed.
        assert_eq!(
            same_layer(&app, child_a),
            vec![a, t, child_a, child_b, top_after]
        );
    }

    #[test]
    fn locked_hidden_and_unselectable_objects_are_never_listed() {
        let mut app = App::headless();
        let layer = app.active_layer().expect("a layer");
        let a = rect(&mut app, 10.0, solid(red()));
        let locked_leaf = rect(&mut app, 30.0, solid(red()));
        let hidden_leaf = rect(&mut app, 50.0, solid(red()));
        let open_child = rect(&mut app, 70.0, solid(red()));
        let locked_child = rect(&mut app, 90.0, solid(red()));
        let open_group = group(&mut app, open_child, locked_child);
        let plain_child_a = rect(&mut app, 110.0, solid(red()));
        let plain_child_b = rect(&mut app, 130.0, solid(red()));
        let tidy_group = group(&mut app, plain_child_a, plain_child_b);
        app.run(Command::SetLocked {
            shapes: vec![locked_leaf, locked_child],
            locked: true,
        });
        app.run(Command::SetVisible {
            shapes: vec![hidden_leaf],
            visible: false,
        });

        // Candidates: a, open_child, tidy_group, plain_child_a, plain_child_b.
        // open_group holds a locked object, so it is not selectable itself
        // (its unlocked child still is); tidy_group stands for its children.
        assert_eq!(
            same_fill_color(&app, a),
            vec![a, open_child, plain_child_a, plain_child_b]
        );
        assert_eq!(
            same_kind(&app, a),
            vec![a, open_child, plain_child_a, plain_child_b]
        );
        assert_eq!(same_layer(&app, a), vec![a, open_child, tidy_group]);
        assert_eq!(same_kind(&app, tidy_group), vec![tidy_group]);
        // A nested reference has its group left out and is listed itself,
        // with the other children of the group next to it.
        assert_eq!(
            same_layer(&app, plain_child_a),
            vec![a, open_child, plain_child_a, plain_child_b]
        );
        // Locked, hidden and unselectable references match nothing.
        for unselectable in [locked_leaf, hidden_leaf, open_group, locked_child].into_iter() {
            assert_eq!(same_fill_color(&app, unselectable), Vec::<ShapeId>::new());
            assert_eq!(same_font_size(&app, unselectable), Vec::<ShapeId>::new());
            assert_eq!(same_layer(&app, unselectable), Vec::<ShapeId>::new());
            assert_eq!(same_kind(&app, unselectable), Vec::<ShapeId>::new());
        }

        // A hidden or locked layer hides everything on it.
        app.run(Command::SetLayerVisible {
            layer,
            visible: false,
        });
        for condition in SmartSelectCondition::ALL {
            assert!(condition.matching(&app, a).is_empty());
        }
        app.run(Command::SetLayerVisible {
            layer,
            visible: true,
        });
        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        for condition in SmartSelectCondition::ALL {
            assert!(condition.matching(&app, a).is_empty());
        }
    }

    #[test]
    fn another_page_is_never_searched() {
        let mut app = App::headless();
        let first = rect(&mut app, 10.0, solid(red()));
        app.add_page();
        let second = rect(&mut app, 10.0, solid(red()));
        app.goto_page(0);
        // The page's only rectangle is the reference itself (a font-size
        // query has no meaning on a non-text reference).
        assert_eq!(same_fill_color(&app, first), vec![first]);
        assert_eq!(same_layer(&app, first), vec![first]);
        assert_eq!(same_kind(&app, first), vec![first]);
        assert!(same_font_size(&app, first).is_empty());
        // The object on the other page is not a reference here.
        for condition in SmartSelectCondition::ALL {
            assert!(condition.matching(&app, second).is_empty());
        }
    }

    #[test]
    fn same_font_size_expands_only_to_text_on_the_current_page() {
        let mut app = App::headless();
        let label = || vec![TextSpan::new("Label", "Arial", 12.0)];
        let first = text(&mut app, 10.0, label());
        let peer = text(&mut app, 30.0, label());
        app.add_page();
        let other_page = text(&mut app, 30.0, label());
        app.goto_page(0);
        assert_eq!(same_font_size(&app, first), vec![first, peer]);
        assert!(same_font_size(&app, other_page).is_empty());

        app.select(vec![first]);
        let plan = preview::Preview::new(&app, SmartSelectCondition::FontSize);
        assert_eq!(plan.additions, vec![peer]);
        assert!(plan.apply(&mut app));
        assert_eq!(app.selection, vec![first, peer]);
        app.goto_page(1);
        assert!(same_font_size(&app, first).is_empty());
        assert_eq!(same_font_size(&app, other_page), vec![other_page]);
    }

    #[test]
    fn same_kind_matches_the_kind_of_the_reference_across_groups() {
        let mut app = App::headless();
        let r1 = rect(&mut app, 10.0, solid(red()));
        let e1 = ellipse(&mut app, 30.0, solid(red()));
        let r2 = rect(&mut app, 50.0, Fill::None);
        let t1 = text(&mut app, 70.0, vec![TextSpan::new("One", "Arial", 12.0)]);
        let r_in_group = rect(&mut app, 90.0, solid(blue()));
        let e_in_group = ellipse(&mut app, 110.0, solid(blue()));
        let g = group(&mut app, r_in_group, e_in_group);
        let r3 = rect(&mut app, 130.0, solid(red()));

        assert_eq!(same_kind(&app, r1), vec![r1, r2, r_in_group, r3]);
        assert_eq!(same_kind(&app, e1), vec![e1, e_in_group]);
        assert_eq!(same_kind(&app, t1), vec![t1]);
        assert_eq!(same_kind(&app, g), vec![g]);
        assert_eq!(same_kind(&app, r_in_group), vec![r1, r2, r_in_group, r3]);
    }

    #[test]
    fn same_kind_lists_a_matched_container_once_in_place_of_its_contents() {
        let mut app = App::headless();
        let a1 = rect(&mut app, 10.0, solid(red()));
        let a2 = rect(&mut app, 30.0, solid(red()));
        let inner = group(&mut app, a1, a2);
        let b1 = rect(&mut app, 50.0, solid(red()));
        let outer = group(&mut app, inner, b1);
        let c1 = rect(&mut app, 70.0, solid(red()));
        let c2 = rect(&mut app, 90.0, solid(red()));
        let other = group(&mut app, c1, c2);

        // Drawing order: outer(inner(a1, a2), b1), other(c1, c2).
        assert_eq!(same_kind(&app, outer), vec![outer, other]);
        // The container holding the reference is left out in its place,
        // so the inner group is listed and the outer one is not.
        assert_eq!(same_kind(&app, inner), vec![inner, other]);
        assert_eq!(same_kind(&app, a1), vec![a1, a2, b1, c1, c2]);
    }

    #[test]
    fn clip_frames_are_seen_through_their_contents_not_their_frame() {
        let mut app = App::headless();
        let outside_red = rect(&mut app, 10.0, solid(red()));
        let layer = app.active_layer().expect("a layer");
        let clip_id = app.engine.new_shape_id();
        let frame_id = app.engine.new_shape_id();
        let content_id = app.engine.new_shape_id();
        let mut frame = Shape::new(
            frame_id,
            ShapeKind::Rect {
                rect: Rect::new(20.0, 10.0, 60.0, 60.0),
                radius: 0.0,
                corners: None,
            },
        );
        frame.fill = Fill::None;
        let mut content = Shape::new(
            content_id,
            ShapeKind::Rect {
                rect: Rect::new(25.0, 15.0, 35.0, 35.0),
                radius: 0.0,
                corners: None,
            },
        );
        content.fill = solid(red());
        let clip = Shape::new(
            clip_id,
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![content],
            },
        );
        app.run(Command::AddShape { layer, shape: clip });

        // Drawing order: outside_red, clip(frame, content).
        assert_eq!(same_kind(&app, outside_red), vec![outside_red, content_id]);
        assert_eq!(same_kind(&app, clip_id), vec![clip_id]);
        assert_eq!(
            same_fill_color(&app, outside_red),
            vec![outside_red, content_id]
        );
        assert_eq!(same_layer(&app, outside_red), vec![outside_red, clip_id]);
        assert_eq!(same_layer(&app, content_id), vec![outside_red, content_id]);
        // The frame shape inside the clip frame is not a candidate.
        assert_eq!(same_fill_color(&app, frame_id), Vec::<ShapeId>::new());
        assert_eq!(same_kind(&app, frame_id), Vec::<ShapeId>::new());
    }
}
