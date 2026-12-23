//! PNG files whose chunk checksums are wrong. The PNG decoder refuses a
//! picture whose image data chunk fails its CRC, while web browsers and
//! most viewers draw it, so such a picture went missing from an SVG
//! drawing or would not import. The checksums are written again before
//! the picture is read or kept; the data stays as it was.

/// `data` with every chunk's CRC written again, or `None` when it is not
/// a PNG, every checksum is already right, or the chunks run past the
/// end (left to the decoder to judge).
pub fn with_sound_checksums(data: &[u8]) -> Option<Vec<u8>> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !data.starts_with(SIGNATURE) {
        return None;
    }
    let mut fixed: Option<Vec<u8>> = None;
    let mut at = SIGNATURE.len();
    while at + 12 <= data.len() {
        let len = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        let end = at.checked_add(12)?.checked_add(len)?;
        if end > data.len() {
            return None;
        }
        let body = &data[at + 4..end - 4];
        let mut crc = flate2::Crc::new();
        crc.update(body);
        let want = crc.sum().to_be_bytes();
        if data[end - 4..end] != want {
            fixed.get_or_insert_with(|| data.to_vec())[end - 4..end].copy_from_slice(&want);
        }
        if &body[..4] == b"IEND" {
            break;
        }
        at = end;
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 2, 2);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("header");
        w.write_image_data(&[255, 0, 0].repeat(4)).expect("data");
        drop(w);
        out
    }

    /// A picture whose image data fails its checksum is read with the
    /// checksum written again; a sound one is left alone.
    #[test]
    fn a_wrong_checksum_is_written_again() {
        let good = png();
        assert_eq!(with_sound_checksums(&good), None);
        assert_eq!(with_sound_checksums(b"not a picture"), None);
        let idat = good.windows(4).position(|w| w == b"IDAT").expect("data chunk");
        let len = u32::from_be_bytes(good[idat - 4..idat].try_into().unwrap()) as usize;
        let mut bad = good.clone();
        bad[idat + 4 + len] ^= 0xff;
        assert!(png::Decoder::new(std::io::Cursor::new(&bad))
            .read_info()
            .and_then(|mut r| {
                let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
                r.next_frame(&mut buf).map(|_| ())
            })
            .is_err());
        assert_eq!(with_sound_checksums(&bad), Some(good.clone()));
        // Cut short: left to the decoder.
        assert_eq!(with_sound_checksums(&bad[..idat + 2]), None);
    }
}
