//! Letter spacing through a PDF and back: a text written with letter
//! spacing (the spacing goes out as the numbers between its glyphs)
//! comes back with that spacing, where its letters came in set tight
//! and the line short. A test binary of its own: it lays text out with
//! the real text engine.

use tracedraw_core::{
    Color, Document, Fill, ParagraphStyle, Point, Shape, ShapeKind, Size, TextAlign, TextSpan,
};
use tracedraw_io::pdf_import::{parse_with_options, ImportOptions};

const FONT: &str = "DejaVu Sans";

fn fonts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(tracedraw_text::install);
}

/// The tracking of each text read back from a PDF of one line of
/// `text` at `tracking` % of the em.
fn back(text: &str, tracking: f64) -> Vec<(String, f64)> {
    fonts();
    let mut doc = Document::new("t", Size::new(200.0, 100.0));
    let id = doc.ids_mut().shape();
    let mut s = Shape::new(
        id,
        ShapeKind::Text {
            spans: vec![TextSpan {
                tracking_pct: tracking,
                ..TextSpan::new(text, FONT, 24.0)
            }],
            origin: Point::new(10.0, 50.0),
            frame: None,
            align: TextAlign::Left,
            para: ParagraphStyle::default(),
            on_path: None,
        },
    );
    s.fill = Fill::Solid(Color::BLACK);
    s.stroke = None;
    let layer = doc.pages[0].layers[0].id;
    doc.layer_mut(layer).expect("layer").shapes.push(s);
    let bytes = tracedraw_io::pdf::document_to_pdf(&doc);
    let mut ids = tracedraw_core::id::IdSource::default();
    let imp = parse_with_options(&bytes, &mut ids, "", ImportOptions::default()).expect("reads");
    imp.pages[0]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Text { spans, .. } => Some((
                spans.iter().map(|s| s.text.as_str()).collect(),
                spans[0].tracking_pct,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn letter_spacing_comes_back_from_a_pdf() {
    for tracking in [25.0, 8.0, -5.0] {
        let texts = back("Spaced words", tracking);
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert_eq!(texts[0].0, "Spaced words");
        assert!((texts[0].1 - tracking).abs() < 0.5, "{tracking}: {texts:?}");
    }
    // Set tight, with the font's own kerning between some letters: no
    // spacing made up.
    let texts = back("AVATAR Wave", 0.0);
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert_eq!(texts[0].1, 0.0, "{texts:?}");
}
