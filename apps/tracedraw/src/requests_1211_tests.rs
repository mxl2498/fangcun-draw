//! Tests of the requests of 11/12: Shift keeps the curve tools' segments
//! straight (#5774), misspelled words underlined in every text (#5822),
//! layer colours in wireframe (#5799) and Collapse Layer (#5800).

use crate::app::{App, CurveInProgress};
use tracedraw_core::geometry::Point;

#[test]
fn shift_keeps_segments_straight_and_ctrl_waits_for_a_base_line() {
    let mut app = App::headless();
    // Ctrl chosen as the constrain key (Options > Tools; Shift at first, #5655).
    app.settings.curves.constrain_key = crate::prefs::ConstrainKey::Ctrl;
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    let ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
    app.curve = Some(CurveInProgress {
        nodes: vec![(Point::new(0.0, 0.0), None)],
        ..Default::default()
    });
    // Off: the constrain key (Ctrl) holds the first segment, Shift not.
    assert!(app.constrain_held(&ctrl));
    assert!(!app.constrain_held(&shift));
    app.settings.curves.shift_straight = true;
    // On: Shift holds it level, upright or at 45 degrees.
    assert!(app.constrain_held(&shift));
    assert_eq!(app.constrain_step(), 45.0);
    let q = app.curve_point(Point::new(10.0, 1.0), true);
    assert!(q.y.abs() < 1e-9, "{q:?}");
    // Ctrl waits for a base line: none yet with one node.
    assert!(!app.constrain_held(&ctrl));
    if let Some(c) = app.curve.as_mut() {
        c.nodes.push((Point::new(10.0, 0.0), None));
    }
    assert!(app.constrain_held(&ctrl));
    assert_eq!(app.constrain_step(), app.settings.constrain_angle);
}

#[test]
fn every_text_underline_is_off_at_first() {
    let app = App::headless();
    assert!(!app.settings.spelling.underline_every_text);
    assert!(app.page_misspelled_marks().is_empty());
}

/// #6442: a stand-in chosen for a missing font moves the underlines of
/// the misspelled words with the words, the drawing unchanged.
#[test]
fn every_text_underlines_follow_a_stand_in_font() {
    use tracedraw_core::ShapeKind;
    let mut app = App::headless();
    app.settings.spelling.underline_misspelled = true;
    app.settings.spelling.underline_every_text = true;
    let family = "Nowhere Grotesk 6442";
    app.new_shape(ShapeKind::Text {
        spans: vec![tracedraw_core::TextSpan::new("WWWiiiiii qzxvbn", family, 24.0)],
        origin: Point::new(10.0, 50.0),
        frame: None,
        align: tracedraw_core::TextAlign::Left,
        para: Default::default(),
        on_path: None,
    })
    .expect("text");
    let fonts = tracedraw_text::fonts();
    let before = app.page_misspelled_marks();
    let Some(first) = before.first().copied() else {
        return;
    };
    let auto = fonts.substitute(family);
    let Some(other) = app
        .font_families
        .iter()
        .find(|f| Some(f.as_str()) != auto.as_deref())
        .cloned()
    else {
        return;
    };
    fonts.set_substitute(family, Some(&other));
    let after = app.page_misspelled_marks();
    let width = |m: (Point, Point, f64)| (m.1 - m.0).hypot();
    let changed = after
        .first()
        .is_some_and(|m| (m.0 - first.0).hypot() > 1e-6 || (width(*m) - width(first)).abs() > 1e-6);
    let fresh = {
        *app.page_spelling_marks.borrow_mut() = None;
        app.page_misspelled_marks()
    };
    fonts.set_substitute(family, None);
    assert_eq!(*after, *fresh, "the marks of the new layout");
    assert!(changed || *fresh == *before);
}

#[test]
fn a_layer_keeps_its_wireframe_colour_with_undo() {
    use tracedraw_core::{Color, Command};
    let mut app = App::headless();
    let layer = app.doc().pages[0].layers[0].id;
    assert_eq!(app.doc().layer_color(layer), None);
    assert!(!app.settings.wire_layer_colors);
    let red = Color::rgb8(255, 0, 0);
    app.run(Command::SetLayerColor { layer, color: Some(red) });
    assert_eq!(app.doc().layer_color(layer), Some(red));
    app.undo();
    assert_eq!(app.doc().layer_color(layer), None);
}

#[test]
fn collapse_layer_folds_the_layer_of_the_selection() {
    use tracedraw_core::{geometry::Rect, ShapeKind};
    let mut app = App::headless();
    let id = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            radius: 0.0,
            corners: None,
        })
        .expect("box");
    app.selection = vec![id];
    let (layer, _) = app.doc().locate(id).expect("on a layer");
    app.collapse_selection_layers();
    assert!(app.objects_collapsed.contains(&layer));
    assert!(!app.settings.objects_layers_only);
    assert!(!app.settings.guides_grouped);
    assert!(!app.settings.progress_every_file);
}

#[test]
fn the_tracecut_panel_opens_one_tool_and_clicks_add_weeding_lines() {
    use crate::tracecut::ToolId;
    use crate::ui::dialogs::Dialog;
    use tracedraw_core::{geometry::Rect, ShapeKind};
    use tracedraw_tracecut::cut::weed::WeedSpec;
    let mut app = App::headless();
    app.open_tracecut_tool(ToolId::Weeding);
    assert!(matches!(&app.dialog, Dialog::TraceCut(st) if st.focused && st.tool == ToolId::Weeding));
    app.open_tracecut();
    assert!(matches!(&app.dialog, Dialog::TraceCut(st) if !st.focused));
    let mut ids = Vec::new();
    for x in [0.0, 30.0] {
        ids.push(
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("box"),
        );
    }
    app.selection = ids.clone();
    // Halfway between the two boxes, in the outlines' page space.
    use tracedraw_core::geometry::Shape as _;
    let o = app.tracecut_outlines(&ids);
    let (a, b) = (o[0][0].bounding_box(), o[1][0].bounding_box());
    let mid = Point::new((a.x1 + b.x0) / 2.0, (a.y0 + a.y1) / 2.0);
    let spec = WeedSpec::default();
    let plain = app.tracecut_weeding(&spec).preview.len();
    let clicked = app
        .tracecut_weeding_with(&spec, &[(mid, true)])
        .preview
        .len();
    assert_eq!(clicked, plain + 1);
}

#[test]
fn crop_handles_show_arrows_at_first() {
    let app = App::headless();
    assert!(!app.settings.crop_handle_crosshair);
}

#[test]
fn page_overview_moves_and_copies_picked_pages_in_one_undo_step() {
    let mut app = App::headless();
    for _ in 0..3 {
        app.add_page();
    }
    let ids: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
    let order = |app: &App| app.doc().pages.iter().map(|p| p.id).collect::<Vec<_>>();
    // Pages 1 and 3 to the end.
    app.overview_move_pages(&[ids[0], ids[2]], 4, false);
    assert_eq!(order(&app), vec![ids[1], ids[3], ids[0], ids[2]]);
    app.undo();
    assert_eq!(order(&app), ids);
    // Page 4 copied to the front.
    app.overview_move_pages(&[ids[3]], 0, true);
    let now = order(&app);
    assert_eq!(now.len(), 5);
    assert!(!ids.contains(&now[0]));
    assert_eq!(&now[1..], &ids[..]);
    app.undo();
    assert_eq!(order(&app), ids);
    assert_eq!(app.settings.page_overview_layout, crate::settings::PageOverviewLayout::Grid);
}

#[test]
fn the_background_eraser_takes_the_background_and_leaves_the_object() {
    use crate::pixel_edit::{BrushOpts, PixelImage, PixelTool, Stroke};
    use image::{Rgba, RgbaImage};
    // White background, a black block on the right half.
    let mut img = RgbaImage::from_pixel(40, 20, Rgba([255, 255, 255, 255]));
    for y in 0..20 {
        for x in 20..40 {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
    let mut pi = PixelImage::new(img);
    let o = BrushOpts {
        size: 16.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        tolerance: 30,
        ..Default::default()
    };
    // The brush's centre on the white, its edge over the black.
    let mut s = Stroke::new(PixelTool::BackgroundEraser, o, &pi, (0.0, 0.0));
    s.to(&mut pi, 16.0, 10.0);
    assert_eq!(pi.img.get_pixel(14, 10)[3], 0, "the white goes");
    assert_eq!(pi.img.get_pixel(22, 10)[3], 255, "the black stays");
}

#[test]
fn the_mixer_brush_mixes_its_paint_with_what_it_passes() {
    use crate::pixel_edit::{BrushOpts, PixelImage, PixelTool, Stroke};
    use image::{Rgba, RgbaImage};
    // Red on the left, blue paint on the brush, dragged left to right.
    let mut img = RgbaImage::from_pixel(60, 20, Rgba([255, 255, 255, 255]));
    for y in 0..20 {
        for x in 0..20 {
            img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    let mut pi = PixelImage::new(img);
    let o = BrushOpts {
        size: 6.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        color: [0, 0, 255, 255],
        ..Default::default()
    };
    let mut s = Stroke::new(PixelTool::MixerBrush, o, &pi, (0.0, 0.0));
    for x in (5..=40).step_by(2) {
        s.to(&mut pi, x as f32, 10.0);
    }
    // Past the red, the paint still carries some red into the blue.
    let p = pi.img.get_pixel(24, 10);
    assert!(p[0] > 20 && p[2] > 100, "{p:?}");
}
