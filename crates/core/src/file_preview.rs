//! The small picture a saved `.tdraw` file carries at its start (#1740),
//! decoded and fitted for a file manager's thumbnail: the Windows
//! thumbnail provider, the Quick Look extension and the command line's
//! `thumbnail` show it instead of taking a large drawing apart.

/// The small picture kept at the start of a `.tdraw` file
/// ([`crate::document::tdraw_preview`]), decoded: width, height
/// and straight RGBA pixels. `None` when the file has none or it cannot
/// be read.
pub fn stored_picture(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let file = crate::document::tdraw_preview(bytes)?;
    let (w, h, rgba) = if crate::jpeg_source::is_jpeg(file) {
        crate::jpeg_source::decode_rgba(file)?
    } else {
        crate::bitmap_warp::decode_rgba(file)?
    };
    (w > 0 && h > 0 && w <= 4096 && h <= 4096 && rgba.len() == (w as usize) * (h as usize) * 4)
        .then_some((w, h, rgba))
}

/// `picture` made smaller so that its long side is `size` pixels, each
/// pixel the average of the ones it covers; as it is when it is no
/// larger.
pub fn fitted(picture: &(u32, u32, Vec<u8>), size: u32) -> (u32, u32, Vec<u8>) {
    let (w, h, rgba) = picture;
    let long = *w.max(h);
    if size >= long {
        return picture.clone();
    }
    let side = |v: u32| ((u64::from(v) * u64::from(size) + u64::from(long) / 2) / u64::from(long))
        .max(1) as u32;
    let (nw, nh) = (side(*w), side(*h));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(*h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(*w));
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    for (s, v) in sum.iter_mut().zip(&rgba[i..i + 4]) {
                        *s += u32::from(*v);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            out.extend(sum.iter().map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (nw, nh, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_averaged_down_to_the_size_asked() {
        // 4 by 2: black and white columns in turn.
        let mut px = Vec::new();
        for i in 0..8 {
            let v = if i % 2 == 0 { 0 } else { 255 };
            px.extend_from_slice(&[v, v, v, 255]);
        }
        let picture = (4, 2, px);
        assert_eq!(fitted(&picture, 4), picture);
        assert_eq!(fitted(&picture, 9), picture);
        let (w, h, out) = fitted(&picture, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![128, 128, 128, 255, 128, 128, 128, 255]);
        // A long thin picture keeps a pixel of height.
        let thin = (100, 1, vec![9u8; 400]);
        let (w, h, out) = fitted(&thin, 16);
        assert_eq!((w, h, out.len()), (16, 1, 64));
        assert!(stored_picture(b"not a file").is_none());
    }
}
