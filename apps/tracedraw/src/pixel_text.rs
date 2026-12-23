//! Text layers of the image editing mode (Bitmaps > Edit Inside, #4370):
//! a layer whose pixels are drawn from its text, font, size, colour and
//! spacing, so the text can be changed at any time; it becomes plain
//! pixels when it is painted on, merged down, flattened or finished.
//!
//! The text is laid out and drawn by the drawing's own text engine (every
//! installed font, bold, italic, underline, spacing), as an artistic text
//! object drawn on a clear picture of the layer's size.

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tracedraw_core::{
    geometry::{Point, Size},
    Color, Document, Fill, Shape, ShapeKind, TextAlign, TextSpan,
};

/// How the lines of a text layer line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

impl Align {
    pub const ALL: [Align; 3] = [Align::Left, Align::Center, Align::Right];

    pub fn key(self) -> &'static str {
        match self {
            Align::Left => "pixel.text.align_left",
            Align::Center => "pixel.text.align_center",
            Align::Right => "pixel.text.align_right",
        }
    }
}

/// How a text layer's letters are bent as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum TextWarp {
    #[default]
    None,
    Arch,
    ArcUpper,
    ArcLower,
    Bulge,
    Squeeze,
    Flag,
    Wave,
    Rise,
    Fish,
}

impl TextWarp {
    pub const ALL: [TextWarp; 10] = [
        TextWarp::None,
        TextWarp::Arch,
        TextWarp::ArcUpper,
        TextWarp::ArcLower,
        TextWarp::Bulge,
        TextWarp::Squeeze,
        TextWarp::Flag,
        TextWarp::Wave,
        TextWarp::Rise,
        TextWarp::Fish,
    ];

    pub fn key(self) -> &'static str {
        match self {
            TextWarp::None => "pixel.warp.none",
            TextWarp::Arch => "pixel.warp.arch",
            TextWarp::ArcUpper => "pixel.warp.arc_upper",
            TextWarp::ArcLower => "pixel.warp.arc_lower",
            TextWarp::Bulge => "pixel.warp.bulge",
            TextWarp::Squeeze => "pixel.warp.squeeze",
            TextWarp::Flag => "pixel.warp.flag",
            TextWarp::Wave => "pixel.warp.wave",
            TextWarp::Rise => "pixel.warp.rise",
            TextWarp::Fish => "pixel.warp.fish",
        }
    }

    /// Where the pixel at (u, v) of the text's box (each -1 to 1 from its
    /// middle) is taken from, bent by `bend` (-1 to 1).
    pub fn source(self, u: f32, v: f32, bend: f32) -> (f32, f32) {
        let k = 1.0 - u * u;
        match self {
            TextWarp::None => (u, v),
            TextWarp::Arch => (u, v + bend * k * 0.8),
            TextWarp::ArcUpper => {
                if v < 0.0 {
                    (u, v / (1.0 + bend * k))
                } else {
                    (u, v)
                }
            }
            TextWarp::ArcLower => {
                if v > 0.0 {
                    (u, v / (1.0 + bend * k))
                } else {
                    (u, v)
                }
            }
            TextWarp::Bulge => (u, v / (1.0 + bend * k * 0.8).max(0.05)),
            TextWarp::Squeeze => (u, v / (1.0 - bend * k * 0.6).max(0.05)),
            TextWarp::Flag => (u, v + bend * 0.5 * (u * std::f32::consts::PI).sin()),
            TextWarp::Wave => (
                u,
                (v + bend * 0.5 * (u * std::f32::consts::TAU).sin())
                    / (1.0 + bend * 0.25 * (u * std::f32::consts::TAU).cos()).max(0.05),
            ),
            TextWarp::Rise => (u, v + bend * u * 0.8),
            TextWarp::Fish => {
                let s = if v < 0.0 { 1.0 + bend * k * 0.8 } else { 1.0 - bend * k * 0.5 };
                (u, v / s.max(0.05))
            }
        }
    }
}

/// `img` with the pixels of box `b` bent by `warp`: the result may reach
/// a little past the box, as far as the bend takes it.
pub fn warp_pixels(img: &RgbaImage, b: [u32; 4], warp: TextWarp, bend: f32) -> RgbaImage {
    if warp == TextWarp::None || bend.abs() < 1e-3 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let (bw, bh) = ((b[2] - b[0]) as f32, (b[3] - b[1]) as f32);
    if bw < 1.0 || bh < 1.0 {
        return img.clone();
    }
    let (cx, cy) = ((b[0] + b[2]) as f32 / 2.0, (b[1] + b[3]) as f32 / 2.0);
    let (hw, hh) = (bw / 2.0, bh / 2.0);
    let reach = (bend.abs() * 1.6 + 0.2) * bh;
    let y0 = (b[1] as f32 - reach).max(0.0) as u32;
    let y1 = ((b[3] as f32 + reach).ceil() as u32).min(h);
    let mut out = img.clone();
    for y in y0..y1 {
        for x in b[0]..b[2].min(w) {
            out.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
        }
    }
    for y in y0..y1 {
        for x in b[0]..b[2].min(w) {
            let u = (x as f32 + 0.5 - cx) / hw;
            let v = (y as f32 + 0.5 - cy) / hh;
            let (su, sv) = warp.source(u, v, bend);
            if sv.abs() > 1.0 {
                continue;
            }
            let (sx, sy) = (cx + su * hw - 0.5, cy + sv * hh - 0.5);
            if let Some(q) = crate::pixel_edit::sample_bilinear(img, sx, sy) {
                out.put_pixel(x, y, q);
            }
        }
    }
    out
}

/// A text layer's text and how it looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PixelText {
    pub text: String,
    pub font: String,
    /// The letters' size (the font's em), picture pixels.
    pub size: f32,
    /// Straight RGBA.
    pub color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub align: Align,
    /// Line spacing, percent of the font's line height.
    pub leading: f32,
    /// Space between the letters, percent of the em (0 none).
    pub tracking: f32,
    /// Where the first line's baseline starts (its middle or right end
    /// with those alignments), in the pixels of the picture as it was
    /// first opened: a crop leaves the text where it was.
    pub at: (f32, f32),
    /// Set along a curve (round a circle, over an arch, along a bowl or
    /// a wave), `None` straight.
    pub curve: Option<tracedraw_core::CurvePreset>,
    /// The letters bent as a whole, and how much (-100 to 100).
    pub warp: TextWarp,
    pub bend: f32,
}

impl Default for PixelText {
    fn default() -> Self {
        PixelText {
            text: String::new(),
            font: "DejaVu Sans".into(),
            size: 48.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            align: Align::Left,
            leading: 100.0,
            tracking: 0.0,
            at: (0.0, 0.0),
            curve: None,
            warp: TextWarp::None,
            bend: 50.0,
        }
    }
}

/// Points per picture pixel: the text is drawn one pixel to a millimetre.
const PT_PER_PX: f64 = 72.0 / 25.4;

impl PixelText {
    /// The text drawn on a clear picture `w` by `h`, the picture's top
    /// left pixel lying at `origin` in the picture as first opened.
    pub fn render(&self, w: u32, h: u32, origin: (i64, i64)) -> RgbaImage {
        let blank = || RgbaImage::new(w, h);
        if w == 0 || h == 0 || self.text.trim().is_empty() {
            return blank();
        }
        let mut doc = Document::new("text", Size::new(w as f64, h as f64));
        let mut ids = doc.ids().clone();
        let mut span = TextSpan::new(self.text.clone(), self.font.clone(), self.size as f64 * PT_PER_PX);
        span.bold = self.bold;
        span.italic = self.italic;
        span.tracking_pct = self.tracking as f64;
        if self.underline {
            span.underline = tracedraw_core::LineStyle::SingleThin;
        }
        if self.strike {
            span.strikethrough = tracedraw_core::LineStyle::SingleThin;
        }
        let mut para = tracedraw_core::ParagraphStyle::default();
        para.leading_pct = self.leading.clamp(10.0, 1000.0) as f64;
        let x = self.at.0 as f64 - origin.0 as f64;
        let y = self.at.1 as f64 - origin.1 as f64;
        let mut shape = Shape::new(
            ids.shape(),
            ShapeKind::Text {
                spans: vec![span],
                // The page's y runs up from its bottom edge.
                origin: Point::new(x, h as f64 - y),
                frame: None,
                align: match self.align {
                    Align::Left => TextAlign::Left,
                    Align::Center => TextAlign::Center,
                    Align::Right => TextAlign::Right,
                },
                para,
                on_path: None,
            },
        );
        let [r, g, b, a] = self.color;
        shape.fill = Fill::Solid(Color::rgb8(r, g, b));
        shape.stroke = None;
        shape.opacity = a as f64 / 255.0;
        if let Some(k) = self.curve {
            curve_shape(&mut shape, k, self.size as f64);
        }
        let page = doc.pages[0].id;
        if let Some(l) = doc.pages[0].layers.first_mut() {
            l.shapes.push(shape);
        }
        doc.set_ids(ids);
        let view = tracedraw_render::ViewTransform {
            zoom: 1.0,
            origin_x: 0.0,
            origin_y: h as f64,
            stretch_y: 1.0,
        };
        let Some(pm) = tracedraw_render::render_page(
            &doc,
            page,
            &tracedraw_render::RenderOptions {
                width: w,
                height: h,
                view,
                ..tracedraw_render::RenderOptions::default()
            },
        ) else {
            return blank();
        };
        let img = crate::pixel_edit::pixmap_to_rgba(&pm, w, h).unwrap_or_else(blank);
        match shown_box(&img) {
            Some(b) if self.warp != TextWarp::None => warp_pixels(&img, b, self.warp, self.bend / 100.0),
            _ => img,
        }
    }
}

/// `shape` (an artistic text) set along curve `k` for letters `size`
/// high, its middle left where the straight text's was.
fn curve_shape(shape: &mut Shape, k: tracedraw_core::CurvePreset, size: f64) {
    use tracedraw_core::geometry::Shape as _;
    let before = shape.bounds();
    let w = shape.local_path().bounding_box().width();
    let (path, closed) = crate::text_curve::preset_path(k, w, size, None);
    let (a, offset) = crate::ops2::placement_on(&path, closed, TextAlign::Center);
    if let ShapeKind::Text { on_path, align, .. } = &mut shape.kind {
        *align = a;
        *on_path = Some(tracedraw_core::TextOnPath {
            path,
            offset,
            preset: Some(k),
            ..Default::default()
        });
    }
    let after = shape.bounds();
    let d = before.center() - after.center();
    if d.x.is_finite() && d.y.is_finite() {
        shape.transform = tracedraw_core::geometry::Affine::translate(d) * shape.transform;
    }
}

/// The box of the pixels that show in `img` (x0, y0, x1, y1; the ends
/// left out), `None` when none does.
pub fn shown_box(img: &RgbaImage) -> Option<[u32; 4]> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    for (x, y, q) in img.enumerate_pixels() {
        if q[3] > 8 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_drawn_from_its_baseline_in_its_colour() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let t = PixelText {
            text: "Hello".into(),
            size: 40.0,
            color: [255, 0, 0, 255],
            at: (20.0, 60.0),
            ..PixelText::default()
        };
        let img = t.render(240, 100, (0, 0));
        let b = shown_box(&img).expect("the text shows");
        // Starts near its x, sits on its baseline, about its size tall.
        assert!(b[0] >= 18 && b[0] <= 26, "{b:?}");
        assert!(b[3] <= 62 && b[3] >= 55, "{b:?}");
        assert!(b[1] >= 20 && b[1] <= 35, "{b:?}");
        let red = img.pixels().filter(|q| q[3] == 255).all(|q| q[0] > 200 && q[1] < 40);
        assert!(red);
        // Moved with the picture's origin: a crop of 10 pixels from the
        // left leaves it 10 pixels further left in the picture.
        let moved = t.render(240, 100, (10, 0));
        let m = shown_box(&moved).expect("still shows");
        assert_eq!(m[0] + 10, b[0]);
    }

    #[test]
    fn curved_and_warped_text_bends_its_letters() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let t = PixelText {
            text: "Bending words".into(),
            size: 30.0,
            at: (20.0, 150.0),
            ..PixelText::default()
        };
        let flat = shown_box(&t.render(400, 300, (0, 0))).unwrap();
        let arch = PixelText {
            curve: Some(tracedraw_core::CurvePreset::ArcUp),
            ..t.clone()
        };
        let ab = shown_box(&arch.render(400, 300, (0, 0))).expect("curved shows");
        // Taller than the straight line, about where it was.
        assert!(ab[3] - ab[1] > (flat[3] - flat[1]) + 10, "{ab:?} {flat:?}");
        let mid = |b: [u32; 4]| ((b[0] + b[2]) / 2) as i64;
        assert!((mid(ab) - mid(flat)).abs() < 20, "{ab:?} {flat:?}");
        // Warped by a bulge: taller in the middle.
        let bulge = PixelText {
            warp: TextWarp::Bulge,
            bend: 80.0,
            ..t.clone()
        };
        let bb = shown_box(&bulge.render(400, 300, (0, 0))).expect("bulge shows");
        assert!(bb[3] - bb[1] > flat[3] - flat[1] + 4, "{bb:?} {flat:?}");
        // No bend leaves it as it is.
        let none = PixelText {
            warp: TextWarp::Flag,
            bend: 0.0,
            ..t.clone()
        };
        assert_eq!(shown_box(&none.render(400, 300, (0, 0))), Some(flat));
    }

    #[test]
    fn every_warp_takes_the_middle_from_near_the_middle() {
        for w in TextWarp::ALL {
            let (u, v) = w.source(0.0, 0.0, 0.0);
            assert!(u.abs() < 1e-4 && v.abs() < 1e-4, "{w:?}");
        }
    }

    #[test]
    fn bigger_letters_and_bold_take_more_room_and_empty_text_draws_nothing() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let t = PixelText {
            text: "Wide".into(),
            size: 30.0,
            at: (5.0, 50.0),
            ..PixelText::default()
        };
        let small = shown_box(&t.render(300, 100, (0, 0))).unwrap();
        let big = shown_box(
            &PixelText {
                size: 60.0,
                at: (5.0, 80.0),
                ..t.clone()
            }
            .render(300, 100, (0, 0)),
        )
        .unwrap();
        assert!(big[2] - big[0] > (small[2] - small[0]) * 3 / 2);
        let empty = PixelText {
            text: "  ".into(),
            ..t
        };
        assert!(shown_box(&empty.render(50, 50, (0, 0))).is_none());
    }
}
