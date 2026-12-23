//! Weld, Trim, Intersect and the other shaping operations on the inputs
//! people use them on (#555): overlapping rectangles, ellipses, curves,
//! groups, text and text converted to curves, objects with holes, and a
//! target behind the source. Each result is measured: its area against
//! the areas worked out by hand, or, for letters, against the areas of
//! the other operations (Weld = A + B - Intersect, Trim = A - Intersect).

use crate::app::App;
use crate::ops::Shaping;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::{BezPath, Point, Rect, Shape as _};
use tracedraw_core::shaping::Op;
use tracedraw_core::{Color, Fill, ShapeId};

fn filled(app: &mut App, kind: ShapeKind, c: Color) -> ShapeId {
    let id = app.new_shape(kind).expect("shape");
    app.run(tracedraw_core::Command::SetFill {
        shapes: vec![id],
        fill: Fill::Solid(c),
    });
    id
}

fn rect(app: &mut App, x0: f64, y0: f64, x1: f64, y1: f64) -> ShapeId {
    filled(
        app,
        ShapeKind::Rect {
            rect: Rect::new(x0, y0, x1, y1),
            radius: 0.0,
            corners: None,
        },
        Color::rgb8(255, 0, 0),
    )
}

fn curve(app: &mut App, path: BezPath) -> ShapeId {
    filled(
        app,
        ShapeKind::Path { path, closed: true },
        Color::rgb8(0, 0, 255),
    )
}

fn polygon(pts: &[(f64, f64)]) -> BezPath {
    let mut p = BezPath::new();
    for (i, q) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(*q);
        } else {
            p.line_to(*q);
        }
    }
    p.close_path();
    p
}

/// The area a path fills with the even-odd rule.
fn area_of(p: &BezPath) -> f64 {
    tracedraw_core::shaping::overlay(p, &BezPath::new(), Op::Weld)
        .area()
        .abs()
}

/// The area an object fills, read as the shaping operations read it.
fn shape_area(s: &Shape) -> f64 {
    match &s.kind {
        // The pieces of a cut group overlap where its objects did: what
        // they cover together.
        ShapeKind::Group { children } => area_of(
            &children
                .iter()
                .map(|c| c.page_path())
                .reduce(|a, b| tracedraw_core::shaping::overlay(&a, &b, Op::Weld))
                .unwrap_or_default(),
        ),
        _ => area_of(&s.page_path()),
    }
}

/// The objects on the page now that were not there before.
fn new_objects(app: &App, before: &[ShapeId]) -> Vec<Shape> {
    app.doc()
        .all_layers()
        .flat_map(|l| &l.shapes)
        .filter(|s| !before.contains(&s.id))
        .cloned()
        .collect()
}

fn top_ids(app: &App) -> Vec<ShapeId> {
    app.doc()
        .all_layers()
        .flat_map(|l| &l.shapes)
        .map(|s| s.id)
        .collect()
}

/// Run `op` on `selection` (the target last) in a fresh copy of what
/// `build` draws, and give the area of what it made, with the objects it
/// made. `None` when it made nothing.
fn run(
    build: &dyn Fn(&mut App) -> Vec<ShapeId>,
    op: Shaping,
    order: &dyn Fn(&[ShapeId]) -> Vec<ShapeId>,
) -> Option<(f64, Vec<Shape>, App)> {
    let mut app = App::headless();
    let ids = build(&mut app);
    let before = top_ids(&app);
    app.select(order(&ids));
    app.shaping(op);
    let made = new_objects(&app, &before);
    if made.is_empty() {
        return None;
    }
    let area = made.iter().map(shape_area).sum();
    Some((area, made, app))
}

fn as_built(ids: &[ShapeId]) -> Vec<ShapeId> {
    ids.to_vec()
}

fn reversed(ids: &[ShapeId]) -> Vec<ShapeId> {
    ids.iter().rev().copied().collect()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// Weld, Trim and Intersect of the two objects `build` draws (the second
/// selected last, the target), and Front Minus Back and Back Minus Front,
/// against the areas expected.
fn check(name: &str, build: &dyn Fn(&mut App) -> Vec<ShapeId>, expected: [f64; 5], tol: f64) {
    let ops = [
        Shaping::Weld,
        Shaping::Trim,
        Shaping::Intersect,
        Shaping::FrontMinusBack,
        Shaping::BackMinusFront,
    ];
    for (op, want) in ops.into_iter().zip(expected) {
        let got = run(build, op, &as_built).map(|r| r.0);
        assert!(
            got.is_some_and(|a| near(a, want, tol)),
            "{name} {op:?}: {got:?}, expected {want}"
        );
    }
}

/// The red rectangle (10, 10)-(40, 40) behind the blue one (30, 30)-(60,
/// 60), overlapping by 10 x 10.
fn two_rects(app: &mut App) -> Vec<ShapeId> {
    vec![
        rect(app, 10.0, 10.0, 40.0, 40.0),
        rect(app, 30.0, 30.0, 60.0, 60.0),
    ]
}

#[test]
fn overlapping_rectangles() {
    check(
        "rectangles",
        &two_rects,
        [1700.0, 800.0, 100.0, 800.0, 800.0],
        1e-3,
    );
}

/// The target behind the source: the back rectangle picked last is cut
/// by the one in front, which stays (Trim), and the result takes the
/// back one's place in the selection and its fill.
#[test]
fn a_target_behind_the_source() {
    for (op, want) in [
        (Shaping::Trim, 800.0),
        (Shaping::Weld, 1700.0),
        (Shaping::Intersect, 100.0),
    ] {
        let (area, made, app) = run(&two_rects, op, &reversed).expect("a result");
        assert!(near(area, want, 1e-3), "{op:?}: {area}");
        assert_eq!(made.len(), 1, "{op:?}");
        let b = made[0].page_path().bounding_box();
        if op == Shaping::Trim {
            // The back rectangle less the corner the front one covers.
            assert!(near(b.x0, 10.0, 1e-6) && near(b.x1, 40.0, 1e-6), "{b:?}");
            assert_eq!(top_ids(&app).len(), 2, "the front rectangle stays");
        }
        assert_eq!(app.selection, vec![made[0].id]);
    }
}

#[test]
fn ellipses() {
    // Circles of radius 10, their centres 10 apart.
    let build = |app: &mut App| {
        let mut ids = Vec::new();
        for cx in [0.0, 10.0] {
            ids.push(filled(
                app,
                ShapeKind::Ellipse {
                    rect: Rect::new(cx - 10.0, -10.0, cx + 10.0, 10.0),
                    arc: None,
                },
                Color::rgb8(0, 160, 0),
            ));
        }
        ids
    };
    let circle = std::f64::consts::PI * 100.0;
    let lens = 200.0 * (0.5f64).acos() - 5.0 * 300.0f64.sqrt();
    check(
        "ellipses",
        &build,
        [
            2.0 * circle - lens,
            circle - lens,
            lens,
            circle - lens,
            circle - lens,
        ],
        0.5,
    );
}

#[test]
fn curves() {
    // A triangle and a square drawn as curves.
    let build = |app: &mut App| {
        vec![
            curve(app, polygon(&[(0.0, 0.0), (40.0, 0.0), (0.0, 40.0)])),
            curve(
                app,
                polygon(&[(10.0, 10.0), (50.0, 10.0), (50.0, 50.0), (10.0, 50.0)]),
            ),
        ]
    };
    check(
        "curves",
        &build,
        [2200.0, 1400.0, 200.0, 1400.0, 600.0],
        1e-3,
    );
    // A curve with Bezier segments: a circle drawn as a curve, and a
    // rectangle over its right half.
    let build = |app: &mut App| {
        let c = kurbo::Circle::new((0.0, 0.0), 10.0).to_path(1e-4);
        vec![curve(app, c), rect(app, 0.0, -20.0, 20.0, 20.0)]
    };
    let half = std::f64::consts::PI * 50.0;
    check(
        "a circle as a curve",
        &build,
        [half + 800.0, 800.0 - half, half, 800.0 - half, half],
        0.5,
    );
}

/// An object with a hole: a square ring, crossed by a bar that runs over
/// its hole.
#[test]
fn an_object_with_a_hole() {
    let build = |app: &mut App| {
        let mut ring = polygon(&[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)]);
        ring.extend(
            polygon(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)])
                .elements()
                .iter()
                .copied(),
        );
        vec![curve(app, ring), rect(app, 15.0, -5.0, 25.0, 35.0)]
    };
    // Ring 800; bar 400, of which 250 on the ring, 50 in the hole and 100
    // outside.
    check("a ring", &build, [950.0, 150.0, 250.0, 150.0, 550.0], 1e-3);
    // The ring as the target (picked last): it is what Trim cuts.
    let (area, made, _) = run(&build, Shaping::Trim, &reversed).expect("a result");
    assert!(near(area, 550.0, 1e-3), "{area}");
    // Still a ring: its hole is there.
    let p = made[0].page_path();
    assert!(
        tracedraw_core::shaping::overlay(
            &p,
            &Rect::new(11.0, 11.0, 14.0, 19.0).to_path(0.01),
            Op::Intersect
        )
        .elements()
        .is_empty(),
        "{p:?}"
    );
}

/// A group of two rectangles apart, and a bar across both.
#[test]
fn groups() {
    let build = |app: &mut App| {
        let a = rect(app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(app, 20.0, 0.0, 30.0, 10.0);
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        let bar = rect(app, 5.0, 2.0, 25.0, 8.0);
        vec![g, bar]
    };
    // Group 200, bar 120, sharing 60.
    check("a group", &build, [260.0, 60.0, 60.0, 60.0, 140.0], 1e-3);
    // The group as the target: Trim cuts each of its objects, the pieces
    // a group.
    let (area, made, _) = run(&build, Shaping::Trim, &reversed).expect("a result");
    assert!(near(area, 140.0, 1e-3), "{area}");
    assert!(matches!(made[0].kind, ShapeKind::Group { .. }));
}

/// A group whose objects overlap: what it covers is their union, with
/// no hole where they overlap.
#[test]
fn a_group_of_overlapping_objects() {
    let build = |app: &mut App| {
        let a = rect(app, 0.0, 0.0, 20.0, 20.0);
        let b = rect(app, 10.0, 10.0, 30.0, 30.0);
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        // A rectangle over the side of the second.
        let c = rect(app, 25.0, 0.0, 35.0, 15.0);
        vec![g, c]
    };
    // Group 700, the rectangle 150, sharing 5 x 5.
    check(
        "a group of overlapping objects",
        &build,
        [825.0, 125.0, 25.0, 125.0, 675.0],
        1e-3,
    );
}

fn text(app: &mut App, at: Point, s: &str) -> ShapeId {
    tracedraw_text::install();
    app.start_text(at, None);
    app.text_insert(s);
    let id = app.text_edit.as_ref().expect("editing").shape;
    app.finish_text();
    app.run(tracedraw_core::Command::SetFill {
        shapes: vec![id],
        fill: Fill::Solid(Color::rgb8(200, 30, 30)),
    });
    id
}

/// Text, as it is and converted to curves, with a rectangle over part of
/// it: the operations agree with one another (Weld = A + B - Intersect,
/// Trim = A - Intersect, the Minus operations the same), and the
/// counters of the letters stay holes.
#[test]
fn text_and_text_converted_to_curves() {
    for converted in [false, true] {
        let build = move |app: &mut App| {
            let t = text(app, Point::new(10.0, 100.0), "OBA");
            if converted {
                app.select(vec![t]);
                app.convert_to_curves();
            }
            let t = app.selection.first().copied().unwrap_or(t);
            let b = app.doc().find_shape(t).expect("text").bounds();
            // The left half of the letters and more above and below.
            let r = rect(app, b.x0 - 5.0, b.y0 - 5.0, b.center().x, b.y1 + 5.0);
            // The text in front, picked last: the target.
            app.run(tracedraw_core::Command::OrderRelative {
                shapes: vec![t],
                reference: r,
                in_front: true,
            });
            vec![r, t]
        };
        let mut app = App::headless();
        let ids = build(&mut app);
        let letters = shape_area(app.doc().find_shape(ids[1]).expect("text"));
        let bar = shape_area(app.doc().find_shape(ids[0]).expect("rect"));
        assert!(letters > 10.0, "{letters}");
        let inter = run(&build, Shaping::Intersect, &as_built)
            .expect("an intersection")
            .0;
        assert!(inter > 1.0 && inter < letters, "{inter} of {letters}");
        let weld = run(&build, Shaping::Weld, &as_built).expect("a weld").0;
        let trim = run(&build, Shaping::Trim, &as_built).expect("a trim").0;
        let fmb = run(&build, Shaping::FrontMinusBack, &as_built)
            .expect("front minus back")
            .0;
        let bmf = run(&build, Shaping::BackMinusFront, &as_built)
            .expect("back minus front")
            .0;
        let tol = 0.01 * letters;
        let name = if converted { "curves" } else { "text" };
        assert!(
            near(weld, letters + bar - inter, tol),
            "{name}: weld {weld}"
        );
        assert!(near(trim, letters - inter, tol), "{name}: trim {trim}");
        assert!(near(fmb, letters - inter, tol), "{name}: front {fmb}");
        assert!(near(bmf, bar - inter, tol), "{name}: back {bmf}");
        // The A, right of the rectangle, keeps its counter.
        let (_, made, _) = run(&build, Shaping::Trim, &as_built).expect("a trim");
        let parts = tracedraw_core::effects::subpaths(&made[0].page_path()).len();
        assert!(parts >= 2, "{name}: {parts} parts");
    }
}

/// Create Boundary of open lines that cross and close round an area: one
/// closed object, the area they enclose filled, with no holes (#2548).
#[test]
fn boundary_of_open_lines_is_one_solid_object() {
    let line = |app: &mut App, a: (f64, f64), b: (f64, f64)| {
        let mut p = BezPath::new();
        p.move_to(a);
        p.line_to(b);
        app.new_shape(ShapeKind::Path {
            path: p,
            closed: false,
        })
        .expect("line")
    };
    let build = |app: &mut App| {
        vec![
            line(app, (-10.0, 0.0), (110.0, 0.0)),
            line(app, (-10.0, 100.0), (110.0, 100.0)),
            line(app, (0.0, -10.0), (0.0, 110.0)),
            line(app, (100.0, -10.0), (100.0, 110.0)),
        ]
    };
    let (area, made, _) = run(&build, Shaping::Boundary, &as_built).expect("a boundary");
    assert_eq!(made.len(), 1);
    let s = &made[0];
    assert!(
        matches!(s.kind, ShapeKind::Path { closed: true, .. }),
        "{:?}",
        s.kind
    );
    // The square the lines close round, filled, with the ends that stick
    // out: no hole in the middle, nothing scattered.
    assert!(area > 9_900.0 && area < 10_600.0, "{area}");
    let contours = s
        .page_path()
        .elements()
        .iter()
        .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
        .count();
    assert_eq!(contours, 1, "one outer edge");
    // No fill, an outline (#2640).
    assert!(matches!(s.fill, tracedraw_core::Fill::None), "{:?}", s.fill);
    assert!(s.stroke.is_some(), "an outline");
}

/// Create Boundary around filled objects: an outline with no fill, so the
/// objects stay in sight under it (#2640: it took the
/// target's fill and covered them); the target's outline is kept.
#[test]
fn boundary_has_no_fill() {
    let build = |app: &mut App| {
        let mut ids = Vec::new();
        for x in [0.0, 30.0] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 0.0, x + 40.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("square");
            app.engine
                .run(&tracedraw_core::Command::SetFill {
                    shapes: vec![id],
                    fill: tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(200, 0, 0)),
                })
                .expect("fill");
            ids.push(id);
        }
        ids
    };
    let (_, made, _) = run(&build, Shaping::Boundary, &as_built).expect("a boundary");
    assert_eq!(made.len(), 1);
    assert!(
        matches!(made[0].fill, tracedraw_core::Fill::None),
        "{:?}",
        made[0].fill
    );
    assert!(made[0].stroke.is_some(), "an outline");
}

/// A badge whose letters are holes in it, and a label over its edge:
/// Create Boundary goes round the outside of them alone, one edge with no
/// holes; it went round every hole too (#6811).
fn badge_with_holes(app: &mut App) -> Vec<ShapeId> {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((100.0, 0.0));
    p.line_to((100.0, 100.0));
    p.line_to((0.0, 100.0));
    p.close_path();
    for x in [20.0, 60.0] {
        p.move_to((x, 30.0));
        p.line_to((x, 70.0));
        p.line_to((x + 20.0, 70.0));
        p.line_to((x + 20.0, 30.0));
        p.close_path();
    }
    let badge = app
        .new_shape(ShapeKind::Path {
            path: p,
            closed: true,
        })
        .expect("badge");
    let label = app
        .new_shape(ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(-10.0, 80.0, 110.0, 110.0),
            radius: 0.0,
            corners: None,
        })
        .expect("label");
    vec![badge, label]
}

#[test]
fn boundary_goes_round_the_outside_and_leaves_out_the_holes() {
    let (area, made, _) =
        run(&badge_with_holes, Shaping::Boundary, &as_built).expect("a boundary");
    assert_eq!(made.len(), 1);
    let contours = made[0]
        .page_path()
        .elements()
        .iter()
        .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
        .count();
    assert_eq!(contours, 1, "one outer edge, no holes");
    // The badge and the label sticking out: 100 x 100 + 2 x (10 x 30) + 100 x 10.
    assert!(near(area, 11_600.0, 50.0), "{area}");
    // White Underbase leaves the holes bare: no white under them.
    let mut app = App::headless();
    let ids = badge_with_holes(&mut app);
    app.select(ids);
    assert!(app.white_underbase(0.0));
    let base = app.doc().find_shape(app.selection[0]).expect("underbase").clone();
    let contours = base
        .page_path()
        .elements()
        .iter()
        .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
        .count();
    assert_eq!(contours, 3, "the outer edge and the two holes");
}

/// The objects of `group` (one level), in their order.
fn children_of(app: &App, group: ShapeId) -> Vec<Shape> {
    match &app.doc().find_shape(group).expect("group").kind {
        ShapeKind::Group { children } => children.clone(),
        other => panic!("not a group: {other:?}"),
    }
}

/// A group of two overlapping squares and a third one apart, the group
/// moved off its place (its own transform), on a layer with an object
/// above it.
fn grouped_squares(app: &mut App) -> (ShapeId, [ShapeId; 3], ShapeId) {
    let a = rect(app, 0.0, 0.0, 20.0, 20.0);
    let b = rect(app, 10.0, 10.0, 30.0, 30.0);
    let c = rect(app, 50.0, 0.0, 60.0, 10.0);
    app.select(vec![a, b, c]);
    app.group_selection();
    let group = app.selection[0];
    app.select(vec![group]);
    app.transform_selection(tracedraw_core::geometry::Affine::translate((5.0, 7.0)));
    let above = rect(app, 200.0, 200.0, 210.0, 210.0);
    (group, [a, b, c], above)
}

/// Weld, Trim, Intersect, the Minus operations and Boundary on two
/// objects of a group (selected inside it) leave the result in the group,
/// where the objects were, the group's other object kept; the result is
/// where the objects were on the page (#2640).
#[test]
fn shaping_objects_of_a_group_leaves_the_result_in_the_group() {
    for (op, area) in [
        (Shaping::Trim, 400.0 - 100.0),
        (Shaping::Intersect, 100.0),
        (Shaping::FrontMinusBack, 400.0 - 100.0),
        (Shaping::BackMinusFront, 400.0 - 100.0),
        (Shaping::Weld, 700.0),
        (Shaping::Boundary, 700.0),
    ] {
        let mut app = App::headless();
        let (group, [a, b, c], above) = grouped_squares(&mut app);
        let layer_before = top_ids(&app);
        app.select(vec![a, b]);
        app.shaping(op);
        assert_eq!(
            top_ids(&app),
            layer_before,
            "{op:?}: nothing added to the layer"
        );
        let kids = children_of(&app, group);
        assert!(
            kids.iter().any(|k| k.id == c),
            "{op:?}: the third object stays"
        );
        // What was made (Trim keeps its cutter, as on a layer).
        let made: Vec<&Shape> = kids.iter().filter(|k| ![a, b, c].contains(&k.id)).collect();
        assert!(!made.is_empty(), "{op:?}: {kids:?}");
        let ids: Vec<ShapeId> = made.iter().map(|k| k.id).collect();
        // The result as it shows on the page: the group's move counts.
        let placed = app.doc().shape_on_page(made[0].id).expect("placed");
        let got: f64 = made
            .iter()
            .map(|k| shape_area(&app.doc().shape_on_page(k.id).expect("placed")))
            .sum();
        assert!(near(got, area, 1.0), "{op:?}: area {got}");
        let bb = placed.bounds();
        assert!(
            bb.x0 >= 4.0 && bb.y0 >= 6.0 && bb.x1 <= 36.0,
            "{op:?}: {bb:?}"
        );
        // The selection is the result, and the object above stays above.
        assert_eq!(app.selection, ids, "{op:?}");
        assert_eq!(top_ids(&app).last(), Some(&above), "{op:?}");
        // One undo step brings the two objects back.
        app.undo();
        let back: Vec<ShapeId> = children_of(&app, group).iter().map(|k| k.id).collect();
        assert_eq!(back, vec![a, b, c], "{op:?}");
    }
}

/// Combine on objects of a group (selected inside it) makes one curve of
/// them inside the group, where they were; the group keeps its other
/// object (#2640: Combine did nothing inside a group).
#[test]
fn combine_inside_a_group_keeps_the_result_in_the_group() {
    let mut app = App::headless();
    let (group, [a, b, c], above) = grouped_squares(&mut app);
    let layer_before = top_ids(&app);
    app.select(vec![a, b]);
    app.combine();
    assert_eq!(top_ids(&app), layer_before);
    let kids = children_of(&app, group);
    assert_eq!(kids.len(), 2, "{kids:?}");
    assert_eq!(kids[1].id, c, "the third object stays above");
    let combined = app.doc().shape_on_page(kids[0].id).expect("placed");
    let ShapeKind::Path { path, .. } = &combined.kind else {
        panic!("{:?}", combined.kind);
    };
    let subpaths = path
        .elements()
        .iter()
        .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
        .count();
    assert_eq!(subpaths, 2);
    let bb = combined.bounds();
    assert!(
        (bb.x0 - 5.0).abs() < 1e-6 && (bb.y0 - 7.0).abs() < 1e-6,
        "{bb:?}"
    );
    assert!(
        (bb.x1 - 35.0).abs() < 1e-6 && (bb.y1 - 37.0).abs() < 1e-6,
        "{bb:?}"
    );
    assert_eq!(app.selection, vec![kids[0].id]);
    assert_eq!(top_ids(&app).last(), Some(&above));
    let _ = (a, b);
    app.undo();
    let back: Vec<ShapeId> = children_of(&app, group).iter().map(|k| k.id).collect();
    assert_eq!(back, vec![a, b, c]);
}

/// Break Apart on a combined curve picked inside a group splits it there:
/// its pieces take its place in the group, where they lay on the page,
/// selected; one Undo brings the curve back (#6675: nothing happened).
#[test]
fn break_apart_inside_a_group_keeps_the_pieces_in_the_group() {
    let mut app = App::headless();
    let (group, [a, b, c], above) = grouped_squares(&mut app);
    app.select(vec![a, b]);
    app.combine();
    let combined = children_of(&app, group)[0].id;
    let bb = app.doc().shape_on_page(combined).expect("placed").bounds();
    let layer_before = top_ids(&app);
    app.select(vec![combined]);
    app.break_apart();
    assert_eq!(top_ids(&app), layer_before);
    let kids = children_of(&app, group);
    assert_eq!(kids.len(), 3, "{kids:?}");
    assert_eq!(kids[2].id, c, "the third object stays above");
    assert_eq!(app.selection.len(), 2);
    assert!(app.selection.iter().all(|id| *id == kids[0].id || *id == kids[1].id));
    let mut joined = app.doc().shape_on_page(kids[0].id).expect("piece").bounds();
    joined = joined.union(app.doc().shape_on_page(kids[1].id).expect("piece").bounds());
    assert!(
        (joined.x0 - bb.x0).abs() < 1e-6 && (joined.y1 - bb.y1).abs() < 1e-6,
        "{joined:?} {bb:?}"
    );
    assert_eq!(top_ids(&app).last(), Some(&above));
    app.undo();
    let back: Vec<ShapeId> = children_of(&app, group).iter().map(|k| k.id).collect();
    assert_eq!(back, vec![combined, c]);
}

/// Simplify with a group at the bottom: each object of the group loses
/// what is above it, the objects in front of it in the group included,
/// and the group stays a group with their own fills. It became one curve
/// with the group's fill (none, so it showed only in Wireframe) and a
/// hole where its objects overlapped.
#[test]
fn simplify_keeps_a_group_and_its_fills() {
    let mut app = App::headless();
    let red = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
    let green = rect(&mut app, 5.0, 0.0, 15.0, 10.0);
    app.run(tracedraw_core::Command::SetFill {
        shapes: vec![green],
        fill: Fill::Solid(Color::rgb8(0, 255, 0)),
    });
    app.select(vec![red, green]);
    app.group_selection();
    let group = app.selection[0];
    let bar = rect(&mut app, 12.0, 0.0, 20.0, 10.0);
    app.select(vec![group, bar]);
    app.shaping(Shaping::Simplify);
    let kids = children_of(&app, group);
    assert_eq!(kids.len(), 2, "{kids:?}");
    // Red (0, 0)-(10, 10) under green: (0, 0)-(5, 10); green (5, 0)-(15,
    // 10) under the bar: (5, 0)-(12, 10).
    let areas: Vec<f64> = kids.iter().map(shape_area).collect();
    assert!(
        near(areas[0], 50.0, 1e-6) && near(areas[1], 70.0, 1e-6),
        "{areas:?}"
    );
    assert_eq!(kids[0].fill, Fill::Solid(Color::rgb8(255, 0, 0)));
    assert_eq!(kids[1].fill, Fill::Solid(Color::rgb8(0, 255, 0)));
    // One step back gives the group as it was.
    app.undo();
    let kids = children_of(&app, group);
    let areas: Vec<f64> = kids.iter().map(shape_area).collect();
    assert_eq!(areas, vec![100.0, 100.0]);
}

/// Simplify reads each object by the area it fills: a curve filled with
/// the nonzero rule whose inner contour turns the same way as its outer
/// one has no hole there, and it got one.
#[test]
fn simplify_keeps_a_nonzero_curve_solid() {
    let mut app = App::headless();
    let mut square = polygon(&[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)]);
    square.extend(
        polygon(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)])
            .elements()
            .iter()
            .copied(),
    );
    let id = curve(&mut app, square);
    app.run(tracedraw_core::Command::SetFillRule {
        shapes: vec![id],
        rule: tracedraw_core::shaping::FillRule::NonZero,
    });
    let bar = rect(&mut app, 25.0, 25.0, 40.0, 40.0);
    app.select(vec![id, bar]);
    app.shaping(Shaping::Simplify);
    let s = app.doc().shape_on_page(id).expect("the curve");
    // 900 filled, less the 5 x 5 corner under the bar.
    let area = shape_area(&s);
    assert!(near(area, 875.0, 1e-6), "{area}");
}

/// Create Boundary with a picture selected, alone or with a curve, the
/// picture as target: a plain outline with no fill round what is
/// selected, as for other objects. It gave the picture cropped to the
/// outline, a second picture (#3253).
#[test]
fn boundary_of_a_picture_is_an_outline() {
    let picture = |app: &mut App| {
        app.new_shape(ShapeKind::Bitmap {
            rect: Rect::new(30.0, 0.0, 70.0, 40.0),
            width_px: 2,
            height_px: 2,
            png: Vec::<u8>::new().into(),
            fx: None,
        })
        .expect("picture")
    };
    let with_curve = |app: &mut App| {
        let r = rect(app, 0.0, 0.0, 40.0, 40.0);
        vec![r, picture(app)]
    };
    let alone = |app: &mut App| vec![picture(app)];
    for (name, build, area) in [
        (
            "with a curve",
            &with_curve as &dyn Fn(&mut App) -> Vec<ShapeId>,
            2800.0,
        ),
        ("alone", &alone as &dyn Fn(&mut App) -> Vec<ShapeId>, 1600.0),
    ] {
        let (got, made, _) = run(build, Shaping::Boundary, &as_built).expect(name);
        assert_eq!(made.len(), 1, "{name}");
        assert!(
            matches!(made[0].kind, ShapeKind::Path { closed: true, .. }),
            "{name}: {:?}",
            made[0].kind
        );
        assert!(matches!(made[0].fill, Fill::None), "{name}");
        assert!(made[0].stroke.is_some(), "{name}: an outline");
        assert!(near(got, area, 1.0), "{name}: area {got}");
    }
}

/// #4493: with Options' "Shaping a picture makes a new picture" on,
/// Intersect of a picture with a triangle gives a picture of the
/// triangle's shape (the pixels outside see-through), not a clip frame;
/// off, as before, a clip frame holding the picture.
#[test]
fn intersect_with_a_picture_can_make_a_new_picture() {
    for on in [false, true] {
        let mut app = App::headless();
        app.settings.shaping_frees_pictures = on;
        let png = tiny_skia::Pixmap::new(8, 8)
            .and_then(|mut p| {
                p.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
                p.encode_png().ok()
            })
            .unwrap_or_default();
        let pic = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                width_px: 8,
                height_px: 8,
                png: png.into(),
                fx: None,
            })
            .expect("picture");
        let tri = curve(&mut app, polygon(&[(0.0, 0.0), (40.0, 0.0), (20.0, 40.0)]));
        app.select(vec![tri, pic]);
        app.shaping(Shaping::Intersect);
        let made = app.selected_shapes();
        assert_eq!(made.len(), 1, "{on}");
        if on {
            assert!(
                matches!(made[0].kind, ShapeKind::Bitmap { .. }),
                "a picture: {:?}",
                made[0].kind
            );
        } else {
            assert!(matches!(made[0].kind, ShapeKind::ClipFrame { .. }));
        }
    }
}

/// #4207: a star drawn with the Pen as one open line crossing itself, its
/// areas filled with Area Fill, and everything selected with the line as
/// the target: the weld is the whole star, one closed object, with no
/// piece of the line left across it.
#[test]
fn weld_of_a_pen_star_with_its_filled_areas_is_the_whole_star() {
    let mut app = App::headless();
    let pts: Vec<Point> = (0..5)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_2 + i as f64 * 4.0 * std::f64::consts::PI / 5.0;
            Point::new(100.0 + 40.0 * a.cos(), 100.0 + 40.0 * a.sin())
        })
        .collect();
    let mut line = BezPath::new();
    line.move_to(pts[0]);
    for p in pts.iter().skip(1) {
        line.line_to(*p);
    }
    line.line_to(pts[0]);
    let star = app
        .new_shape(ShapeKind::Path {
            path: line,
            closed: false,
        })
        .expect("star");
    app.select(vec![star]);
    let made = app.area_fill_all();
    assert_eq!(made, 6, "five points and the middle");
    let pieces = app.selection.clone();
    let mut all = pieces.clone();
    all.push(star);
    app.select(all);
    app.shaping(Shaping::Weld);
    assert_eq!(app.selection.len(), 1);
    let id = app.selection[0];
    let s = app.doc().find_shape(id).expect("welded").clone();
    assert!(app.doc().find_shape(star).is_none(), "the line went with the weld");
    assert!(matches!(s.kind, ShapeKind::Path { closed: true, .. }), "{:?}", s.kind);
    let p = s.page_path();
    let starts = p
        .elements()
        .iter()
        .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
        .count();
    assert_eq!(starts, 1, "one outline, no lines across");
    // The star's area: the five points and the middle pentagon.
    let whole = area_of(&p);
    assert!(whole > 1500.0 && whole < 2000.0, "{whole}");
}

/// #4831: Create Boundary of an object with a contour and a block shadow
/// goes round the contour's steps and the shadow too, not only round the
/// object itself.
#[test]
fn boundary_goes_round_a_contour_and_a_block_shadow() {
    use tracedraw_core::live::Effect;
    let build = |app: &mut App| {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        let contour = Effect::Contour {
            steps: 1,
            offset: 5.0,
            outside: true,
            to_center: false,
            both: false,
            fill_to: Color::WHITE,
            outline_to: None,
            fill_end_to: None,
            color_blend: 0,
            corners: None,
            accel_objects: 0.0,
            accel_colors: 0.0,
        };
        let block = Effect::BlockShadow {
            offset: tracedraw_core::geometry::Vec2::new(10.0, -10.0),
            color: Color::BLACK,
            gap: 0.0,
            expand: 0.0,
        };
        app.run(tracedraw_core::Command::SetEffects {
            shape: id,
            effects: vec![contour, block],
        });
        vec![id]
    };
    let (_, made, _) = run(&build, Shaping::Boundary, &as_built).expect("a boundary");
    let b = made[0].page_path().bounding_box();
    // The square is 40 mm; the contour reaches 5 mm round it and the
    // shadow 10 mm further one way: the boundary takes in both.
    assert!(b.x0 < -4.0 && b.x1 > 49.0, "{b:?}");
    assert!(b.y0 < -9.0 && b.y1 > 44.0, "{b:?}");
}

/// #5153: Intersect of a plain rectangle with a group of artwork (a
/// background, lettering in a group of its own, a clip frame holding a
/// picture's stand-in, a shape in front) keeps the artwork: each object
/// cut to the rectangle with its own fill, in its order, the clip frame
/// still holding what it holds. It made one curve with the background's
/// attributes, the lettering and the clip frame's contents lost. Either
/// selection order gives the same.
#[test]
fn intersect_with_a_group_keeps_its_artwork() {
    for target_last in [true, false] {
        let mut app = App::headless();
        let back = filled(
            &mut app,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 60.0),
                radius: 0.0,
                corners: None,
            },
            Color::rgb8(255, 255, 255),
        );
        let l1 = rect(&mut app, 10.0, 5.0, 20.0, 25.0);
        let l2 = rect(&mut app, 30.0, 5.0, 40.0, 25.0);
        app.select(vec![l1, l2]);
        app.group_selection();
        let letters = app.selection[0];
        let frame = rect(&mut app, 50.0, 0.0, 90.0, 40.0);
        let inside = curve(&mut app, polygon(&[(55.0, 5.0), (85.0, 5.0), (85.0, 35.0)]));
        app.place_inside(vec![inside], frame);
        let clip = app
            .doc()
            .all_layers()
            .flat_map(|l| &l.shapes)
            .find(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .map(|s| s.id)
            .expect("a clip frame");
        let front = rect(&mut app, 0.0, 45.0, 100.0, 50.0);
        app.select(vec![back, letters, clip, front]);
        app.group_selection();
        let group = app.selection[0];
        // The strip: the upper part, unfilled.
        let strip = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(-5.0, -5.0, 105.0, 15.0),
                radius: 0.0,
                corners: None,
            })
            .expect("strip");
        app.run(tracedraw_core::Command::SetFill {
            shapes: vec![strip],
            fill: Fill::None,
        });
        let before = top_ids(&app);
        app.select(if target_last { vec![strip, group] } else { vec![group, strip] });
        app.shaping(Shaping::Intersect);
        let made = new_objects(&app, &before);
        assert_eq!(made.len(), 1, "{target_last}");
        let ShapeKind::Group { children } = &made[0].kind else {
            panic!("a group: {:?}", made[0].kind);
        };
        // The background, the two letters, the clip frame; the shape in
        // front lies below the strip.
        assert_eq!(children.len(), 4, "{children:?}");
        assert_eq!(children[0].fill, Fill::Solid(Color::rgb8(255, 255, 255)));
        let b = children[0].page_path().bounding_box();
        assert!((b.y1 - 15.0).abs() < 1e-6 && (b.x1 - 100.0).abs() < 1e-6, "{b:?}");
        for letter in &children[1..3] {
            assert_eq!(letter.fill, Fill::Solid(Color::rgb8(255, 0, 0)));
            assert!((letter.page_path().bounding_box().height() - 10.0).abs() < 1e-6);
        }
        let ShapeKind::ClipFrame { frame, contents } = &children[3].kind else {
            panic!("a clip frame: {:?}", children[3].kind);
        };
        assert_eq!(contents.len(), 1, "what it holds stays");
        assert!((frame.page_path().bounding_box().y1 - 15.0).abs() < 1e-6);
        // The group and the strip stay as they were.
        assert!(app.doc().find_shape(group).is_some() && app.doc().find_shape(strip).is_some());
    }
}
