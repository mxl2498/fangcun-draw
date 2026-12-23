//! Files of the image editing mode (Bitmaps > Edit Inside): the picture
//! saved with its layers (.psd, or a .tif of one page per layer) and
//! opened again with them, and the picture as seen exported to a PNG,
//! JPEG, WebP, TIFF or BMP file.
//!
//! A layered .psd keeps each layer's pixels, name, opacity, merge mode,
//! visibility, clipping and mask, with the whole picture after them for
//! programs that show only that. Text, fill and adjustment layers and
//! layer styles are written as the pixels they show. A layered .tif has
//! the whole picture first, then one page per layer, each naming its
//! layer and settings in its description (a program reading only the
//! first page shows the picture). See docs/behavior/edit-inside-picture.md.

use crate::pixel_edit::{MergeMode, PixelImage, PixelLayer};
use image::{GrayImage, Luma, Rgba, RgbaImage};

/// The extensions a picture is exported to, as the Export Image box
/// offers them.
pub const EXPORT_FORMATS: [&str; 5] = ["png", "jpg", "webp", "tif", "bmp"];

/// The pixels layer `i` shows on its own: its pixels (or its text's or
/// fill's) with its styles run on them and its mask left apart. `None`
/// for an adjustment layer, which has no pixels.
fn shown_pixels(pi: &PixelImage, i: usize) -> Option<RgbaImage> {
    let l = pi.layers.get(i)?;
    if l.adjust.is_some() {
        return None;
    }
    let px = pi.layer_pixels(i)?;
    if px.width() == 0 {
        return None;
    }
    Some(match l.shown_style() {
        Some(s) => crate::pixel_style::render(px, s),
        None => px.clone(),
    })
}

/// A picture of layers (bottom first, each the picture's size) with the
/// top one in use.
pub fn from_layers(mut layers: Vec<PixelLayer>, w: u32, h: u32) -> PixelImage {
    if layers.is_empty() {
        layers.push(PixelLayer::new(""));
        layers[0].img = RgbaImage::new(w, h);
    }
    let active = layers.len() - 1;
    let img = std::mem::replace(&mut layers[active].img, RgbaImage::new(0, 0));
    let img = if img.dimensions() == (w, h) { img } else { RgbaImage::new(w, h) };
    PixelImage {
        img,
        sel: None,
        origin: (0, 0),
        layers,
        active,
    }
}

// ---------------------------------------------------------------------
// PSD
// ---------------------------------------------------------------------

/// The four letters a .psd names a merge mode by.
fn psd_key(m: MergeMode) -> &'static [u8; 4] {
    match m {
        MergeMode::Multiply => b"mul ",
        MergeMode::Screen => b"scrn",
        MergeMode::Overlay => b"over",
        MergeMode::SoftLight => b"sLit",
        MergeMode::HardLight => b"hLit",
        MergeMode::ColorDodge => b"div ",
        MergeMode::ColorBurn => b"idiv",
        MergeMode::IfDarker => b"dark",
        MergeMode::IfLighter => b"lite",
        MergeMode::Difference => b"diff",
        MergeMode::Exclusion => b"smud",
        MergeMode::Hue => b"hue ",
        MergeMode::Saturation => b"sat ",
        MergeMode::Color => b"colr",
        MergeMode::Lightness => b"lum ",
        MergeMode::Add => b"lddg",
        MergeMode::Subtract => b"fsub",
        MergeMode::Divide => b"fdiv",
        _ => b"norm",
    }
}

fn merge_of(key: &[u8]) -> MergeMode {
    match key {
        b"mul " => MergeMode::Multiply,
        b"scrn" => MergeMode::Screen,
        b"over" => MergeMode::Overlay,
        b"sLit" => MergeMode::SoftLight,
        b"hLit" => MergeMode::HardLight,
        b"div " => MergeMode::ColorDodge,
        b"idiv" => MergeMode::ColorBurn,
        b"dark" | b"dkCl" => MergeMode::IfDarker,
        b"lite" | b"lgCl" => MergeMode::IfLighter,
        b"diff" => MergeMode::Difference,
        b"smud" => MergeMode::Exclusion,
        b"hue " => MergeMode::Hue,
        b"sat " => MergeMode::Saturation,
        b"colr" => MergeMode::Color,
        b"lum " => MergeMode::Lightness,
        b"lddg" => MergeMode::Add,
        b"fsub" => MergeMode::Subtract,
        b"fdiv" => MergeMode::Divide,
        _ => MergeMode::Normal,
    }
}

/// One row packed with PackBits: runs of a repeated byte and stretches
/// of bytes as they are.
pub fn packbits(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len() / 2 + 2);
    let n = row.len();
    let mut i = 0;
    while i < n {
        let mut run = 1;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 2 {
            out.push((1i16 - run as i16) as i8 as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let start = i;
        let mut len = 0;
        while i < n && len < 128 {
            if i + 1 < n && row[i + 1] == row[i] {
                break;
            }
            i += 1;
            len += 1;
        }
        if len == 0 {
            // A pair begins here: let the run branch take it.
            continue;
        }
        out.push((len - 1) as u8);
        out.extend_from_slice(&row[start..start + len]);
    }
    out
}

/// PackBits unpacked into `len` bytes; `None` when the data is short.
pub fn unpackbits(data: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(len);
    let mut i = 0;
    while out.len() < len {
        let h = *data.get(i)? as i8;
        i += 1;
        if h >= 0 {
            let k = h as usize + 1;
            out.extend_from_slice(data.get(i..i + k)?);
            i += k;
        } else if h != -128 {
            let k = (1 - h as i16) as usize;
            let b = *data.get(i)?;
            i += 1;
            out.extend(std::iter::repeat_n(b, k));
        }
    }
    out.truncate(len);
    Some(out)
}

/// Planes of `w` by `h` bytes packed row by row: the row lengths first
/// (2 bytes each), then the rows; with the compression mark (1) before.
fn packed_planes(planes: &[Vec<u8>], w: usize, h: usize) -> Vec<u8> {
    let mut counts = Vec::with_capacity(planes.len() * h * 2);
    let mut data = Vec::new();
    for p in planes {
        for y in 0..h {
            let row = p.get(y * w..(y + 1) * w).unwrap_or(&[]);
            let packed = packbits(row);
            counts.extend_from_slice(&(packed.len().min(u16::MAX as usize) as u16).to_be_bytes());
            data.extend_from_slice(&packed);
        }
    }
    let mut out = Vec::with_capacity(2 + counts.len() + data.len());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&counts);
    out.extend_from_slice(&data);
    out
}

fn put_u16(o: &mut Vec<u8>, v: u16) {
    o.extend_from_slice(&v.to_be_bytes());
}
fn put_u32(o: &mut Vec<u8>, v: u32) {
    o.extend_from_slice(&v.to_be_bytes());
}

/// The picture as a .psd with its layers (8 bits per channel, RGB with
/// see-through), at `dpi`.
pub fn write_psd(pi: &PixelImage, dpi: f64) -> Vec<u8> {
    let (w, h) = pi.img.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let n = wu * hu;
    let mut out = Vec::with_capacity(n * 4);
    out.extend_from_slice(b"8BPS");
    put_u16(&mut out, 1);
    out.extend_from_slice(&[0u8; 6]);
    put_u16(&mut out, 4); // RGB and see-through
    put_u32(&mut out, h);
    put_u32(&mut out, w);
    put_u16(&mut out, 8);
    put_u16(&mut out, 3);
    put_u32(&mut out, 0); // no colour mode data
    // Resolution.
    let dpi = if dpi.is_finite() && dpi >= 1.0 { dpi } else { 72.0 };
    let mut res = Vec::new();
    res.extend_from_slice(b"8BIM");
    put_u16(&mut res, 0x03ED);
    res.extend_from_slice(&[0, 0]);
    put_u32(&mut res, 16);
    let fixed = ((dpi * 65536.0).round() as u32).to_be_bytes();
    for _ in 0..2 {
        res.extend_from_slice(&fixed);
        put_u16(&mut res, 1);
        put_u16(&mut res, 1);
    }
    put_u32(&mut out, res.len() as u32);
    out.extend_from_slice(&res);

    // The layers, bottom first.
    struct Out {
        name: String,
        px: RgbaImage,
        l: PixelLayer,
    }
    let layers: Vec<Out> = (0..pi.layers.len())
        .filter_map(|i| {
            let px = shown_pixels(pi, i)?;
            let mut l = pi.layers[i].clone();
            l.img = RgbaImage::new(0, 0);
            Some(Out {
                name: l.name.clone(),
                px,
                l,
            })
        })
        .collect();
    let mut info = Vec::new();
    put_u16(&mut info, layers.len() as u16);
    let mut channel_data: Vec<Vec<Vec<u8>>> = Vec::new();
    for (k, o) in layers.iter().enumerate() {
        let plane = |c: usize| o.px.pixels().map(|q| q[c]).collect::<Vec<u8>>();
        let mut chans: Vec<(i16, Vec<u8>)> = vec![
            (-1, packed_planes(&[plane(3)], wu, hu)),
            (0, packed_planes(&[plane(0)], wu, hu)),
            (1, packed_planes(&[plane(1)], wu, hu)),
            (2, packed_planes(&[plane(2)], wu, hu)),
        ];
        if let Some(m) = &o.l.mask {
            chans.push((-2, packed_planes(&[m.as_raw().clone()], wu, hu)));
        }
        put_u32(&mut info, 0);
        put_u32(&mut info, 0);
        put_u32(&mut info, h);
        put_u32(&mut info, w);
        put_u16(&mut info, chans.len() as u16);
        for (id, d) in &chans {
            info.extend_from_slice(&id.to_be_bytes());
            put_u32(&mut info, d.len() as u32);
        }
        info.extend_from_slice(b"8BIM");
        info.extend_from_slice(psd_key(o.l.merge));
        info.push((o.l.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        // A clipped layer over the bottom one has nothing to clip to.
        info.push(u8::from(o.l.clip && k > 0));
        info.push(if o.l.visible { 0 } else { 2 });
        info.push(0);
        let mut extra = Vec::new();
        if o.l.mask.is_some() {
            put_u32(&mut extra, 20);
            put_u32(&mut extra, 0);
            put_u32(&mut extra, 0);
            put_u32(&mut extra, h);
            put_u32(&mut extra, w);
            extra.push(255);
            extra.push(0);
            extra.extend_from_slice(&[0, 0]);
        } else {
            put_u32(&mut extra, 0);
        }
        put_u32(&mut extra, 0); // blending ranges
        let ascii: String = o.name.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect();
        let bytes: Vec<u8> = ascii.bytes().take(255).collect();
        let start = extra.len();
        extra.push(bytes.len() as u8);
        extra.extend_from_slice(&bytes);
        while !(extra.len() - start).is_multiple_of(4) {
            extra.push(0);
        }
        // The name in full (any letters).
        let utf16: Vec<u16> = o.name.encode_utf16().collect();
        let mut luni = Vec::new();
        put_u32(&mut luni, utf16.len() as u32);
        for c in &utf16 {
            put_u16(&mut luni, *c);
        }
        if luni.len() % 4 != 0 {
            luni.extend(std::iter::repeat_n(0, 4 - luni.len() % 4));
        }
        extra.extend_from_slice(b"8BIMluni");
        put_u32(&mut extra, luni.len() as u32);
        extra.extend_from_slice(&luni);
        put_u32(&mut info, extra.len() as u32);
        info.extend_from_slice(&extra);
        channel_data.push(chans.into_iter().map(|(_, d)| d).collect());
    }
    for chans in channel_data {
        for d in chans {
            info.extend_from_slice(&d);
        }
    }
    if info.len() % 2 == 1 {
        info.push(0);
    }
    let mut lm = Vec::new();
    put_u32(&mut lm, info.len() as u32);
    lm.extend_from_slice(&info);
    put_u32(&mut lm, 0);
    put_u32(&mut out, lm.len() as u32);
    out.extend_from_slice(&lm);
    // The whole picture.
    let comp = pi.composite();
    let planes: Vec<Vec<u8>> = (0..4).map(|c| comp.pixels().map(|q| q[c]).collect()).collect();
    out.extend_from_slice(&packed_planes(&planes, wu, hu));
    out
}

struct Rd<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        let s = self.take(2)?;
        Some(u16::from_be_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let s = self.take(4)?;
        Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
}

/// One channel of a layer: raw or PackBits, `w` by `h`.
fn read_channel(d: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let mut r = Rd { b: d, pos: 0 };
    let comp = r.u16()?;
    let len = w.checked_mul(h)?;
    match comp {
        0 => r.take(len).map(|s| s.to_vec()),
        1 => {
            let mut counts = Vec::with_capacity(h);
            for _ in 0..h {
                counts.push(r.u16()? as usize);
            }
            let mut out = Vec::with_capacity(len);
            for c in counts {
                let row = r.take(c)?;
                out.extend(unpackbits(row, w)?);
            }
            Some(out)
        }
        _ => None,
    }
}

/// The layers of an 8-bit RGB or grey .psd, each put on a picture of the
/// file's size; `None` for any other kind (the caller opens it flat).
pub fn read_psd(bytes: &[u8]) -> Option<PixelImage> {
    let mut r = Rd { b: bytes, pos: 0 };
    if r.take(4)? != b"8BPS" || r.u16()? != 1 {
        return None;
    }
    r.take(6)?;
    let channels = r.u16()? as usize;
    let h = r.u32()?;
    let w = r.u32()?;
    let depth = r.u16()?;
    let mode = r.u16()?;
    if depth != 8 || !(mode == 3 || mode == 1) || w == 0 || h == 0 {
        return None;
    }
    if (w as u64) * (h as u64) > 400_000_000 {
        return None;
    }
    let (wu, hu) = (w as usize, h as usize);
    let cm = r.u32()? as usize;
    r.take(cm)?;
    let res = r.u32()? as usize;
    r.take(res)?;
    let lm_len = r.u32()? as usize;
    let lm_end = r.pos.checked_add(lm_len)?;
    let mut layers: Vec<PixelLayer> = Vec::new();
    if lm_len > 4 {
        let info_len = r.u32()? as usize;
        let info_end = r.pos.checked_add(info_len)?;
        if info_len >= 2 {
            let count = (r.u16()? as i16).unsigned_abs() as usize;
            struct Rec {
                top: i32,
                left: i32,
                bottom: i32,
                right: i32,
                chans: Vec<(i16, usize)>,
                key: [u8; 4],
                opacity: u8,
                clip: bool,
                visible: bool,
                name: String,
                mask: Option<(i32, i32, i32, i32, u8)>,
                skip: bool,
            }
            let mut recs = Vec::with_capacity(count.min(4096));
            for _ in 0..count.min(4096) {
                let (top, left, bottom, right) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
                let nch = r.u16()? as usize;
                let mut chans = Vec::new();
                for _ in 0..nch.min(64) {
                    let id = r.u16()? as i16;
                    let len = r.u32()? as usize;
                    chans.push((id, len));
                }
                if r.take(4)? != b"8BIM" {
                    return None;
                }
                let k = r.take(4)?;
                let key = [k[0], k[1], k[2], k[3]];
                let opacity = r.u8()?;
                let clip = r.u8()? != 0;
                let flags = r.u8()?;
                r.u8()?;
                let extra_len = r.u32()? as usize;
                let extra_end = r.pos.checked_add(extra_len)?;
                let mlen = r.u32()? as usize;
                let mut mask = None;
                if mlen >= 18 {
                    let (t, l, b, rr) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
                    let def = r.u8()?;
                    r.take(mlen - 17)?;
                    mask = Some((t, l, b, rr, def));
                } else {
                    r.take(mlen)?;
                }
                let blen = r.u32()? as usize;
                r.take(blen)?;
                let nlen = r.u8()? as usize;
                let mut name = String::from_utf8_lossy(r.take(nlen)?).to_string();
                let pad = (4 - (nlen + 1) % 4) % 4;
                r.take(pad)?;
                // The extra blocks: the full name, and folders (whose
                // markers have no pixels).
                let mut skip = false;
                while r.pos + 12 <= extra_end {
                    let sig = r.take(4)?;
                    if sig != b"8BIM" && sig != b"8B64" {
                        break;
                    }
                    let what = r.take(4)?.to_vec();
                    let len = r.u32()? as usize;
                    let body = r.take(len)?;
                    if what == b"luni" && body.len() >= 4 {
                        let n = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
                        let units: Vec<u16> = body[4..]
                            .chunks_exact(2)
                            .take(n)
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                        name = String::from_utf16_lossy(&units).trim_end_matches('\0').to_string();
                    }
                    if what == b"lsct" && body.len() >= 4 {
                        let kind = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                        skip = kind != 0;
                    }
                }
                r.pos = extra_end;
                recs.push(Rec {
                    top,
                    left,
                    bottom,
                    right,
                    chans,
                    key,
                    opacity,
                    clip,
                    visible: flags & 2 == 0,
                    name,
                    mask,
                    skip,
                });
            }
            for rec in recs {
                let lw = (rec.right - rec.left).max(0) as usize;
                let lh = (rec.bottom - rec.top).max(0) as usize;
                let mut planes: [Option<Vec<u8>>; 4] = [None, None, None, None];
                let mut mask_plane = None;
                for (id, len) in &rec.chans {
                    let d = r.take(*len)?;
                    match *id {
                        0..=2 if lw > 0 && lh > 0 => planes[*id as usize] = read_channel(d, lw, lh),
                        -1 if lw > 0 && lh > 0 => planes[3] = read_channel(d, lw, lh),
                        -2 => {
                            if let Some((t, l, b, rr, _)) = rec.mask {
                                let (mw, mh) = ((rr - l).max(0) as usize, (b - t).max(0) as usize);
                                if mw > 0 && mh > 0 {
                                    mask_plane = read_channel(d, mw, mh);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if rec.skip {
                    continue;
                }
                let mut img = RgbaImage::new(w, h);
                if lw > 0 && lh > 0 {
                    let gray = mode == 1;
                    for y in 0..lh {
                        let py = rec.top as i64 + y as i64;
                        if py < 0 || py >= h as i64 {
                            continue;
                        }
                        for x in 0..lw {
                            let px = rec.left as i64 + x as i64;
                            if px < 0 || px >= w as i64 {
                                continue;
                            }
                            let at = y * lw + x;
                            let get = |c: usize| planes[c].as_ref().and_then(|p| p.get(at).copied());
                            let r0 = get(0).unwrap_or(0);
                            let (g, b) = if gray { (r0, r0) } else { (get(1).unwrap_or(0), get(2).unwrap_or(0)) };
                            let a = get(3).unwrap_or(255);
                            img.put_pixel(px as u32, py as u32, Rgba([r0, g, b, a]));
                        }
                    }
                }
                let mut l = PixelLayer::new(rec.name);
                l.img = img;
                l.opacity = rec.opacity as f32 / 255.0;
                l.merge = merge_of(&rec.key);
                l.visible = rec.visible;
                l.clip = rec.clip && !layers.is_empty();
                if let (Some((t, lf, b, rr, def)), Some(m)) = (rec.mask, mask_plane) {
                    let mut mask = GrayImage::from_pixel(w, h, Luma([def]));
                    let mw = (rr - lf).max(0) as usize;
                    for y in 0..(b - t).max(0) as usize {
                        for x in 0..mw {
                            let (px, py) = (lf as i64 + x as i64, t as i64 + y as i64);
                            if px >= 0 && py >= 0 && px < w as i64 && py < h as i64 {
                                if let Some(v) = m.get(y * mw + x) {
                                    mask.put_pixel(px as u32, py as u32, Luma([*v]));
                                }
                            }
                        }
                    }
                    l.mask = Some(mask);
                }
                layers.push(l);
            }
        }
        r.pos = info_end;
    }
    r.pos = lm_end;
    if layers.is_empty() {
        // The whole picture only.
        let comp = r.u16()?;
        let nplanes = channels.min(4);
        let n = wu * hu;
        let mut planes: Vec<Vec<u8>> = Vec::new();
        match comp {
            0 => {
                for _ in 0..nplanes {
                    planes.push(r.take(n)?.to_vec());
                }
            }
            1 => {
                let mut counts = Vec::new();
                for _ in 0..channels * hu {
                    counts.push(r.u16()? as usize);
                }
                for c in 0..nplanes {
                    let mut p = Vec::with_capacity(n);
                    for y in 0..hu {
                        let row = r.take(*counts.get(c * hu + y)?)?;
                        p.extend(unpackbits(row, wu)?);
                    }
                    planes.push(p);
                }
            }
            _ => return None,
        }
        let gray = mode == 1;
        let img = RgbaImage::from_fn(w, h, |x, y| {
            let at = y as usize * wu + x as usize;
            let g = |c: usize| planes.get(c).and_then(|p| p.get(at).copied());
            if gray {
                let v = g(0).unwrap_or(0);
                Rgba([v, v, v, g(1).unwrap_or(255)])
            } else {
                Rgba([g(0).unwrap_or(0), g(1).unwrap_or(0), g(2).unwrap_or(0), g(3).unwrap_or(255)])
            }
        });
        let mut l = PixelLayer::new("");
        l.img = img;
        layers.push(l);
    }
    Some(from_layers(layers, w, h))
}

// ---------------------------------------------------------------------
// Layered TIFF
// ---------------------------------------------------------------------

/// What a layer page of a layered .tif says of its layer.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct TiffLayer {
    name: String,
    opacity: f32,
    merge: MergeMode,
    visible: bool,
    clip: bool,
}

impl Default for TiffLayer {
    fn default() -> Self {
        TiffLayer {
            name: String::new(),
            opacity: 1.0,
            merge: MergeMode::Normal,
            visible: true,
            clip: false,
        }
    }
}

/// The description that marks a layer page.
const TIFF_LAYER: &str = "TraceDraw layer ";
/// The description of the first page of a layered .tif.
const TIFF_WHOLE: &str = "TraceDraw layered picture";

fn tiff_page(
    enc: &mut tiff::encoder::TiffEncoder<&mut std::io::Cursor<Vec<u8>>>,
    img: &RgbaImage,
    desc: &str,
    dpi: f64,
) -> Result<(), String> {
    use tiff::encoder::compression::{CompressionAlgorithm, Compressor, Deflate, DeflateLevel};
    use tiff::encoder::{colortype, Rational, TiffKind, TiffKindStandard};
    use tiff::tags::Tag;
    let e = |e: tiff::TiffError| e.to_string();
    let (w, h) = img.dimensions();
    let mut dir = enc.image_directory().map_err(e)?;
    let mut packed = Vec::new();
    Compressor::Deflate(Deflate::with_level(DeflateLevel::Balanced))
        .write_to(&mut packed, img.as_raw())
        .map_err(|e| e.to_string())?;
    let at = dir.write_data(&packed[..]).map_err(e)?;
    let off = TiffKindStandard::convert_offset(at).map_err(e)?;
    let cnt = TiffKindStandard::convert_offset(packed.len() as u64).map_err(e)?;
    let dpi = if dpi.is_finite() && dpi >= 1.0 { dpi } else { 72.0 };
    let res = Rational {
        n: (dpi * 100.0).round() as u32,
        d: 100,
    };
    dir.write_tag(Tag::ImageWidth, w).map_err(e)?;
    dir.write_tag(Tag::ImageLength, h).map_err(e)?;
    dir.write_tag(Tag::BitsPerSample, colortype::RGBA8::BITS_PER_SAMPLE).map_err(e)?;
    dir.write_tag(Tag::Compression, 8u16).map_err(e)?;
    dir.write_tag(Tag::PhotometricInterpretation, 2u16).map_err(e)?;
    dir.write_tag(Tag::ImageDescription, desc).map_err(e)?;
    dir.write_tag(Tag::StripOffsets, TiffKindStandard::convert_slice(&[off])).map_err(e)?;
    dir.write_tag(Tag::SamplesPerPixel, 4u16).map_err(e)?;
    dir.write_tag(Tag::RowsPerStrip, h).map_err(e)?;
    dir.write_tag(Tag::StripByteCounts, TiffKindStandard::convert_slice(&[cnt])).map_err(e)?;
    dir.write_tag(Tag::XResolution, res.clone()).map_err(e)?;
    dir.write_tag(Tag::YResolution, res).map_err(e)?;
    dir.write_tag(Tag::PlanarConfiguration, 1u16).map_err(e)?;
    dir.write_tag(Tag::ResolutionUnit, 2u16).map_err(e)?;
    dir.write_tag(Tag::ExtraSamples, &[2u16][..]).map_err(e)?;
    dir.finish().map_err(e)
}

use tiff::encoder::colortype::ColorType as _;

/// The picture as a layered .tif: the whole picture, then a page per
/// layer (its mask put into its see-through).
pub fn write_layered_tiff(pi: &PixelImage, dpi: f64) -> Result<Vec<u8>, String> {
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut enc = tiff::encoder::TiffEncoder::new(&mut cur).map_err(|e| e.to_string())?;
        tiff_page(&mut enc, &pi.composite(), TIFF_WHOLE, dpi)?;
        for i in 0..pi.layers.len() {
            let Some(mut px) = shown_pixels(pi, i) else {
                continue;
            };
            let l = &pi.layers[i];
            if let Some(m) = &l.mask {
                crate::pixel_edit::apply_mask_to(&mut px, m);
            }
            let meta = TiffLayer {
                name: l.name.clone(),
                opacity: l.opacity,
                merge: l.merge,
                visible: l.visible,
                clip: l.clip,
            };
            let json = serde_json::to_string(&meta).map_err(|e| e.to_string())?;
            let desc = format!("{TIFF_LAYER}{}", ascii_json(&json));
            tiff_page(&mut enc, &px, &desc, dpi)?;
        }
    }
    Ok(cur.into_inner())
}

/// JSON with every non-ASCII letter written as `\uXXXX`: a TIFF text tag
/// holds ASCII only.
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut buf = [0u16; 2];
            for u in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// The layers of a .tif written by [`write_layered_tiff`]; `None` for any
/// other .tif (the caller opens it as one picture).
pub fn read_layered_tiff(bytes: &[u8]) -> Option<PixelImage> {
    use tiff::tags::Tag;
    let mut dec = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).ok()?;
    let first = dec.get_tag_ascii_string(Tag::ImageDescription).ok()?;
    if !first.starts_with(TIFF_WHOLE) {
        return None;
    }
    let mut metas = Vec::new();
    let mut frame = 0usize;
    while dec.more_images() {
        if dec.next_image().is_err() {
            break;
        }
        frame += 1;
        let d = dec.get_tag_ascii_string(Tag::ImageDescription).unwrap_or_default();
        if let Some(json) = d.strip_prefix(TIFF_LAYER) {
            metas.push((frame, serde_json::from_str::<TiffLayer>(json).unwrap_or_default()));
        }
    }
    let (whole, _) = crate::bitmap_file::read_tiff_frame(bytes, 0)?;
    let (w, h) = whole.rgba.dimensions();
    let mut layers = Vec::new();
    for (frame, m) in metas {
        let Some((p, _)) = crate::bitmap_file::read_tiff_frame(bytes, frame) else {
            continue;
        };
        if p.rgba.dimensions() != (w, h) {
            continue;
        }
        let mut l = PixelLayer::new(m.name);
        l.img = p.rgba;
        l.opacity = m.opacity.clamp(0.0, 1.0);
        l.merge = m.merge;
        l.visible = m.visible;
        l.clip = m.clip && !layers.is_empty();
        layers.push(l);
    }
    if layers.is_empty() {
        let mut l = PixelLayer::new("");
        l.img = whole.rgba;
        layers.push(l);
    }
    Some(from_layers(layers, w, h))
}

/// A picture file opened with its layers when it has them (a layered
/// .psd or .tif), else as one layer; `None` when it cannot be read.
pub fn open_layered(bytes: &[u8]) -> Option<PixelImage> {
    if bytes.starts_with(b"8BPS") {
        if let Some(pi) = read_psd(bytes) {
            return Some(pi);
        }
        // Another kind of .psd: flat, as the drawing imports it.
        let mut ids = tracedraw_core::id::IdSource::default();
        let imp = tracedraw_io::psd::parse(bytes, &mut ids).ok()?;
        let png = imp.shapes.iter().find_map(|s| match &s.kind {
            tracedraw_core::ShapeKind::Bitmap { png, .. } => Some(png.clone()),
            _ => None,
        })?;
        let img = image::load_from_memory(&png).ok()?.to_rgba8();
        return Some(PixelImage::new(img));
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        if let Some(pi) = read_layered_tiff(bytes) {
            return Some(pi);
        }
    }
    let p = crate::bitmap_file::read(bytes).ok()?;
    Some(PixelImage::new(p.rgba))
}

// ---------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------

/// How the picture is exported.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportOpts {
    /// png, jpg, webp, tif or bmp.
    pub format: String,
    /// JPEG and WebP quality, 1 to 100.
    pub quality: u8,
    /// WebP without loss.
    pub lossless: bool,
    /// The colour see-through pixels are put on where the file has no
    /// see-through (JPEG, BMP).
    pub matte: [u8; 3],
    /// Scale, percent of the picture's size.
    pub scale: f32,
}

impl Default for ExportOpts {
    fn default() -> Self {
        ExportOpts {
            format: "png".into(),
            quality: 90,
            lossless: false,
            matte: [255, 255, 255],
            scale: 100.0,
        }
    }
}

impl ExportOpts {
    /// The format keeps see-through.
    pub fn keeps_alpha(&self) -> bool {
        matches!(self.format.as_str(), "png" | "webp" | "tif")
    }
}

/// The picture as seen, encoded as `o` says at `dpi`.
pub fn export(img: &RgbaImage, o: &ExportOpts, dpi: f64) -> Result<Vec<u8>, String> {
    let mut img = img.clone();
    let s = (o.scale / 100.0).clamp(0.01, 10.0);
    if (s - 1.0).abs() > 1e-3 {
        let (w, h) = img.dimensions();
        let nw = ((w as f32 * s).round() as u32).max(1);
        let nh = ((h as f32 * s).round() as u32).max(1);
        img = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Lanczos3);
    }
    if !o.keeps_alpha() {
        let [r, g, b] = o.matte;
        for q in img.pixels_mut() {
            let a = q[3] as f32 / 255.0;
            let mix = |c: u8, m: u8| (c as f32 * a + m as f32 * (1.0 - a)).round() as u8;
            *q = Rgba([mix(q[0], r), mix(q[1], g), mix(q[2], b), 255]);
        }
    }
    let (w, h) = img.dimensions();
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or("empty picture")?;
    for (d, q) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        if let Some(c) = tiny_skia::ColorU8::from_rgba(q[0], q[1], q[2], q[3])
            .premultiply()
            .into()
        {
            *d = c;
        }
    }
    let ext = if EXPORT_FORMATS.contains(&o.format.as_str()) { o.format.as_str() } else { "png" };
    crate::export::encode_raster_with(&pm, ext, o.quality.clamp(1, 100), o.lossless, (2, dpi))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_layers() -> PixelImage {
        let mut pi = PixelImage::new(RgbaImage::from_pixel(12, 8, Rgba([0, 0, 255, 255])));
        let mut top = RgbaImage::new(12, 8);
        for y in 2..6 {
            for x in 3..9 {
                top.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        pi.insert_layer("Überschrift", top);
        let i = pi.active;
        pi.layers[i].opacity = 0.5;
        pi.layers[i].merge = MergeMode::Multiply;
        pi.layers[i].mask = Some(GrayImage::from_fn(12, 8, |x, _| Luma([if x < 6 { 255 } else { 0 }])));
        pi
    }

    #[test]
    fn packbits_round_trips() {
        for row in [
            vec![],
            vec![1u8],
            vec![5; 300],
            (0..=255u8).collect::<Vec<_>>(),
            vec![1, 1, 2, 3, 3, 3, 4, 5, 6, 6],
        ] {
            let p = packbits(&row);
            assert_eq!(unpackbits(&p, row.len()).unwrap(), row);
        }
        assert!(packbits(&[7; 300]).len() < 10);
    }

    #[test]
    fn a_layered_psd_reads_back_with_its_layers() {
        let pi = two_layers();
        let bytes = write_psd(&pi, 300.0);
        let back = read_psd(&bytes).expect("reads");
        assert_eq!(back.layers.len(), 2);
        assert_eq!(back.img.dimensions(), (12, 8));
        let top = &back.layers[1];
        assert_eq!(top.name, "Überschrift");
        assert!((top.opacity - 0.5).abs() < 0.01);
        assert_eq!(top.merge, MergeMode::Multiply);
        assert_eq!(back.img.get_pixel(4, 3).0, [255, 0, 0, 255]);
        assert_eq!(back.layers[0].img.get_pixel(0, 0).0, [0, 0, 255, 255]);
        let m = top.mask.as_ref().expect("the mask");
        assert_eq!(m.get_pixel(2, 2)[0], 255);
        assert_eq!(m.get_pixel(10, 2)[0], 0);
        // The drawing's own reader sees the layers too.
        let mut ids = tracedraw_core::id::IdSource::default();
        let imp = tracedraw_io::psd::parse(&bytes, &mut ids).expect("drawing import");
        assert!(!imp.shapes.is_empty());
        // Opened whole: as many layers.
        assert_eq!(open_layered(&bytes).unwrap().layers.len(), 2);
    }

    #[test]
    fn a_layered_tiff_reads_back_and_shows_the_picture_first() {
        let pi = two_layers();
        let bytes = write_layered_tiff(&pi, 150.0).expect("writes");
        // A reader of the first page sees the whole picture.
        let first = crate::bitmap_file::read(&bytes).expect("first page");
        assert_eq!(first.rgba.dimensions(), (12, 8));
        let back = read_layered_tiff(&bytes).expect("layers");
        assert_eq!(back.layers.len(), 2);
        assert_eq!(back.layers[1].name, "Überschrift");
        assert_eq!(back.layers[1].merge, MergeMode::Multiply);
        // The mask went into the see-through.
        assert_eq!(back.img.get_pixel(4, 3)[3], 255);
        assert_eq!(back.img.get_pixel(7, 3)[3], 0);
        // An ordinary .tif is not taken for a layered one.
        let plain = crate::bitmap_file::read(&bytes).map(|p| p.rgba).unwrap();
        let mut cur = std::io::Cursor::new(Vec::new());
        {
            let mut enc = tiff::encoder::TiffEncoder::new(&mut cur).unwrap();
            enc.write_image::<tiff::encoder::colortype::RGBA8>(12, 8, plain.as_raw()).unwrap();
        }
        assert!(read_layered_tiff(cur.get_ref()).is_none());
        assert_eq!(open_layered(cur.get_ref()).unwrap().layers.len(), 1);
    }

    #[test]
    fn export_writes_each_format_and_flattens_where_there_is_no_see_through() {
        let mut img = RgbaImage::from_pixel(10, 10, Rgba([0, 0, 0, 0]));
        img.put_pixel(5, 5, Rgba([255, 0, 0, 255]));
        for f in EXPORT_FORMATS {
            let o = ExportOpts {
                format: f.into(),
                ..ExportOpts::default()
            };
            let bytes = export(&img, &o, 96.0).unwrap_or_else(|e| panic!("{f}: {e}"));
            let back = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("{f}: {e}")).to_rgba8();
            assert_eq!(back.dimensions(), (10, 10), "{f}");
            if !o.keeps_alpha() {
                assert!(back.get_pixel(0, 0)[0] > 240, "{f} on white");
            } else {
                assert_eq!(back.get_pixel(0, 0)[3], 0, "{f} keeps see-through");
            }
        }
        let half = export(
            &img,
            &ExportOpts {
                scale: 50.0,
                ..ExportOpts::default()
            },
            96.0,
        )
        .unwrap();
        assert_eq!(image::load_from_memory(&half).unwrap().width(), 5);
    }
}
