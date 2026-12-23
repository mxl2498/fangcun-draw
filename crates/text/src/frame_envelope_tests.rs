//! The box paragraph text is drawn in without laying it out
//! ([`tracedraw_core::Shape::text_frame_envelope`], #4952) holds the
//! letters as laid out, for many fonts, sizes, alignments and texts:
//! text that overflows its frame, a long word in a narrow frame, a frame
//! smaller than a line, right to left and Japanese text, italics and
//! underlines.

use super::*;
use tracedraw_core::geometry::{Point, Size};
use tracedraw_core::{Shape, ShapeId, ShapeKind, TextAlign, VerticalAlign};

const TEXTS: &[&str] = &[
    "The quick brown fox jumps over the lazy dog. ÅÉÎÕÜ ąęłżź ÿ gjpqy",
    "Supercalifragilisticexpialidociouslylongwordwithoutanybreaks",
    "مرحبا بالعالم، هذا نص عربي طويل للاختبار",
    "日本語のテキストを長く書いて折り返しを確かめる",
    "a\tb\tc\td\te\tf\tg\th\ti\tj\tk",
    "Lines\n\n\nand more\nlines\nthat\ngo\npast\nthe\nframe\nbottom\nfor\nsure",
    "W",
];

#[test]
fn the_frame_envelope_holds_the_laid_out_letters() {
    install();
    if fonts().families().is_empty() {
        return;
    }
    let families: Vec<String> = ["Inter", "FreeSerif", "DejaVu Sans", "IPAGothic", "Carlito", "sans-serif"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut checked = 0;
    for family in &families {
        for text in TEXTS {
            for &size in &[6.0, 24.0, 72.0] {
                for &(w, h) in &[(80.0, 40.0), (12.0, 60.0), (60.0, 1.5), (200.0, 200.0)] {
                    for align in [TextAlign::Left, TextAlign::Right, TextAlign::Center, TextAlign::Justify] {
                        for (italic, underline, valign) in [
                            (false, false, VerticalAlign::Top),
                            (true, true, VerticalAlign::Bottom),
                            (false, false, VerticalAlign::Center),
                        ] {
                            let mut span = TextSpan::new(*text, family, size);
                            span.italic = italic;
                            if underline {
                                span.underline = tracedraw_core::LineStyle::SingleThick;
                            }
                            let mut para = tracedraw_core::ParagraphStyle::default();
                            para.vertical_align = valign;
                            let s = Shape::new(
                                ShapeId(1),
                                ShapeKind::Text {
                                    spans: vec![span],
                                    origin: Point::new(5.0, 7.0),
                                    frame: Some(Size::new(w, h)),
                                    align,
                                    para,
                                    on_path: None,
                                },
                            );
                            let Some(env) = s.text_frame_envelope() else {
                                assert!(w < 2.0 * size * 25.4 / 72.0, "{w} {size}");
                                continue;
                            };
                            let exact = s.local_bounds();
                            if exact.width() <= 0.0 && exact.height() <= 0.0 {
                                continue;
                            }
                            assert!(
                                exact.x0 >= env.x0 && exact.y0 >= env.y0 && exact.x1 <= env.x1 && exact.y1 <= env.y1,
                                "{family} {size}pt {w}x{h} {align:?} {italic} {valign:?} {text:?}: {exact:?} outside {env:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 0, "{checked}");
}

/// Text whose letters leave their lines has no envelope: it is measured.
#[test]
fn shifted_letters_have_no_envelope() {
    let mut span = TextSpan::new("Raised", "sans-serif", 12.0);
    span.baseline_shift_pt = 40.0;
    let s = Shape::new(
        ShapeId(1),
        ShapeKind::Text {
            spans: vec![span],
            origin: Point::new(0.0, 0.0),
            frame: Some(Size::new(50.0, 20.0)),
            align: TextAlign::Left,
            para: Default::default(),
            on_path: None,
        },
    );
    assert!(s.text_frame_envelope().is_none());
}

/// Spaced, capital, raised-by-position, enclosed and mixed-size letters
/// stay in the envelope too.
#[test]
fn styled_letters_stay_in_the_envelope() {
    install();
    let styles: Vec<Box<dyn Fn(&mut TextSpan)>> = vec![
        Box::new(|s| s.tracking_pct = 300.0),
        Box::new(|s| s.tracking_pct = -50.0),
        Box::new(|s| s.all_caps = true),
        Box::new(|s| s.position = tracedraw_core::TextPosition::Superscript),
        Box::new(|s| s.position = tracedraw_core::TextPosition::Subscript),
        Box::new(|s| s.enclosed = true),
        Box::new(|s| s.width_pct = 50.0),
        Box::new(|s| s.bold = true),
    ];
    for family in ["Inter", "FreeSerif", "IPAGothic"] {
        for text in TEXTS {
            for (k, style) in styles.iter().enumerate() {
                for &(w, h) in &[(40.0, 30.0), (150.0, 20.0)] {
                    let mut big = TextSpan::new(*text, family, 36.0);
                    style(&mut big);
                    let mut small = TextSpan::new(*text, family, 8.0);
                    style(&mut small);
                    let s = Shape::new(
                        ShapeId(1),
                        ShapeKind::Text {
                            spans: vec![small, big],
                            origin: Point::new(-3.0, 2.0),
                            frame: Some(Size::new(w, h)),
                            align: TextAlign::Justify,
                            para: Default::default(),
                            on_path: None,
                        },
                    );
                    let Some(env) = s.text_frame_envelope() else {
                        continue;
                    };
                    let exact = s.local_bounds();
                    if exact.width() <= 0.0 && exact.height() <= 0.0 {
                        continue;
                    }
                    assert!(
                        exact.x0 >= env.x0 && exact.y0 >= env.y0 && exact.x1 <= env.x1 && exact.y1 <= env.y1,
                        "{family} style {k} {w}x{h} {text:?}: {exact:?} outside {env:?}"
                    );
                }
            }
        }
    }
}

/// Tight and loose line and paragraph spacing keep the letters in the
/// envelope.
#[test]
fn line_spacing_keeps_the_letters_in_the_envelope() {
    install();
    for leading in [10.0, 60.0, 100.0, 400.0] {
        for before in [0.0, 8.0] {
            for text in TEXTS {
                let mut para = tracedraw_core::ParagraphStyle::default();
                para.leading_pct = leading;
                para.space_before = before;
                para.space_after = before;
                let s = Shape::new(
                    ShapeId(1),
                    ShapeKind::Text {
                        spans: vec![TextSpan::new(*text, "Inter", 30.0)],
                        origin: Point::new(0.0, 0.0),
                        frame: Some(Size::new(70.0, 45.0)),
                        align: TextAlign::Left,
                        para,
                        on_path: None,
                    },
                );
                let env = s.text_frame_envelope().expect("plain");
                let exact = s.local_bounds();
                if exact.width() <= 0.0 && exact.height() <= 0.0 {
                    continue;
                }
                assert!(
                    exact.x0 >= env.x0 && exact.y0 >= env.y0 && exact.x1 <= env.x1 && exact.y1 <= env.y1,
                    "{leading} {before} {text:?}: {exact:?} outside {env:?}"
                );
            }
        }
    }
}
