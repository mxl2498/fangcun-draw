//! A picture that is an enlarged copy of a smaller one (#4590): a logo
//! saved small and then blown up, smoothly or as blocks of equal pixels,
//! before it reached the person tracing it. Its edges are either soft
//! ramps several pixels wide or staircases of whole blocks, and a trace
//! of the copy as it is follows the wobble those leave (a big round edge
//! comes out as a row of small bumps, or of steps with specks of the
//! in-between colours along them).
//!
//! [`native`] finds such a picture and gives it back at the size it was
//! drawn at: the blocks read one pixel each, or the soft copy shrunk by
//! how much wider its edges are than a sharp edge. The trace is made of
//! that (enlarged again by "Enlarge small pictures first" when it is
//! on) and its curves are put back over the copy by [`Native::to_copy`].

use image::{Rgba, RgbaImage};
use kurbo::Affine;

/// The smaller picture is at least this many pixels on its longest side:
/// a trace of fewer has too little to follow.
const MIN_SIDE: f64 = 240.0;
/// At most this many times smaller.
const MAX_FACTOR: u32 = 16;
/// A step between two colours counts when its brightness changes by at
/// least this much (0 to 255): the edges of the art, not its noise.
const STRONG: f32 = 60.0;
/// Rows and columns looked at, at most, each way.
const LINES: u32 = 480;
/// Steps needed before the picture is judged at all.
const MIN_STEPS: usize = 400;
/// The share of the steps between whole blocks that says the picture is
/// made of blocks.
const BLOCK_SHARE: f64 = 0.9;
/// How wide (pixels) a sharp edge is: the art drawn at its own size
/// blends a pixel or so of its edges.
const SHARP_WIDTH: f64 = 1.3;
/// Soft copies are shrunk from this many times wider edges on.
const MIN_SOFT_FACTOR: f64 = 2.0;

/// A picture found to be an enlarged copy, at its own size.
pub struct Native {
    pub img: RgbaImage,
    /// Copy pixels per pixel of `img`, each way.
    pub scale: (f64, f64),
    /// Where `img`'s origin falls on the copy (pixels of the copy).
    pub origin: (f64, f64),
}

impl Native {
    /// From `img`'s pixel space to the copy's.
    pub fn to_copy(&self) -> Affine {
        Affine::translate(self.origin) * Affine::scale_non_uniform(self.scale.0, self.scale.1)
    }
}

fn luma(p: &Rgba<u8>) -> f32 {
    if p[3] < 128 {
        // Transparent pixels read as white paper.
        return 255.0;
    }
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// The rows (or columns) looked at: up to [`LINES`], evenly spread.
fn sampled(n: u32) -> impl Iterator<Item = u32> {
    let step = (n / LINES).max(1);
    (0..n).step_by(step as usize)
}

/// What one line of pixels says: for each strong step its place along
/// the line, and how many pixels wide its ramp is (the whole change over
/// the largest single-pixel change in it).
fn steps_of(line: &[f32], places: &mut Vec<u32>, widths: &mut Vec<f64>) {
    let n = line.len();
    if n < 3 {
        return;
    }
    let mut i = 1;
    while i < n {
        let d = line[i] - line[i - 1];
        if d.abs() < 2.0 {
            i += 1;
            continue;
        }
        // A ramp: consecutive changes of the same sign.
        let sign = d.signum();
        let start = i - 1;
        let mut end = i;
        let mut most = d.abs();
        while end + 1 < n {
            let e = line[end + 1] - line[end];
            if e.signum() != sign || e.abs() < 1.0 {
                break;
            }
            most = most.max(e.abs());
            end += 1;
            if end - start > 64 {
                break;
            }
        }
        let whole = (line[end] - line[start]).abs();
        if whole >= STRONG {
            widths.push((whole / most) as f64);
            // The single largest change marks the step's place.
            let mut at = start + 1;
            for k in start + 1..=end {
                if (line[k] - line[k - 1]).abs() >= most {
                    at = k;
                    break;
                }
            }
            places.push(at as u32);
        }
        i = end + 1;
    }
}

/// The block size and the phase of the blocks along one way, when the
/// sharp steps of `places` (single-pixel jumps) nearly all fall between
/// whole blocks: the largest such size.
fn blocks(places: &[u32]) -> Option<(u32, u32)> {
    if places.len() < MIN_STEPS {
        return None;
    }
    let mut found = None;
    for k in 2..=MAX_FACTOR {
        let mut count = vec![0usize; k as usize];
        for p in places {
            count[(p % k) as usize] += 1;
        }
        let (phase, best) = count
            .iter()
            .enumerate()
            .max_by_key(|(_, c)| **c)
            .map(|(i, c)| (i as u32, *c))?;
        if best as f64 >= BLOCK_SHARE * places.len() as f64 {
            found = Some((k, phase));
        }
    }
    found
}

/// The picture `img` at the size it was drawn at, when it is an enlarged
/// copy of a smaller one; `None` for a picture drawn at its own size.
pub fn native(img: &RgbaImage) -> Option<Native> {
    let (w, h) = img.dimensions();
    let side = w.max(h) as f64;
    if side < MIN_SIDE * MIN_SOFT_FACTOR {
        return None;
    }
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let (mut sharp_x, mut sharp_y) = (Vec::new(), Vec::new());
    let mut widths = Vec::new();
    let mut line = Vec::new();
    for y in sampled(h) {
        line.clear();
        line.extend((0..w).map(|x| luma(img.get_pixel(x, y))));
        let (mut places, mut ws) = (Vec::new(), Vec::new());
        steps_of(&line, &mut places, &mut ws);
        for (p, wd) in places.iter().zip(&ws) {
            if *wd < 1.6 {
                sharp_x.push(*p);
            }
        }
        xs.extend(places);
        widths.extend(ws);
    }
    for x in sampled(w) {
        line.clear();
        line.extend((0..h).map(|y| luma(img.get_pixel(x, y))));
        let (mut places, mut ws) = (Vec::new(), Vec::new());
        steps_of(&line, &mut places, &mut ws);
        for (p, wd) in places.iter().zip(&ws) {
            if *wd < 1.6 {
                sharp_y.push(*p);
            }
        }
        ys.extend(places);
        widths.extend(ws);
    }
    if widths.len() < MIN_STEPS {
        return None;
    }
    let most = |k: u32| (side / k as f64) >= MIN_SIDE;
    // Blocks of equal pixels: the same size both ways, nearly every sharp
    // step between two blocks.
    if sharp_x.len() * 2 >= xs.len() && sharp_y.len() * 2 >= ys.len() {
        if let (Some((kx, px)), Some((ky, py))) = (blocks(&sharp_x), blocks(&sharp_y)) {
            let k = kx.min(ky);
            if kx == ky && most(k) {
                return Some(from_blocks(img, k, px, py));
            }
        }
    }
    // A soft copy: its edges (the narrower ones, met square on) are
    // several times as wide as a sharp edge.
    widths.sort_by(|a, b| a.total_cmp(b));
    let narrow = widths[widths.len() / 4];
    let f = (narrow / SHARP_WIDTH).min(MAX_FACTOR as f64);
    if f < MIN_SOFT_FACTOR {
        return None;
    }
    let f = f.min(side / MIN_SIDE);
    if f < MIN_SOFT_FACTOR {
        return None;
    }
    let sw = ((w as f64 / f).round() as u32).max(1);
    let sh = ((h as f64 / f).round() as u32).max(1);
    let small = image::imageops::resize(img, sw, sh, image::imageops::FilterType::Triangle);
    Some(Native {
        img: small,
        scale: (w as f64 / sw as f64, h as f64 / sh as f64),
        origin: (0.0, 0.0),
    })
}

/// The picture of `k` x `k` blocks whose first whole block starts at
/// `px, py`: one pixel per block, taken at its middle (a block cut by
/// the picture's edge too).
fn from_blocks(img: &RgbaImage, k: u32, px: u32, py: u32) -> Native {
    let (w, h) = img.dimensions();
    // The cut block before the first whole one, when there is one.
    let x0 = px as i64 - if px > 0 { k as i64 } else { 0 };
    let y0 = py as i64 - if py > 0 { k as i64 } else { 0 };
    let sw = ((w as i64 - x0 + k as i64 - 1) / k as i64).max(1) as u32;
    let sh = ((h as i64 - y0 + k as i64 - 1) / k as i64).max(1) as u32;
    let small = RgbaImage::from_fn(sw, sh, |i, j| {
        let x = (x0 + (i * k + k / 2) as i64).clamp(0, w as i64 - 1) as u32;
        let y = (y0 + (j * k + k / 2) as i64).clamp(0, h as i64 - 1) as u32;
        *img.get_pixel(x, y)
    });
    Native {
        img: small,
        scale: (k as f64, k as f64),
        origin: (x0 as f64, y0 as f64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark round logo with a light band through it, its edges blended
    /// as drawn at `side` pixels.
    fn logo(side: u32) -> RgbaImage {
        let s = side as f32;
        RgbaImage::from_fn(side, side, |x, y| {
            let mut ink = 0.0f32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (x as f32 + (sx as f32 + 0.5) / 4.0) / s;
                    let py = (y as f32 + (sy as f32 + 0.5) / 4.0) / s;
                    let r = ((px - 0.5).powi(2) + (py - 0.5).powi(2)).sqrt();
                    let r2 = ((px - 0.55).powi(2) + (py - 0.75).powi(2)).sqrt();
                    if r < 0.45 && !(r2 > 0.2 && r2 < 0.27) {
                        ink += 1.0 / 16.0;
                    }
                }
            }
            let v = (255.0 - ink * 221.0) as u8;
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn a_picture_at_its_own_size_is_left_alone() {
        assert!(native(&logo(1200)).is_none());
        assert!(native(&logo(300)).is_none());
    }

    #[test]
    fn blocks_read_one_pixel_each() {
        let small = logo(300);
        let big = image::imageops::resize(&small, 1800, 1800, image::imageops::FilterType::Nearest);
        // Cut so the blocks do not start at the corner.
        let big = image::imageops::crop_imm(&big, 4, 2, 1790, 1790).to_image();
        let n = native(&big).expect("found");
        assert_eq!(n.scale, (6.0, 6.0));
        // The block starting at the copy's (2, 4) is the original's (1, 1).
        assert_eq!(n.origin, (-4.0, -2.0));
        let back = n.to_copy() * kurbo::Point::new(1.0, 1.0);
        assert_eq!((back.x, back.y), (2.0, 4.0));
        for (i, j) in [(150u32, 150u32), (40, 150), (165, 225)] {
            assert_eq!(n.img.get_pixel(i, j), small.get_pixel(i, j), "{i} {j}");
        }
    }

    #[test]
    fn a_soft_copy_is_shrunk_back() {
        let big = image::imageops::resize(&logo(300), 1800, 1800, image::imageops::FilterType::Triangle);
        let n = native(&big).expect("found");
        let f = n.scale.0;
        assert!((3.0..=8.0).contains(&f), "{f}");
        assert_eq!(n.origin, (0.0, 0.0));
    }

    /// #4590: a round logo blown up six times as blocks is traced as a
    /// few smooth curves over the copy, not as steps with specks of grey
    /// along them.
    #[test]
    fn an_enlarged_logo_is_traced_smooth() {
        let big = image::imageops::resize(&logo(300), 1800, 1800, image::imageops::FilterType::Nearest);
        let s = crate::trace::Preset::Logo.settings();
        let (traced, _) = crate::upscale::trace_unless(&big, &s, false, None).expect("traced");
        let stats = crate::trace::stats(&traced);
        assert!(stats.curves <= 4, "{stats:?}");
        assert!(stats.nodes <= 60, "{stats:?}");
        // On the copy: the round edge reaches near its sides.
        let b = traced
            .iter()
            .map(|t| kurbo::Shape::bounding_box(&t.path))
            .reduce(|a, b| a.union(b))
            .expect("curves");
        assert!((b.x0 - 90.0).abs() < 8.0 && (b.x1 - 1710.0).abs() < 8.0, "{b:?}");
    }

    #[test]
    fn a_small_copy_keeps_enough_pixels() {
        // 100 pixels blown up to 600: at most 2.5 times smaller.
        let big = image::imageops::resize(&logo(100), 600, 600, image::imageops::FilterType::Nearest);
        if let Some(n) = native(&big) {
            assert!(n.img.width() as f64 >= MIN_SIDE - 1.0, "{}", n.img.width());
        }
    }
}
