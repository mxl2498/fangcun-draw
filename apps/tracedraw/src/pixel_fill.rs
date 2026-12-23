//! Fill layers of the image editing mode (Bitmaps > Edit Inside): a layer
//! that is all one colour, a gradient or a pattern, through its mask, its
//! settings changeable at any time (its pixels are drawn from them again,
//! as a text layer's are). Painted on, it becomes plain pixels.
//!
//! The patterns are drawn here too, for the Pattern overlay of the layer
//! styles (`pixel_style.rs`).

use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

/// What a fill layer is filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum FillKind {
    #[default]
    Solid,
    Gradient,
    Pattern,
}

impl FillKind {
    pub const ALL: [FillKind; 3] = [FillKind::Solid, FillKind::Gradient, FillKind::Pattern];

    pub fn key(self) -> &'static str {
        match self {
            FillKind::Solid => "pixel.fill.solid",
            FillKind::Gradient => "pixel.fill.gradient",
            FillKind::Pattern => "pixel.fill.pattern",
        }
    }
}

/// A pattern drawn from two colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum Pattern {
    #[default]
    Checks,
    Stripes,
    Dots,
    Grid,
    Diamonds,
    Waves,
    Bricks,
    Noise,
}

impl Pattern {
    pub const ALL: [Pattern; 8] = [
        Pattern::Checks,
        Pattern::Stripes,
        Pattern::Dots,
        Pattern::Grid,
        Pattern::Diamonds,
        Pattern::Waves,
        Pattern::Bricks,
        Pattern::Noise,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Pattern::Checks => "pixel.pattern.checks",
            Pattern::Stripes => "pixel.pattern.stripes",
            Pattern::Dots => "pixel.pattern.dots",
            Pattern::Grid => "pixel.pattern.grid",
            Pattern::Diamonds => "pixel.pattern.diamonds",
            Pattern::Waves => "pixel.pattern.waves",
            Pattern::Bricks => "pixel.pattern.bricks",
            Pattern::Noise => "pixel.pattern.noise",
        }
    }

    /// How much of the second colour shows at (x, y) for a pattern of
    /// cells `size` pixels, turned `angle` degrees: 0 to 1.
    pub fn at(self, x: f32, y: f32, size: f32, angle: f32) -> f32 {
        let size = size.max(1.0);
        let (s, c) = angle.to_radians().sin_cos();
        let (u, v) = ((x * c + y * s) / size, (-x * s + y * c) / size);
        let fract = |t: f32| t - t.floor();
        // A soft edge a pixel wide.
        let edge = |d: f32| (d * size + 0.5).clamp(0.0, 1.0);
        match self {
            Pattern::Checks => (u.floor() as i64 + v.floor() as i64).rem_euclid(2) as f32,
            Pattern::Stripes => edge(0.25 - (fract(u) - 0.5).abs()),
            Pattern::Dots => {
                let (du, dv) = (fract(u) - 0.5, fract(v) - 0.5);
                edge(0.3 - du.hypot(dv))
            }
            Pattern::Grid => {
                let du = (fract(u) - 0.5).abs();
                let dv = (fract(v) - 0.5).abs();
                edge(du.max(dv) - 0.42)
            }
            Pattern::Diamonds => {
                let (du, dv) = ((fract(u) - 0.5).abs(), (fract(v) - 0.5).abs());
                edge(0.35 - (du + dv))
            }
            Pattern::Waves => {
                let w = (u * std::f32::consts::TAU).sin() * 0.2;
                edge(0.2 - (fract(v + w) - 0.5).abs())
            }
            Pattern::Bricks => {
                let row = v.floor();
                let uu = u * 0.5 + if (row as i64).rem_euclid(2) == 1 { 0.25 } else { 0.0 };
                let du = (fract(uu) - 0.5).abs() * 2.0;
                let dv = (fract(v) - 0.5).abs();
                // The mortar: second colour.
                edge(dv.max(du * 0.5) - 0.42)
            }
            Pattern::Noise => {
                let (cx, cy) = (u.floor() as i64, v.floor() as i64);
                let mut hsh = (cx.wrapping_mul(73_856_093) ^ cy.wrapping_mul(19_349_663)) as u64;
                hsh ^= hsh >> 13;
                hsh = hsh.wrapping_mul(0x5bd1_e995);
                hsh ^= hsh >> 15;
                (hsh % 1000) as f32 / 999.0
            }
        }
    }
}

/// A fill layer's settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FillLayer {
    pub kind: FillKind,
    /// Straight RGBA: the colour (Solid), the start (Gradient), the first
    /// colour (Pattern).
    pub color: [u8; 4],
    /// The gradient's end, the pattern's second colour.
    pub color2: [u8; 4],
    /// Degrees counter-clockwise from the right.
    pub angle: f32,
    /// A round gradient from the middle.
    pub radial: bool,
    /// The gradient's length as a share of the picture, 0.1 to 2; the
    /// pattern's cell, pixels.
    pub scale: f32,
    pub pattern: Pattern,
}

impl Default for FillLayer {
    fn default() -> Self {
        FillLayer {
            kind: FillKind::Solid,
            color: [255, 255, 255, 255],
            color2: [0, 0, 0, 255],
            angle: 90.0,
            radial: false,
            scale: 1.0,
            pattern: Pattern::Checks,
        }
    }
}

fn lerp(a: [u8; 4], b: [u8; 4], t: f32) -> Rgba<u8> {
    let t = t.clamp(0.0, 1.0);
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    Rgba([m(0), m(1), m(2), m(3)])
}

/// Where along a gradient of `angle` (degrees counter-clockwise from the
/// right, the way from start to end), `scale` long (a share of the box)
/// the point (x, y) of a `w` by `h` box lies, 0 to 1.
pub fn gradient_t(x: f32, y: f32, w: f32, h: f32, angle: f32, radial: bool, scale: f32) -> f32 {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let scale = scale.clamp(0.05, 4.0);
    if radial {
        let r = (w.hypot(h) / 2.0 * scale).max(1.0);
        return ((x - cx).hypot(y - cy) / r).clamp(0.0, 1.0);
    }
    let (s, c) = angle.to_radians().sin_cos();
    // y runs down in the picture: up is minus.
    let (dx, dy) = (c, -s);
    let half = ((w * dx.abs() + h * dy.abs()) / 2.0 * scale).max(1.0);
    (((x - cx) * dx + (y - cy) * dy) / half * 0.5 + 0.5).clamp(0.0, 1.0)
}

impl FillLayer {
    /// The fill on a picture `w` by `h`.
    pub fn render(&self, w: u32, h: u32) -> RgbaImage {
        let (fw, fh) = (w as f32, h as f32);
        match self.kind {
            FillKind::Solid => RgbaImage::from_pixel(w, h, Rgba(self.color)),
            FillKind::Gradient => RgbaImage::from_fn(w, h, |x, y| {
                let t = gradient_t(x as f32 + 0.5, y as f32 + 0.5, fw, fh, self.angle, self.radial, self.scale);
                lerp(self.color, self.color2, t)
            }),
            FillKind::Pattern => {
                let size = (self.scale * 16.0).max(2.0);
                RgbaImage::from_fn(w, h, |x, y| {
                    let t = self.pattern.at(x as f32 + 0.5, y as f32 + 0.5, size, self.angle - 90.0);
                    lerp(self.color, self.color2, t)
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_gradient_and_pattern_fills() {
        let solid = FillLayer {
            color: [10, 20, 30, 255],
            ..FillLayer::default()
        }
        .render(4, 3);
        assert!(solid.pixels().all(|q| q.0 == [10, 20, 30, 255]));
        // A gradient upward: black at the bottom, white at the top.
        let g = FillLayer {
            kind: FillKind::Gradient,
            color: [0, 0, 0, 255],
            color2: [255, 255, 255, 255],
            angle: 90.0,
            ..FillLayer::default()
        }
        .render(10, 100);
        assert!(g.get_pixel(5, 99)[0] < 10 && g.get_pixel(5, 0)[0] > 245);
        // Radial: the middle the start colour.
        let r = FillLayer {
            kind: FillKind::Gradient,
            radial: true,
            color: [0, 0, 0, 255],
            color2: [255, 255, 255, 255],
            ..FillLayer::default()
        }
        .render(50, 50);
        assert!(r.get_pixel(25, 25)[0] < 10 && r.get_pixel(0, 0)[0] > 200);
        // Every pattern uses both colours.
        for p in Pattern::ALL {
            let img = FillLayer {
                kind: FillKind::Pattern,
                pattern: p,
                color: [0, 0, 0, 255],
                color2: [255, 255, 255, 255],
                scale: 1.0,
                ..FillLayer::default()
            }
            .render(64, 64);
            assert!(img.pixels().any(|q| q[0] < 30), "{p:?} dark");
            assert!(img.pixels().any(|q| q[0] > 225), "{p:?} light");
        }
    }
}
