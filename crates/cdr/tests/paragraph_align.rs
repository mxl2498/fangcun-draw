//! Paragraph text fallback lines in `.cdr` keep `Center` and `Right`
//! alignment when paragraph text is written as one artistic line per line
//! (`paragraph_frames: false`, the default).

use std::io::{Read as _, Write as _};

use tracedraw_core::document::text_outline::{self, Line, TextRequest};
use tracedraw_core::{Color, Document, Fill, Point, Shape, ShapeKind, Size, TextAlign, TextSpan};

fn aligned_lines(req: &TextRequest) -> Vec<Line> {
    let text: String = req.spans.iter().map(|s| s.text.as_str()).collect();
    let chars: Vec<char> = text.chars().collect();
    let styles = tracedraw_core::paragraphs::paragraph_styles(req.spans, req.align, req.para);
    let ranges = tracedraw_core::paragraphs::paragraph_ranges(req.spans);
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start <= chars.len() {
        let end = chars[start..]
            .iter()
            .position(|c| *c == '\n')
            .map_or(chars.len(), |n| start + n);
        let kept = chars[start..end]
            .iter()
            .rposition(|c| !matches!(c, ' ' | '\u{3000}' | '\r' | '\u{2028}'))
            .map_or(0, |i| i + 1);
        let total_w = kept as f64 * 2.0;
        let para_idx = ranges
            .iter()
            .position(|(a, b)| start >= *a && start <= *b)
            .unwrap_or(0);
        let align = styles.get(para_idx).map(|(a, _)| *a).unwrap_or(req.align);
        let x0 = match req.frame {
            Some(f) => match align {
                TextAlign::Center => ((f.width - total_w) / 2.0).max(0.0),
                TextAlign::Right => (f.width - total_w).max(0.0),
                _ => 0.0,
            },
            None => match align {
                TextAlign::Center => -total_w / 2.0,
                TextAlign::Right => -total_w,
                _ => 0.0,
            },
        };
        let mut edges = Vec::with_capacity(end - start + 1);
        for i in 0..=(end - start) {
            edges.push(x0 + i.min(kept) as f64 * 2.0);
        }
        lines.push(Line {
            start_char: start,
            end_char: end,
            x: x0,
            baseline: -5.0 * (lines.len() + 1) as f64,
            ascent: 4.0,
            descent: 1.0,
            edges,
            starts: Vec::new(),
            ends: Vec::new(),
            col_x: 0.0,
        });
        start = end + 1;
    }
    lines
}

fn without_own_members(bytes: &[u8]) -> Vec<u8> {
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

fn collect_text_aligns(shapes: &[Shape], out: &mut Vec<(String, TextAlign, Point)>) {
    for s in shapes {
        match &s.kind {
            ShapeKind::Text {
                spans,
                origin,
                align,
                ..
            } => {
                let t: String = spans.iter().map(|sp| sp.text.as_str()).collect();
                out.push((t, *align, s.transform * *origin));
            }
            ShapeKind::Group { children } => collect_text_aligns(children, out),
            _ => {}
        }
    }
}

#[test]
fn paragraph_lines_without_frames_preserve_center_and_right_alignment() {
    text_outline::set_lines(aligned_lines);
    let mut doc = Document::new("align", Size::new(200.0, 200.0));
    let mut ids = doc.ids().clone();
    let mut shape = Shape::new(
        ids.shape(),
        ShapeKind::Text {
            spans: vec![TextSpan::new("Left\nCenter\nRight", "Arial", 12.0)],
            origin: Point::new(20.0, 120.0),
            frame: Some(Size::new(100.0, 60.0)),
            align: TextAlign::Left,
            para: Default::default(),
            on_path: None,
        },
    );
    tracedraw_core::paragraphs::edit_paragraph_formats(&mut shape.kind, Some((6, 6)), |f| {
        f.align = TextAlign::Center;
    });
    tracedraw_core::paragraphs::edit_paragraph_formats(&mut shape.kind, Some((13, 13)), |f| {
        f.align = TextAlign::Right;
    });
    shape.fill = Fill::Solid(Color::BLACK);
    doc.pages[0].layers[0].shapes = vec![shape];
    doc.set_ids(ids);

    for v in [7u16, 13, 15, 16, 21, 27] {
        let bytes = tracedraw_cdr::write::document_to_cdr_version(&doc, v);
        let findings = tracedraw_cdr::check::check_bytes(&bytes).expect("checks");
        assert!(findings.is_empty(), "{v}: {findings:?}");
        let drawn = if v >= 14 {
            without_own_members(&bytes)
        } else {
            bytes
        };
        let (shown, rep) = tracedraw_cdr::open_bytes(&drawn, "drawn").expect("reads");
        let mut found = Vec::new();
        collect_text_aligns(&shown.pages[0].layers[0].shapes, &mut found);
        assert_eq!(found.len(), 3, "{v}: {:?} {:?}", found, rep.warnings);
        assert_eq!(found[0].0, "Left", "{v}");
        assert_eq!(found[0].1, TextAlign::Left, "{v}");
        assert_eq!(found[1].0, "Center", "{v}");
        assert_eq!(found[1].1, TextAlign::Center, "{v}");
        assert!((found[1].2.x - 70.0).abs() < 0.05, "{v}: {:?}", found[1]);
        assert_eq!(found[2].0, "Right", "{v}");
        assert_eq!(found[2].1, TextAlign::Right, "{v}");
        assert!((found[2].2.x - 120.0).abs() < 0.05, "{v}: {:?}", found[2]);
    }
}
