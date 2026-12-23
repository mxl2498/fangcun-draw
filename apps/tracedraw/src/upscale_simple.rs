//! Bitmaps > Upscale Image (#5562, an option): a bitmap enlarged two,
//! three or four times on this computer, without AI: in steps of at most
//! two times, each smooth (Lanczos) and then sharpened in proportion
//! (`resample::Method::Detail`), so edges stay crisp instead of soft or
//! stepped. With the user's own Magnific key, Upscale with Magnific does
//! it by AI instead.

use image::RgbaImage;

/// The largest picture made (pixels): more would not fit in memory on
/// many computers.
pub const MAX_PIXELS: u64 = 100_000_000;

/// The factors offered.
pub const FACTORS: [u32; 3] = [2, 3, 4];

/// `img` enlarged `factor` times; `None` when the result would pass
/// [`MAX_PIXELS`] or the factor is not 2 to 4.
pub fn upscale(img: &RgbaImage, factor: u32) -> Option<RgbaImage> {
    if !(2..=4).contains(&factor) || img.width() == 0 || img.height() == 0 {
        return None;
    }
    let (w, h) = (img.width() * factor, img.height() * factor);
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let mut cur = img.clone();
    // Steps of at most two times: one large step blurs the edges.
    while cur.width() < w {
        let next_w = (cur.width() * 2).min(w);
        let next_h = if next_w == w {
            h
        } else {
            (cur.height() * 2).min(h)
        };
        cur = crate::resample::resample(&cur, next_w, next_h, crate::resample::Method::Detail);
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A hard black-and-white edge enlarged four times: the size is four
    /// times, the edge stays within a few pixels (not a wide blur), and
    /// the two sides keep their colours.
    #[test]
    fn an_edge_stays_sharp_four_times_larger() {
        let img = RgbaImage::from_fn(20, 10, |x, _| {
            if x < 10 {
                Rgba([0, 0, 0, 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        });
        let big = upscale(&img, 4).expect("enlarged");
        assert_eq!((big.width(), big.height()), (80, 40));
        let row: Vec<u8> = (0..80).map(|x| big.get_pixel(x, 20)[0]).collect();
        let grey = row.iter().filter(|v| (40..215).contains(*v)).count();
        assert!(grey <= 6, "the edge spread over {grey} pixels: {row:?}");
        assert!(row[10] < 30 && row[70] > 225, "{row:?}");
        assert!(upscale(&img, 5).is_none());
        let huge = RgbaImage::new(6000, 6000);
        assert!(upscale(&huge, 2).is_none(), "too large");
    }

    /// With the option's command, the selected bitmap is enlarged in
    /// place: more pixels, the same box on the page, one undo step.
    #[test]
    fn the_command_puts_the_larger_picture_in_place() {
        let mut app = crate::app::App::headless();
        let img = RgbaImage::from_pixel(16, 8, Rgba([200, 30, 30, 255]));
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Bitmap {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 40.0, 20.0),
                width_px: 16,
                height_px: 8,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        app.upscale_simple(3);
        let start = std::time::Instant::now();
        while app.poll_magnific() && start.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        match &app.doc().find_shape(id).expect("bitmap").kind {
            tracedraw_core::ShapeKind::Bitmap {
                rect,
                width_px,
                height_px,
                ..
            } => {
                assert_eq!((*width_px, *height_px), (48, 24));
                assert_eq!(*rect, tracedraw_core::geometry::Rect::new(0.0, 0.0, 40.0, 20.0));
            }
            k => panic!("{k:?}"),
        }
        app.undo();
        assert!(matches!(
            app.doc().find_shape(id).map(|s| &s.kind),
            Some(tracedraw_core::ShapeKind::Bitmap { width_px: 16, .. })
        ));
    }
}
