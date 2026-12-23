//! The arithmetic of a print to a Windows printer, kept apart from the
//! calls into Windows so it is tested on every system: which of the
//! driver's papers a sheet goes on, how the driver's page is scaled back
//! to the paper, where each strip lands in printer pixels and which part
//! of it lies inside the printable area (#5469, from the print script of
//! #614, #3697, #4647 and #4754).

/// The driver's paper (its id and its width and height in mm, upright)
/// that a sheet `w` × `h` mm fits within 2 mm, either way round.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn paper_for(w: f64, h: f64, papers: &[(i16, f64, f64)]) -> Option<(i16, f64, f64)> {
    let (short, long) = (w.min(h), w.max(h));
    papers
        .iter()
        .copied()
        .find(|&(_, pw, ph)| (pw - short).abs() < 2.0 && (ph - long).abs() < 2.0)
}

/// Printer pixels per mm across and down. The page the driver drew on
/// must be the paper asked for: when its size (`page_px`) at the
/// resolution it says (`dpi`) differs from the paper (`paper_mm`, the way
/// round it is printed) by 2% or more on an axis, a millimetre drawn is
/// not a millimetre on paper, so the page is scaled back to the paper
/// (#3697). A size not known (0) keeps the resolution.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn pixels_per_mm(dpi: (f64, f64), page_px: (f64, f64), paper_mm: (f64, f64)) -> (f64, f64) {
    let axis = |dpi: f64, px: f64, mm: f64| {
        let k = dpi / 25.4;
        if px > 0.0 && mm > 0.0 && dpi > 0.0 && ((px / dpi) / (mm / 25.4) - 1.0).abs() >= 0.02 {
            px / mm
        } else {
            k
        }
    };
    (
        axis(dpi.0, page_px.0, paper_mm.0),
        axis(dpi.1, page_px.1, paper_mm.1),
    )
}

/// A strip's place in printer pixels from the corner of the printable
/// area: `x`, `y`, `w`, `h` in mm from the sheet's corner, `k` pixels per
/// mm and `offset` the printable area's corner in pixels. Edges are
/// rounded to whole pixels from the sheet's corner, so strips that meet
/// in the drawing meet on paper.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn strip_place(
    (x, y, w, h): (f64, f64, f64, f64),
    k: (f64, f64),
    offset: (f64, f64),
) -> (i32, i32, i32, i32) {
    let x0 = (x * k.0 - offset.0).round() as i32;
    let y0 = (y * k.1 - offset.1).round() as i32;
    let x1 = ((x + w) * k.0 - offset.0).round() as i32;
    let y1 = ((y + h) * k.1 - offset.1).round() as i32;
    (x0, y0, x1 - x0, y1 - y0)
}

/// The part of a picture `img_w` × `img_h` placed at `place` (printer
/// pixels) that lies inside the printable area `printable` (its width and
/// height from its corner; 0 when the driver does not say): the source
/// rectangle (x, y, w, h in the picture's pixels) and where it lands.
/// A strip starting left of or above that corner was squeezed into it by
/// some drivers (#4647). `None` when nothing of it is inside.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn visible_part(
    img_w: u32,
    img_h: u32,
    place: (i32, i32, i32, i32),
    printable: (i32, i32),
) -> Option<((u32, u32, u32, u32), (i32, i32, i32, i32))> {
    let (x, y, w, h) = place;
    if w <= 0 || h <= 0 || img_w == 0 || img_h == 0 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
    if printable.0 > 0 && printable.1 > 0 {
        x0 = x0.max(0);
        y0 = y0.max(0);
        x1 = x1.min(printable.0);
        y1 = y1.min(printable.1);
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (iw, ih) = (img_w as f64, img_h as f64);
    let sx0 = ((x0 - x) as f64 * iw / w as f64).floor().max(0.0) as u32;
    let sy0 = ((y0 - y) as f64 * ih / h as f64).floor().max(0.0) as u32;
    let sx1 = ((x1 - x) as f64 * iw / w as f64).ceil() as u32;
    let sy1 = ((y1 - y) as f64 * ih / h as f64).ceil() as u32;
    let sx0 = sx0.min(img_w - 1);
    let sy0 = sy0.min(img_h - 1);
    let sx1 = sx1.max(sx0 + 1).min(img_w);
    let sy1 = sy1.max(sy0 + 1).min(img_h);
    let dx = x + (sx0 as f64 * w as f64 / iw).round() as i32;
    let dy = y + (sy0 as f64 * h as f64 / ih).round() as i32;
    let dw = x + (sx1 as f64 * w as f64 / iw).round() as i32 - dx;
    let dh = y + (sy1 as f64 * h as f64 / ih).round() as i32 - dy;
    Some(((sx0, sy0, sx1 - sx0, sy1 - sy0), (dx, dy, dw, dh)))
}

/// Rows of `rgba` (`width` pixels each) from `part`, as a top-down
/// 24-bit DIB: blue, green, red, each row padded to 4 bytes; see-through
/// pixels over white paper.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn dib_rows(rgba: &[u8], width: u32, part: (u32, u32, u32, u32)) -> Vec<u8> {
    let (sx, sy, w, h) = part;
    let stride = (w as usize * 3).div_ceil(4) * 4;
    let mut out = vec![0u8; stride * h as usize];
    for row in 0..h as usize {
        let src = ((sy as usize + row) * width as usize + sx as usize) * 4;
        let dst = row * stride;
        for col in 0..w as usize {
            let p = &rgba[src + col * 4..src + col * 4 + 4];
            let a = p[3] as u32;
            let over = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            out[dst + col * 3] = over(p[2]);
            out[dst + col * 3 + 1] = over(p[1]);
            out[dst + col * 3 + 2] = over(p[0]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_finds_its_paper_either_way_round() {
        let papers = [(1, 215.9, 279.4), (9, 210.0, 297.0), (8, 297.0, 420.0)];
        assert_eq!(paper_for(210.0, 297.0, &papers).map(|p| p.0), Some(9));
        assert_eq!(paper_for(297.0, 210.0, &papers).map(|p| p.0), Some(9));
        assert_eq!(paper_for(211.5, 296.0, &papers).map(|p| p.0), Some(9));
        assert_eq!(paper_for(100.0, 100.0, &papers), None);
    }

    #[test]
    fn a_page_the_driver_says_wrong_is_scaled_back_to_the_paper() {
        // A4 at 600 dpi as said: kept.
        let a4 = (210.0, 297.0);
        let k = pixels_per_mm((600.0, 600.0), (4960.0, 7016.0), a4);
        assert!((k.0 - 600.0 / 25.4).abs() < 1e-9 && (k.1 - 600.0 / 25.4).abs() < 1e-9);
        // The driver says 600 dpi but its page is drawn at 300: scaled
        // to the paper.
        let k = pixels_per_mm((600.0, 600.0), (2480.0, 3508.0), a4);
        assert!((k.0 - 2480.0 / 210.0).abs() < 1e-9);
        assert!((k.1 - 3508.0 / 297.0).abs() < 1e-9);
        // Nothing known about the page: the resolution.
        let k = pixels_per_mm((300.0, 300.0), (0.0, 0.0), (0.0, 0.0));
        assert!((k.0 - 300.0 / 25.4).abs() < 1e-9);
    }

    #[test]
    fn strips_that_meet_in_the_drawing_meet_on_paper() {
        let k = (600.0 / 25.4, 600.0 / 25.4);
        let a = strip_place((10.0, 10.0, 33.3, 5.0), k, (50.0, 50.0));
        let b = strip_place((43.3, 10.0, 33.3, 5.0), k, (50.0, 50.0));
        assert_eq!(a.0 + a.2, b.0);
        assert_eq!(a.0, (10.0 * k.0 - 50.0).round() as i32);
    }

    #[test]
    fn only_the_printable_part_of_a_strip_is_sent() {
        // Wholly inside: all of it, where it was placed.
        assert_eq!(
            visible_part(100, 50, (10, 20, 200, 100), (1000, 1000)),
            Some(((0, 0, 100, 50), (10, 20, 200, 100)))
        );
        // Starting 20 px left of the printable corner, at 2 px a pixel:
        // the first 10 picture pixels are left out.
        let (src, dst) = visible_part(100, 50, (-20, 0, 200, 100), (1000, 1000)).unwrap();
        assert_eq!(src, (10, 0, 90, 50));
        assert_eq!(dst, (0, 0, 180, 100));
        // Wholly outside, or nothing said about the area.
        assert_eq!(visible_part(100, 50, (1200, 0, 200, 100), (1000, 1000)), None);
        assert_eq!(
            visible_part(100, 50, (-20, 0, 200, 100), (0, 0)),
            Some(((0, 0, 100, 50), (-20, 0, 200, 100)))
        );
    }

    #[test]
    fn rows_go_blue_green_red_padded_and_over_white() {
        // 2 × 1: opaque red, then fully see-through.
        let rgba = [255, 0, 0, 255, 0, 0, 0, 0];
        let rows = dib_rows(&rgba, 2, (0, 0, 2, 1));
        assert_eq!(rows, vec![0, 0, 255, 255, 255, 255, 0, 0]);
        // A part of a wider picture.
        let rgba = [
            1, 2, 3, 255, 4, 5, 6, 255, //
            7, 8, 9, 255, 10, 11, 12, 255,
        ];
        let rows = dib_rows(&rgba, 2, (1, 1, 1, 1));
        assert_eq!(rows, vec![12, 11, 10, 0]);
    }
}
