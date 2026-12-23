//! A colour profile put into an exported PNG, JPEG or TIFF file (#6566):
//! File > Export's "Embed colour profile" writes the RGB profile the
//! pixels are in (the one chosen in Color Management, else sRGB) into the
//! file, so that other programs show and print its colours as meant.
//! The pixels are not touched.

use std::io::Write;

/// `bytes`, a file of format `ext`, carrying the profile `icc`. A format
/// that holds none here, or a file that cannot be read, is given back as
/// it was.
pub fn embed(bytes: Vec<u8>, ext: &str, icc: &[u8]) -> Vec<u8> {
    if icc.len() < 128 {
        return bytes;
    }
    let out = match ext {
        "png" => png(&bytes, icc),
        "jpg" => jpeg(&bytes, icc),
        "tif" => tiff(&bytes, icc),
        _ => None,
    };
    out.unwrap_or(bytes)
}

/// The formats [`embed`] writes a profile into.
pub fn holds_profile(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "tif")
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// An iCCP chunk right after IHDR (it must come before PLTE and IDAT);
/// a file that has one already keeps it.
fn png(bytes: &[u8], icc: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16) != Some(b"IHDR") {
        return None;
    }
    let ihdr_len = u32::from_be_bytes(bytes.get(8..12)?.try_into().ok()?) as usize;
    let after = 8 + 12 + ihdr_len;
    if bytes.len() < after || bytes.windows(4).any(|w| w == b"iCCP") {
        return None;
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(icc).ok()?;
    let packed = z.finish().ok()?;
    let mut body = b"iCCP".to_vec();
    body.extend_from_slice(b"ICC profile\0\0");
    body.extend_from_slice(&packed);
    let mut out = Vec::with_capacity(bytes.len() + body.len() + 8);
    out.extend_from_slice(&bytes[..after]);
    out.extend_from_slice(&((body.len() - 4) as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out.extend_from_slice(&bytes[after..]);
    Some(out)
}

/// APP2 "ICC_PROFILE" segments after SOI and any APP0/APP1 that follow
/// it; a file that has a profile already keeps it.
fn jpeg(bytes: &[u8], icc: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    while let (Some(&0xFF), Some(&m)) = (bytes.get(at), bytes.get(at + 1)) {
        if !(0xE0..=0xE2).contains(&m) {
            break;
        }
        let len = u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]) as usize;
        if m == 0xE2 && bytes.get(at + 4..at + 16) == Some(b"ICC_PROFILE\0") {
            return None;
        }
        at += 2 + len;
    }
    if at > bytes.len() {
        return None;
    }
    const PART: usize = 65_519;
    let parts = icc.len().div_ceil(PART);
    if parts > 255 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() + icc.len() + parts * 18);
    out.extend_from_slice(&bytes[..at]);
    for (i, chunk) in icc.chunks(PART).enumerate() {
        out.extend_from_slice(&[0xFF, 0xE2]);
        out.extend_from_slice(&((chunk.len() + 16) as u16).to_be_bytes());
        out.extend_from_slice(b"ICC_PROFILE\0");
        out.push((i + 1) as u8);
        out.push(parts as u8);
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&bytes[at..]);
    Some(out)
}

/// The first image's directory written again at the end of the file with
/// an ICC profile entry (tag 34675) added, the header pointing to it; the
/// rest of the file stays where it was. Classic TIFF, either byte order;
/// a BigTIFF or a file with a profile already is left alone.
fn tiff(bytes: &[u8], icc: &[u8]) -> Option<Vec<u8>> {
    let le = match bytes.get(0..4)? {
        [b'I', b'I', 42, 0] => true,
        [b'M', b'M', 0, 42] => false,
        _ => return None,
    };
    let u16_at = |i: usize| -> Option<u16> {
        let b: [u8; 2] = bytes.get(i..i + 2)?.try_into().ok()?;
        Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |i: usize| -> Option<u32> {
        let b: [u8; 4] = bytes.get(i..i + 4)?.try_into().ok()?;
        Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let p16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let p32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    const ICC_TAG: u16 = 34675;
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    let mut entries: Vec<[u8; 12]> = Vec::with_capacity(n + 1);
    for k in 0..n {
        let e = ifd + 2 + k * 12;
        let entry: [u8; 12] = bytes.get(e..e + 12)?.try_into().ok()?;
        if u16_at(e)? == ICC_TAG {
            return None;
        }
        entries.push(entry);
    }
    let next = u32_at(ifd + 2 + n * 12)?;
    let mut out = bytes.to_vec();
    while !out.len().is_multiple_of(2) {
        out.push(0);
    }
    let icc_at = u32::try_from(out.len()).ok()?;
    out.extend_from_slice(icc);
    if !out.len().is_multiple_of(2) {
        out.push(0);
    }
    let mut entry = [0u8; 12];
    entry[0..2].copy_from_slice(&p16(ICC_TAG));
    entry[2..4].copy_from_slice(&p16(7)); // UNDEFINED
    entry[4..8].copy_from_slice(&p32(u32::try_from(icc.len()).ok()?));
    entry[8..12].copy_from_slice(&p32(icc_at));
    let tag_of = |e: &[u8; 12]| {
        let b = [e[0], e[1]];
        if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
    };
    let pos = entries.iter().position(|e| tag_of(e) > ICC_TAG).unwrap_or(entries.len());
    entries.insert(pos, entry);
    let new_ifd = u32::try_from(out.len()).ok()?;
    out.extend_from_slice(&p16(u16::try_from(entries.len()).ok()?));
    for e in &entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&p32(next));
    if u32::try_from(out.len()).is_err() {
        return None;
    }
    out[4..8].copy_from_slice(&p32(new_ifd));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icc() -> Vec<u8> {
        tracedraw_core::icc::srgb_icc_bytes()
    }

    fn picture() -> image::RgbaImage {
        image::RgbaImage::from_fn(8, 6, |x, y| image::Rgba([x as u8 * 30, y as u8 * 40, 90, 255]))
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let img = image::DynamicImage::ImageRgba8(picture());
        let img = if format == image::ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(img.to_rgb8())
        } else {
            img
        };
        img.write_to(&mut out, format).expect("encode");
        out.into_inner()
    }

    /// The profile goes into each format, the file still opens with the
    /// same pixels, and a decoder finds the profile.
    #[test]
    fn each_format_carries_the_profile_and_still_opens() {
        use image::ImageDecoder;
        for (ext, format) in [
            ("png", image::ImageFormat::Png),
            ("jpg", image::ImageFormat::Jpeg),
            ("tif", image::ImageFormat::Tiff),
        ] {
            let plain = encoded(format);
            let tagged = embed(plain.clone(), ext, &icc());
            assert!(tagged.len() > plain.len(), "{ext}");
            let before = image::load_from_memory_with_format(&plain, format).expect(ext).to_rgba8();
            let after = image::load_from_memory_with_format(&tagged, format).expect(ext).to_rgba8();
            assert_eq!(before, after, "{ext}");
            if ext == "tif" {
                // The decoder here reads no profile of a picture with
                // alpha; the entry and its bytes are there.
                assert!(tagged.windows(4).any(|w| w == [0x73, 0x87, 7, 0]), "{ext}");
                assert!(tagged.windows(icc().len()).any(|w| w == icc().as_slice()), "{ext}");
            } else {
                let mut dec =
                    image::ImageReader::with_format(std::io::Cursor::new(&tagged), format)
                        .into_decoder()
                        .expect(ext);
                assert_eq!(dec.icc_profile().expect(ext).as_deref(), Some(icc().as_slice()), "{ext}");
            }
            // Only once.
            assert_eq!(embed(tagged.clone(), ext, &icc()), tagged, "{ext}");
        }
        // Other formats as they were.
        assert_eq!(embed(b"<svg/>".to_vec(), "svg", &icc()), b"<svg/>".to_vec());
    }
}
