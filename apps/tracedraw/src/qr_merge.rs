use image::{imageops, Pixel, Rgba, RgbaImage};
use qrcode::{Color, EcLevel, QrCode};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub power: u32,
    pub top: usize,
    pub margin: f32,
    pub center: bool,
    pub x: u32,
    pub y: u32,
    pub rotation: u32,
    pub vertical: bool,
    pub outside: bool,
    pub clear: u32,
    pub scale: u32,
    pub border: u32,
    pub radius: u32,
    pub background: bool,
    pub custom: bool,
    pub photo: Option<Arc<RgbaImage>>,
    pub zoom: u32,
    pub opacity: u32,
    pub sides: u32,
    pub above: u32,
    pub below: u32,
    pub left: [u8; 3],
    pub right: [u8; 3],
    pub gradient: bool,
    pub caption: String,
    pub font_size: u32,
    pub ink: [u8; 3],
    pub rounding: u32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            power: 8,
            top: 0,
            margin: 2.0,
            center: false,
            x: 128,
            y: 128,
            rotation: 180,
            vertical: false,
            outside: false,
            clear: 50,
            scale: 42,
            border: 4,
            radius: 4,
            background: false,
            custom: false,
            photo: None,
            zoom: 100,
            opacity: 100,
            sides: 13,
            above: 41,
            below: 17,
            left: [7, 193, 96],
            right: [22, 119, 255],
            gradient: false,
            caption: crate::i18n::tr("qr_merge.caption"),
            font_size: 32,
            ink: [255; 3],
            rounding: 20,
        }
    }
}

pub fn decode(img: image::DynamicImage) -> Option<String> {
    let mut prepared = rqrr::PreparedImage::prepare(img.into_luma8());
    let grids = prepared.detect_grids();
    let mut texts = grids
        .iter()
        .filter_map(|g| g.decode().ok().map(|(_, text)| text));
    let text = texts.next()?;
    (!text.is_empty() && texts.next().is_none()).then_some(text)
}

const WHITE: Rgba<u8> = Rgba([255; 4]);
fn symbol(text: &str, side: u32, margin: f32) -> Option<RgbaImage> {
    if text.is_empty() || text.len() > 4096 {
        return None;
    }
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::H).ok()?;
    let n = code.width() as f32;
    let coords: Vec<_> = (0..side)
        .map(|p| {
            (((p as f32 + 0.5) * (n + 2.0 * margin) / side as f32 - margin).floor() as i32) as usize
        })
        .collect();
    Some(RgbaImage::from_fn(side, side, |x, y| {
        let (i, j) = (coords[x as usize], coords[y as usize]);
        if i < code.width() && j < code.width() && code[(i, j)] == Color::Dark {
            Rgba([0, 0, 0, 255])
        } else {
            WHITE
        }
    }))
}

fn inside(x: u32, y: u32, w: u32, h: u32, r: u32) -> bool {
    let r = r.min(w / 2).min(h / 2);
    let dx = r.saturating_sub(x.min(w - 1 - x));
    let dy = r.saturating_sub(y.min(h - 1 - y));
    dx * dx + dy * dy <= r * r
}

impl Layout {
    pub fn resize(&mut self, power: u32) {
        let old = 1 << self.power;
        let new = 1 << power;
        self.x = (self.x * new + old / 2) / old;
        self.y = (self.y * new + old / 2) / old;
        self.power = power;
    }

    fn cut(&self, x: u32, y: u32, side: u32) -> bool {
        let half = side / 2;
        if x < half || y < half {
            return false;
        }
        let p = if self.vertical { x } else { y };
        let depth = if self.outside { p - half } else { side - 1 - p };
        depth * 100 + 50 <= half * self.clear
    }

    fn merged(&self, texts: &[String; 2]) -> Option<RgbaImage> {
        let size = 1u32 << self.power;
        let mut base = symbol(&texts[1 - self.top], size, self.margin)?;
        let side = if self.center {
            (size * self.scale + 50) / 100
        } else {
            size / 2
        };
        let margin = self.margin / 2.0;
        let upper = symbol(
            &texts[self.top],
            side,
            if self.center { margin.min(1.0) } else { margin },
        )?;
        if self.center {
            let start = (size - side).div_ceil(2);
            let b = self.border;
            let width = side + 2 * b;
            for y in 0..width {
                for x in 0..width {
                    if inside(x, y, width, width, self.radius) {
                        let px = if (b..b + side).contains(&x)
                            && (b..b + side).contains(&y)
                            && inside(x - b, y - b, side, side, self.radius.saturating_sub(b))
                        {
                            upper[(x - b, y - b)]
                        } else {
                            WHITE
                        };
                        if let Some(dest) = base.get_pixel_mut_checked(
                            (start + x).wrapping_sub(b),
                            (start + y).wrapping_sub(b),
                        ) {
                            *dest = px;
                        }
                    }
                }
            }
        } else {
            for (x, y, p) in upper.enumerate_pixels() {
                if self.cut(x, y, side) {
                    continue;
                }
                let last = side - 1;
                let (i, j) = match self.rotation {
                    90 => (last - y, x),
                    180 => (last - x, last - y),
                    270 => (y, last - x),
                    _ => (x, y),
                };
                base[(self.x + i, self.y + j)] = *p;
            }
        }
        Some(base)
    }

    pub fn render(&self, texts: &[String; 2], font: &str) -> Option<RgbaImage> {
        let mut qr = self.merged(texts)?;
        if !self.background {
            return Some(qr);
        }
        let n = qr.width();
        let (w, h, x, y, photo) = if let Some(photo) = self.photo.as_deref().filter(|_| self.custom)
        {
            let w = n * 2 * self.zoom / 100;
            let h = u32::try_from(
                u64::from(n * 2 * self.zoom) * u64::from(photo.height())
                    / (100 * u64::from(photo.width().max(1))),
            )
            .ok()?;
            (
                w,
                h,
                i64::from(w - n) / 2,
                (i64::from(h) - i64::from(n)) / 2,
                Some(photo),
            )
        } else {
            (
                n + n * 2 * self.sides / 100,
                n + n * (self.above + self.below) / 100,
                i64::from(n * self.sides / 100),
                i64::from(n * self.above / 100),
                None,
            )
        };
        if h == 0 || h > 16384 || w.saturating_mul(h) > 32 * 1024 * 1024 {
            return None;
        }
        let mut canvas = if let Some(photo) = photo {
            if self.opacity < 100 {
                for p in qr.pixels_mut() {
                    p[3] = (self.opacity * 255 / 100) as u8;
                }
            }
            imageops::resize(photo, w, h, imageops::FilterType::Nearest)
        } else {
            let mut bg = RgbaImage::from_fn(w, h, |i, j| {
                if !inside(i, j, w, h, self.rounding) {
                    return Rgba([0; 4]);
                }
                let t = if self.gradient {
                    i
                } else if i < w / 2 {
                    0
                } else {
                    w - 1
                };
                Rgba(std::array::from_fn(|k| {
                    if k == 3 {
                        255
                    } else {
                        ((u32::from(self.left[k]) * (w - 1 - t) + u32::from(self.right[k]) * t)
                            / (w - 1)) as u8
                    }
                }))
            });
            if let Some((mask, _)) = crate::ui::font_list::render_text(
                font,
                &self.caption,
                (false, false),
                self.font_size as f32,
            ) {
                let [mw, mh] = mask.size;
                let [r, g, b] = self.ink;
                for (k, pixel) in mask.pixels.iter().enumerate() {
                    let i = (i64::from(w) - mw as i64) / 2 + (k % mw) as i64;
                    let j = (y - mh as i64) / 2 + (k / mw) as i64;
                    if let Some(p) = bg.get_pixel_mut_checked(i as u32, j as u32) {
                        p.blend(&Rgba([r, g, b, pixel.a()]));
                    }
                }
            }
            bg
        };
        imageops::overlay(&mut canvas, &qr, x, y);
        Some(canvas)
    }
}

pub fn png(image: &RgbaImage) -> Option<Vec<u8>> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> [String; 2] {
        ["first-123".into(), "second-456".into()]
    }
    #[test]
    fn reads_input_and_exports_actual_overlay() {
        let texts = pair();
        for text in &texts {
            let qr = symbol(text, 256, 4.0).unwrap();
            assert_eq!(
                decode(image::load_from_memory(&png(&qr).unwrap()).unwrap()).as_ref(),
                Some(text)
            );
        }
        assert!(
            decode(image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
                128, 128, WHITE
            )))
            .is_none()
        );
        let mut layout = Layout::default();
        let result = layout.render(&texts, "").unwrap();
        let saved = image::load_from_memory(&png(&result).unwrap())
            .unwrap()
            .into_rgba8();
        let lower = symbol(&texts[1], 256, 2.0).unwrap();
        let upper = symbol(&texts[0], 128, 1.0).unwrap();
        for (x, y, p) in saved.enumerate_pixels() {
            let expected = if x < 128 || y < 128 || (x < 192 && y < 160) {
                lower[(x, y)]
            } else {
                upper[(255 - x, 255 - y)]
            };
            assert_eq!(*p, expected);
        }
        layout.top = 1;
        assert_ne!(layout.merged(&texts).unwrap(), saved);
        assert!(layout.merged(&[String::new(), texts[1].clone()]).is_none());
    }
    #[test]
    fn center_is_unrotated_and_clear_is_directional() {
        let mut l = Layout {
            center: true,
            vertical: true,
            outside: true,
            ..Default::default()
        };
        assert!(l.cut(64, 100, 128));
        assert!(!l.cut(96, 100, 128));
        l.resize(6);
        l.scale = 65;
        l.border = 12;
        assert_eq!(l.merged(&pair()).unwrap().dimensions(), (64, 64));
        l.scale = 42;
        l.border = 4;
        l.resize(9);
        assert_eq!((l.x, l.y), (256, 256));
        let result = l.merged(&pair()).unwrap();
        let inner = imageops::crop_imm(&result, 149, 149, 215, 215).to_image();
        assert_eq!(inner, symbol(&pair()[0], 215, 1.0).unwrap());
        assert_eq!(result[(148, 200)], WHITE);
    }
    #[test]
    fn background_geometry_and_limits() {
        let mut l = Layout {
            background: true,
            caption: String::new(),
            ..Default::default()
        };
        let bg = l.render(&pair(), "").unwrap();
        assert_eq!(bg.dimensions(), (322, 404));
        assert_eq!(bg[(0, 0)][3], 0);
        l.custom = true;
        l.opacity = 0;
        l.photo = Some(Arc::new(RgbaImage::from_pixel(2, 1, WHITE)));
        assert_eq!(
            l.render(&pair(), "").unwrap(),
            RgbaImage::from_pixel(512, 256, WHITE)
        );
        l.photo = Some(Arc::new(RgbaImage::new(1, 1000)));
        assert!(l.render(&pair(), "").is_none());
    }
}
