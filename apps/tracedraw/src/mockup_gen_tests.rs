//! Effects > Mockup: the ready product photos, the design laid on their
//! print area with a mesh, Displace and Multiply, one undo step, a new
//! template on a selected mockup, the user's own photo, and the approval
//! JPEG.

use crate::app::App;
use crate::mockup::{self, AreaShape, Blend, Clip, MockupSettings, PhotoFile, Surface, FILE_PHOTO, OWN_PHOTO, TEMPLATES};
use tracedraw_core::geometry::{Point, Rect, Shape as _};
use tracedraw_core::live::{Effect, MergeMode};
use tracedraw_core::{Color, Fill, ShapeId, ShapeKind};

/// A red square and a blue disc side by side, selected.
fn design(app: &mut App) -> Vec<ShapeId> {
    let a = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(20.0, 20.0, 60.0, 60.0),
            radius: 0.0,
            corners: None,
        })
        .expect("square");
    app.select(vec![a]);
    app.apply_fill(Fill::Solid(Color::rgb8(220, 30, 30)));
    let b = app
        .new_shape(ShapeKind::Ellipse {
            rect: Rect::new(60.0, 20.0, 100.0, 60.0),
            arc: None,
        })
        .expect("disc");
    app.select(vec![b]);
    app.apply_fill(Fill::Solid(Color::rgb8(30, 60, 220)));
    app.select(vec![a, b]);
    vec![a, b]
}

fn settings(id: &str) -> MockupSettings {
    MockupSettings {
        template: id.into(),
        ..Default::default()
    }
}

/// The page drawn over `area` at `zoom` pixels per mm.
fn render(app: &App, area: Rect, zoom: f64) -> image::RgbaImage {
    let doc = app.doc();
    let (w, h) = (
        (area.width() * zoom).round() as u32,
        (area.height() * zoom).round() as u32,
    );
    let opts = tracedraw_render::RenderOptions {
        width: w,
        height: h,
        view: tracedraw_render::ViewTransform {
            zoom,
            origin_x: -area.x0 * zoom,
            origin_y: area.y1 * zoom,
            stretch_y: 1.0,
        },
        ..Default::default()
    };
    let px = tracedraw_render::render_page(doc, app.page, &opts).expect("render");
    let mut img = image::RgbaImage::new(w, h);
    for (o, p) in img.pixels_mut().zip(px.pixels()) {
        let c = p.demultiply();
        *o = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    img
}

/// The mockup group's photo and design.
fn parts(app: &App, id: ShapeId) -> (tracedraw_core::Shape, tracedraw_core::Shape) {
    let g = app.doc().find_shape(id).expect("mockup").clone();
    let ShapeKind::Group { children } = &g.kind else {
        panic!("a group: {:?}", g.kind);
    };
    assert_eq!(children.len(), 2);
    (children[0].clone(), children[1].clone())
}

#[test]
fn every_template_draws_a_photo_with_its_print_area_on_it() {
    assert!(TEMPLATES.len() >= 10 && TEMPLATES.len() <= 20);
    let mut ids: Vec<_> = TEMPLATES.iter().map(|t| t.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), TEMPLATES.len(), "ids are unique");
    for t in &TEMPLATES {
        let img = mockup::photo(t, 160);
        assert_eq!(img.dimensions(), (160, 120), "{}", t.id);
        let (lo, hi) = img.pixels().fold((255u8, 0u8), |(lo, hi), p| {
            (lo.min(p[1]), hi.max(p[1]))
        });
        assert!(hi - lo > 40, "{}: a photo, not a flat colour", t.id);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.5, 0.5)] {
            let (x, y) = t.surface.at(u, v);
            assert!(
                (0.0..=1600.0).contains(&x) && (0.0..=1200.0).contains(&y),
                "{}: ({u}, {v}) at ({x}, {y})",
                t.id
            );
        }
        assert!(crate::i18n::tr(t.key) != t.key, "{} has a name", t.id);
    }
}

#[test]
fn the_perspective_square_lands_on_the_quad_corners() {
    let q = [(100.0, 50.0), (400.0, 80.0), (380.0, 300.0), (90.0, 330.0)];
    for ((u, v), p) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].iter().zip(q) {
        let (x, y) = mockup::square_to_quad(&q, *u, *v);
        assert!((x - p.0).abs() < 0.01 && (y - p.1).abs() < 0.01, "{u} {v}: {x} {y}");
    }
    // The middle is where the diagonals cross, not the corners' average.
    let (x, y) = mockup::square_to_quad(&q, 0.5, 0.5);
    let cross = |a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)| {
        let den = (a.0 - b.0) * (c.1 - d.1) - (a.1 - b.1) * (c.0 - d.0);
        let t = ((a.0 - c.0) * (c.1 - d.1) - (a.1 - c.1) * (c.0 - d.0)) / den;
        (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
    };
    let m = cross(q[0], q[2], q[1], q[3]);
    assert!((x - m.0).abs() < 0.05 && (y - m.1).abs() < 0.05, "{x} {y} vs {m:?}");
    // A cylinder's middle column is nearer the eye: lower than its sides.
    let c = Surface::Cylinder { cx: 800.0, top: 300.0, bottom: 800.0, r: 200.0, ry: 40.0, span: 140.0 };
    assert!(c.at(0.5, 0.5).1 > c.at(0.0, 0.5).1 + 20.0);
    assert!((c.at(0.5, 0.0).0 - 800.0).abs() < 0.01);
}

#[test]
fn a_mockup_lays_the_design_on_the_shirt_in_one_undo_step() {
    let mut app = App::headless();
    let ids = design(&mut app);
    let before = app.doc().clone();
    app.apply_mockup(&settings("shirt-white"));
    let [m] = app.selection[..] else {
        panic!("the mockup is selected: {:?} ({})", app.selection, app.status);
    };
    for id in &ids {
        assert!(app.doc().find_shape(*id).is_some(), "the design's objects are kept, inside");
    }
    let g = app.doc().find_shape(m).expect("mockup").clone();
    assert_eq!(g.data[0], (mockup::DATA_KEY.to_string(), "shirt-white".to_string()));
    assert_eq!(g.data[1].0, mockup::SETTINGS_KEY);
    let (photo, design) = parts(&app, m);
    assert!(matches!(photo.kind, ShapeKind::Bitmap { width_px: 1600, height_px: 1200, .. }));
    let page = app.page_rect();
    let pb = photo.bounds();
    assert!(page.contains(pb.origin()) && pb.width() > page.width() * 0.8);
    let kinds: Vec<_> = design
        .effects
        .iter()
        .map(|e| match e {
            Effect::MeshEnvelope { .. } => "mesh",
            Effect::Displace { .. } => "displace",
            Effect::Transparency { merge: MergeMode::Multiply, .. } => "multiply",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["mesh", "displace", "multiply"]);
    // The design now sits on the chest of the photo.
    let shown = tracedraw_core::live::evaluate(&design).main.page_path().bounding_box();
    let unit = pb.width() / 1600.0;
    let chest = Rect::new(
        pb.x0 + 620.0 * unit,
        pb.y1 - 760.0 * unit,
        pb.x0 + 980.0 * unit,
        pb.y1 - 290.0 * unit,
    );
    assert!(
        shown.center().distance(Point::new(chest.center().x, shown.center().y)) < 3.0
            && chest.inflate(8.0, 8.0).contains(shown.origin())
            && chest.inflate(8.0, 8.0).contains(Point::new(shown.x1, shown.y1)),
        "{shown:?} in {chest:?}"
    );
    // The design keeps its proportions: twice as wide as tall.
    assert!((shown.width() / shown.height() - 2.0).abs() < 0.35, "{shown:?}");
    // One undo brings the drawing back as it was.
    app.undo();
    assert_eq!(app.doc().pages[0].layers, before.pages[0].layers);
}

#[test]
fn the_print_takes_the_shirt_and_the_mug_and_shows_on_black() {
    for (id, multiply) in [("shirt-white", true), ("shirt-black", false), ("mug-white", true)] {
        let mut app = App::headless();
        design(&mut app);
        app.apply_mockup(&settings(id));
        let m = app.selection[0];
        let (photo, design) = parts(&app, m);
        assert_eq!(
            design.effects.iter().any(|e| matches!(e, Effect::Transparency { .. })),
            multiply,
            "{id}"
        );
        let area = photo.bounds();
        let img = render(&app, area, 3.0);
        let shown = tracedraw_core::live::evaluate(&design).main.page_path().bounding_box();
        // The red square's middle: the left quarter of the design.
        let p = Point::new(shown.x0 + shown.width() * 0.25, shown.center().y);
        let px = img.get_pixel(((p.x - area.x0) * 3.0) as u32, ((area.y1 - p.y) * 3.0) as u32);
        assert!(px[0] > px[1] + 50 && px[0] > px[2] + 50, "{id}: red shows {px:?}");
        // The blue disc's middle.
        let q = Point::new(shown.x0 + shown.width() * 0.75, shown.center().y);
        let px = img.get_pixel(((q.x - area.x0) * 3.0) as u32, ((area.y1 - q.y) * 3.0) as u32);
        assert!(px[2] > px[0] + 50, "{id}: blue shows {px:?}");
    }
}

#[test]
fn the_mug_wraps_the_design_round_its_body() {
    let mut app = App::headless();
    design(&mut app);
    app.apply_mockup(&settings("mug-white"));
    let (_, design) = parts(&app, app.selection[0]);
    let Some(Effect::MeshEnvelope { points, cols, .. }) = design.effects.first() else {
        panic!("a mesh");
    };
    let w = usize::from(*cols) + 1;
    // A level row of the mesh: its middle hangs lower than its ends (the
    // front of the cylinder), and its columns crowd towards the sides.
    let row: Vec<Point> = points[4 * w..5 * w].to_vec();
    assert!(row[w / 2].y < row[0].y.min(row[w - 1].y) - 0.5, "{row:?}");
    let gaps: Vec<f64> = row.windows(2).map(|p| p[1].x - p[0].x).collect();
    assert!(gaps[w / 2] > gaps[0] * 1.05, "{gaps:?}");
}

#[test]
fn a_selected_mockup_takes_another_template_and_the_same_design() {
    let mut app = App::headless();
    let ids = design(&mut app);
    app.apply_mockup(&settings("shirt-white"));
    let first = app.selection[0];
    let photo_rect = parts(&app, first).0.bounds();
    let mut s = settings("tote");
    s.areas[0].size = 0.5;
    s.areas[0].blend = Blend::Mode(MergeMode::Normal);
    app.apply_mockup(&s);
    let [second] = app.selection[..] else {
        panic!("{:?}", app.selection);
    };
    assert!(app.doc().find_shape(first).is_none());
    let g = app.doc().find_shape(second).expect("mockup");
    assert_eq!(g.data[0].1, "tote");
    let (photo, design) = parts(&app, second);
    assert!((photo.bounds().x0 - photo_rect.x0).abs() < 1e-6, "same place");
    let ShapeKind::Group { children } = &design.kind else {
        panic!();
    };
    assert_eq!(children.iter().map(|c| c.id).collect::<Vec<_>>(), ids);
    assert!(!design.effects.iter().any(|e| matches!(e, Effect::Transparency { .. })), "Normal");
    assert_eq!(app.doc().pages[0].layers.iter().map(|l| l.shapes.len()).sum::<usize>(), 1);
}

#[test]
fn the_own_photo_carries_the_design_and_needs_a_picture() {
    let mut app = App::headless();
    let ids = design(&mut app);
    app.apply_mockup(&settings(OWN_PHOTO));
    assert_eq!(app.status, crate::i18n::tr("status.mockup_select_photo"));
    assert_eq!(app.selection, ids, "nothing changed");
    let img = image::RgbaImage::from_fn(400, 300, |x, y| {
        let v = (120 + (x / 4 + y / 3) % 100) as u8;
        image::Rgba([v, v, v, 255])
    });
    let pic = app.place_image_at(img, Some("Wall".into()), Some((150.0, 150.0))).expect("picture");
    let mut sel = ids.clone();
    sel.push(pic);
    app.select(sel);
    app.apply_mockup(&settings(OWN_PHOTO));
    let m = app.selection[0];
    let (photo, design) = parts(&app, m);
    assert_eq!(photo.id, pic, "the user's picture is the photo");
    let pb = photo.bounds();
    let shown = tracedraw_core::live::evaluate(&design).main.page_path().bounding_box();
    assert!(pb.contains(shown.origin()) && pb.contains(Point::new(shown.x1, shown.y1)), "{shown:?} {pb:?}");
}

#[test]
fn nothing_selected_tells_what_to_select() {
    let mut app = App::headless();
    app.select(vec![]);
    app.apply_mockup(&settings("mug-black"));
    assert_eq!(app.status, crate::i18n::tr("status.mockup_select_design"));
    assert!(app.doc().pages[0].layers.iter().all(|l| l.shapes.is_empty()));
}

#[test]
fn the_approval_jpeg_is_the_photo_with_its_caption() {
    let mut app = App::headless();
    design(&mut app);
    app.apply_mockup(&settings("cards"));
    let plain = app.mockup_jpeg(800, "").expect("jpeg");
    let img = image::load_from_memory_with_format(&plain, image::ImageFormat::Jpeg).expect("decodes");
    assert_eq!((img.width(), img.height()), (800, 600));
    let with = app.mockup_jpeg(800, "Para aprovação").expect("jpeg");
    let img = image::load_from_memory_with_format(&with, image::ImageFormat::Jpeg)
        .expect("decodes")
        .to_rgb8();
    assert_eq!(img.width(), 800);
    assert!(img.height() > 600, "a band for the caption");
    // The band is white with dark letters in it.
    let band: Vec<u8> = (600..img.height())
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .map(|(x, y)| img.get_pixel(x, y)[0])
        .collect();
    assert!(band.iter().filter(|v| **v > 240).count() > band.len() / 2);
    assert!(band.iter().any(|v| *v < 120), "the caption is written");
}

/// A grey photo of a wall, 400 by 300 pixels, placed on the page.
fn wall(app: &mut App) -> ShapeId {
    let img = image::RgbaImage::from_fn(400, 300, |x, y| {
        let v = (150 + (x / 4 + y / 3) % 90) as u8;
        image::Rgba([v, v, v, 255])
    });
    app.place_image_at(img, Some("Wall".into()), Some((150.0, 150.0))).expect("picture")
}

/// The mockup's children.
fn children(app: &App, id: ShapeId) -> Vec<tracedraw_core::Shape> {
    let g = app.doc().find_shape(id).expect("mockup");
    let ShapeKind::Group { children } = &g.kind else {
        panic!("a group");
    };
    children.clone()
}

/// A design group of a mockup child (in a clip frame or not).
fn design_of(c: &tracedraw_core::Shape) -> tracedraw_core::Shape {
    match &c.kind {
        ShapeKind::Group { .. } => c.clone(),
        ShapeKind::ClipFrame { contents, .. } => contents[0].clone(),
        k => panic!("a design: {k:?}"),
    }
}

#[test]
fn a_drawn_object_chosen_as_background_carries_the_design() {
    let mut app = App::headless();
    let ids = design(&mut app);
    // A drawn product: a light grey rounded box under the design.
    let bg = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 160.0, 120.0),
            radius: 6.0,
            corners: None,
        })
        .expect("box");
    app.select(vec![bg]);
    app.apply_fill(Fill::Solid(Color::rgb8(225, 225, 225)));
    app.choose_mockup_background();
    assert_eq!(app.mockup.template, OWN_PHOTO);
    assert_eq!(app.mockup.background, Some(bg));
    let mut sel = ids.clone();
    sel.push(bg);
    app.select(sel);
    let s = app.mockup.clone();
    app.apply_mockup(&s);
    let m = app.selection[0];
    let ch = children(&app, m);
    assert_eq!(ch.len(), 2);
    assert_eq!(ch[0].id, bg, "the drawn box is the background");
    let ShapeKind::Group { children: parts } = &ch[1].kind else {
        panic!("design");
    };
    assert_eq!(parts.iter().map(|p| p.id).collect::<Vec<_>>(), ids);
    // Light background: the ink multiplies.
    assert!(ch[1].effects.iter().any(|e| matches!(e, Effect::Transparency { merge: MergeMode::Multiply, .. })));
    let shown = tracedraw_core::live::evaluate(&ch[1]).main.page_path().bounding_box();
    assert!(ch[0].bounds().inflate(1.0, 1.0).contains(shown.origin()), "{shown:?}");
    // Its settings come back when it is selected.
    let back = app.mockup_settings_of(m, &MockupSettings::default()).expect("settings");
    assert_eq!(back.template, OWN_PHOTO);
    assert_eq!(back.areas, s.areas());
}

#[test]
fn a_picture_file_is_the_background() {
    let mut app = App::headless();
    design(&mut app);
    let img = image::RgbaImage::from_fn(300, 600, |x, _| image::Rgba([200, 180, (x % 255) as u8, 255]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let f = PhotoFile::from_bytes(&png, "tall").expect("reads");
    assert_eq!((f.width, f.height), (300, 600));
    let mut s = settings(FILE_PHOTO);
    s.apply_mockup_without_file_is_refused(&mut app);
    s.file = Some(f);
    app.apply_mockup(&s);
    let ch = children(&app, app.selection[0]);
    let b = ch[0].bounds();
    assert!(matches!(ch[0].kind, ShapeKind::Bitmap { .. }));
    assert!((b.height() / b.width() - 2.0).abs() < 0.01, "keeps its proportions: {b:?}");
    assert_eq!(ch[0].name.as_deref(), Some("tall"));
}

trait Refused {
    fn apply_mockup_without_file_is_refused(&self, app: &mut App);
}

impl Refused for MockupSettings {
    fn apply_mockup_without_file_is_refused(&self, app: &mut App) {
        let before = app.selection.clone();
        app.apply_mockup(self);
        assert_eq!(app.status, crate::i18n::tr("status.mockup_open_picture"));
        assert_eq!(app.selection, before);
    }
}

#[test]
fn several_print_areas_take_the_design_or_one_object_each() {
    for per_area in [false, true] {
        let mut app = App::headless();
        let ids = design(&mut app);
        let pic = wall(&mut app);
        app.select(ids.clone());
        let mut s = settings(OWN_PHOTO);
        s.background = Some(pic);
        s.areas[0].shape = AreaShape::Quad {
            corners: [(0.05, 0.1), (0.45, 0.1), (0.45, 0.9), (0.05, 0.9)],
            bulge: 0.0,
            wrap: 0.0,
            arc: 0.0,
        };
        let mut second = s.areas[0].clone();
        second.shape = AreaShape::Quad {
            corners: [(0.55, 0.1), (0.95, 0.1), (0.95, 0.9), (0.55, 0.9)],
            bulge: 0.0,
            wrap: 0.0,
            arc: 0.0,
        };
        second.clip = Clip::Area;
        s.areas.push(second);
        s.one_per_area = per_area;
        app.apply_mockup(&s);
        let ch = children(&app, app.selection[0]);
        assert_eq!(ch.len(), 3, "the background and two designs");
        assert!(matches!(ch[2].kind, ShapeKind::ClipFrame { .. }), "the second is clipped");
        let count = |c: &tracedraw_core::Shape| match &design_of(c).kind {
            ShapeKind::Group { children } => children.len(),
            _ => 0,
        };
        let expected = if per_area { 1 } else { 2 };
        assert_eq!((count(&ch[1]), count(&ch[2])), (expected, expected), "per area {per_area}");
        // Every id stays unique.
        let mut all = Vec::new();
        fn walk(s: &tracedraw_core::Shape, out: &mut Vec<ShapeId>) {
            out.push(s.id);
            match &s.kind {
                ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
                ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, out);
                    contents.iter().for_each(|c| walk(c, out));
                }
                _ => {}
            }
        }
        for c in &ch {
            walk(c, &mut all);
        }
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n, "unique ids");
        // The left design lies on the left half of the wall, the right one on the right.
        let wb = ch[0].bounds();
        let l = tracedraw_core::live::evaluate(&design_of(&ch[1])).main.page_path().bounding_box();
        let r = tracedraw_core::live::evaluate(&design_of(&ch[2])).main.page_path().bounding_box();
        assert!(l.x1 <= wb.center().x + 1.0 && r.x0 >= wb.center().x - 1.0, "{l:?} {r:?} {wb:?}");
        // Applying again keeps two areas and the same objects.
        let s2 = app.mockup_settings_of(app.selection[0], &s).expect("settings");
        app.apply_mockup(&s2);
        assert_eq!(children(&app, app.selection[0]).len(), 3);
        let _ = &ids;
    }
}

#[test]
fn the_quad_area_lands_on_its_corners_and_wraps_like_the_mug() {
    let q = Surface::Quad {
        corners: [(100.0, 200.0), (500.0, 220.0), (520.0, 600.0), (90.0, 580.0)],
        bulge: 0.0,
        wrap: 0.0,
        arc: 0.0,
    };
    for (u, v, c) in [(0.0, 0.0, (100.0, 200.0)), (1.0, 0.0, (500.0, 220.0)), (1.0, 1.0, (520.0, 600.0)), (0.0, 1.0, (90.0, 580.0))] {
        let p = q.at(u, v);
        assert!((p.0 - c.0).abs() < 0.01 && (p.1 - c.1).abs() < 0.01, "{p:?} {c:?}");
    }
    // The mug's cylinder as four corners with wrap and arc is the same surface.
    let mug = mockup::template("mug-white").expect("mug").surface;
    let AreaShape::Quad { corners, bulge, wrap, arc } = mug.to_quad() else {
        panic!("quad");
    };
    let same = Surface::Quad {
        corners: corners.map(|(x, y)| (x * crate::mockup_photos::REF_W, y * crate::mockup_photos::REF_H)),
        bulge,
        wrap,
        arc,
    };
    for i in 0..=4 {
        for j in 0..=4 {
            let (u, v) = (i as f32 / 4.0, j as f32 / 4.0);
            let (a, b) = (mug.at(u, v), same.at(u, v));
            assert!((a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05, "{u} {v}: {a:?} {b:?}");
        }
    }
}

#[test]
fn merge_mode_opacity_light_and_grain_go_on_the_print() {
    let mut app = App::headless();
    design(&mut app);
    let mut s = settings("shirt-black");
    s.areas[0].blend = Blend::Mode(MergeMode::Screen);
    s.areas[0].opacity = 0.6;
    s.areas[0].light = mockup::Light::Shadows;
    s.areas[0].grain = 0.3;
    s.areas[0].angle = 30.0;
    app.apply_mockup(&s);
    let (_, d) = parts(&app, app.selection[0]);
    assert!(d.effects.iter().any(|e| matches!(
        e,
        Effect::Displace { shade: tracedraw_core::live::SurfaceShade::Multiply, .. }
    )));
    assert!(d.effects.iter().any(|e| matches!(e, Effect::Grain { .. })));
    let t = d.effects.iter().find_map(|e| match e {
        Effect::Transparency { merge, mask, .. } => Some((*merge, mask.clone())),
        _ => None,
    });
    let (merge, mask) = t.expect("transparency");
    assert_eq!(merge, MergeMode::Screen);
    let Fill::Solid(c) = mask else { panic!() };
    assert!((c.to_rgb_f32()[0] - 0.6).abs() < 0.01, "60 % opaque: {c:?}");
    // Turned: the mesh's bottom row climbs.
    let Some(Effect::MeshEnvelope { points, cols, .. }) = d.effects.first() else {
        panic!();
    };
    let w = usize::from(*cols) + 1;
    assert!(points[w - 1].y > points[0].y + 1.0, "{:?} {:?}", points[0], points[w - 1]);
}

/// #5377: a colour chosen beside the opacity prints the design in that
/// one colour; none keeps its own colours.
#[test]
fn a_chosen_colour_prints_the_design_in_it() {
    fn fills(s: &tracedraw_core::Shape, out: &mut Vec<Color>) {
        if let Fill::Solid(c) = &s.fill {
            out.push(*c);
        }
        if let ShapeKind::Group { children } = &s.kind {
            for c in children {
                fills(c, out);
            }
        }
    }
    let green = Color::rgb8(0, 160, 60);
    for color in [None, Some(green)] {
        let mut app = App::headless();
        design(&mut app);
        let mut s = settings("shirt-white");
        s.areas[0].color = color;
        app.apply_mockup(&s);
        let (_, d) = parts(&app, app.selection[0]);
        let mut found = Vec::new();
        fills(&d, &mut found);
        assert_eq!(found.len(), 2, "{found:?}");
        match color {
            Some(c) => assert!(found.iter().all(|f| *f == c), "{found:?}"),
            None => assert!(found.contains(&Color::rgb8(220, 30, 30)), "{found:?}"),
        }
    }
}

#[test]
fn an_area_from_a_selected_rectangle_and_the_live_preview() {
    let mut app = App::headless();
    let ids = design(&mut app);
    let pic = wall(&mut app);
    app.select(vec![pic]);
    app.choose_mockup_background();
    let wb = app.doc().find_shape(pic).unwrap().bounds();
    // A rectangle over the wall's right half.
    let r = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(wb.center().x, wb.y0, wb.x1, wb.y1),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
    app.select(vec![r]);
    app.mockup_area_from_selection();
    let AreaShape::Quad { corners, .. } = app.mockup.areas[0].shape else {
        panic!("{:?}", app.mockup.areas[0].shape);
    };
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
    assert!(near(corners[0], (0.5, 0.0)) && near(corners[2], (1.0, 1.0)), "{corners:?}");
    app.select(ids);
    let s = app.mockup.clone();
    let (img, area) = app.mockup_preview(&s, 300).expect("preview");
    assert_eq!(img.width(), 300);
    assert!((area.width() - wb.width()).abs() < 1e-6);
    // The preview built nothing in the drawing.
    assert!(app.doc().find_shape(pic).is_some());
    assert!(app.selected_mockup().is_none());
}

#[test]
fn a_template_keeps_its_picture_and_areas_and_png_export_is_see_through() {
    let mut app = App::headless();
    design(&mut app);
    let mut s = settings("mug-white");
    s.areas[0].opacity = 0.8;
    let t = app.mockup_template_from(&s, "Mug").expect("template");
    assert!(matches!(t.areas[0].shape, AreaShape::Quad { wrap, .. } if wrap > 100.0));
    let back = mockup::saved::from_json(&mockup::saved::to_json(&t)).expect("reads back");
    assert_eq!(back.name, "Mug");
    assert_eq!((back.width, back.height), (t.width, t.height));
    assert_eq!(back.areas, t.areas);
    app.use_saved_mockup(&back);
    assert_eq!(app.mockup.source(), mockup::Source::File);
    let s = app.mockup.clone();
    app.apply_mockup(&s);
    assert!(app.selected_mockup().is_some());
    let png = app.mockup_image(600, "", mockup::Format::Png, 90).expect("png");
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).expect("decodes");
    assert!(img.color().has_alpha());
}

/// Every template with the test design, into `$MOCKUP_SHOTS`, to look at.
#[test]
#[ignore]
fn mockup_shots() {
    let Some(dir) = std::env::var_os("MOCKUP_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    tracedraw_text::install();
    for t in &TEMPLATES {
        let mut app = App::headless();
        design(&mut app);
        app.apply_mockup(&settings(t.id));
        let bytes = app.mockup_jpeg(800, "").expect("jpeg");
        std::fs::write(dir.join(format!("{}.jpg", t.id)), bytes).unwrap();
    }
}

/// The new kinds of mockup into `$MOCKUP_SHOTS`: a wall with two areas,
/// one wrapped and clipped, and a black shirt with Screen.
#[test]
#[ignore]
fn mockup_shots_areas() {
    let Some(dir) = std::env::var_os("MOCKUP_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::headless();
    let ids = design(&mut app);
    let pic = wall(&mut app);
    app.select(ids.clone());
    let mut s = settings(OWN_PHOTO);
    s.background = Some(pic);
    s.areas[0].shape = AreaShape::Quad {
        corners: [(0.08, 0.15), (0.42, 0.2), (0.44, 0.85), (0.06, 0.8)],
        bulge: 0.0,
        wrap: 0.0,
        arc: 0.0,
    };
    let mut b = s.areas[0].clone();
    b.shape = AreaShape::Quad {
        corners: [(0.55, 0.2), (0.95, 0.2), (0.95, 0.8), (0.55, 0.8)],
        bulge: 0.0,
        wrap: 140.0,
        arc: 0.08,
    };
    b.clip = Clip::Area;
    b.fit = mockup::Fit::Stretch;
    b.angle = 0.0;
    s.areas.push(b);
    let (img, _) = app.mockup_preview(&s, 800).expect("preview");
    img.save(dir.join("areas-preview.png")).unwrap();
    app.apply_mockup(&s);
    std::fs::write(dir.join("areas.jpg"), app.mockup_jpeg(800, "").unwrap()).unwrap();
    let mut app = App::headless();
    design(&mut app);
    let mut s = settings("shirt-black");
    s.areas[0].blend = Blend::Mode(MergeMode::Screen);
    s.areas[0].grain = 0.4;
    s.areas[0].angle = -12.0;
    app.apply_mockup(&s);
    std::fs::write(dir.join("shirt-screen.jpg"), app.mockup_jpeg(800, "").unwrap()).unwrap();
}
