//! Effects > 3D Effects, Custom (bump map) and Texture.

use super::util::*;
use super::*;
use image::{Rgba, RgbaImage};
use std::f32::consts::{FRAC_PI_2, PI};

const CORNERS: [&str; 4] = ["top_left", "top_right", "bottom_left", "bottom_right"];

pub const THREE_D: &[EffectSpec] = &[
    EffectSpec {
        id: "rotate_3d",
        params: &[
            range("vertical", -75.0, 75.0, 15.0, 1.0),
            range("horizontal", -75.0, 75.0, 15.0, 1.0),
            check("best_fit", true),
        ],
        apply: rotate_3d,
        reach: no_reach,
    },
    EffectSpec {
        id: "cylinder",
        params: &[
            choice("cylinder_mode", &["horizontal", "vertical"], 0),
            range("percentage", -100.0, 100.0, 50.0, 1.0),
        ],
        apply: cylinder,
        reach: no_reach,
    },
    EffectSpec {
        id: "emboss",
        params: &[
            range("depth", 1.0, 20.0, 2.0, 1.0),
            range("level", 1.0, 500.0, 100.0, 1.0),
            angle("direction", 45.0),
            choice(
                "emboss_color",
                &["original_color", "gray", "black", "other"],
                1,
            ),
            color("other_color", 0xC0C0C0),
        ],
        apply: emboss,
        reach: no_reach,
    },
    EffectSpec {
        id: "page_curl",
        params: &[
            choice("corner", &CORNERS, 3),
            choice("curl_direction", &["vertical", "horizontal"], 0),
            choice("curl_type", &["opaque", "transparent"], 0),
            color("curl_color", 0xF0F0F0),
            color("background_color", 0xFFFFFF),
            range("width", 1.0, 100.0, 50.0, 1.0),
            range("height", 1.0, 100.0, 50.0, 1.0),
        ],
        apply: page_curl,
        reach: no_reach,
    },
    EffectSpec {
        id: "pinch_punch",
        params: &[
            range("amount", -100.0, 100.0, 50.0, 1.0),
            range("center_x", 0.0, 100.0, 50.0, 1.0),
            range("center_y", 0.0, 100.0, 50.0, 1.0),
        ],
        apply: pinch_punch,
        reach: no_reach,
    },
    EffectSpec {
        id: "sphere",
        params: &[
            range("amount", -100.0, 100.0, 50.0, 1.0),
            range("center_x", 0.0, 100.0, 50.0, 1.0),
            range("center_y", 0.0, 100.0, 50.0, 1.0),
        ],
        apply: sphere,
        reach: no_reach,
    },
];

pub const CUSTOM: &[EffectSpec] = &[EffectSpec {
    id: "bump_map",
    params: &[
        choice(
            "bump_source",
            &[
                "map_image",
                "map_waves",
                "map_rings",
                "map_bricks",
                "map_noise",
                "map_zigzag",
            ],
            3,
        ),
        range("depth", 1.0, 100.0, 20.0, 1.0),
        range("smoothness", 0.0, 100.0, 30.0, 1.0),
        angle("light_direction", 135.0),
        range("brightness", 0.0, 100.0, 50.0, 1.0),
    ],
    apply: bump_map,
    reach: no_reach,
}];

pub const TEXTURE: &[EffectSpec] = &[
    EffectSpec {
        id: "cobblestone",
        params: &[
            range("size", 1.0, 100.0, 20.0, 1.0),
            range("coarseness", 1.0, 100.0, 50.0, 1.0),
            range("spacing", 1.0, 100.0, 10.0, 1.0),
            angle("light_direction", 135.0),
        ],
        apply: cobblestone,
        reach: no_reach,
    },
    EffectSpec {
        id: "wrinkles",
        params: &[
            range("age", 1.0, 100.0, 50.0, 1.0),
            color("skin_color", 0x8C7C6C),
        ],
        apply: wrinkles,
        reach: no_reach,
    },
    EffectSpec {
        id: "etching",
        params: &[
            range("detail", 1.0, 100.0, 50.0, 1.0),
            range("depth", 1.0, 100.0, 50.0, 1.0),
            range("brightness", 0.0, 100.0, 50.0, 1.0),
            angle("light_direction", 135.0),
            color("metal_color", 0xB4A48C),
        ],
        apply: etching,
        reach: no_reach,
    },
    EffectSpec {
        id: "plastic",
        params: &[
            range("highlight", 1.0, 100.0, 50.0, 1.0),
            range("depth", 1.0, 100.0, 20.0, 1.0),
            range("smoothness", 1.0, 100.0, 50.0, 1.0),
            angle("light_direction", 135.0),
            color("light_color", 0xFFFFFF),
        ],
        apply: plastic,
        reach: no_reach,
    },
    EffectSpec {
        id: "relief_sculpture",
        params: &[
            range("detail", 1.0, 100.0, 50.0, 1.0),
            range("depth", 1.0, 100.0, 50.0, 1.0),
            range("smoothness", 1.0, 100.0, 50.0, 1.0),
            angle("light_direction", 135.0),
            color("surface_color", 0xC8C0B0),
        ],
        apply: relief_sculpture,
        reach: no_reach,
    },
    EffectSpec {
        id: "stone",
        params: &[
            range("detail", 1.0, 100.0, 50.0, 1.0),
            range("density", 1.0, 100.0, 50.0, 1.0),
            angle("light_direction", 135.0),
        ],
        apply: stone,
        reach: no_reach,
    },
    super::sketch::EMBOSSED_PAPER,
    super::sketch::GYPSUM_CAST,
    super::sketch::FILM_CLUMPING,
    super::sketch::CRACKED_SURFACE,
    super::sketch::QUILT_SQUARES,
];

pub fn rotate_3d(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (av, ah) = (
        p.f32("vertical").to_radians(),
        p.f32("horizontal").to_radians(),
    );
    let f = 2.0 * w.max(h);
    // Rotation: about x by the vertical angle, then about y.
    let (sv, cv) = av.sin_cos();
    let (sh, ch) = ah.sin_cos();
    let rot = |x: f32, y: f32, z: f32| -> (f32, f32, f32) {
        let (y1, z1) = (y * cv - z * sv, y * sv + z * cv);
        (x * ch + z1 * sh, y1, -x * sh + z1 * ch)
    };
    let inv = |x: f32, y: f32, z: f32| -> (f32, f32, f32) {
        let (x1, z1) = (x * ch - z * sh, x * sh + z * ch);
        (x1, y * cv + z1 * sv, -y * sv + z1 * cv)
    };
    let project = |x: f32, y: f32| {
        let (rx, ry, rz) = rot(x, y, 0.0);
        let k = f / (rz + f).max(1e-3);
        (rx * k, ry * k)
    };
    let mut scale = 1.0;
    if p.b("best_fit") {
        let mut m = (0f32, 0f32);
        for (x, y) in [
            (-w / 2.0, -h / 2.0),
            (w / 2.0, -h / 2.0),
            (-w / 2.0, h / 2.0),
            (w / 2.0, h / 2.0),
        ] {
            let (px, py) = project(x, y);
            m = (m.0.max(px.abs()), m.1.max(py.abs()));
        }
        scale = (w / 2.0 / m.0.max(1e-3)).min(h / 2.0 / m.1.max(1e-3));
    }
    let n = rot(0.0, 0.0, 1.0);
    remap(img, true, |x, y| {
        let (sx, sy) = ((x - w / 2.0) / scale, (y - h / 2.0) / scale);
        let den = n.0 * sx + n.1 * sy + n.2 * f;
        if den.abs() < 1e-6 {
            return (-1e6, -1e6);
        }
        let t = n.2 * f / den;
        let (px, py, pz) = (t * sx, t * sy, -f + t * f);
        let (u, v, _) = inv(px, py, pz);
        (u + w / 2.0, v + h / 2.0)
    })
}

pub fn cylinder(img: &RgbaImage, p: &P) -> RgbaImage {
    let k = p.f32("percentage") / 100.0;
    let vertical = p.i("cylinder_mode") == 1;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let warp = |t: f32| -> f32 {
        let t = t.clamp(-1.0, 1.0);
        if k >= 0.0 {
            t + k * (t.asin() / FRAC_PI_2 - t)
        } else {
            t + (-k) * ((t * FRAC_PI_2).sin() - t)
        }
    };
    remap(img, false, |x, y| {
        if vertical {
            let t = y / h * 2.0 - 1.0;
            (x, (warp(t) + 1.0) / 2.0 * h)
        } else {
            let t = x / w * 2.0 - 1.0;
            ((warp(t) + 1.0) / 2.0 * w, y)
        }
    })
}

pub fn emboss(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let hts = heights(img);
    let depth = p.f32("depth");
    let level = p.f32("level") / 100.0;
    let a = p.f32("direction").to_radians();
    let (dx, dy) = (a.cos() * depth, -a.sin() * depth);
    let at = |x: f32, y: f32| -> f32 {
        let xi = (x.round() as i64).clamp(0, w as i64 - 1) as u32;
        let yi = (y.round() as i64).clamp(0, h as i64 - 1) as u32;
        hts[(yi * w + xi) as usize]
    };
    let mode = p.i("emboss_color");
    let other = p.rgb("other_color");
    map_px(img, |x, y, q| {
        let d = (at(x as f32 + dx, y as f32 + dy) - at(x as f32 - dx, y as f32 - dy)) * level;
        let base: [f32; 3] = match mode {
            0 => [q[0] as f32, q[1] as f32, q[2] as f32],
            1 => [128.0; 3],
            2 => [40.0; 3],
            _ => other.map(|v| v as f32),
        };
        let k = d * 255.0;
        Rgba([
            clamp8(base[0] + k),
            clamp8(base[1] + k),
            clamp8(base[2] + k),
            q[3],
        ])
    })
}

pub fn page_curl(img: &RgbaImage, p: &P) -> RgbaImage {
    let corner = p.i("corner");
    let horizontal = p.i("curl_direction") == 1;
    let transparent = p.i("curl_type") == 1;
    let curl = p.rgb("curl_color");
    let bg = p.rgb("background_color");
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (cw, chh) = (p.f32("width") / 100.0 * w, p.f32("height") / 100.0 * h);
    map_px(img, |x, y, q| {
        // Coordinates measured from the curled corner.
        let (mut u, mut v) = (x as f32, y as f32);
        if corner == 1 || corner == 3 {
            u = w - 1.0 - u;
        }
        if corner == 2 || corner == 3 {
            v = h - 1.0 - v;
        }
        // Distance across the fold (the diagonal of the curl box).
        let s = u / cw.max(1.0) + v / chh.max(1.0);
        if s >= 1.0 {
            return *q;
        }
        let fold = 1.0 - s;
        if s < 1.0 - 2.0 * fold.min(0.5) && s < 0.5 {
            // Uncovered: the background, where the picture was.
            return Rgba([bg[0], bg[1], bg[2], q[3]]);
        }
        // On the curl: shaded by its roundness.
        let t = ((1.0 - s) * 2.0).min(1.0);
        let shade = 0.55 + 0.45 * (t * PI).sin();
        let grain = if horizontal {
            (y as f32 * 0.8).sin()
        } else {
            (x as f32 * 0.8).sin()
        } * 0.03;
        let base = if transparent {
            [q[0] as f32, q[1] as f32, q[2] as f32]
        } else {
            curl.map(|v| v as f32)
        };
        // The curl is the picture's own paper: where its pixels are
        // clear (round a turned or cut out picture, or a layer smaller
        // than the image) nothing curls, as on the rest of it (#5980).
        // It was opaque over the whole corner of the box.
        Rgba([
            clamp8(base[0] * (shade + grain)),
            clamp8(base[1] * (shade + grain)),
            clamp8(base[2] * (shade + grain)),
            q[3],
        ])
    })
}

fn radial(img: &RgbaImage, p: &P, f: impl Fn(f32, f32) -> f32) -> RgbaImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (cx, cy) = (p.f32("center_x") / 100.0 * w, p.f32("center_y") / 100.0 * h);
    let r_max = w.min(h) / 2.0;
    let k = p.f32("amount") / 100.0;
    remap(img, false, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let r = (dx * dx + dy * dy).sqrt() / r_max;
        if r >= 1.0 || r <= 1e-6 {
            return (x, y);
        }
        let s = f(r, k) / r;
        (cx + dx * s, cy + dy * s)
    })
}

/// Positive amounts pinch toward the centre, negative ones punch out.
pub fn pinch_punch(img: &RgbaImage, p: &P) -> RgbaImage {
    radial(img, p, |r, k| r.powf(1.0 - k * 0.6))
}

/// Wraps the middle over a sphere: positive amounts bulge (the middle
/// grows), negative ones dent it.
pub fn sphere(img: &RgbaImage, p: &P) -> RgbaImage {
    radial(img, p, |r, k| {
        if k >= 0.0 {
            r + k * (r * r - r)
        } else {
            r + (-k) * (r.sqrt() - r)
        }
    })
}

/// A height map 0..1 for a bump source (`map_image` uses the image).
fn bump_height(kind: usize, img: &RgbaImage, x: u32, y: u32) -> f32 {
    let (fx, fy) = (x as f32, y as f32);
    match kind {
        0 => luma(img.get_pixel(x, y)) / 255.0,
        1 => (fy * 0.3).sin() * 0.5 + 0.5,
        2 => ((fx * fx + fy * fy).sqrt() * 0.3).sin() * 0.5 + 0.5,
        3 => {
            let row = (fy / 12.0).floor() as i64;
            let bx = (fx + if row % 2 == 0 { 0.0 } else { 12.0 }) % 24.0;
            let by = fy % 12.0;
            if bx < 1.5 || by < 1.5 {
                0.0
            } else {
                0.8
            }
        }
        4 => fractal(fx, fy, 10.0, 601),
        _ => ((fx + fy) * 0.25).sin().abs(),
    }
}

pub fn bump_map(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let kind = p.i("bump_source");
    let mut hm: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| bump_height(kind, img, x, y))
        .collect();
    let smooth = p.f32("smoothness") / 100.0;
    if smooth > 0.0 {
        let hi: RgbaImage = image::ImageBuffer::from_fn(w, h, |x, y| {
            let v = clamp8(hm[(y * w + x) as usize] * 255.0);
            Rgba([v, v, v, 255])
        });
        hm = heights(&gaussian(&hi, smooth * 3.0));
    }
    let lit = shade(&hm, w, h, p.f32("light_direction"), p.f32("depth") / 10.0);
    let bright = (p.f32("brightness") - 50.0) * 1.5;
    map_px(img, |x, y, q| {
        let k = lit[(y * w + x) as usize] * 2.0;
        Rgba([
            clamp8(q[0] as f32 * k + bright),
            clamp8(q[1] as f32 * k + bright),
            clamp8(q[2] as f32 * k + bright),
            q[3],
        ])
    })
}

pub fn cobblestone(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let size = p.f32("size").max(1.0);
    let coarse = p.f32("coarseness") / 100.0;
    let spacing = p.f32("spacing") / 100.0 * size * 0.5;
    let hm: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let (fx, fy) = (x as f32, y as f32);
            let (gx, gy) = ((fx / size).floor(), (fy / size).floor());
            let mut best = (f32::MAX, f32::MAX);
            for j in -1..=1 {
                for i in -1..=1 {
                    let (cx, cy) = (gx + i as f32, gy + j as f32);
                    let px = (cx + hash01(cx as i64 as u32, cy as i64 as u32, 611)) * size;
                    let py = (cy + hash01(cx as i64 as u32, cy as i64 as u32, 612)) * size;
                    let d = ((px - fx).powi(2) + (py - fy).powi(2)).sqrt();
                    if d < best.0 {
                        best = (d, best.0);
                    } else if d < best.1 {
                        best.1 = d;
                    }
                }
            }
            let edge = best.1 - best.0;
            let stone = (edge / spacing.max(0.5)).min(1.0);
            stone * (0.8 + coarse * 0.2 * hash01(x, y, 613))
        })
        .collect();
    let lit = shade(&hm, w, h, p.f32("light_direction"), 3.0);
    map_px(img, |x, y, q| {
        let k = lit[(y * w + x) as usize] * 1.6 * (0.4 + 0.6 * hm[(y * w + x) as usize]);
        Rgba([
            clamp8(q[0] as f32 * k),
            clamp8(q[1] as f32 * k),
            clamp8(q[2] as f32 * k),
            q[3],
        ])
    })
}

pub fn wrinkles(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let age = p.f32("age") / 100.0;
    let skin = p.rgb("skin_color").map(|v| v as f32);
    let hm: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let (fx, fy) = (x as f32, y as f32);
            let wave = (fy * 0.5 + fractal(fx, fy, 12.0, 621) * 12.0).sin();
            (wave.abs() * (0.3 + 0.7 * age)).min(1.0)
        })
        .collect();
    let lit = shade(&hm, w, h, 135.0, 2.0);
    map_px(img, |x, y, q| {
        let k = lit[(y * w + x) as usize] * 1.6;
        let l = luma(q) / 255.0;
        Rgba([
            clamp8(skin[0] * k * (0.5 + l * 0.6)),
            clamp8(skin[1] * k * (0.5 + l * 0.6)),
            clamp8(skin[2] * k * (0.5 + l * 0.6)),
            q[3],
        ])
    })
}

fn metal_relief(
    img: &RgbaImage,
    detail: f32,
    depth: f32,
    smooth: f32,
    angle: f32,
    metal: [u8; 3],
    bright: f32,
) -> RgbaImage {
    let (w, h) = img.dimensions();
    let base = gaussian(img, smooth * 2.0 + (1.0 - detail) * 2.0);
    let hm = heights(&base);
    let lit = shade(&hm, w, h, angle, depth * 6.0);
    map_px(img, |x, y, q| {
        let k = lit[(y * w + x) as usize] * 2.0;
        Rgba([
            clamp8(metal[0] as f32 * k + bright),
            clamp8(metal[1] as f32 * k + bright),
            clamp8(metal[2] as f32 * k + bright),
            q[3],
        ])
    })
}

/// The picture as lines cut in a metal plate (D#4341): the plate's colour
/// lit from the light's side, the picture's edges cut into it, darker
/// with depth, and its dark parts etched deeper than its light ones.
pub fn etching(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let detail = p.f32("detail") / 100.0;
    let depth = p.f32("depth") / 100.0;
    let metal = p.rgb("metal_color");
    let bright = (p.f32("brightness") - 50.0) * 1.5;
    let base = gaussian(img, 0.4 + (1.0 - detail) * 2.5);
    let hm = heights(&base);
    let lit = shade_relative(&hm, w, h, p.f32("light_direction"), depth);
    map_px(img, |x, y, q| {
        let i = (y * w + x) as usize;
        // Dark parts of the picture are the bitten lines of the plate.
        let bite = 1.0 - depth * 0.55 * (1.0 - hm[i]);
        let k = (0.35 + lit[i] * 1.3) * bite;
        Rgba([
            clamp8(metal[0] as f32 * k + bright),
            clamp8(metal[1] as f32 * k + bright),
            clamp8(metal[2] as f32 * k + bright),
            q[3],
        ])
    })
}

pub fn relief_sculpture(img: &RgbaImage, p: &P) -> RgbaImage {
    metal_relief(
        img,
        p.f32("detail") / 100.0,
        p.f32("depth") / 100.0,
        p.f32("smoothness") / 100.0,
        p.f32("light_direction"),
        p.rgb("surface_color"),
        0.0,
    )
}

/// The side, pixels, of the smallest preview copy, up to which Plastic
/// shapes a picture with its settings as they read: a larger one is
/// shaped alike, only larger.
const PLASTIC_REF_SIDE: f32 = 240.0;

/// The picture wrapped in shiny plastic (#5244): its lights and darks
/// (and the edges of what shows of it) read as a surface, smoothed by Smoothness, raised by Depth and lit from
/// Light direction; the slopes facing the light get a glossy highlight of
/// Light color (as strong as Highlight), those facing away a shade, and
/// flat parts keep their colours. (It used to tilt the surface by the
/// change between neighbouring pixels of a blurred picture, which is
/// tiny, so most pictures came out only blurred.)
pub fn plastic(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let smooth = p.f32("smoothness") / 100.0;
    // How wide the bevels and the softening are goes with the size of the
    // picture, so the result looks like the preview, a smaller copy of
    // it: measured in pixels, a 300 dpi picture of a group got edges a
    // few pixels wide, a fraction of what the preview showed (#5386).
    // A picture no larger than the preview stays as it was.
    let size = (w.max(h) as f32 / PLASTIC_REF_SIDE).max(1.0);
    let base = gaussian(img, ((0.5 + smooth * 3.0) * size).max(0.3));
    // The surface rises with the lights of the picture and with what
    // shows of it: a shape of one flat colour on see-through pixels (text
    // made a picture) is a raised plate whose edges catch the light.
    let hm: Vec<f32> = base
        .pixels()
        .map(|q| f32::from(q[3]) / 255.0 * (0.35 + 0.65 * luma(q) / 255.0))
        .collect();
    // The slopes are read across `reach` pixels each way.
    let reach = ((1.0 + smooth * 3.0) * size).round().max(1.0) as i64;
    let lift = 2.0 + p.f32("depth") / 100.0 * 60.0;
    let hl = p.f32("highlight") / 100.0;
    let lc = p.rgb("light_color").map(|v| v as f32);
    let a = p.f32("light_direction").to_radians();
    // The light 45 degrees up, from its direction (y down).
    let light = {
        let (x, y, z) = (a.cos(), -a.sin(), 1.0f32);
        let n = (x * x + y * y + z * z).sqrt();
        [x / n, y / n, z / n]
    };
    let half = {
        let (x, y, z) = (light[0], light[1], light[2] + 1.0);
        let n = (x * x + y * y + z * z).sqrt();
        [x / n, y / n, z / n]
    };
    let shine = 12.0 + smooth * 36.0;
    let flat_spec = half[2].powf(shine);
    let at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, w as i64 - 1) as u32;
        let y = y.clamp(0, h as i64 - 1) as u32;
        hm[(y * w + x) as usize]
    };
    map_px(&base, |x, y, q| {
        let (xi, yi) = (x as i64, y as i64);
        let gx = (at(xi + reach, yi) - at(xi - reach, yi)) / (2 * reach) as f32 * lift;
        let gy = (at(xi, yi + reach) - at(xi, yi - reach)) / (2 * reach) as f32 * lift;
        let len = (gx * gx + gy * gy + 1.0).sqrt();
        let n = [-gx / len, -gy / len, 1.0 / len];
        let dot = |v: [f32; 3]| (n[0] * v[0] + n[1] * v[1] + n[2] * v[2]).max(0.0);
        // Flat parts keep their colours (k = 1).
        let k = 0.35 + 0.65 * dot(light) / light[2];
        let spec = ((dot(half).powf(shine) - flat_spec).max(0.0) / (1.0 - flat_spec)) * hl * 1.6;
        Rgba([
            clamp8(q[0] as f32 * k + lc[0] * spec),
            clamp8(q[1] as f32 * k + lc[1] * spec),
            clamp8(q[2] as f32 * k + lc[2] * spec),
            img.get_pixel(x, y)[3],
        ])
    })
}

pub fn stone(img: &RgbaImage, p: &P) -> RgbaImage {
    let (w, h) = img.dimensions();
    let detail = p.f32("detail") / 100.0;
    let density = p.f32("density") / 100.0;
    let hm: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            fractal(x as f32, y as f32, 4.0 + (1.0 - density) * 20.0, 631) * (0.5 + detail * 0.5)
        })
        .collect();
    let lit = shade(&hm, w, h, p.f32("light_direction"), 4.0);
    map_px(img, |x, y, q| {
        let k = lit[(y * w + x) as usize] * 1.7;
        Rgba([
            clamp8(q[0] as f32 * k),
            clamp8(q[1] as f32 * k),
            clamp8(q[2] as f32 * k),
            q[3],
        ])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, img: &RgbaImage) -> RgbaImage {
        apply_effect(img, &new_effect(id))
    }

    /// Plastic at its defaults shows on an ordinary picture (#5244): a
    /// soft light spot on grey gets a glossy highlight on the side facing
    /// the light and a shade on the other, while the flat grey around it
    /// keeps its colour.
    #[test]
    fn plastic_shows_a_highlight_and_a_shade() {
        let (w, h) = (80u32, 80u32);
        let img = RgbaImage::from_fn(w, h, |x, y| {
            let d = ((x as f32 - 40.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
            let v = 90.0 + 120.0 * (-(d / 14.0).powi(2)).exp();
            Rgba([v as u8, v as u8, v as u8, 255])
        });
        let out = run("plastic", &img);
        let diff = |x: u32, y: u32| out.get_pixel(x, y)[0] as i32 - img.get_pixel(x, y)[0] as i32;
        // The light comes from the top left (135 degrees): the spot's top
        // left slope shines, its bottom right slope is shaded.
        let lit = (0..20).map(|k| diff(40 - 12 + k / 4, 40 - 12 + k % 4)).max().unwrap();
        let dark = (0..20).map(|k| diff(40 + 12 - k / 4, 40 + 12 - k % 4)).min().unwrap();
        assert!(lit > 40, "highlight {lit}");
        assert!(dark < -20, "shade {dark}");
        // Far from the spot, flat grey stays as it was.
        assert!(diff(3, 3).abs() <= 3, "{}", diff(3, 3));
        assert_eq!(out.get_pixel(5, 70)[3], 255);
    }

    /// A shape of one flat colour on see-through pixels (text made a
    /// picture, as in #5244) shines along its edges facing the light.
    #[test]
    fn plastic_shows_on_a_flat_colour_shape() {
        let img = RgbaImage::from_fn(80, 80, |x, y| {
            let inside = (15..65).contains(&x) && (15..65).contains(&y);
            Rgba([0, 130, 70, if inside { 255 } else { 0 }])
        });
        let out = run("plastic", &img);
        // Just inside the top left edges (towards the light).
        let lit = (16..22)
            .flat_map(|x| (16..22).map(move |y| (x, y)))
            .map(|(x, y)| out.get_pixel(x, y)[1] as i32 - 130)
            .max()
            .unwrap();
        assert!(lit > 40, "highlight {lit}");
        // The middle of the plate keeps its colour.
        assert!((out.get_pixel(40, 40)[1] as i32 - 130).abs() <= 3);
    }

    /// Page curl curls the picture's own pixels (#5980): on a picture
    /// turned inside its box, the corner's clear pixels stay clear, while
    /// the picture's pixels in the corner curl, opaque.
    #[test]
    fn page_curl_leaves_clear_pixels_clear() {
        // Clear right of the slanted line x + y / 4 = 70.
        let img = RgbaImage::from_fn(80, 80, |x, y| {
            let inside = (x as f32) + (y as f32) / 4.0 < 70.0;
            Rgba([200, 120, 40, if inside { 255 } else { 0 }])
        });
        let out = run("page_curl", &img);
        // The default curl is at the bottom right corner.
        assert_eq!(out.get_pixel(79, 79)[3], 0, "a clear corner stays clear");
        assert_eq!(out.get_pixel(76, 60)[3], 0);
        let curled = out.get_pixel(48, 76);
        assert_eq!(curled[3], 255);
        assert_ne!(*curled, *img.get_pixel(48, 76), "the picture curls there");
        // Away from the corner nothing changes.
        assert_eq!(out.get_pixel(10, 10), img.get_pixel(10, 10));
    }
}

#[cfg(test)]
mod plastic_size_tests {
    use super::*;
    use crate::fx::{apply_effect, new_effect, scaled};

    fn board(tile: u32) -> RgbaImage {
        RgbaImage::from_fn(tile * 4, tile * 4, |x, y| {
            if ((x / tile) + (y / tile)) % 2 == 0 {
                Rgba([0, 160, 80, 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        })
    }

    /// The share of pixels whose colour the effect changed visibly.
    fn changed(a: &RgbaImage, b: &RgbaImage) -> f64 {
        let n = a
            .pixels()
            .zip(b.pixels())
            .filter(|(p, q)| (0..3).any(|i| (p[i] as i32 - q[i] as i32).abs() > 12))
            .count();
        n as f64 / f64::from(a.width() * a.height())
    }

    /// Plastic on a large picture (green and white tiles made a picture
    /// at 300 dpi) looks like it does on the preview, a small copy: the
    /// same share of the tiles is shaped, not a thin line along each edge
    /// (#5386).
    #[test]
    fn plastic_on_a_large_picture_looks_like_its_preview() {
        let e = new_effect("plastic");
        let large = board(236);
        let full = changed(&large, &apply_effect(&large, &e));
        // The preview copy: 240 pixels across.
        let small = board(60);
        let preview = changed(&small, &apply_effect(&small, &scaled(&e, 60.0 / 236.0)));
        assert!(full > 0.1, "only {full} of the large picture changed");
        assert!((full - preview).abs() < 0.03, "result {full}, preview {preview}");
    }
}
