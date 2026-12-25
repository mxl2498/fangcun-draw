//! Compare detected QR payloads locally, without exposing them in diagnostics.

use super::nondestruct_edit::Bitmap;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum QrError {
    Unreadable,
    Changed,
}

// Never downsample: a small code could disappear from the comparison.
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: usize = 16 * 1024 * 1024;
const MAX_CODES: usize = 256;

pub(super) fn verify(before: &Bitmap, after: &Bitmap) -> Result<(), QrError> {
    if payloads(before, 255)? != payloads(after, 255)? {
        return Err(QrError::Changed);
    }
    let transparent = |b: &Bitmap| b.pixels().chunks_exact(4).any(|p| p.last() != Some(&255));
    if (transparent(before) || transparent(after)) && payloads(before, 0)? != payloads(after, 0)? {
        return Err(QrError::Changed);
    }
    Ok(())
}

pub(super) fn checked_size(bitmap: &Bitmap) -> Result<usize, QrError> {
    let (width, height) = (bitmap.width(), bitmap.height());
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err(QrError::Unreadable);
    }
    let count = width as usize * height as usize;
    if count > MAX_PIXELS || bitmap.pixels().len() != count * 4 {
        return Err(QrError::Unreadable);
    }

    Ok(count)
}

fn payloads(bitmap: &Bitmap, background: u8) -> Result<Vec<Vec<u8>>, QrError> {
    let count = checked_size(bitmap)?;
    let (width, height) = (bitmap.width(), bitmap.height());
    // Composite straight RGBA directly into one grayscale buffer.
    let mut gray = Vec::new();
    gray.try_reserve_exact(count).map_err(|_| QrError::Unreadable)?;
    for &[r, g, b, a] in bitmap.pixels().as_chunks::<4>().0 {
        let luma = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
        let alpha = u32::from(a);
        gray.push(((luma * alpha + u32::from(background) * 1000 * (255 - alpha) + 127_500) / 255_000) as u8);
    }
    let image = image::GrayImage::from_raw(width, height, gray).ok_or(QrError::Unreadable)?;
    let mut prepared = rqrr::PreparedImage::prepare(image);
    let grids = prepared.detect_grids();
    if grids.len() > MAX_CODES {
        return Err(QrError::Unreadable);
    }
    let mut codes = Vec::with_capacity(grids.len());
    for grid in grids {
        let mut bytes = Vec::new();
        grid.decode_to(&mut bytes).map_err(|_| QrError::Unreadable)?;
        codes.push(bytes);
    }
    // Detection order may change with scale or layout. Keep every occurrence.
    codes.sort_unstable();
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Version 1 symbols with four quiet modules on every side.
    fn row(labels: &[&str], scale: usize) -> Bitmap {
        let side = 29 * scale;
        let width = side * labels.len();
        let mut pixels = vec![255; width * side * 4];
        for (i, label) in labels.iter().enumerate() {
            let code = qrcode::QrCode::new(label.as_bytes()).unwrap();
            assert_eq!(code.width(), 21);
            for y in 0..21 * scale {
                for x in 0..21 * scale {
                    if code[(x / scale, y / scale)] == qrcode::Color::Dark {
                        let offset = ((y + 4 * scale) * width + i * side + x + 4 * scale) * 4;
                        pixels[offset..offset + 3].fill(0);
                    }
                }
            }
        }
        Bitmap::new(width as u32, side as u32, pixels).unwrap()
    }

    #[test]
    fn enlarged_and_reordered_codes_match() {
        let before = row(&["A", "B"], 5);
        assert_eq!(payloads(&before, 255).unwrap().len(), 2);
        assert_eq!(verify(&before, &row(&["B", "A"], 10)), Ok(()));
    }

    #[test]
    fn changed_content_is_blocked() {
        assert_eq!(verify(&row(&["A"], 6), &row(&["B"], 6)), Err(QrError::Changed));
    }

    #[test]
    fn deletion_addition_and_blank_images() {
        let code = row(&["A"], 6);
        let blank = Bitmap::solid(code.width(), code.height(), [255; 4]).unwrap();
        assert_eq!(verify(&code, &blank), Err(QrError::Changed));
        assert_eq!(verify(&blank, &code), Err(QrError::Changed));
        let mut hidden = code.pixels().to_vec();
        for alpha in hidden.iter_mut().skip(3).step_by(4) {
            *alpha = 0;
        }
        let transparent = Bitmap::new(code.width(), code.height(), hidden).unwrap();
        assert_eq!(verify(&blank, &transparent), Ok(()));
    }

    #[test]
    fn transparent_modules_are_checked_on_dark_paper() {
        let code = row(&["A"], 6);
        let mut pixels = code.pixels().to_vec();
        for pixel in pixels.chunks_exact_mut(4) {
            if pixel[0] == 0 {
                pixel[3] = 0;
            }
        }
        let source = Bitmap::new(code.width(), code.height(), pixels).unwrap();
        let blank = Bitmap::solid(code.width(), code.height(), [255; 4]).unwrap();
        assert_eq!(verify(&source, &blank), Err(QrError::Changed));
    }

    #[test]
    fn duplicate_counts_are_significant() {
        let twice = row(&["A", "A"], 6);
        assert_eq!(payloads(&twice, 255).unwrap().len(), 2);
        assert_eq!(verify(&twice, &row(&["A"], 6)), Err(QrError::Changed));
    }

    #[test]
    fn unreadable_grid_is_not_ignored() {
        let code = row(&["A"], 6);
        let mut damaged = code.pixels().to_vec();
        // Erase data modules while keeping all three finder patterns.
        for (y, line) in damaged.chunks_exact_mut(code.width() as usize * 4).enumerate() {
            if y >= 13 * 6 {
                line[13 * 6 * 4..].fill(255);
            }
        }
        let damaged = Bitmap::new(code.width(), code.height(), damaged).unwrap();
        assert_eq!(verify(&damaged, &damaged), Err(QrError::Unreadable));
    }

    #[test]
    fn invalid_dimensions_are_blocked() {
        let wide = Bitmap::solid(MAX_SIDE + 1, 1, [255; 4]).unwrap();
        assert_eq!(verify(&wide, &wide), Err(QrError::Unreadable));
        assert_eq!(verify(&Bitmap::EMPTY, &wide), Err(QrError::Unreadable));
    }
}
