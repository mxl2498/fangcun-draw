//! Synthetic pan/zoom benchmark. Optionally pass a new file for raw RGBA output.
use std::{io::Write, time::Instant};
use tracedraw_core::geometry::{BezPath, Shape as _};
use tracedraw_core::{Color, Document, Fill, Point, Rect, Shape, ShapeKind, Size, TextSpan};
use tracedraw_render::render_area_image;

fn main() {
    // Deterministic synthetic glyphs, independent of installed fonts.
    tracedraw_core::document::text_outline::set(|req| {
        let mut p = BezPath::new();
        for (i, _) in req.spans.iter().flat_map(|s| s.text.chars()).enumerate() {
            let x = i as f64 * 2.;
            p.extend(Rect::new(x, 0., x + 1.5, 3.).to_path(0.01));
        }
        p
    });
    let mut doc = Document::new("Grid", Size::new(1200., 800.));
    let mut tile = tiny_skia::Pixmap::new(8, 8).unwrap();
    tile.fill(tiny_skia::Color::from_rgba8(20, 80, 220, 160));
    let png = tile.encode_png().unwrap();
    for i in 0..12000 {
        let x = (i % 150) as f64 * 8.;
        let y = (i / 150) as f64 * 9.;
        let rect = Rect::new(x, y, x + 6.3, y + 5.7);
        let kind = match i % 10 {
            0 => ShapeKind::Bitmap {
                rect,
                width_px: 8,
                height_px: 8,
                png: png.clone().into(),
                fx: None,
            },
            1 => ShapeKind::Text {
                spans: vec![TextSpan::new("ABC", "Test", 10.)],
                origin: Point::new(x, y),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            },
            _ => ShapeKind::Rect {
                rect,
                radius: 0.,
                corners: None,
            },
        };
        let mut shape = Shape::new(doc.ids_mut().shape(), kind);
        shape.fill = Fill::Solid(Color::rgb8(27, 133, 116));
        shape.stroke = None;
        doc.pages[0].layers[0].shapes.push(shape);
    }
    let mut file = std::env::args_os()
        .nth(1)
        .map(|p| std::fs::File::create_new(p).unwrap());
    for (x, y, z) in [(0., 0., 2.), (130., 84., 3.), (320., 200., 5.)] {
        let area = Rect::new(x, y, x + 1920. / z, y + 1080. / z);
        let draw = || render_area_image(&doc, doc.pages[0].id, area, 25.4 * z).unwrap();
        let reference = draw();
        if let Some(out) = &mut file {
            out.write_all(reference.data()).unwrap();
        }
        let mut times = Vec::new();
        for _ in 0..15 {
            let start = Instant::now();
            let frame = draw();
            times.push(start.elapsed());
            assert_eq!(frame.data(), reference.data());
        }
        times.sort();
        println!("origin=({x},{y}) px/mm={z} median={:?}", times[7]);
    }
}
