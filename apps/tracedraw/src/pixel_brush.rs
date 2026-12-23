//! The brushes' extras in the image editing mode (Bitmaps > Edit
//! Inside): pen pressure, the stabilizer, painting in symmetry, the
//! artistic tips (chalk, charcoal, watercolour, airbrush), saved
//! brushes, selection by colour range and dabs worked out on several
//! cores. See `docs/behavior/edit-inside-picture.md`.

use crate::pixel_edit::{BrushOpts, SelectMode};
use image::{GrayImage, Luma, RgbaImage};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------
// Artistic tips
// ---------------------------------------------------------------------

/// What the brush's tip lays down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BrushTip {
    /// A plain round (or flattened) tip.
    #[default]
    Round,
    /// Grainy: the paper's grain shows through, filled more the harder
    /// the pen presses.
    Chalk,
    /// Coarse and streaked along the stroke.
    Charcoal,
    /// See-through paint that mixes with what is under it, darker at the
    /// edge of each stroke.
    Watercolor,
    /// A very soft spray that keeps building up while the pointer rests.
    Airbrush,
}

impl BrushTip {
    pub const ALL: [BrushTip; 5] = [
        BrushTip::Round,
        BrushTip::Chalk,
        BrushTip::Charcoal,
        BrushTip::Watercolor,
        BrushTip::Airbrush,
    ];

    pub fn key(self) -> &'static str {
        match self {
            BrushTip::Round => "pixel.tip.round",
            BrushTip::Chalk => "pixel.tip.chalk",
            BrushTip::Charcoal => "pixel.tip.charcoal",
            BrushTip::Watercolor => "pixel.tip.watercolor",
            BrushTip::Airbrush => "pixel.tip.airbrush",
        }
    }
}

/// A number from 0 to 1 for a whole grid point, the same every time.
fn hash(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8DA6_B343)
        ^ (iy as u32).wrapping_mul(0xD816_3841)
        ^ seed.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5BD1_E995);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 0x00FF_FFFF as f32
}

/// Smooth noise from 0 to 1 over the plane: one grid step is one unit.
pub fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (x - fx, y - fy);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let a = hash(ix, iy, seed);
    let b = hash(ix + 1, iy, seed);
    let c = hash(ix, iy + 1, seed);
    let d = hash(ix + 1, iy + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

fn smoothstep(e0: f32, e1: f32, v: f32) -> f32 {
    let t = ((v - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of a dab the tip lets through at the pixel centre (x, y)
/// of the picture: `d01` is the distance from the dab's centre over its
/// radius, `dir` the stroke's direction (a unit vector) and `pressure`
/// from 0 to 1 (1 with the mouse). The grain is fixed to the picture, so
/// going over a place again fills the same hollows, as on paper.
pub fn tip_factor(tip: BrushTip, x: f32, y: f32, d01: f32, dir: (f32, f32), pressure: f32) -> f32 {
    let p = pressure.clamp(0.0, 1.0);
    match tip {
        BrushTip::Round => 1.0,
        BrushTip::Chalk => {
            let g = 0.65 * noise(x * 0.9, y * 0.9, 11) + 0.35 * noise(x * 0.3, y * 0.3, 12);
            // Pressing harder fills deeper into the grain.
            let level = 0.62 - 0.32 * p;
            smoothstep(level - 0.08, level + 0.08, g)
        }
        BrushTip::Charcoal => {
            // Along the stroke and across it: streaks run with the stroke.
            let u = x * dir.0 + y * dir.1;
            let v = y * dir.0 - x * dir.1;
            let streak = noise(u * 0.08, v * 0.9, 21);
            let grain = noise(x * 0.7, y * 0.7, 22);
            let g = 0.55 * streak + 0.45 * grain;
            let level = 0.58 - 0.3 * p;
            // A ragged edge.
            let edge = 1.0 - smoothstep(0.75, 1.0, d01 + 0.25 * (grain - 0.5));
            smoothstep(level - 0.1, level + 0.1, g) * edge
        }
        BrushTip::Watercolor => {
            // Pigment gathers at the edge and settles in the paper.
            let rim = 0.55 + 0.45 * smoothstep(0.55, 0.95, d01);
            let settle = 0.8 + 0.2 * noise(x * 0.12, y * 0.12, 31);
            rim * settle
        }
        BrushTip::Airbrush => 1.0,
    }
}

/// The airbrush's own falloff (it ignores the hardness): soft all the
/// way from the centre.
pub fn airbrush_weight(d01: f32) -> f32 {
    if d01 >= 1.0 {
        return 0.0;
    }
    let t = 1.0 - d01 * d01;
    t * t
}

/// How much of the colour under it the watercolour tip mixes into its
/// paint, 0 to 1.
pub const WATER_MIX: f32 = 0.3;

// ---------------------------------------------------------------------
// Symmetry
// ---------------------------------------------------------------------

/// How the brush repeats each dab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Symmetry {
    #[default]
    Off,
    /// Mirrored left to right across an up-down line.
    Vertical,
    /// Mirrored top to bottom across a left-right line.
    Horizontal,
    /// Both: four copies.
    Both,
    /// Turned round the centre `count` times.
    Radial,
    /// Turned round the centre and each copy mirrored too.
    Kaleidoscope,
}

impl Symmetry {
    pub const ALL: [Symmetry; 6] = [
        Symmetry::Off,
        Symmetry::Vertical,
        Symmetry::Horizontal,
        Symmetry::Both,
        Symmetry::Radial,
        Symmetry::Kaleidoscope,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Symmetry::Off => "pixel.sym.off",
            Symmetry::Vertical => "pixel.sym.vertical",
            Symmetry::Horizontal => "pixel.sym.horizontal",
            Symmetry::Both => "pixel.sym.both",
            Symmetry::Radial => "pixel.sym.radial",
            Symmetry::Kaleidoscope => "pixel.sym.kaleidoscope",
        }
    }

    pub fn is_radial(self) -> bool {
        matches!(self, Symmetry::Radial | Symmetry::Kaleidoscope)
    }
}

/// The places a dab at (x, y) with the tip turned `angle` degrees is
/// repeated at, itself first, each with its tip's angle: `center` is the
/// symmetry's centre in picture pixels, `count` the copies round it.
pub fn symmetry_points(
    sym: Symmetry,
    count: u32,
    center: (f32, f32),
    x: f32,
    y: f32,
    angle: f32,
) -> Vec<(f32, f32, f32)> {
    let (cx, cy) = center;
    let (dx, dy) = (x - cx, y - cy);
    match sym {
        Symmetry::Off => vec![(x, y, angle)],
        Symmetry::Vertical => vec![(x, y, angle), (cx - dx, y, -angle)],
        Symmetry::Horizontal => vec![(x, y, angle), (x, cy - dy, -angle)],
        Symmetry::Both => vec![
            (x, y, angle),
            (cx - dx, y, -angle),
            (x, cy - dy, -angle),
            (cx - dx, cy - dy, angle),
        ],
        Symmetry::Radial | Symmetry::Kaleidoscope => {
            let n = count.clamp(2, 64);
            let mut out = Vec::with_capacity(n as usize * 2);
            for k in 0..n {
                let turn = k as f32 * 360.0 / n as f32;
                let (s, c) = turn.to_radians().sin_cos();
                out.push((cx + dx * c - dy * s, cy + dx * s + dy * c, angle + turn));
                if sym == Symmetry::Kaleidoscope {
                    // The copy mirrored across its slice's middle line.
                    let (mx, my) = (dx, -dy);
                    out.push((cx + mx * c - my * s, cy + mx * s + my * c, -angle + turn));
                }
            }
            out
        }
    }
}

/// The lines the symmetry mirrors across (or the spokes it turns round),
/// for the guide drawn over the picture: each from one end to the other,
/// picture pixels, inside a picture `w` by `h`.
pub fn symmetry_guides(
    sym: Symmetry,
    count: u32,
    center: (f32, f32),
    w: f32,
    h: f32,
) -> Vec<[(f32, f32); 2]> {
    let (cx, cy) = center;
    let reach = (w * w + h * h).sqrt();
    match sym {
        Symmetry::Off => Vec::new(),
        Symmetry::Vertical => vec![[(cx, 0.0), (cx, h)]],
        Symmetry::Horizontal => vec![[(0.0, cy), (w, cy)]],
        Symmetry::Both => vec![[(cx, 0.0), (cx, h)], [(0.0, cy), (w, cy)]],
        Symmetry::Radial | Symmetry::Kaleidoscope => {
            let n = count.clamp(2, 64);
            (0..n)
                .map(|k| {
                    let t = (k as f32 * 360.0 / n as f32 - 90.0).to_radians();
                    [(cx, cy), (cx + t.cos() * reach, cy + t.sin() * reach)]
                })
                .collect()
        }
    }
}

// ---------------------------------------------------------------------
// Stabilizer
// ---------------------------------------------------------------------

/// The stabilizer: the brush hangs on a string of `len` pixels behind
/// the pointer and moves only when the string is pulled tight, so the
/// hand's shake within the string never reaches the stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rope {
    pub at: (f32, f32),
    pub len: f32,
}

impl Rope {
    pub fn new(at: (f32, f32), len: f32) -> Self {
        Rope { at, len: len.max(0.0) }
    }

    /// The brush's place once the pointer is at `to`.
    pub fn pull(&mut self, to: (f32, f32)) -> (f32, f32) {
        let (dx, dy) = (to.0 - self.at.0, to.1 - self.at.1);
        let d = (dx * dx + dy * dy).sqrt();
        if d > self.len {
            let k = (d - self.len) / d;
            self.at = (self.at.0 + dx * k, self.at.1 + dy * k);
        }
        self.at
    }
}

/// How much pen pressure changes the size, the opacity and the flow:
/// each a share from `PRESSURE_MIN` (the lightest touch) to 1.
pub const PRESSURE_MIN: f32 = 0.05;

pub fn pressure_scale(on: bool, p: f32) -> f32 {
    if on {
        PRESSURE_MIN + (1.0 - PRESSURE_MIN) * p.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------
// Saved brushes
// ---------------------------------------------------------------------

/// A brush kept by name: its tip and its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushPreset {
    pub name: String,
    pub tip: BrushTip,
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    pub scatter: f32,
    pub angle: f32,
    pub roundness: f32,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
    pub pressure_flow: bool,
    pub stabilize: f32,
}

impl Default for BrushPreset {
    fn default() -> Self {
        BrushPreset::from_opts("", &BrushOpts::default())
    }
}

impl BrushPreset {
    pub fn from_opts(name: &str, o: &BrushOpts) -> Self {
        BrushPreset {
            name: name.to_string(),
            tip: o.tip,
            size: o.size,
            hardness: o.hardness,
            opacity: o.opacity,
            flow: o.flow,
            spacing: o.spacing,
            scatter: o.scatter,
            angle: o.angle,
            roundness: o.roundness,
            pressure_size: o.pressure_size,
            pressure_opacity: o.pressure_opacity,
            pressure_flow: o.pressure_flow,
            stabilize: o.stabilize,
        }
    }

    /// Put the brush's settings in `o` (the colour stays).
    pub fn apply(&self, o: &mut BrushOpts) {
        o.tip = self.tip;
        o.size = self.size.clamp(1.0, 1000.0);
        o.hardness = self.hardness.clamp(0.0, 1.0);
        o.opacity = self.opacity.clamp(0.0, 1.0);
        o.flow = self.flow.clamp(0.01, 1.0);
        o.spacing = self.spacing.clamp(0.01, 3.0);
        o.scatter = self.scatter.clamp(0.0, 3.0);
        o.angle = self.angle;
        o.roundness = self.roundness.clamp(0.05, 1.0);
        o.pressure_size = self.pressure_size;
        o.pressure_opacity = self.pressure_opacity;
        o.pressure_flow = self.pressure_flow;
        o.stabilize = self.stabilize.clamp(0.0, 100.0);
    }
}

/// The brushes that come with the program: their i18n key and settings.
pub fn built_in() -> Vec<(&'static str, BrushPreset)> {
    let base = BrushPreset::default();
    let mk = |key: &'static str, f: &dyn Fn(&mut BrushPreset)| {
        let mut p = base.clone();
        f(&mut p);
        (key, p)
    };
    vec![
        mk("pixel.preset.soft_round", &|p| {
            p.hardness = 0.0;
            p.flow = 0.6;
        }),
        mk("pixel.preset.hard_round", &|p| {
            p.hardness = 1.0;
            p.flow = 1.0;
            p.size = 12.0;
        }),
        mk("pixel.preset.ink_pen", &|p| {
            p.hardness = 0.9;
            p.flow = 1.0;
            p.size = 8.0;
            p.spacing = 0.08;
            p.pressure_size = true;
            p.stabilize = 20.0;
        }),
        mk("pixel.preset.pencil", &|p| {
            p.tip = BrushTip::Chalk;
            p.hardness = 1.0;
            p.size = 4.0;
            p.flow = 0.8;
            p.opacity = 0.9;
            p.spacing = 0.1;
            p.pressure_opacity = true;
        }),
        mk("pixel.preset.chalk", &|p| {
            p.tip = BrushTip::Chalk;
            p.hardness = 0.8;
            p.size = 30.0;
            p.flow = 0.8;
            p.spacing = 0.12;
            p.pressure_opacity = true;
        }),
        mk("pixel.preset.charcoal", &|p| {
            p.tip = BrushTip::Charcoal;
            p.hardness = 0.7;
            p.size = 24.0;
            p.flow = 0.7;
            p.spacing = 0.1;
            p.roundness = 0.6;
            p.angle = 30.0;
            p.pressure_size = true;
        }),
        mk("pixel.preset.watercolor", &|p| {
            p.tip = BrushTip::Watercolor;
            p.hardness = 0.3;
            p.size = 60.0;
            p.flow = 0.25;
            p.opacity = 0.6;
            p.spacing = 0.1;
            p.pressure_flow = true;
        }),
        mk("pixel.preset.airbrush", &|p| {
            p.tip = BrushTip::Airbrush;
            p.hardness = 0.0;
            p.size = 80.0;
            p.flow = 0.08;
            p.spacing = 0.1;
            p.pressure_flow = true;
        }),
    ]
}

// ---------------------------------------------------------------------
// Colour range
// ---------------------------------------------------------------------

/// How near colour `a` is to colour `b`, 0 the same: a distance that
/// weighs green most and blue least, as the eye does, 0 to about 255.
fn near(a: &[u8; 4], b: &[u8; 4]) -> f32 {
    let dr = a[0] as f32 - b[0] as f32;
    let dg = a[1] as f32 - b[1] as f32;
    let db = a[2] as f32 - b[2] as f32;
    ((0.30 * dr * dr + 0.59 * dg * dg + 0.11 * db * db)).sqrt()
}

/// The selection of the pixels near any of `colors`: full where a
/// pixel's colour is one of them, fading to nothing at `fuzz` away (0 to
/// 200). See-through pixels are left out.
pub fn color_range_mask(img: &RgbaImage, colors: &[[u8; 4]], fuzz: f32) -> GrayImage {
    let (w, h) = img.dimensions();
    let mut out = GrayImage::new(w, h);
    if colors.is_empty() {
        return out;
    }
    let f = fuzz.clamp(0.0, 200.0);
    let rows: Vec<u8> = {
        let src = img.as_raw();
        let mut buf = vec![0u8; (w as usize) * (h as usize)];
        par_bands(&mut buf, w as usize, |y0, band| {
            for (i, v) in band.iter_mut().enumerate() {
                let k = (y0 * w as usize + i) * 4;
                let px = [src[k], src[k + 1], src[k + 2], src[k + 3]];
                if px[3] == 0 {
                    continue;
                }
                let d = colors.iter().map(|c| near(&px, c)).fold(f32::MAX, f32::min);
                let t = if f <= 0.0 {
                    if d < 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    1.0 - smoothstep(f * 0.5, f, d)
                };
                *v = (t * 255.0).round() as u8;
            }
        });
        buf
    };
    for (o, v) in out.pixels_mut().zip(rows) {
        *o = Luma([v]);
    }
    out
}

/// The Colour Range box while it is open: the colours picked from the
/// picture, how far round them it takes, how the result joins the
/// selection there is, and that selection (put back on Cancel).
#[derive(Debug, Clone)]
pub struct ColorRange {
    pub colors: Vec<[u8; 4]>,
    pub fuzz: f32,
    pub mode: SelectMode,
    pub before: Option<GrayImage>,
    /// The selection shown while the box is open needs working out again.
    pub dirty: bool,
}

impl ColorRange {
    pub fn new(first: [u8; 4], before: Option<GrayImage>) -> Self {
        ColorRange {
            colors: vec![first],
            fuzz: 40.0,
            mode: SelectMode::Replace,
            before,
            dirty: true,
        }
    }

    /// A colour clicked on the picture: Shift adds it, Alt takes away
    /// the picked colour nearest it, a plain click starts again with it.
    pub fn pick(&mut self, c: [u8; 4], add: bool, take: bool) {
        if take {
            if self.colors.len() > 1 {
                let i = self
                    .colors
                    .iter()
                    .enumerate()
                    .min_by(|a, b| near(a.1, &c).total_cmp(&near(b.1, &c)))
                    .map(|(i, _)| i);
                if let Some(i) = i {
                    self.colors.remove(i);
                }
            }
        } else if add {
            if !self.colors.contains(&c) {
                self.colors.push(c);
            }
        } else {
            self.colors = vec![c];
        }
        self.dirty = true;
    }
}

// ---------------------------------------------------------------------
// Several cores
// ---------------------------------------------------------------------

/// Below this many pixels a dab is worked out on one core: starting the
/// others would cost more than it saves.
pub const PAR_MIN_PIXELS: usize = 24_000;

/// How many cores to share work out on (1 in the browser).
pub fn cores() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(16)
    }
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
}

/// `f(first_row, rows)` for bands of whole rows of `buf` (rows `w` items
/// long), the bands on the computer's cores. Each band is its own, so the
/// result is the same however they are shared out.
pub fn par_bands<T: Send>(buf: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let w = w.max(1);
    let rows = buf.len() / w;
    let n = cores().min(rows.max(1));
    if n <= 1 || buf.len() < PAR_MIN_PIXELS {
        f(0, buf);
        return;
    }
    let per = rows.div_ceil(n);
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::scope(|s| {
        for (i, band) in buf.chunks_mut(per * w).enumerate() {
            let f = &f;
            s.spawn(move || f(i * per, band));
        }
    });
    #[cfg(target_arch = "wasm32")]
    f(0, buf);
}

/// `f(y, pixels, cover)` for the rows `y0..y1` of an RGBA picture `w`
/// pixels wide (`pixels` the row's x0..x1 bytes, `cover` its x0..x1
/// coverage), the rows shared out on the cores when the box is big.
#[allow(clippy::too_many_arguments)]
pub fn par_dab_rows(
    img: &mut [u8],
    cover: &mut [f32],
    w: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    f: impl Fn(usize, &mut [u8], &mut [f32]) + Sync,
) {
    if x0 >= x1 || y0 >= y1 || w == 0 {
        return;
    }
    let img = &mut img[y0 * w * 4..y1 * w * 4];
    let cover = &mut cover[y0 * w..y1 * w];
    let rows = y1 - y0;
    let n = cores().min(rows);
    let run = |first: usize, img: &mut [u8], cover: &mut [f32]| {
        for (r, (ir, cr)) in img.chunks_mut(w * 4).zip(cover.chunks_mut(w)).enumerate() {
            f(first + r, &mut ir[x0 * 4..x1 * 4], &mut cr[x0..x1]);
        }
    };
    if n <= 1 || (x1 - x0) * rows < PAR_MIN_PIXELS {
        run(y0, img, cover);
        return;
    }
    let per = rows.div_ceil(n);
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::scope(|s| {
        for (i, (ib, cb)) in img.chunks_mut(per * w * 4).zip(cover.chunks_mut(per * w)).enumerate() {
            let run = &run;
            s.spawn(move || run(y0 + i * per, ib, cb));
        }
    });
    #[cfg(target_arch = "wasm32")]
    run(y0, img, cover);
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn the_rope_holds_the_brush_until_pulled_tight() {
        let mut r = Rope::new((0.0, 0.0), 10.0);
        assert_eq!(r.pull((6.0, 0.0)), (0.0, 0.0), "shake inside the string");
        let at = r.pull((25.0, 0.0));
        assert!((at.0 - 15.0).abs() < 1e-4 && at.1.abs() < 1e-4);
        let mut none = Rope::new((0.0, 0.0), 0.0);
        assert_eq!(none.pull((3.0, 4.0)), (3.0, 4.0));
    }

    #[test]
    fn symmetry_repeats_a_dab_round_the_centre() {
        let c = (50.0, 50.0);
        assert_eq!(symmetry_points(Symmetry::Off, 4, c, 10.0, 20.0, 0.0).len(), 1);
        let v = symmetry_points(Symmetry::Vertical, 4, c, 10.0, 20.0, 30.0);
        assert_eq!(v[1], (90.0, 20.0, -30.0));
        let b = symmetry_points(Symmetry::Both, 4, c, 10.0, 20.0, 0.0);
        assert_eq!(b.len(), 4);
        assert!(b.contains(&(90.0, 80.0, 0.0)));
        let r = symmetry_points(Symmetry::Radial, 4, c, 60.0, 50.0, 0.0);
        assert_eq!(r.len(), 4);
        // A quarter turn round the centre.
        assert!((r[1].0 - 50.0).abs() < 1e-3 && (r[1].1 - 60.0).abs() < 1e-3);
        assert!((r[1].2 - 90.0).abs() < 1e-3);
        let k = symmetry_points(Symmetry::Kaleidoscope, 3, c, 60.0, 55.0, 0.0);
        assert_eq!(k.len(), 6);
        assert!((k[1].0 - 60.0).abs() < 1e-3 && (k[1].1 - 45.0).abs() < 1e-3, "mirrored");
        assert_eq!(symmetry_guides(Symmetry::Radial, 6, c, 100.0, 100.0).len(), 6);
    }

    #[test]
    fn grainy_tips_leave_hollows_and_pressure_fills_them() {
        let count = |tip, p| {
            (0..64 * 64)
                .filter(|i| tip_factor(tip, (i % 64) as f32, (i / 64) as f32, 0.2, (1.0, 0.0), p) > 0.5)
                .count()
        };
        let light = count(BrushTip::Chalk, 0.2);
        let hard = count(BrushTip::Chalk, 1.0);
        assert!(light > 100 && light < 64 * 64 - 100, "grain shows: {light}");
        assert!(hard > light, "pressing harder fills more: {hard} > {light}");
        assert!(count(BrushTip::Charcoal, 0.5) < 64 * 64);
        assert_eq!(tip_factor(BrushTip::Round, 3.0, 4.0, 0.5, (1.0, 0.0), 0.3), 1.0);
        // Watercolour is darker at the rim than in the middle.
        let mid = tip_factor(BrushTip::Watercolor, 5.0, 5.0, 0.1, (1.0, 0.0), 1.0);
        let rim = tip_factor(BrushTip::Watercolor, 5.0, 5.0, 0.95, (1.0, 0.0), 1.0);
        assert!(rim > mid);
        assert!(airbrush_weight(0.0) == 1.0 && airbrush_weight(1.0) == 0.0);
        assert!(airbrush_weight(0.5) < 1.0 && airbrush_weight(0.5) > 0.0);
    }

    #[test]
    fn a_saved_brush_gives_back_its_settings() {
        let mut o = BrushOpts {
            tip: BrushTip::Charcoal,
            size: 77.0,
            pressure_size: true,
            stabilize: 30.0,
            color: [1, 2, 3, 255],
            ..BrushOpts::default()
        };
        let p = BrushPreset::from_opts("Mine", &o);
        let text = serde_json::to_string(&p).unwrap();
        let back: BrushPreset = serde_json::from_str(&text).unwrap();
        assert_eq!(back, p);
        o = BrushOpts::default();
        back.apply(&mut o);
        assert_eq!((o.tip, o.size, o.pressure_size, o.stabilize), (BrushTip::Charcoal, 77.0, true, 30.0));
        assert_eq!(o.color, BrushOpts::default().color, "the colour stays");
        // A setting missing from an older file takes its default.
        let old: BrushPreset = serde_json::from_str(r#"{"name":"Old","size":5.0}"#).unwrap();
        assert_eq!((old.size, old.tip), (5.0, BrushTip::Round));
        assert!(built_in().len() >= 8);
    }

    #[test]
    fn colour_range_takes_the_colours_picked_and_fades_round_them() {
        let img = RgbaImage::from_fn(30, 1, |x, _| {
            if x < 10 {
                Rgba([200, 0, 0, 255])
            } else if x < 20 {
                Rgba([190, 10, 10, 255])
            } else {
                Rgba([0, 0, 200, 255])
            }
        });
        let m = color_range_mask(&img, &[[200, 0, 0, 255]], 40.0);
        assert_eq!(m.get_pixel(0, 0)[0], 255);
        assert!(m.get_pixel(15, 0)[0] > 128, "near red, mostly in");
        assert_eq!(m.get_pixel(25, 0)[0], 0, "blue left out");
        let exact = color_range_mask(&img, &[[200, 0, 0, 255]], 0.0);
        assert_eq!(exact.get_pixel(15, 0)[0], 0);
        let both = color_range_mask(&img, &[[200, 0, 0, 255], [0, 0, 200, 255]], 10.0);
        assert_eq!(both.get_pixel(25, 0)[0], 255);
        let mut cr = ColorRange::new([200, 0, 0, 255], None);
        cr.pick([0, 0, 200, 255], true, false);
        assert_eq!(cr.colors.len(), 2);
        cr.pick([0, 0, 190, 255], false, true);
        assert_eq!(cr.colors, vec![[200, 0, 0, 255]]);
        cr.pick([1, 1, 1, 255], false, false);
        assert_eq!(cr.colors, vec![[1, 1, 1, 255]]);
    }

    #[test]
    fn work_shared_on_the_cores_matches_one_core() {
        let w = 300;
        let mut a = vec![0u32; w * 200];
        par_bands(&mut a, w, |y0, band| {
            for (i, v) in band.iter_mut().enumerate() {
                *v = (y0 * w + i) as u32;
            }
        });
        assert!(a.iter().enumerate().all(|(i, v)| *v == i as u32));
        let mut img = vec![0u8; w * 200 * 4];
        let mut cover = vec![0f32; w * 200];
        par_dab_rows(&mut img, &mut cover, w, 10, 290, 5, 195, |y, px, cv| {
            for (i, c) in cv.iter_mut().enumerate() {
                *c = y as f32;
                px[i * 4] = (10 + i) as u8;
            }
        });
        assert_eq!(cover[100 * w + 50], 100.0);
        assert_eq!(cover[100 * w + 5], 0.0, "left of the box untouched");
        assert_eq!(cover[2 * w + 50], 0.0, "above the box untouched");
        assert_eq!(img[(100 * w + 50) * 4], 50);
    }

    use crate::pixel_edit::{PixelImage, PixelTool, Stroke};

    fn white(w: u32, h: u32) -> PixelImage {
        PixelImage::new(RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255])))
    }

    fn paint(o: BrushOpts, pts: &[(f32, f32, Option<f32>)], w: u32, h: u32) -> PixelImage {
        let mut pi = white(w, h);
        let mut s = Stroke::new(PixelTool::Brush, o, &pi, (0.0, 0.0));
        for (x, y, p) in pts {
            s.to_with(&mut pi, *x, *y, *p);
        }
        s.finish(&mut pi);
        pi
    }

    fn black() -> BrushOpts {
        BrushOpts {
            color: [0, 0, 0, 255],
            hardness: 1.0,
            flow: 1.0,
            size: 10.0,
            ..BrushOpts::default()
        }
    }

    #[test]
    fn pen_pressure_thins_the_stroke() {
        let o = BrushOpts {
            pressure_size: true,
            ..black()
        };
        let light = paint(o, &[(10.0, 20.0, Some(0.2)), (90.0, 20.0, Some(0.2))], 100, 40);
        let full = paint(o, &[(10.0, 20.0, Some(1.0)), (90.0, 20.0, Some(1.0))], 100, 40);
        assert_eq!(full.img.get_pixel(50, 17)[0], 0, "full pressure: full size");
        assert_eq!(light.img.get_pixel(50, 17)[0], 255, "light touch: thinner");
        assert!(light.img.get_pixel(50, 20)[0] < 128);
        // The mouse (no pressure) paints at full size.
        let mouse = paint(o, &[(10.0, 20.0, None), (90.0, 20.0, None)], 100, 40);
        assert_eq!(mouse.img.get_pixel(50, 17)[0], 0);
        // Pressure on the opacity.
        let o = BrushOpts {
            pressure_opacity: true,
            ..black()
        };
        let soft = paint(o, &[(10.0, 20.0, Some(0.5)), (90.0, 20.0, Some(0.5))], 100, 40);
        let v = soft.img.get_pixel(50, 20)[0];
        assert!(v > 90 && v < 160, "about half: {v}");
    }

    #[test]
    fn the_stabilizer_holds_the_brush_back_and_catches_up_on_release() {
        let o = black();
        let mut pi = white(100, 40);
        let mut s = Stroke::new(PixelTool::Brush, o, &pi, (0.0, 0.0)).with_stabilizer((10.0, 20.0), 30.0);
        s.to_with(&mut pi, 10.0, 20.0, None);
        s.to_with(&mut pi, 60.0, 20.0, None);
        assert_eq!(pi.img.get_pixel(25, 20)[0], 0, "pulled along");
        assert_eq!(pi.img.get_pixel(55, 20)[0], 255, "held back by the string");
        assert!(s.rope().is_some());
        s.finish(&mut pi);
        assert_eq!(pi.img.get_pixel(55, 20)[0], 0, "drawn to the release");
    }

    #[test]
    fn symmetry_paints_the_mirrored_dab() {
        let o = BrushOpts {
            symmetry: Symmetry::Vertical,
            ..black()
        };
        let pi = paint(o, &[(20.0, 20.0, None)], 100, 40);
        assert_eq!(pi.img.get_pixel(20, 20)[0], 0);
        assert_eq!(pi.img.get_pixel(80, 20)[0], 0, "mirrored across the middle");
        assert_eq!(pi.img.get_pixel(50, 20)[0], 255);
        let o = BrushOpts {
            symmetry: Symmetry::Radial,
            sym_count: 4,
            ..black()
        };
        let pi = paint(o, &[(50.0, 20.0, None)], 100, 100);
        for (x, y) in [(50, 20), (80, 50), (50, 80), (20, 50)] {
            assert_eq!(pi.img.get_pixel(x, y)[0], 0, "({x}, {y})");
        }
    }

    #[test]
    fn a_big_dab_on_several_cores_matches_one_core() {
        // A dab far bigger than the threshold against the same stroke cut
        // into dabs below it, pixel by pixel (the work per pixel is the
        // same either way).
        let o = BrushOpts {
            size: 400.0,
            hardness: 0.3,
            flow: 0.5,
            tip: BrushTip::Chalk,
            ..black()
        };
        let a = paint(o, &[(200.0, 200.0, None)], 400, 400);
        let mut pi = white(400, 400);
        let mut s = Stroke::new(PixelTool::Brush, o, &pi, (0.0, 0.0));
        s.to(&mut pi, 200.0, 200.0);
        assert_eq!(a.img, pi.img);
        // Worked out row by row on one thread for the comparison.
        let mut one = white(400, 400);
        let r = 200.0f32;
        for y in 0..400u32 {
            for x in 0..400u32 {
                let (px, py) = (x as f32 + 0.5 - 200.0, y as f32 + 0.5 - 200.0);
                let d = (px * px + py * py).sqrt();
                let mut wgt = crate::pixel_edit::dab_weight(d, 400.0, 0.3);
                if wgt <= 0.0 {
                    continue;
                }
                wgt *= tip_factor(BrushTip::Chalk, x as f32 + 0.5, y as f32 + 0.5, d / r, (1.0, 0.0), 1.0);
                if wgt <= 0.0 {
                    continue;
                }
                let c = (1.0 * wgt * 0.5).min(1.0);
                let q = *one.img.get_pixel(x, y);
                one.img.put_pixel(x, y, crate::pixel_edit::over(&q, [0, 0, 0, 255], c));
            }
        }
        assert_eq!(a.img, one.img);
    }

    #[test]
    fn the_airbrush_and_watercolour_paint() {
        let o = BrushOpts {
            tip: BrushTip::Watercolor,
            color: [0, 0, 255, 255],
            ..black()
        };
        let mut pi = PixelImage::new(RgbaImage::from_pixel(40, 40, Rgba([255, 0, 0, 255])));
        let mut s = Stroke::new(PixelTool::Brush, o, &pi, (0.0, 0.0));
        s.to(&mut pi, 20.0, 20.0);
        let px = pi.img.get_pixel(20, 20);
        assert!(px[2] > 50 && px[0] < 250, "blue with some red taken in: {px:?}");
        let o = BrushOpts {
            tip: BrushTip::Airbrush,
            flow: 0.1,
            ..black()
        };
        let mut pi = white(40, 40);
        let mut s = Stroke::new(PixelTool::Brush, o, &pi, (0.0, 0.0));
        s.to(&mut pi, 20.0, 20.0);
        let first = pi.img.get_pixel(20, 20)[0];
        std::thread::sleep(std::time::Duration::from_millis(40));
        s.to(&mut pi, 20.0, 20.0);
        assert!(pi.img.get_pixel(20, 20)[0] < first, "builds up while resting");
    }
}
