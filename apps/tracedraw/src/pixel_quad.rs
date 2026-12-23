//! The Transform and Crop tools of the image editing mode (Bitmaps > Edit
//! Inside): a box of four corners over the picture with handles.
//!
//! Transform takes the selected pixels of the layer in use (all of them
//! with no selection) and lets the box be moved, scaled, turned, slanted
//! (Skew), narrowed at one end (Perspective) or each corner put anywhere
//! (Distort); the pixels follow the box as it is dragged and go into the
//! layer with Apply (Enter), one undo step.
//!
//! Crop shows the part of the picture to keep: its handles size it (to a
//! fixed shape when one is chosen), a drag outside its corners turns it,
//! and in perspective its corners go anywhere, the part they hold made
//! square again. Apply (Enter) crops every layer, one undo step.
//!
//! The pure parts are here (the map from a box of four corners to another,
//! the handle drags, the pixels); `pixel_edit_app.rs` takes the pointer
//! and `ui/pixel_lotc.rs` draws the box and the property bar.

use crate::pixel_edit::{Dirty, PixelImage};
use image::{GrayImage, Luma, Rgba, RgbaImage};

/// A point of the picture, in its pixels.
pub type Pt = (f32, f32);

/// What dragging the box's handles does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum QuadMode {
    /// Corners and sides scale, a drag inside moves, a drag outside a
    /// corner turns.
    #[default]
    Free,
    /// A side slides along itself, slanting the box.
    Skew,
    /// A corner moves with its neighbour mirrored, narrowing one end.
    Perspective,
    /// Each corner goes where it is dragged.
    Distort,
}

impl QuadMode {
    pub const ALL: [QuadMode; 4] = [QuadMode::Free, QuadMode::Skew, QuadMode::Perspective, QuadMode::Distort];

    pub fn key(self) -> &'static str {
        match self {
            QuadMode::Free => "pixel.xf.free",
            QuadMode::Skew => "pixel.xf.skew",
            QuadMode::Perspective => "pixel.xf.perspective",
            QuadMode::Distort => "pixel.xf.distort",
        }
    }

    /// The mode the keys held with a drag ask for: Ctrl distorts,
    /// Ctrl+Shift slants, Ctrl+Alt+Shift narrows; otherwise the one
    /// chosen on the property bar.
    pub fn with_keys(self, ctrl: bool, shift: bool, alt: bool) -> QuadMode {
        match (ctrl, shift, alt) {
            (true, true, true) => QuadMode::Perspective,
            (true, true, false) => QuadMode::Skew,
            (true, false, _) => QuadMode::Distort,
            _ => self,
        }
    }
}

/// The shape the Crop box keeps.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum CropRatio {
    /// Any shape.
    #[default]
    Free,
    /// The picture's own shape.
    Original,
    /// Width to height.
    Fixed(f32, f32),
}

impl CropRatio {
    /// The shapes offered on the property bar.
    pub const OFFERED: [CropRatio; 8] = [
        CropRatio::Free,
        CropRatio::Original,
        CropRatio::Fixed(1.0, 1.0),
        CropRatio::Fixed(4.0, 3.0),
        CropRatio::Fixed(3.0, 2.0),
        CropRatio::Fixed(16.0, 9.0),
        CropRatio::Fixed(3.0, 4.0),
        CropRatio::Fixed(2.0, 3.0),
    ];

    /// Width over height for a picture `w` by `h`, `None` when free.
    pub fn aspect(self, w: u32, h: u32) -> Option<f32> {
        match self {
            CropRatio::Free => None,
            CropRatio::Original => (h > 0).then(|| w as f32 / h as f32),
            CropRatio::Fixed(a, b) => (b > 0.0).then(|| a / b),
        }
    }

    /// Its name on the property bar ("4:3"; the free and original ones
    /// by their keys).
    pub fn label(self) -> String {
        match self {
            CropRatio::Free => crate::i18n::tr("pixel.crop.ratio_free"),
            CropRatio::Original => crate::i18n::tr("pixel.crop.ratio_original"),
            CropRatio::Fixed(a, b) => format!("{a}:{b}"),
        }
    }
}

/// The settings of the two tools, kept while the editing lasts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct QuadOpts {
    pub mode: QuadMode,
    pub ratio: CropRatio,
    /// The Crop box's corners go anywhere (a crop in perspective).
    pub crop_perspective: bool,
    /// The crop takes away the pixels outside it (off: the picture keeps
    /// its pixels and only its size changes, as Canvas Size does).
    pub delete_outside: bool,
}

/// A handle of the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuadHandle {
    /// A corner: 0 top left, 1 top right, 2 bottom right, 3 bottom left.
    Corner(usize),
    /// The middle of the side from corner `i` to corner `i + 1`.
    Side(usize),
    Inside,
    /// Just outside a corner: turns the box.
    Turn,
}

/// A drag of a handle: the handle, where it began and the box then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuadDrag {
    pub handle: QuadHandle,
    pub from: Pt,
    pub start: [Pt; 4],
    /// A Crop drag that draws a new box from `from`.
    pub new_box: bool,
}

/// The Transform or Crop box being set.
#[derive(Debug, Clone)]
pub struct QuadEdit {
    /// The Crop box (else the Transform box).
    pub crop: bool,
    pub quad: [Pt; 4],
    /// The pixels' box when the transform began.
    pub b: Dirty,
    /// Transform: the pixels taken, those left behind and the selection.
    pub lifted: Option<RgbaImage>,
    pub stays: Option<RgbaImage>,
    pub sel: Option<GrayImage>,
    pub drag: Option<QuadDrag>,
    /// When the preview was last drawn and how long that took: while a
    /// handle is dragged it is drawn again once as much time has passed.
    pub drawn: Option<(web_time::Instant, std::time::Duration)>,
}

/// The four corners of box `b`, clockwise from the top left.
pub fn box_corners(b: Dirty) -> [Pt; 4] {
    let (x0, y0, x1, y1) = (b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

impl QuadEdit {
    /// A transform of the pixels of `img` that `sel` takes, in box `b`.
    pub fn transform(img: &RgbaImage, sel: Option<&GrayImage>, b: Dirty) -> QuadEdit {
        let (lifted, stays) = crate::pixel_ops::lift(img, sel);
        QuadEdit {
            crop: false,
            quad: box_corners(b),
            b,
            lifted: Some(lifted),
            stays: Some(stays),
            sel: sel.cloned(),
            drag: None,
            drawn: None,
        }
    }

    /// A crop box over the whole picture `w` by `h`, of shape `aspect`
    /// (width over height) when one is given, as large as fits.
    pub fn crop(w: u32, h: u32, aspect: Option<f32>) -> QuadEdit {
        let mut q = QuadEdit {
            crop: true,
            quad: box_corners([0, 0, w, h]),
            b: [0, 0, w, h],
            lifted: None,
            stays: None,
            sel: None,
            drag: None,
            drawn: None,
        };
        if let Some(a) = aspect {
            q.quad = fit_aspect(q.quad, a);
        }
        q
    }

    /// The box has moved from where it began.
    pub fn moved(&self) -> bool {
        self.quad != box_corners(self.b)
    }
}

/// `quad` (taken as a rectangle) made `aspect` wide to high about its
/// middle, as large as fits inside it.
pub fn fit_aspect(quad: [Pt; 4], aspect: f32) -> [Pt; 4] {
    let c = center(&quad);
    let w = dist(quad[0], quad[1]);
    let h = dist(quad[0], quad[3]);
    if w <= 0.0 || h <= 0.0 || aspect <= 0.0 {
        return quad;
    }
    let (nw, nh) = if w / h > aspect { (h * aspect, h) } else { (w, w / aspect) };
    let ux = unit(sub(quad[1], quad[0]));
    let uy = unit(sub(quad[3], quad[0]));
    let at = |a: f32, b: f32| add(c, add(mul(ux, a * nw / 2.0), mul(uy, b * nh / 2.0)));
    [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]
}

fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}
fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
fn mul(a: Pt, k: f32) -> Pt {
    (a.0 * k, a.1 * k)
}
fn dot(a: Pt, b: Pt) -> f32 {
    a.0 * b.0 + a.1 * b.1
}
fn dist(a: Pt, b: Pt) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn unit(a: Pt) -> Pt {
    let l = a.0.hypot(a.1);
    if l > 1e-6 {
        (a.0 / l, a.1 / l)
    } else {
        (1.0, 0.0)
    }
}

/// The middle of the box (the mean of its corners).
pub fn center(q: &[Pt; 4]) -> Pt {
    (
        (q[0].0 + q[1].0 + q[2].0 + q[3].0) / 4.0,
        (q[0].1 + q[1].1 + q[2].1 + q[3].1) / 4.0,
    )
}

/// The middle of side `i` (corner `i` to corner `i + 1`).
pub fn side_mid(q: &[Pt; 4], i: usize) -> Pt {
    let a = q[i % 4];
    let b = q[(i + 1) % 4];
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// Is (x, y) inside the box (any of its corners' order)?
pub fn inside(q: &[Pt; 4], x: f32, y: f32) -> bool {
    let mut odd = false;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        if (a.1 > y) != (b.1 > y) {
            let t = (y - a.1) / (b.1 - a.1);
            if x < a.0 + t * (b.0 - a.0) {
                odd = !odd;
            }
        }
    }
    odd
}

/// The handle at (x, y): a corner or a side's middle within `grab`
/// pixels, inside the box, or a turn within three times that outside a
/// corner (`turns` false: no turn handle).
pub fn hit(q: &[Pt; 4], x: f32, y: f32, grab: f32, turns: bool) -> Option<QuadHandle> {
    let p = (x, y);
    if let Some(i) = (0..4).find(|i| dist(q[*i], p) <= grab) {
        return Some(QuadHandle::Corner(i));
    }
    if let Some(i) = (0..4).find(|i| dist(side_mid(q, *i), p) <= grab) {
        return Some(QuadHandle::Side(i));
    }
    if inside(q, x, y) {
        return Some(QuadHandle::Inside);
    }
    if turns && (0..4).any(|i| dist(q[i], p) <= grab * 3.5) {
        return Some(QuadHandle::Turn);
    }
    None
}

/// (x, y) as a mix of `u` and `v`: a and b with a * u + b * v = p.
fn coords(u: Pt, v: Pt, p: Pt) -> Option<(f32, f32)> {
    let det = u.0 * v.1 - u.1 * v.0;
    if det.abs() < 1e-6 {
        return None;
    }
    Some(((p.0 * v.1 - p.1 * v.0) / det, (u.0 * p.1 - u.1 * p.0) / det))
}

/// The box `start` with `handle` dragged from `from` to `to` in `mode`;
/// `keep` keeps its shape when it scales (Shift, or a crop's fixed
/// shape).
pub fn drag(mode: QuadMode, handle: QuadHandle, start: [Pt; 4], from: Pt, to: Pt, keep: bool) -> [Pt; 4] {
    let d = sub(to, from);
    let mut q = start;
    match handle {
        QuadHandle::Inside => {
            for c in q.iter_mut() {
                *c = add(*c, d);
            }
        }
        QuadHandle::Turn => {
            let c = center(&start);
            let a0 = (from.1 - c.1).atan2(from.0 - c.0);
            let a1 = (to.1 - c.1).atan2(to.0 - c.0);
            let mut a = a1 - a0;
            if keep {
                // Shift turns by steps of 15 degrees.
                let step = 15f32.to_radians();
                a = (a / step).round() * step;
            }
            let (s, k) = a.sin_cos();
            for p in q.iter_mut() {
                let (u, v) = sub(*p, c);
                *p = (c.0 + u * k - v * s, c.1 + u * s + v * k);
            }
        }
        QuadHandle::Corner(i) => match mode {
            QuadMode::Distort => q[i] = add(start[i], d),
            QuadMode::Perspective => {
                // The neighbour on the same top or bottom side, or on the
                // same left or right side, moves the mirror way.
                if d.0.abs() >= d.1.abs() {
                    let n = i ^ 1;
                    q[i].0 += d.0;
                    q[n].0 -= d.0;
                } else {
                    let n = 3 - i;
                    q[i].1 += d.1;
                    q[n].1 -= d.1;
                }
            }
            QuadMode::Free | QuadMode::Skew => {
                let o = start[(i + 2) % 4];
                let u = sub(start[1], start[0]);
                let v = sub(start[3], start[0]);
                if let (Some((a0, b0)), Some((a1, b1))) =
                    (coords(u, v, sub(start[i], o)), coords(u, v, sub(add(start[i], d), o)))
                {
                    let mut sx = if a0.abs() > 1e-6 { a1 / a0 } else { 1.0 };
                    let mut sy = if b0.abs() > 1e-6 { b1 / b0 } else { 1.0 };
                    if keep {
                        let s = if sx.abs() > sy.abs() { sx } else { sy };
                        sx = s;
                        sy = s;
                    }
                    for (k, p) in q.iter_mut().enumerate() {
                        if let Some((a, b)) = coords(u, v, sub(start[k], o)) {
                            *p = add(o, add(mul(u, a * sx), mul(v, b * sy)));
                        }
                    }
                }
            }
        },
        QuadHandle::Side(i) => {
            let (a, b) = (i % 4, (i + 1) % 4);
            let along = unit(sub(start[b], start[a]));
            match mode {
                QuadMode::Free => {
                    // Out from the middle of the side across from it.
                    let out = unit(sub(side_mid(&start, i), side_mid(&start, i + 2)));
                    let k = dot(d, out);
                    q[a] = add(start[a], mul(out, k));
                    q[b] = add(start[b], mul(out, k));
                    if keep {
                        // Shift scales the other way too, about the middle.
                        let len = dist(side_mid(&start, i), side_mid(&start, i + 2));
                        if len > 1e-3 {
                            let s = (len + k) / len;
                            let grow = dist(start[a], start[b]) * (s - 1.0) / 2.0;
                            let near = side_mid(&start, i);
                            let far = side_mid(&start, i + 2);
                            for (idx, p) in q.iter_mut().enumerate() {
                                let mid = if idx == a || idx == b { near } else { far };
                                let sgn = if dot(sub(start[idx], mid), along) >= 0.0 { 1.0 } else { -1.0 };
                                *p = add(*p, mul(along, sgn * grow));
                            }
                        }
                    }
                }
                QuadMode::Skew => {
                    let k = dot(d, along);
                    q[a] = add(start[a], mul(along, k));
                    q[b] = add(start[b], mul(along, k));
                }
                QuadMode::Perspective => {
                    let k = dot(d, along);
                    q[a] = add(start[a], mul(along, -k));
                    q[b] = add(start[b], mul(along, k));
                }
                QuadMode::Distort => {
                    q[a] = add(start[a], d);
                    q[b] = add(start[b], d);
                }
            }
        }
    }
    q
}

/// The projective map taking the four points `from` to the four points
/// `to` (3 by 3, row by row, the last entry 1); `None` when three of
/// either lie on a line.
pub fn homography(from: [Pt; 4], to: [Pt; 4]) -> Option<[f64; 9]> {
    // a x + b y + c - g x X - h y X = X, d x + e y + f - g x Y - h y Y = Y
    let mut m = [[0f64; 9]; 8];
    for k in 0..4 {
        let (x, y) = (from[k].0 as f64, from[k].1 as f64);
        let (tx, ty) = (to[k].0 as f64, to[k].1 as f64);
        m[2 * k] = [x, y, 1.0, 0.0, 0.0, 0.0, -x * tx, -y * tx, tx];
        m[2 * k + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -x * ty, -y * ty, ty];
    }
    for col in 0..8 {
        let piv = (col..8).max_by(|a, b| m[*a][col].abs().total_cmp(&m[*b][col].abs()))?;
        if m[piv][col].abs() < 1e-9 {
            return None;
        }
        m.swap(col, piv);
        let p = m[col][col];
        for v in m[col].iter_mut() {
            *v /= p;
        }
        for r in 0..8 {
            if r != col {
                let f = m[r][col];
                if f != 0.0 {
                    let row = m[col];
                    for (v, rv) in m[r].iter_mut().zip(row.iter()) {
                        *v -= f * rv;
                    }
                }
            }
        }
    }
    let h: [f64; 9] = [m[0][8], m[1][8], m[2][8], m[3][8], m[4][8], m[5][8], m[6][8], m[7][8], 1.0];
    h.iter().all(|v| v.is_finite()).then_some(h)
}

/// Point `p` through map `h`; `None` past the map's horizon.
pub fn map(h: &[f64; 9], p: Pt) -> Option<Pt> {
    let (x, y) = (p.0 as f64, p.1 as f64);
    let w = h[6] * x + h[7] * y + h[8];
    if w.abs() < 1e-9 {
        return None;
    }
    Some((
        ((h[0] * x + h[1] * y + h[2]) / w) as f32,
        ((h[3] * x + h[4] * y + h[5]) / w) as f32,
    ))
}

/// The box is drawn the right way round with no side crossing another:
/// a box that folds over itself cannot be mapped.
pub fn is_proper(q: &[Pt; 4]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let a = sub(q[(i + 1) % 4], q[i]);
        let b = sub(q[(i + 2) % 4], q[(i + 1) % 4]);
        let z = a.0 * b.1 - a.1 * b.0;
        if z.abs() < 1e-4 {
            return false;
        }
        if sign == 0.0 {
            sign = z.signum();
        } else if z.signum() != sign {
            return false;
        }
    }
    true
}

/// The pixels of `src` within box `b` drawn into box `quad` over `under`
/// (a picture of the same size), and `sel` taken the same way. `None`
/// when the box cannot be mapped.
pub fn warp_into(
    src: &RgbaImage,
    under: &RgbaImage,
    sel: Option<&GrayImage>,
    b: Dirty,
    quad: [Pt; 4],
) -> Option<(RgbaImage, Option<GrayImage>)> {
    if !is_proper(&quad) {
        return None;
    }
    let h = homography(quad, box_corners(b))?;
    let (w, ht) = under.dimensions();
    let mut out = under.clone();
    let mut new_sel = sel.map(|_| GrayImage::new(w, ht));
    let xs = quad.iter().map(|p| p.0);
    let ys = quad.iter().map(|p| p.1);
    let x0 = xs.clone().fold(f32::INFINITY, f32::min).floor().max(0.0) as u32;
    let x1 = (xs.fold(f32::NEG_INFINITY, f32::max).ceil().max(0.0) as u32).min(w);
    let y0 = ys.clone().fold(f32::INFINITY, f32::min).floor().max(0.0) as u32;
    let y1 = (ys.fold(f32::NEG_INFINITY, f32::max).ceil().max(0.0) as u32).min(ht);
    let (bx0, by0, bx1, by1) = (b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32);
    for y in y0..y1 {
        for x in x0..x1 {
            let Some((u, v)) = map(&h, (x as f32 + 0.5, y as f32 + 0.5)) else {
                continue;
            };
            if u < bx0 || v < by0 || u > bx1 || v > by1 {
                continue;
            }
            if let Some(q) = crate::pixel_edit::sample_bilinear(src, u - 0.5, v - 0.5) {
                if q[3] > 0 {
                    let base = *out.get_pixel(x, y);
                    out.put_pixel(x, y, crate::pixel_edit::over(&base, [q[0], q[1], q[2], q[3]], 1.0));
                }
            }
            if let (Some(ns), Some(m)) = (new_sel.as_mut(), sel) {
                let (mx, my) = ((u - 0.5).round().max(0.0) as u32, (v - 0.5).round().max(0.0) as u32);
                if let Some(s) = m.get_pixel_checked(mx, my) {
                    ns.put_pixel(x, y, *s);
                }
            }
        }
    }
    Some((out, new_sel))
}

/// The transform's result: the layer's pixels and the selection.
pub fn transformed(q: &QuadEdit) -> Option<(RgbaImage, Option<GrayImage>)> {
    let (src, under) = (q.lifted.as_ref()?, q.stays.as_ref()?);
    warp_into(src, under, q.sel.as_ref(), q.b, q.quad)
}

/// The size of the picture a crop to `quad` makes: its sides' lengths
/// (the longer of two facing sides in perspective).
pub fn crop_size(quad: &[Pt; 4]) -> (u32, u32) {
    let w = dist(quad[0], quad[1]).max(dist(quad[3], quad[2]));
    let h = dist(quad[0], quad[3]).max(dist(quad[1], quad[2]));
    (w.round().max(1.0) as u32, h.round().max(1.0) as u32)
}

/// The box is upright with its corners on whole pixels: the crop then
/// takes the pixels as they are (and text layers stay text).
pub fn is_plain_box(q: &[Pt; 4]) -> Option<(i64, i64, u32, u32)> {
    let whole = |v: f32| (v - v.round()).abs() < 0.01;
    let upright = (q[0].1 - q[1].1).abs() < 0.01
        && (q[3].1 - q[2].1).abs() < 0.01
        && (q[0].0 - q[3].0).abs() < 0.01
        && (q[1].0 - q[2].0).abs() < 0.01;
    if !upright || !q.iter().all(|p| whole(p.0) && whole(p.1)) {
        return None;
    }
    let (x0, y0) = (q[0].0.min(q[2].0).round(), q[0].1.min(q[2].1).round());
    let (x1, y1) = (q[0].0.max(q[2].0).round(), q[0].1.max(q[2].1).round());
    let (w, h) = ((x1 - x0) as i64, (y1 - y0) as i64);
    (w > 0 && h > 0).then_some((x0 as i64, y0 as i64, w as u32, h as u32))
}

/// Round an upright crop box's corners to whole pixels (one turned or in
/// perspective is left as it is).
pub fn snap_box(q: [Pt; 4]) -> [Pt; 4] {
    let r = q.map(|p| (p.0.round(), p.1.round()));
    if is_plain_box(&r).is_some() {
        r
    } else {
        q
    }
}

/// Crop every layer of `pi` to `quad`: an upright box on whole pixels
/// cuts the pixels as they are (reaching past the picture adds clear
/// pixels); a turned box or one in perspective is drawn square into a
/// picture of [`crop_size`]. One step for the caller's undo.
pub fn crop_to(pi: &mut PixelImage, quad: [Pt; 4]) -> Option<Dirty> {
    if !is_proper(&quad) {
        return None;
    }
    if let Some((x0, y0, w, h)) = is_plain_box(&quad) {
        let cut = |img: &RgbaImage| -> RgbaImage {
            let mut out = RgbaImage::new(w, h);
            image::imageops::overlay(&mut out, img, -x0, -y0);
            out
        };
        let cut_mask = |m: &GrayImage| -> GrayImage {
            let mut out = GrayImage::from_pixel(w, h, Luma([255]));
            image::imageops::replace(&mut out, m, -x0, -y0);
            out
        };
        pi.img = cut(&pi.img);
        for l in &mut pi.layers {
            if l.img.width() > 0 {
                l.img = cut(&l.img);
            }
            if let Some(m) = &l.mask {
                l.mask = Some(cut_mask(m));
            }
        }
        pi.sel = None;
        pi.origin = (pi.origin.0 + x0, pi.origin.1 + y0);
        return Some([0, 0, w, h]);
    }
    let (w, h) = crop_size(&quad);
    let (fw, fh) = (w as f32, h as f32);
    let hm = homography([(0.0, 0.0), (fw, 0.0), (fw, fh), (0.0, fh)], quad)?;
    let draw = |img: &RgbaImage| -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            map(&hm, (x as f32 + 0.5, y as f32 + 0.5))
                .and_then(|(u, v)| crate::pixel_edit::sample_bilinear(img, u - 0.5, v - 0.5))
                .unwrap_or(Rgba([0, 0, 0, 0]))
        })
    };
    let draw_mask = |m: &GrayImage| -> GrayImage {
        GrayImage::from_fn(w, h, |x, y| {
            map(&hm, (x as f32 + 0.5, y as f32 + 0.5))
                .and_then(|(u, v)| m.get_pixel_checked(u.max(0.0) as u32, v.max(0.0) as u32).copied())
                .unwrap_or(Luma([255]))
        })
    };
    pi.img = draw(&pi.img);
    for l in &mut pi.layers {
        if l.img.width() > 0 {
            l.img = draw(&l.img);
        }
        if let Some(m) = &l.mask {
            l.mask = Some(draw_mask(m));
        }
        // A text layer cut slanted keeps its pixels, not its text.
        l.text = None;
    }
    pi.sel = None;
    let tl = quad.iter().fold((f32::INFINITY, f32::INFINITY), |a, p| (a.0.min(p.0), a.1.min(p.1)));
    pi.origin = (pi.origin.0 + tl.0.round() as i64, pi.origin.1 + tl.1.round() as i64);
    Some([0, 0, w, h])
}

// ---------------------------------------------------------------------
// In the image editing mode
// ---------------------------------------------------------------------

use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::PixelEdit;

/// How near a handle a press must be, screen points.
pub const GRAB: f32 = 8.0;

impl PixelEdit {
    /// The Transform box over the selected pixels of the layer in use (or
    /// its pixels that are not clear, or the picture), or the Crop box
    /// over the whole picture.
    pub fn start_quad(&mut self, crop: bool) {
        let (w, h) = self.pi.img.dimensions();
        if w == 0 || h == 0 {
            return;
        }
        self.effect = None;
        self.preview = None;
        self.quad = Some(if crop {
            QuadEdit::crop(w, h, self.quad_opts.ratio.aspect(w, h))
        } else {
            let b = crate::pixel_ops::pick_box(&self.pi);
            QuadEdit::transform(&self.pi.img, self.pi.sel.as_ref(), b)
        });
        self.view.borrow_mut().full = true;
    }

    /// The transform shown in place of the layer in use.
    pub fn refresh_quad(&mut self) {
        let Some(q) = self.quad.as_mut() else {
            return;
        };
        if q.crop {
            return;
        }
        let started = web_time::Instant::now();
        if let Some((img, _)) = transformed(q) {
            self.preview = Some(img);
        }
        q.drawn = Some((web_time::Instant::now(), started.elapsed()));
        self.view.borrow_mut().full = true;
    }

    /// [`Self::refresh_quad`] while a handle is dragged, once as much time
    /// has passed as the last drawing took, so a large picture keeps up.
    fn refresh_quad_live(&mut self) {
        let due = self.quad.as_ref().and_then(|q| q.drawn).is_none_or(|(at, took)| at.elapsed() >= took);
        if due {
            self.refresh_quad();
        }
    }

    /// The box applied: the transform put into the layer, or the picture
    /// cropped; one undo step. A box not moved changes nothing.
    pub fn apply_quad(&mut self) {
        let Some(q) = self.quad.take() else {
            return;
        };
        self.preview = None;
        if q.crop {
            let quad = snap_box(q.quad);
            if quad != box_corners(q.b) && self.apply_all(true, |pi| crop_to(pi, quad)) {
                let (w, h) = self.pi.img.dimensions();
                for i in 0..self.pi.layers.len() {
                    if self.pi.layers[i].fill.is_some() {
                        self.render_fill_layer(i);
                    }
                }
                let area = self.ws_area;
                self.ws.fit(area, w, h, false);
            }
        } else if q.moved() {
            if let Some((img, sel)) = transformed(&q) {
                let (w, h) = img.dimensions();
                self.apply(true, |pi| {
                    pi.img = img;
                    pi.sel = sel;
                    Some([0, 0, w, h])
                });
            }
        }
        self.view.borrow_mut().full = true;
        self.view.borrow_mut().sel_changed = true;
    }

    /// The box left off; the picture as it was.
    pub fn cancel_quad(&mut self) {
        if let Some(q) = self.quad.take() {
            if !q.crop {
                self.preview = None;
            }
            self.view.borrow_mut().full = true;
        }
    }

    /// Another tool taken: the transform goes in, the crop box goes.
    pub fn leave_quad_for_other_tool(&mut self) {
        let Some(q) = self.quad.as_ref() else {
            return;
        };
        let keep = if q.crop { PixelTool::Crop } else { PixelTool::Transform };
        if self.tool != keep {
            if q.crop {
                self.cancel_quad();
            } else {
                self.apply_quad();
            }
        }
    }

    /// The fill layer `i`'s pixels drawn again from its settings.
    pub fn render_fill_layer(&mut self, i: usize) {
        let (w, h) = self.pi.img.dimensions();
        let Some(f) = self.pi.layers.get(i).and_then(|l| l.fill) else {
            return;
        };
        let px = f.render(w, h);
        if i == self.pi.active {
            self.pi.img = px;
        } else if let Some(l) = self.pi.layers.get_mut(i) {
            l.img = px;
        }
        self.view.borrow_mut().full = true;
        self.bump();
    }

    /// The Transform and Crop tools' pointer at (x, y) in the picture's
    /// pixels: a status line key when there is something to say.
    pub fn quad_input(
        &mut self,
        response: &egui::Response,
        x: f32,
        y: f32,
        mods: egui::Modifiers,
        screen_per_px: f32,
    ) -> Option<&'static str> {
        use egui::{CursorIcon, PointerButton};
        let crop = self.tool == PixelTool::Crop;
        let pressed = response.contains_pointer() && response.ctx.input(|i| i.pointer.primary_pressed());
        let dragged = response.dragged_by(PointerButton::Primary);
        let stopped = response.drag_stopped_by(PointerButton::Primary)
            || (response.ctx.input(|i| i.pointer.any_released())
                && self.quad.as_ref().is_some_and(|q| q.drag.is_some()));
        if !crop && self.pi.active_locked() {
            return pressed.then_some("pixel.status.layer_locked");
        }
        if self.quad.as_ref().is_none_or(|q| q.crop != crop) {
            self.cancel_quad();
            self.start_quad(crop);
        }
        let (w, h) = self.pi.img.dimensions();
        let aspect = self.quad_opts.ratio.aspect(w, h);
        let opts = self.quad_opts;
        let grab = GRAB / screen_per_px.max(1e-6);
        let q = self.quad.as_mut()?;
        let over = hit(&q.quad, x, y, grab, true);
        if pressed {
            let (handle, new_box) = match over {
                Some(hd) => (hd, false),
                None if crop => (QuadHandle::Corner(2), true),
                None => (QuadHandle::Turn, false),
            };
            q.drag = Some(QuadDrag {
                handle,
                from: (x, y),
                start: q.quad,
                new_box,
            });
        } else if dragged {
            if let Some(d) = q.drag {
                if d.new_box {
                    let (mut x1, mut y1) = (x, y);
                    if let Some(a) = aspect {
                        let (dx, dy) = (x1 - d.from.0, y1 - d.from.1);
                        let wdt = dx.abs().max(dy.abs() * a);
                        x1 = d.from.0 + wdt * dx.signum();
                        y1 = d.from.1 + wdt / a * if dy == 0.0 { 1.0 } else { dy.signum() };
                    }
                    let (x0, y0) = d.from;
                    let (l, r) = (x0.min(x1), x0.max(x1));
                    let (t, b) = (y0.min(y1), y0.max(y1));
                    if r - l >= 1.0 && b - t >= 1.0 {
                        q.quad = [(l, t), (r, t), (r, b), (l, b)];
                    }
                } else {
                    let mode = if crop {
                        if opts.crop_perspective && matches!(d.handle, QuadHandle::Corner(_)) {
                            QuadMode::Distort
                        } else {
                            QuadMode::Free
                        }
                    } else {
                        opts.mode.with_keys(mods.command, mods.shift, mods.alt)
                    };
                    let keep = (mods.shift && !mods.command) || (crop && aspect.is_some());
                    let next = drag(mode, d.handle, d.start, d.from, (x, y), keep);
                    if is_proper(&next) {
                        q.quad = next;
                    }
                }
                if !crop {
                    self.refresh_quad_live();
                }
            }
        }
        let q = self.quad.as_mut()?;
        if stopped && q.drag.is_some() {
            q.drag = None;
            if q.crop {
                q.quad = snap_box(q.quad);
            } else {
                self.refresh_quad();
            }
        }
        let moving = self.quad.as_ref().is_some_and(|q| q.drag.is_some());
        response.ctx.set_cursor_icon(match (moving, over) {
            (true, _) => CursorIcon::Grabbing,
            (_, Some(QuadHandle::Inside)) => CursorIcon::Move,
            (_, Some(QuadHandle::Turn)) => CursorIcon::Alias,
            (_, Some(_)) => CursorIcon::Grab,
            (_, None) if crop => CursorIcon::Crosshair,
            (_, None) => CursorIcon::Alias,
        });
        None
    }
}

/// The box drawn over the picture: its outline and handles; a crop box
/// darkens what it leaves out and shows lines at thirds.
pub fn draw_quad(pe: &PixelEdit, painter: &egui::Painter, map: &dyn Fn(f32, f32) -> egui::Pos2) {
    use egui::{Color32, Shape, Stroke};
    let Some(q) = pe.quad.as_ref() else {
        return;
    };
    let pts = q.quad.map(|p| map(p.0, p.1));
    let blue = Color32::from_rgb(0x1E, 0x7C, 0xE8);
    if q.crop {
        let (w, h) = pe.pi.img.dimensions();
        let pic = [map(0.0, 0.0), map(w as f32, 0.0), map(w as f32, h as f32), map(0.0, h as f32)];
        let shade = Color32::from_black_alpha(130);
        for i in 0..4 {
            let j = (i + 1) % 4;
            painter.add(Shape::convex_polygon(vec![pic[i], pic[j], pts[j], pts[i]], shade, Stroke::NONE));
        }
        // Lines at thirds, to place what matters.
        let thin = Stroke::new(1.0, Color32::from_white_alpha(110));
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let lerp = |a: egui::Pos2, b: egui::Pos2| a + (b - a) * t;
            painter.line_segment([lerp(pts[0], pts[1]), lerp(pts[3], pts[2])], thin);
            painter.line_segment([lerp(pts[0], pts[3]), lerp(pts[1], pts[2])], thin);
        }
        let (cw, ch) = crop_size(&q.quad);
        let label = format!("{cw} \u{d7} {ch}");
        painter.text(
            pts[2] + egui::vec2(6.0, 6.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(12.0),
            Color32::WHITE,
        );
    }
    let mut ring = pts.to_vec();
    ring.push(pts[0]);
    painter.add(Shape::line(ring.clone(), Stroke::new(3.0, Color32::from_white_alpha(160))));
    painter.add(Shape::line(ring, Stroke::new(1.0, blue)));
    let mut handles: Vec<egui::Pos2> = pts.to_vec();
    for i in 0..4 {
        let m = side_mid(&q.quad, i);
        handles.push(map(m.0, m.1));
    }
    for p in handles {
        painter.rect(
            egui::Rect::from_center_size(p, egui::vec2(7.0, 7.0)),
            0.0,
            Color32::WHITE,
            Stroke::new(1.2, blue),
            egui::StrokeKind::Middle,
        );
    }
    if !q.crop {
        let c = center(&q.quad);
        let c = map(c.0, c.1);
        painter.line_segment([c - egui::vec2(4.0, 0.0), c + egui::vec2(4.0, 0.0)], Stroke::new(1.0, blue));
        painter.line_segment([c - egui::vec2(0.0, 4.0), c + egui::vec2(0.0, 4.0)], Stroke::new(1.0, blue));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Pt, b: Pt) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn the_map_takes_each_corner_to_its_place() {
        let from = box_corners([0, 0, 10, 10]);
        let to = [(2.0, 1.0), (12.0, 3.0), (9.0, 14.0), (0.0, 10.0)];
        let h = homography(from, to).unwrap();
        for k in 0..4 {
            assert!(close(map(&h, from[k]).unwrap(), to[k]), "{k}");
        }
        // A box with three corners on one line is not a proper box.
        assert!(!is_proper(&[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (0.0, 5.0)]));
        assert!(is_proper(&to));
    }

    #[test]
    fn the_handles_scale_slant_narrow_and_distort() {
        let start = box_corners([0, 0, 100, 50]);
        // Free: the bottom right corner dragged out scales from the top left.
        let q = drag(QuadMode::Free, QuadHandle::Corner(2), start, (100.0, 50.0), (200.0, 100.0), false);
        assert!(close(q[0], (0.0, 0.0)) && close(q[2], (200.0, 100.0)) && close(q[1], (200.0, 0.0)));
        // With the shape kept a drag across only still scales both ways.
        let q = drag(QuadMode::Free, QuadHandle::Corner(2), start, (100.0, 50.0), (200.0, 50.0), true);
        assert!(close(q[2], (200.0, 100.0)), "{q:?}");
        // Skew: the top side slides along itself.
        let q = drag(QuadMode::Skew, QuadHandle::Side(0), start, (50.0, 0.0), (70.0, 30.0), false);
        assert!(close(q[0], (20.0, 0.0)) && close(q[1], (120.0, 0.0)) && close(q[2], (100.0, 50.0)));
        // Perspective: the top right corner in, the top left in to match.
        let q = drag(QuadMode::Perspective, QuadHandle::Corner(1), start, (100.0, 0.0), (80.0, 2.0), false);
        assert!(close(q[1], (80.0, 0.0)) && close(q[0], (20.0, 0.0)) && close(q[2], (100.0, 50.0)));
        // Distort: one corner alone.
        let q = drag(QuadMode::Distort, QuadHandle::Corner(3), start, (0.0, 50.0), (10.0, 70.0), false);
        assert!(close(q[3], (10.0, 70.0)) && close(q[2], (100.0, 50.0)));
        // Inside moves, outside a corner turns about the middle.
        let q = drag(QuadMode::Free, QuadHandle::Inside, start, (5.0, 5.0), (15.0, 0.0), false);
        assert!(close(q[0], (10.0, -5.0)));
        let q = drag(QuadMode::Free, QuadHandle::Turn, start, (110.0, 25.0), (50.0, 85.0), false);
        assert!(close(center(&q), (50.0, 25.0)));
        assert!(close(q[0], (75.0, -25.0)), "{q:?}");
        // The keys pick the mode.
        assert_eq!(QuadMode::Free.with_keys(true, false, false), QuadMode::Distort);
        assert_eq!(QuadMode::Free.with_keys(true, true, false), QuadMode::Skew);
        assert_eq!(QuadMode::Free.with_keys(true, true, true), QuadMode::Perspective);
        assert_eq!(QuadMode::Skew.with_keys(false, true, false), QuadMode::Skew);
    }

    #[test]
    fn handles_are_found_where_they_are() {
        let q = box_corners([10, 10, 50, 30]);
        assert_eq!(hit(&q, 11.0, 9.0, 3.0, true), Some(QuadHandle::Corner(0)));
        assert_eq!(hit(&q, 30.0, 30.5, 3.0, true), Some(QuadHandle::Side(2)));
        assert_eq!(hit(&q, 20.0, 20.0, 3.0, true), Some(QuadHandle::Inside));
        assert_eq!(hit(&q, 55.0, 35.0, 3.0, true), Some(QuadHandle::Turn));
        assert_eq!(hit(&q, 55.0, 35.0, 3.0, false), None);
        assert_eq!(hit(&q, 200.0, 200.0, 3.0, true), None);
    }

    #[test]
    fn a_transform_draws_the_pixels_into_the_new_box_over_what_stays() {
        let mut img = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 255, 255]));
        for y in 0..10 {
            for x in 0..10 {
                img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let mut sel = GrayImage::new(40, 40);
        for y in 0..10 {
            for x in 0..10 {
                sel.put_pixel(x, y, Luma([255]));
            }
        }
        let mut q = QuadEdit::transform(&img, Some(&sel), [0, 0, 10, 10]);
        assert!(!q.moved());
        // Moved to the middle and doubled.
        q.quad = box_corners([10, 10, 30, 30]);
        let (out, s) = transformed(&q).unwrap();
        assert_eq!(out.get_pixel(20, 20).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(11, 28).0, [255, 0, 0, 255]);
        // The place left is clear, the rest as it was.
        assert_eq!(out.get_pixel(3, 3)[3], 0);
        assert_eq!(out.get_pixel(35, 35).0, [0, 0, 255, 255]);
        let s = s.unwrap();
        assert_eq!(s.get_pixel(20, 20)[0], 255);
        assert_eq!(s.get_pixel(3, 3)[0], 0);
        // In perspective: narrow at the top, still red in the middle.
        q.quad = [(15.0, 10.0), (25.0, 10.0), (30.0, 30.0), (10.0, 30.0)];
        let (out, _) = transformed(&q).unwrap();
        assert_eq!(out.get_pixel(20, 20).0, [255, 0, 0, 255]);
        assert_ne!(out.get_pixel(11, 11).0, [255, 0, 0, 255]);
        // A box folded over itself is refused.
        q.quad = [(10.0, 10.0), (30.0, 30.0), (30.0, 10.0), (10.0, 30.0)];
        assert!(transformed(&q).is_none());
    }

    #[test]
    fn a_crop_cuts_every_layer_and_can_reach_past_the_picture() {
        let mut pi = PixelImage::new(RgbaImage::from_pixel(20, 10, Rgba([10, 20, 30, 255])));
        pi.img.put_pixel(5, 5, Rgba([255, 0, 0, 255]));
        let b = crop_to(&mut pi, box_corners([4, 4, 14, 9])).unwrap();
        assert_eq!(b, [0, 0, 10, 5]);
        assert_eq!(pi.img.dimensions(), (10, 5));
        assert_eq!(pi.img.get_pixel(1, 1).0, [255, 0, 0, 255]);
        assert_eq!(pi.origin, (4, 4));
        // Past the edge: clear pixels added.
        let mut pi = PixelImage::new(RgbaImage::from_pixel(10, 10, Rgba([1, 2, 3, 255])));
        crop_to(&mut pi, [(-5.0, 0.0), (10.0, 0.0), (10.0, 10.0), (-5.0, 10.0)]).unwrap();
        assert_eq!(pi.img.dimensions(), (15, 10));
        assert_eq!(pi.img.get_pixel(0, 0)[3], 0);
        assert_eq!(pi.img.get_pixel(14, 0)[3], 255);
        assert_eq!(pi.origin, (-5, 0));
    }

    #[test]
    fn a_crop_in_perspective_makes_the_slanted_part_square() {
        // A picture whose middle square is white on black.
        let mut img = RgbaImage::from_pixel(60, 60, Rgba([0, 0, 0, 255]));
        for y in 20..40 {
            for x in 20..40 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let mut pi = PixelImage::new(img);
        // A box a little inside the white square, slanted at the top.
        let q = [(24.0, 22.0), (36.0, 24.0), (38.0, 38.0), (22.0, 38.0)];
        crop_to(&mut pi, q).unwrap();
        let (w, h) = pi.img.dimensions();
        assert_eq!((w, h), crop_size(&q));
        assert!(pi.img.pixels().all(|p| p[0] > 200), "all white once squared");
    }

    #[test]
    fn crop_shapes_fit_inside_the_box() {
        let q = fit_aspect(box_corners([0, 0, 200, 100]), 1.0);
        assert!(close(q[0], (50.0, 0.0)) && close(q[2], (150.0, 100.0)));
        assert_eq!(CropRatio::Fixed(16.0, 9.0).aspect(1, 1), Some(16.0 / 9.0));
        assert_eq!(CropRatio::Original.aspect(300, 150), Some(2.0));
        assert_eq!(CropRatio::Free.aspect(300, 150), None);
        let c = QuadEdit::crop(300, 100, Some(1.0));
        assert!(close(c.quad[0], (100.0, 0.0)));
        assert!(is_plain_box(&snap_box([(0.2, 0.1), (9.8, 0.0), (10.0, 5.1), (0.0, 4.9)])).is_some());
    }

    /// #5439: Bitmaps > Perspective Crop opens the picture with the Crop
    /// tool, its corners free.
    #[test]
    fn perspective_crop_opens_the_crop_tool_with_free_corners() {
        let mut app = crate::app::App::headless();
        let img = RgbaImage::from_pixel(8, 6, Rgba([90, 120, 200, 255]));
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Bitmap {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 8.0, 6.0),
                width_px: 8,
                height_px: 6,
                png: crate::bitmap_fx::encode(&img).expect("png").into(),
                fx: None,
            })
            .expect("bitmap");
        assert!(app.perspective_crop(id));
        let pe = app.pixel_edit.as_ref().expect("editing");
        assert_eq!(pe.tool, crate::pixel_edit::PixelTool::Crop);
        assert!(pe.quad_opts.crop_perspective);
    }
}
