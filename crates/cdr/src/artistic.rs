//! Linked brush strokes (#2878, #3680): the objects an artistic
//! brush repeats along a curve, which the file keeps as a linked group
//! (`LIST lnkg` whose own `lgob` holds a `loda` of object type 28) beside
//! the curve, its guide. The document's link table (`lnkt`) pairs the
//! group with its guide by their numbers (`spnd`).
//!
//! The reader keeps the objects as the file draws them and marks the
//! guide with them, in their order along it ([`DATA_KEY`]); each object
//! and the guide take the file's own identity (`spid`) so the mark names
//! them. The application turns the mark into a live fit of the objects to
//! the guide when the objects lie on it at even steps, so moving or
//! reshaping the guide places them again (see `fit_live.rs`).
//!
//! Read from the version 27 file of #3680 (see CLEANROOM.md): one curve,
//! then a linked group of 120 objects; `lnkt` is 52 bytes: its length,
//! the entry count (1), the offset of the entry offsets (12), the entry
//! offsets (20, and 52 where the entries end), then the entry: a u32 of
//! 0x100, the group's number (1), the guide's number (2) and zeros.

use tracedraw_core::document::Uid;
use tracedraw_core::Shape;

/// Object type of an artistic brush's linked group.
pub(crate) const OBJ_ARTISTIC_GROUP: u32 = 28;

/// The object data key the reader puts on the guide: a JSON object whose
/// `objects` lists the identities (32 hexadecimal digits) of the objects
/// the stroke repeats, in their order along the guide.
pub const DATA_KEY: &str = "cdr.brush_stroke";

/// The most entries read from one link table.
const MAX_LINKS: usize = 10_000;

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The pairs of a link table (`lnkt`): (linked group's number, the
/// number of the object it is linked to). Entries that do not read are
/// left out; a table that does not read gives none.
pub(crate) fn links(d: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let Some(count) = u32_at(d, 4).map(|n| n as usize) else {
        return out;
    };
    let Some(table) = u32_at(d, 8).map(|n| n as usize) else {
        return out;
    };
    for k in 0..count.min(MAX_LINKS) {
        let Some(entry) = k
            .checked_mul(4)
            .and_then(|o| table.checked_add(o))
            .and_then(|at| u32_at(d, at))
            .map(|n| n as usize)
        else {
            break;
        };
        // The entry's kind, then the group and the object linked.
        let (Some(group), Some(object)) = (
            entry.checked_add(4).and_then(|at| u32_at(d, at)),
            entry.checked_add(8).and_then(|at| u32_at(d, at)),
        ) else {
            continue;
        };
        if group != object {
            out.push((group, object));
        }
    }
    out
}

/// The entry kind of a blend along a path in the link table (#5111).
const LINK_BLEND_ON_PATH: u32 = 0x20;

/// The blends along a path of a link table (`lnkt`, #5111): (the blend's
/// linked group's number, the number of the path it follows). Such an
/// entry is of kind 0x20 and holds four numbers: the group, the blend's
/// upper and lower objects and the path (a version 27 file whose six
/// blends of 20 steps each follow a curve standing just after the lower
/// object: 1, 2, 3, 4 for the first). Entries that do not read are left
/// out.
pub(crate) fn blend_paths(d: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let (Some(count), Some(table)) = (u32_at(d, 4), u32_at(d, 8)) else {
        return out;
    };
    for k in 0..(count as usize).min(MAX_LINKS) {
        let Some(entry) = k
            .checked_mul(4)
            .and_then(|o| (table as usize).checked_add(o))
            .and_then(|at| u32_at(d, at))
            .map(|n| n as usize)
        else {
            break;
        };
        let field = |i: usize| entry.checked_add(4 * i).and_then(|at| u32_at(d, at));
        if field(0) != Some(LINK_BLEND_ON_PATH) {
            continue;
        }
        if let (Some(group), Some(path)) = (field(1), field(4)) {
            if path != 0 && path != group {
                out.push((group, path));
            }
        }
    }
    out
}

/// The entry kind of a paragraph text placed inside an object in the
/// link table (#5502).
const LINK_TEXT_IN_OBJECT: u32 = 0xd0;

/// The pairs of numbers of the link table's entries of kind 0xd0 (#5502):
/// a paragraph text placed inside a closed object, the two numbers the
/// object's and the text's (a version 27 file of three squares, each with
/// a text inside: 1 and 2, 3 and 4, 5 and 6). Which one is the text is
/// told by what was read.
pub(crate) fn texts_in_objects(d: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let (Some(count), Some(table)) = (u32_at(d, 4), u32_at(d, 8)) else {
        return out;
    };
    for k in 0..(count as usize).min(MAX_LINKS) {
        let Some(entry) = k
            .checked_mul(4)
            .and_then(|o| (table as usize).checked_add(o))
            .and_then(|at| u32_at(d, at))
            .map(|n| n as usize)
        else {
            break;
        };
        let field = |i: usize| entry.checked_add(4 * i).and_then(|at| u32_at(d, at));
        if field(0) != Some(LINK_TEXT_IN_OBJECT) {
            continue;
        }
        if let (Some(a), Some(b)) = (field(1), field(2)) {
            if a != b {
                out.push((a, b));
            }
        }
    }
    out
}

/// An identity from a `spid` chunk's 16 bytes; `None` for any other
/// length or all zeros.
pub(crate) fn uid_of_spid(d: &[u8]) -> Option<Uid> {
    let b: [u8; 16] = d.try_into().ok()?;
    let n = u128::from_le_bytes(b);
    (n != 0).then_some(Uid(n))
}

/// Mark `guide` with `objects` (the stroke's objects in their order), as
/// [`DATA_KEY`] says. Every one needs an identity.
pub(crate) fn mark(guide: &mut Shape, objects: &[Shape]) -> bool {
    let ids: Option<Vec<String>> = objects
        .iter()
        .map(|s| s.uid.map(|u| format!("{:032x}", u.0)))
        .collect();
    let Some(ids) = ids.filter(|v| v.len() >= 2) else {
        return false;
    };
    if guide.uid.is_none() || objects.iter().any(|o| o.uid == guide.uid) {
        return false;
    }
    let text = serde_json::json!({ "objects": ids }).to_string();
    guide.data.retain(|(k, _)| k != DATA_KEY);
    guide.data.push((DATA_KEY.to_string(), text));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(u32, u32, u32)]) -> Vec<u8> {
        let n = entries.len() as u32;
        let first = 12 + 4 * (n + 1);
        let mut d = Vec::new();
        let total = first + 32 * n;
        for v in [total, n, 12] {
            d.extend(v.to_le_bytes());
        }
        for k in 0..=n {
            d.extend((first + 32 * k).to_le_bytes());
        }
        for &(kind, group, object) in entries {
            for v in [kind, group, object, 0, 0, 0, 0, 0] {
                d.extend(v.to_le_bytes());
            }
        }
        d
    }

    /// #5502: entries of kind 0xd0 pair a paragraph text with the object
    /// it is placed inside; other kinds are not such pairs.
    #[test]
    fn texts_inside_objects_are_entries_of_kind_0xd0() {
        let d = table(&[(0xd0, 1, 2), (0xd0, 3, 4), (0x40, 7, 8)]);
        assert_eq!(texts_in_objects(&d), vec![(1, 2), (3, 4)]);
    }

    #[test]
    fn the_link_table_pairs_a_group_with_its_guide() {
        let d = table(&[(0x100, 1, 2)]);
        assert_eq!(d.len(), 52);
        assert_eq!(links(&d), vec![(1, 2)]);
        assert_eq!(links(&table(&[(0x100, 1, 2), (0x100, 5, 9)])), vec![(1, 2), (5, 9)]);
        // Cut short or empty: nothing, and no panic.
        assert!(links(&d[..22]).is_empty());
        assert!(links(&[]).is_empty());
    }

    /// #5111: a version 27 file's blends along a path are entries of
    /// kind 0x20 holding the group, the two ends and the path.
    #[test]
    fn the_link_table_names_the_path_of_a_blend() {
        let n = 2u32;
        let first = 12 + 4 * (n + 1);
        let mut d = Vec::new();
        for v in [first + 32 * n, n, 12, first, first + 32, first + 64] {
            d.extend(v.to_le_bytes());
        }
        for e in [[0x20u32, 1, 2, 3, 4, 0, 0, 0], [0x100, 5, 6, 0, 0, 0, 0, 0]] {
            for v in e {
                d.extend(v.to_le_bytes());
            }
        }
        assert_eq!(blend_paths(&d), vec![(1, 4)]);
        assert!(blend_paths(&d[..40]).is_empty());
        assert!(blend_paths(&[]).is_empty());
    }

    #[test]
    fn spids_give_identities() {
        let mut b = [0u8; 16];
        assert_eq!(uid_of_spid(&b), None);
        b[0] = 7;
        assert_eq!(uid_of_spid(&b), Some(Uid(7)));
        assert_eq!(uid_of_spid(&b[..8]), None);
    }
}
