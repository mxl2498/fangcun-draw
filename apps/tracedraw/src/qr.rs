//! QR code objects: a group whose children (the background and the dark
//! pixels) are made from its settings ([`QrCode`]), edited in the
//! Properties docker. Object > Insert > QR Code places one at once. See
//! docs/behavior/qr-code.md.

use crate::app::App;
use tracedraw_core::{
    document::ShapeKind,
    geometry::{BezPath, Point, Rect},
    Command, Fill, QrCode, QrKind, QrSymbol, Shape, ShapeId,
};

/// Light pixels around the code on every side (its quiet zone), in
/// pixels: enough for scanners to find the code against what lies around.
pub const QUIET: usize = 2;

/// The pixel grid of a code: `cols` by `rows` pixels, the dark ones row
/// by row from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub dark: Vec<bool>,
}

/// The pixel grid of a code of the kind `symbol` holding `payload`.
pub fn modules(payload: &str, symbol: QrSymbol) -> Result<Grid, String> {
    modules_at(payload, symbol, qrcode::EcLevel::M, 0)
}

/// The error correction level a QR code takes (#4637): the one asked
/// for; Auto takes medium, or high when room is kept for a logo so the
/// code still reads with its middle covered (#4511).
pub fn ec_level(qr: &QrCode) -> qrcode::EcLevel {
    use tracedraw_core::QrEc;
    match qr.ec {
        QrEc::Low => qrcode::EcLevel::L,
        QrEc::Medium => qrcode::EcLevel::M,
        QrEc::Quartile => qrcode::EcLevel::Q,
        QrEc::High => qrcode::EcLevel::H,
        QrEc::Auto if qr.logo_space > 0.0 => qrcode::EcLevel::H,
        QrEc::Auto => qrcode::EcLevel::M,
    }
}

/// The light margin round a code, mm (#4637): the one asked for, else
/// [`QUIET`] pixels.
pub fn quiet_mm(qr: &QrCode) -> f64 {
    match qr.margin_mm {
        Some(m) if m.is_finite() => m.clamp(0.0, 1000.0),
        _ => QUIET as f64 * qr.pixel_mm.max(0.01),
    }
}

/// The version (1 to 40) of a QR code drawn as `g`.
pub fn qr_version(g: &Grid) -> u8 {
    (g.cols.saturating_sub(17) / 4).clamp(1, 40) as u8
}

/// The pixel grid of the code `qr` draws, at its error correction level
/// ([`ec_level`]).
pub fn code_modules(qr: &QrCode) -> Result<Grid, String> {
    modules_at(&qr.payload(), qr.symbol, ec_level(qr), qr.min_version)
}

fn modules_at(
    payload: &str,
    symbol: QrSymbol,
    ec: qrcode::EcLevel,
    min_version: u8,
) -> Result<Grid, String> {
    if payload.trim().is_empty() {
        return Err(crate::i18n::tr("dialog.qr_empty"));
    }
    match symbol {
        QrSymbol::Qr => {
            // At least the version asked for, larger only when the text
            // needs more room (#4585).
            let fixed = (min_version > 0)
                .then(|| {
                    (min_version.min(40)..=40).find_map(|v| {
                        qrcode::QrCode::with_version(
                            payload.as_bytes(),
                            qrcode::Version::Normal(v as i16),
                            ec,
                        )
                        .ok()
                    })
                })
                .flatten();
            let code = match fixed {
                Some(code) => code,
                None => qrcode::QrCode::with_error_correction_level(payload.as_bytes(), ec)
                    .map_err(|e| e.to_string())?,
            };
            let n = code.width();
            let mut dark = Vec::with_capacity(n * n);
            for y in 0..n {
                for x in 0..n {
                    dark.push(code[(x, y)] == qrcode::Color::Dark);
                }
            }
            Ok(Grid {
                cols: n,
                rows: n,
                dark,
            })
        }
        // Data Matrix (#4228): the smallest square symbol that holds the
        // text, with ECC 200 error correction.
        QrSymbol::DataMatrix => {
            let code = datamatrix::DataMatrix::encode_str(
                payload,
                datamatrix::SymbolList::default().enforce_square(),
            )
            .map_err(|_| crate::i18n::tr("qr.too_long"))?;
            let bitmap = code.bitmap();
            let (cols, rows) = (bitmap.width(), bitmap.height());
            let mut dark = vec![false; cols * rows];
            for (x, y) in bitmap.pixels() {
                if x < cols && y < rows {
                    dark[y * cols + x] = true;
                }
            }
            Ok(Grid { cols, rows, dark })
        }
        // Rectangular micro QR (#4228): the shortest symbol that holds
        // the text at medium error correction.
        QrSymbol::Rmqr => {
            let code = qrcode_generator::rmqr::Encoder::new(
                qrcode_generator::rmqr::ErrorCorrection::Medium,
            )
            .encode_text(payload)
            .map_err(|_| crate::i18n::tr("qr.too_long"))?;
            let (cols, rows) = (code.width(), code.height());
            let mut dark = Vec::with_capacity(cols * rows);
            for y in 0..rows {
                for x in 0..cols {
                    dark.push(code.module(x, y).unwrap_or(false));
                }
            }
            Ok(Grid { cols, rows, dark })
        }
    }
}

/// The height of the band under a code with a [`QrFrame::Label`] frame,
/// mm: three pixels and a half (#4511).
pub fn label_band_mm(qr: &QrCode) -> f64 {
    if qr.frame == tracedraw_core::QrFrame::Label {
        qr.pixel_mm.max(0.01) * 3.5
    } else {
        0.0
    }
}

/// The places of the code's pixels kept clear for a logo (#4511): a
/// square in the middle, `logo_space` of the width wide.
pub fn logo_cells(g: &Grid, qr: &QrCode) -> Vec<bool> {
    let mut clear = vec![false; g.cols * g.rows];
    let share = qr.logo_space.clamp(0.0, 0.3);
    if share <= 0.0 {
        return clear;
    }
    let side = ((g.cols.min(g.rows) as f64) * share).round().max(1.0) as usize;
    let (x0, y0) = ((g.cols - side.min(g.cols)) / 2, (g.rows - side.min(g.rows)) / 2);
    for y in y0..(y0 + side).min(g.rows) {
        for x in x0..(x0 + side).min(g.cols) {
            clear[y * g.cols + x] = true;
        }
    }
    clear
}

/// The corners (top-left pixel) of the finder patterns, the 7 by 7
/// squares a scanner looks for: a QR code's three (#4511).
fn finders(g: &Grid, symbol: QrSymbol) -> Vec<(usize, usize)> {
    if symbol != QrSymbol::Qr || g.cols < 21 {
        return Vec::new();
    }
    vec![(0, 0), (g.cols - 7, 0), (0, g.rows - 7)]
}

/// The dark pixels drawn in the code's styles (#4511): each pixel as a
/// rounded square, a dot or a diamond, the corner squares as squares,
/// rounded squares or circles, the logo's room left clear. Square
/// pixels keep the merged outlines of [`grid_outline`].
pub fn styled_pixels_path(g: &Grid, qr: &QrCode, pixel: f64, top_left: Point) -> BezPath {
    use tracedraw_core::geometry::{Circle, RoundedRect, Shape as _};
    use tracedraw_core::{QrEyeStyle, QrModuleStyle};
    let inset = quiet_mm(qr);
    let origin = Point::new(top_left.x + inset, top_left.y - inset);
    let mut dark = g.dark.clone();
    for (i, c) in logo_cells(g, qr).into_iter().enumerate() {
        if c {
            dark[i] = false;
        }
    }
    let eyes = if qr.eye_style == QrEyeStyle::Square {
        Vec::new()
    } else {
        finders(g, qr.symbol)
    };
    for &(ex, ey) in &eyes {
        for y in ey..ey + 7 {
            for x in ex..ex + 7 {
                dark[y * g.cols + x] = false;
            }
        }
    }
    // The box of pixels (x, y) to (x + w, y + h), page space.
    let cell = |x: f64, y: f64, w: f64, h: f64| {
        Rect::new(
            origin.x + x * pixel,
            origin.y - (y + h) * pixel,
            origin.x + (x + w) * pixel,
            origin.y - y * pixel,
        )
    };
    let mut path = if qr.module_style == QrModuleStyle::Square {
        grid_outline(g.cols, g.rows, &dark, pixel, origin)
    } else {
        let mut p = BezPath::new();
        for y in 0..g.rows {
            for x in 0..g.cols {
                if !dark[y * g.cols + x] {
                    continue;
                }
                let r = cell(x as f64, y as f64, 1.0, 1.0);
                let one = match qr.module_style {
                    QrModuleStyle::Rounded => RoundedRect::from_rect(r, pixel * 0.35).to_path(0.01),
                    QrModuleStyle::Dots => Circle::new(r.center(), pixel * 0.45).to_path(0.01),
                    _ => {
                        let c = r.center();
                        let h = pixel * 0.55;
                        let mut d = BezPath::new();
                        d.move_to((c.x, c.y + h));
                        d.line_to((c.x + h, c.y));
                        d.line_to((c.x, c.y - h));
                        d.line_to((c.x - h, c.y));
                        d.close_path();
                        d
                    }
                };
                p.extend(one.elements().iter().copied());
            }
        }
        p
    };
    // A ring and its middle: the outer box, the hole turned the other
    // way, the core.
    for &(ex, ey) in &eyes {
        let (x, y) = (ex as f64, ey as f64);
        let (outer, hole, core) = (
            cell(x, y, 7.0, 7.0),
            cell(x + 1.0, y + 1.0, 5.0, 5.0),
            cell(x + 2.0, y + 2.0, 3.0, 3.0),
        );
        let parts = match qr.eye_style {
            QrEyeStyle::Circle => [
                Circle::new(outer.center(), 3.5 * pixel).to_path(0.01),
                Circle::new(hole.center(), 2.5 * pixel).to_path(0.01).reverse_subpaths(),
                Circle::new(core.center(), 1.5 * pixel).to_path(0.01),
            ],
            _ => [
                RoundedRect::from_rect(outer, 2.0 * pixel).to_path(0.01),
                RoundedRect::from_rect(hole, 1.4 * pixel).to_path(0.01).reverse_subpaths(),
                RoundedRect::from_rect(core, 0.9 * pixel).to_path(0.01),
            ],
        };
        for part in parts {
            path.extend(part.elements().iter().copied());
        }
    }
    path
}

/// A picture file's bytes as a logo for a code (#4511): read in any
/// format the app opens, kept as PNG. `None` when it cannot be read.
pub fn logo_from_bytes(bytes: &[u8]) -> Option<tracedraw_core::QrLogo> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(tracedraw_core::QrLogo {
        png: png.into(),
        width_px: w,
        height_px: h,
    })
}

/// The size of the whole object (code and quiet zone) in millimetres.
pub fn size_mm(g: &Grid, qr: &QrCode) -> (f64, f64) {
    let p = qr.pixel_mm.max(0.01);
    let q = 2.0 * quiet_mm(qr);
    (g.cols as f64 * p + q, g.rows as f64 * p + q)
}

/// The dark pixels as one path, with the object's top-left corner at
/// `top_left` (y up): the outlines of each patch of touching pixels with
/// a node only where they turn ([`grid_outline`]), the same as a merged
/// record's code, so a QR code object and the codes Data Merge makes from
/// it have the same nodes (#4502).
#[cfg(test)]
pub fn pixels_path(g: &Grid, pixel: f64, top_left: Point) -> BezPath {
    pixels_path_inset(g, pixel, QUIET as f64 * pixel, top_left)
}

/// [`pixels_path`] with the code `inset` mm in from `top_left` (its
/// margin, #4637).
pub fn pixels_path_inset(g: &Grid, pixel: f64, inset: f64, top_left: Point) -> BezPath {
    grid_outline(
        g.cols,
        g.rows,
        &g.dark,
        pixel,
        Point::new(top_left.x + inset, top_left.y - inset),
    )
}

/// The outlines of the dark pixels of a `cols` by `rows` grid (row by
/// row from the top): each patch of touching dark pixels as one outline
/// with its holes, its corners only where it turns, so a code has a few
/// nodes per patch instead of four for every pixel (#4398). One pixel is
/// `pixel` millimetres; the grid's top-left corner is at `top_left`
/// (y up). Outer outlines and holes run opposite ways, so either fill
/// rule fills the dark pixels.
pub fn grid_outline(cols: usize, rows: usize, dark: &[bool], pixel: f64, top_left: Point) -> BezPath {
    use std::collections::HashMap;
    let on = |x: i64, y: i64| {
        x >= 0
            && y >= 0
            && (x as usize) < cols
            && (y as usize) < rows
            && dark.get(y as usize * cols + x as usize).copied().unwrap_or(false)
    };
    // The edges between a dark and a light pixel, each going round its
    // dark pixel the same way (grid points, y down).
    let mut out: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
    let mut edges = 0usize;
    for y in 0..rows as i64 {
        for x in 0..cols as i64 {
            if !on(x, y) {
                continue;
            }
            let mut add = |a: (i64, i64), b: (i64, i64)| {
                out.entry(a).or_default().push(b);
                edges += 1;
            };
            if !on(x - 1, y) {
                add((x, y), (x, y + 1));
            }
            if !on(x, y + 1) {
                add((x, y + 1), (x + 1, y + 1));
            }
            if !on(x + 1, y) {
                add((x + 1, y + 1), (x + 1, y));
            }
            if !on(x, y - 1) {
                add((x + 1, y), (x, y));
            }
        }
    }
    let to_page = |(x, y): (i64, i64)| {
        Point::new(
            top_left.x + x as f64 * pixel,
            top_left.y - y as f64 * pixel,
        )
    };
    let mut starts: Vec<(i64, i64)> = out.keys().copied().collect();
    starts.sort_unstable_by_key(|&(x, y)| (y, x));
    let mut path = BezPath::new();
    for start in starts {
        while let Some(first) = out.get_mut(&start).and_then(|v| v.pop()) {
            // Walk the loop, taking the edges as they come.
            let mut pts = vec![start, first];
            let mut at = first;
            let mut guard = 0;
            while at != start && guard <= edges {
                let Some(next) = out.get_mut(&at).and_then(|v| v.pop()) else {
                    break;
                };
                pts.push(next);
                at = next;
                guard += 1;
            }
            pts.pop();
            // Only the corners: points where the outline turns.
            let n = pts.len();
            let corners: Vec<(i64, i64)> = (0..n)
                .filter(|&i| {
                    let a = pts[(i + n - 1) % n];
                    let b = pts[i];
                    let c = pts[(i + 1) % n];
                    (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) != 0
                })
                .map(|i| pts[i])
                .collect();
            if corners.len() < 3 {
                continue;
            }
            path.move_to(to_page(corners[0]));
            for &q in &corners[1..] {
                path.line_to(to_page(q));
            }
            path.close_path();
        }
    }
    path
}

/// The children of a QR code object with its top-left corner at
/// `top_left`: the background (light fill, no outline) and the dark pixels
/// (dark fill and the outline).
fn children(app: &mut App, qr: &QrCode, top_left: Point) -> Result<Vec<Shape>, String> {
    code_children(qr, top_left, &mut || app.engine.new_shape_id())
}

/// The settings of a merge field's QR code (#4628): `value` as text,
/// black on clear, its pixels sized so the code with its quiet zone is
/// `side` wide, at least `min_version`. A QR code object of these shows
/// every QR setting in Properties, as one made with Object > Insert >
/// QR Code. `None` when the value does not fit in a code.
pub(crate) fn field_code(value: &str, side: f64, min_version: u8) -> Option<QrCode> {
    let mut qr = QrCode {
        kind: tracedraw_core::QrKind::Text,
        fields: vec![value.trim().to_string()],
        light: tracedraw_core::Fill::None,
        min_version,
        ..QrCode::default()
    };
    let g = code_modules(&qr).ok()?;
    qr.pixel_mm = (side / (g.cols + 2 * QUIET) as f64).max(0.01);
    Some(qr)
}

/// [`children`] with the new objects' ids from `new_id` (Print Merge
/// makes each record's code with them, #4396).
pub(crate) fn code_children(
    qr: &QrCode,
    top_left: Point,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
) -> Result<Vec<Shape>, String> {
    let g = code_modules(qr)?;
    let pixel = qr.pixel_mm.max(0.01);
    let (w, h) = size_mm(&g, qr);
    let styled = qr.module_style != tracedraw_core::QrModuleStyle::Square
        || qr.eye_style != tracedraw_core::QrEyeStyle::Square
        || qr.logo_space > 0.0;
    let mut back = Shape::new(
        new_id(),
        ShapeKind::Rect {
            rect: Rect::new(top_left.x, top_left.y - h, top_left.x + w, top_left.y),
            radius: 0.0,
            corners: None,
        },
    );
    back.fill = qr.light.clone();
    back.stroke = None;
    back.name = Some(crate::i18n::tr("qr.background"));
    let path = if styled {
        styled_pixels_path(&g, qr, pixel, top_left)
    } else {
        pixels_path_inset(&g, pixel, quiet_mm(qr), top_left)
    };
    let mut pixels = Shape::new(new_id(), ShapeKind::Path { path, closed: true });
    pixels.fill = qr.dark.clone();
    pixels.stroke = qr.outline.clone();
    pixels.name = Some(crate::i18n::tr("qr.pixels"));
    let mut out = vec![back, pixels];
    // The logo in its room (#4511).
    if let Some(logo) = qr.logo.as_ref().filter(|_| qr.logo_space > 0.0) {
        let clear = logo_cells(&g, qr);
        let side = clear.iter().filter(|c| **c).count() as f64;
        let side = side.sqrt() * pixel;
        let c = Point::new(top_left.x + w / 2.0, top_left.y - h / 2.0);
        // Fitted inside the room, keeping its proportions, a pixel clear
        // of the code all round.
        let room = (side - pixel).max(pixel);
        let (lw, lh) = (logo.width_px.max(1) as f64, logo.height_px.max(1) as f64);
        let k = room / lw.max(lh);
        let (bw, bh) = (lw * k, lh * k);
        let mut pic = Shape::new(
            new_id(),
            ShapeKind::Bitmap {
                rect: Rect::new(c.x - bw / 2.0, c.y - bh / 2.0, c.x + bw / 2.0, c.y + bh / 2.0),
                width_px: logo.width_px,
                height_px: logo.height_px,
                png: logo.png.clone(),
                fx: None,
            },
        );
        pic.fill = Fill::None;
        pic.stroke = None;
        pic.name = Some(crate::i18n::tr("qr.logo"));
        out.push(pic);
    }
    // A frame round the code, and the band with its text (#4511).
    if qr.frame != tracedraw_core::QrFrame::None {
        let band = label_band_mm(qr);
        let outer = Rect::new(top_left.x, top_left.y - h - band, top_left.x + w, top_left.y);
        let line = qr
            .frame_width_mm
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(pixel * 0.6, |w| w.min(100.0));
        let inner = outer.inset(-line);
        let mut ring = BezPath::new();
        let rect_path = |r: Rect, ccw: bool| {
            let mut p = BezPath::new();
            let pts = if ccw {
                [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)]
            } else {
                [(r.x0, r.y0), (r.x0, r.y1), (r.x1, r.y1), (r.x1, r.y0)]
            };
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            p.close_path();
            p
        };
        ring.extend(rect_path(outer, true).elements().iter().copied());
        ring.extend(rect_path(inner, false).elements().iter().copied());
        if band > 0.0 {
            // The band: from the frame's bottom up to the code's quiet
            // zone.
            let b = Rect::new(inner.x0, inner.y0, inner.x1, top_left.y - h);
            ring.extend(rect_path(b, true).elements().iter().copied());
        }
        let mut frame = Shape::new(new_id(), ShapeKind::Path { path: ring, closed: true });
        frame.fill = qr.dark.clone();
        frame.stroke = None;
        frame.name = Some(crate::i18n::tr("qr.frame"));
        out.push(frame);
        if band > 0.0 {
            let text = if qr.frame_text.trim().is_empty() {
                crate::i18n::tr("qr.frame_text_default")
            } else {
                qr.frame_text.clone()
            };
            let size_pt = qr
                .frame_text_pt
                .filter(|p| p.is_finite() && *p > 0.0)
                .map_or((band * 0.55) / 25.4 * 72.0, |p| p.min(1000.0));
            let mut span = tracedraw_core::document::TextSpan::new(&text, "Inter", size_pt);
            span.bold = true;
            let mut label = Shape::new(
                new_id(),
                ShapeKind::Text {
                    spans: vec![span],
                    origin: Point::new(top_left.x + w / 2.0, top_left.y - h - band * 0.72),
                    frame: None,
                    align: tracedraw_core::document::TextAlign::Center,
                    para: Default::default(),
                    on_path: None,
                },
            );
            label.fill = qr.light.clone();
            label.stroke = None;
            label.name = Some(crate::i18n::tr("qr.frame_text"));
            out.push(label);
        }
    }
    Ok(out)
}

/// Where a QR code object's top-left corner is: its background's.
pub(crate) fn top_left(s: &Shape) -> Option<Point> {
    match &s.kind {
        ShapeKind::Group { children } => children.iter().find_map(|c| match &c.kind {
            ShapeKind::Rect { rect, .. } => Some(Point::new(rect.x0, rect.y1)),
            _ => None,
        }),
        _ => None,
    }
}

impl App {
    /// Object > Insert > QR Code: a QR code of the default settings at
    /// the centre of the page, selected.
    pub fn insert_qr_code(&mut self) -> Option<ShapeId> {
        let layer = self.active_layer()?;
        let qr = QrCode::default();
        let g = modules(&qr.payload(), qr.symbol).ok()?;
        let (w, h) = size_mm(&g, &qr);
        let c = self.page_rect().center();
        let kids = children(self, &qr, Point::new(c.x - w / 2.0, c.y + h / 2.0)).ok()?;
        let id = self.engine.new_shape_id();
        let mut group = Shape::new(id, ShapeKind::Group { children: kids });
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(crate::i18n::tr("qr.object_name"));
        group.qr = Some(Box::new(qr));
        self.run(Command::AddShape {
            layer,
            shape: group,
        });
        self.select(vec![id]);
        Some(id)
    }

    /// Give the QR code object `id` new settings: its children are made
    /// again at the same top-left corner, in one undo step. An error (no
    /// content, too much for a code) changes nothing.
    pub fn set_qr_code(&mut self, id: ShapeId, qr: QrCode) -> Result<(), String> {
        let shape = self
            .doc()
            .find_shape(id)
            .cloned()
            .ok_or_else(|| "no such object".to_string())?;
        let anchor = top_left(&shape).unwrap_or_else(|| {
            let b = self.visual_bounds(&shape);
            Point::new(b.x0, b.y1)
        });
        let kids = children(self, &qr, anchor)?;
        self.engine
            .run_batch(
                "QR Code",
                &[
                    Command::SetShapeKind {
                        shape: id,
                        kind: ShapeKind::Group { children: kids },
                    },
                    Command::SetQrCode {
                        shape: id,
                        qr: Some(Box::new(qr)),
                    },
                ],
            )
            .map_err(|e| e.to_string())?;
        self.raster.borrow_mut().invalidate();
        Ok(())
    }
}

/// A kind of content picked in Properties whose fields make no content
/// yet (Email, with nothing to carry over from a URL): Properties shows
/// and edits it while the object keeps its code, until the fields make
/// content (#1845).
#[derive(Debug, Clone, PartialEq)]
pub struct QrDraft {
    pub kind: QrKind,
    pub fields: Vec<String>,
}

impl App {
    /// Properties' kind and fields of the QR code object `id` are now
    /// `kind` and `fields`: when they make content the code is made again
    /// (as [`App::set_qr_code`]) and `Ok(None)` comes back; when they make
    /// none (a kind just picked, a field emptied) the object keeps its
    /// code, nothing goes into the history, and the draft for Properties
    /// to show comes back. An error (too much for a code) changes nothing.
    pub fn edit_qr_content(
        &mut self,
        id: ShapeId,
        kind: QrKind,
        fields: Vec<String>,
    ) -> Result<Option<QrDraft>, String> {
        let qr = self
            .doc()
            .find_shape(id)
            .and_then(|s| s.qr.as_deref().cloned())
            .ok_or_else(|| "not a QR code object".to_string())?;
        let next = QrCode {
            kind,
            fields,
            ..qr.clone()
        };
        if next.payload().trim().is_empty() {
            if next.kind == qr.kind && next.fields == qr.fields {
                return Ok(None);
            }
            return Ok(Some(QrDraft {
                kind: next.kind,
                fields: next.fields,
            }));
        }
        if next != qr {
            self.set_qr_code(id, next)?;
        }
        Ok(None)
    }
}

/// The brightness (0 to 1) a fill shows on average: a gradient's mean
/// over its stops, other fills their representative colour; paper white
/// for no fill.
fn fill_luma(f: &Fill) -> f32 {
    match f {
        Fill::Fountain(g) => {
            let stops = g.resolved_stops();
            if stops.is_empty() {
                g.first_color().luminance()
            } else {
                stops.iter().map(|s| s.color.luminance()).sum::<f32>() / stops.len() as f32
            }
        }
        other => other.preview_color().map_or(1.0, |c| c.luminance()),
    }
}

/// Validate: draw the code as it will look (its dark and light fills'
/// brightness) and read it back with a QR decoder. `Ok` with the text read
/// when it matches what was encoded; `Err` saying why otherwise (too
/// little contrast, nothing found, different content).
pub fn validate(qr: &QrCode) -> Result<String, String> {
    use crate::i18n::tr;
    let payload = qr.payload();
    let g = code_modules(qr)?;
    let (d, l) = (fill_luma(&qr.dark), fill_luma(&qr.light));
    let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (dv, lv) = (to8(d), to8(l));
    // Scanners need dark pixels clearly darker than the background.
    if (lv as i32 - dv as i32) < 64 {
        return Err(tr("qr.validate_contrast"));
    }
    match qr.symbol {
        QrSymbol::Qr => {}
        // A Data Matrix is read back from its pixels, as a scanner sees
        // them once it has found the symbol (#4228).
        QrSymbol::DataMatrix => {
            let read = datamatrix::DataMatrix::decode(&g.dark, g.cols)
                .map_err(|_| tr("qr.validate_not_found"))?;
            return match String::from_utf8(read) {
                Ok(text) if text == payload => Ok(text),
                _ => Err(tr("qr.validate_mismatch")),
            };
        }
        // No reader for rectangular codes here: the contrast is what can
        // be checked, and the encoder made the symbol to the standard.
        QrSymbol::Rmqr => return Ok(payload),
    }
    let (cols, rows, dark) = (g.cols, g.rows, &g.dark);
    let scale = 6;
    let pad = QUIET + 2;
    let (w, h) = ((cols + 2 * pad) * scale, (rows + 2 * pad) * scale);
    let img = image::GrayImage::from_fn(w as u32, h as u32, |x, y| {
        let (mx, my) = (x as usize / scale, y as usize / scale);
        let on = mx >= pad
            && my >= pad
            && mx - pad < cols
            && my - pad < rows
            && dark[(my - pad) * cols + (mx - pad)];
        // Outside the object, paper white.
        let inside =
            mx >= 2 && my >= 2 && mx < cols + 2 * QUIET + 2 && my < rows + 2 * QUIET + 2;
        image::Luma([if on {
            dv
        } else if inside {
            lv
        } else {
            255
        }])
    });
    let mut prepared = rqrr::PreparedImage::prepare(img);
    let grids = prepared.detect_grids();
    let Some(grid) = grids.first() else {
        return Err(tr("qr.validate_not_found"));
    };
    match grid.decode() {
        Ok((_, text)) if text == payload => Ok(text),
        Ok(_) => Err(tr("qr.validate_mismatch")),
        Err(_) => Err(tr("qr.validate_not_found")),
    }
}

#[cfg(test)]
mod tests {
    /// #4398: the dark pixels' outlines have a node only where they turn,
    /// and fill exactly the dark pixels, holes included.
    #[test]
    fn the_outline_of_dark_pixels_has_few_nodes_and_keeps_holes() {
        use tracedraw_core::geometry::Shape as _;
        // A ring of 3 x 3 with a hole, and a pixel touching it at a corner.
        let dark = [
            true, true, true, false, //
            true, false, true, false, //
            true, true, true, false, //
            false, false, false, true,
        ];
        let path = grid_outline(4, 4, &dark, 1.0, Point::new(0.0, 4.0));
        let nodes = path
            .elements()
            .iter()
            .filter(|e| !matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
            .count();
        // Ring: 4 outer + 4 hole corners; the lone pixel: 4.
        assert_eq!(nodes, 12, "{path:?}");
        for y in 0..4 {
            for x in 0..4 {
                let p = Point::new(x as f64 + 0.5, 4.0 - y as f64 - 0.5);
                assert_eq!(path.winding(p) != 0, dark[y * 4 + x], "pixel {x},{y}");
                assert_eq!(path.winding(p).rem_euclid(2) == 1, dark[y * 4 + x], "even-odd {x},{y}");
            }
        }
        // A real code: far fewer nodes than four a pixel.
        let g = modules("https://example.org/tracedraw?id=12345", QrSymbol::Qr).unwrap();
        let path = grid_outline(g.cols, g.rows, &g.dark, 1.0, Point::ZERO);
        let dark_px = g.dark.iter().filter(|d| **d).count();
        assert!(path.elements().len() < dark_px * 2, "{} for {dark_px}", path.elements().len());
    }

    use super::*;

    /// #6733: Break Apart on a QR code object did nothing; it now leaves
    /// its plain curves (the background and the dark squares) in its
    /// place, selected, ready for shaping.
    #[test]
    fn break_apart_turns_a_qr_code_into_its_curves() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("qr");
        let before = app.doc().find_shape(id).expect("qr").bounds();
        app.break_apart();
        assert!(app.doc().find_shape(id).is_none(), "the QR object is gone");
        assert_eq!(app.selection.len(), 2, "{:?}", app.selection);
        let mut b = None::<tracedraw_core::geometry::Rect>;
        for s in app.selection.clone() {
            let s = app.doc().find_shape(s).expect("piece").clone();
            assert!(s.qr.is_none());
            assert!(!matches!(s.kind, ShapeKind::Group { .. }));
            b = Some(b.map_or(s.bounds(), |r| r.union(s.bounds())));
        }
        let b = b.unwrap();
        assert!((b.x0 - before.x0).abs() < 1e-6 && (b.y1 - before.y1).abs() < 1e-6, "{b:?} {before:?}");
        // One undo step brings the QR code back.
        app.undo();
        assert!(app.doc().find_shape(id).is_some_and(|s| s.qr.is_some()));
    }
    use tracedraw_core::{Color, QrKind};

    /// #4502: a QR code object's dark pixels have the same nodes as the
    /// code Data Merge makes for a record, so the first page's code (the
    /// object) and the merged pages' codes look alike when edited.
    #[test]
    fn a_qr_object_has_as_few_nodes_as_a_merged_code() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("placed");
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let qr = s.qr.clone().expect("qr");
        let ShapeKind::Group { children } = &s.kind else {
            panic!("a group");
        };
        let count = |p: &BezPath| {
            p.elements()
                .iter()
                .filter(|e| !matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
                .count()
        };
        let ShapeKind::Path { path, .. } = &children[1].kind else {
            panic!("dark pixels path");
        };
        let merged = crate::ui::dialogs::qr_path(&qr.payload(), 30.0).expect("merged code");
        assert_eq!(count(path), count(&merged));
        let g = modules(&qr.payload(), qr.symbol).expect("modules");
        let dark_px = g.dark.iter().filter(|d| **d).count();
        assert!(count(path) < dark_px * 2, "{} for {dark_px}", count(path));
    }

    #[test]
    fn insert_places_a_selected_qr_code_that_reads_back() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("placed");
        assert_eq!(app.selection, vec![id]);
        let s = app.doc().find_shape(id).expect("in the drawing").clone();
        let qr = s.qr.clone().expect("a QR code object");
        assert!(matches!(&s.kind, ShapeKind::Group { children } if children.len() == 2));
        assert_eq!(validate(&qr), Ok(qr.payload()));
    }

    #[test]
    fn editing_makes_the_code_again_in_one_step_at_the_same_corner() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("placed");
        let before = app.doc().find_shape(id).cloned().expect("shape");
        let corner = top_left(&before).expect("corner");
        let mut qr = (**before.qr.as_ref().expect("qr")).clone();
        qr.kind = QrKind::Phone;
        qr.fields = vec!["+351 220 000 000".into()];
        qr.pixel_mm = 1.0;
        qr.dark = Fill::Solid(Color::rgb8(0, 0, 120));
        app.set_qr_code(id, qr.clone()).expect("set");
        let after = app.doc().find_shape(id).cloned().expect("shape");
        assert_eq!(after.qr.as_deref(), Some(&qr));
        assert_eq!(top_left(&after), Some(corner));
        let ShapeKind::Group { children } = &after.kind else {
            panic!("a group");
        };
        assert_eq!(children[1].fill, qr.dark);
        let g = modules("tel:+351 220 000 000", QrSymbol::Qr).expect("modules");
        let (side, _) = size_mm(&g, &qr);
        let b = app.visual_bounds(&children[0]);
        assert!((b.width() - side).abs() < 1e-6, "{b:?} {side}");
        // One undo step brings the old code back.
        app.undo();
        assert_eq!(
            app.doc().find_shape(id).and_then(|s| s.qr.clone()),
            before.qr
        );
        // Nothing to encode: nothing changes.
        let empty = QrCode {
            fields: vec![String::new()],
            ..QrCode::default()
        };
        assert!(app.set_qr_code(id, empty).is_err());
        assert_eq!(
            app.doc().find_shape(id).and_then(|s| s.qr.clone()),
            before.qr
        );
    }

    #[test]
    fn each_kind_writes_the_form_scanners_read() {
        let qr = |kind: QrKind, fields: &[&str]| QrCode {
            kind,
            fields: fields.iter().map(|s| s.to_string()).collect(),
            ..QrCode::default()
        };
        assert_eq!(qr(QrKind::Phone, &["123"]).payload(), "tel:123");
        assert_eq!(qr(QrKind::Sms, &["123", "hi"]).payload(), "SMSTO:123:hi");
        assert_eq!(
            qr(QrKind::Email, &["a@b.c", "s", "m"]).payload(),
            "MATMSG:TO:a@b.c;SUB:s;BODY:m;;"
        );
        assert_eq!(
            qr(QrKind::Location, &["41.15", "-8.61"]).payload(),
            "geo:41.15,-8.61"
        );
        let v = qr(QrKind::Contact, &["Ana", "Silva", "", "123", "", "", ""]).payload();
        assert!(v.starts_with("BEGIN:VCARD\nVERSION:3.0\nN:Silva;Ana\nFN:Ana Silva\n"));
        assert!(v.contains("TEL:123\n") && v.ends_with("END:VCARD"));
        assert_eq!(qr(QrKind::Location, &["1", ""]).payload(), "");
        // A Wi-Fi network (#4987): WPA by default with a password, open
        // without one, special characters escaped.
        assert_eq!(
            qr(QrKind::Wifi, &["Home", "pa;ss", ""]).payload(),
            "WIFI:T:WPA;S:Home;P:pa\\;ss;;"
        );
        assert_eq!(qr(QrKind::Wifi, &["Cafe", "", ""]).payload(), "WIFI:T:nopass;S:Cafe;;");
        assert_eq!(
            qr(QrKind::Wifi, &["Old", "k", "wep"]).payload(),
            "WIFI:T:WEP;S:Old;P:k;;"
        );
        assert_eq!(qr(QrKind::Wifi, &["", "k", ""]).payload(), "");
        // WhatsApp and Telegram chats (D#4425): the links the phones open.
        assert_eq!(
            qr(QrKind::WhatsApp, &["+55 (11) 98765-4321", "Olá, quero um orçamento"]).payload(),
            "https://wa.me/5511987654321?text=Ol%C3%A1%2C%20quero%20um%20or%C3%A7amento"
        );
        assert_eq!(
            qr(QrKind::WhatsApp, &["351 912 345 678", ""]).payload(),
            "https://wa.me/351912345678"
        );
        assert_eq!(qr(QrKind::WhatsApp, &["abc", "hi"]).payload(), "");
        assert_eq!(qr(QrKind::Telegram, &["@my_shop"]).payload(), "https://t.me/my_shop");
        assert_eq!(qr(QrKind::Telegram, &["https://t.me/my_shop/"]).payload(), "https://t.me/my_shop");
        assert_eq!(qr(QrKind::Telegram, &["+351 912 345 678"]).payload(), "https://t.me/+351912345678");
        assert_eq!(qr(QrKind::Telegram, &["@"]).payload(), "");
        // Fields shared by name carry over to another kind.
        assert_eq!(
            QrKind::Sms.carry(QrKind::Phone, &["123".into()]),
            vec!["123".to_string(), String::new()]
        );
        for kind in QrKind::ALL {
            let fields: Vec<&str> = kind.fields().iter().map(|_| "1").collect();
            let q = qr(kind, &fields);
            assert_eq!(validate(&q), Ok(q.payload()), "{kind:?}");
        }
    }

    /// Every kind can be picked from a new URL code and filled in, as
    /// Properties does it: a kind whose fields carry nothing over (Email,
    /// Phone number, SMS, Text, Location) stays picked as a draft while
    /// the object keeps its code, and its fields, filled in one by one,
    /// make the code of that kind. Before, picking it made empty content,
    /// which could not be encoded, so the kind went back to URL (#1845).
    #[test]
    fn every_kind_can_be_picked_and_filled_in() {
        for kind in QrKind::ALL {
            let mut app = App::headless();
            let id = app.insert_qr_code().expect("placed");
            let start = app.doc().find_shape(id).and_then(|s| s.qr.clone());
            let url = start.as_deref().cloned().expect("qr");
            let steps = app.engine.history_labels().0.len();
            let carried = kind.carry(url.kind, &url.fields);
            let mut draft = app
                .edit_qr_content(id, kind, carried.clone())
                .expect("picked");
            if matches!(kind, QrKind::Url | QrKind::Contact) {
                // The address carries over: the code is made at once.
                assert_eq!(draft, None);
            } else {
                assert_eq!(
                    draft,
                    Some(QrDraft {
                        kind,
                        fields: carried.clone()
                    }),
                    "{kind:?}"
                );
                // What Properties did before: the code made at once from
                // the empty fields, which fails, so the kind went back.
                let at_once = QrCode {
                    kind,
                    fields: carried.clone(),
                    ..url.clone()
                };
                assert!(app.set_qr_code(id, at_once).is_err(), "{kind:?}");
                // The object keeps its code; nothing to undo.
                assert_eq!(app.doc().find_shape(id).and_then(|s| s.qr.clone()), start);
                assert_eq!(app.engine.history_labels().0.len(), steps);
            }
            let mut fields = carried;
            for i in 0..fields.len() {
                if draft.is_none() && matches!(kind, QrKind::Url | QrKind::Contact) {
                    break;
                }
                fields[i] = format!("{}", i + 1);
                draft = app
                    .edit_qr_content(id, kind, fields.clone())
                    .expect("edited");
            }
            assert_eq!(draft, None, "{kind:?}");
            let qr = app
                .doc()
                .find_shape(id)
                .and_then(|s| s.qr.as_deref().cloned())
                .expect("qr");
            assert_eq!(qr.kind, kind);
            assert_eq!(validate(&qr), Ok(qr.payload()), "{kind:?}");
            // Emptying the field again keeps the code, shown as a draft.
            if kind == QrKind::Phone {
                let d = app
                    .edit_qr_content(id, kind, vec![String::new()])
                    .expect("draft");
                assert!(d.is_some());
                assert_eq!(
                    app.doc()
                        .find_shape(id)
                        .and_then(|s| s.qr.as_deref().cloned()),
                    Some(qr)
                );
            }
        }
    }

    #[test]
    fn validate_reports_too_little_contrast() {
        let q = QrCode {
            dark: Fill::Solid(Color::rgb8(200, 200, 200)),
            ..QrCode::default()
        };
        assert!(validate(&q).is_err());
        let inverted = QrCode {
            dark: Fill::Solid(Color::WHITE),
            light: Fill::Solid(Color::BLACK),
            ..QrCode::default()
        };
        assert!(validate(&inverted).is_err());
    }

    #[test]
    fn qr_code_objects_survive_the_native_format() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("placed");
        let json = app.doc().to_json().expect("json");
        let back = tracedraw_core::Document::from_json(&json).expect("reads");
        assert_eq!(
            back.find_shape(id).and_then(|s| s.qr.clone()),
            app.doc().find_shape(id).and_then(|s| s.qr.clone())
        );
    }

    #[test]
    fn qr_code_objects_are_written_to_cdr_as_their_shapes() {
        let mut app = App::headless();
        app.insert_qr_code().expect("placed");
        let bytes = tracedraw_cdr::write::document_to_cdr_version(app.doc(), 27);
        let (back, _) = tracedraw_cdr::open_bytes(&bytes, "qr").expect("reads back");
        let groups: Vec<&Shape> = back.pages[0]
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .filter(|s| matches!(&s.kind, ShapeKind::Group { children } if children.len() == 2))
            .collect();
        assert_eq!(groups.len(), 1);
    }

    /// A Data Matrix and a rectangular micro QR code (#4228): the same
    /// object, its pixels made by the other kind of code; a Data Matrix
    /// reads back, an rMQR is wider than tall.
    #[test]
    fn data_matrix_and_rectangular_codes_are_made_and_checked() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("placed");
        let mut qr = app.doc().find_shape(id).and_then(|s| s.qr.as_deref().cloned()).expect("qr");
        qr.symbol = QrSymbol::DataMatrix;
        qr.kind = QrKind::Text;
        qr.fields = vec!["LOT 4228-A".into()];
        app.set_qr_code(id, qr.clone()).expect("data matrix");
        let g = modules(&qr.payload(), qr.symbol).expect("grid");
        assert_eq!(g.cols, g.rows, "square");
        assert_eq!(validate(&qr), Ok("LOT 4228-A".to_string()));
        qr.symbol = QrSymbol::Rmqr;
        app.set_qr_code(id, qr.clone()).expect("rmqr");
        let g = modules(&qr.payload(), qr.symbol).expect("grid");
        assert!(g.cols > g.rows * 2, "{} x {}", g.cols, g.rows);
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let ShapeKind::Group { children } = &s.kind else {
            panic!("a group");
        };
        let b = app.visual_bounds(&children[0]);
        let (w, h) = size_mm(&g, &qr);
        assert!((b.width() - w).abs() < 1e-6 && (b.height() - h).abs() < 1e-6, "{b:?}");
        assert!(validate(&qr).is_ok());
        // Saved and read back, the kind of code stays.
        let json = serde_json::to_string(&qr).expect("json");
        let back: QrCode = serde_json::from_str(&json).expect("back");
        assert_eq!(back.symbol, QrSymbol::Rmqr);
    }

    /// #4511: the pixels drawn as dots with round corner squares, a
    /// logo's room left clear with the logo in it, and a frame with a
    /// band of text under the code.
    #[test]
    fn a_styled_code_draws_its_pixels_logo_and_frame() {
        use super::*;
        use tracedraw_core::geometry::Shape as _;
        use tracedraw_core::{QrEyeStyle, QrFrame, QrModuleStyle};
        let plain = QrCode::default();
        let g = code_modules(&plain).expect("a code");
        let mut n = 0u64;
        let kids = |q: &QrCode, n: &mut u64| {
            code_children(q, Point::new(0.0, 100.0), &mut || {
                *n += 1;
                ShapeId(*n)
            })
            .expect("made")
        };
        assert_eq!(kids(&plain, &mut n).len(), 2);
        let png = tiny_skia::Pixmap::new(4, 2)
            .and_then(|mut p| {
                p.fill(tiny_skia::Color::from_rgba8(0, 128, 255, 255));
                p.encode_png().ok()
            })
            .unwrap_or_default();
        let logo = logo_from_bytes(&png).expect("a logo");
        assert_eq!((logo.width_px, logo.height_px), (4, 2));
        let styled = QrCode {
            module_style: QrModuleStyle::Dots,
            eye_style: QrEyeStyle::Circle,
            logo_space: 0.2,
            logo: Some(logo),
            frame: QrFrame::Label,
            frame_text: "SCAN ME".into(),
            ..plain.clone()
        };
        let made = kids(&styled, &mut n);
        let names: Vec<String> = made.iter().filter_map(|s| s.name.clone()).collect();
        assert!(names.contains(&crate::i18n::tr("qr.logo")), "{names:?}");
        assert!(names.contains(&crate::i18n::tr("qr.frame")), "{names:?}");
        assert!(made.iter().any(|s| matches!(&s.kind, ShapeKind::Text { spans, .. } if spans[0].text == "SCAN ME")));
        // The logo's room: no pixel's dot in the middle of the code.
        let ShapeKind::Path { path, .. } = &made[1].kind else {
            panic!("pixels");
        };
        let pixel = styled.pixel_mm;
        let (w, h) = size_mm(&code_modules(&styled).unwrap(), &styled);
        let mid = Point::new(w / 2.0, 100.0 - h / 2.0);
        assert!(path.winding(mid) == 0, "the middle stays clear");
        // Dots: many more pieces than the merged square pixels.
        let square = pixels_path(&g, pixel, Point::new(0.0, 100.0));
        assert!(path.elements().len() > square.elements().len());
        // The room is cleared only when asked; the code takes the highest
        // error correction then, so it has at least as many pixels.
        assert!(logo_cells(&g, &plain).iter().all(|c| !c));
        assert!(code_modules(&styled).unwrap().cols >= g.cols);
    }

    /// #4637: the error correction level picked sets the code's size
    /// and still reads; the margin, the frame's line and the band's text
    /// size are the ones asked for; a code saved with none of them set
    /// writes none of them.
    #[test]
    fn error_correction_margin_and_frame_settings() {
        use super::*;
        use tracedraw_core::{QrEc, QrFrame};
        let base = QrCode {
            kind: QrKind::Text,
            fields: vec!["https://example.org/a/rather/long/address?with=some&query=1".into()],
            ..QrCode::default()
        };
        let cols = |ec: QrEc| {
            code_modules(&QrCode { ec, ..base.clone() })
                .expect("a code")
                .cols
        };
        assert!(cols(QrEc::Low) < cols(QrEc::High), "{} {}", cols(QrEc::Low), cols(QrEc::High));
        assert!(cols(QrEc::Low) <= cols(QrEc::Medium) && cols(QrEc::Medium) <= cols(QrEc::Quartile));
        assert_eq!(cols(QrEc::Auto), cols(QrEc::Medium));
        for ec in QrEc::ALL {
            assert!(validate(&QrCode { ec, ..base.clone() }).is_ok(), "{ec:?}");
        }
        // The margin: two pixels unless asked; 0 puts the code at the edge.
        let g = code_modules(&base).expect("a code");
        let p = base.pixel_mm;
        assert!((size_mm(&g, &base).0 - (g.cols as f64 + 4.0) * p).abs() < 1e-9);
        let tight = QrCode {
            margin_mm: Some(0.0),
            ..base.clone()
        };
        assert!((size_mm(&g, &tight).0 - g.cols as f64 * p).abs() < 1e-9);
        let wide = QrCode {
            margin_mm: Some(10.0),
            ..base.clone()
        };
        assert!((size_mm(&g, &wide).0 - (g.cols as f64 * p + 20.0)).abs() < 1e-9);
        let mut n = 0u64;
        let kids = code_children(&wide, Point::new(0.0, 100.0), &mut || {
            n += 1;
            ShapeId(n)
        })
        .expect("made");
        let ShapeKind::Path { path, .. } = &kids[1].kind else {
            panic!("pixels");
        };
        use tracedraw_core::geometry::Shape as _;
        let b = path.bounding_box();
        assert!((b.x0 - 10.0).abs() < 1e-9 && (b.y1 - 90.0).abs() < 1e-9, "{b:?}");
        // The frame's line width and the band's text size.
        let framed = QrCode {
            frame: QrFrame::Label,
            frame_width_mm: Some(2.0),
            frame_text_pt: Some(24.0),
            ..base.clone()
        };
        let kids = code_children(&framed, Point::new(0.0, 100.0), &mut || {
            n += 1;
            ShapeId(n)
        })
        .expect("made");
        let frame = kids
            .iter()
            .find(|s| s.name.as_deref() == Some(crate::i18n::tr("qr.frame").as_str()))
            .expect("frame");
        let (_, h) = size_mm(&g, &framed);
        let ShapeKind::Path { path, .. } = &frame.kind else {
            panic!("frame path");
        };
        // 1.8 mm in from the edge is on a 2 mm line (the usual line of
        // 0.6 of a 2.5 mm pixel is 1.5 mm); 2.2 mm is past it.
        let y = 100.0 - h / 2.0;
        assert!(path.winding(Point::new(1.8, y)) != 0, "on the line");
        assert!(path.winding(Point::new(2.2, y)) == 0, "past the line");
        assert!(kids.iter().any(|s| matches!(&s.kind, ShapeKind::Text { spans, .. } if (spans[0].size_pt - 24.0).abs() < 1e-9)));
        let json = serde_json::to_string(&base).expect("json");
        assert!(!json.contains("margin_mm") && !json.contains("\"ec\""), "{json}");
        let json = serde_json::to_string(&framed).expect("json");
        let back: QrCode = serde_json::from_str(&json).expect("back");
        assert_eq!(back, framed);
    }
}
