//! Fountain fills, see-through objects and cut-out pictures through the
//! export formats and back: a fill whose line starts and ends inside its
//! object comes back in the same place from SVG, PDF and EPS (it came
//! back spread over the whole object, by its angle alone), and EPS, which
//! has no transparency, leaves out what is all clear, lightens what is
//! partly clear and masks a picture's clear parts.

use tracedraw_core::{
    geometry::{Rect, Shape as _},
    id::IdSource,
    style::FountainHandles,
    Color, Document, Fill, Fountain, FountainKind, Point, Shape, ShapeKind, Size, Vec2,
};

fn doc_with(shapes: Vec<Shape>) -> Document {
    let mut doc = Document::new("t", Size::new(200.0, 150.0));
    let mut ids = doc.ids().clone();
    let shapes = shapes
        .into_iter()
        .map(|mut s| {
            s.id = ids.shape();
            s
        })
        .collect();
    doc.pages[0].layers[0].shapes = shapes;
    doc.set_ids(ids);
    doc
}

const BOX: Rect = Rect::new(40.0, 50.0, 120.0, 110.0);

fn ellipse(fill: Fill) -> Shape {
    let mut s = Shape::new(
        tracedraw_core::ShapeId(0),
        ShapeKind::Ellipse {
            rect: BOX,
            arc: None,
        },
    );
    s.fill = fill;
    s.stroke = None;
    s
}

/// A two-colour fill of `kind` whose line runs from `from` to `to` on
/// the page, its bands square to it.
fn placed(kind: FountainKind, from: Point, to: Point) -> Fountain {
    let mut f = Fountain::two(kind, Color::rgb8(200, 0, 0), Color::rgb8(0, 0, 200), 0.0);
    let d = to - from;
    let rel = |p: Point| Fountain::page_to_rel(BOX, p);
    f.set_handles(
        BOX,
        FountainHandles {
            start: rel(from),
            end: rel(to),
            skew: rel(from + Vec2::new(-d.y, d.x)),
        },
    );
    f
}

fn fountains(shapes: &[Shape], out: &mut Vec<(Fountain, Rect)>) {
    for s in shapes {
        match &s.kind {
            ShapeKind::Group { children } => fountains(children, out),
            ShapeKind::ClipFrame { contents, .. } => fountains(contents, out),
            _ => {
                if let Fill::Fountain(f) = &s.fill {
                    out.push((f.clone(), s.bounds()));
                }
            }
        }
    }
}

/// The fill's parameter at nine places of its object's box.
fn params(f: &Fountain, b: Rect) -> Vec<f64> {
    let mut f = f.clone();
    if f.handles.is_none() {
        f.handles = Some(f.default_handles(b));
    }
    let mut out = Vec::new();
    for v in [0.1, 0.5, 0.9] {
        for u in [0.1, 0.5, 0.9] {
            let p = Point::new(b.x0 + u * b.width(), b.y0 + v * b.height());
            out.push(f.param_at(b, p).expect("placed by its nodes"));
        }
    }
    out
}

fn came_back(doc: &Document, format: &str) -> Vec<Shape> {
    let mut ids = IdSource::default();
    match format {
        "svg" => {
            let svg = tracedraw_io::svg::page_to_svg(doc, 0);
            tracedraw_io::svg_import::parse(&svg, &mut ids)
                .expect("svg reads")
                .shapes
        }
        "pdf" => {
            let pdf = tracedraw_io::pdf::document_to_pdf(doc);
            let imp = tracedraw_io::pdf_import::parse(&pdf, &mut ids).expect("pdf reads");
            tracedraw_io::pdf_import::to_document(imp, "t").pages[0].layers[0]
                .shapes
                .clone()
        }
        _ => {
            let eps = tracedraw_io::eps::page_to_eps(doc, 0);
            tracedraw_io::eps_import::parse(eps.as_bytes(), &mut ids)
                .expect("eps reads")
                .shapes
        }
    }
}

#[test]
fn a_fill_placed_inside_its_object_comes_back_in_its_place() {
    let cases = [
        (
            FountainKind::Linear,
            Point::new(70.0, 60.0),
            Point::new(105.0, 95.0),
        ),
        (
            FountainKind::Radial,
            Point::new(95.0, 70.0),
            Point::new(110.0, 70.0),
        ),
    ];
    for (kind, from, to) in cases {
        let f = placed(kind, from, to);
        let want = params(&f, BOX);
        let doc = doc_with(vec![ellipse(Fill::Fountain(f))]);
        for format in ["svg", "pdf", "eps"] {
            let mut got = Vec::new();
            fountains(&came_back(&doc, format), &mut got);
            let (g, b) = got
                .first()
                .unwrap_or_else(|| panic!("{format} {kind:?}: no fountain fill came back"));
            assert_eq!(g.kind, kind, "{format}");
            let have = params(g, *b);
            for (w, h) in want.iter().zip(&have) {
                assert!(
                    (w - h).abs() < 0.03,
                    "{format} {kind:?}: {want:?} came back {have:?}"
                );
            }
        }
    }
}

/// A fill placed by its angle alone on a box that is not square: 45
/// degrees stays 45 degrees and the fill takes no nodes. SVG gave the
/// line the box's diagonal, a different angle.
#[test]
fn a_fill_by_its_angle_comes_back_by_its_angle() {
    let f = Fountain::two(
        FountainKind::Linear,
        Color::rgb8(200, 0, 0),
        Color::rgb8(0, 0, 200),
        45.0,
    );
    let want = params(&f, BOX);
    let doc = doc_with(vec![ellipse(Fill::Fountain(f))]);
    for format in ["svg", "pdf", "eps"] {
        let mut got = Vec::new();
        fountains(&came_back(&doc, format), &mut got);
        let (g, b) = got.first().unwrap_or_else(|| panic!("{format}: no fill"));
        let have = params(g, *b);
        for (w, h) in want.iter().zip(&have) {
            assert!((w - h).abs() < 0.03, "{format}: {want:?} came back {have:?}");
        }
        assert!(
            ((g.angle - 45.0).rem_euclid(360.0)).min((45.0 - g.angle).rem_euclid(360.0)) < 0.5,
            "{format}: {}",
            g.angle
        );
        assert!(g.handles.is_none(), "{format}: {:?}", g.handles);
    }
}

fn rect(b: Rect, fill: Fill) -> Shape {
    let mut s = Shape::new(
        tracedraw_core::ShapeId(0),
        ShapeKind::Rect {
            rect: b,
            radius: 0.0,
            corners: None,
        },
    );
    s.fill = fill;
    s.stroke = None;
    s
}

#[test]
fn eps_leaves_out_what_is_clear_and_lightens_what_is_partly_clear() {
    let mut clear = rect(
        Rect::new(10.0, 10.0, 60.0, 60.0),
        Fill::Solid(Color::Cmyk {
            c: 0.0,
            m: 1.0,
            y: 0.0,
            k: 0.0,
        }),
    );
    clear.opacity = 0.0;
    let mut half = rect(
        Rect::new(70.0, 10.0, 120.0, 60.0),
        Fill::Solid(Color::Cmyk {
            c: 1.0,
            m: 0.0,
            y: 0.0,
            k: 0.0,
        }),
    );
    half.opacity = 0.5;
    let eps = tracedraw_io::eps::page_to_eps(&doc_with(vec![clear, half]), 0);
    assert!(!eps.contains("0 1 0 0 setcmykcolor"), "{eps}");
    assert!(eps.contains("0.5 0 0 0 setcmykcolor"), "{eps}");
    assert!(!eps.contains("1 0 0 0 setcmykcolor"), "{eps}");
}

#[test]
fn eps_keeps_the_clear_parts_of_a_picture_clear() {
    // Left half red, right half clear.
    let (w, h) = (4u32, 2u32);
    let mut rgba = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 0, 0] });
        }
    }
    let mut pic = Shape::new(
        tracedraw_core::ShapeId(0),
        ShapeKind::Bitmap {
            rect: Rect::new(20.0, 20.0, 60.0, 40.0),
            width_px: w,
            height_px: h,
            png: tracedraw_io::svg::encode_png(w, h, &rgba).into(),
            fx: None,
        },
    );
    pic.fill = Fill::None;
    pic.stroke = None;
    let doc = doc_with(vec![pic]);
    let eps = tracedraw_io::eps::page_to_eps(&doc, 0);
    assert!(eps.contains("/ImageType 3"), "{eps}");
    let back = came_back(&doc, "eps");
    let png = back
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Bitmap { png, .. } => Some(png.clone()),
            _ => None,
        })
        .expect("the picture comes back");
    let img = image::load_from_memory(&png).expect("png").to_rgba8();
    assert_eq!(img.dimensions(), (w, h));
    assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert_eq!(img.get_pixel(3, 1).0[3], 0);
    // A picture with nothing clear goes out as before.
    let solid = vec![255u8; 16];
    let mut pic = Shape::new(
        tracedraw_core::ShapeId(0),
        ShapeKind::Bitmap {
            rect: Rect::new(20.0, 20.0, 60.0, 40.0),
            width_px: 2,
            height_px: 2,
            png: tracedraw_io::svg::encode_png(2, 2, &solid).into(),
            fx: None,
        },
    );
    pic.fill = Fill::None;
    let eps = tracedraw_io::eps::page_to_eps(&doc_with(vec![pic]), 0);
    assert!(eps.contains("colorimage") && !eps.contains("/ImageType 3"));
}

/// One clip inside another, neither holding the other: what shows is
/// what the two share, not what their boxes share (a fill inside a frame
/// came in as a square as big as the boxes' overlap).
#[test]
fn eps_clips_set_one_in_another_keep_what_they_share() {
    let ps = "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 200 200\n\
        newpath 0 0 moveto 100 0 lineto 0 100 lineto closepath clip newpath\n\
        20 20 moveto 120 20 lineto 120 60 lineto 20 60 lineto closepath clip newpath\n\
        1 0 0 setrgbcolor 0 0 200 200 rectfill\n";
    let mut ids = IdSource::default();
    let shapes = tracedraw_io::eps_import::parse(ps.as_bytes(), &mut ids)
        .expect("reads")
        .shapes;
    let frame = shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::ClipFrame { frame, .. } => Some(frame.local_path()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{shapes:?}"));
    let mm = 25.4 / 72.0;
    let area = frame.area().abs() / (mm * mm);
    assert!((area - 1600.0).abs() < 2.0, "{area}");
}
