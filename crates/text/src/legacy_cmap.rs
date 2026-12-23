//! Fonts made for a Chinese, Japanese or Korean code page before Unicode
//! (older Chinese fonts such as the "CS" families) map their letters only
//! by the code page's codes: a character map for Windows encodings 2 to 5
//! (or the matching Macintosh scripts) and no Unicode one. The shaping
//! engine reads Unicode maps only, so every letter of such a font came
//! from another font and the text showed in a font it was not set in
//! (#6747). [`with_unicode_map`] gives the font a Unicode map of the same
//! glyphs, the code page's codes turned into the characters they stand
//! for; the glyphs and every other table stay as they are.

/// The code page of a character map or name record kept in a Chinese,
/// Japanese or Korean code page; `None` for other encodings (Johab is
/// not read).
pub(crate) fn code_page(
    platform: ttf_parser::PlatformId,
    encoding: u16,
) -> Option<&'static encoding_rs::Encoding> {
    use ttf_parser::PlatformId;
    Some(match (platform, encoding) {
        (PlatformId::Windows, 2) | (PlatformId::Macintosh, 1) => encoding_rs::SHIFT_JIS,
        (PlatformId::Windows, 3) | (PlatformId::Macintosh, 25) => encoding_rs::GBK,
        (PlatformId::Windows, 4) | (PlatformId::Macintosh, 2) => encoding_rs::BIG5,
        (PlatformId::Windows, 5) | (PlatformId::Macintosh, 3) => encoding_rs::EUC_KR,
        _ => return None,
    })
}

/// The face `index` of `data` as a font of its own with a Unicode
/// character map added, when its maps are all in a code page (see the
/// module); `None` for a face that has a Unicode or symbol map, or no
/// code page map read here.
pub(crate) fn with_unicode_map(data: &[u8], index: u32) -> Option<Vec<u8>> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    let cmap = face.tables().cmap?;
    let windows_symbol = |s: &ttf_parser::cmap::Subtable| {
        s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0
    };
    if cmap.subtables.into_iter().any(|s| s.is_unicode() || windows_symbol(&s)) {
        return None;
    }
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for s in cmap.subtables {
        let Some(enc) = code_page(s.platform_id, s.encoding_id) else {
            continue;
        };
        s.codepoints(|code| {
            let bytes: Vec<u8> = if code > 0xFF {
                vec![(code >> 8) as u8, code as u8]
            } else {
                vec![code as u8]
            };
            let Some(text) = enc.decode_without_bom_handling_and_without_replacement(&bytes) else {
                return;
            };
            let mut chars = text.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return;
            };
            if let Some(g) = s.glyph_index(code).filter(|g| g.0 != 0) {
                pairs.push((c as u32, u32::from(g.0)));
            }
        });
        if !pairs.is_empty() {
            break;
        }
    }
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_by_key(|p| p.0);
    pairs.dedup_by_key(|p| p.0);
    let tables = table_directory(data, index)?;
    let old = tables.iter().find(|t| &t.0 == b"cmap")?.1;
    let tables = tables
        .iter()
        .map(|(tag, d)| {
            let mut d = if tag == b"cmap" { cmap_with(old, &pairs) } else { d.to_vec() };
            // Worked out again for the new file.
            if tag == b"head" && d.len() >= 12 {
                d[8..12].fill(0);
            }
            (*tag, d)
        })
        .collect();
    let version: [u8; 4] = data.get(face_offset(data, index)?..)?.get(..4)?.try_into().ok()?;
    Some(crate::type1::write_sfnt_as(version, tables))
}

/// Where the table directory of face `index` begins.
fn face_offset(data: &[u8], index: u32) -> Option<usize> {
    if data.get(..4)? == b"ttcf" {
        let at = 12 + 4 * index as usize;
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
    } else {
        (index == 0).then_some(0)
    }
}

/// The tables of face `index`, by tag.
fn table_directory(data: &[u8], index: u32) -> Option<Vec<([u8; 4], &[u8])>> {
    let at = face_offset(data, index)?;
    let n = usize::from(u16::from_be_bytes(data.get(at + 4..at + 6)?.try_into().ok()?));
    let be32 = |p: usize| -> Option<usize> {
        Some(u32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?) as usize)
    };
    (0..n)
        .map(|k| {
            let r = at + 12 + 16 * k;
            let tag: [u8; 4] = data.get(r..r + 4)?.try_into().ok()?;
            let (off, len) = (be32(r + 8)?, be32(r + 12)?);
            Some((tag, data.get(off..off + len)?))
        })
        .collect()
}

/// The character map `old` with a Unicode map (Windows, full repertoire,
/// format 12) of `pairs` (character, glyph; sorted) added before its own.
fn cmap_with(old: &[u8], pairs: &[(u32, u32)]) -> Vec<u8> {
    let be16 = |p: usize| u16::from_be_bytes([old[p], old[p + 1]]);
    let n = usize::from(be16(2));
    let head = 4 + 8 * (n + 1);
    let shift = (head - (4 + 8 * n)) as u32;
    let mut records: Vec<(u16, u16, u32)> = (0..n)
        .map(|k| {
            let r = 4 + 8 * k;
            let off = u32::from_be_bytes(old[r + 4..r + 8].try_into().expect("4"));
            (be16(r), be16(r + 2), off + shift)
        })
        .collect();
    let at = (head + old.len() - (4 + 8 * n)) as u32;
    records.push((3, 10, at));
    records.sort_by_key(|r| (r.0, r.1));
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for &(c, g) in pairs {
        match groups.last_mut() {
            Some(last) if last.1 + 1 == c && last.2 + (c - last.0) == g => last.1 = c,
            _ => groups.push((c, c, g)),
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&((n + 1) as u16).to_be_bytes());
    for (p, e, off) in records {
        out.extend_from_slice(&p.to_be_bytes());
        out.extend_from_slice(&e.to_be_bytes());
        out.extend_from_slice(&off.to_be_bytes());
    }
    out.extend_from_slice(&old[4 + 8 * n..]);
    out.extend_from_slice(&12u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&((16 + 12 * groups.len()) as u32).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(groups.len() as u32).to_be_bytes());
    for (a, b, g) in groups {
        for v in [a, b, g] {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
    out
}
