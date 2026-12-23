//! Tests of the requests of 14/12, each a new option off at first or a
//! new command: Fit to Page (#6181), effect dialogs opening with their
//! last settings (#6104), simple wireframe (#6180), contour steps that
//! stay rectangles and ellipses (#6331) and the others named in each
//! test.

use crate::app::App;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::Rect;

fn rect(app: &mut App, r: Rect) -> tracedraw_core::ShapeId {
    app.new_shape(ShapeKind::Rect {
        rect: r,
        radius: 0.0,
        corners: None,
    })
    .expect("rect")
}

fn page_box(app: &App, ids: &[tracedraw_core::ShapeId]) -> Rect {
    ids.iter()
        .filter_map(|id| app.doc().find_shape(*id))
        .map(|s| s.bounds())
        .reduce(|a, b| a.union(b))
        .expect("bounds")
}

/// Fit to Page scales the selection in proportion until it fills the
/// page one way and centres it; Fit All to Page does the same with
/// everything on the page, keeping the objects' places among each other.
#[test]
fn fit_to_page_fills_the_page_in_proportion() {
    let mut app = App::headless();
    let page = app.page_rect();
    let a = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 20.0));
    let b = rect(&mut app, Rect::new(40.0, 10.0, 50.0, 15.0));
    app.select(vec![a]);
    app.fit_to_page(false);
    let r = page_box(&app, &[a]);
    let k = (page.width() / 20.0).min(page.height() / 10.0);
    assert!((r.width() - 20.0 * k).abs() < 1e-6, "{r:?}");
    assert!((r.height() - 10.0 * k).abs() < 1e-6, "{r:?}");
    assert!((r.center() - page.center()).hypot() < 1e-6, "{r:?}");
    // b did not move.
    let rb = page_box(&app, &[b]);
    assert!((rb.x0 - 40.0).abs() < 1e-9 && (rb.y1 - 15.0).abs() < 1e-9);
    // Undo brings it back in one step.
    app.undo();
    let r = page_box(&app, &[a]);
    assert!((r.x0 - 10.0).abs() < 1e-9 && (r.x1 - 30.0).abs() < 1e-9);
    // Everything: the two together, the gap between them scaled too.
    app.select(Vec::new());
    app.fit_to_page(true);
    let all = page_box(&app, &[a, b]);
    assert!((all.center() - page.center()).hypot() < 1e-6, "{all:?}");
    let fits_across = (all.width() - page.width()).abs() < 1e-6;
    let fits_down = (all.height() - page.height()).abs() < 1e-6;
    assert!(fits_across || fits_down, "{all:?} in {page:?}");
    assert!(all.width() <= page.width() + 1e-6 && all.height() <= page.height() + 1e-6);
    let (ra, rb) = (page_box(&app, &[a]), page_box(&app, &[b]));
    let k = ra.width() / 20.0;
    assert!(((rb.x0 - ra.x0) - 30.0 * k).abs() < 1e-6);
    // Nothing selected: Fit to Page does nothing.
    let before = app.engine.revision();
    app.select(Vec::new());
    app.fit_to_page(false);
    assert_eq!(app.engine.revision(), before);
}

/// Options > Edit > Effect dialogs open with the last settings (#6104):
/// OK keeps the settings by effect and the next dialog of that effect
/// opens with them. Off, as at first, the dialog opens with the defaults
/// and nothing is kept.
#[test]
fn effect_dialogs_open_with_the_last_settings_when_asked() {
    use crate::ui::dialogs::Dialog;
    use crate::ui::effect_dialog::{choose_effect, EffectState};
    let mut app = App::headless();
    let opened = |app: &mut App| {
        choose_effect(app, "gaussian_blur");
        match std::mem::replace(&mut app.dialog, Dialog::None) {
            Dialog::Effect(st) => st,
            _ => panic!("the effect's dialog"),
        }
    };
    let mut st = EffectState::new("gaussian_blur");
    st.effect.params.insert("radius".into(), 7.0);
    // Off: nothing kept, the defaults again.
    app.commit_bitmap_effect(&st);
    assert!(app.settings.fx_last.is_empty());
    assert!(opened(&mut app).effect.params.is_empty());
    // On: OK keeps them, the dialog opens with them.
    app.settings.fx_remember_last = true;
    app.commit_bitmap_effect(&st);
    let again = opened(&mut app);
    assert_eq!(again.effect.params.get("radius"), Some(&7.0));
    // Another effect still opens with its own defaults.
    choose_effect(&mut app, "motion_blur");
    if let Dialog::Effect(other) = &app.dialog {
        assert!(other.effect.params.is_empty());
    }
}

fn contoured(app: &mut App, kind: ShapeKind) -> tracedraw_core::ShapeId {
    let id = app.new_shape(kind).expect("shape");
    app.run(tracedraw_core::Command::SetEffectStack {
        shape: id,
        effects: vec![tracedraw_core::live::Effect::Contour {
            steps: 2,
            offset: 2.0,
            outside: true,
            to_center: false,
            both: false,
            fill_to: tracedraw_core::Color::WHITE,
            outline_to: None,
            fill_end_to: None,
            color_blend: 0,
            corners: None,
            accel_objects: 0.0,
            accel_colors: 0.0,
        }],
        parked: Vec::new(),
    });
    app.select(vec![id]);
    id
}

/// The kinds of the objects on the page but `but`, with their boxes.
fn others(app: &App, but: tracedraw_core::ShapeId) -> Vec<(ShapeKind, Rect)> {
    fn walk(s: &tracedraw_core::document::Shape, out: &mut Vec<(ShapeKind, Rect)>) {
        match &s.kind {
            ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
            k => out.push((k.clone(), s.bounds())),
        }
    }
    let mut out = Vec::new();
    for l in app.page_layers() {
        for s in l.shapes.iter().filter(|s| s.id != but) {
            walk(s, &mut out);
        }
    }
    out
}

/// Options > Edit: Break Contour Apart of a rectangle or ellipse gives
/// rectangles or ellipses (#6331), each step's size; off, as at first,
/// curves.
#[test]
fn contour_steps_of_rectangles_and_ellipses_stay_so_when_asked() {
    let mut app = App::headless();
    let r = Rect::new(10.0, 10.0, 30.0, 20.0);
    let id = contoured(&mut app, ShapeKind::Rect { rect: r, radius: 0.0, corners: None });
    app.break_effect_groups();
    let steps = others(&app, id);
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|(k, _)| matches!(k, ShapeKind::Path { .. })), "off: curves");

    let mut app = App::headless();
    app.settings.contour_keep_shapes = true;
    let id = contoured(&mut app, ShapeKind::Rect { rect: r, radius: 0.0, corners: None });
    app.break_effect_groups();
    let mut steps = others(&app, id);
    steps.sort_by(|a, b| a.1.width().total_cmp(&b.1.width()));
    assert_eq!(steps.len(), 2);
    for (i, (k, b)) in steps.iter().enumerate() {
        let d = 2.0 * (i + 1) as f64;
        let ShapeKind::Rect { rect, radius, .. } = k else {
            panic!("a rectangle: {k:?}");
        };
        assert!((rect.width() - (20.0 + 2.0 * d)).abs() < 0.05, "{rect:?}");
        assert!((rect.height() - (10.0 + 2.0 * d)).abs() < 0.05, "{rect:?}");
        // Round corners going out: rounded by the distance.
        assert!((radius - d).abs() < 0.05, "{radius}");
        assert!((b.x0 - (10.0 - d)).abs() < 0.05, "{b:?}");
    }

    let mut app = App::headless();
    app.settings.contour_keep_shapes = true;
    let c = Rect::new(0.0, 0.0, 20.0, 20.0);
    let id = contoured(&mut app, ShapeKind::Ellipse { rect: c, arc: None });
    app.break_effect_groups();
    let steps = others(&app, id);
    assert_eq!(steps.len(), 2);
    for (k, b) in &steps {
        assert!(matches!(k, ShapeKind::Ellipse { arc: None, .. }), "{k:?}");
        assert!((b.width() - b.height()).abs() < 0.05, "a circle stays round: {b:?}");
    }
}

/// Options > Text: a paragraph frame put inside a shape shows the
/// shape's outline as its edge (#6381); off, as at first, its box.
#[test]
fn a_frame_inside_a_shape_can_show_the_shape_as_its_edge() {
    let mut app = App::headless();
    app.settings.show_text_frames = true;
    let host = app
        .new_shape(ShapeKind::Ellipse {
            rect: Rect::new(0.0, 0.0, 40.0, 20.0),
            arc: None,
        })
        .expect("ellipse");
    let para = tracedraw_core::document::ParagraphStyle {
        inside: Some(host),
        ..Default::default()
    };
    let frame = app
        .new_shape(ShapeKind::Text {
            spans: Vec::new(),
            origin: tracedraw_core::geometry::Point::new(0.0, 0.0),
            frame: Some(tracedraw_core::geometry::Size::new(40.0, 20.0)),
            align: Default::default(),
            para,
            on_path: None,
        })
        .expect("frame");
    let shown = |app: &App| {
        app.shown_text_frames_in(None, None)
            .into_iter()
            .find(|f| f.id == frame)
            .expect("the frame shows")
    };
    assert!(shown(&app).outline.is_none(), "off: the box");
    app.settings.frame_follows_shape = true;
    let parts = shown(&app).outline.expect("the ellipse's outline");
    assert_eq!(parts.len(), 1);
    for p in &parts[0] {
        let (dx, dy) = ((p.x - 20.0) / 20.0, (p.y - 10.0) / 10.0);
        assert!((dx * dx + dy * dy - 1.0).abs() < 0.02, "{p:?} on the ellipse");
    }
}

/// Options > Edit: the row and column arrows of any table (#6359): just
/// outside the left edge, the row there; above the top edge, the column.
/// Off, as at first, only the selected table with the Table tool has
/// them.
#[test]
fn any_table_has_row_and_column_arrows_when_asked() {
    use tracedraw_core::TableHit;
    let mut app = App::headless();
    let t = tracedraw_core::Table::new(Rect::new(10.0, 10.0, 50.0, 40.0), 3, 2, None);
    let id = app.new_shape(ShapeKind::Table(t)).expect("table");
    app.select(Vec::new());
    let left_of_row_0 = tracedraw_core::geometry::Point::new(9.99, 35.0);
    let above_col_1 = tracedraw_core::geometry::Point::new(45.0, 40.01);
    assert_eq!(app.any_table_header_at(left_of_row_0), None, "off at first");
    app.settings.table_arrows_any = true;
    assert_eq!(app.any_table_header_at(left_of_row_0), Some((id, TableHit::RowHeader(0))));
    assert_eq!(app.any_table_header_at(above_col_1), Some((id, TableHit::ColHeader(1))));
    // Inside the table, far from its edges: no arrow.
    let inside = tracedraw_core::geometry::Point::new(30.0, 25.0);
    assert_eq!(app.any_table_header_at(inside), None);
    // A click there selects the row's cells.
    app.table_header_select(id, TableHit::RowHeader(0), false);
    let e = app.table_edit.clone().expect("cells chosen");
    assert_eq!(e.cells.len(), 2);
    assert!(e.cells.iter().all(|(r, _)| *r == 0));
}

/// Options > Edit > Arrow keys in the Objects panel (#6239): after a
/// click in the panel, Up selects the row above (the object in front),
/// Down the row below, and the ends keep the selection; off, as at
/// first, or once the drawing is clicked, the arrows nudge.
#[test]
fn the_arrows_move_among_the_objects_panel_rows_when_asked() {
    let mut app = App::headless();
    let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
    let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
    let c = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
    app.select(vec![b]);
    app.objects_panel_focus = true;
    assert!(!app.objects_panel_arrows(), "off at first");
    app.settings.objects_arrow_keys = true;
    assert!(app.objects_panel_arrows());
    app.select_neighbour_row(true);
    assert_eq!(app.selection, vec![c], "up: the row above, in front");
    app.select_neighbour_row(true);
    assert_eq!(app.selection, vec![c], "the top row stays");
    app.select_neighbour_row(false);
    app.select_neighbour_row(false);
    assert_eq!(app.selection, vec![a]);
    app.select_neighbour_row(false);
    assert_eq!(app.selection, vec![a], "the bottom row stays");
    app.objects_panel_focus = false;
    assert!(!app.objects_panel_arrows(), "the drawing has the arrows");
}

/// Options > Tools > Type measures while drawing (#6290): after a
/// Rectangle tool click, "40;25" and Enter make a 40 x 25 mm rectangle
/// from the click; with a line begun, "30;90" adds a node 30 mm straight
/// up. Off, as at first, nothing is taken.
#[test]
fn measures_typed_while_drawing_make_the_shape_that_size() {
    use crate::app::CurveInProgress;
    use crate::tools::Tool;
    use tracedraw_core::geometry::Point;
    let mut app = App::headless();
    app.set_tool(Tool::Rectangle);
    app.measure_anchor = Some(Point::new(10.0, 50.0));
    app.pointer_page = Some(Point::new(60.0, 20.0));
    let before = app.page_layers().iter().map(|l| l.shapes.len()).sum::<usize>();
    app.apply_measure("40;25");
    assert_eq!(app.page_layers().iter().map(|l| l.shapes.len()).sum::<usize>(), before, "off: nothing");
    app.settings.type_measures = true;
    app.apply_measure("40;25");
    let id = *app.selection.first().expect("the rectangle");
    let r = app.doc().find_shape(id).expect("shape").bounds();
    assert!((r.width() - 40.0).abs() < 1e-6 && (r.height() - 25.0).abs() < 1e-6, "{r:?}");
    // From the click toward the pointer: right and down.
    assert!((r.x0 - 10.0).abs() < 1e-6 && (r.y1 - 50.0).abs() < 1e-6, "{r:?}");
    // A segment: from the last node, 3 cm at 90 degrees.
    app.set_tool(Tool::Polyline);
    app.curve = Some(CurveInProgress {
        nodes: vec![(Point::new(0.0, 0.0), None)],
        ..Default::default()
    });
    app.apply_measure("3cm;90");
    let c = app.curve.as_ref().expect("the line goes on");
    let last = c.nodes.last().expect("node").0;
    assert!((last.x).abs() < 1e-9 && (last.y - 30.0).abs() < 1e-9, "{last:?}");
}

/// The Essential workspace shows the fewest things: no standard bar,
/// panels or rulers, and the Simple interface's menus and toolbox while
/// it is on; back on the Default workspace everything returns and the
/// Simple interface's own switch is left as it was.
#[test]
fn the_essential_workspace_shows_the_fewest_things() {
    use crate::app::Workspace;
    use crate::ui::simple::{hides_tool, menu_scope};
    let mut app = App::headless();
    assert!(!app.settings.simple_interface);
    app.set_workspace(Workspace::Essential);
    assert!(!app.show_standard_toolbar && !app.show_dockers && !app.show_rulers);
    assert!(app.show_toolbox && app.show_property_bar);
    assert!(hides_tool(&app, "mesh_fill"));
    assert!(menu_scope(&app).is_some());
    assert_eq!(Workspace::from_id(Workspace::Essential.id()), Workspace::Essential);
    app.set_workspace(Workspace::Default);
    assert!(app.show_standard_toolbar && app.show_dockers && app.show_rulers);
    assert!(!hides_tool(&app, "mesh_fill"));
    assert!(menu_scope(&app).is_none());
    assert!(!app.settings.simple_interface);
}
