//! A whole-pixel pan moves the sampling origin in a repeating texture.
//! Only texels vacated by the previous view are overwritten.
use egui::{ColorImage, Rect, TextureHandle, TextureId, TextureOptions};

#[derive(Default)]
pub(super) struct PanTexture {
    id: Option<TextureId>,
    origin: [usize; 2],
    size: [usize; 2],
}

impl PanTexture {
    pub(super) fn matches(&self, id: TextureId) -> bool {
        self.id == Some(id)
    }

    pub(super) fn uv(&self) -> Rect {
        let [x, y] = self.origin;
        let [w, h] = self.size;
        Rect::from_min_size(
            egui::pos2(x as f32 / w as f32, y as f32 / h as f32),
            egui::Vec2::splat(1.0),
        )
    }

    pub(super) fn upload(
        &mut self,
        texture: &mut TextureHandle,
        image: &ColorImage,
        dx: i64,
        dy: i64,
        edges: &[(u32, u32, u32, u32)],
    ) {
        let [w, h] = image.size;
        let [x, y] = self.origin;
        self.origin = [
            (x as i64 - dx).rem_euclid(w as i64) as usize,
            (y as i64 - dy).rem_euclid(h as i64) as usize,
        ];
        self.size = image.size;
        self.id = Some(texture.id());
        // If the exposed columns straddle x = 0, splitting them again at
        // the horizontal strip would produce four narrow uploads. Give
        // them both corners and submit only the middle of the new rows.
        if let &[(.., top, _, height), (left, _, width, _)] = edges {
            let (left, width) = (left as usize, width as usize);
            let tx = (self.origin[0] + left) % w;
            if tx + width > w {
                let tail = w - tx;
                let head = width - tail;
                for (src, dst, cols) in [(left, tx, tail), (left + tail, 0, head)] {
                    let mut patch = image.region_by_pixels([src, 0], [cols, h]);
                    patch.pixels.rotate_right(self.origin[1] * cols);
                    texture.set_partial([dst, 0], patch, TextureOptions::LINEAR_REPEAT);
                }
                let mut row = top as usize;
                let bottom = row + height as usize;
                while row < bottom {
                    let ty = (self.origin[1] + row) % h;
                    let rows = (bottom - row).min(h - ty);
                    let patch =
                        image.region_by_pixels([(left + width) % w, row], [w - width, rows]);
                    texture.set_partial([head, ty], patch, TextureOptions::LINEAR_REPEAT);
                    row += rows;
                }
                return;
            }
        }
        for &(left, top, width, height) in edges {
            let mut row = top as usize;
            let bottom = row + height as usize;
            while row < bottom {
                let ty = (self.origin[1] + row) % h;
                let rows = (bottom - row).min(h - ty);
                // Pack full rows in texture order so crossing the horizontal
                // wrap does not require a second GPU upload.
                if width as usize == w && self.origin[0] != 0 {
                    let split = w - self.origin[0];
                    let mut pixels = Vec::with_capacity(w * rows);
                    for y in row..row + rows {
                        let start = y * w;
                        pixels.extend_from_slice(&image.pixels[start + split..start + w]);
                        pixels.extend_from_slice(&image.pixels[start..start + split]);
                    }
                    texture.set_partial(
                        [0, ty],
                        ColorImage::new([w, rows], pixels),
                        TextureOptions::LINEAR_REPEAT,
                    );
                    row += rows;
                    continue;
                }
                let mut col = left as usize;
                let right = col + width as usize;
                while col < right {
                    let tx = (self.origin[0] + col) % w;
                    let cols = (right - col).min(w - tx);
                    let patch = image.region_by_pixels([col, row], [cols, rows]);
                    texture.set_partial([tx, ty], patch, TextureOptions::LINEAR_REPEAT);
                    col += cols;
                }
                row += rows;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pan_edges;
    use super::*;

    #[test]
    fn wrapped_strips_match_every_pixel_after_reversals() {
        let ctx = egui::Context::default();
        let (w, h) = (37usize, 23usize);
        let frame = |ox: i64, oy: i64| {
            ColorImage::new(
                [w, h],
                (0..w * h)
                    .map(|i| {
                        let x = ((i % w) as i64 - ox) as u8;
                        let y = ((i / w) as i64 - oy) as u8;
                        egui::Color32::from_rgba_unmultiplied(x, y, x ^ y, x.wrapping_add(y))
                    })
                    .collect(),
            )
        };
        let mut gpu = frame(0, 0);
        let mut texture = ctx.load_texture("pan", gpu.clone(), TextureOptions::LINEAR);
        let manager = ctx.tex_manager();
        manager.write().take_delta().clear();
        let mut ring = PanTexture::default();
        let (mut ox, mut oy) = (0, 0);
        for (dx, dy) in [(1, 0), (0, -1), (13, 8), (-19, 7), (22, -17), (-6, -3)]
            .into_iter()
            .cycle()
            .take(60)
        {
            ox += dx;
            oy += dy;
            let expected = frame(ox, oy);
            ring.upload(
                &mut texture,
                &expected,
                dx,
                dy,
                &pan_edges(w as u32, h as u32, dx, dy),
            );
            assert!(ring.matches(texture.id()));
            let mut delta = manager.write().take_delta();
            let full_rows = delta.set[&texture.id()]
                .iter()
                .filter(|u| u.image.size()[0] == w)
                .map(|u| u.image.size()[1])
                .sum::<usize>();
            let full_cols = delta.set[&texture.id()]
                .iter()
                .filter(|u| u.image.size()[1] == h)
                .map(|u| u.image.size()[0])
                .sum::<usize>();
            assert!(
                full_rows == dy.unsigned_abs() as usize
                    || (dx != 0 && full_cols == dx.unsigned_abs() as usize)
            );
            assert!(delta.set[&texture.id()].len() <= 4);
            let mut count = 0;
            for update in &delta.set[&texture.id()] {
                let [x, y] = update.pos.expect("partial upload");
                assert_eq!(update.options, TextureOptions::LINEAR_REPEAT);
                let egui::ImageData::Color(patch) = &update.image;
                let [pw, ph] = patch.size;
                count += pw * ph;
                for j in 0..ph {
                    for i in 0..pw {
                        gpu[(x + i, y + j)] = patch[(i, j)];
                    }
                }
            }
            assert_eq!(
                count,
                w * h - (w - dx.unsigned_abs() as usize) * (h - dy.unsigned_abs() as usize)
            );
            delta.clear();
            let uv = ring.uv();
            for y in 0..h {
                for x in 0..w {
                    let u = (uv.min.x * w as f32).round() as usize;
                    let v = (uv.min.y * h as f32).round() as usize;
                    assert_eq!(gpu[((x + u) % w, (y + v) % h)], expected[(x, y)]);
                }
            }
        }
    }
}
