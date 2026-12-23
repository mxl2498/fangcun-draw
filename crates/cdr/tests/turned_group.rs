//! A turned group keeps its angle through a `.cdr` (#5505): the group's
//! own `trfd` holds the turn, which its objects carry in theirs too.

use std::io::{Read as _, Write as _};

use tracedraw_core::geometry::Shape as _;
use tracedraw_core::{Affine, Color, Document, Fill, Rect, Shape, ShapeKind, Size};

/// The package without TraceDraw's own members: what another reader
/// sees, and what the `.cdr` reader itself reads then.
fn without_own_members(bytes: &[u8]) -> Vec<u8> {
    if !bytes.starts_with(b"PK") {
        return bytes.to_vec();
    }
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("member");
        let name = f.name().expect("name").into_owned();
        if name.starts_with("tracedraw/") {
            continue;
        }
        let mut data = Vec::new();
        f.read_to_end(&mut data).expect("read");
        out.start_file(name, stored).expect("start");
        out.write_all(&data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

fn rect(ids: &mut tracedraw_core::id::IdSource, r: Rect) -> Shape {
    let mut s = Shape::new(
        ids.shape(),
        ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        },
    );
    s.fill = Fill::Solid(Color::rgb8(200, 0, 0));
    s.stroke = None;
    s
}

fn page_boxes(shapes: &[Shape], parent: Affine, out: &mut Vec<Rect>) {
    for s in shapes {
        let t = parent * s.transform;
        match &s.kind {
            ShapeKind::Group { children } => page_boxes(children, t, out),
            _ => out.push((t * s.local_path()).bounding_box()),
        }
    }
}

#[test]
fn a_turned_group_opens_with_its_angle() {
    let mut doc = Document::new("g", Size::new(200.0, 200.0));
    let mut ids = doc.ids().clone();
    let a = rect(&mut ids, Rect::new(20.0, 20.0, 60.0, 40.0));
    let b = rect(&mut ids, Rect::new(70.0, 20.0, 90.0, 50.0));
    let mut inner = Shape::new(ids.shape(), ShapeKind::Group { children: vec![b] });
    inner.fill = Fill::None;
    inner.stroke = None;
    let c = rect(&mut ids, Rect::new(30.0, 60.0, 50.0, 80.0));
    let mut inner_pair = inner.clone();
    if let ShapeKind::Group { children } = &mut inner_pair.kind {
        children.push(c);
    }
    let mut g = Shape::new(
        ids.shape(),
        ShapeKind::Group {
            children: vec![a, inner_pair],
        },
    );
    g.fill = Fill::None;
    g.stroke = None;
    g.transform = Affine::translate((100.0, 100.0))
        * Affine::rotate(90f64.to_radians())
        * Affine::translate((-50.0, -50.0));
    doc.pages[0].layers[0].shapes = vec![g];
    doc.set_ids(ids);
    let mut before = Vec::new();
    page_boxes(
        &doc.pages[0].layers[0].shapes,
        Affine::IDENTITY,
        &mut before,
    );
    for v in [8u16, 13, 16, 27] {
        let bytes = without_own_members(&tracedraw_cdr::write::document_to_cdr_version(&doc, v));
        let (back, report) = tracedraw_cdr::open_bytes(&bytes, "g.cdr").expect("opens");
        assert_eq!(report.skipped_objects, 0, "v{v}");
        let shapes = &back.pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 1, "v{v}");
        let [a, b, _, _, _, _] = shapes[0].transform.as_coeffs();
        let angle = b.atan2(a).to_degrees();
        assert!((angle - 90.0).abs() < 1e-3, "v{v}: {angle}");
        // Everything stays where it was on the page.
        let mut after = Vec::new();
        page_boxes(shapes, Affine::IDENTITY, &mut after);
        assert_eq!(after.len(), before.len(), "v{v}");
        let mut near = |r: &Rect| {
            before.iter().any(|q| {
                (q.x0 - r.x0).abs() < 1e-3
                    && (q.y0 - r.y0).abs() < 1e-3
                    && (q.x1 - r.x1).abs() < 1e-3
                    && (q.y1 - r.y1).abs() < 1e-3
            })
        };
        assert!(after.iter().all(&mut near), "v{v}: {after:?} vs {before:?}");
        // The group inside has no turn of its own beyond its parent's.
        let ShapeKind::Group { children } = &shapes[0].kind else {
            panic!("group");
        };
        let inner = children
            .iter()
            .find(|c| matches!(c.kind, ShapeKind::Group { .. }))
            .expect("inner group");
        let [a, b, _, _, _, _] = inner.transform.as_coeffs();
        assert!(b.atan2(a).abs() < 1e-6, "v{v}: {:?}", inner.transform);
    }
}
