//! Linked paragraph frames saved as their lines open linked again
//! (#4716, #3324).
//!
//! Paragraph text goes out as one artistic text a line (the files'
//! paragraph frames stay off, #1698); a package's own member keeps each
//! frame, so TraceDraw opens the frames it saved as frames, with their
//! links, while other readers see the lines. Breaking text into lines
//! needs the text engine; this test binary registers a stand-in that
//! breaks after every two words (the registration is process-wide, so it
//! lives in a test binary of its own).

use tracedraw_core::document::text_outline::{self, Line, TextRequest};
use tracedraw_core::{Affine, Color, Document, Fill, Shape, ShapeKind, Size, TextAlign, TextSpan};

/// Lines of two words each, 5 mm apart, from the frame's top.
fn two_words_a_line(req: &TextRequest) -> Vec<Line> {
    let text: String = req.spans.iter().map(|s| s.text.as_str()).collect();
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut words = 0;
    for (i, c) in chars.iter().enumerate() {
        let end = i + 1 == chars.len();
        if *c == ' ' {
            words += 1;
        }
        if (*c == ' ' && words % 2 == 0) || end {
            let stop = if end { i + 1 } else { i };
            lines.push(Line {
                start_char: start,
                end_char: stop,
                x: 0.0,
                baseline: -5.0 * (lines.len() + 1) as f64,
                ascent: 4.0,
                descent: 1.0,
                edges: Vec::new(),
                starts: Vec::new(),
                ends: Vec::new(),
                col_x: 0.0,
            });
            start = i + 1;
        }
    }
    lines
}

fn frame(ids: &mut tracedraw_core::id::IdSource, text: &str, at: (f64, f64)) -> Shape {
    let mut t = Shape::new(
        ids.shape(),
        ShapeKind::Text {
            spans: vec![TextSpan::new(text, "Arial", 12.0)],
            origin: tracedraw_core::Point::ZERO,
            frame: Some(Size::new(40.0, 60.0)),
            align: TextAlign::Left,
            para: Default::default(),
            on_path: None,
        },
    );
    t.transform = Affine::translate(at);
    t.fill = Fill::Solid(Color::BLACK);
    t.stroke = None;
    t
}

fn data(s: &Shape, key: &str) -> Option<String> {
    s.data.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

#[test]
fn linked_frames_saved_as_lines_open_linked_again() {
    text_outline::set_lines(two_words_a_line);
    let mut doc = Document::new("p", Size::new(200.0, 200.0));
    let mut ids = doc.ids().clone();
    let mut a = frame(&mut ids, "one two three four five six", (20.0, 180.0));
    let mut b = frame(&mut ids, "seven eight nine ten", (100.0, 180.0));
    let lone = frame(&mut ids, "alone in its frame here", (20.0, 80.0));
    a.data.push(("text.next".into(), b.id.raw().to_string()));
    b.data.push(("text.prev".into(), a.id.raw().to_string()));
    doc.pages[0].layers[0].shapes = vec![a, b, lone];
    doc.set_ids(ids);
    for v in [14u16, 16, 20, 27] {
        let bytes = tracedraw_cdr::write::document_to_cdr_version(&doc, v);
        let (back, _) = tracedraw_cdr::open_bytes(&bytes, "back").expect("reads back");
        let shapes = &back.pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 3, "{v}");
        for s in shapes {
            assert!(
                matches!(&s.kind, ShapeKind::Text { frame: Some(_), .. }),
                "{v}: {:?}",
                s.kind
            );
        }
        let (x, y, z) = (&shapes[0], &shapes[1], &shapes[2]);
        assert_eq!(data(x, "text.next"), Some(y.id.raw().to_string()), "{v}");
        assert_eq!(data(y, "text.prev"), Some(x.id.raw().to_string()), "{v}");
        assert_eq!(data(x, "text.prev"), None, "{v}");
        assert_eq!(data(z, "text.next"), None, "{v}");
        let text = |s: &Shape| match &s.kind {
            ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.clone()).collect(),
            _ => String::new(),
        };
        assert_eq!(text(y), "seven eight nine ten", "{v}");
        let at = y.transform.translation();
        assert!((at.x - 100.0).abs() < 1e-3 && (at.y - 180.0).abs() < 1e-3, "{v}: {at:?}");
    }
    // A file of the RIFF layout has no member: its lines open as lines.
    let bytes = tracedraw_cdr::write::document_to_cdr_version(&doc, 13);
    let (back, _) = tracedraw_cdr::open_bytes(&bytes, "back").expect("reads back");
    assert!(back.pages[0].layers[0]
        .shapes
        .iter()
        .all(|s| !matches!(&s.kind, ShapeKind::Text { frame: Some(_), .. })));
}
