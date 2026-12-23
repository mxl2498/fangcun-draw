//! Object Data a file of the program that made it holds (#5302).
//!
//! The document's `LIST udaf` lists the fields, one `udfe` record each:
//! its number (u32), then 26 bytes not read here, then its name and its
//! format as UTF-16 strings ending in a 0 unit (`$"$"#,##0.00` for money,
//! `0` for a whole number, `General` for text). `LIST udat` holds a `LIST
//! udte` for each object that has data: its values, `udta` for text (the
//! field's number, u16 2, the text as a UTF-16 string ending in 0) and
//! `udtd` for a number (the field's number, 8 bytes, the value as an f64
//! in the record's last 8 bytes), and `udid`, the static id (`usdn`) of
//! the object they belong to. Read from the reporter's version 26 file
//! of #5302, whose objects hold Name, Cost, Multi, Quantity, Comments,
//! Text and Color values; no program looked at, no other reader's code
//! read.

use std::collections::HashMap;

use tracedraw_core::data_format::{DataFieldFormat, DataKind};

use crate::riff::{Chunk, Tree};

/// A field the file defines.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Field {
    pub id: u32,
    pub name: String,
    /// Its format string, as the file holds it.
    pub format: String,
}

/// What the file says: its fields, and each object's values by its
/// static id, in the fields' order.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct ObjectData {
    pub fields: Vec<Field>,
    pub objects: HashMap<u32, Vec<(String, String)>>,
}

impl ObjectData {
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
}

/// The field the program keeps for itself, never shown as data.
const STATIC_ID_FIELD: &str = "CDRStaticID";

/// A UTF-16 string ending in a 0 unit from `at`, and where it ends.
fn utf16_at(d: &[u8], at: usize) -> Option<(String, usize)> {
    let mut units = Vec::new();
    let mut i = at;
    while i + 1 < d.len() {
        let u = u16::from_le_bytes([d[i], d[i + 1]]);
        i += 2;
        if u == 0 {
            return Some((String::from_utf16_lossy(&units), i));
        }
        units.push(u);
    }
    None
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A field record: the number, then the name 30 bytes in and the format.
fn field(d: &[u8]) -> Option<Field> {
    let id = u32_at(d, 0)?;
    let (name, next) = utf16_at(d, 30)?;
    let format = utf16_at(d, next).map(|(f, _)| f).unwrap_or_default();
    (!name.is_empty()).then_some(Field { id, name, format })
}

/// A number as typed: whole numbers without decimals.
fn number_text(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.10}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The fields and values of the file whose document list is `doc`.
pub(crate) fn read(tree: &Tree, main: &[u8]) -> ObjectData {
    let mut out = ObjectData::default();
    let mut lists: Vec<&Chunk> = Vec::new();
    let mut entries: Vec<&Chunk> = Vec::new();
    tree.root.walk(&mut |c, _| {
        if c.list_type.is_some() && c.is(b"udaf") {
            lists.push(c);
        } else if c.list_type.is_some() && c.is(b"udte") {
            entries.push(c);
        }
    });
    for list in lists {
        for c in list.children.iter().filter(|c| c.is(b"udfe")) {
            if let Some(f) = field(tree.data(main, c)) {
                if !out.fields.iter().any(|g| g.id == f.id) {
                    out.fields.push(f);
                }
            }
        }
    }
    if out.fields.is_empty() {
        return out;
    }
    for entry in entries {
        let Some(owner) = entry
            .children
            .iter()
            .find(|c| c.is(b"udid"))
            .and_then(|c| u32_at(tree.data(main, c), 0))
        else {
            continue;
        };
        let mut values: HashMap<u32, String> = HashMap::new();
        for c in &entry.children {
            let d = tree.data(main, c);
            let Some(id) = u32_at(d, 0) else {
                continue;
            };
            let value = if c.is(b"udta") {
                utf16_at(d, 6).map(|(s, _)| s)
            } else if c.is(b"udtd") && d.len() >= 12 {
                let b = &d[d.len() - 8..];
                Some(number_text(f64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            } else {
                None
            };
            if let Some(v) = value {
                values.insert(id, v);
            }
        }
        let data: Vec<(String, String)> = out
            .fields
            .iter()
            .filter(|f| f.name != STATIC_ID_FIELD)
            .filter_map(|f| values.remove(&f.id).map(|v| (f.name.clone(), v)))
            .collect();
        if !data.is_empty() {
            out.objects.insert(owner, data);
        }
    }
    out
}

/// How TraceDraw shows a field of the format `format`: money with its
/// sign (a quoted sign or `$` before the digits, such as `$"$"#,##0.00`)
/// or a number with its decimals (`0`, `#,##0.00`); `None` for text.
pub(crate) fn field_format(name: &str, format: &str) -> Option<DataFieldFormat> {
    let digits = format.find(['0', '#'])?;
    let pattern: String = format[digits..]
        .chars()
        .take_while(|c| matches!(c, '0' | '#' | ',' | '.'))
        .collect();
    if !pattern.contains('0') {
        return None;
    }
    let decimals = pattern
        .split_once('.')
        .map_or(0, |(_, d)| d.chars().filter(|c| *c == '0').count())
        .min(9) as u8;
    // The sign: the last quoted text before the digits, else a sign there.
    let before = &format[..digits];
    let quoted = before.rsplit('"').nth(1).filter(|s| !s.is_empty());
    let symbol = quoted.map(str::to_string).or_else(|| {
        before
            .chars()
            .find(|c| matches!(c, '$' | '€' | '£' | '¥'))
            .map(String::from)
    });
    let mut f = DataFieldFormat {
        field: name.to_string(),
        kind: DataKind::Number,
        decimals,
        thousands: pattern.contains(','),
        ..DataFieldFormat::default()
    };
    if let Some(s) = symbol {
        f.kind = DataKind::Currency;
        f.symbol = s;
    }
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_number_formats_are_read() {
        let f = field_format("Cost", r##"$"$"#,##0.00"##).expect("money");
        assert_eq!(
            (f.kind, f.symbol.as_str(), f.decimals, f.thousands),
            (DataKind::Currency, "$", 2, true)
        );
        let q = field_format("Quantity", "0").expect("number");
        assert_eq!(
            (q.kind, q.decimals, q.thousands),
            (DataKind::Number, 0, false)
        );
        assert!(field_format("Name", "General").is_none());
        assert!(field_format("Size", "webcgm").is_none());
    }

    #[test]
    fn numbers_read_as_typed() {
        assert_eq!(number_text(5.0), "5");
        assert_eq!(number_text(1.25), "1.25");
        assert_eq!(number_text(0.1 + 0.2), "0.3");
    }

    #[test]
    fn a_field_record_gives_its_number_name_and_format() {
        let mut d = vec![0u8; 30];
        d[0] = 2;
        for s in ["Cost", r##"$"$"#,##0.00"##, "General"] {
            for u in s.encode_utf16().chain([0]) {
                d.extend_from_slice(&u.to_le_bytes());
            }
        }
        assert_eq!(
            field(&d),
            Some(Field {
                id: 2,
                name: "Cost".into(),
                format: r##"$"$"#,##0.00"##.into()
            })
        );
    }
}
