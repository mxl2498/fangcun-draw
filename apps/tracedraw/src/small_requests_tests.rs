//! Tests of the small requests of 0.57.0: Delete Unselected (#4669), the
//! kept nudge distances (#4797), Paste at Pointer as a command (#4717),
//! layers starting collapsed (#4640), naming a new symbol (#4643),
//! Convert to Curves on a table (#4689), Replace Color in the selection
//! (#4704) and Quick Silhouette Trace (#4720).

use crate::app::App;
use crate::ui::dialogs::Dialog;
use tracedraw_core::geometry::{Point, Rect};
use tracedraw_core::{Color, Command, Fill, ShapeId, ShapeKind, Table};

fn rect(app: &mut App, x: f64) -> ShapeId {
    app.new_shape(ShapeKind::Rect {
        rect: Rect::new(x, 0.0, x + 10.0, 10.0),
        radius: 0.0,
        corners: None,
    })
    .expect("rect")
}

fn ids_on_page(app: &App) -> Vec<ShapeId> {
    app.doc()
        .page(app.page)
        .map(|p| p.layers.iter().flat_map(|l| l.shapes.iter().map(|s| s.id)).collect())
        .unwrap_or_default()
}

#[test]
fn delete_unselected_keeps_the_selection_and_locked_objects_in_one_step() {
    let mut app = App::headless();
    let a = rect(&mut app, 0.0);
    let b = rect(&mut app, 20.0);
    let c = rect(&mut app, 40.0);
    let d = rect(&mut app, 60.0);
    app.run(Command::SetLocked { shapes: vec![d], locked: true });
    app.select(vec![b]);
    app.delete_unselected();
    let left = ids_on_page(&app);
    assert!(left.contains(&b) && left.contains(&d), "{left:?}");
    assert!(!left.contains(&a) && !left.contains(&c), "{left:?}");
    app.undo();
    assert_eq!(ids_on_page(&app).len(), 4);
    // Nothing selected: nothing goes.
    app.select(vec![]);
    app.delete_unselected();
    assert_eq!(ids_on_page(&app).len(), 4);
}

#[test]
fn nudge_distances_are_kept_in_order_and_dropped() {
    let mut app = App::headless();
    app.nudge_mm = 12.7;
    app.keep_nudge_preset();
    app.nudge_mm = 0.254;
    app.keep_nudge_preset();
    app.keep_nudge_preset();
    assert_eq!(app.settings.nudge_presets_mm, vec![0.254, 12.7]);
    assert!(app.nudge_preset_kept());
    app.drop_nudge_preset();
    assert_eq!(app.settings.nudge_presets_mm, vec![12.7]);
    assert!(!app.nudge_preset_kept());
}

#[test]
fn paste_at_pointer_centres_on_the_last_pointer_over_the_drawing() {
    let mut app = App::headless();
    app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    assert_eq!(app.paste_pointer(), app.view_center(), "before the pointer came");
    app.pointer_page = Some(Point::new(100.0, 120.0));
    assert_eq!(app.paste_pointer(), Point::new(100.0, 120.0));
}

#[test]
fn size_by_caps_measures_small_letters_when_there_is_no_capital() {
    let mut app = App::headless();
    app.settings.text_size_by_caps = true;
    let caps = app.shown_text_size_pt(72.0);
    let id = app
        .new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("acemno", &app.text_font.clone(), 72.0)],
            origin: Point::new(20.0, 100.0),
            frame: None,
            align: tracedraw_core::TextAlign::Left,
            para: Default::default(),
            on_path: None,
        })
        .expect("text");
    app.select(vec![id]);
    let small = app.shown_text_size_pt(72.0);
    if crate::text_height::letter_ratio("x", &app.text_font, false, false).is_some() {
        assert!(small < caps, "x {small} H {caps}");
        assert!((app.text_size_from_shown_pt(small) - 72.0).abs() < 1e-6);
    }
}

#[test]
fn layers_start_collapsed_when_asked() {
    let mut app = App::headless();
    let layer = app.active_layer().expect("layer");
    crate::ui::objects_docker::note_new_layers(&mut app);
    assert!(!app.objects_collapsed.contains(&layer));
    // A drawing opened later lists its layers collapsed.
    app.settings.objects_layers_start_collapsed = true;
    let mut other = App::headless();
    other.settings.objects_layers_start_collapsed = true;
    let l2 = other.active_layer().expect("layer");
    crate::ui::objects_docker::note_new_layers(&mut other);
    assert!(other.objects_collapsed.contains(&l2));
    // Opened again by hand, it stays open.
    other.objects_collapsed.remove(&l2);
    crate::ui::objects_docker::note_new_layers(&mut other);
    assert!(!other.objects_collapsed.contains(&l2));
}

#[test]
fn a_new_symbol_asks_for_its_name() {
    let mut app = App::headless();
    let a = rect(&mut app, 0.0);
    app.select(vec![a]);
    app.create_symbol_and_name();
    let Dialog::NameSymbol { index, .. } = app.dialog.clone() else {
        panic!("no name window: {:?}", std::mem::discriminant(&app.dialog));
    };
    app.rename_symbol(index, "Logo".into());
    assert_eq!(app.doc().symbols[index].name, "Logo");
}

#[test]
fn ctrl_q_converts_a_table_with_a_cell_active() {
    let mut app = App::headless();
    let t = Table::new(
        Rect::new(10.0, 10.0, 130.0, 40.0),
        3,
        4,
        Some(tracedraw_core::Stroke::hairline(Color::BLACK)),
    );
    let id = app.new_shape(ShapeKind::Table(t)).expect("table");
    app.select(vec![id]);
    app.tool = crate::tools::Tool::Table;
    app.table_click(id, Point::new(12.0, 38.0), false);
    assert!(app.table_edit.is_some());
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Q,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    };
    ctx.begin_pass(input);
    assert!(app.table_keyboard(&ctx));
    let mut out = ctx.end_pass();
    out.textures_delta.clear();
    let s = app.doc().find_shape(id).expect("shape");
    assert!(matches!(s.kind, ShapeKind::Group { .. }), "{:?}", s.kind);
    assert!(app.table_edit.is_none());
}

/// A cell picked with the Shape tool shows the caret, and what is typed
/// goes into it (#5697): the keys went to the drawing's shortcuts, so a
/// table pasted from a spreadsheet and double-clicked with the Pick tool
/// (which chooses the Shape tool) could not be typed in.
#[test]
fn a_cell_picked_with_the_shape_tool_takes_what_is_typed() {
    let mut app = App::headless();
    app.paste_as_text_or_table("Item\tQty\r\nPen\t3\r\n");
    let id = app.lone_selected_table().expect("a table");
    let rect = match &app.doc().find_shape(id).expect("shape").kind {
        ShapeKind::Table(t) => t.rect,
        _ => unreachable!(),
    };
    app.tool = crate::tools::Tool::Shape;
    assert!(app.pick_table_cell(
        Point::new(rect.x0 + 1.0, rect.y1 - 1.0),
        crate::table_tool::CellPick::One
    ));
    let caret = app.table_edit.as_ref().expect("a cell is active").caret;
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        events: vec![egui::Event::Text("Z".into())],
        ..Default::default()
    };
    ctx.begin_pass(input);
    app.keyboard(&ctx);
    let mut out = ctx.end_pass();
    out.textures_delta.clear();
    let text = match &app.doc().find_shape(id).expect("shape").kind {
        ShapeKind::Table(t) => t.text_rows()[0][0].clone(),
        _ => unreachable!(),
    };
    let mut want: Vec<char> = "Item".chars().collect();
    want.insert(caret, 'Z');
    assert_eq!(text, want.into_iter().collect::<String>());
    assert_eq!(app.tool, crate::tools::Tool::Shape);
}

#[test]
fn replace_color_can_stay_in_the_selection() {
    let mut app = App::headless();
    let red = Color::rgb8(220, 20, 20);
    let blue = Color::rgb8(20, 20, 220);
    let a = rect(&mut app, 0.0);
    let b = rect(&mut app, 20.0);
    app.run(Command::SetFill { shapes: vec![a, b], fill: Fill::Solid(red) });
    assert!(app.replace_color_in(red, blue, vec![a]));
    let fill = |app: &App, id| app.doc().find_shape(id).map(|s| s.fill.clone());
    assert_eq!(fill(&app, a), Some(Fill::Solid(blue)));
    assert_eq!(fill(&app, b), Some(Fill::Solid(red)));
}

#[test]
fn quick_silhouette_trace_covers_what_a_transparent_picture_shows() {
    let mut app = App::headless();
    // 20 x 20 pixels, an opaque square in the middle of a clear picture.
    let mut img = image::RgbaImage::new(20, 20);
    for y in 5..15 {
        for x in 5..15 {
            img.put_pixel(x, y, image::Rgba([200, 30, 30, 255]));
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("png");
    let id = app
        .new_shape(ShapeKind::Bitmap {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            width_px: 20,
            height_px: 20,
            png: png.into(),
            fx: None,
        })
        .expect("picture");
    app.select(vec![id]);
    app.quick_silhouette_trace();
    let made = app.selection.clone();
    assert_eq!(made.len(), 1);
    let s = app.doc().find_shape(made[0]).expect("curve").clone();
    assert!(matches!(s.kind, ShapeKind::Path { .. }));
    let b = app.visual_bounds(&s);
    assert!((b.x0 - 5.0).abs() < 1.1 && (b.x1 - 15.0).abs() < 1.1, "{b:?}");
    // It lies just above the picture.
    let order = ids_on_page(&app);
    let (pi, si) = (
        order.iter().position(|x| *x == id).expect("picture"),
        order.iter().position(|x| *x == made[0]).expect("curve"),
    );
    assert_eq!(si, pi + 1, "{order:?}");
    app.undo();
    assert!(app.doc().find_shape(made[0]).is_none());
}

/// #4911: a round shape's silhouette is smooth curves with few nodes,
/// not a staircase of the pixels' edges.
#[test]
fn quick_silhouette_trace_of_a_disc_is_smooth() {
    let mut app = App::headless();
    let n = 200u32;
    let mut img = image::RgbaImage::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (f64::from(x) + 0.5 - 100.0, f64::from(y) + 0.5 - 100.0);
            if dx.hypot(dy) < 70.0 {
                img.put_pixel(x, y, image::Rgba([20, 120, 220, 255]));
            }
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("png");
    let id = app
        .new_shape(ShapeKind::Bitmap {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            width_px: n,
            height_px: n,
            png: png.into(),
            fx: None,
        })
        .expect("picture");
    app.select(vec![id]);
    app.quick_silhouette_trace();
    let s = app.doc().find_shape(app.selection[0]).expect("curve").clone();
    let ShapeKind::Path { path, .. } = &s.kind else {
        panic!("{:?}", s.kind);
    };
    // The pixels' outline had hundreds of corners, all straight steps.
    let nodes = path.elements().len();
    assert!(nodes < 80, "{nodes} nodes");
    assert!(
        path.elements().iter().any(|e| matches!(e, kurbo::PathEl::CurveTo(..))),
        "curves, not steps"
    );
    let b = app.visual_bounds(&s);
    assert!((b.x0 - 15.0).abs() < 1.0 && (b.x1 - 85.0).abs() < 1.0, "{b:?}");
    assert!((b.y0 - 15.0).abs() < 1.0 && (b.y1 - 85.0).abs() < 1.0, "{b:?}");
}

#[test]
fn the_shape_builder_gives_new_shapes_the_colours_chosen() {
    let mut app = App::headless();
    let a = app
        .new_shape(ShapeKind::Rect { rect: Rect::new(0.0, 0.0, 20.0, 20.0), radius: 0.0, corners: None })
        .expect("a");
    let b = app
        .new_shape(ShapeKind::Rect { rect: Rect::new(10.0, 0.0, 30.0, 20.0), radius: 0.0, corners: None })
        .expect("b");
    let red = Color::rgb8(220, 20, 20);
    app.run(Command::SetFill { shapes: vec![a, b], fill: Fill::Solid(red) });
    // The eyedropper takes the colours of the object under the point.
    assert!(app.builder_take_colors_at(Point::new(5.0, 10.0)));
    assert_eq!(app.builder.fill, Some(Fill::Solid(red)));
    assert!(!app.builder_take_colors_at(Point::new(500.0, 500.0)));
    // A colour chosen: the shape built gets it.
    let green = Color::rgb8(20, 200, 40);
    app.builder.fill = Some(Fill::Solid(green));
    app.builder.outline = Some(None);
    app.select(vec![a, b]);
    app.tool = crate::tools::Tool::ShapeBuilder;
    let before = ids_on_page(&app);
    app.builder.parts = [Point::new(5.0, 10.0), Point::new(15.0, 10.0)]
        .iter()
        .filter_map(|p| app.builder_part_at(*p))
        .collect();
    app.builder_finish(false);
    let made: Vec<ShapeId> = ids_on_page(&app).into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(made.len(), 1, "{made:?}");
    let s = app.doc().find_shape(made[0]).expect("made").clone();
    assert_eq!(s.fill, Fill::Solid(green));
    assert!(s.stroke.is_none());
}

#[test]
fn the_status_bar_outline_eyedropper_colours_outlines() {
    let mut app = App::headless();
    let a = rect(&mut app, 0.0);
    let b = rect(&mut app, 20.0);
    let blue = Color::rgb8(20, 20, 220);
    app.run(Command::SetFill { shapes: vec![a], fill: Fill::Solid(blue) });
    app.select(vec![]);
    app.status_eyedropper(true);
    assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
    app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
    app.eyedropper_click(Point::new(25.0, 5.0), false, false, false);
    let s = app.doc().find_shape(b).expect("b").clone();
    assert_eq!(s.stroke.map(|st| st.color), Some(blue), "the outline took it");
    assert_ne!(s.fill, Fill::Solid(blue), "not the fill");
    // Another tool: the next eyedropper goes to fills again.
    app.set_tool(crate::tools::Tool::Pick);
    assert!(!app.eyedropper_to_outline);
}

#[test]
fn white_objects_without_outline_get_the_transparency_grid() {
    let mut app = App::headless();
    let a = rect(&mut app, 0.0);
    app.run(Command::SetFill { shapes: vec![a], fill: Fill::Solid(Color::WHITE) });
    app.run(Command::SetStroke { shapes: vec![a], stroke: None });
    let s = app.doc().find_shape(a).expect("a").clone();
    assert!(crate::ui::objects_docker::thumb_on_grid(&s));
    let mut outlined = s.clone();
    outlined.stroke = Some(tracedraw_core::Stroke::hairline(Color::BLACK));
    assert!(!crate::ui::objects_docker::thumb_on_grid(&outlined));
    let mut red = s;
    red.fill = Fill::Solid(Color::rgb8(220, 20, 20));
    assert!(!crate::ui::objects_docker::thumb_on_grid(&red));
}

/// #5005: a nudge tells the next picture which drawing it moved from and
/// to, as a move with the mouse does, so only the part the object left
/// and the part it covers now are drawn again (#4556); a nudge that
/// moves nothing tells nothing.
#[test]
fn a_nudge_marks_the_move_for_a_partial_redraw() {
    let mut app = App::headless();
    let a = rect(&mut app, 0.0);
    app.select(vec![a]);
    app.raster.borrow_mut().move_commit = None;
    let before = app.engine.revision();
    app.nudge(tracedraw_core::geometry::Vec2::new(1.0, 0.0));
    let after = app.engine.revision();
    assert_ne!(before, after);
    assert_eq!(app.raster.borrow().move_commit, Some((before, after)));
    app.raster.borrow_mut().move_commit = None;
    app.select(vec![]);
    app.nudge(tracedraw_core::geometry::Vec2::new(1.0, 0.0));
    assert_eq!(app.raster.borrow().move_commit, None);
}
