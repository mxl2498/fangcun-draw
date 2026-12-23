//! The resolution a bitmap file records, so an imported image comes in at
//! the size it was made for: PNG `pHYs`, JPEG JFIF density, the EXIF
//! resolution tags or the image resources an image editor keeps in the
//! JPEG (APP13, #6343), TIFF `XResolution`/`YResolution` and the BMP header's
//! pixels per metre. Every reader checks its bounds and gives `None` on
//! anything it does not understand; the caller then uses 96 dpi.

/// Resolution assumed when a file records none.
pub const DEFAULT_DPI: f64 = 96.0;

/// Horizontal and vertical resolution in pixels per inch, when the file
/// states one in absolute units (an aspect ratio alone does not count).
pub fn resolution(bytes: &[u8]) -> Option<(f64, f64)> {
    let r = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg(bytes)
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        tiff(bytes)
    } else if bytes.starts_with(b"II+\0") || bytes.starts_with(b"MM\0+") {
        big_tiff(bytes)
    } else if bytes.starts_with(b"BM") {
        bmp(bytes)
    } else {
        None
    }?;
    let ok = |v: f64| v.is_finite() && (1.0..=100_000.0).contains(&v);
    (ok(r.0) && ok(r.1)).then_some(r)
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn png(b: &[u8]) -> Option<(f64, f64)> {
    let mut at = 8;
    loop {
        let len = be32(b, at)? as usize;
        let kind = b.get(at + 4..at + 8)?;
        let data = at + 8;
        if kind == b"pHYs" {
            let x = be32(b, data)? as f64;
            let y = be32(b, data + 4)? as f64;
            // Unit 1: pixels per metre; 0 is an aspect ratio only.
            return (*b.get(data + 8)? == 1).then_some((x * 0.0254, y * 0.0254));
        }
        if kind == b"IDAT" || kind == b"IEND" {
            return None;
        }
        at = data.checked_add(len)?.checked_add(4)?;
    }
}

fn jpeg(b: &[u8]) -> Option<(f64, f64)> {
    let mut at = 2;
    let mut exif = None;
    let mut resources = None;
    while at + 4 <= b.len() {
        if b.get(at) != Some(&0xFF) {
            return None;
        }
        let marker = *b.get(at + 1)?;
        if marker == 0xFF {
            at += 1;
            continue;
        }
        // Start of scan or end of image: no more headers.
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = be16(b, at + 2)? as usize;
        let data = b.get(at + 4..(at + 2).checked_add(len)?)?;
        if marker == 0xE0 && data.starts_with(b"JFIF\0") {
            let units = *data.get(7)?;
            let x = be16(data, 8)? as f64;
            let y = be16(data, 10)? as f64;
            match units {
                1 => return Some((x, y)),
                2 => return Some((x * 2.54, y * 2.54)),
                _ => {}
            }
        }
        if marker == 0xE1 && data.starts_with(b"Exif\0\0") && exif.is_none() {
            exif = data.get(6..).and_then(tiff);
        }
        const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";
        if marker == 0xED && data.starts_with(PHOTOSHOP) && resources.is_none() {
            resources = data.get(PHOTOSHOP.len()..).and_then(resolution_info);
        }
        at += 2 + len;
    }
    exif.or(resources)
}

/// The resolution an image editor's image resources keep (#6343): the
/// `8BIM` block 0x03ED (ResolutionInfo), its horizontal and vertical
/// resolution as 16.16 fixed point, always in pixels per inch (the unit
/// beside each is only the one the editor shows). A JPEG saved that way
/// often has no JFIF density and no EXIF resolution, so it came in at 96
/// dpi, three times its size when it was made at 300.
fn resolution_info(b: &[u8]) -> Option<(f64, f64)> {
    let mut at = 0usize;
    while at + 12 <= b.len() {
        if b.get(at..at + 4)? != b"8BIM" {
            return None;
        }
        let id = be16(b, at + 4)?;
        // The resource's name: a Pascal string padded to an even length.
        let name = 1 + *b.get(at + 6)? as usize;
        let size_at = at + 6 + name + name % 2;
        let len = be32(b, size_at)? as usize;
        let data = size_at + 4;
        if id == 0x03ED {
            if len < 16 {
                return None;
            }
            let x = be32(b, data)? as f64 / 65536.0;
            let y = be32(b, data + 8)? as f64 / 65536.0;
            return Some((x, y));
        }
        at = data.checked_add(len)?.checked_add(len % 2)?;
    }
    None
}

fn tiff(b: &[u8]) -> Option<(f64, f64)> {
    let le = b.starts_with(b"II");
    let u16_at = |at: usize| -> Option<u16> {
        let s: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(s)
        } else {
            u16::from_be_bytes(s)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let s: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(s)
        } else {
            u32::from_be_bytes(s)
        })
    };
    let ifd = u32_at(4)? as usize;
    let count = u16_at(ifd)? as usize;
    let (mut x, mut y, mut unit) = (None, None, 2u16);
    for i in 0..count.min(512) {
        let e = ifd + 2 + i * 12;
        let tag = u16_at(e)?;
        let kind = u16_at(e + 2)?;
        let value = |e: usize| -> Option<f64> {
            match kind {
                // RATIONAL: numerator and denominator at the offset.
                5 => {
                    let off = u32_at(e + 8)? as usize;
                    let d = u32_at(off + 4)?;
                    (d != 0).then(|| u32_at(off).map(|n| n as f64 / d as f64))?
                }
                3 => u16_at(e + 8).map(f64::from),
                4 => u32_at(e + 8).map(f64::from),
                _ => None,
            }
        };
        match tag {
            282 => x = value(e),
            283 => y = value(e),
            296 => unit = u16_at(e + 8)?,
            _ => {}
        }
    }
    let (x, y) = (x?, y.or(x)?);
    match unit {
        2 => Some((x, y)),
        3 => Some((x * 2.54, y * 2.54)),
        _ => None,
    }
}

/// BigTIFF (#5013): the same tags as [`tiff`], in a directory of 8-byte
/// counts and offsets, in either byte order. A rational of 8 bytes sits
/// in its entry.
fn big_tiff(b: &[u8]) -> Option<(f64, f64)> {
    let le = b.starts_with(b"II");
    let read = |at: usize, n: usize| -> Option<u64> {
        let s = b.get(at..at.checked_add(n)?)?;
        let mut v = 0u64;
        for i in 0..n {
            let byte = if le { s[n - 1 - i] } else { s[i] };
            v = (v << 8) | u64::from(byte);
        }
        Some(v)
    };
    // The offsets are 8 bytes wide; nothing else is BigTIFF.
    if read(4, 2)? != 8 {
        return None;
    }
    let ifd = usize::try_from(read(8, 8)?).ok()?;
    let count = usize::try_from(read(ifd, 8)?).ok()?;
    let (mut x, mut y, mut unit) = (None, None, 2u16);
    for i in 0..count.min(512) {
        let e = ifd.checked_add(8 + i * 20)?;
        let tag = read(e, 2)? as u16;
        let kind = read(e + 2, 2)? as u16;
        let n = read(e + 4, 8)?;
        let value = || -> Option<f64> {
            match kind {
                5 if n >= 1 => {
                    let num = read(e + 12, 4)? as f64;
                    let den = read(e + 16, 4)? as f64;
                    (den != 0.0).then(|| num / den)
                }
                3 => read(e + 12, 2).map(|v| v as f64),
                4 => read(e + 12, 4).map(|v| v as f64),
                _ => None,
            }
        };
        match tag {
            282 => x = value(),
            283 => y = value(),
            296 => unit = read(e + 12, 2)? as u16,
            _ => {}
        }
    }
    let (x, y) = (x?, y.or(x)?);
    match unit {
        2 => Some((x, y)),
        3 => Some((x * 2.54, y * 2.54)),
        _ => None,
    }
}

fn bmp(b: &[u8]) -> Option<(f64, f64)> {
    let header = u32::from_le_bytes(b.get(14..18)?.try_into().ok()?);
    if header < 40 {
        return None;
    }
    let x = i32::from_le_bytes(b.get(38..42)?.try_into().ok()?);
    let y = i32::from_le_bytes(b.get(42..46)?.try_into().ok()?);
    (x > 0 && y > 0).then_some((x as f64 * 0.0254, y as f64 * 0.0254))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        let dynamic = if format == image::ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(img).to_rgb8())
        } else {
            image::DynamicImage::ImageRgba8(img)
        };
        dynamic
            .write_to(&mut std::io::Cursor::new(&mut out), format)
            .expect("encode");
        out
    }

    /// A PNG with a `pHYs` chunk put in after `IHDR`.
    fn png_with_phys(ppm: u32, unit: u8) -> Vec<u8> {
        let png = encode(image::ImageFormat::Png);
        let ihdr_end = 8 + 8 + 13 + 4;
        let mut data = Vec::new();
        data.extend_from_slice(&ppm.to_be_bytes());
        data.extend_from_slice(&ppm.to_be_bytes());
        data.push(unit);
        let mut chunk = Vec::new();
        chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
        chunk.extend_from_slice(b"pHYs");
        chunk.extend_from_slice(&data);
        chunk.extend_from_slice(&[0, 0, 0, 0]); // CRC is not checked here.
        let mut out = png[..ihdr_end].to_vec();
        out.extend(chunk);
        out.extend_from_slice(&png[ihdr_end..]);
        out
    }

    #[test]
    fn png_phys_in_pixels_per_metre() {
        // 11811 px/m is 300 dpi.
        let (x, y) = resolution(&png_with_phys(11811, 1)).expect("dpi");
        assert!(
            (x - 300.0).abs() < 0.1 && (y - 300.0).abs() < 0.1,
            "{x} {y}"
        );
        // Aspect ratio only, or no chunk: nothing.
        assert_eq!(resolution(&png_with_phys(11811, 0)), None);
        assert_eq!(resolution(&encode(image::ImageFormat::Png)), None);
    }

    /// A JPEG whose JFIF header says `units` and 150 x 72.
    fn jpeg_with_jfif(units: u8) -> Vec<u8> {
        let mut j = encode(image::ImageFormat::Jpeg);
        // Find the APP0 JFIF segment and rewrite its density.
        let at = j
            .windows(5)
            .position(|w| w == b"JFIF\0")
            .expect("the encoder writes JFIF");
        j[at + 7] = units;
        j[at + 8..at + 10].copy_from_slice(&150u16.to_be_bytes());
        j[at + 10..at + 12].copy_from_slice(&72u16.to_be_bytes());
        j
    }

    #[test]
    fn jpeg_jfif_density() {
        assert_eq!(resolution(&jpeg_with_jfif(1)), Some((150.0, 72.0)));
        let (x, _) = resolution(&jpeg_with_jfif(2)).expect("dpcm");
        assert!((x - 381.0).abs() < 1e-9);
        assert_eq!(resolution(&jpeg_with_jfif(0)), None);
    }

    /// A JPEG with no JFIF density and no EXIF, whose resolution is only
    /// in the image resources an image editor writes (APP13 `Photoshop
    /// 3.0`, block 0x03ED after another block with a name), comes in at
    /// that resolution (#6343): 300 dpi, where it came in at 96.
    #[test]
    fn jpeg_image_resources_resolution() {
        let mut j = jpeg_with_jfif(0);
        let mut res = b"Photoshop 3.0\0".to_vec();
        // A block before it: id 0x0404, name "ab" (odd length 3 with its
        // length byte, padded to 4), 3 bytes of data padded to 4.
        res.extend_from_slice(b"8BIM\x04\x04\x02ab\0\0\0\0\x03xyz\0");
        res.extend_from_slice(b"8BIM\x03\xED\0\0\0\0\0\x10");
        let fixed = |v: u32| (v << 16).to_be_bytes();
        res.extend_from_slice(&fixed(300));
        res.extend_from_slice(&[0, 2, 0, 2]); // shown in centimetres
        res.extend_from_slice(&fixed(300));
        res.extend_from_slice(&[0, 2, 0, 2]);
        let mut seg = vec![0xFF, 0xED];
        seg.extend_from_slice(&((res.len() + 2) as u16).to_be_bytes());
        seg.extend(res);
        j.splice(2..2, seg);
        assert_eq!(resolution(&j), Some((300.0, 300.0)));
        // A broken block gives nothing rather than a wrong size.
        let mut broken = jpeg_with_jfif(0);
        broken.splice(2..2, [0xFF, 0xED, 0, 20].into_iter().chain(*b"Photoshop 3.0\08BI"));
        assert_eq!(resolution(&broken), None);
    }

    /// A little-endian TIFF directory with the resolution tags.
    fn tiff_header(x: u32, unit: u16) -> Vec<u8> {
        let mut b = b"II*\0".to_vec();
        b.extend_from_slice(&8u32.to_le_bytes());
        let entries: u16 = 3;
        b.extend_from_slice(&entries.to_le_bytes());
        let rational_at = 8 + 2 + 12 * entries as u32 + 4;
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, value: u32| {
            b.extend_from_slice(&tag.to_le_bytes());
            b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&1u32.to_le_bytes());
            b.extend_from_slice(&value.to_le_bytes());
        };
        entry(&mut b, 282, 5, rational_at);
        entry(&mut b, 283, 5, rational_at);
        entry(&mut b, 296, 3, unit as u32);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&x.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b
    }

    #[test]
    fn tiff_and_exif_resolution() {
        assert_eq!(resolution(&tiff_header(200, 2)), Some((200.0, 200.0)));
        let (x, _) = resolution(&tiff_header(100, 3)).expect("per cm");
        assert!((x - 254.0).abs() < 1e-9);
        assert_eq!(resolution(&tiff_header(200, 1)), None);
        // The same directory inside a JPEG's EXIF segment.
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend(tiff_header(240, 2));
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        j.extend(exif);
        j.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(resolution(&j), Some((240.0, 240.0)));
    }

    /// A BigTIFF directory with the resolution tags, in either order.
    fn big_tiff_header(le: bool, x: u32, unit: u16) -> Vec<u8> {
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w64 = |v: u64| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut b: Vec<u8> = if le { b"II".to_vec() } else { b"MM".to_vec() };
        b.extend_from_slice(&w16(43));
        b.extend_from_slice(&w16(8));
        b.extend_from_slice(&w16(0));
        b.extend_from_slice(&w64(16));
        b.extend_from_slice(&w64(3));
        let mut entry = |b: &mut Vec<u8>, tag: u16, kind: u16, value: [u8; 8]| {
            b.extend_from_slice(&w16(tag));
            b.extend_from_slice(&w16(kind));
            b.extend_from_slice(&w64(1));
            b.extend_from_slice(&value);
        };
        let mut rational = [0u8; 8];
        rational[..4].copy_from_slice(&w32(x));
        rational[4..].copy_from_slice(&w32(1));
        entry(&mut b, 282, 5, rational);
        entry(&mut b, 283, 5, rational);
        let mut u = [0u8; 8];
        u[..2].copy_from_slice(&w16(unit));
        entry(&mut b, 296, 3, u);
        b.extend_from_slice(&w64(0));
        b
    }

    #[test]
    fn big_tiff_resolution_in_both_byte_orders() {
        for le in [true, false] {
            assert_eq!(resolution(&big_tiff_header(le, 300, 2)), Some((300.0, 300.0)), "{le}");
            let (x, _) = resolution(&big_tiff_header(le, 100, 3)).expect("per cm");
            assert!((x - 254.0).abs() < 1e-9);
            assert_eq!(resolution(&big_tiff_header(le, 300, 1)), None);
        }
        // Cut short: nothing, and no panic.
        let whole = big_tiff_header(true, 300, 2);
        for n in 0..whole.len() {
            let _ = resolution(&whole[..n]);
        }
    }

    #[test]
    fn bmp_pixels_per_metre() {
        let mut b = encode(image::ImageFormat::Bmp);
        b[38..42].copy_from_slice(&3780i32.to_le_bytes());
        b[42..46].copy_from_slice(&3780i32.to_le_bytes());
        let (x, _) = resolution(&b).expect("dpi");
        assert!((x - 96.0).abs() < 0.1, "{x}");
    }

    #[test]
    fn import_places_a_bitmap_at_its_resolution() {
        let dir = std::env::temp_dir().join(format!("tracedraw-dpi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let at_300 = dir.join("at300.png");
        std::fs::write(&at_300, png_with_phys(11811, 1)).expect("write");
        let plain = dir.join("plain.png");
        std::fs::write(&plain, encode(image::ImageFormat::Png)).expect("write");
        let mut app = crate::app::App::headless();
        let width = |app: &mut crate::app::App, path: &std::path::Path| {
            app.import_bitmap(path);
            let s = app.selected_shapes();
            match &s[0].kind {
                tracedraw_core::ShapeKind::Bitmap { rect, .. } => rect.width(),
                other => panic!("not a bitmap: {other:?}"),
            }
        };
        // 4 pixels at 300 dpi, and at 96 dpi when the file says nothing.
        let w = width(&mut app, &at_300);
        assert!((w - 4.0 * 25.4 / 300.0).abs() < 1e-3, "{w}");
        let w = width(&mut app, &plain);
        assert!((w - 4.0 * 25.4 / 96.0).abs() < 1e-9, "{w}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #2000: a picture 2.5 m long comes in at its own size, whole.
    #[test]
    fn a_picture_longer_than_a_metre_imports_at_its_size() {
        let dir = std::env::temp_dir().join(format!("tracedraw-long-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // 9449 pixels at 96 dpi: 2500 mm.
        let long = dir.join("banner.png");
        let img = image::RgbImage::from_pixel(9449, 3, image::Rgb([200, 0, 0]));
        img.save(&long).expect("write");
        let mut app = crate::app::App::headless();
        app.import_bitmap(&long);
        let s = app.selected_shapes();
        assert_eq!(s.len(), 1, "imported: {}", app.status);
        let tracedraw_core::ShapeKind::Bitmap { rect, width_px, .. } = &s[0].kind else {
            panic!("not a bitmap: {:?}", s[0].kind);
        };
        assert_eq!(*width_px, 9449);
        assert!((rect.width() - 2500.0).abs() < 0.1, "{rect:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_or_unknown_input_gives_nothing() {
        for b in [
            &b""[..],
            b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffpHYs",
            &[0xFF, 0xD8, 0xFF, 0xE0, 0x00],
            b"II*\0\xff\xff\xff\xff",
            b"MM\0*\0\0\0\x08\x00\x01",
            b"BM",
            b"GIF89a",
        ] {
            assert_eq!(resolution(b), None);
        }
        let mut huge = png_with_phys(u32::MAX, 1);
        assert_eq!(resolution(&huge), None);
        huge.truncate(40);
        assert_eq!(resolution(&huge), None);
    }
}
