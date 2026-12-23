//! EMF and WMF import: a GDI record player.
//!
//! Both formats are streams of drawing records against a device context
//! with selectable pens, brushes and fonts. The player keeps that state,
//! maps logical coordinates through the map mode, window/viewport and
//! (EMF) world transform to device pixels, and from there to millimetres
//! using the header frame. Paths, polygons, rectangles, ellipses, arcs,
//! text and DIB bitmaps become TraceDraw objects; clip paths and rects
//! become clip frames around what is drawn inside them. Layouts follow the
//! public Windows metafile specifications. Nothing in the input can panic
//! the reader: every read is bounds-checked and record counts are capped.

use std::collections::HashMap;
use tracedraw_core::{
    document::{ParagraphStyle, Shape, ShapeKind, TextSpan},
    geometry::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Size, Vec2},
    id::IdSource,
    style::{LineCap, LineJoin},
    Color, Fill, ShapeId, Stroke, TextAlign,
};

const PT_MM: f64 = 25.4 / 72.0;
const MAX_RECORDS: usize = 2_000_000;
const MAX_POINTS: usize = 2_000_000;
const MAX_SHAPES: usize = 500_000;

pub struct Imported {
    pub shapes: Vec<Shape>,
    pub size: Size,
    pub warnings: Vec<String>,
}

/// Enhanced metafile: record type 1 and the " EMF" signature at offset 40.
pub fn is_emf(bytes: &[u8]) -> bool {
    bytes.len() >= 48 && bytes[0..4] == [1, 0, 0, 0] && &bytes[40..44] == b" EMF"
}

/// Windows metafile: a placeable header, or a standard header of 9 words
/// with type 1 or 2.
pub fn is_wmf(bytes: &[u8]) -> bool {
    if bytes.len() < 18 {
        return false;
    }
    if u32_at(bytes, 0) == 0x9AC6_CDD7 {
        return true;
    }
    let ty = u16_at(bytes, 0);
    let hs = u16_at(bytes, 2);
    (ty == 1 || ty == 2) && hs == 9
}

pub fn parse(bytes: &[u8], ids: &mut IdSource) -> Result<Imported, String> {
    if is_emf(bytes) {
        parse_emf(bytes, ids)
    } else if is_wmf(bytes) {
        parse_wmf(bytes, ids)
    } else {
        Err("not an EMF or WMF file".into())
    }
}

/// Register this player as the core's metafile player (call once at
/// startup), so pictures embedded in other files as metafiles are drawn.
pub fn install() {
    tracedraw_core::document::metafile::set(|bytes, ids| {
        let imp = parse(bytes, ids).ok()?;
        (!imp.shapes.is_empty()).then_some((imp.shapes, imp.size))
    });
}

/// Pick a Windows GDI `(charset, Encoding)` that encodes every character of
/// `spans` without loss; `None` when the text mixes scripts no single
/// 8-bit/DBCS code page covers (it then exports to WMF as exact curves
/// instead of turning letters into `?`).
fn pick_wmf_charset(spans: &[TextSpan]) -> Option<(u8, &'static encoding_rs::Encoding)> {
    use encoding_rs::*;
    let text: String = spans.iter().map(|s| s.text.as_str()).collect();
    if text.is_ascii() {
        return Some((0, WINDOWS_1252));
    }
    const CANDIDATES: &[(u8, &Encoding)] = &[
        (0, WINDOWS_1252),
        (204, WINDOWS_1251),
        (238, WINDOWS_1250),
        (161, WINDOWS_1253),
        (162, WINDOWS_1254),
        (163, WINDOWS_1258),
        (177, WINDOWS_1255),
        (178, WINDOWS_1256),
        (186, WINDOWS_1257),
        (222, WINDOWS_874),
        (134, GBK),
        (128, SHIFT_JIS),
        (136, BIG5),
        (129, EUC_KR),
    ];
    for &(cs, enc) in CANDIDATES {
        let (_, _, unmappable) = enc.encode(&text);
        if !unmappable {
            return Some((cs, enc));
        }
    }
    None
}

/// Build a document with every imported object on one layer.
pub fn to_document(imp: Imported, title: &str) -> tracedraw_core::Document {
    let mut doc = tracedraw_core::Document::new(title, imp.size);
    if let Some(layer) = doc.pages[0].layers.first_mut() {
        layer.shapes = imp.shapes;
    }
    doc
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    match b.get(o..o + 2) {
        Some(s) => u16::from_le_bytes([s[0], s[1]]),
        None => 0,
    }
}
fn i16_at(b: &[u8], o: usize) -> i16 {
    u16_at(b, o) as i16
}
/// The end cap and the join a pen style's bits ask for (PS_ENDCAP_*,
/// PS_JOIN_*), round when none.
fn pen_ends(style: u32) -> (LineCap, LineJoin) {
    let cap = match style & 0xf00 {
        0x100 => LineCap::Square,
        0x200 => LineCap::Butt,
        _ => LineCap::Round,
    };
    let join = match style & 0xf000 {
        0x1000 => LineJoin::Bevel,
        0x2000 => LineJoin::Miter,
        _ => LineJoin::Round,
    };
    (cap, join)
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    match b.get(o..o + 4) {
        Some(s) => u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}
fn i32_at(b: &[u8], o: usize) -> i32 {
    u32_at(b, o) as i32
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_at(b, o))
}
fn u8_at(b: &[u8], o: usize) -> u8 {
    b.get(o).copied().unwrap_or(0)
}

fn colorref(v: u32) -> Color {
    Color::rgb8(
        (v & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        ((v >> 16) & 0xff) as u8,
    )
}

#[derive(Clone, Debug)]
struct Pen {
    null: bool,
    style: u32,
    /// Logical units; 0 means one device pixel.
    width: f64,
    color: Color,
    /// Geometric pens (EXTCREATEPEN) carry caps and joins.
    cap: LineCap,
    join: LineJoin,
    /// The dash and gap lengths of a user-styled pen (PS_USERSTYLE), in
    /// logical units.
    dashes: Vec<f64>,
}

impl Default for Pen {
    fn default() -> Self {
        Pen {
            null: false,
            style: 0,
            width: 0.0,
            color: Color::BLACK,
            cap: LineCap::Round,
            join: LineJoin::Round,
            dashes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Brush {
    fill: Fill,
}

#[derive(Clone, Debug)]
struct Font {
    /// Logical units, negative = em height, positive = cell height.
    height: f64,
    face: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    /// Windows GDI `lfCharSet` (0 ANSI, 1 default, 128 Shift-JIS, 129 Hangul,
    /// 134 GBK, 136 Big5, 161 Greek, 162 Turkish, 163 Vietnamese, 177 Hebrew,
    /// 178 Arabic, 186 Baltic, 204 Russian, 222 Thai, 238 East Europe).
    charset: u8,
    /// Tenths of a degree, counter-clockwise.
    escapement: f64,
}

impl Default for Font {
    fn default() -> Self {
        Font {
            height: -12.0,
            face: "Arial".into(),
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            charset: 1,
            escapement: 0.0,
        }
    }
}

fn charset_encoding(charset: u8) -> Option<&'static encoding_rs::Encoding> {
    use encoding_rs::*;
    Some(match charset {
        128 => SHIFT_JIS,
        129 | 130 => EUC_KR,
        134 => GBK,
        136 => BIG5,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        163 => WINDOWS_1258,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => return None,
    })
}

/// Heuristic for single-byte GDI strings marked `DEFAULT_CHARSET` (1) or
/// `ANSI_CHARSET` (0) on Cyrillic systems: Cyrillic words are runs of
/// `0xC0..=0xFF` (plus `0xA8`/`0xB8`) without ASCII Latin letters inside
/// the same word, whereas Western CP1252 words mix ASCII letters with a
/// few accented high bytes (`João`).
fn looks_like_cp1251(bytes: &[u8]) -> bool {
    let is_cyr_byte = |b: u8| b >= 0xC0 || b == 0xA8 || b == 0xB8;
    let cp1252_hole = |b: u8| matches!(b, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D);
    if bytes.iter().any(|&b| cp1252_hole(b)) && bytes.iter().any(|&b| is_cyr_byte(b)) {
        return true;
    }
    let mut pure_cyr_words = 0usize;
    let mut mixed_words = 0usize;
    for word in bytes.split(|&b| b.is_ascii_whitespace() || b.is_ascii_punctuation()) {
        let cyr = word.iter().filter(|&&b| is_cyr_byte(b)).count();
        if cyr == 0 {
            continue;
        }
        let asc = word.iter().filter(|&&b| b.is_ascii_alphabetic()).count();
        if asc > 0 {
            mixed_words += 1;
        } else if cyr >= 2 {
            pure_cyr_words += 1;
        }
    }
    pure_cyr_words > 0 && pure_cyr_words > mixed_words
}

/// Decode an 8-bit GDI string according to its `LOGFONT.lfCharSet`.
fn decode_gdi_bytes(bytes: &[u8], charset: u8) -> String {
    if charset == 2 {
        return bytes.iter().map(|&b| b as char).collect();
    }
    if let Some(enc) = charset_encoding(charset) {
        return enc.decode_without_bom_handling(bytes).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let enc = if looks_like_cp1251(bytes) {
        encoding_rs::WINDOWS_1251
    } else {
        encoding_rs::WINDOWS_1252
    };
    enc.decode_without_bom_handling(bytes).0.into_owned()
}

/// An 8-bit GDI string as one piece per byte, so each lines up with its
/// advance; a double-byte charset stays whole (its advances count bytes,
/// not characters).
fn gdi_byte_chars(bytes: &[u8], charset: u8) -> Vec<String> {
    if matches!(charset, 128 | 129 | 130 | 134 | 136) {
        return vec![decode_gdi_bytes(bytes, charset)];
    }
    let whole = decode_gdi_bytes(bytes, charset);
    if whole.chars().count() != bytes.len() {
        return vec![whole];
    }
    whole.chars().map(String::from).collect()
}

#[derive(Clone, Debug)]
enum Obj {
    Pen(Pen),
    Brush(Brush),
    Font(Font),
    Other,
}

/// Device-context state, saved and restored as a whole.
#[derive(Clone, Debug)]
struct Dc {
    map_mode: u32,
    window_org: (f64, f64),
    window_ext: (f64, f64),
    viewport_org: (f64, f64),
    viewport_ext: (f64, f64),
    world: Affine,
    pen: Pen,
    brush: Brush,
    font: Font,
    text_color: Color,
    text_align: u32,
    bk_mode: u32,
    bk_color: Color,
    polyfill_even_odd: bool,
    /// The mitre limit as a ratio of mitre length to width (10 unless
    /// set).
    miter: f64,
    /// Current position, logical.
    cur: (f64, f64),
    /// Clip path in page millimetres.
    clip: Option<BezPath>,
}

impl Default for Dc {
    fn default() -> Self {
        Dc {
            map_mode: 1,
            window_org: (0.0, 0.0),
            window_ext: (1.0, 1.0),
            viewport_org: (0.0, 0.0),
            viewport_ext: (1.0, 1.0),
            world: Affine::IDENTITY,
            pen: Pen::default(),
            brush: Brush {
                fill: Fill::Solid(Color::WHITE),
            },
            font: Font::default(),
            text_color: Color::BLACK,
            text_align: 0,
            bk_mode: 2,
            bk_color: Color::WHITE,
            polyfill_even_odd: true,
            miter: 10.0,
            cur: (0.0, 0.0),
            clip: None,
        }
    }
}

/// Device pixels to page millimetres (y up).
#[derive(Clone, Copy, Debug)]
struct Device {
    left: f64,
    top: f64,
    sx: f64,
    sy: f64,
    page_h: f64,
    /// Logical units per device pixel for MM_TEXT files without a frame.
    dpi: f64,
}

struct Player<'a> {
    ids: &'a mut IdSource,
    dev: Device,
    dc: Dc,
    saved: Vec<Dc>,
    objects: HashMap<u32, Obj>,
    /// Path being recorded between BEGINPATH and ENDPATH, in page mm.
    path: Option<BezPath>,
    /// Last finished path, for FILLPATH / STROKEPATH / SELECTCLIPPATH.
    last_path: BezPath,
    shapes: Vec<Shape>,
    warnings: Vec<String>,
    points: usize,
    /// Between BEGINPATH and ENDPATH.
    recording: bool,
}

impl<'a> Player<'a> {
    fn new(ids: &'a mut IdSource, dev: Device) -> Self {
        Player {
            ids,
            dev,
            dc: Dc::default(),
            saved: Vec::new(),
            objects: HashMap::new(),
            path: None,
            last_path: BezPath::new(),
            shapes: Vec::new(),
            warnings: Vec::new(),
            points: 0,
            recording: false,
        }
    }

    fn warn(&mut self, msg: impl Into<String>) {
        if self.warnings.len() < 50 {
            self.warnings.push(msg.into());
        }
    }

    fn new_shape(&mut self, kind: ShapeKind) -> Shape {
        Shape::new(ShapeId(self.ids.shape().0), kind)
    }

    /// Logical to device pixels through the world transform and map mode.
    fn to_device(&self, x: f64, y: f64) -> (f64, f64) {
        let p = self.dc.world * Point::new(x, y);
        let (x, y) = (p.x, p.y);
        let dc = &self.dc;
        match dc.map_mode {
            // MM_TEXT: one logical unit is one pixel.
            1 => (
                x - dc.window_org.0 + dc.viewport_org.0,
                y - dc.window_org.1 + dc.viewport_org.1,
            ),
            // Fixed metric modes: units per inch, y up.
            2..=6 => {
                let upi = match dc.map_mode {
                    2 => 254.0,
                    3 => 2540.0,
                    4 => 100.0,
                    5 => 1000.0,
                    _ => 1440.0,
                };
                let k = self.dev.dpi / upi;
                (
                    (x - dc.window_org.0) * k + dc.viewport_org.0,
                    -(y - dc.window_org.1) * k + dc.viewport_org.1,
                )
            }
            // MM_ISOTROPIC / MM_ANISOTROPIC: window to viewport.
            _ => {
                let (wx, wy) = (
                    if dc.window_ext.0 == 0.0 {
                        1.0
                    } else {
                        dc.window_ext.0
                    },
                    if dc.window_ext.1 == 0.0 {
                        1.0
                    } else {
                        dc.window_ext.1
                    },
                );
                (
                    (x - dc.window_org.0) * dc.viewport_ext.0 / wx + dc.viewport_org.0,
                    (y - dc.window_org.1) * dc.viewport_ext.1 / wy + dc.viewport_org.1,
                )
            }
        }
    }

    /// Logical to page millimetres.
    fn to_page(&self, x: f64, y: f64) -> Point {
        let (dx, dy) = self.to_device(x, y);
        Point::new(
            (dx - self.dev.left) * self.dev.sx,
            self.dev.page_h - (dy - self.dev.top) * self.dev.sy,
        )
    }

    /// Millimetres per logical unit (geometric mean of the axes).
    fn scale(&self) -> f64 {
        let o = self.to_page(0.0, 0.0);
        let x = self.to_page(1000.0, 0.0);
        let y = self.to_page(0.0, 1000.0);
        let sx = (x - o).hypot() / 1000.0;
        let sy = (y - o).hypot() / 1000.0;
        (sx * sy).sqrt().max(1e-9)
    }

    fn stroke(&self) -> Option<Stroke> {
        let pen = &self.dc.pen;
        if pen.null || pen.style & 0xf == 5 {
            return None;
        }
        let mut s = Stroke::new(pen.color, 0.0);
        let w = pen.width * self.scale();
        s.width = if w <= 0.0 {
            Stroke::HAIRLINE
        } else {
            w.max(Stroke::HAIRLINE)
        };
        s.cap = pen.cap;
        s.join = pen.join;
        s.miter_limit = Stroke::miter_angle_from_ratio(self.dc.miter);
        s.dash = match pen.style & 0xf {
            1 => vec![4.0, 2.0],
            2 => vec![1.0, 1.0],
            3 => vec![4.0, 2.0, 1.0, 2.0],
            4 => vec![4.0, 2.0, 1.0, 2.0, 1.0, 2.0],
            // User-styled dashes are logical lengths; the stroke keeps them
            // in widths of its line.
            7 if w > 0.0 && pen.dashes.iter().any(|d| *d > 0.0) => {
                let k = self.scale() / s.width;
                pen.dashes.iter().map(|d| d * k).collect()
            }
            _ => Vec::new(),
        };
        // Dashes on a hairline make no sense in device terms; keep solid.
        if w <= 0.0 && !s.dash.is_empty() {
            s.dash = Vec::new();
        }
        Some(s)
    }

    fn emit_path(&mut self, path: BezPath, fill: bool, stroke: bool) {
        if path.elements().is_empty() || self.shapes.len() >= MAX_SHAPES {
            return;
        }
        let fill_v = if fill {
            self.dc.brush.fill.clone()
        } else {
            Fill::None
        };
        let stroke_v = if stroke { self.stroke() } else { None };
        if matches!(fill_v, Fill::None) && stroke_v.is_none() {
            return;
        }
        let nonzero = crate::nonzero_matters(&path);
        let closed = path
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::ClosePath));
        let mut s = self.new_shape(ShapeKind::Path {
            path,
            closed: closed || fill,
        });
        s.fill = fill_v;
        s.stroke = stroke_v;
        if fill && self.dc.polyfill_even_odd {
            s.data.push(("fill.rule".into(), "evenodd".into()));
        } else if fill && nonzero {
            // WINDING polygon fill mode is the nonzero rule (#3224).
            s.fill_rule = tracedraw_core::shaping::FillRule::NonZero;
        }
        self.emit(s);
    }

    /// Place a shape, inside a clip frame when a clip is set and does not
    /// contain it.
    fn emit(&mut self, mut shape: Shape) {
        if let Some(clip) = self.dc.clip.clone() {
            let cb = clip.bounding_box();
            let sb = shape.bounds();
            // Overlap by extent, not area: a level or plumb line has
            // bounds of no area and is still inside the clip (#3104).
            let overlaps = sb.x0 <= cb.x1 && sb.x1 >= cb.x0 && sb.y0 <= cb.y1 && sb.y1 >= cb.y0;
            if cb.width() <= 0.0 || cb.height() <= 0.0 || !overlaps {
                return;
            }
            let inside = cb.x0 <= sb.x0 + 1e-6
                && cb.y0 <= sb.y0 + 1e-6
                && cb.x1 >= sb.x1 - 1e-6
                && cb.y1 >= sb.y1 - 1e-6;
            let is_text = matches!(shape.kind, ShapeKind::Text { .. });
            if !inside && !(is_text && sb.intersect(cb).area() >= 0.6 * sb.area()) {
                let mut frame = self.new_shape(ShapeKind::Path {
                    path: clip,
                    closed: true,
                });
                frame.fill = Fill::None;
                frame.stroke = None;
                let mut pc = self.new_shape(ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents: vec![shape],
                });
                pc.fill = Fill::None;
                pc.stroke = None;
                shape = pc;
            }
        }
        self.shapes.push(shape);
    }

    // Drawing primitives in logical coordinates.

    fn move_to(&mut self, x: f64, y: f64) {
        self.dc.cur = (x, y);
        let pt = self.to_page(x, y);
        if let Some(p) = &mut self.path {
            p.move_to(pt);
        }
    }

    fn line_to(&mut self, x: f64, y: f64) {
        let a = self.to_page(self.dc.cur.0, self.dc.cur.1);
        let b = self.to_page(x, y);
        match &mut self.path {
            Some(p) => {
                if p.elements().is_empty() {
                    p.move_to(a);
                }
                p.line_to(b);
            }
            None => {
                let mut l = BezPath::new();
                l.move_to(a);
                l.line_to(b);
                self.emit_path(l, false, true);
            }
        }
        self.dc.cur = (x, y);
    }

    fn polyline(&mut self, pts: &[(f64, f64)], to: bool) {
        if pts.is_empty() {
            return;
        }
        let page: Vec<Point> = pts.iter().map(|(x, y)| self.to_page(*x, *y)).collect();
        let cur = self.to_page(self.dc.cur.0, self.dc.cur.1);
        if let Some(p) = &mut self.path {
            if to {
                if p.elements().is_empty() {
                    p.move_to(cur);
                }
                for q in &page {
                    p.line_to(*q);
                }
            } else {
                p.move_to(page[0]);
                for q in &page[1..] {
                    p.line_to(*q);
                }
            }
        } else {
            let mut l = BezPath::new();
            if to {
                l.move_to(self.to_page(self.dc.cur.0, self.dc.cur.1));
                for q in &page {
                    l.line_to(*q);
                }
            } else {
                l.move_to(page[0]);
                for q in &page[1..] {
                    l.line_to(*q);
                }
            }
            self.emit_path(l, false, true);
        }
        if let Some(last) = pts.last() {
            self.dc.cur = *last;
        }
    }

    fn polybezier(&mut self, pts: &[(f64, f64)], to: bool) {
        let page: Vec<Point> = pts.iter().map(|(x, y)| self.to_page(*x, *y)).collect();
        let (start, rest) = if to {
            (self.to_page(self.dc.cur.0, self.dc.cur.1), &page[..])
        } else {
            match page.split_first() {
                Some((f, r)) => (*f, r),
                None => return,
            }
        };
        let mut l = self.path.take().unwrap_or_default();
        if !self.recording || l.elements().is_empty() || !to {
            l.move_to(start);
        }
        for c in rest.chunks(3) {
            if c.len() == 3 {
                l.curve_to(c[0], c[1], c[2]);
            }
        }
        if let Some(last) = pts.last() {
            self.dc.cur = *last;
        }
        if self.recording {
            self.path = Some(l);
        } else {
            self.emit_path(l, false, true);
        }
    }

    fn polygon(&mut self, pts: &[(f64, f64)]) {
        if pts.len() < 2 {
            return;
        }
        let page: Vec<Point> = pts.iter().map(|(x, y)| self.to_page(*x, *y)).collect();
        if let Some(p) = &mut self.path {
            p.move_to(page[0]);
            for q in &page[1..] {
                p.line_to(*q);
            }
            p.close_path();
            return;
        }
        let mut l = BezPath::new();
        l.move_to(page[0]);
        for q in &page[1..] {
            l.line_to(*q);
        }
        l.close_path();
        self.emit_path(l, true, true);
    }

    fn polypolygon(&mut self, polys: &[Vec<(f64, f64)>]) {
        let mut l = BezPath::new();
        for poly in polys {
            if poly.len() < 2 {
                continue;
            }
            let page: Vec<Point> = poly.iter().map(|(x, y)| self.to_page(*x, *y)).collect();
            l.move_to(page[0]);
            for q in &page[1..] {
                l.line_to(*q);
            }
            l.close_path();
        }
        if let Some(p) = &mut self.path {
            p.extend(l.elements().iter().copied());
            return;
        }
        self.emit_path(l, true, true);
    }

    fn rect_path(&self, l: f64, t: f64, r: f64, b: f64, radius: f64) -> BezPath {
        let a = self.to_page(l, t);
        let c = self.to_page(r, b);
        let rect = Rect::from_points(a, c);
        tracedraw_core::geometry::rect_path(rect, radius)
    }

    fn rectangle(&mut self, l: f64, t: f64, r: f64, b: f64, radius: f64) {
        let path = self.rect_path(l, t, r, b, radius);
        if let Some(p) = &mut self.path {
            p.extend(path.elements().iter().copied());
            return;
        }
        let a = self.to_page(l, t);
        let c = self.to_page(r, b);
        let rect = Rect::from_points(a, c);
        let mut s = self.new_shape(ShapeKind::Rect {
            rect,
            radius,
            corners: None,
        });
        s.fill = self.dc.brush.fill.clone();
        s.stroke = self.stroke();
        if matches!(s.fill, Fill::None) && s.stroke.is_none() {
            return;
        }
        self.emit(s);
    }

    fn ellipse(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let a = self.to_page(l, t);
        let c = self.to_page(r, b);
        let rect = Rect::from_points(a, c);
        if let Some(p) = &mut self.path {
            p.extend(
                tracedraw_core::geometry::Ellipse::from_rect(rect)
                    .to_path(0.01)
                    .elements()
                    .iter()
                    .copied(),
            );
            return;
        }
        let mut s = self.new_shape(ShapeKind::Ellipse { rect, arc: None });
        s.fill = self.dc.brush.fill.clone();
        s.stroke = self.stroke();
        if matches!(s.fill, Fill::None) && s.stroke.is_none() {
            return;
        }
        self.emit(s);
    }

    #[allow(clippy::too_many_arguments)]
    /// Arc, chord or pie of the ellipse in the box, between the radials
    /// through the two points (counter-clockwise in logical y-down space,
    /// which is clockwise on the page).
    fn arc(&mut self, l: f64, t: f64, r: f64, b: f64, p1: (f64, f64), p2: (f64, f64), kind: u8) {
        let a = self.to_page(l, t);
        let c = self.to_page(r, b);
        let rect = Rect::from_points(a, c);
        let cen = rect.center();
        let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let q1 = self.to_page(p1.0, p1.1);
        let q2 = self.to_page(p2.0, p2.1);
        let ang = |q: Point| ((q.y - cen.y) / ry).atan2((q.x - cen.x) / rx);
        let a1 = ang(q1);
        let mut a2 = ang(q2);
        if a2 <= a1 {
            a2 += std::f64::consts::TAU;
        }
        let n = ((a2 - a1) / (std::f64::consts::PI / 2.0)).ceil().max(1.0) as usize;
        let step = (a2 - a1) / n as f64;
        let mut path = BezPath::new();
        let pt = |ang: f64| Point::new(cen.x + rx * ang.cos(), cen.y + ry * ang.sin());
        let start = pt(a1);
        if kind == 2 {
            path.move_to(cen);
            path.line_to(start);
        } else {
            path.move_to(start);
        }
        for i in 0..n {
            let t0 = a1 + step * i as f64;
            let t1 = t0 + step;
            let k = 4.0 / 3.0 * ((t1 - t0) / 4.0).tan();
            let p0 = pt(t0);
            let p3 = pt(t1);
            let c1 = Point::new(p0.x - k * rx * t0.sin(), p0.y + k * ry * t0.cos());
            let c2 = Point::new(p3.x + k * rx * t1.sin(), p3.y - k * ry * t1.cos());
            path.curve_to(c1, c2, p3);
        }
        if kind != 0 {
            path.close_path();
        }
        if let Some(p) = &mut self.path {
            p.extend(path.elements().iter().copied());
            return;
        }
        self.emit_path(path, kind != 0, true);
    }

    fn text(&mut self, x: f64, y: f64, text: String) {
        if text.trim().is_empty() || self.shapes.len() >= MAX_SHAPES {
            return;
        }
        let f = self.dc.font.clone();
        let scale = self.scale();
        let em_mm = if f.height < 0.0 {
            -f.height * scale
        } else if f.height > 0.0 {
            f.height * scale * 0.85
        } else {
            12.0 * scale
        };
        let size_pt = (em_mm / PT_MM).max(0.1);
        let origin = self.to_page(x, y);
        let align = match self.dc.text_align & 6 {
            2 => TextAlign::Right,
            6 => TextAlign::Center,
            _ => TextAlign::Left,
        };
        // Vertical reference: top (default), bottom (8) or baseline (24).
        let dy = match self.dc.text_align & 24 {
            24 => 0.0,
            8 => 0.2 * em_mm,
            _ => -0.8 * em_mm,
        };
        let mut span = TextSpan::new(text, f.face.clone(), size_pt);
        span.bold = f.bold;
        span.italic = f.italic;
        span.underline = f.underline.into();
        span.strikethrough = f.strikeout.into();
        let mut s = self.new_shape(ShapeKind::Text {
            spans: vec![span],
            origin: Point::ZERO,
            frame: None,
            align,
            para: ParagraphStyle::default(),
            on_path: None,
        });
        let rot = (f.escapement / 10.0).to_radians();
        s.transform = Affine::translate(origin.to_vec2())
            * Affine::rotate(rot)
            * Affine::translate(Vec2::new(0.0, dy));
        s.fill = Fill::Solid(self.dc.text_color);
        s.stroke = None;
        self.emit(s);
    }

    /// Where a text record starts. With TA_UPDATECP (text align bit 1)
    /// the record's own x, y are ignored: the text starts at the current
    /// position, which then moves on by the run's advances. An equation
    /// editor writes every piece this way after a MOVETO, with x, y left
    /// at 0: read from x, y, all the pieces fell on one spot.
    fn text_start(&mut self, x: f64, y: f64, dx: &[f64]) -> (f64, f64) {
        if self.dc.text_align & 1 == 0 {
            return (x, y);
        }
        let (cx, cy) = self.dc.cur;
        let run: f64 = dx.iter().sum();
        let turn = (self.dc.font.escapement / 10.0).to_radians();
        self.dc.cur = (cx + run * turn.cos(), cy - run * turn.sin());
        (cx, cy)
    }

    /// A run of text with its own advance for each character (the `dx`
    /// array of EXTTEXTOUT, logical units). A program that sets a line
    /// itself, as an equation editor does, writes all the characters of
    /// one font in one run and spaces them with these advances, leaving
    /// gaps where the other fonts' characters go: placed with the font's
    /// own advances they ran together over the gaps and over one another.
    /// An advance far from any character's width (more than 1.2 em or
    /// under 0.1 em) starts a new piece at its own place; ordinary text
    /// stays one object.
    fn spaced_text(&mut self, x: f64, y: f64, chars: Vec<String>, dx: &[f64]) {
        let f = &self.dc.font;
        let em = if f.height < 0.0 {
            -f.height
        } else {
            f.height * 0.85
        };
        // Pieces are laid along the baseline from the left end: only for
        // left-aligned, unturned text that doesn't move the current
        // position.
        if chars.len() < 2
            || dx.len() + 1 < chars.len()
            || em <= 0.0
            || self.dc.text_align & 6 != 0
            || f.escapement != 0.0
        {
            self.text(x, y, chars.concat());
            return;
        }
        let last = chars.len() - 1;
        let (mut at, mut start) = (0.0, 0.0);
        let mut piece = String::new();
        for (i, c) in chars.iter().enumerate() {
            piece.push_str(c);
            let d = dx.get(i).copied().unwrap_or(0.0);
            at += d;
            let whole = i < last && !chars[i + 1].is_empty();
            if whole && (d > 1.2 * em || d < 0.1 * em) {
                self.text(x + start, y, std::mem::take(&mut piece));
                start = at;
            }
        }
        self.text(x + start, y, piece);
    }

    /// Emit a run of raw glyph indices (`ETO_GLYPH_INDEX`): resolves back
    /// to editable Unicode text when the font's `cmap` covers every glyph,
    /// else emits exact vector outlines so shaped non-Latin runs never
    /// turn into `.notdef` question marks.
    fn glyph_run(&mut self, x: f64, y: f64, gids: &[u16], adv_logical: &[f64]) {
        if gids.is_empty() || self.shapes.len() >= MAX_SHAPES {
            return;
        }
        let f = self.dc.font.clone();
        let scale = self.scale();
        let em_mm = if f.height < 0.0 {
            -f.height * scale
        } else if f.height > 0.0 {
            f.height * scale * 0.85
        } else {
            12.0 * scale
        };
        let adv_mm: Vec<f64> = adv_logical.iter().map(|d| d * scale).collect();
        match tracedraw_core::document::text_outline::resolve_glyph_indices(
            &tracedraw_core::document::text_outline::GlyphRunRequest {
                family: &f.face,
                bold: f.bold,
                italic: f.italic,
                em_mm,
                gids,
                advances_mm: &adv_mm,
            },
        ) {
            Some(tracedraw_core::document::text_outline::ResolvedGlyphRun::Text(s)) => {
                self.text(x, y, s);
            }
            Some(tracedraw_core::document::text_outline::ResolvedGlyphRun::Path(path)) => {
                let origin = self.to_page(x, y);
                let dy = match self.dc.text_align & 24 {
                    24 => 0.0,
                    8 => 0.2 * em_mm,
                    _ => -0.8 * em_mm,
                };
                let rot = (f.escapement / 10.0).to_radians();
                let mut s = self.new_shape(ShapeKind::Path { path, closed: true });
                s.transform = Affine::translate(origin.to_vec2())
                    * Affine::rotate(rot)
                    * Affine::translate(Vec2::new(0.0, dy));
                s.fill = Fill::Solid(self.dc.text_color);
                s.stroke = None;
                self.emit(s);
            }
            None => {}
        }
    }

    /// A DIB (BITMAPINFOHEADER + pixels) placed in the logical rectangle.
    fn dib(&mut self, bmi: &[u8], bits: &[u8], x: f64, y: f64, w: f64, h: f64) {
        let Some((pw, ph, rgba)) = decode_dib(bmi, bits) else {
            self.warn("bitmap with an unsupported DIB format skipped");
            return;
        };
        let a = self.to_page(x, y);
        let b = self.to_page(x + w, y + h);
        // The other two corners: the picture turned or slanted by the
        // world transform keeps its turn, not the box round it.
        let right = self.to_page(x + w, y);
        let below = self.to_page(x, y + h);
        let png = crate::svg::encode_png(pw, ph, &rgba);
        if png.is_empty() {
            return;
        }
        let tol = 1e-6 * (1.0 + (b - a).hypot());
        if (right.y - a.y).abs() > tol || (below.x - a.x).abs() > tol {
            let (across, down) = (right - a, a - below);
            let (bw, bh) = (across.hypot(), down.hypot());
            if bw <= 0.0 || bh <= 0.0 {
                return;
            }
            // Local box (bw x bh, y up); its top-left corner goes to `a`.
            let mut s = self.new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, bw, bh),
                width_px: pw,
                height_px: ph,
                png: png.into(),
                fx: None,
            });
            s.transform = Affine::new([
                across.x / bw,
                across.y / bw,
                down.x / bh,
                down.y / bh,
                below.x,
                below.y,
            ]);
            s.fill = Fill::None;
            s.stroke = None;
            self.emit(s);
            return;
        }
        let rect = Rect::from_points(a, b);
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        // The image's top-left corner is at `a`; when the mapping puts it
        // below or right of the opposite corner the image is mirrored.
        let flip_y = a.y < b.y;
        let flip_x = a.x > b.x;
        let mut s = self.new_shape(ShapeKind::Bitmap {
            rect,
            width_px: pw,
            height_px: ph,
            png: png.into(),
            fx: None,
        });
        let c = rect.center();
        s.transform = Affine::translate(c.to_vec2())
            * Affine::scale_non_uniform(
                if flip_x { -1.0 } else { 1.0 },
                if flip_y { -1.0 } else { 1.0 },
            )
            * Affine::translate(-c.to_vec2());
        s.fill = Fill::None;
        s.stroke = None;
        self.emit(s);
    }

    fn select_object(&mut self, h: u32) {
        if h & 0x8000_0000 != 0 {
            // Stock objects.
            match h & 0x7fff_ffff {
                0 => self.dc.brush.fill = Fill::Solid(Color::WHITE),
                1 => self.dc.brush.fill = Fill::Solid(Color::rgb8(192, 192, 192)),
                2 => self.dc.brush.fill = Fill::Solid(Color::rgb8(128, 128, 128)),
                3 => self.dc.brush.fill = Fill::Solid(Color::rgb8(64, 64, 64)),
                4 => self.dc.brush.fill = Fill::Solid(Color::BLACK),
                5 => self.dc.brush.fill = Fill::None,
                6 => {
                    self.dc.pen = Pen {
                        color: Color::WHITE,
                        ..Pen::default()
                    }
                }
                7 => self.dc.pen = Pen::default(),
                8 => {
                    self.dc.pen = Pen {
                        null: true,
                        ..Pen::default()
                    }
                }
                _ => {}
            }
            return;
        }
        match self.objects.get(&h) {
            Some(Obj::Pen(p)) => self.dc.pen = p.clone(),
            Some(Obj::Brush(b)) => self.dc.brush = b.clone(),
            Some(Obj::Font(f)) => self.dc.font = f.clone(),
            _ => {}
        }
    }

    fn set_clip_rect(&mut self, l: f64, t: f64, r: f64, b: f64) {
        let path = self.rect_path(l, t, r, b, 0.0);
        self.intersect_clip(path);
    }

    fn intersect_clip(&mut self, path: BezPath) {
        self.dc.clip = Some(match self.dc.clip.take() {
            Some(c) => {
                let r = tracedraw_core::shaping::overlay(
                    &c,
                    &path,
                    tracedraw_core::shaping::Op::Intersect,
                );
                if r.elements().is_empty() {
                    path
                } else {
                    r
                }
            }
            None => path,
        });
    }
}

/// Decode a DIB into RGBA8: 1, 4, 8 (palette), 16, 24 and 32 bit
/// uncompressed, BI_BITFIELDS 32 bit, and JPEG or PNG payloads.
fn decode_dib(bmi: &[u8], bits: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bmi.len() < 40 {
        return None;
    }
    let hdr = u32_at(bmi, 0) as usize;
    let w = i32_at(bmi, 4);
    let h_raw = i32_at(bmi, 8);
    let bpp = u16_at(bmi, 14) as usize;
    let comp = u32_at(bmi, 16);
    let clr_used = u32_at(bmi, 32) as usize;
    if w <= 0 || h_raw == 0 || w > 20000 || h_raw.unsigned_abs() > 20000 {
        return None;
    }
    let (w, h) = (w as u32, h_raw.unsigned_abs());
    let top_down = h_raw < 0;
    if comp == 4 || comp == 5 {
        // BI_JPEG / BI_PNG
        let fmt = if comp == 4 {
            image::ImageFormat::Jpeg
        } else {
            image::ImageFormat::Png
        };
        let img = image::load_from_memory_with_format(bits, fmt)
            .ok()?
            .to_rgba8();
        let (iw, ih) = img.dimensions();
        return Some((iw, ih, img.into_raw()));
    }
    let row_bytes = (w as usize * bpp).div_ceil(32) * 4;
    // Uncompressed data must be there in full; this also bounds the work
    // on damaged headers claiming huge sizes.
    if comp != 0 && comp != 3 {
        return None;
    }
    if row_bytes.saturating_mul(h as usize) > bits.len() || (w as u64) * (h as u64) > 50_000_000 {
        return None;
    }
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let palette_at = hdr;
    let palette_len = if bpp <= 8 {
        let n = if clr_used > 0 { clr_used } else { 1 << bpp };
        n.min(256).min(bmi.len().saturating_sub(hdr) / 4)
    } else {
        0
    };
    let palette: Vec<[u8; 3]> = (0..palette_len)
        .map(|i| {
            let o = palette_at + i * 4;
            [u8_at(bmi, o + 2), u8_at(bmi, o + 1), u8_at(bmi, o)]
        })
        .collect();
    // Bit masks for 16/32-bit BITFIELDS.
    let masks = if comp == 3 {
        let o = hdr;
        let m = if bmi.len() >= o + 12 {
            [u32_at(bmi, o), u32_at(bmi, o + 4), u32_at(bmi, o + 8)]
        } else {
            [u32_at(bmi, 40), u32_at(bmi, 44), u32_at(bmi, 48)]
        };
        Some(m)
    } else {
        None
    };
    let channel = |v: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).count_ones();
        let raw = (v & mask) >> shift;
        if bits >= 8 {
            (raw >> (bits - 8)) as u8
        } else {
            ((raw as u64 * 255) / ((1u64 << bits) - 1)) as u8
        }
    };
    let mut any_alpha = false;
    for row in 0..h as usize {
        let src_row = if top_down { row } else { h as usize - 1 - row };
        let base = src_row * row_bytes;
        for x in 0..w as usize {
            let o = (row * w as usize + x) * 4;
            let px: [u8; 4] = match bpp {
                1 => {
                    let byte = u8_at(bits, base + x / 8);
                    let idx = ((byte >> (7 - (x % 8))) & 1) as usize;
                    let c = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], 255]
                }
                4 => {
                    let byte = u8_at(bits, base + x / 2);
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0xf } as usize;
                    let c = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], 255]
                }
                8 => {
                    let idx = u8_at(bits, base + x) as usize;
                    let c = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], 255]
                }
                16 => {
                    let v = u16_at(bits, base + x * 2) as u32;
                    match masks {
                        Some(m) => [channel(v, m[0]), channel(v, m[1]), channel(v, m[2]), 255],
                        None => [
                            (((v >> 10) & 31) * 255 / 31) as u8,
                            (((v >> 5) & 31) * 255 / 31) as u8,
                            ((v & 31) * 255 / 31) as u8,
                            255,
                        ],
                    }
                }
                24 => {
                    let o = base + x * 3;
                    [u8_at(bits, o + 2), u8_at(bits, o + 1), u8_at(bits, o), 255]
                }
                32 => {
                    let v = u32_at(bits, base + x * 4);
                    match masks {
                        Some(m) => {
                            let a = !(m[0] | m[1] | m[2]);
                            let al = if a != 0 { channel(v, a) } else { 255 };
                            if al != 255 {
                                any_alpha = true;
                            }
                            [channel(v, m[0]), channel(v, m[1]), channel(v, m[2]), al]
                        }
                        None => {
                            let a = (v >> 24) as u8;
                            if a != 0 {
                                any_alpha = true;
                            }
                            [
                                ((v >> 16) & 0xff) as u8,
                                ((v >> 8) & 0xff) as u8,
                                (v & 0xff) as u8,
                                a,
                            ]
                        }
                    }
                }
                _ => return None,
            };
            rgba[o..o + 4].copy_from_slice(&px);
        }
    }
    // 32-bit DIBs without any alpha written are opaque.
    if bpp == 32 && !any_alpha {
        for px in rgba.chunks_mut(4) {
            px[3] = 255;
        }
    }
    Some((w, h, rgba))
}

// ---------------------------------------------------------------- EMF

fn parse_emf(b: &[u8], ids: &mut IdSource) -> Result<Imported, String> {
    let hsize = u32_at(b, 4) as usize;
    if hsize < 88 || hsize > b.len() {
        return Err("bad EMF header".into());
    }
    let bounds = [i32_at(b, 8), i32_at(b, 12), i32_at(b, 16), i32_at(b, 20)];
    let frame = [i32_at(b, 24), i32_at(b, 28), i32_at(b, 32), i32_at(b, 36)];
    let dev_px = (i32_at(b, 72), i32_at(b, 76));
    let dev_mm = (i32_at(b, 80), i32_at(b, 84));
    let dpi = if dev_mm.0 > 0 {
        dev_px.0 as f64 / (dev_mm.0 as f64 / 25.4)
    } else {
        96.0
    };
    // The bounds and frame are i32 each way: a damaged header with the
    // extremes of the range overflows their difference in i32, so it is
    // taken in i64.
    let span = |lo: i32, hi: i32| (i64::from(hi) - i64::from(lo)).max(0) as f64;
    let bw = (span(bounds[0], bounds[2]) + 1.0).max(1.0);
    let bh = (span(bounds[1], bounds[3]) + 1.0).max(1.0);
    let mut fw = span(frame[0], frame[2]).max(1.0) / 100.0;
    let mut fh = span(frame[1], frame[3]).max(1.0) / 100.0;
    // The frame is in hundredths of a millimetre: a page 1280 px wide
    // (338.667 mm) came back 338.67 mm, a pixel wider once exported.
    // A header that also gives the size in micrometres (the second
    // extension) gives it closer, taken when it agrees with the frame.
    if hsize >= 108 {
        let (uw, uh) = (i32_at(b, 100) as f64 / 1000.0, i32_at(b, 104) as f64 / 1000.0);
        if uw > 0.0 && uh > 0.0 && (uw - fw).abs() <= 0.02 && (uh - fh).abs() <= 0.02 {
            (fw, fh) = (uw, uh);
        }
    }
    let (page_w, page_h) = if fw > 0.0 && fh > 0.0 {
        (fw, fh)
    } else {
        (bw / dpi * 25.4, bh / dpi * 25.4)
    };
    let dev = Device {
        left: bounds[0] as f64,
        top: bounds[1] as f64,
        sx: page_w / bw,
        sy: page_h / bh,
        page_h,
        dpi,
    };
    let mut pl = Player::new(ids, dev);
    let mut off = hsize;
    let mut n = 0;
    while off + 8 <= b.len() && n < MAX_RECORDS {
        n += 1;
        let ty = u32_at(b, off);
        let size = u32_at(b, off + 4) as usize;
        if size < 8 || off + size > b.len() {
            pl.warn("truncated record; stopped");
            break;
        }
        let r = &b[off..off + size];
        if ty == 14 {
            break;
        }
        pl.emf_record(ty, r);
        off += size;
    }
    if pl.points > MAX_POINTS {
        pl.warn("point limit reached; drawing truncated");
    }
    Ok(Imported {
        shapes: pl.shapes,
        size: Size::new(page_w, page_h),
        warnings: pl.warnings,
    })
}

/// The points a record claims, no more than it holds: a damaged count
/// of millions in a short record would otherwise be walked in full for
/// every record of the file (#3339).
fn points32(r: &[u8], off: usize, n: usize) -> Vec<(f64, f64)> {
    (0..n.min(r.len().saturating_sub(off) / 8))
        .filter(|i| off + i * 8 + 8 <= r.len())
        .map(|i| {
            (
                i32_at(r, off + i * 8) as f64,
                i32_at(r, off + i * 8 + 4) as f64,
            )
        })
        .collect()
}

fn points16(r: &[u8], off: usize, n: usize) -> Vec<(f64, f64)> {
    (0..n.min(r.len().saturating_sub(off) / 4))
        .filter(|i| off + i * 4 + 4 <= r.len())
        .map(|i| {
            (
                i16_at(r, off + i * 4) as f64,
                i16_at(r, off + i * 4 + 2) as f64,
            )
        })
        .collect()
}

fn utf16_at(r: &[u8], off: usize, chars: usize) -> String {
    let units: Vec<u16> = (0..chars.min(r.len().saturating_sub(off) / 2))
        .filter(|i| off + i * 2 + 2 <= r.len())
        .map(|i| u16_at(r, off + i * 2))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// A UTF-16 string as one piece per code unit, in step with its advances
/// (the second half of a surrogate pair is an empty piece).
fn utf16_units_at(r: &[u8], off: usize, chars: usize) -> Vec<String> {
    let units: Vec<u16> = (0..chars.min(r.len().saturating_sub(off) / 2))
        .filter(|i| off + i * 2 + 2 <= r.len())
        .map(|i| u16_at(r, off + i * 2))
        .take_while(|u| *u != 0)
        .collect();
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if (0xD800..0xDC00).contains(&units[i]) && i + 1 < units.len() {
            out.push(String::from_utf16_lossy(&units[i..i + 2]));
            out.push(String::new());
            i += 2;
        } else {
            out.push(String::from_utf16_lossy(&units[i..i + 1]));
            i += 1;
        }
    }
    out
}

impl Player<'_> {
    fn emf_record(&mut self, ty: u32, r: &[u8]) {
        let count = |o: usize| -> usize { (u32_at(r, o) as usize).min(MAX_POINTS) };
        match ty {
            // Polygons and lines, 32-bit points: bounds(16) count(4) points.
            2..=6 => {
                let n = count(24);
                let pts = points32(r, 28, n);
                self.points += pts.len();
                match ty {
                    2 => self.polybezier(&pts, false),
                    3 => self.polygon(&pts),
                    4 => self.polyline(&pts, false),
                    5 => self.polybezier(&pts, true),
                    _ => self.polyline(&pts, true),
                }
            }
            // 16-bit variants.
            85..=89 => {
                let n = count(24);
                let pts = points16(r, 28, n);
                self.points += pts.len();
                match ty {
                    85 => self.polybezier(&pts, false),
                    86 => self.polygon(&pts),
                    87 => self.polyline(&pts, false),
                    88 => self.polybezier(&pts, true),
                    _ => self.polyline(&pts, true),
                }
            }
            // POLYPOLYLINE / POLYPOLYGON: bounds, nPolys, cpts, counts, points.
            7 | 8 | 90 | 91 => {
                let npolys = count(24).min(r.len().saturating_sub(32) / 4);
                let total = count(28);
                let counts: Vec<usize> = (0..npolys).map(|i| count(32 + i * 4)).collect();
                let pts_off = 32 + npolys * 4;
                let pts = if ty < 50 {
                    points32(r, pts_off, total)
                } else {
                    points16(r, pts_off, total)
                };
                self.points += pts.len();
                let mut polys = Vec::new();
                let mut at = 0;
                for c in counts {
                    let end = (at + c).min(pts.len());
                    if at < end {
                        polys.push(pts[at..end].to_vec());
                    }
                    at = end;
                }
                if ty == 8 || ty == 91 {
                    self.polypolygon(&polys);
                } else {
                    for p in polys {
                        self.polyline(&p, false);
                    }
                }
            }
            9 => self.dc.window_ext = (i32_at(r, 8) as f64, i32_at(r, 12) as f64),
            10 => self.dc.window_org = (i32_at(r, 8) as f64, i32_at(r, 12) as f64),
            11 => self.dc.viewport_ext = (i32_at(r, 8) as f64, i32_at(r, 12) as f64),
            12 => self.dc.viewport_org = (i32_at(r, 8) as f64, i32_at(r, 12) as f64),
            17 => self.dc.map_mode = u32_at(r, 8),
            18 => self.dc.bk_mode = u32_at(r, 8),
            19 => self.dc.polyfill_even_odd = u32_at(r, 8) != 2,
            // SETMITERLIMIT: a float as the system writes it, or a whole
            // number as the format's notes give it. It was passed over, so
            // corners sharper than the program's own limit came in
            // bevelled.
            58 => {
                let f = f32_at(r, 8) as f64;
                let n = u32_at(r, 8) as f64;
                if f.is_finite() && (1.0..=1e4).contains(&f) {
                    self.dc.miter = f;
                } else if (1.0..=1e4).contains(&n) {
                    self.dc.miter = n;
                }
            }
            24 => self.dc.text_color = colorref(u32_at(r, 8)),
            25 => self.dc.bk_color = colorref(u32_at(r, 8)),
            22 => self.dc.text_align = u32_at(r, 8),
            27 => {
                let (x, y) = (i32_at(r, 8) as f64, i32_at(r, 12) as f64);
                self.move_to(x, y);
            }
            30 => {
                let (l, t, rr, bb) = (
                    i32_at(r, 8) as f64,
                    i32_at(r, 12) as f64,
                    i32_at(r, 16) as f64,
                    i32_at(r, 20) as f64,
                );
                self.set_clip_rect(l, t, rr, bb);
            }
            33 => {
                if self.saved.len() < 256 {
                    self.saved.push(self.dc.clone());
                }
            }
            34 => {
                let n = i32_at(r, 8);
                let back = if n < 0 { (-n) as usize } else { 1 };
                for _ in 0..back {
                    if let Some(dc) = self.saved.pop() {
                        self.dc = dc;
                    }
                }
            }
            35 | 36 => {
                let m = Affine::new([
                    f32_at(r, 8) as f64,
                    f32_at(r, 12) as f64,
                    f32_at(r, 16) as f64,
                    f32_at(r, 20) as f64,
                    f32_at(r, 24) as f64,
                    f32_at(r, 28) as f64,
                ]);
                if m.as_coeffs().iter().all(|v| v.is_finite()) {
                    if ty == 35 {
                        self.dc.world = m;
                    } else {
                        match u32_at(r, 32) {
                            1 => self.dc.world = Affine::IDENTITY,
                            2 => self.dc.world *= m,
                            3 => self.dc.world = m * self.dc.world,
                            _ => {}
                        }
                    }
                }
            }
            37 => self.select_object(u32_at(r, 8)),
            38 => {
                let h = u32_at(r, 8);
                let pen = Pen {
                    null: u32_at(r, 12) & 0xf == 5,
                    style: u32_at(r, 12),
                    width: i32_at(r, 16) as f64,
                    color: colorref(u32_at(r, 24)),
                    ..Pen::default()
                };
                self.objects.insert(h, Obj::Pen(pen));
            }
            95 => {
                let h = u32_at(r, 8);
                let style = u32_at(r, 28);
                let width = u32_at(r, 32) as f64;
                let brush_style = u32_at(r, 36);
                let color = colorref(u32_at(r, 40));
                let (cap, join) = pen_ends(style);
                // A user-styled pen lists its dashes and gaps after the
                // hatch (at most a few dozen; a wild count reads none).
                let count = u32_at(r, 48) as usize;
                let dashes = if style & 0xf == 7 && count <= 64 && r.len() >= 52 + count * 4 {
                    (0..count).map(|i| u32_at(r, 52 + i * 4) as f64).collect()
                } else {
                    Vec::new()
                };
                let pen = Pen {
                    null: style & 0xf == 5 || brush_style == 1,
                    style,
                    width,
                    color,
                    cap,
                    join,
                    dashes,
                };
                self.objects.insert(h, Obj::Pen(pen));
            }
            39 => {
                let h = u32_at(r, 8);
                let style = u32_at(r, 12);
                let color = colorref(u32_at(r, 16));
                let fill = match style {
                    1 => Fill::None,
                    _ => Fill::Solid(color),
                };
                self.objects.insert(h, Obj::Brush(Brush { fill }));
            }
            40 => {
                self.objects.remove(&u32_at(r, 8));
            }
            42 | 43 => {
                let (l, t, rr, bb) = (
                    i32_at(r, 8) as f64,
                    i32_at(r, 12) as f64,
                    i32_at(r, 16) as f64,
                    i32_at(r, 20) as f64,
                );
                if ty == 42 {
                    self.ellipse(l, t, rr, bb);
                } else {
                    self.rectangle(l, t, rr, bb, 0.0);
                }
            }
            44 => {
                let (l, t, rr, bb) = (
                    i32_at(r, 8) as f64,
                    i32_at(r, 12) as f64,
                    i32_at(r, 16) as f64,
                    i32_at(r, 20) as f64,
                );
                let radius = (i32_at(r, 24).min(i32_at(r, 28)) as f64 / 2.0).abs() * self.scale();
                self.rectangle(l, t, rr, bb, radius);
            }
            45 | 46 | 47 | 55 => {
                let (l, t, rr, bb) = (
                    i32_at(r, 8) as f64,
                    i32_at(r, 12) as f64,
                    i32_at(r, 16) as f64,
                    i32_at(r, 20) as f64,
                );
                let p1 = (i32_at(r, 24) as f64, i32_at(r, 28) as f64);
                let p2 = (i32_at(r, 32) as f64, i32_at(r, 36) as f64);
                let kind = match ty {
                    46 => 1,
                    47 => 2,
                    _ => 0,
                };
                self.arc(l, t, rr, bb, p1, p2, kind);
            }
            54 => {
                let (x, y) = (i32_at(r, 8) as f64, i32_at(r, 12) as f64);
                self.line_to(x, y);
            }
            59 => {
                self.path = Some(BezPath::new());
                self.recording = true;
            }
            60 => {
                self.recording = false;
                self.last_path = self.path.take().unwrap_or_default();
            }
            61 => {
                if let Some(p) = &mut self.path {
                    p.close_path();
                }
            }
            62 => {
                let p = self.last_path.clone();
                self.emit_path(p, true, false);
            }
            63 => {
                let p = self.last_path.clone();
                self.emit_path(p, true, true);
            }
            64 => {
                let p = self.last_path.clone();
                self.emit_path(p, false, true);
            }
            67 => {
                let p = self.last_path.clone();
                if !p.elements().is_empty() {
                    match u32_at(r, 8) {
                        // RGN_COPY
                        5 => self.dc.clip = Some(p),
                        _ => self.intersect_clip(p),
                    }
                }
            }
            68 => {
                self.path = None;
                self.recording = false;
            }
            75 => {
                // EXTSELECTCLIPRGN: region data of rectangles in device units.
                let mode = u32_at(r, 12);
                if mode == 5 && u32_at(r, 8) == 0 {
                    self.dc.clip = None;
                } else if let Some(path) = self.region_path(r, 16) {
                    match mode {
                        5 => self.dc.clip = Some(path),
                        _ => self.intersect_clip(path),
                    }
                }
            }
            76 | 77 => {
                // BITBLT / STRETCHBLT: dest rect, rop, src, xform, bk, usage, bmi, bits.
                let (x, y, w, h) = (
                    i32_at(r, 24) as f64,
                    i32_at(r, 28) as f64,
                    i32_at(r, 32) as f64,
                    i32_at(r, 36) as f64,
                );
                let (off_bmi, cb_bmi, off_bits, cb_bits) = (
                    u32_at(r, 84) as usize,
                    u32_at(r, 88) as usize,
                    u32_at(r, 92) as usize,
                    u32_at(r, 96) as usize,
                );
                if cb_bmi > 0 {
                    if let (Some(bmi), Some(bits)) = (
                        r.get(off_bmi..off_bmi.saturating_add(cb_bmi)),
                        r.get(off_bits..off_bits.saturating_add(cb_bits)),
                    ) {
                        self.dib(bmi, bits, x, y, w, h);
                    }
                }
            }
            81 => {
                // STRETCHDIBITS.
                let (x, y) = (i32_at(r, 24) as f64, i32_at(r, 28) as f64);
                let (off_bmi, cb_bmi, off_bits, cb_bits) = (
                    u32_at(r, 48) as usize,
                    u32_at(r, 52) as usize,
                    u32_at(r, 56) as usize,
                    u32_at(r, 60) as usize,
                );
                let (w, h) = (i32_at(r, 72) as f64, i32_at(r, 76) as f64);
                if let (Some(bmi), Some(bits)) = (
                    r.get(off_bmi..off_bmi.saturating_add(cb_bmi)),
                    r.get(off_bits..off_bits.saturating_add(cb_bits)),
                ) {
                    self.dib(bmi, bits, x, y, w, h);
                }
            }
            114 => {
                // ALPHABLEND: like STRETCHBLT with a blend function.
                let (x, y, w, h) = (
                    i32_at(r, 24) as f64,
                    i32_at(r, 28) as f64,
                    i32_at(r, 32) as f64,
                    i32_at(r, 36) as f64,
                );
                let (off_bmi, cb_bmi, off_bits, cb_bits) = (
                    u32_at(r, 84) as usize,
                    u32_at(r, 88) as usize,
                    u32_at(r, 92) as usize,
                    u32_at(r, 96) as usize,
                );
                if let (Some(bmi), Some(bits)) = (
                    r.get(off_bmi..off_bmi.saturating_add(cb_bmi)),
                    r.get(off_bits..off_bits.saturating_add(cb_bits)),
                ) {
                    self.dib(bmi, bits, x, y, w, h);
                }
            }
            82 => {
                // EXTCREATEFONTINDIRECTW: ihFont, LOGFONTW.
                let h = u32_at(r, 8);
                let font = Font {
                    height: i32_at(r, 12) as f64,
                    escapement: i32_at(r, 20) as f64,
                    bold: i32_at(r, 28) >= 600,
                    italic: u8_at(r, 32) != 0,
                    underline: u8_at(r, 33) != 0,
                    strikeout: u8_at(r, 34) != 0,
                    charset: u8_at(r, 35),
                    face: {
                        let f = utf16_at(r, 40, 32);
                        if f.is_empty() {
                            "Arial".into()
                        } else {
                            f
                        }
                    },
                };
                self.objects.insert(h, Obj::Font(font));
            }
            83 | 84 => {
                // EXTTEXTOUTA/W: bounds, mode, scales, EMRTEXT.
                let (x, y) = (i32_at(r, 36) as f64, i32_at(r, 40) as f64);
                let n = (u32_at(r, 44) as usize).min(100_000);
                let off_s = u32_at(r, 48) as usize;
                let opts = u32_at(r, 52);
                let off_dx = u32_at(r, 72) as usize;
                if opts & 0x0010 != 0 {
                    // ETO_GLYPH_INDEX: 16-bit font glyph indices at `off_s`,
                    // not UTF-16 code units.
                    let gids: Vec<u16> = (0..n)
                        .filter_map(|i| {
                            let at = off_s.checked_add(i.checked_mul(2)?)?;
                            (at + 2 <= r.len()).then(|| u16_at(r, at))
                        })
                        .collect();
                    let dx_step = if opts & 0x2000 != 0 { 8usize } else { 4usize };
                    let adv: Vec<f64> = if off_dx > 0 {
                        (0..n)
                            .filter_map(|i| {
                                let at = off_dx.checked_add(i.checked_mul(dx_step)?)?;
                                (at + 4 <= r.len()).then(|| i32_at(r, at) as f64)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let (x, y) = self.text_start(x, y, &adv);
                    self.glyph_run(x, y, &gids, &adv);
                } else {
                    let chars = if ty == 84 {
                        utf16_units_at(r, off_s, n)
                    } else {
                        let charset = self.dc.font.charset;
                        r.get(off_s..off_s.saturating_add(n))
                            .map(|s| gdi_byte_chars(s, charset))
                            .unwrap_or_default()
                    };
                    let dx_step = if opts & 0x2000 != 0 { 8usize } else { 4usize };
                    let dx: Vec<f64> = if off_dx > 0 {
                        (0..chars.len())
                            .filter_map(|i| {
                                let at = off_dx.checked_add(i.checked_mul(dx_step)?)?;
                                (at + 4 <= r.len()).then(|| i32_at(r, at) as f64)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let (x, y) = self.text_start(x, y, &dx);
                    self.spaced_text(x, y, chars, &dx);
                }
            }
            // Records with no effect on the geometry.
            1 | 13 | 15 | 16 | 20 | 21 | 23 | 26 | 28 | 29 | 31 | 32 | 41 | 48 | 49 | 50 | 51
            | 52 | 53 | 57 | 65 | 66 | 69 | 70 | 71 | 72 | 73 | 74 | 78 | 79 | 80 | 93 | 94
            | 96 | 97 | 98 | 99 | 100 | 101 | 102 | 103 | 104 | 105 | 106 | 107 | 108 | 109
            | 110 | 111 | 112 | 113 | 115 | 116 | 117 | 119 | 120 | 121 | 122 => {}
            118 => self.gradient_fill(r),
            56 | 92 => self.warn("PolyDraw record not supported"),
            other => self.warn(format!("EMF record {other} skipped")),
        }
    }

    /// A region (RGNDATA) as the union of its rectangles, device units.
    fn region_path(&self, r: &[u8], off: usize) -> Option<BezPath> {
        // RGNDATAHEADER: size(4) type(4) count(4) rgnSize(4) bounds(16).
        let count = (u32_at(r, off + 8) as usize).min(r.len() / 16);
        if count == 0 {
            return None;
        }
        let mut path = BezPath::new();
        for i in 0..count {
            let o = off + 32 + i * 16;
            if o + 16 > r.len() {
                break;
            }
            let (l, t, rr, bb) = (
                i32_at(r, o) as f64,
                i32_at(r, o + 4) as f64,
                i32_at(r, o + 8) as f64,
                i32_at(r, o + 12) as f64,
            );
            // Region rectangles are device pixels: bypass the map mode.
            let a = Point::new(
                (l - self.dev.left) * self.dev.sx,
                self.dev.page_h - (t - self.dev.top) * self.dev.sy,
            );
            let c = Point::new(
                (rr - self.dev.left) * self.dev.sx,
                self.dev.page_h - (bb - self.dev.top) * self.dev.sy,
            );
            path.extend(
                Rect::from_points(a, c)
                    .to_path(0.01)
                    .elements()
                    .iter()
                    .copied(),
            );
        }
        (!path.elements().is_empty()).then_some(path)
    }

    /// GRADIENTFILL: triangles or rectangles with per-vertex colours; each
    /// is drawn as a flat polygon in the average colour.
    fn gradient_fill(&mut self, r: &[u8]) {
        let nver = (u32_at(r, 24) as usize).min(r.len() / 16);
        let ntri = (u32_at(r, 28) as usize).min(r.len() / 8);
        let mode = u32_at(r, 32);
        let vert_off = 36;
        let vert = |i: usize| -> Option<((f64, f64), Color)> {
            let o = vert_off + i * 16;
            if o + 16 > r.len() || i >= nver {
                return None;
            }
            let c = Color::rgb8(
                (u16_at(r, o + 8) >> 8) as u8,
                (u16_at(r, o + 10) >> 8) as u8,
                (u16_at(r, o + 12) >> 8) as u8,
            );
            Some(((i32_at(r, o) as f64, i32_at(r, o + 4) as f64), c))
        };
        let idx_off = vert_off + nver * 16;
        let per = if mode == 2 { 3 } else { 2 };
        for t in 0..ntri {
            let o = idx_off + t * per * 4;
            let ids: Vec<usize> = (0..per).map(|k| u32_at(r, o + k * 4) as usize).collect();
            let vs: Vec<((f64, f64), Color)> = ids.iter().filter_map(|i| vert(*i)).collect();
            if vs.len() != per {
                continue;
            }
            let avg = {
                let n = vs.len() as f32;
                let mut acc = [0.0f32; 3];
                for (_, c) in &vs {
                    let [cr, cg, cb] = c.to_rgb8();
                    acc[0] += cr as f32;
                    acc[1] += cg as f32;
                    acc[2] += cb as f32;
                }
                Color::rgb8((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8)
            };
            let saved = self.dc.brush.clone();
            let saved_pen = self.dc.pen.clone();
            self.dc.brush = Brush {
                fill: Fill::Solid(avg),
            };
            self.dc.pen = Pen {
                null: true,
                ..Pen::default()
            };
            if per == 3 {
                let pts: Vec<(f64, f64)> = vs.iter().map(|(p, _)| *p).collect();
                self.polygon(&pts);
            } else {
                let (a, b) = (vs[0].0, vs[1].0);
                self.rectangle(a.0, a.1, b.0, b.1, 0.0);
            }
            self.dc.brush = saved;
            self.dc.pen = saved_pen;
        }
    }
}

// ---------------------------------------------------------------- WMF

/// The slots of a WMF object table. A new object takes the lowest free
/// slot, as GDI does; the free slots are kept in a heap, as looking for
/// the lowest one along the table made a file of many objects take
/// seconds per megabyte (#3339). WMF numbers its objects in 16 bits.
#[derive(Default)]
struct WmfTable {
    used: Vec<bool>,
    free: std::collections::BinaryHeap<std::cmp::Reverse<usize>>,
}

impl WmfTable {
    fn take(&mut self) -> Option<usize> {
        while let Some(std::cmp::Reverse(i)) = self.free.pop() {
            if !self.used[i] {
                self.used[i] = true;
                return Some(i);
            }
        }
        if self.used.len() > usize::from(u16::MAX) {
            return None;
        }
        self.used.push(true);
        Some(self.used.len() - 1)
    }

    fn release(&mut self, i: usize) {
        if self.used.get(i) == Some(&true) {
            self.used[i] = false;
            self.free.push(std::cmp::Reverse(i));
        }
    }
}

fn parse_wmf(b: &[u8], ids: &mut IdSource) -> Result<Imported, String> {
    let mut off = 0;
    let (mut window, mut viewport_set) = ((0.0, 0.0), false);
    // Placeable header: key, handle, bbox (4 x i16), inch, reserved, checksum.
    let placeable = if u32_at(b, 0) == 0x9AC6_CDD7 {
        let bbox = [i16_at(b, 6), i16_at(b, 8), i16_at(b, 10), i16_at(b, 12)];
        let inch = u16_at(b, 14).max(1) as f64;
        off = 22;
        Some((bbox, inch))
    } else {
        None
    };
    if off + 18 > b.len() {
        return Err("bad WMF header".into());
    }
    off += 18;
    // The first records: the window extent (the size of a metafile
    // without a placeable header), whether a viewport is set, and the
    // map mode.
    let mut scaled = false;
    {
        let mut o = off;
        let mut n = 0;
        while o + 6 <= b.len() && n < 64 {
            n += 1;
            let size = u32_at(b, o) as usize * 2;
            let fnc = u16_at(b, o + 4);
            if size < 6 {
                break;
            }
            match fnc {
                0x020C => window = (i16_at(b, o + 8) as f64, i16_at(b, o + 6) as f64),
                0x020E => viewport_set = true,
                0x0103 => scaled = matches!(u16_at(b, o + 6), 7 | 8),
                _ => {}
            }
            o += size;
        }
    }
    let (page_w, page_h, dev) = match placeable {
        Some((bbox, inch)) => {
            let w_units = (bbox[2] as f64 - bbox[0] as f64).abs().max(1.0);
            let h_units = (bbox[3] as f64 - bbox[1] as f64).abs().max(1.0);
            let k = 25.4 / inch;
            let (pw, ph) = (w_units * k, h_units * k);
            (
                pw,
                ph,
                Device {
                    left: bbox[0] as f64,
                    top: bbox[1] as f64,
                    sx: k,
                    sy: k,
                    page_h: ph,
                    dpi: inch,
                },
            )
        }
        None => {
            let (w, h) = (window.0.abs().max(1.0), window.1.abs().max(1.0));
            // Assume 96 dpi logical pixels. The window origin is taken
            // off when logical units become device pixels, so the device
            // starts at 0 (it was taken off twice).
            let k = 25.4 / 96.0;
            (
                w * k,
                h * k,
                Device {
                    left: 0.0,
                    top: 0.0,
                    sx: k,
                    sy: k,
                    page_h: h * k,
                    dpi: 96.0,
                },
            )
        }
    };
    let mut pl = Player::new(ids, dev);
    // A metafile without a frame that scales its window but sets no
    // viewport (the pictures objects embedded in other files keep, #1131)
    // is drawn the size of its window, as the program showing it would
    // stretch it over the object; the default viewport of one pixel made
    // it a speck.
    if placeable.is_none() && !viewport_set && window.0 != 0.0 && window.1 != 0.0 {
        pl.dc.viewport_ext = window;
    }
    // A placeable metafile in a scaling map mode without a viewport of
    // its own maps its window onto its frame, as Windows plays it.
    if let (Some((bbox, _)), false, true) = (placeable, viewport_set, scaled) {
        pl.dc.viewport_org = (bbox[0] as f64, bbox[1] as f64);
        pl.dc.viewport_ext = (
            bbox[2] as f64 - bbox[0] as f64,
            bbox[3] as f64 - bbox[1] as f64,
        );
    }
    // WMF logical units map straight to the placeable units: the window
    // transform is applied by SETWINDOWORG/EXT when present.
    let mut n = 0;
    let mut wmf_objects = WmfTable::default();
    while off + 6 <= b.len() && n < MAX_RECORDS {
        n += 1;
        let size = u32_at(b, off) as usize * 2;
        let fnc = u16_at(b, off + 4);
        if size < 6 || off + size > b.len() {
            break;
        }
        let r = &b[off..off + size];
        if fnc == 0 {
            break;
        }
        pl.wmf_record(fnc, r, &mut wmf_objects);
        off += size;
    }
    Ok(Imported {
        shapes: pl.shapes,
        size: Size::new(page_w, page_h),
        warnings: pl.warnings,
    })
}

impl Player<'_> {
    fn wmf_add_object(&mut self, objs: &mut WmfTable, o: Obj) {
        match objs.take() {
            Some(idx) => {
                self.objects.insert(idx as u32, o);
            }
            None => self.warn("more objects than a metafile can number; the rest skipped"),
        }
    }

    fn wmf_record(&mut self, fnc: u16, r: &[u8], objs: &mut WmfTable) {
        let p = 6; // parameters start after size(4) and function(2)
        let w = |i: usize| i16_at(r, p + i * 2) as f64;
        match fnc {
            0x0103 => self.dc.map_mode = u16_at(r, p) as u32,
            0x020B => self.dc.window_org = (w(1), w(0)),
            0x020C => self.dc.window_ext = (w(1), w(0)),
            0x020D => self.dc.viewport_org = (w(1), w(0)),
            0x020E => self.dc.viewport_ext = (w(1), w(0)),
            0x0102 => self.dc.bk_mode = u16_at(r, p) as u32,
            0x0106 => self.dc.polyfill_even_odd = u16_at(r, p) != 2,
            0x0209 => self.dc.text_color = colorref(u32_at(r, p)),
            0x0201 => self.dc.bk_color = colorref(u32_at(r, p)),
            0x012E => self.dc.text_align = u16_at(r, p) as u32,
            0x001E => {
                if self.saved.len() < 256 {
                    self.saved.push(self.dc.clone());
                }
            }
            0x0127 => {
                if let Some(dc) = self.saved.pop() {
                    self.dc = dc;
                }
            }
            0x012D => self.select_object(u16_at(r, p) as u32),
            0x01F0 => {
                let i = u16_at(r, p) as usize;
                objs.release(i);
                self.objects.remove(&(i as u32));
            }
            0x02FA => {
                // CREATEPENINDIRECT: style, width (x, y), colour.
                let style = u16_at(r, p) as u32;
                // The style's end cap and join bits hold as in an EMF pen;
                // every line came back with round ends and corners.
                let (cap, join) = pen_ends(style);
                let pen = Pen {
                    null: style & 0xf == 5,
                    style,
                    width: w(1),
                    color: colorref(u32_at(r, p + 6)),
                    cap,
                    join,
                    ..Pen::default()
                };
                self.wmf_add_object(objs, Obj::Pen(pen));
            }
            0x02FC => {
                // CREATEBRUSHINDIRECT: style, colour, hatch.
                let style = u16_at(r, p);
                let color = colorref(u32_at(r, p + 2));
                let fill = if style == 1 {
                    Fill::None
                } else {
                    Fill::Solid(color)
                };
                self.wmf_add_object(objs, Obj::Brush(Brush { fill }));
            }
            0x02FB => {
                // CREATEFONTINDIRECT: LOGFONT with 8-bit face name.
                let charset = u8_at(r, p + 13);
                let face: String = r
                    .get(p + 18..)
                    .map(|s| {
                        let raw: Vec<u8> = s
                            .iter()
                            .copied()
                            .take(32)
                            .take_while(|b| *b != 0)
                            .collect();
                        decode_gdi_bytes(&raw, charset)
                    })
                    .unwrap_or_default();
                let font = Font {
                    height: w(0),
                    escapement: w(2),
                    bold: w(4) >= 600.0,
                    italic: u8_at(r, p + 10) != 0,
                    underline: u8_at(r, p + 11) != 0,
                    strikeout: u8_at(r, p + 12) != 0,
                    charset,
                    face: if face.is_empty() {
                        "Arial".into()
                    } else {
                        face
                    },
                };
                self.wmf_add_object(objs, Obj::Font(font));
            }
            0x06FF | 0x0142 | 0x01F9 | 0x00F7 | 0x0037 | 0x0234 | 0x0139 => {
                // Region, DIB brush, palette and other objects: keep the
                // handle numbering in step.
                self.wmf_add_object(objs, Obj::Other);
            }
            0x0214 => self.move_to(w(1), w(0)),
            0x0213 => self.line_to(w(1), w(0)),
            0x0324 | 0x0325 => {
                let n = (u16_at(r, p) as usize).min(r.len().saturating_sub(p + 2) / 4);
                let pts: Vec<(f64, f64)> = (0..n)
                    .filter(|i| p + 2 + i * 4 + 4 <= r.len())
                    .map(|i| {
                        (
                            i16_at(r, p + 2 + i * 4) as f64,
                            i16_at(r, p + 4 + i * 4) as f64,
                        )
                    })
                    .collect();
                self.points += pts.len();
                if fnc == 0x0324 {
                    self.polygon(&pts);
                } else {
                    self.polyline(&pts, false);
                }
            }
            0x0538 => {
                let npolys = (u16_at(r, p) as usize).min(r.len().saturating_sub(p + 2) / 2);
                let counts: Vec<usize> = (0..npolys)
                    .map(|i| u16_at(r, p + 2 + i * 2) as usize)
                    .collect();
                let mut o = p + 2 + npolys * 2;
                let mut polys = Vec::new();
                for c in counts {
                    let c = c.min(r.len().saturating_sub(o) / 4);
                    let pts: Vec<(f64, f64)> = (0..c)
                        .filter(|i| o + i * 4 + 4 <= r.len())
                        .map(|i| (i16_at(r, o + i * 4) as f64, i16_at(r, o + 2 + i * 4) as f64))
                        .collect();
                    o += c * 4;
                    self.points += pts.len();
                    polys.push(pts);
                }
                self.polypolygon(&polys);
            }
            0x041B => self.rectangle(w(3), w(2), w(1), w(0), 0.0),
            0x061C => {
                let radius = (w(0).min(w(1)) / 2.0).abs() * self.scale();
                self.rectangle(w(5), w(4), w(3), w(2), radius);
            }
            0x0418 => self.ellipse(w(3), w(2), w(1), w(0)),
            0x0817 | 0x0830 | 0x081A => {
                // ARC / CHORD / PIE: yEndArc xEndArc yStartArc xStartArc bottom right top left.
                let kind = match fnc {
                    0x0830 => 1,
                    0x081A => 2,
                    _ => 0,
                };
                self.arc(w(7), w(6), w(5), w(4), (w(3), w(2)), (w(1), w(0)), kind);
            }
            0x0521 => {
                // TEXTOUT: count, string, y, x.
                let n = u16_at(r, p) as usize;
                let charset = self.dc.font.charset;
                let text: String = r
                    .get(p + 2..p + 2 + n)
                    .map(|s| decode_gdi_bytes(s, charset))
                    .unwrap_or_default();
                let o = p + 2 + n.div_ceil(2) * 2;
                let (y, x) = (i16_at(r, o) as f64, i16_at(r, o + 2) as f64);
                let (x, y) = self.text_start(x, y, &[]);
                self.text(x, y, text);
            }
            0x0A32 => {
                // EXTTEXTOUT: y, x, count, options, [rect], string.
                let (y, x) = (w(0), w(1));
                let n = u16_at(r, p + 4) as usize;
                let opts = u16_at(r, p + 6);
                let mut o = p + 8;
                if opts & 0x6 != 0 {
                    o += 8;
                }
                if opts & 0x0010 != 0 {
                    let gids: Vec<u16> = (0..n)
                        .filter_map(|i| {
                            let at = o.checked_add(i.checked_mul(2)?)?;
                            (at + 2 <= r.len()).then(|| u16_at(r, at))
                        })
                        .collect();
                    let dx_at = o.saturating_add(n.saturating_mul(2));
                    let adv: Vec<f64> = (0..n)
                        .filter_map(|i| {
                            let at = dx_at.checked_add(i.checked_mul(2)?)?;
                            (at + 2 <= r.len()).then(|| i16_at(r, at) as f64)
                        })
                        .collect();
                    let (x, y) = self.text_start(x, y, &adv);
                    self.glyph_run(x, y, &gids, &adv);
                } else {
                    let charset = self.dc.font.charset;
                    let chars = r
                        .get(o..o + n)
                        .map(|s| gdi_byte_chars(s, charset))
                        .unwrap_or_default();
                    // The advances follow the string, padded to a word.
                    let dx_at = o + n.div_ceil(2) * 2;
                    let dx: Vec<f64> = (0..chars.len())
                        .map(|i| dx_at + i * 2)
                        .take_while(|at| at + 2 <= r.len())
                        .map(|at| i16_at(r, at) as f64)
                        .collect();
                    let (x, y) = self.text_start(x, y, &dx);
                    self.spaced_text(x, y, chars, &dx);
                }
            }
            0x0F43 | 0x0B41 | 0x0940 => {
                // STRETCHDIB: rop(4) usage(2) srcH srcW srcY srcX dstH dstW dstY dstX, DIB.
                // DIBSTRETCHBLT: rop(4) srcH srcW srcY srcX dstH dstW dstY dstX, DIB.
                // DIBBITBLT: rop(4) srcY srcX h w dstY dstX, DIB.
                let (o, nparams) = match fnc {
                    0x0F43 => (p + 6, 8),
                    0x0B41 => (p + 4, 8),
                    _ => (p + 4, 6),
                };
                let v = |i: usize| i16_at(r, o + i * 2) as f64;
                let (dst_h, dst_w, dst_y, dst_x) = if nparams == 8 {
                    (v(4), v(5), v(6), v(7))
                } else {
                    (v(2), v(3), v(4), v(5))
                };
                let dib_off = o + nparams * 2;
                if let Some(dib) = r.get(dib_off..) {
                    let hdr = u32_at(dib, 0) as usize;
                    if hdr >= 40 && hdr < dib.len() {
                        let bpp = u16_at(dib, 14) as usize;
                        let clr_used = u32_at(dib, 32) as usize;
                        let pal = if bpp <= 8 {
                            (if clr_used > 0 { clr_used } else { 1 << bpp }) * 4
                        } else if u32_at(dib, 16) == 3 {
                            12
                        } else {
                            0
                        };
                        let bits_off = (hdr + pal).min(dib.len());
                        let (bmi, bits) = dib.split_at(bits_off);
                        self.dib(bmi, bits, dst_x, dst_y, dst_w, dst_h);
                    }
                }
            }
            0x0626 | 0x0104 | 0x0107 | 0x0416 | 0x0105 | 0x0108 | 0x0109 | 0x0149 | 0x0415
            | 0x0410 | 0x0419 | 0x0412 | 0x0033 | 0x0034 | 0x0035 | 0x0036 | 0x0052 | 0x0055
            | 0x0053 | 0x0054 | 0x0100 | 0x0101 | 0x0220 | 0x0231 | 0x02FF | 0x0B23 | 0x0D33
            | 0x0922 | 0x012A | 0x012B | 0x012C | 0x0126 | 0x0129 | 0x01E0 | 0x01B0 | 0x0211
            | 0x0210 | 0x020A | 0x0203 | 0x0204 | 0x0206 | 0x0207 | 0x0208 => {}
            other => self.warn(format!("WMF record 0x{other:04x} skipped")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(v: &mut Vec<u8>, x: i32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn le16(v: &mut Vec<u8>, x: i16) {
        v.extend_from_slice(&x.to_le_bytes());
    }

    fn rec(ty: u32, body: &[i32]) -> Vec<u8> {
        let mut r = Vec::new();
        le32(&mut r, ty as i32);
        le32(&mut r, (8 + body.len() * 4) as i32);
        for b in body {
            le32(&mut r, *b);
        }
        r
    }

    /// An EMF of 100 x 50 mm whose device space is 1000 x 500 px.
    fn emf_file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut h = Vec::new();
        le32(&mut h, 1);
        le32(&mut h, 108);
        for v in [0, 0, 999, 499] {
            le32(&mut h, v);
        }
        for v in [0, 0, 10_000, 5_000] {
            le32(&mut h, v);
        }
        h.extend_from_slice(b" EMF");
        le32(&mut h, 0x10000);
        le32(&mut h, 0); // bytes, patched below
        le32(&mut h, records.len() as i32 + 2);
        le16(&mut h, 16);
        le16(&mut h, 0);
        le32(&mut h, 0);
        le32(&mut h, 0);
        le32(&mut h, 0);
        le32(&mut h, 1000);
        le32(&mut h, 500);
        le32(&mut h, 100);
        le32(&mut h, 50);
        while h.len() < 108 {
            h.push(0);
        }
        let mut f = h;
        for r in records {
            f.extend_from_slice(r);
        }
        f.extend_from_slice(&rec(14, &[0, 0, 0]));
        let n = f.len() as i32;
        f[48..52].copy_from_slice(&n.to_le_bytes());
        f
    }

    #[test]
    fn emf_rectangle_polygon_text_and_bitmap() {
        let mut ids = IdSource::default();
        // Pen 1: solid, 20 px wide, red. Brush 2: solid blue.
        let pen = rec(38, &[1, 0, 20, 0, 0x0000ff]);
        let brush = rec(39, &[2, 0, 0xff0000, 0]);
        let sel_pen = rec(37, &[1]);
        let sel_brush = rec(37, &[2]);
        // Rectangle from (100, 100) to (300, 200) px.
        let rect = rec(43, &[100, 100, 300, 200]);
        // 16-bit triangle.
        let mut tri = Vec::new();
        le32(&mut tri, 86);
        le32(&mut tri, 8 + 16 + 4 + 12);
        for v in [0, 0, 0, 0] {
            le32(&mut tri, v);
        }
        le32(&mut tri, 3);
        for (x, y) in [(500i16, 400i16), (600, 400), (550, 300)] {
            le16(&mut tri, x);
            le16(&mut tri, y);
        }
        // Font 3: 40 px, bold; select; text colour; text at (50, 450).
        let mut font = Vec::new();
        le32(&mut font, 82);
        le32(&mut font, 8 + 4 + 92);
        le32(&mut font, 3);
        le32(&mut font, -40);
        le32(&mut font, 0);
        le32(&mut font, 0);
        le32(&mut font, 0);
        le32(&mut font, 700);
        font.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        for ch in "Arial".encode_utf16() {
            le16(&mut font, ch as i16);
        }
        while font.len() < 8 + 4 + 92 {
            font.push(0);
        }
        let sel_font = rec(37, &[3]);
        let text_color = rec(24, &[0x00ff00]);
        let mut text = Vec::new();
        le32(&mut text, 84);
        let s: Vec<u16> = "Hi".encode_utf16().collect();
        let size = 8 + 16 + 4 + 8 + 8 + 4 + 4 + 4 + 16 + 4 + s.len() * 2;
        le32(&mut text, size as i32);
        for v in [0, 0, 0, 0] {
            le32(&mut text, v);
        }
        le32(&mut text, 1);
        le32(&mut text, 0);
        le32(&mut text, 0);
        le32(&mut text, 50);
        le32(&mut text, 450);
        le32(&mut text, s.len() as i32);
        le32(&mut text, 76);
        le32(&mut text, 0);
        for v in [0, 0, 0, 0] {
            le32(&mut text, v);
        }
        le32(&mut text, 0);
        for ch in &s {
            le16(&mut text, *ch as i16);
        }
        // 2 x 2 24-bit DIB at (800, 50), 100 x 100 px.
        let mut dib = Vec::new();
        le32(&mut dib, 81);
        let bmi_len = 40;
        let bits_len = 16; // two rows of 8 bytes (6 used + 2 pad)
        le32(&mut dib, 80 + bmi_len + bits_len);
        for v in [0, 0, 0, 0] {
            le32(&mut dib, v);
        }
        for v in [800, 50, 0, 0, 2, 2] {
            le32(&mut dib, v);
        }
        le32(&mut dib, 80);
        le32(&mut dib, bmi_len);
        le32(&mut dib, 80 + bmi_len);
        le32(&mut dib, bits_len);
        le32(&mut dib, 0);
        le32(&mut dib, 0x00CC0020);
        le32(&mut dib, 100);
        le32(&mut dib, 100);
        assert_eq!(dib.len(), 80);
        le32(&mut dib, 40);
        le32(&mut dib, 2);
        le32(&mut dib, 2);
        le16(&mut dib, 1);
        le16(&mut dib, 24);
        for v in [0, 16, 0, 0, 0, 0] {
            le32(&mut dib, v);
        }
        // Bottom row first: blue, green; top row: red, white (BGR order).
        dib.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        dib.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let file = emf_file(&[
            pen, brush, sel_pen, sel_brush, rect, tri, font, sel_font, text_color, text, dib,
        ]);
        assert!(is_emf(&file));
        let imp = parse(&file, &mut ids).expect("parse");
        assert!((imp.size.width - 100.0).abs() < 1e-6 && (imp.size.height - 50.0).abs() < 1e-6);
        assert_eq!(imp.shapes.len(), 4, "{:?}", imp.warnings);
        // Rectangle: 10 x 10 mm from x 10, top at 40 mm (y up).
        let r = &imp.shapes[0];
        let b = r.bounds();
        assert!(
            (b.x0 - 10.0).abs() < 1e-6 && (b.x1 - 30.0).abs() < 1e-6,
            "{b:?}"
        );
        assert!(
            (b.y0 - 30.0).abs() < 1e-6 && (b.y1 - 40.0).abs() < 1e-6,
            "{b:?}"
        );
        assert_eq!(r.fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        let st = r.stroke.as_ref().expect("stroke");
        assert_eq!(st.color, Color::rgb8(255, 0, 0));
        assert!((st.width - 2.0).abs() < 1e-6, "{}", st.width);
        // Triangle.
        let t = &imp.shapes[1];
        assert!(matches!(t.kind, ShapeKind::Path { closed: true, .. }));
        let tb = t.bounds();
        assert!(
            (tb.x0 - 50.0).abs() < 1e-6 && (tb.y1 - 20.0).abs() < 1e-6,
            "{tb:?}"
        );
        // Text: 40 px = 4 mm em, bold, green, baseline 0.8 em below the top.
        let x = &imp.shapes[2];
        match &x.kind {
            ShapeKind::Text { spans, .. } => {
                assert_eq!(spans[0].text, "Hi");
                assert!(spans[0].bold);
                assert!((spans[0].size_pt - 4.0 / PT_MM).abs() < 1e-6);
            }
            k => panic!("{k:?}"),
        }
        assert_eq!(x.fill, Fill::Solid(Color::rgb8(0, 255, 0)));
        let o = x.transform * Point::ZERO;
        assert!(
            (o.x - 5.0).abs() < 1e-6 && (o.y - (50.0 - 45.0 - 3.2)).abs() < 1e-6,
            "{o:?}"
        );
        // Bitmap: 10 x 10 mm at x 80, top 45 mm; pixels decoded in order.
        let bm = &imp.shapes[3];
        match &bm.kind {
            ShapeKind::Bitmap {
                width_px,
                height_px,
                png,
                ..
            } => {
                assert_eq!((*width_px, *height_px), (2, 2));
                let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
                let px = pm.pixels();
                assert_eq!((px[0].red(), px[0].green(), px[0].blue()), (255, 0, 0));
                assert_eq!((px[1].red(), px[1].green(), px[1].blue()), (255, 255, 255));
                assert_eq!((px[2].red(), px[2].green(), px[2].blue()), (0, 0, 255));
                assert_eq!((px[3].red(), px[3].green(), px[3].blue()), (0, 255, 0));
            }
            k => panic!("{k:?}"),
        }
        let bb = bm.bounds();
        assert!(
            (bb.x0 - 80.0).abs() < 1e-6 && (bb.y1 - 45.0).abs() < 1e-6,
            "{bb:?}"
        );
    }

    #[test]
    fn emf_path_with_clip_becomes_a_clip_frame() {
        let mut ids = IdSource::default();
        let brush = rec(39, &[1, 0, 0x0000ff, 0]);
        let sel = rec(37, &[1]);
        let null_pen = rec(37, &[0x8000_0008u32 as i32]);
        // Clip path: rectangle (0,0)-(500,500) via BEGINPATH .. SELECTCLIPPATH.
        let begin = rec(59, &[]);
        let r1 = rec(43, &[0, 0, 500, 500]);
        let end = rec(60, &[]);
        let clip = rec(67, &[5]);
        // A rectangle crossing the clip edge.
        let r2 = rec(43, &[250, 250, 750, 400]);
        let file = emf_file(&[brush, sel, null_pen, begin, r1, end, clip, r2]);
        let imp = parse(&file, &mut ids).expect("parse");
        assert_eq!(imp.shapes.len(), 1);
        match &imp.shapes[0].kind {
            ShapeKind::ClipFrame { frame, contents } => {
                let fb = frame.bounds();
                assert!((fb.width() - 50.0).abs() < 1e-6 && (fb.height() - 50.0).abs() < 1e-6);
                assert_eq!(contents.len(), 1);
                assert_eq!(contents[0].fill, Fill::Solid(Color::rgb8(255, 0, 0)));
            }
            k => panic!("{k:?}"),
        }
    }

    fn wmf_rec(func: u16, params: &[i16]) -> Vec<u8> {
        let mut r = Vec::new();
        le32(&mut r, 3 + params.len() as i32);
        le16(&mut r, func as i16);
        for p in params {
            le16(&mut r, *p);
        }
        r
    }

    #[test]
    fn placeable_wmf_rectangle_and_text() {
        let mut ids = IdSource::default();
        let mut f = Vec::new();
        // Placeable header: 0..1440 x 0..720 at 1440 units per inch (1 x 0.5 inch).
        le32(&mut f, 0x9AC6_CDD7u32 as i32);
        le16(&mut f, 0);
        for v in [0i16, 0, 1440, 720] {
            le16(&mut f, v);
        }
        le16(&mut f, 1440);
        le32(&mut f, 0);
        le16(&mut f, 0);
        // Standard header: type 1, size 9 words, version 0x300, size, objects, max record, members.
        le16(&mut f, 1);
        le16(&mut f, 9);
        le16(&mut f, 0x300);
        le32(&mut f, 0);
        le16(&mut f, 2);
        le32(&mut f, 0);
        le16(&mut f, 0);
        // Brush (object 0): solid green. Pen (object 1): null.
        f.extend_from_slice(&wmf_rec(0x02FC, &[0, (0x8000u16 as i16), 0, 0]));
        f.extend_from_slice(&wmf_rec(0x02FA, &[5, 0, 0, 0, 0]));
        f.extend_from_slice(&wmf_rec(0x012D, &[0]));
        f.extend_from_slice(&wmf_rec(0x012D, &[1]));
        // Rectangle: bottom, right, top, left = 360, 720, 0, 0 (half inch square).
        f.extend_from_slice(&wmf_rec(0x041B, &[360, 720, 0, 0]));
        // Text "ok" at y 500, x 100.
        let mut t = wmf_rec(0x0521, &[2]);
        t.extend_from_slice(b"ok");
        le16(&mut t, 500);
        le16(&mut t, 100);
        let words = (t.len() / 2) as i32;
        t[0..4].copy_from_slice(&words.to_le_bytes());
        f.extend_from_slice(&t);
        f.extend_from_slice(&wmf_rec(0, &[]));
        assert!(is_wmf(&f));
        let imp = parse(&f, &mut ids).expect("parse");
        assert!((imp.size.width - 25.4).abs() < 1e-6 && (imp.size.height - 12.7).abs() < 1e-6);
        assert_eq!(imp.shapes.len(), 2, "{:?}", imp.warnings);
        let b = imp.shapes[0].bounds();
        assert!(
            (b.width() - 12.7).abs() < 1e-6 && (b.height() - 6.35).abs() < 1e-6,
            "{b:?}"
        );
        assert!((b.y1 - 12.7).abs() < 1e-6, "{b:?}");
        assert_eq!(imp.shapes[0].fill, Fill::Solid(Color::rgb8(0, 128, 0)));
        assert!(imp.shapes[0].stroke.is_none());
        match &imp.shapes[1].kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].text, "ok"),
            k => panic!("{k:?}"),
        }
    }

    /// A placeable metafile in MM_ANISOTROPIC whose window (100 x 50
    /// units from 10, 10) is not its frame (1 x 0.5 inch) is drawn over
    /// the whole frame, as Windows plays it (#3246).
    #[test]
    fn a_placeable_anisotropic_wmf_maps_its_window_onto_its_frame() {
        let mut ids = IdSource::default();
        let mut f = Vec::new();
        le32(&mut f, 0x9AC6_CDD7u32 as i32);
        le16(&mut f, 0);
        for v in [0i16, 0, 1440, 720] {
            le16(&mut f, v);
        }
        le16(&mut f, 1440);
        le32(&mut f, 0);
        le16(&mut f, 0);
        le16(&mut f, 1);
        le16(&mut f, 9);
        le16(&mut f, 0x300);
        le32(&mut f, 0);
        le16(&mut f, 2);
        le32(&mut f, 0);
        le16(&mut f, 0);
        f.extend_from_slice(&wmf_rec(0x0103, &[8]));
        f.extend_from_slice(&wmf_rec(0x020B, &[10, 10]));
        f.extend_from_slice(&wmf_rec(0x020C, &[50, 100]));
        f.extend_from_slice(&wmf_rec(0x02FC, &[0, (0x8000u16 as i16), 0, 0]));
        f.extend_from_slice(&wmf_rec(0x012D, &[0]));
        // The whole window: bottom, right, top, left.
        f.extend_from_slice(&wmf_rec(0x041B, &[60, 110, 10, 10]));
        f.extend_from_slice(&wmf_rec(0, &[]));
        let imp = parse(&f, &mut ids).expect("parse");
        assert_eq!(imp.shapes.len(), 1, "{:?}", imp.warnings);
        let b = imp.shapes[0].bounds();
        assert!(
            b.x0.abs() < 1e-6
                && b.y0.abs() < 1e-6
                && (b.x1 - 25.4).abs() < 1e-6
                && (b.y1 - 12.7).abs() < 1e-6,
            "{b:?}"
        );
    }

    /// The picture an embedded object keeps (#1131): no placeable
    /// header, MM_ANISOTROPIC with a window of 1500 by 1092 units at
    /// origin (100, 50) and no viewport.
    #[test]
    fn a_wmf_without_a_viewport_is_drawn_the_size_of_its_window() {
        let mut ids = IdSource::default();
        let mut f = Vec::new();
        le16(&mut f, 1);
        le16(&mut f, 9);
        le16(&mut f, 0x300);
        le32(&mut f, 0);
        le16(&mut f, 1);
        le32(&mut f, 0);
        le16(&mut f, 0);
        f.extend_from_slice(&wmf_rec(0x0103, &[8]));
        f.extend_from_slice(&wmf_rec(0x020B, &[50, 100]));
        f.extend_from_slice(&wmf_rec(0x020C, &[1092, 1500]));
        f.extend_from_slice(&wmf_rec(0x02FC, &[0, 0, 0, 0]));
        f.extend_from_slice(&wmf_rec(0x012D, &[0]));
        // The left half of the window, its top 546 units.
        f.extend_from_slice(&wmf_rec(0x041B, &[50 + 546, 100 + 750, 50, 100]));
        f.extend_from_slice(&wmf_rec(0, &[]));
        let imp = parse(&f, &mut ids).expect("parse");
        let k = 25.4 / 96.0;
        let (w, h) = (1500.0 * k, 1092.0 * k);
        assert!((imp.size.width - w).abs() < 1e-6 && (imp.size.height - h).abs() < 1e-6);
        assert_eq!(imp.shapes.len(), 1, "{:?}", imp.warnings);
        let b = imp.shapes[0].bounds();
        for (got, want) in [(b.x0, 0.0), (b.x1, w / 2.0), (b.y0, h / 2.0), (b.y1, h)] {
            assert!((got - want).abs() < 1e-6, "{b:?}");
        }
    }

    #[test]
    fn garbage_is_rejected_and_truncation_does_not_panic() {
        let mut ids = IdSource::default();
        assert!(parse(b"not a metafile at all", &mut ids).is_err());
        let file = emf_file(&[rec(43, &[0, 0, 10, 10])]);
        for cut in (0..file.len()).step_by(7) {
            let _ = parse(&file[..cut], &mut ids);
        }
    }

    /// A header whose bounds and frame span the whole i32 range (a
    /// damaged file) opens: their width and height overflowed in i32
    /// and the reader panicked, which took the program down. The record
    /// after it, claiming a thousand million points, is bounded by its
    /// size as before.
    #[test]
    fn extreme_header_bounds_do_not_overflow() {
        let mut file = emf_file(&[
            rec(2, &[0, 0, 1, 1, 1_000_000_000, 0, 0, 0, 0]),
            rec(43, &[0, 0, 10, 10]),
        ]);
        for (at, v) in [i32::MIN, i32::MIN, i32::MAX, i32::MAX]
            .iter()
            .chain([i32::MIN, i32::MIN, i32::MAX, i32::MAX].iter())
            .enumerate()
        {
            file[8 + at * 4..12 + at * 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut ids = IdSource::default();
        let imp = parse(&file, &mut ids).expect("a header of extremes still opens");
        assert!(imp.size.width.is_finite() && imp.size.height.is_finite());
        assert!(imp.size.width > 0.0 && imp.size.height > 0.0);
        // The frame of such a file is a quarter of a kilometre wide.
        assert!(
            (imp.size.width - 42_949_672.95).abs() < 0.01,
            "{:?}",
            imp.size
        );
    }

    /// #3104: AutoCAD's copy is a metafile of straight lines drawn with a
    /// clip rectangle set. A level or plumb line has bounds of no area,
    /// and the clip test took that as "outside the clip", so every line
    /// was dropped, the metafile read as empty and the paste fell back
    /// to the settings text copied beside it.
    #[test]
    fn level_and_plumb_lines_inside_a_clip_are_kept() {
        let mut ids = IdSource::default();
        let poly16 = |pts: &[(i16, i16)]| {
            let mut r = Vec::new();
            le32(&mut r, 87);
            le32(&mut r, (8 + 16 + 4 + pts.len() * 4) as i32);
            for v in [0, 0, 0, 0] {
                le32(&mut r, v);
            }
            le32(&mut r, pts.len() as i32);
            for (x, y) in pts {
                le16(&mut r, *x);
                le16(&mut r, *y);
            }
            r
        };
        let f = emf_file(&[
            // MM_ANISOTROPIC, window flipped as a CAD drawing's y axis.
            rec(17, &[8]),
            rec(9, &[10_000, -5_000]),
            rec(10, &[0, 5_000]),
            rec(11, &[1000, 500]),
            rec(12, &[0, 0]),
            // Clip to the whole drawing.
            rec(30, &[0, 0, 10_000, 5_000]),
            // Geometric pen of no width, black.
            rec(95, &[1, 0, 0, 0, 0, 0x10000, 0, 0, 0, 0]),
            rec(37, &[1]),
            rec(37, &[0x8000_0005u32 as i32]),
            // A rectangle drawn as four lines, and one diagonal.
            poly16(&[(1000, 1000), (9000, 1000)]),
            poly16(&[(9000, 1000), (9000, 4000)]),
            poly16(&[(9000, 4000), (1000, 4000)]),
            poly16(&[(1000, 4000), (1000, 1000)]),
            poly16(&[(1000, 1000), (9000, 4000)]),
        ]);
        let imp = parse(&f, &mut ids).unwrap();
        assert_eq!(imp.shapes.len(), 5, "{:?}", imp.warnings);
        for s in &imp.shapes {
            assert!(s.stroke.is_some(), "each line is stroked");
        }
    }

    /// A damaged file of short records that each claim millions of
    /// points opens at once: a record gives no more points than it holds.
    /// Each of these records was walked two million points long.
    #[test]
    fn huge_point_counts_in_short_records_open_at_once() {
        let mut records = vec![rec(3, &[0, 0, 0, 0, -1]); 20_000];
        records.extend(vec![rec(8, &[0, 0, 0, 0, -1, -1]); 20_000]);
        records.extend(vec![rec(87, &[0, 0, 0, 0, -1]); 20_000]);
        let file = emf_file(&records);
        let t = std::time::Instant::now();
        let imp = parse(&file, &mut IdSource::default()).expect("parse");
        assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
        assert!(imp.shapes.is_empty());
        // A record that holds its points still gives all of them.
        let tri = rec(3, &[0, 0, 0, 0, 3, 100, 100, 300, 100, 200, 300]);
        let imp = parse(&emf_file(&[tri]), &mut IdSource::default()).expect("parse");
        assert_eq!(imp.shapes.len(), 1);
        let b = imp.shapes[0].bounds();
        assert!((b.width() - 20.0).abs() < 1e-6, "{b:?}");
    }

    /// A placeable WMF of one by half an inch holding `records`.
    fn wmf_file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut f = Vec::new();
        le32(&mut f, 0x9AC6_CDD7u32 as i32);
        le16(&mut f, 0);
        for v in [0i16, 0, 1440, 720] {
            le16(&mut f, v);
        }
        le16(&mut f, 1440);
        le32(&mut f, 0);
        le16(&mut f, 0);
        for v in [1i16, 9, 0x300, 0, 0, 2, 0, 0, 0] {
            le16(&mut f, v);
        }
        for r in records {
            f.extend_from_slice(r);
        }
        f.extend_from_slice(&wmf_rec(0, &[]));
        f
    }

    /// An equation editor writes each font's characters of a line in one
    /// run, spaced by its own advances so the other fonts' characters fit
    /// in the gaps: "a" and "b" of a squared sum in one italic run, "+" in
    /// another. Placed with the font's own advances "ab" ran together and
    /// the "+" landed on them. A run of ordinary advances stays whole.
    #[test]
    fn a_run_spaced_by_its_own_advances_keeps_each_character_in_its_place() {
        // LOGFONT: height -240 (a sixth of an inch), weight 400, face.
        let mut font = wmf_rec(0x02FB, &[-240, 0, 0, 0, 400, 0, 0, 0, 0]);
        font.extend_from_slice(b"Times New Roman\0");
        let words = (font.len() / 2) as i32;
        font[0..4].copy_from_slice(&words.to_le_bytes());
        let run = |y: i16, x: i16, text: &[u8], dx: &[i16]| {
            let mut t = wmf_rec(0x0A32, &[y, x, text.len() as i16, 0]);
            t.extend_from_slice(text);
            if text.len() % 2 == 1 {
                t.push(0);
            }
            for d in dx {
                le16(&mut t, *d);
            }
            let words = (t.len() / 2) as i32;
            t[0..4].copy_from_slice(&words.to_le_bytes());
            t
        };
        let f = wmf_file(&[
            font,
            wmf_rec(0x012D, &[0]),
            wmf_rec(0x012E, &[24]),
            run(500, 100, b"ab", &[600, 120]),
            run(500, 300, b"+", &[150]),
            run(300, 100, b"ok", &[120, 120]),
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&f, &mut ids).expect("parse");
        let mm = |v: f64| v * 25.4 / 1440.0;
        let texts: Vec<(String, f64)> = imp
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some((spans[0].text.clone(), s.transform.translation().x))
                }
                _ => None,
            })
            .collect();
        let at = |t: &str| {
            texts
                .iter()
                .find(|(s, _)| s == t)
                .map(|(_, x)| *x)
                .unwrap_or_else(|| panic!("no {t:?} in {texts:?}"))
        };
        assert_eq!(texts.len(), 4, "{texts:?}");
        assert!((at("a") - mm(100.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("b") - mm(700.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("+") - mm(300.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("ok") - mm(100.0)).abs() < 1e-6, "{texts:?}");
    }

    /// Text set to start at the current position (TA_UPDATECP): an
    /// equation editor moves there before each piece and leaves the
    /// record's own x, y at 0, and a piece with no move before it
    /// follows the one before. Read from x, y, all of an equation's
    /// letters fell on one spot (#5941).
    #[test]
    fn text_at_the_current_position_follows_the_moves() {
        let mut font = wmf_rec(0x02FB, &[-240, 0, 0, 0, 400, 0, 0, 0, 0]);
        font.extend_from_slice(b"Times New Roman\0");
        let words = (font.len() / 2) as i32;
        font[0..4].copy_from_slice(&words.to_le_bytes());
        let run = |text: &[u8], dx: &[i16]| {
            let mut t = wmf_rec(0x0A32, &[0, 0, text.len() as i16, 0]);
            t.extend_from_slice(text);
            if text.len() % 2 == 1 {
                t.push(0);
            }
            for d in dx {
                le16(&mut t, *d);
            }
            let words = (t.len() / 2) as i32;
            t[0..4].copy_from_slice(&words.to_le_bytes());
            t
        };
        let f = wmf_file(&[
            font,
            wmf_rec(0x012D, &[0]),
            wmf_rec(0x012E, &[25]),
            wmf_rec(0x0214, &[500, 100]),
            run(b"ab", &[120, 120]),
            run(b"c", &[120]),
            wmf_rec(0x0214, &[300, 900]),
            run(b"d", &[120]),
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&f, &mut ids).expect("parse");
        let mm = |v: f64| v * 25.4 / 1440.0;
        let texts: Vec<(String, Point)> = imp
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    let t = s.transform.translation();
                    Some((spans[0].text.clone(), Point::new(t.x, t.y)))
                }
                _ => None,
            })
            .collect();
        let at = |t: &str| {
            texts
                .iter()
                .find(|(s, _)| s == t)
                .map(|(_, p)| *p)
                .unwrap_or_else(|| panic!("no {t:?} in {texts:?}"))
        };
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert!((at("ab").x - mm(100.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("c").x - mm(340.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("d").x - mm(900.0)).abs() < 1e-6, "{texts:?}");
        assert!((at("ab").y - at("c").y).abs() < 1e-6, "{texts:?}");
        let apart = (at("ab").y - at("d").y).abs();
        assert!((apart - mm(200.0)).abs() < 1e-6, "{texts:?}");
    }

    /// Objects take the lowest free slot of the table, and a file of tens
    /// of thousands of them opens at once: looking for the free slot along
    /// the table took seconds per megabyte. Short records claiming the
    /// most points a WMF can number open at once too.
    #[test]
    fn a_metafile_of_many_objects_and_huge_counts_opens_at_once() {
        let brush = |lo: u16, hi: u16| wmf_rec(0x02FC, &[0, lo as i16, hi as i16, 0]);
        let mut records = vec![
            brush(0x00ff, 0), // 0: red
            brush(0xff00, 0), // 1: green
            wmf_rec(0x01F0, &[0]),
            brush(0, 0x00ff), // 0 again: blue
            wmf_rec(0x012D, &[0]),
            wmf_rec(0x041B, &[360, 720, 0, 0]),
        ];
        records.extend(vec![brush(0, 0); 70_000]);
        records.extend(vec![wmf_rec(0x0324, &[-1]); 20_000]);
        records.extend(vec![wmf_rec(0x0538, &[-1, -1, -1]); 20_000]);
        let file = wmf_file(&records);
        let t = std::time::Instant::now();
        let imp = parse(&file, &mut IdSource::default()).expect("parse");
        assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
        assert_eq!(imp.shapes.len(), 1, "{:?}", imp.warnings);
        assert_eq!(imp.shapes[0].fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        assert!(
            imp.warnings.iter().any(|w| w.contains("more objects")),
            "{:?}",
            imp.warnings
        );
    }
}

// ---------------------------------------------------------------- EMF export

/// Whether a text goes into a metafile as text records (a font and
/// EXTTEXTOUT): one line of artistic text in one look, filled with one
/// colour and not outlined, turned and scaled alike both ways at most.
/// A text records cannot show (a paragraph laid out in its frame, text
/// on a path, mirrored or slanted, outlined, unfilled or filled with a
/// gradient, characters of several looks, spaced, shifted, turned or in
/// capitals made up) goes in as the curves the drawing shows.
fn text_as_records(shape: &Shape, transform: Affine) -> bool {
    let ShapeKind::Text {
        spans,
        frame: None,
        on_path: None,
        para,
        ..
    } = &shape.kind
    else {
        return false;
    };
    let Some(first) = spans.first() else {
        return false;
    };
    let c = transform.as_coeffs();
    let det = c[0] * c[3] - c[1] * c[2];
    let (a, b) = (c[0].hypot(c[1]), c[2].hypot(c[3]));
    let upright = det > 0.0
        && (c[0] * c[2] + c[1] * c[3]).abs() <= 1e-6 * a * b
        && (a - b).abs() <= 1e-6 * a.max(b);
    upright
        && !para.vertical
        && matches!(shape.fill, Fill::Solid(_))
        && shape.stroke.as_ref().is_none_or(|st| st.width <= 0.0)
        && spans.iter().all(|s| {
            !s.text.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
                && !s.layout_only
                && s.fill.is_none()
                && s.outline.is_none()
                && s.background.is_none()
                && s.font_family == first.font_family
                && s.size_pt == first.size_pt
                && s.bold == first.bold
                && s.italic == first.italic
                && s.underline == first.underline
                && s.strikethrough == first.strikethrough
                && s.tracking_pct == 0.0
                && s.baseline_shift_pt == 0.0
                && s.offset_x_pct == 0.0
                && s.width_pct == 100.0
                && s.angle_deg == 0.0
                && !s.all_caps
                && !s.enclosed
        })
}

/// Whether a text can go out as text records under the clip frames
/// around it (`clip`, their common area on the page): with none, or when
/// its box lies wholly inside them, as a drawing whose page-sized clip
/// holds every text, nothing of it is cut away. A text that would be cut
/// goes in as the curves the clip leaves (#5930: every text inside a
/// clip frame went in as curves).
fn text_within(shape: &Shape, transform: Affine, clip: Option<&BezPath>) -> bool {
    use tracedraw_core::geometry::Shape as _;
    let Some(clip) = clip else {
        return true;
    };
    let b = shape.local_bounds();
    if !(b.width().is_finite() && b.height().is_finite()) {
        return false;
    }
    let boxed = transform * b.to_path(0.01);
    let area = boxed.area().abs();
    if area.is_nan() || area <= 0.0 {
        return false;
    }
    intersect_shapes(&boxed, clip, tracedraw_core::shaping::FillRule::EvenOdd)
        .is_some_and(|cut| (cut.area().abs() - area).abs() <= 1e-6 * area)
}

/// The font a text names in the file: its own family when installed,
/// else the installed one that draws it here, so that a program reading
/// the file shows the text in the font the export showed rather than its
/// own stand-in for one it lacks (#3818).
fn drawn_family(family: &str) -> String {
    tracedraw_text::fonts()
        .substitute(family)
        .unwrap_or_else(|| family.to_string())
}

/// Write one page as an enhanced metafile. One logical unit is 0.01 mm
/// (MM_TEXT on a 2540 dpi device), paths are written as GDI paths with
/// geometric pens and solid brushes, fountain fills as clipped bands,
/// text as EXTTEXTOUTW with a LOGFONT, bitmaps as 32-bit DIBs, and
/// clip frames as clip paths. Live effects are expanded first.
pub fn page_to_emf(doc: &tracedraw_core::Document, page_index: usize) -> Vec<u8> {
    let doc = &*crate::for_export(doc, Some(page_index));
    // Shadows, glows and blur as pictures (they were left out).
    let doc = &*crate::on_white::effects_as_pictures(doc);
    // The format holds no transparency: see-through objects as they
    // show on white (they went out solid).
    let doc = &*crate::on_white::opaque_on_white(doc);
    let Some(page) = doc.pages.get(page_index) else {
        return Vec::new();
    };
    let (w, h) = (page.size.width.max(0.01), page.size.height.max(0.01));
    let mut wr = EmfWriter {
        out: Vec::new(),
        records: 0,
        next_handle: 1,
        max_handle: 1,
        page_h: h,
        symbols: &doc.symbols,
        clip: None,
    };
    // Header, patched at the end.
    wr.out.resize(108, 0);
    wr.records = 1;
    wr.record(18, &[1]); // SETBKMODE TRANSPARENT
    wr.record(16, &[2]); // SETGRAPHICSMODE GM_ADVANCED
    for layer in &page.layers {
        if !layer.visible || !layer.printable {
            continue;
        }
        for s in &layer.shapes {
            wr.shape(s, Affine::IDENTITY);
        }
    }
    // EOF: nPalEntries, offPalEntries, nSizeLast.
    wr.record(14, &[0, 16, 20]);
    let n = wr.out.len() as i32;
    let wl = (w * 100.0).round() as i32;
    let hl = (h * 100.0).round() as i32;
    let mut hdr = Vec::new();
    push_i32(&mut hdr, 1);
    push_i32(&mut hdr, 108);
    for v in [0, 0, wl - 1, hl - 1] {
        push_i32(&mut hdr, v);
    }
    for v in [0, 0, wl, hl] {
        push_i32(&mut hdr, v);
    }
    hdr.extend_from_slice(b" EMF");
    push_i32(&mut hdr, 0x10000);
    push_i32(&mut hdr, n);
    push_i32(&mut hdr, wr.records as i32);
    hdr.extend_from_slice(&(wr.max_handle as u16 + 1).to_le_bytes());
    hdr.extend_from_slice(&0u16.to_le_bytes());
    push_i32(&mut hdr, 0); // nDescription
    push_i32(&mut hdr, 0); // offDescription
    push_i32(&mut hdr, 0); // nPalEntries
    push_i32(&mut hdr, wl); // device px
    push_i32(&mut hdr, hl);
    push_i32(&mut hdr, w.round().max(1.0) as i32); // device mm
    push_i32(&mut hdr, h.round().max(1.0) as i32);
    push_i32(&mut hdr, 0); // cbPixelFormat
    push_i32(&mut hdr, 0); // offPixelFormat
    push_i32(&mut hdr, 0); // bOpenGL
    push_i32(&mut hdr, (w * 1000.0).round() as i32); // micrometers
    push_i32(&mut hdr, (h * 1000.0).round() as i32);
    hdr.resize(108, 0);
    wr.out[..108].copy_from_slice(&hdr);
    wr.out
}

/// The path's points are numbers within reach of the shape operations.
fn measurable(path: &BezPath) -> bool {
    let b = path.bounding_box();
    [b.x0, b.y0, b.x1, b.y1]
        .iter()
        .all(|v| v.is_finite() && v.abs() < 1e7)
}

/// The area `a` and `b` share, both read with `rule`; `None` when either
/// holds points out of reach.
fn intersect_shapes(
    a: &BezPath,
    b: &BezPath,
    rule: tracedraw_core::shaping::FillRule,
) -> Option<BezPath> {
    if !measurable(a) || !measurable(b) {
        return None;
    }
    // `b` is a shape operation's result (or a frame's outline), its holes
    // turning the other way, so either rule reads it alike.
    Some(tracedraw_core::shaping::overlay_with(
        a,
        b,
        tracedraw_core::shaping::Op::Intersect,
        rule,
    ))
}

fn push_i32(v: &mut Vec<u8>, x: i32) {
    v.extend_from_slice(&x.to_le_bytes());
}

struct EmfWriter<'a> {
    out: Vec<u8>,
    records: usize,
    next_handle: u32,
    max_handle: u32,
    page_h: f64,
    symbols: &'a [tracedraw_core::document::Symbol],
    /// The area clip frames leave visible (page space), cut out of each
    /// path as its shape rather than set as a clip path: a program that
    /// reads a clip path as a region of device pixels drew every clipped
    /// curve as steps (#4309).
    clip: Option<BezPath>,
}

impl EmfWriter<'_> {
    fn record(&mut self, ty: u32, body: &[i32]) {
        push_i32(&mut self.out, ty as i32);
        push_i32(&mut self.out, (8 + body.len() * 4) as i32);
        for b in body {
            push_i32(&mut self.out, *b);
        }
        self.records += 1;
    }

    fn record_bytes(&mut self, ty: u32, body: &[u8]) {
        let pad = (4 - body.len() % 4) % 4;
        push_i32(&mut self.out, ty as i32);
        push_i32(&mut self.out, (8 + body.len() + pad) as i32);
        self.out.extend_from_slice(body);
        self.out.extend(std::iter::repeat_n(0u8, pad));
        self.records += 1;
    }

    fn lg(&self, p: Point) -> (i32, i32) {
        (
            (p.x * 100.0).round().clamp(-1e9, 1e9) as i32,
            ((self.page_h - p.y) * 100.0).round().clamp(-1e9, 1e9) as i32,
        )
    }

    fn handle(&mut self) -> u32 {
        let h = self.next_handle;
        self.next_handle += 1;
        self.max_handle = self.max_handle.max(h);
        h
    }

    fn colorref(c: Color) -> i32 {
        let [r, g, b] = c.to_rgb8();
        (r as i32) | ((g as i32) << 8) | ((b as i32) << 16)
    }

    /// A geometric pen for the stroke; `None` for no outline.
    fn pen(&mut self, stroke: Option<&Stroke>, scale: f64) -> Option<u32> {
        let s = stroke?;
        let h = self.handle();
        let w = if s.scale_with_object {
            s.width * scale
        } else {
            s.width
        };
        if w <= Stroke::HAIRLINE + 1e-9 {
            // Cosmetic one-pixel pen.
            self.record(38, &[h as i32, 0, 0, 0, Self::colorref(s.color)]);
            return Some(h);
        }
        let cap = match s.cap {
            LineCap::Round => 0x000,
            LineCap::Square => 0x100,
            LineCap::Butt => 0x200,
        };
        let join = match s.join {
            LineJoin::Round => 0x0000,
            LineJoin::Bevel => 0x1000,
            LineJoin::Miter => 0x2000,
        };
        if s.join == LineJoin::Miter {
            // The outline's mitre limit (a float, as the system writes
            // it): left out, a reader takes its own (10) and mitres
            // corners the drawing window bevels.
            let ratio = s.miter_ratio() as f32;
            self.record(58, &[ratio.to_bits() as i32]);
        }
        let dashed = !s.dash.is_empty();
        let style = 0x10000 | cap | join | if dashed { 7 } else { 0 };
        let wl = (w * 100.0).round().max(1.0) as i32;
        let mut body = vec![
            h as i32,
            0,
            0,
            0,
            0,
            style,
            wl,
            0,
            Self::colorref(s.color),
            0,
        ];
        if dashed {
            let entries: Vec<i32> = s
                .dash
                .iter()
                .map(|d| (d * w * 100.0).round().max(1.0) as i32)
                .collect();
            body.push(entries.len() as i32);
            body.extend(entries);
        } else {
            body.push(0);
        }
        self.record(95, &body);
        Some(h)
    }

    fn brush(&mut self, color: Color) -> u32 {
        let h = self.handle();
        self.record(39, &[h as i32, 0, Self::colorref(color), 0]);
        h
    }

    fn select(&mut self, h: u32) {
        self.record(37, &[h as i32]);
    }

    fn delete(&mut self, h: u32) {
        self.record(40, &[h as i32]);
    }

    /// BEGINPATH .. ENDPATH for a page-space path.
    fn path(&mut self, path: &BezPath) {
        self.record(59, &[]);
        let mut cur = None;
        for el in path.elements() {
            match el {
                PathEl::MoveTo(p) => {
                    let (x, y) = self.lg(*p);
                    self.record(27, &[x, y]);
                    cur = Some(*p);
                }
                PathEl::LineTo(p) => {
                    let (x, y) = self.lg(*p);
                    self.record(54, &[x, y]);
                    cur = Some(*p);
                }
                PathEl::QuadTo(c, p) => {
                    let s = cur.unwrap_or(*c);
                    let c1 = s + (*c - s) * (2.0 / 3.0);
                    let c2 = *p + (*c - *p) * (2.0 / 3.0);
                    self.bezier_to(&[c1, c2, *p]);
                    cur = Some(*p);
                }
                PathEl::CurveTo(a, b, p) => {
                    self.bezier_to(&[*a, *b, *p]);
                    cur = Some(*p);
                }
                PathEl::ClosePath => self.record(61, &[]),
            }
        }
        self.record(60, &[]);
    }

    /// A path's box in logical units, left, top, right, bottom: the
    /// bounds EMR_FILLPATH and EMR_STROKEPATH carry. Without them the
    /// records are 8 bytes short and some readers drop the whole file.
    fn bounds(&self, path: &BezPath) -> [i32; 4] {
        let b = path.bounding_box();
        let (x0, y0) = self.lg(Point::new(b.x0, b.y1));
        let (x1, y1) = self.lg(Point::new(b.x1, b.y0));
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
    }

    fn bezier_to(&mut self, pts: &[Point; 3]) {
        let mut body = vec![0, 0, -1, -1, 3];
        for p in pts {
            let (x, y) = self.lg(*p);
            body.push(x);
            body.push(y);
        }
        self.record(5, &body);
    }

    fn fill_and_stroke(
        &mut self,
        path: &BezPath,
        fill: &Fill,
        stroke: Option<&Stroke>,
        scale: f64,
        even_odd: bool,
    ) {
        if path.elements().is_empty() {
            return;
        }
        // Inside a clip frame: the part of the path inside it, its
        // outline cut where it leaves it (#4309).
        if let Some(clip) = self.clip.clone() {
            let rule = if even_odd {
                tracedraw_core::shaping::FillRule::EvenOdd
            } else {
                tracedraw_core::shaping::FillRule::NonZero
            };
            let saved = self.clip.take();
            if !matches!(fill, Fill::None) {
                if let Some(inside) = intersect_shapes(path, &clip, rule) {
                    self.fill_and_stroke(&inside, fill, None, scale, true);
                }
            }
            if stroke.is_some() && measurable(path) && measurable(&clip) {
                let cut = tracedraw_core::shaping::cut_open(
                    path,
                    std::slice::from_ref(&clip),
                    tracedraw_core::shaping::Keep::Inside,
                );
                self.fill_and_stroke(&cut, &Fill::None, stroke, scale, even_odd);
            }
            self.clip = saved;
            return;
        }
        self.record(19, &[if even_odd { 1 } else { 2 }]);
        let pen = self.pen(stroke, scale);
        match fill {
            Fill::None => {}
            Fill::Solid(c) => {
                let b = self.brush(*c);
                self.select(b);
                self.path(path);
                let r = self.bounds(path);
                self.record(62, &r);
                self.delete(b);
            }
            Fill::Fountain(f) => self.fountain(path, f, even_odd),
            other => {
                let c = other.preview_color().unwrap_or(Color::Gray { v: 0.5 });
                let b = self.brush(c);
                self.select(b);
                self.path(path);
                let r = self.bounds(path);
                self.record(62, &r);
                self.delete(b);
            }
        }
        if let Some(p) = pen {
            self.select(p);
            self.path(path);
            let r = self.bounds(path);
            self.record(64, &r);
            self.select(0x8000_0008u32);
            self.delete(p);
        }
    }

    /// Linear and radial fountains as 64 clipped bands (see
    /// [`fountain_bands`]).
    fn fountain(&mut self, path: &BezPath, f: &tracedraw_core::Fountain, even_odd: bool) {
        for (piece, color) in fountain_bands(path, f, even_odd) {
            self.record(19, &[1]);
            let br = self.brush(color);
            self.select(br);
            self.path(&piece);
            let r = self.bounds(&piece);
            self.record(62, &r);
            self.delete(br);
        }
    }

    fn text(
        &mut self,
        shape: &Shape,
        transform: Affine,
        spans: &[TextSpan],
        origin: Point,
        align: TextAlign,
    ) {
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let Some(first) = spans.first() else {
            return;
        };
        let c = transform.as_coeffs();
        let scale = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
        let rot_deg = c[1].atan2(c[0]).to_degrees();
        let em_mm = first.size_pt * PT_MM * scale;
        let color = match &shape.fill {
            Fill::Solid(col) => *col,
            Fill::Fountain(f) => f.first_color(),
            _ => Color::BLACK,
        };
        // Font.
        let h = self.handle();
        let mut body = Vec::new();
        push_i32(&mut body, h as i32);
        // The height is the em negated; a size that is not a number (or
        // past what a record holds) is clamped first, so the negation
        // cannot overflow.
        push_i32(&mut body, -((em_mm * 100.0).round().clamp(0.0, 1e9) as i32));
        push_i32(&mut body, 0);
        push_i32(&mut body, (rot_deg * 10.0).round() as i32);
        push_i32(&mut body, (rot_deg * 10.0).round() as i32);
        push_i32(&mut body, if first.bold { 700 } else { 400 });
        body.push(first.italic as u8);
        body.push(u8::from(first.underline.is_on()));
        body.push(u8::from(first.strikethrough.is_on()));
        body.extend_from_slice(&[1, 0, 0, 0, 0]);
        let family = drawn_family(&first.font_family);
        let mut face: Vec<u16> = family.encode_utf16().take(31).collect();
        face.resize(32, 0);
        for u in face {
            body.extend_from_slice(&u.to_le_bytes());
        }
        // Full LOGFONTW is 92 bytes; the extended fields may be omitted
        // when the record is sized accordingly.
        body.resize(4 + 92, 0);
        self.record_bytes(82, &body);
        self.select(h);
        self.record(24, &[Self::colorref(color)]);
        let ta = 24
            | match align {
                TextAlign::Center => 6,
                TextAlign::Right => 2,
                _ => 0,
            };
        self.record(22, &[ta]);
        let line_h = em_mm * 1.2;
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let local = Point::new(origin.x, origin.y - i as f64 * line_h / scale.max(1e-9));
            let p = transform * local;
            let (x, y) = self.lg(p);
            let units: Vec<u16> = line.encode_utf16().collect();
            let mut body = Vec::new();
            for v in [0, 0, -1, -1] {
                push_i32(&mut body, v);
            }
            push_i32(&mut body, 2); // GM_ADVANCED
            body.extend_from_slice(&1.0f32.to_le_bytes());
            body.extend_from_slice(&1.0f32.to_le_bytes());
            push_i32(&mut body, x);
            push_i32(&mut body, y);
            push_i32(&mut body, units.len() as i32);
            push_i32(&mut body, 8 + 16 + 4 + 8 + 40); // offString from record start
            push_i32(&mut body, 0); // options
            for v in [0, 0, -1, -1] {
                push_i32(&mut body, v);
            }
            push_i32(&mut body, 0); // offDx
            for u in &units {
                body.extend_from_slice(&u.to_le_bytes());
            }
            self.record_bytes(84, &body);
        }
        self.select(0x8000_000Du32); // SYSTEM_FONT
        self.delete(h);
    }

    fn bitmap(&mut self, transform: Affine, rect: Rect, png: &[u8]) {
        let Ok(pm) = tiny_skia::Pixmap::decode_png(png) else {
            return;
        };
        let (w, h) = (pm.width(), pm.height());
        if w == 0 || h == 0 {
            return;
        }
        // World transform: the picture's pixels (y down) to its box, to
        // the page, to logical units. The box goes in the transform, not
        // in the record's whole-number destination, which held it to the
        // nearest millimetre.
        let dev = Affine::new([100.0, 0.0, 0.0, -100.0, 0.0, self.page_h * 100.0]);
        let px = Affine::new([
            rect.width() / w as f64,
            0.0,
            0.0,
            -rect.height() / h as f64,
            rect.x0,
            rect.y1,
        ]);
        let m = dev * transform * px;
        let c = m.as_coeffs();
        self.record(33, &[]);
        let mut body = Vec::new();
        for v in c {
            body.extend_from_slice(&(v as f32).to_le_bytes());
        }
        self.record_bytes(35, &body);
        // 32-bit bottom-up DIB, BGRA, straight alpha.
        let mut bmi = Vec::new();
        push_i32(&mut bmi, 40);
        push_i32(&mut bmi, w as i32);
        push_i32(&mut bmi, h as i32);
        bmi.extend_from_slice(&1u16.to_le_bytes());
        bmi.extend_from_slice(&32u16.to_le_bytes());
        push_i32(&mut bmi, 0);
        push_i32(&mut bmi, (w * h * 4) as i32);
        for _ in 0..4 {
            push_i32(&mut bmi, 0);
        }
        let mut bits = Vec::with_capacity((w * h * 4) as usize);
        for row in (0..h).rev() {
            for x in 0..w {
                let p = pm.pixels()[(row * w + x) as usize].demultiply();
                bits.extend_from_slice(&[p.blue(), p.green(), p.red(), p.alpha()]);
            }
        }
        // Destination in world units: the picture's own pixels.
        let mut body = Vec::new();
        for v in [0, 0, -1, -1] {
            push_i32(&mut body, v);
        }
        push_i32(&mut body, 0);
        push_i32(&mut body, 0);
        push_i32(&mut body, 0);
        push_i32(&mut body, 0);
        push_i32(&mut body, w as i32);
        push_i32(&mut body, h as i32);
        // The fixed part is 80 bytes including the record header.
        let off_bmi = 80;
        push_i32(&mut body, off_bmi);
        push_i32(&mut body, bmi.len() as i32);
        push_i32(&mut body, off_bmi + bmi.len() as i32);
        push_i32(&mut body, bits.len() as i32);
        push_i32(&mut body, 0);
        push_i32(&mut body, 0x00CC0020);
        push_i32(&mut body, w as i32);
        push_i32(&mut body, h as i32);
        body.extend_from_slice(&bmi);
        body.extend_from_slice(&bits);
        self.record_bytes(81, &body);
        self.record(34, &[-1]);
    }

    fn shape(&mut self, shape: &Shape, parent: Affine) {
        // Bitmap effects on a vector object: its picture in its place.
        if let Some(pic) = shape.drawn_as() {
            return self.shape(&pic, parent);
        }
        if !shape.visible {
            return;
        }
        if !shape.effects.is_empty() {
            let ev = tracedraw_core::live::evaluate(shape);
            for s in ev
                .below
                .iter()
                .chain(std::iter::once(&ev.main))
                .chain(ev.above.iter())
            {
                let mut s = s.clone();
                s.effects.clear();
                self.shape(&s, parent);
            }
            return;
        }
        let transform = parent * shape.transform;
        let c = transform.as_coeffs();
        let scale = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
        match &shape.kind {
            ShapeKind::Group { children } => {
                for ch in children {
                    self.shape(ch, transform);
                }
            }
            ShapeKind::Table(_) | ShapeKind::SymbolInstance { .. } => {
                for ch in shape.expand(self.symbols) {
                    self.shape(&ch, transform);
                }
            }
            ShapeKind::ClipFrame { frame, contents } => {
                // The frame's own fill, beneath the contents.
                if !matches!(frame.fill, Fill::None) {
                    let mut fill_only = (**frame).clone();
                    fill_only.stroke = None;
                    self.shape(&fill_only, transform);
                }
                // The contents cut to the frame as shapes (#4309), inside
                // any frame around it too.
                let frame_path = transform * frame.local_path();
                let even_odd = tracedraw_core::shaping::FillRule::EvenOdd;
                let clip = match &self.clip {
                    Some(outer) => intersect_shapes(&frame_path, outer, even_odd),
                    None => intersect_shapes(&frame_path, &frame_path, even_odd),
                }
                .unwrap_or_default();
                let outer = self.clip.replace(clip);
                for ch in contents {
                    self.shape(ch, transform);
                }
                self.clip = outer;
                // The frame's own outline, over the contents.
                let mut f = (**frame).clone();
                f.fill = Fill::None;
                self.shape(&f, transform);
            }
            ShapeKind::Text {
                spans,
                origin,
                align,
                ..
            } if text_within(shape, transform, self.clip.as_ref())
                && text_as_records(shape, transform) =>
            {
                self.text(shape, transform, spans, *origin, *align)
            }
            ShapeKind::Bitmap { rect, png, .. } => {
                // A picture can only be clipped by a clip path.
                let clip = self.clip.clone();
                if let Some(c) = &clip {
                    self.record(33, &[]);
                    self.path(c);
                    self.record(67, &[5]);
                }
                self.bitmap(transform, *rect, png);
                if clip.is_some() {
                    self.record(34, &[-1]);
                }
                if let Some(st) = &shape.stroke {
                    let path = transform * shape.local_path();
                    self.fill_and_stroke(&path, &Fill::None, Some(st), scale, true);
                }
            }
            _ => {
                // Text whose characters have looks of their own: each
                // look drawn as curves.
                if let Some(parts) = shape.text_parts() {
                    for part in &parts {
                        self.shape(part, parent);
                    }
                    return;
                }
                let path = transform * shape.local_path();
                let even_odd = shape.fill_rule != tracedraw_core::shaping::FillRule::NonZero
                    && (shape
                        .data
                        .iter()
                        .any(|(k, v)| k == "fill.rule" && v == "evenodd")
                        || !matches!(shape.kind, ShapeKind::Text { .. }));
                // An unfilled line with arrowheads ends under them (#2981).
                let path = shape
                    .stroke
                    .as_ref()
                    .filter(|_| matches!(shape.fill, Fill::None))
                    .and_then(|s| tracedraw_core::arrowhead_stroke_path(&shape.page_path(), s))
                    .map(|cut| parent * cut)
                    .unwrap_or(path);
                self.fill_and_stroke(&path, &shape.fill, shape.stroke.as_ref(), scale, even_odd);
                if let Some(st) = &shape.stroke {
                    for head in tracedraw_core::style::arrowhead_paths(&shape.page_path(), st) {
                        self.fill_and_stroke(
                            &(parent * head),
                            &Fill::Solid(st.color),
                            None,
                            1.0,
                            false,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, Document};

    /// #4309: the contents of a clip frame and the bands of a fountain
    /// fill are cut to their area as shapes, with no clip path, which a
    /// program read as device pixels and drew as steps; a circle in a
    /// square frame comes back inside the frame, still curved.
    #[test]
    fn clip_frames_and_fountains_cut_their_shapes_without_clip_paths() {
        use tracedraw_core::style::{Fountain, FountainKind, Stop};
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut ids = doc.ids().clone();
        let mut circle = Shape::new(
            ids.shape(),
            ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 60.0, 60.0),
                arc: None,
            },
        );
        circle.fill = Fill::Solid(Color::rgb8(0, 150, 60));
        let mut frame = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(30.0, 30.0, 90.0, 90.0),
                radius: 0.0,
                corners: None,
            },
        );
        frame.fill = Fill::None;
        frame.stroke = None;
        let clipped = Shape::new(
            ids.shape(),
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![circle],
            },
        );
        let mut graded = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        graded.fill = Fill::Fountain(Fountain {
            kind: FountainKind::Linear,
            stops: vec![
                Stop::new(0.0, Color::BLACK),
                Stop::new(1.0, Color::WHITE),
            ],
            ..Default::default()
        });
        doc.pages[0].layers[0].shapes = vec![clipped, graded];
        doc.set_ids(ids);
        let bytes = page_to_emf(&doc, 0);
        let u32_at =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let mut o = 0;
        let mut curves = 0;
        while o + 8 <= bytes.len() {
            let (ty, size) = (u32_at(o), u32_at(o + 4) as usize);
            assert_ne!(ty, 67, "SELECTCLIPPATH at {o}");
            if ty == 5 {
                curves += 1;
            }
            o += size;
        }
        assert!(curves >= 1, "the circle's part keeps its curves");
        // Read back: the green part lies inside the frame.
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("reads back");
        let green: Vec<_> = imp
            .shapes
            .iter()
            .filter(|s| s.fill == Fill::Solid(Color::rgb8(0, 150, 60)))
            .collect();
        assert!(!green.is_empty());
        for g in green {
            let b = g.bounds();
            assert!(b.x0 >= 30.0 - 0.05 && b.y0 >= 30.0 - 0.05, "{b:?}");
            assert!(b.x1 <= 60.0 + 0.05 && b.y1 <= 60.0 + 0.05, "{b:?}");
        }
    }

    /// #3743: EMR_FILLPATH and EMR_STROKEPATH carry the path's bounds.
    /// They were written 8 bytes long, without the bounds, and a word
    /// processor showed the whole picture empty.
    #[test]
    fn fill_and_stroke_path_records_carry_their_bounds() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut r = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(10.0, 20.0, 30.0, 40.0),
                radius: 0.0,
                corners: None,
            },
        );
        r.fill = Fill::Solid(Color::rgb8(0, 0, 255));
        r.stroke = Some(Stroke::new(Color::BLACK, 1.0));
        doc.pages[0].layers[0].shapes.push(r);
        doc.set_ids(ids);
        let bytes = page_to_emf(&doc, 0);
        let u32_at =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let i32_at = |o: usize| u32_at(o) as i32;
        let mut seen = Vec::new();
        let mut o = 0;
        while o + 8 <= bytes.len() {
            let (ty, size) = (u32_at(o), u32_at(o + 4) as usize);
            assert!(size >= 8 && o + size <= bytes.len(), "record {ty} at {o}");
            if ty == 62 || ty == 64 {
                assert_eq!(size, 24, "record {ty} without bounds");
                let b = [
                    i32_at(o + 8),
                    i32_at(o + 12),
                    i32_at(o + 16),
                    i32_at(o + 20),
                ];
                // 10..30 mm across; 20..40 mm up, so 10..30 mm down a 50 mm page.
                assert_eq!(b, [1000, 1000, 3000, 3000], "record {ty}");
                seen.push(ty);
            }
            o += size;
        }
        assert_eq!(o, bytes.len());
        assert_eq!(seen, [62, 64]);
        // The file still reads back.
        let mut ids2 = IdSource::default();
        let imp = parse(&bytes, &mut ids2).expect("re-read");
        assert!(!imp.shapes.is_empty());
    }

    /// #5930: a text wholly inside a clip frame (an SVG whose page-sized
    /// clip path holds every text) goes in as text; one the frame cuts
    /// goes in as the curves the frame leaves.
    #[test]
    fn a_text_inside_a_clip_frame_stays_text() {
        let clipped = |frame: Rect| {
            let mut doc = Document::new("t", Size::new(100.0, 50.0));
            let mut ids = doc.ids().clone();
            let mut t = Shape::new(
                ids.shape(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new("Hello", "Arial", 24.0)],
                    origin: Point::new(10.0, 30.0),
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            );
            t.fill = Fill::Solid(Color::rgb8(200, 0, 0));
            t.stroke = None;
            let mut f = Shape::new(
                ids.shape(),
                ShapeKind::Path {
                    path: tracedraw_core::geometry::rect_path(frame, 0.0),
                    closed: true,
                },
            );
            f.fill = Fill::None;
            f.stroke = None;
            let clip = Shape::new(
                ids.shape(),
                ShapeKind::ClipFrame {
                    frame: Box::new(f),
                    contents: vec![t],
                },
            );
            doc.pages[0].layers[0].shapes.push(clip);
            doc.set_ids(ids);
            let mut ids2 = IdSource::default();
            let emf = parse(&page_to_emf(&doc, 0), &mut ids2).expect("emf");
            let wmf = parse(&page_to_wmf(&doc, 0), &mut ids2).expect("wmf");
            [emf, wmf].map(|imp| {
                fn has_text(s: &[Shape]) -> bool {
                    s.iter().any(|s| match &s.kind {
                        ShapeKind::Text { .. } => true,
                        ShapeKind::Group { children } => has_text(children),
                        _ => false,
                    })
                }
                has_text(&imp.shapes)
            })
        };
        assert_eq!(clipped(Rect::new(0.0, 0.0, 100.0, 50.0)), [true, true], "inside");
        assert_eq!(clipped(Rect::new(0.0, 0.0, 20.0, 50.0)), [false, false], "cut");
    }

    /// Only text a font record can show goes in as text: a paragraph in
    /// its frame went in as one long line, mirrored text upside down,
    /// and an outlined, unfilled or gradient-filled text lost its look.
    /// Those go in as the curves the drawing shows.
    #[test]
    fn text_records_cannot_show_goes_in_as_curves() {
        let text = |f: &dyn Fn(&mut Shape)| {
            let mut doc = Document::new("t", Size::new(100.0, 50.0));
            let mut ids = doc.ids().clone();
            let mut t = Shape::new(
                ids.shape(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new("Hello world", "Arial", 24.0)],
                    origin: Point::new(10.0, 30.0),
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            );
            t.fill = Fill::Solid(Color::rgb8(200, 0, 0));
            t.stroke = None;
            f(&mut t);
            doc.pages[0].layers[0].shapes.push(t);
            doc.set_ids(ids);
            let mut ids2 = IdSource::default();
            let emf = parse(&page_to_emf(&doc, 0), &mut ids2).expect("emf");
            let wmf = parse(&page_to_wmf(&doc, 0), &mut ids2).expect("wmf");
            [emf, wmf].map(|imp| {
                imp.shapes
                    .iter()
                    .any(|s| matches!(s.kind, ShapeKind::Text { .. }))
            })
        };
        assert_eq!(text(&|_| {}), [true, true], "plain text stays text");
        assert_eq!(
            text(&|t| t.transform = Affine::rotate(0.5)),
            [true, true],
            "turned text stays text"
        );
        let curves: [(&str, &dyn Fn(&mut Shape)); 6] = [
            ("paragraph", &|t| {
                if let ShapeKind::Text { frame, .. } = &mut t.kind {
                    *frame = Some(Size::new(30.0, 20.0));
                }
            }),
            ("mirrored", &|t| {
                t.transform = Affine::new([-1.0, 0.0, 0.0, 1.0, 100.0, 0.0])
            }),
            ("slanted", &|t| {
                t.transform = Affine::new([1.0, 0.0, 0.4, 1.0, 0.0, 0.0])
            }),
            ("outlined", &|t| {
                t.stroke = Some(Stroke::new(Color::BLACK, 0.5))
            }),
            ("unfilled", &|t| {
                t.fill = Fill::None;
                t.stroke = Some(Stroke::new(Color::BLACK, 0.5));
            }),
            ("two lines", &|t| {
                if let ShapeKind::Text { spans, .. } = &mut t.kind {
                    spans[0].text = "Hello\nworld".into();
                }
            }),
        ];
        for (name, f) in curves {
            assert_eq!(text(f), [false, false], "{name}");
        }
    }

    #[test]
    fn bitmaps_round_trip_with_their_placement() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        // 2 x 2 image: red, blue on top; green, white below.
        let png = crate::svg::encode_png(
            2,
            2,
            &[
                255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 255, 255, 255, 255,
            ],
        );
        let mut b = Shape::new(
            ids.shape(),
            ShapeKind::Bitmap {
                rect: Rect::new(10.0, 20.0, 50.0, 40.0),
                width_px: 2,
                height_px: 2,
                png: png.into(),
                fx: None,
            },
        );
        b.fill = Fill::None;
        b.stroke = None;
        doc.pages[0].layers[0].shapes.push(b);
        doc.set_ids(ids);
        let bytes = page_to_emf(&doc, 0);
        let mut ids2 = IdSource::default();
        let imp = parse(&bytes, &mut ids2).expect("re-read");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        assert_eq!(imp.shapes.len(), 1);
        let s = &imp.shapes[0];
        let bb = s.bounds();
        assert!(
            (bb.x0 - 10.0).abs() < 0.02 && (bb.x1 - 50.0).abs() < 0.02,
            "{bb:?}"
        );
        assert!(
            (bb.y0 - 20.0).abs() < 0.02 && (bb.y1 - 40.0).abs() < 0.02,
            "{bb:?}"
        );
        match &s.kind {
            ShapeKind::Bitmap { png, .. } => {
                let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
                let px = pm.pixels();
                assert_eq!((px[0].red(), px[0].blue()), (255, 0));
                assert_eq!((px[1].red(), px[1].blue()), (0, 255));
                assert_eq!((px[2].green(), px[2].blue()), (255, 0));
            }
            k => panic!("{k:?}"),
        }
        // Not mirrored: the local top-left of the rect stays top-left on
        // the page after the shape transform.
        let tl = s.transform * Point::new(10.0, 40.0);
        let br = s.transform * Point::new(50.0, 20.0);
        assert!(tl.x < br.x && tl.y > br.y, "{tl:?} {br:?}");
    }

    /// A turned or slanted picture keeps its turn, and a picture off the
    /// whole millimetre keeps its place and size: the picture came back
    /// upright, squeezed into a strip, and every picture's box was held
    /// to the nearest millimetre.
    #[test]
    fn pictures_keep_their_turn_and_their_place() {
        let png = crate::svg::encode_png(
            2,
            2,
            &[
                255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 255, 255, 255, 255,
            ],
        );
        for place in [
            Affine::IDENTITY,
            Affine::rotate_about(0.4, Point::new(40.0, 40.0)),
            Affine::new([1.0, 0.0, 0.5, 1.0, -10.0, 0.0]),
            Affine::new([-1.0, 0.0, 0.0, 1.0, 100.0, 0.0]),
        ] {
            let mut doc = Document::new("t", Size::new(100.0, 80.0));
            let mut b = Shape::new(
                doc.ids_mut().shape(),
                ShapeKind::Bitmap {
                    rect: Rect::new(20.4, 20.3, 60.7, 50.6),
                    width_px: 2,
                    height_px: 2,
                    png: png.clone().into(),
                    fx: None,
                },
            );
            b.fill = Fill::None;
            b.stroke = None;
            b.transform = place;
            // The picture's top-left, top-right and bottom-left corners.
            let corners = |s: &Shape| {
                let ShapeKind::Bitmap { rect, .. } = &s.kind else {
                    panic!("{:?}", s.kind)
                };
                [
                    s.transform * Point::new(rect.x0, rect.y1),
                    s.transform * Point::new(rect.x1, rect.y1),
                    s.transform * Point::new(rect.x0, rect.y0),
                ]
            };
            let want = corners(&b);
            doc.pages[0].layers[0].shapes.push(b);
            let mut ids = IdSource::default();
            let imp = parse(&page_to_emf(&doc, 0), &mut ids).expect("re-read");
            assert_eq!(imp.shapes.len(), 1);
            let got = corners(&imp.shapes[0]);
            for (w, g) in want.iter().zip(&got) {
                assert!((*w - *g).hypot() < 0.02, "{place:?}: {want:?} vs {got:?}");
            }
        }
    }

    /// A page of whole pixels (1280 px at 96 dpi is 338.666... mm) comes
    /// back to the micrometre the header keeps, not rounded to the
    /// frame's hundredth of a millimetre, which made it a pixel wider
    /// once exported.
    #[test]
    fn the_page_size_comes_back_to_the_micrometre() {
        let w = 1280.0 * 25.4 / 96.0;
        let doc = Document::new("t", Size::new(w, 190.5));
        let mut ids = IdSource::default();
        let imp = parse(&page_to_emf(&doc, 0), &mut ids).expect("emf");
        assert!((imp.size.width - w).abs() < 6e-4, "{}", imp.size.width);
        assert!((imp.size.height - 190.5).abs() < 1e-9, "{}", imp.size.height);
    }

    /// A fountain whose nodes were placed freely (a gradient read from a
    /// file that stretches with its object) is laid out in its own frame:
    /// the bands went out square to the fill's angle, so on a wide box
    /// the colours ran the wrong way.
    #[test]
    fn free_fountain_nodes_lay_out_the_bands() {
        use tracedraw_core::style::{FountainHandles, FountainKind};
        let b = Rect::new(0.0, 0.0, 100.0, 40.0);
        let path = kurbo::Shape::to_path(&b, 1e-3);
        for kind in [FountainKind::Linear, FountainKind::Radial] {
            let mut f = tracedraw_core::Fountain::two(kind, Color::BLACK, Color::WHITE, 0.0);
            f.handles = Some(FountainHandles {
                start: Point::new(-1.0, -1.0),
                end: Point::new(1.0, 1.0),
                skew: Point::new(-1.0, 1.0),
            });
            let bands = fountain_bands(&path, &f, true);
            assert!(bands.len() >= 32, "{kind:?}: {}", bands.len());
            // The colour drawn last over each point is the fill's own there.
            let mut checked = 0;
            for i in 1..20 {
                for j in 1..8 {
                    let c = Point::new(i as f64 * 5.0, j as f64 * 5.0);
                    let Some((_, color)) = bands
                        .iter()
                        .rev()
                        .find(|(piece, _)| kurbo::Shape::winding(piece, c) != 0)
                    else {
                        panic!("{kind:?}: nothing over {c:?}");
                    };
                    let t = f.param_at(b, c).expect("free nodes").clamp(0.0, 1.0);
                    let want = f.color_at(t).to_rgb8()[0] as i32;
                    let got = color.to_rgb8()[0] as i32;
                    assert!(
                        (want - got).abs() <= 12,
                        "{kind:?} at {c:?}: {want} vs {got}"
                    );
                    checked += 1;
                }
            }
            assert_eq!(checked, 19 * 7);
        }
    }

    /// The outline's mitre limit goes out and comes back: the export
    /// wrote none and the reader took none, so sharp corners the drawing
    /// window mitres came back bevelled.
    #[test]
    fn the_mitre_limit_comes_back() {
        let mut doc = Document::new("t", Size::new(120.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 10.0));
        path.line_to((60.0, 40.0));
        path.line_to((110.0, 10.0));
        let mut line = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        let mut st = Stroke::new(Color::BLACK, 2.0);
        st.miter_limit = Stroke::miter_angle_from_ratio(7.0);
        line.stroke = Some(st);
        line.fill = Fill::None;
        doc.pages[0].layers[0].shapes.push(line);
        doc.set_ids(ids);
        let mut ids = IdSource::default();
        let imp = parse(&page_to_emf(&doc, 0), &mut ids).expect("emf");
        let st = imp.shapes[0].stroke.as_ref().expect("outline");
        assert!(
            (st.miter_ratio() - 7.0).abs() < 1e-3,
            "{}",
            st.miter_ratio()
        );
    }

    /// A dashed outline goes out as a user-styled pen; the reader took
    /// only the stock pen styles, so it came back as a solid line.
    #[test]
    fn a_dashed_outline_comes_back_dashed() {
        let mut doc = Document::new("t", Size::new(120.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 25.0));
        path.line_to((110.0, 25.0));
        let mut line = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        let mut st = Stroke::new(Color::BLACK, 2.0);
        st.dash = vec![4.0, 2.0];
        line.stroke = Some(st);
        line.fill = Fill::None;
        doc.pages[0].layers[0].shapes.push(line);
        doc.set_ids(ids);
        let mut ids = IdSource::default();
        let imp = parse(&page_to_emf(&doc, 0), &mut ids).expect("emf");
        assert_eq!(imp.shapes.len(), 1);
        let st = imp.shapes[0].stroke.as_ref().expect("outline");
        assert!((st.width - 2.0).abs() < 0.02, "{}", st.width);
        assert_eq!(st.dash.len(), 2, "{:?}", st.dash);
        assert!((st.dash[0] - 4.0).abs() < 0.02, "{:?}", st.dash);
        assert!((st.dash[1] - 2.0).abs() < 0.02, "{:?}", st.dash);
    }

    #[test]
    fn export_round_trips_through_the_reader() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut r = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        r.fill = Fill::Solid(Color::rgb8(0, 0, 255));
        r.stroke = Some(Stroke::new(Color::rgb8(255, 0, 0), 2.0));
        let mut t = Shape::new(
            ids.shape(),
            ShapeKind::Text {
                spans: vec![TextSpan::new("Hi", "Arial", 36.0)],
                origin: Point::new(50.0, 40.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            },
        );
        t.fill = Fill::Solid(Color::rgb8(0, 128, 0));
        // Not outlined: an outlined text goes in as curves.
        t.stroke = None;
        let mut e = Shape::new(
            ids.shape(),
            ShapeKind::Ellipse {
                rect: Rect::new(60.0, 5.0, 90.0, 25.0),
                arc: None,
            },
        );
        e.fill = Fill::Fountain(tracedraw_core::Fountain::two(
            tracedraw_core::style::FountainKind::Linear,
            Color::BLACK,
            Color::WHITE,
            0.0,
        ));
        e.stroke = None;
        doc.pages[0].layers[0].shapes.extend([r, t, e]);
        doc.set_ids(ids);
        let bytes = page_to_emf(&doc, 0);
        assert!(is_emf(&bytes));
        assert_eq!(u32_at(&bytes, 48) as usize, bytes.len());
        let mut ids2 = IdSource::default();
        let imp = parse(&bytes, &mut ids2).expect("re-read");
        assert!((imp.size.width - 100.0).abs() < 1e-6 && (imp.size.height - 50.0).abs() < 1e-6);
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        // Rectangle: fill and stroke come back as one filled and one stroked path.
        let b = imp.shapes[0].bounds();
        assert!(
            (b.x0 - 10.0).abs() < 0.02 && (b.y1 - 20.0).abs() < 0.02,
            "{b:?}"
        );
        assert_eq!(imp.shapes[0].fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        let st = imp.shapes[1].stroke.as_ref().expect("stroke");
        assert_eq!(st.color, Color::rgb8(255, 0, 0));
        assert!((st.width - 2.0).abs() < 0.02);
        // Text keeps its content, size and colour and sits on its baseline.
        let text = imp
            .shapes
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .expect("text");
        match &text.kind {
            ShapeKind::Text { spans, .. } => {
                assert_eq!(spans[0].text, "Hi");
                assert!(
                    (spans[0].size_pt - 36.0).abs() < 0.1,
                    "{}",
                    spans[0].size_pt
                );
            }
            _ => unreachable!(),
        }
        let o = text.transform * Point::ZERO;
        assert!(
            (o.x - 50.0).abs() < 0.02 && (o.y - 40.0).abs() < 0.02,
            "{o:?}"
        );
        assert_eq!(text.fill, Fill::Solid(Color::rgb8(0, 128, 0)));
        // The fountain became clipped bands inside a clip frame-free run:
        // dozens of fills with colours from black to white.
        let bands: Vec<&Shape> = imp
            .shapes
            .iter()
            .filter(|s| s.bounds().x0 >= 59.0 && s.bounds().x1 <= 91.0)
            .collect();
        assert!(bands.len() >= 32, "{}", bands.len());
    }
}

/// A linear or radial fountain over `path` as 64 bands of one colour each,
/// cut to the path (the others as the closest square one), in the order to
/// draw them: for metafiles, which know no gradients.
fn fountain_bands(
    path: &BezPath,
    f: &tracedraw_core::Fountain,
    even_odd: bool,
) -> Vec<(BezPath, Color)> {
    let rule = if even_odd {
        tracedraw_core::shaping::FillRule::EvenOdd
    } else {
        tracedraw_core::shaping::FillRule::NonZero
    };
    // A shaped gradient as the closest square one (from the centre out).
    let f = &f.to_plain(256);
    let b = path.bounding_box();
    let mut out = Vec::new();
    if b.width() <= 0.0 || b.height() <= 0.0 {
        return out;
    }
    // Each band is cut to the path as its shape, not drawn through a
    // clip path, which some programs read as device pixels and draw
    // as steps (#4309).
    let area = path.clone();
    let band_fill = |out: &mut Vec<(BezPath, Color)>, band: &BezPath, color: Color| {
        let Some(piece) = intersect_shapes(band, &area, rule) else {
            return;
        };
        if piece.elements().is_empty() {
            return;
        }
        out.push((piece, color));
    };
    let n = 64;
    // Nodes placed freely (Interactive Fill, or a gradient read from a
    // file that stretches with its object): the bands and rings are
    // laid in the fill's own frame, as the screen draws them. They went
    // out by the angle alone, square to the box.
    if let Some(frame) = f.frame(b) {
        let inv = frame.inverse();
        let corners = [
            Point::new(b.x0, b.y0),
            Point::new(b.x1, b.y0),
            Point::new(b.x1, b.y1),
            Point::new(b.x0, b.y1),
        ]
        .map(|p| inv * p);
        let lo = |k: fn(&Point) -> f64| corners.iter().map(k).fold(f64::INFINITY, f64::min);
        let hi = |k: fn(&Point) -> f64| corners.iter().map(k).fold(f64::NEG_INFINITY, f64::max);
        let poly = |pts: [Point; 4]| {
            let mut band = BezPath::new();
            band.move_to(frame * pts[0]);
            for p in &pts[1..] {
                band.line_to(frame * *p);
            }
            band.close_path();
            band
        };
        match f.kind {
            tracedraw_core::style::FountainKind::Linear => {
                let (u0, u1) = (lo(|p| p.x).min(0.0) - 1.0, hi(|p| p.x).max(1.0) + 1.0);
                let (v0, v1) = (lo(|p| p.y) - 1.0, hi(|p| p.y) + 1.0);
                let over = 0.5 / n as f64;
                for i in 0..n {
                    let t0 = i as f64 / n as f64;
                    let t1 = (i + 1) as f64 / n as f64;
                    let color = f.color_at((t0 + t1) / 2.0);
                    let a = if i == 0 { u0 } else { t0 };
                    let z = if i == n - 1 { u1 } else { t1 + over };
                    let band = poly([
                        Point::new(a, v0),
                        Point::new(z, v0),
                        Point::new(z, v1),
                        Point::new(a, v1),
                    ]);
                    band_fill(&mut out, &band, color);
                }
                return out;
            }
            tracedraw_core::style::FountainKind::Radial => {
                let reach = corners
                    .iter()
                    .map(|p| p.to_vec2().hypot())
                    .fold(1.0, f64::max);
                let ring = |r: f64| {
                    frame * kurbo::Shape::to_path(&kurbo::Circle::new(Point::ZERO, r), 1e-4)
                };
                if reach > 1.0 {
                    band_fill(&mut out, &ring(reach * 1.01), f.color_at(1.0));
                }
                for i in (0..n).rev() {
                    let t = (i as f64 + 0.5) / n as f64;
                    band_fill(&mut out, &ring((i + 1) as f64 / n as f64), f.color_at(t));
                }
                return out;
            }
            _ => {}
        }
    }
    match f.kind {
        tracedraw_core::style::FountainKind::Linear => {
            let a = f.angle.to_radians();
            let (ca, sa) = (a.cos(), a.sin());
            let c = b.center();
            let half = (b.width() * ca.abs() + b.height() * sa.abs()) / 2.0;
            let along = Vec2::new(ca, sa);
            let across = Vec2::new(-sa, ca);
            let diag = b.width().hypot(b.height());
            for i in 0..n {
                let t0 = i as f64 / n as f64;
                let t1 = (i + 1) as f64 / n as f64;
                let color = f.color_at((t0 + t1) / 2.0);
                let s0 = -half + 2.0 * half * t0;
                let s1 = -half + 2.0 * half * t1;
                // Each band reaches half a band under the next, drawn
                // after it: bands that only touched left a light
                // seam between them once smoothed.
                let over = half / n as f64;
                let (s0, s1) = if i == 0 {
                    (s0 - diag, s1 + over)
                } else if i == n - 1 {
                    (s0, s1 + diag)
                } else {
                    (s0, s1 + over)
                };
                let quad: Vec<Point> = [
                    c + along * s0 - across * diag,
                    c + along * s1 - across * diag,
                    c + along * s1 + across * diag,
                    c + along * s0 + across * diag,
                ]
                .to_vec();
                let mut band = BezPath::new();
                band.move_to(quad[0]);
                for p in &quad[1..] {
                    band.line_to(*p);
                }
                band.close_path();
                band_fill(&mut out, &band, color);
            }
        }
        _ => {
            // Radial, conical, square: concentric ellipses from the outside in.
            let c = Point::new(
                b.center().x + f.offset.x * b.width() / 2.0,
                b.center().y + f.offset.y * b.height() / 2.0,
            );
            let r = (b.width().max(b.height()) / 2.0) * std::f64::consts::SQRT_2;
            for i in (0..n).rev() {
                let t = (i as f64 + 0.5) / n as f64;
                let rr = r * (i + 1) as f64 / n as f64;
                let color = f.color_at(t);
                let disc = kurbo::Shape::to_path(&kurbo::Circle::new(c, rr), 1e-3);
                band_fill(&mut out, &disc, color);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- WMF export

/// Write one page as a placeable Windows metafile. Logical units are
/// twips (1/1440 inch), which keeps A3 pages inside the 16-bit range.
/// Curves are flattened (0.05 mm); fills and outlines become POLYPOLYGON
/// and POLYLINE records with pens and brushes; text is EXTTEXTOUT with a
/// LOGFONT; bitmaps are 32-bit DIBs through STRETCHDIB. Live effects are
/// expanded; the contents of a clip frame are cut to it as shapes (a
/// picture inside one goes out whole, the format having no clip path).
pub fn page_to_wmf(doc: &tracedraw_core::Document, page_index: usize) -> Vec<u8> {
    page_to_wmf_with(doc, page_index, &WmfOptions::default())
}

/// [`page_to_wmf`] with the export's choices.
pub fn page_to_wmf_with(
    doc: &tracedraw_core::Document,
    page_index: usize,
    opts: &WmfOptions,
) -> Vec<u8> {
    let doc = &*crate::for_export(doc, Some(page_index));
    // Shadows, glows and blur as pictures (they were left out).
    let doc = &*crate::on_white::effects_as_pictures(doc);
    // The format holds no transparency: see-through objects as they
    // show on white (they went out solid).
    let doc = &*crate::on_white::opaque_on_white(doc);
    let Some(page) = doc.pages.get(page_index) else {
        return Vec::new();
    };
    let (w, h) = (page.size.width.max(0.01), page.size.height.max(0.01));
    let mut wr = WmfWriter {
        upi: wmf_units_per_inch(w, h),
        recs: Vec::new(),
        slots: Vec::new(),
        objects: 0,
        max_record: 0,
        page_h: h,
        symbols: &doc.symbols,
        solid_dashes: opts.solid_dashes,
        clip: None,
    };
    // MM_ANISOTROPIC: the window below maps onto the frame of the
    // placeable header. In MM_TEXT programs such as Word took the twips
    // for screen pixels and showed only a corner of the page (#3246).
    wr.rec(0x0103, &[8]); // SETMAPMODE MM_ANISOTROPIC
    wr.rec(0x0102, &[1]); // SETBKMODE TRANSPARENT
    wr.rec(0x020B, &[0, 0]); // SETWINDOWORG
    wr.rec(0x020C, &[wr.tw(h), wr.tw(w)]); // SETWINDOWEXT (y, x)
    for layer in &page.layers {
        if !layer.visible || !layer.printable {
            continue;
        }
        for s in &layer.shapes {
            wr.shape(s, Affine::IDENTITY);
        }
    }
    wr.rec(0, &[]);
    let body: Vec<u8> = wr.recs.concat();
    let mut out = Vec::new();
    // Placeable header.
    out.extend_from_slice(&0x9AC6_CDD7u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    for v in [0, 0, wr.tw(w), wr.tw(h)] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&wr.upi.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let mut checksum: u16 = 0;
    for i in (0..20).step_by(2) {
        checksum ^= u16_at(&out, i);
    }
    out.extend_from_slice(&checksum.to_le_bytes());
    // Standard header: type, size (words), version, file size (words),
    // objects, largest record (words), members.
    let total_words = ((18 + body.len()) / 2) as u32;
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&9u16.to_le_bytes());
    out.extend_from_slice(&0x300u16.to_le_bytes());
    out.extend_from_slice(&total_words.to_le_bytes());
    out.extend_from_slice(&(wr.objects as u16).to_le_bytes());
    out.extend_from_slice(&(wr.max_record as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// The dashes of a dashed outline along `path` (page space) as open
/// subpaths, to be drawn with a solid pen; None for a solid outline.
/// The lengths are the pattern's multiples of the outline width (at
/// least a hairline); dashes fitted to the corners stay fitted.
fn wmf_dashes(path: &BezPath, s: &Stroke, scale: f64) -> Option<BezPath> {
    let w = if s.scale_with_object {
        s.width * scale
    } else {
        s.width
    };
    let w = if w.is_finite() {
        w.max(Stroke::HAIRLINE)
    } else {
        Stroke::HAIRLINE
    };
    let mut dashes: Vec<f64> = s.dash.iter().map(|d| (d * w).max(0.0)).collect();
    if dashes.is_empty()
        || !dashes.iter().all(|d| d.is_finite())
        || dashes.iter().sum::<f64>() <= 1e-9
    {
        return None;
    }
    if s.align_dashes {
        return Some(tracedraw_core::shaping::aligned_dashes(path, &dashes));
    }
    if dashes.len() % 2 == 1 {
        dashes = [dashes.clone(), dashes].concat();
    }
    // A dot (a dash of no length) is drawn by the pen's round cap; the
    // flattened polyline needs two points, so it gets a tiny length.
    for d in dashes.iter_mut().step_by(2) {
        *d = d.max(1e-3);
    }
    Some(kurbo::dash(path.iter(), 0.0, &dashes).collect())
}

/// The units a WMF of a `w` by `h` mm page counts per inch: twips (1440)
/// while the page fits in the format's 16-bit numbers, fewer for a larger
/// page, whose right or top part was cut at 32767 twips (577 mm, #4410).
/// Room is left for objects reaching a little past the page.
fn wmf_units_per_inch(w: f64, h: f64) -> u16 {
    const ROOM: f64 = 26000.0;
    let long = w.max(h).max(0.01) / 25.4;
    (ROOM / long).floor().clamp(1.0, 1440.0) as u16
}

struct WmfWriter<'a> {
    /// The units per inch of the file (see [`wmf_units_per_inch`]).
    upi: u16,
    recs: Vec<Vec<u8>>,
    /// Object slots in use; GDI gives a new object the lowest free slot.
    slots: Vec<bool>,
    objects: usize,
    max_record: usize,
    page_h: f64,
    symbols: &'a [tracedraw_core::document::Symbol],
    /// Dashed outlines go out as solid lines (#3819).
    solid_dashes: bool,
    /// The area clip frames leave visible (page space), cut out of each
    /// path as its shape, as the EMF export does.
    clip: Option<BezPath>,
}

/// Choices of the WMF export.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WmfOptions {
    /// Dashed and dotted outlines are written as solid lines (#3819).
    pub solid_dashes: bool,
}

impl WmfWriter<'_> {
    /// Millimetres to twips, clamped to the 16-bit range.
    fn tw(&self, mm: f64) -> i16 {
        (mm / 25.4 * f64::from(self.upi))
            .round()
            .clamp(-32768.0, 32767.0) as i16
    }

    fn pt(&self, p: Point) -> (i16, i16) {
        (self.tw(p.x), self.tw(self.page_h - p.y))
    }

    fn rec(&mut self, func: u16, params: &[i16]) {
        let mut r = Vec::new();
        let words = 3 + params.len();
        r.extend_from_slice(&(words as u32).to_le_bytes());
        r.extend_from_slice(&func.to_le_bytes());
        for p in params {
            r.extend_from_slice(&p.to_le_bytes());
        }
        self.max_record = self.max_record.max(words);
        self.recs.push(r);
    }

    fn rec_bytes(&mut self, func: u16, bytes: &[u8]) {
        let mut b = bytes.to_vec();
        if b.len() % 2 == 1 {
            b.push(0);
        }
        let words = 3 + b.len() / 2;
        let mut r = Vec::new();
        r.extend_from_slice(&(words as u32).to_le_bytes());
        r.extend_from_slice(&func.to_le_bytes());
        r.extend_from_slice(&b);
        self.max_record = self.max_record.max(words);
        self.recs.push(r);
    }

    fn color_words(c: Color) -> [i16; 2] {
        let [r, g, b] = c.to_rgb8();
        [(r as u16 | ((g as u16) << 8)) as i16, b as u16 as i16]
    }

    /// The lowest free object slot, as GDI assigns handles.
    fn alloc(&mut self) -> u16 {
        let idx = match self.slots.iter().position(|used| !*used) {
            Some(i) => {
                self.slots[i] = true;
                i
            }
            None => {
                self.slots.push(true);
                self.slots.len() - 1
            }
        };
        self.objects = self.objects.max(self.slots.len());
        idx as u16
    }

    fn create_pen(&mut self, stroke: Option<&Stroke>, scale: f64) -> u16 {
        let idx = self.alloc();
        match stroke {
            None => self.rec(0x02FA, &[5, 0, 0, 0, 0]),
            Some(s) => {
                let w = if s.scale_with_object {
                    s.width * scale
                } else {
                    s.width
                };
                let wt = if w <= Stroke::HAIRLINE + 1e-9 {
                    0
                } else {
                    self.tw(w).max(1)
                };
                // A dashed outline is written as its dashes, each a line
                // of its own with a solid pen (see `wmf_dashes`): a dashed
                // pen style is drawn solid once the pen is wider than a
                // pixel, and has no lengths of its own (#3741). The pen
                // takes the outline's caps so each dash ends as drawn, and
                // every pen its caps and corners (solid lines all came out
                // with round ends and corners).
                let cap: i16 = match s.cap {
                    LineCap::Butt => 0x200,
                    LineCap::Square => 0x100,
                    LineCap::Round => 0,
                };
                let join: i16 = match s.join {
                    LineJoin::Bevel => 0x1000,
                    LineJoin::Miter => 0x2000,
                    LineJoin::Round => 0,
                };
                let style = cap | join;
                let [c0, c1] = Self::color_words(s.color);
                self.rec(0x02FA, &[style, wt, wt, c0, c1]);
            }
        }
        idx
    }

    fn create_brush(&mut self, fill: Option<Color>) -> u16 {
        let idx = self.alloc();
        match fill {
            None => self.rec(0x02FC, &[1, 0, 0, 0]),
            Some(c) => {
                let [c0, c1] = Self::color_words(c);
                self.rec(0x02FC, &[0, c0, c1, 0]);
            }
        }
        idx
    }

    fn select(&mut self, idx: u16) {
        self.rec(0x012D, &[idx as i16]);
    }

    fn delete(&mut self, idx: u16) {
        if let Some(slot) = self.slots.get_mut(idx as usize) {
            *slot = false;
        }
        self.rec(0x01F0, &[idx as i16]);
    }

    /// Flattened subpaths with their closed flag.
    fn polylines(path: &BezPath) -> Vec<(Vec<Point>, bool)> {
        let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
        let mut cur: Vec<Point> = Vec::new();
        let mut closed = false;
        tracedraw_core::geometry::flatten(path, 0.05, &mut |el| match el {
            PathEl::MoveTo(p) => {
                if cur.len() >= 2 {
                    out.push((std::mem::take(&mut cur), closed));
                } else {
                    cur.clear();
                }
                closed = false;
                cur.push(p);
            }
            PathEl::LineTo(p) => cur.push(p),
            PathEl::ClosePath => closed = true,
            _ => {}
        });
        if cur.len() >= 2 {
            out.push((cur, closed));
        }
        out
    }

    fn fill_and_stroke(
        &mut self,
        path: &BezPath,
        fill: Option<Color>,
        stroke: Option<&Stroke>,
        scale: f64,
        even_odd: bool,
    ) {
        // Inside a clip frame: the part of the path inside it, its
        // outline cut where it leaves it.
        if let Some(clip) = self.clip.clone() {
            let rule = if even_odd {
                tracedraw_core::shaping::FillRule::EvenOdd
            } else {
                tracedraw_core::shaping::FillRule::NonZero
            };
            let saved = self.clip.take();
            if fill.is_some() {
                if let Some(inside) = intersect_shapes(path, &clip, rule) {
                    self.fill_and_stroke(&inside, fill, None, scale, true);
                }
            }
            if stroke.is_some() && measurable(path) && measurable(&clip) {
                let cut = tracedraw_core::shaping::cut_open(
                    path,
                    std::slice::from_ref(&clip),
                    tracedraw_core::shaping::Keep::Inside,
                );
                self.fill_and_stroke(&cut, None, stroke, scale, even_odd);
            }
            self.clip = saved;
            return;
        }
        let polys = Self::polylines(path);
        if polys.is_empty() {
            return;
        }
        if let Some(c) = fill {
            self.rec(0x0106, &[if even_odd { 1 } else { 2 }]);
            let b = self.create_brush(Some(c));
            let p = self.create_pen(None, 1.0);
            self.select(b);
            self.select(p);
            let closed: Vec<&(Vec<Point>, bool)> =
                polys.iter().filter(|(pts, _)| pts.len() >= 3).collect();
            let mut params: Vec<i16> = vec![closed.len() as i16];
            for (pts, _) in &closed {
                params.push(pts.len().min(65535) as i16);
            }
            for (pts, _) in &closed {
                for q in pts.iter().take(65535) {
                    let (x, y) = self.pt(*q);
                    params.push(x);
                    params.push(y);
                }
            }
            if !closed.is_empty() {
                self.rec(0x0538, &params);
            }
            self.delete(p);
            self.delete(b);
        }
        if let Some(s) = stroke {
            // Dashes written as one solid line when the export asks so.
            let solid;
            let s = if self.solid_dashes && !s.dash.is_empty() {
                solid = Stroke {
                    dash: Vec::new(),
                    ..s.clone()
                };
                &solid
            } else {
                s
            };
            let dashed = wmf_dashes(path, s, scale);
            let polys = match &dashed {
                Some(d) => Self::polylines(d),
                None => polys,
            };
            let p = self.create_pen(Some(s), scale);
            self.select(p);
            for (pts, closed) in &polys {
                let mut params: Vec<i16> = Vec::new();
                let mut all: Vec<Point> = pts.clone();
                if *closed {
                    all.push(pts[0]);
                }
                params.push(all.len().min(65535) as i16);
                for q in all.iter().take(65535) {
                    let (x, y) = self.pt(*q);
                    params.push(x);
                    params.push(y);
                }
                self.rec(0x0325, &params);
            }
            self.delete(p);
        }
    }

    fn text(
        &mut self,
        shape: &Shape,
        transform: Affine,
        spans: &[TextSpan],
        origin: Point,
        align: TextAlign,
    ) {
        let Some(first) = spans.first() else {
            return;
        };
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let c = transform.as_coeffs();
        let scale = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
        let rot_deg = c[1].atan2(c[0]).to_degrees();
        let em_mm = first.size_pt * PT_MM * scale;
        let color = match &shape.fill {
            Fill::Solid(col) => *col,
            Fill::Fountain(f) => f.first_color(),
            _ => Color::BLACK,
        };
        let Some((charset, enc)) = pick_wmf_charset(spans) else {
            return;
        };
        // LOGFONT: height, width, escapement, orientation, weight, italic,
        // underline, strikeout, charset, out/clip precision, quality,
        // pitch, face name (32 bytes).
        let mut lf = Vec::new();
        // The height is the em negated; `tw` clamps a size that is not
        // a number to the ends of the range, and the smallest value has
        // no negation, so the em is clamped to the positive half first.
        lf.extend_from_slice(&(-self.tw(em_mm.clamp(0.0, 1e6))).to_le_bytes());
        lf.extend_from_slice(&0i16.to_le_bytes());
        lf.extend_from_slice(&((rot_deg * 10.0).round() as i16).to_le_bytes());
        lf.extend_from_slice(&((rot_deg * 10.0).round() as i16).to_le_bytes());
        lf.extend_from_slice(&(if first.bold { 700i16 } else { 400 }).to_le_bytes());
        lf.push(first.italic as u8);
        lf.push(u8::from(first.underline.is_on()));
        lf.push(u8::from(first.strikethrough.is_on()));
        lf.extend_from_slice(&[charset, 0, 0, 0, 0]);
        let family = drawn_family(&first.font_family);
        let (face_cow, _, _) = enc.encode(&family);
        let mut face: Vec<u8> = face_cow.iter().copied().take(31).collect();
        face.resize(32, 0);
        lf.extend_from_slice(&face);
        let f = self.alloc();
        self.rec_bytes(0x02FB, &lf);
        self.select(f);
        let [c0, c1] = Self::color_words(color);
        self.rec(0x0209, &[c0, c1]);
        let ta: i16 = 24
            | match align {
                TextAlign::Center => 6,
                TextAlign::Right => 2,
                _ => 0,
            };
        self.rec(0x012E, &[ta]);
        let line_h = em_mm * 1.2;
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let local = Point::new(origin.x, origin.y - i as f64 * line_h / scale.max(1e-9));
            let (x, y) = self.pt(transform * local);
            let (encoded, _, _) = enc.encode(line);
            let bytes: Vec<u8> = encoded.into_owned();
            let mut body = Vec::new();
            body.extend_from_slice(&y.to_le_bytes());
            body.extend_from_slice(&x.to_le_bytes());
            body.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            body.extend_from_slice(&0u16.to_le_bytes());
            body.extend_from_slice(&bytes);
            self.rec_bytes(0x0A32, &body);
        }
        self.delete(f);
    }

    /// Clip what follows to `clip` (page space, nonzero), as far as WMF
    /// clipping goes: the clip's box, less what lies outside the clip in
    /// bands across it (at most a few hundred, a band the height of the
    /// clip's units when it is small); a band the same as the one above
    /// it joins it (#6600).
    fn clip_to(&mut self, clip: &BezPath) {
        let b = clip.bounding_box();
        if !(b.width() > 0.0 && b.height() > 0.0) {
            return;
        }
        let (left, top) = self.pt(Point::new(b.x0, b.y1));
        let (right, bottom) = self.pt(Point::new(b.x1, b.y0));
        self.rec(0x0416, &[bottom, right, top, left]);
        let mut edges: Vec<(Point, Point)> = Vec::new();
        let mut start = Point::ZERO;
        let mut last = Point::ZERO;
        kurbo::flatten(clip, 0.02, |el| match el {
            kurbo::PathEl::MoveTo(p) => {
                if last != start {
                    edges.push((last, start));
                }
                start = p;
                last = p;
            }
            kurbo::PathEl::LineTo(p) => {
                edges.push((last, p));
                last = p;
            }
            kurbo::PathEl::ClosePath => {
                if last != start {
                    edges.push((last, start));
                }
                last = start;
            }
            _ => {}
        });
        if last != start {
            edges.push((last, start));
        }
        let units = i32::from(bottom) - i32::from(top);
        let band = (units / 400).max(1);
        let mm_per_unit = 25.4 / f64::from(self.upi);
        // A band's spans left out, from its top to its bottom.
        type Band = (Vec<(i16, i16)>, i32, i32);
        let mut held: Option<Band> = None;
        let mut out: Vec<[i16; 4]> = Vec::new();
        let flush = |held: Option<Band>, out: &mut Vec<[i16; 4]>| {
            if let Some((spans, t, b)) = held {
                for (l, r) in spans {
                    out.push([b as i16, r, t as i16, l]);
                }
            }
        };
        let mut y = i32::from(top);
        while y < i32::from(bottom) {
            let y1 = (y + band).min(i32::from(bottom));
            let mid = self.page_h - (f64::from(y + y1) / 2.0) * mm_per_unit;
            // Where the band's middle crosses the clip, with the way each
            // edge goes, left to right.
            let mut cross: Vec<(f64, i32)> = edges
                .iter()
                .filter_map(|&(a, c)| {
                    let (lo, hi, dir) = if a.y < c.y { (a, c, 1) } else { (c, a, -1) };
                    (lo.y <= mid && mid < hi.y)
                        .then(|| (lo.x + (mid - lo.y) / (hi.y - lo.y) * (hi.x - lo.x), dir))
                })
                .collect();
            cross.sort_by(|p, q| p.0.total_cmp(&q.0));
            let mut spans: Vec<(i16, i16)> = Vec::new();
            let mut from = b.x0;
            let mut winding = 0;
            for (x, dir) in cross {
                let was = winding != 0;
                winding += dir;
                if !was && winding != 0 {
                    if x > from {
                        spans.push((self.tw(from), self.tw(x)));
                    }
                } else if was && winding == 0 {
                    from = x;
                }
            }
            if winding == 0 && b.x1 > from {
                spans.push((self.tw(from), self.tw(b.x1)));
            }
            spans.retain(|(l, r)| r > l);
            match &mut held {
                Some((same, _, b)) if *same == spans => *b = y1,
                _ => {
                    flush(held.take(), &mut out);
                    held = Some((spans, y, y1));
                }
            }
            y = y1;
        }
        flush(held, &mut out);
        for r in out {
            self.rec(0x0415, &r);
        }
    }

    fn bitmap(&mut self, transform: Affine, rect: Rect, png: &[u8]) {
        let Ok(pm) = tiny_skia::Pixmap::decode_png(png) else {
            return;
        };
        let (w, h) = (pm.width(), pm.height());
        if w == 0 || h == 0 {
            return;
        }
        // No world transforms in WMF: the image fills its page bounds.
        let b = (transform * rect.to_path(0.01)).bounding_box();
        let (x0, y0) = self.pt(Point::new(b.x0, b.y1));
        let (x1, y1) = self.pt(Point::new(b.x1, b.y0));
        let mut body = Vec::new();
        body.extend_from_slice(&0x00CC0020u32.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        // A picture placed out of the 16-bit sheet has its far corners at
        // the two ends of it.
        let (high, wide) = (y1.saturating_sub(y0), x1.saturating_sub(x0));
        for v in [h as i16, w as i16, 0, 0, high, wide, y0, x0] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        let mut bmi = Vec::new();
        push_i32(&mut bmi, 40);
        push_i32(&mut bmi, w as i32);
        push_i32(&mut bmi, h as i32);
        bmi.extend_from_slice(&1u16.to_le_bytes());
        bmi.extend_from_slice(&32u16.to_le_bytes());
        push_i32(&mut bmi, 0);
        push_i32(&mut bmi, (w * h * 4) as i32);
        for _ in 0..4 {
            push_i32(&mut bmi, 0);
        }
        body.extend_from_slice(&bmi);
        for row in (0..h).rev() {
            for x in 0..w {
                let p = pm.pixels()[(row * w + x) as usize].demultiply();
                body.extend_from_slice(&[p.blue(), p.green(), p.red(), p.alpha()]);
            }
        }
        self.rec_bytes(0x0F43, &body);
    }

    fn shape(&mut self, shape: &Shape, parent: Affine) {
        // Bitmap effects on a vector object: its picture in its place.
        if let Some(pic) = shape.drawn_as() {
            return self.shape(&pic, parent);
        }
        if !shape.visible {
            return;
        }
        if !shape.effects.is_empty() {
            let ev = tracedraw_core::live::evaluate(shape);
            for s in ev
                .below
                .iter()
                .chain(std::iter::once(&ev.main))
                .chain(ev.above.iter())
            {
                let mut s = s.clone();
                s.effects.clear();
                self.shape(&s, parent);
            }
            return;
        }
        let transform = parent * shape.transform;
        let c = transform.as_coeffs();
        let scale = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
        match &shape.kind {
            ShapeKind::Group { children } => {
                for ch in children {
                    self.shape(ch, transform);
                }
            }
            ShapeKind::Table(_) | ShapeKind::SymbolInstance { .. } => {
                for ch in shape.expand(self.symbols) {
                    self.shape(&ch, transform);
                }
            }
            ShapeKind::ClipFrame { frame, contents } => {
                // The frame's own fill beneath the contents, its outline
                // over them.
                if !matches!(frame.fill, Fill::None) {
                    let mut fill_only = (**frame).clone();
                    fill_only.stroke = None;
                    self.shape(&fill_only, transform);
                }
                // The contents cut to the frame as shapes, inside any frame
                // around it too: they went out whole, spilling past it.
                let frame_path = transform * frame.local_path();
                let even_odd = tracedraw_core::shaping::FillRule::EvenOdd;
                let clip = match &self.clip {
                    Some(outer) => intersect_shapes(&frame_path, outer, even_odd),
                    None => intersect_shapes(&frame_path, &frame_path, even_odd),
                }
                .unwrap_or_default();
                let outer = self.clip.replace(clip);
                for ch in contents {
                    self.shape(ch, transform);
                }
                self.clip = outer;
                let mut f = (**frame).clone();
                f.fill = Fill::None;
                self.shape(&f, transform);
            }
            ShapeKind::Text {
                spans,
                origin,
                align,
                ..
            } if text_within(shape, transform, self.clip.as_ref())
                && text_as_records(shape, transform)
                && pick_wmf_charset(spans).is_some() =>
            {
                self.text(shape, transform, spans, *origin, *align)
            }
            ShapeKind::Bitmap { rect, png, .. } => {
                // A picture in a clip frame is cut to the frame: WMF has
                // no clip paths, so the frame's box is the clip less the
                // bands of it the frame leaves out (#6600: the whole
                // picture went out).
                let clip = self.clip.clone();
                if let Some(c) = &clip {
                    self.rec(0x001E, &[]);
                    self.clip_to(c);
                }
                self.bitmap(transform, *rect, png);
                if clip.is_some() {
                    self.rec(0x0127, &[-1]);
                }
                if let Some(st) = &shape.stroke {
                    let path = transform * shape.local_path();
                    self.fill_and_stroke(&path, None, Some(st), scale, true);
                }
            }
            _ => {
                // Text whose characters have looks of their own: each
                // look drawn as curves.
                if let Some(parts) = shape.text_parts() {
                    for part in &parts {
                        self.shape(part, parent);
                    }
                    return;
                }
                let path = transform * shape.local_path();
                // As drawn: curves even-odd, text and nonzero curves
                // nonzero (#3224).
                let even_odd = shape.fill_rule != tracedraw_core::shaping::FillRule::NonZero
                    && (shape
                        .data
                        .iter()
                        .any(|(k, v)| k == "fill.rule" && v == "evenodd")
                        || !matches!(shape.kind, ShapeKind::Text { .. }));
                let fill = match &shape.fill {
                    Fill::None => None,
                    other => other.preview_color().or(Some(Color::Gray { v: 0.5 })),
                };
                // An unfilled line with arrowheads ends under them (#2981).
                let path = shape
                    .stroke
                    .as_ref()
                    .filter(|_| fill.is_none())
                    .and_then(|s| tracedraw_core::arrowhead_stroke_path(&shape.page_path(), s))
                    .map(|cut| parent * cut)
                    .unwrap_or(path);
                if let Fill::Fountain(f) = &shape.fill {
                    // A fountain as bands of its colours, as in the EMF;
                    // it went out as one flat colour.
                    for (piece, color) in fountain_bands(&path, f, even_odd) {
                        self.fill_and_stroke(&piece, Some(color), None, 1.0, true);
                    }
                    self.fill_and_stroke(&path, None, shape.stroke.as_ref(), scale, even_odd);
                } else {
                    self.fill_and_stroke(&path, fill, shape.stroke.as_ref(), scale, even_odd);
                }
                if let Some(st) = &shape.stroke {
                    for head in tracedraw_core::style::arrowhead_paths(&shape.page_path(), st) {
                        self.fill_and_stroke(&(parent * head), Some(st.color), None, 1.0, false);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod wmf_export_tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, Document};

    /// The records of a WMF body (after the two headers): function and
    /// parameter words.
    fn wmf_records(wmf: &[u8]) -> Vec<(u16, Vec<i16>)> {
        let mut out = Vec::new();
        let mut i = 40;
        while i + 6 <= wmf.len() {
            let words = u32::from_le_bytes([wmf[i], wmf[i + 1], wmf[i + 2], wmf[i + 3]]) as usize;
            let func = u16::from_le_bytes([wmf[i + 4], wmf[i + 5]]);
            let params = (0..words.saturating_sub(3))
                .map(|k| i16::from_le_bytes([wmf[i + 6 + 2 * k], wmf[i + 7 + 2 * k]]))
                .collect();
            out.push((func, params));
            if words < 3 {
                break;
            }
            i += words * 2;
        }
        out
    }

    /// A dashed outline goes out as its dashes, each a line drawn with a
    /// solid pen: a dashed pen style is drawn solid once the pen is
    /// wider than a pixel, so placed in a document the line came out
    /// continuous (#3741).
    #[test]
    fn a_dashed_outline_is_written_as_its_dashes() {
        let mut doc = Document::new("t", Size::new(120.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 25.0));
        path.line_to((110.0, 25.0));
        let mut line = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        let mut st = Stroke::new(Color::BLACK, 1.0);
        st.cap = LineCap::Butt;
        st.dash = vec![4.0, 2.0];
        line.stroke = Some(st);
        line.fill = Fill::None;
        doc.pages[0].layers[0].shapes.push(line);
        doc.set_ids(ids);
        let recs = wmf_records(&page_to_wmf(&doc, 0));
        let pens: Vec<&Vec<i16>> = recs
            .iter()
            .filter(|(f, _)| *f == 0x02FA)
            .map(|(_, p)| p)
            .collect();
        assert_eq!(pens.len(), 1, "{pens:?}");
        // Solid, flat ends, mitred corners, 1 mm wide (57 twips).
        assert_eq!(pens[0][0], 0x2200);
        assert_eq!(pens[0][1], 57);
        let mut lines: Vec<&Vec<i16>> = recs
            .iter()
            .filter(|(f, _)| *f == 0x0325)
            .map(|(_, p)| p)
            .collect();
        lines.sort_by_key(|p| p[1]);
        // 100 mm at 4 mm on and 2 mm off: 17 dashes.
        assert_eq!(lines.len(), 17);
        let tw = |mm: f64| (mm / 25.4 * 1440.0).round() as i16;
        let first = lines[0];
        assert_eq!((first[1], first[first.len() - 2]), (tw(10.0), tw(14.0)));
        let second = lines[1];
        assert_eq!(second[1], tw(16.0));
    }

    /// With Dashes as Solid Lines, the dashed outline goes out as one
    /// line with a solid pen (#3819).
    #[test]
    fn dashes_can_be_written_as_solid_lines() {
        let mut doc = Document::new("t", Size::new(120.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 25.0));
        path.line_to((110.0, 25.0));
        let mut line = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        let mut st = Stroke::new(Color::BLACK, 1.0);
        st.cap = LineCap::Butt;
        st.dash = vec![4.0, 2.0];
        line.stroke = Some(st);
        line.fill = Fill::None;
        doc.pages[0].layers[0].shapes.push(line);
        doc.set_ids(ids);
        let opts = WmfOptions { solid_dashes: true };
        let recs = wmf_records(&page_to_wmf_with(&doc, 0, &opts));
        let lines = recs.iter().filter(|(f, _)| *f == 0x0325).count();
        assert_eq!(lines, 1);
        let pen = recs.iter().find(|(f, _)| *f == 0x02FA).map(|(_, p)| p[0]);
        // A solid pen (with the line's flat ends and mitred corners).
        assert_eq!(pen, Some(0x2200), "a solid pen");
    }

    /// A picture inside an elliptical clip frame goes out clipped to the
    /// frame: the frame's box, less what lies outside the ellipse, with
    /// the clip given back before the next picture (#6600: the whole
    /// picture went out).
    #[test]
    fn a_picture_in_a_clip_frame_is_clipped_to_the_frame() {
        let mut doc = Document::new("t", Size::new(120.0, 80.0));
        let mut ids = doc.ids().clone();
        let mut frame = Shape::new(
            ids.shape(),
            ShapeKind::Ellipse {
                rect: Rect::new(40.0, 20.0, 80.0, 60.0),
                arc: None,
            },
        );
        frame.fill = Fill::None;
        frame.stroke = None;
        let png = crate::svg::encode_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
        let picture = |id, rect| {
            let mut b = Shape::new(
                id,
                ShapeKind::Bitmap {
                    rect,
                    width_px: 2,
                    height_px: 1,
                    png: png.clone().into(),
                    fx: None,
                },
            );
            b.fill = Fill::None;
            b.stroke = None;
            b
        };
        let inside = picture(ids.shape(), Rect::new(0.0, 0.0, 120.0, 80.0));
        let clip = Shape::new(
            ids.shape(),
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![inside],
            },
        );
        let after = picture(ids.shape(), Rect::new(90.0, 65.0, 110.0, 75.0));
        doc.pages[0].layers[0].shapes.extend([clip, after]);
        doc.set_ids(ids);
        let wmf = page_to_wmf(&doc, 0);
        let recs = wmf_records(&wmf);
        let funcs: Vec<u16> = recs.iter().map(|(f, _)| *f).collect();
        let save = funcs.iter().position(|&f| f == 0x001E).expect("SaveDC");
        let dibs: Vec<usize> = (0..funcs.len()).filter(|&i| funcs[i] == 0x0F43).collect();
        assert_eq!(dibs.len(), 2, "{funcs:x?}");
        let restore = funcs.iter().position(|&f| f == 0x0127).expect("RestoreDC");
        assert!(
            save < dibs[0] && dibs[0] < restore && restore < dibs[1],
            "{funcs:x?}"
        );
        assert_eq!(funcs.iter().filter(|&&f| f == 0x001E).count(), 1);
        // The frame's box, in twips from the top left of the page.
        let upi = f64::from(wmf_units_per_inch(120.0, 80.0));
        let tw = |mm: f64| (mm / 25.4 * upi).round() as i16;
        let boxed = recs
            .iter()
            .find(|(f, _)| *f == 0x0416)
            .map(|(_, p)| p.clone())
            .expect("IntersectClipRect");
        assert_eq!(boxed, vec![tw(60.0), tw(80.0), tw(20.0), tw(40.0)]);
        // Left out: the corners of the box; kept: the middle and the
        // ends of the ellipse's axes.
        let excluded: Vec<[i16; 4]> = recs[save..dibs[0]]
            .iter()
            .filter(|(f, _)| *f == 0x0415)
            .map(|(_, p)| [p[0], p[1], p[2], p[3]])
            .collect();
        assert!(
            !excluded.is_empty() && excluded.len() < 1000,
            "{}",
            excluded.len()
        );
        let out = |x: f64, y: f64| {
            let (x, y) = (tw(x), tw(80.0 - y));
            excluded
                .iter()
                .any(|&[b, r, t, l]| l <= x && x < r && t <= y && y < b)
        };
        for (x, y) in [(41.0, 21.0), (79.0, 21.0), (41.0, 59.0), (79.0, 59.0)] {
            assert!(out(x, y), "corner {x} {y} kept");
        }
        for (x, y) in [
            (60.0, 40.0),
            (41.0, 40.0),
            (79.0, 40.0),
            (60.0, 21.0),
            (60.0, 59.0),
        ] {
            assert!(!out(x, y), "{x} {y} left out");
        }
    }

    /// The contents of a clip frame are cut to it: they went out whole,
    /// spilling past the frame.
    #[test]
    fn clip_frame_contents_are_cut_to_the_frame() {
        let mut doc = Document::new("t", Size::new(120.0, 80.0));
        let mut ids = doc.ids().clone();
        let mut frame = Shape::new(
            ids.shape(),
            ShapeKind::Ellipse {
                rect: Rect::new(40.0, 20.0, 80.0, 60.0),
                arc: None,
            },
        );
        frame.fill = Fill::None;
        frame.stroke = None;
        let mut big = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 120.0, 80.0),
                radius: 0.0,
                corners: None,
            },
        );
        big.fill = Fill::Solid(Color::rgb8(200, 0, 0));
        big.stroke = None;
        let clip = Shape::new(
            ids.shape(),
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![big],
            },
        );
        doc.pages[0].layers[0].shapes.push(clip);
        doc.set_ids(ids);
        let mut ids = IdSource::default();
        let imp = parse(&page_to_wmf(&doc, 0), &mut ids).expect("wmf");
        assert!(!imp.shapes.is_empty());
        for s in &imp.shapes {
            let b = s.bounds();
            assert!(
                b.x0 > 39.0 && b.y0 > 19.0 && b.x1 < 81.0 && b.y1 < 61.0,
                "{b:?}"
            );
        }
    }

    /// Solid lines keep their ends and corners through a WMF: the pen
    /// style carried them only for dashes and the reader took none.
    #[test]
    fn line_ends_and_corners_come_back() {
        for (cap, join) in [
            (LineCap::Butt, LineJoin::Miter),
            (LineCap::Square, LineJoin::Bevel),
            (LineCap::Round, LineJoin::Round),
        ] {
            let mut doc = Document::new("t", Size::new(120.0, 50.0));
            let mut ids = doc.ids().clone();
            let mut path = tracedraw_core::geometry::BezPath::new();
            path.move_to((10.0, 10.0));
            path.line_to((60.0, 40.0));
            path.line_to((110.0, 10.0));
            let mut line = Shape::new(
                ids.shape(),
                ShapeKind::Path {
                    path,
                    closed: false,
                },
            );
            let mut st = Stroke::new(Color::BLACK, 3.0);
            st.cap = cap;
            st.join = join;
            line.stroke = Some(st);
            line.fill = Fill::None;
            doc.pages[0].layers[0].shapes.push(line);
            doc.set_ids(ids);
            let mut ids = IdSource::default();
            let imp = parse(&page_to_wmf(&doc, 0), &mut ids).expect("wmf");
            assert_eq!(imp.shapes.len(), 1);
            let st = imp.shapes[0].stroke.as_ref().expect("outline");
            assert_eq!((st.cap, st.join), (cap, join));
        }
    }

    /// A solid outline stays one line with a solid pen.
    #[test]
    fn a_solid_outline_stays_one_line() {
        let mut doc = Document::new("t", Size::new(120.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 25.0));
        path.line_to((110.0, 25.0));
        let mut line = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        line.stroke = Some(Stroke::new(Color::BLACK, 1.0));
        line.fill = Fill::None;
        doc.pages[0].layers[0].shapes.push(line);
        doc.set_ids(ids);
        let recs = wmf_records(&page_to_wmf(&doc, 0));
        assert_eq!(recs.iter().filter(|(f, _)| *f == 0x0325).count(), 1);
        let pen = recs.iter().find(|(f, _)| *f == 0x02FA).map(|(_, p)| p[0]);
        // Solid (style 0), with the line's flat ends and mitred corners.
        assert_eq!(pen, Some(0x2200));
    }

    /// The export maps its twips onto the frame (MM_ANISOTROPIC), so
    /// programs that place it (Word, PowerPoint) show the whole page
    /// rather than its top left corner at one twip a pixel (#3246).
    #[test]
    fn wmf_export_is_anisotropic() {
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let wmf = page_to_wmf(&doc, 0);
        // The first record after the placeable (22) and standard (18)
        // headers: SETMAPMODE MM_ANISOTROPIC.
        assert_eq!(&wmf[40..48], &[4, 0, 0, 0, 0x03, 0x01, 8, 0]);
    }

    /// A drawing with coordinates that are not numbers (a division by
    /// zero somewhere, an import with a number too large to hold) still
    /// exports as a metafile: the text height, page size, places,
    /// outline widths and sizes are clamped to what the records hold.
    /// The LOGFONT height is the em negated, and a text size of minus
    /// infinity clamped to the smallest value a record holds overflowed
    /// when negated, so the export panicked.
    #[test]
    fn export_of_a_drawing_with_infinite_coordinates_does_not_panic() {
        for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let mut doc = Document::new("t", Size::new(bad, 50.0));
            let mut ids = doc.ids().clone();
            let mut r = Shape::new(
                ids.shape(),
                ShapeKind::Rect {
                    rect: Rect::new(10.0, 10.0, bad, 20.0),
                    radius: bad,
                    corners: None,
                },
            );
            r.fill = Fill::Solid(Color::rgb8(0, 0, 255));
            r.stroke = Some(Stroke::new(Color::rgb8(255, 0, 0), bad));
            r.transform = Affine::new([1.0, 0.0, 0.0, 1.0, bad, 0.0]);
            let mut t = Shape::new(
                ids.shape(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new("Hi", "Arial", bad)],
                    origin: Point::new(bad, 40.0),
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            );
            t.fill = Fill::Solid(Color::rgb8(0, 128, 0));
            // Not outlined: an outlined text goes in as curves.
            t.stroke = None;
            let mut e = Shape::new(
                ids.shape(),
                ShapeKind::Ellipse {
                    rect: Rect::new(60.0, 5.0, 90.0, bad),
                    arc: None,
                },
            );
            e.fill = Fill::Fountain(tracedraw_core::Fountain::two(
                tracedraw_core::style::FountainKind::Radial,
                Color::BLACK,
                Color::WHITE,
                0.0,
            ));
            let mut path = tracedraw_core::geometry::BezPath::new();
            path.move_to((0.0, 0.0));
            path.line_to((bad, 10.0));
            path.curve_to((5.0, bad), (bad, bad), (20.0, 20.0));
            path.close_path();
            let mut p = Shape::new(ids.shape(), ShapeKind::Path { path, closed: true });
            p.stroke = Some(Stroke::new(Color::BLACK, 1.0));
            doc.pages[0].layers[0].shapes.extend([r, t, e, p]);
            doc.set_ids(ids);
            let emf = page_to_emf(&doc, 0);
            assert!(is_emf(&emf));
            let wmf = page_to_wmf(&doc, 0);
            assert!(is_wmf(&wmf));
        }
    }

    /// A curve fills even-odd and a nonzero curve nonzero, in the WMF
    /// as on screen, and the reader takes WINDING mode back as the
    /// nonzero rule (#3224).
    #[test]
    fn wmf_fill_rule_round_trips() {
        use tracedraw_core::shaping::FillRule;
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        let two_squares = || {
            let mut path = tracedraw_core::geometry::BezPath::new();
            for (x, y) in [(10.0, 10.0), (20.0, 20.0)] {
                path.move_to((x, y));
                path.line_to((x + 20.0, y));
                path.line_to((x + 20.0, y + 20.0));
                path.line_to((x, y + 20.0));
                path.close_path();
            }
            path
        };
        let mut even = Shape::new(
            ids.shape(),
            ShapeKind::Path {
                path: two_squares(),
                closed: true,
            },
        );
        even.fill = Fill::Solid(Color::BLACK);
        even.stroke = None;
        let mut nonzero = even.clone();
        nonzero.id = ids.shape();
        nonzero.fill_rule = FillRule::NonZero;
        doc.pages[0].layers[0].shapes.extend([even, nonzero]);
        doc.set_ids(ids);
        let wmf = page_to_wmf(&doc, 0);
        let mut ids = IdSource::default();
        let back = parse(&wmf, &mut ids).expect("parse");
        let filled: Vec<&Shape> = back
            .shapes
            .iter()
            .filter(|s| !matches!(s.fill, Fill::None))
            .collect();
        assert_eq!(filled.len(), 2, "{:?}", back.warnings);
        assert_eq!(filled[0].fill_rule, FillRule::EvenOdd);
        assert!(filled[0]
            .data
            .iter()
            .any(|(k, v)| k == "fill.rule" && v == "evenodd"));
        assert_eq!(filled[1].fill_rule, FillRule::NonZero);
    }

    #[test]
    fn wmf_export_round_trips_through_the_reader() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        let mut r = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        r.fill = Fill::Solid(Color::rgb8(0, 0, 255));
        r.stroke = Some(Stroke::new(Color::rgb8(255, 0, 0), 2.0));
        let mut t = Shape::new(
            ids.shape(),
            ShapeKind::Text {
                spans: vec![TextSpan::new("Hi", "Arial", 36.0)],
                origin: Point::new(50.0, 40.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            },
        );
        t.fill = Fill::Solid(Color::rgb8(0, 128, 0));
        // Not outlined: an outlined text goes in as curves.
        t.stroke = None;
        let png = crate::svg::encode_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
        let mut b = Shape::new(
            ids.shape(),
            ShapeKind::Bitmap {
                rect: Rect::new(60.0, 5.0, 90.0, 25.0),
                width_px: 2,
                height_px: 1,
                png: png.into(),
                fx: None,
            },
        );
        b.fill = Fill::None;
        b.stroke = None;
        doc.pages[0].layers[0].shapes.extend([r, t, b]);
        doc.set_ids(ids);
        let bytes = page_to_wmf(&doc, 0);
        assert!(is_wmf(&bytes));
        let mut ids2 = IdSource::default();
        let imp = parse(&bytes, &mut ids2).expect("re-read");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        assert!((imp.size.width - 100.0).abs() < 0.05 && (imp.size.height - 50.0).abs() < 0.05);
        // Fill polygon, outline polyline, text, bitmap.
        let kinds: Vec<String> = imp
            .shapes
            .iter()
            .map(|s| format!("{:?}", std::mem::discriminant(&s.kind)))
            .collect();
        assert_eq!(imp.shapes.len(), 4, "{kinds:?} {:?}", imp.warnings);
        let fb = imp.shapes[0].bounds();
        assert!(
            (fb.x0 - 10.0).abs() < 0.05 && (fb.y1 - 20.0).abs() < 0.05,
            "{fb:?}"
        );
        assert_eq!(imp.shapes[0].fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        let st = imp.shapes[1].stroke.as_ref().expect("stroke");
        assert_eq!(st.color, Color::rgb8(255, 0, 0));
        assert!((st.width - 2.0).abs() < 0.05, "{}", st.width);
        match &imp.shapes[2].kind {
            ShapeKind::Text { spans, .. } => {
                assert_eq!(spans[0].text, "Hi");
                assert!(
                    (spans[0].size_pt - 36.0).abs() < 0.2,
                    "{}",
                    spans[0].size_pt
                );
            }
            k => panic!("{k:?}"),
        }
        let o = imp.shapes[2].transform * Point::ZERO;
        assert!(
            (o.x - 50.0).abs() < 0.05 && (o.y - 40.0).abs() < 0.05,
            "{o:?}"
        );
        let bb = imp.shapes[3].bounds();
        assert!(
            (bb.x0 - 60.0).abs() < 0.05 && (bb.y1 - 25.0).abs() < 0.05,
            "{bb:?}"
        );
        match &imp.shapes[3].kind {
            ShapeKind::Bitmap { png, .. } => {
                let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
                assert_eq!(pm.pixels()[0].red(), 255);
                assert_eq!(pm.pixels()[1].blue(), 255);
            }
            k => panic!("{k:?}"),
        }
    }

    /// A picture reaching far past both sides of the sheet (a damaged
    /// file) is still written: its size went past what 16 bits hold.
    #[test]
    fn a_picture_wider_than_the_sheet_is_written_to_wmf() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let mut ids = doc.ids().clone();
        let png = crate::svg::encode_png(1, 1, &[255, 0, 0, 255]);
        let mut b = Shape::new(
            ids.shape(),
            ShapeKind::Bitmap {
                rect: Rect::new(-1e9, -1e9, 1e9, 1e9),
                width_px: 1,
                height_px: 1,
                png: png.into(),
                fx: None,
            },
        );
        b.fill = Fill::None;
        b.stroke = None;
        doc.pages[0].layers[0].shapes.push(b);
        doc.set_ids(ids);
        let bytes = page_to_wmf(&doc, 0);
        assert!(bytes.len() > 22);
    }

    #[test]
    fn a_wide_page_keeps_its_right_side_in_wmf() {
        // A 610 mm banner used to be cut at 32767 twips (578 mm).
        let mut doc = Document::new("t", Size::new(610.0, 142.0));
        let mut ids = doc.ids().clone();
        let mut r = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(580.0, 100.0, 600.0, 130.0),
                radius: 0.0,
                corners: None,
            },
        );
        r.fill = Fill::Solid(Color::rgb8(0, 0, 255));
        r.stroke = None;
        doc.pages[0].layers[0].shapes.push(r);
        doc.set_ids(ids);
        let bytes = page_to_wmf(&doc, 0);
        let mut ids2 = IdSource::default();
        let imp = parse(&bytes, &mut ids2).expect("re-read");
        assert!(
            (imp.size.width - 610.0).abs() < 0.5 && (imp.size.height - 142.0).abs() < 0.5,
            "{:?}",
            imp.size
        );
        assert_eq!(imp.shapes.len(), 1);
        let b = imp.shapes[0].bounds();
        assert!(
            (b.x0 - 580.0).abs() < 0.5 && (b.x1 - 600.0).abs() < 0.5 && (b.y1 - 130.0).abs() < 0.5,
            "{b:?}"
        );
        // A small page keeps the usual 1440 units per inch.
        assert_eq!(wmf_units_per_inch(100.0, 50.0), 1440);
    }

    /// #3818: a text whose font is not installed names in the WMF and
    /// EMF the font that drew it here, so a word processor showing the
    /// file uses that one instead of its own stand-in.
    #[test]
    fn metafiles_name_the_font_that_draws_a_missing_one() {
        let missing = "No Such Face 3818";
        let mut doc = Document::new("t", Size::new(120.0, 40.0));
        let mut ids = doc.ids().clone();
        let mut t = Shape::new(
            ids.shape(),
            ShapeKind::Text {
                spans: vec![TextSpan::new("Missing", missing, 12.0)],
                origin: Point::new(10.0, 20.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            },
        );
        t.fill = Fill::Solid(Color::BLACK);
        t.stroke = None;
        doc.pages[0].layers[0].shapes.push(t);
        doc.set_ids(ids);
        let drawn = tracedraw_text::fonts().substitute(missing);
        let want = drawn.clone().unwrap_or_else(|| missing.to_string());
        for file in [page_to_wmf(&doc, 0), page_to_emf(&doc, 0)] {
            let mut ids2 = IdSource::default();
            let imp = parse(&file, &mut ids2).expect("parses");
            match &imp.shapes[0].kind {
                ShapeKind::Text { spans, .. } => assert_eq!(spans[0].font_family, want),
                other => panic!("text expected, got {other:?}"),
            }
        }
        // With a font installed here the file names another one.
        if let Some(d) = drawn {
            assert_ne!(d, missing);
        }
    }

    #[test]
    fn wmf_and_gdi_text_preserve_non_latin_scripts_without_question_marks() {
        let samples = [
            "Позиция: Бумага А4, чёрная",
            "Zażółć gęślą jaźń",
            "Příliš žluťoučký kůň",
            "Καλημέρα κόσμε",
            "İstanbul Boğazı",
            "Đà Nă\u{0303}ng, Viê\u{0323}t Nam",
            "שלום עולם",
            "مرحبا بالعالم",
            "สวัสดีชาวโลก",
            "表格数据：纸张",
            "日本語の表",
            "한국어 표 데이터",
        ];
        for sample in samples {
            let mut doc = Document::new("t", Size::new(120.0, 40.0));
            let mut ids = doc.ids().clone();
            let mut t = Shape::new(
                ids.shape(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new(sample, "Arial", 12.0)],
                    origin: Point::new(10.0, 20.0),
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            );
            t.fill = Fill::Solid(Color::BLACK);
            t.stroke = None;
            doc.pages[0].layers[0].shapes.push(t);
            doc.set_ids(ids);
            let wmf = page_to_wmf(&doc, 0);
            let mut ids2 = IdSource::default();
            let imp = parse(&wmf, &mut ids2).expect("wmf parses");
            assert_eq!(imp.shapes.len(), 1, "{sample}");
            match &imp.shapes[0].kind {
                ShapeKind::Text { spans, .. } => {
                    assert_eq!(spans[0].text, sample, "round-trip for {sample}");
                    assert!(!spans[0].text.contains('?'));
                }
                other => panic!("expected text for {sample}, got {other:?}"),
            }
        }
    }
}

#[cfg(test)]
mod clip_frame_export_tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, Document};

    /// A clip frame's own fill goes in beneath its contents, as the
    /// drawing shows it; it was left out, so the frame showed empty
    /// round its contents.
    #[test]
    fn a_clip_frames_fill_goes_in_beneath_its_contents() {
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut ids = doc.ids().clone();
        let mut frame = Shape::new(
            ids.shape(),
            ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 90.0, 90.0),
                arc: None,
            },
        );
        frame.fill = Fill::Solid(Color::rgb8(255, 255, 0));
        frame.stroke = Some(Stroke::new(Color::BLACK, 0.5));
        let mut inside = Shape::new(
            ids.shape(),
            ShapeKind::Rect {
                rect: Rect::new(50.0, 0.0, 100.0, 100.0),
                radius: 0.0,
                corners: None,
            },
        );
        inside.fill = Fill::Solid(Color::rgb8(255, 0, 0));
        inside.stroke = None;
        let mut clip = Shape::new(
            ids.shape(),
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![inside],
            },
        );
        clip.fill = Fill::None;
        clip.stroke = None;
        doc.pages[0].layers[0].shapes.push(clip);
        doc.set_ids(ids);
        fn fills(shapes: &[Shape], out: &mut Vec<Fill>) {
            for s in shapes {
                match &s.kind {
                    ShapeKind::Group { children } => fills(children, out),
                    ShapeKind::ClipFrame { contents, .. } => fills(contents, out),
                    _ if s.fill != Fill::None => out.push(s.fill.clone()),
                    _ => {}
                }
            }
        }
        for bytes in [page_to_emf(&doc, 0), page_to_wmf(&doc, 0)] {
            let mut ids2 = IdSource::default();
            let imp = parse(&bytes, &mut ids2).expect("re-read");
            let mut got = Vec::new();
            fills(&imp.shapes, &mut got);
            let yellow = got
                .iter()
                .position(|f| *f == Fill::Solid(Color::rgb8(255, 255, 0)));
            let red = got
                .iter()
                .position(|f| *f == Fill::Solid(Color::rgb8(255, 0, 0)));
            assert!(
                matches!((yellow, red), (Some(y), Some(r)) if y < r),
                "{got:?}"
            );
        }
    }
}
