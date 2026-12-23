//! How Object Data shows the values of a field (#4506): as typed, as a
//! number with a set count of decimals, as money, as a percentage or as
//! a date. Values are kept as typed; only what is shown changes.

use serde::{Deserialize, Serialize};

/// The kind of a field's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DataKind {
    /// Shown as typed.
    #[default]
    Text,
    Number,
    Currency,
    Percent,
    Date,
}

impl DataKind {
    pub const ALL: [DataKind; 5] = [
        DataKind::Text,
        DataKind::Number,
        DataKind::Currency,
        DataKind::Percent,
        DataKind::Date,
    ];

    /// The name's translation key.
    pub fn key(self) -> &'static str {
        match self {
            DataKind::Text => "data_format.text",
            DataKind::Number => "data_format.number",
            DataKind::Currency => "data_format.currency",
            DataKind::Percent => "data_format.percent",
            DataKind::Date => "data_format.date",
        }
    }
}

/// The date layouts offered: D, DD, M, MM, YY and YYYY stand for the day,
/// the month and the year.
pub const DATE_LAYOUTS: [&str; 5] = ["DD/MM/YYYY", "MM/DD/YYYY", "YYYY-MM-DD", "DD.MM.YYYY", "D/M/YY"];

/// The format of one Object Data field, kept with the drawing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataFieldFormat {
    /// The field's name.
    pub field: String,
    pub kind: DataKind,
    /// Digits after the decimal mark (number, money, percentage).
    pub decimals: u8,
    /// Thousands grouped: 1,250 rather than 1250.
    pub thousands: bool,
    /// A comma as the decimal mark and a dot between thousands
    /// (1.250,50).
    pub decimal_comma: bool,
    /// The money sign, such as "$", "€" or "R$".
    pub symbol: String,
    /// The money sign after the amount (12,50 €).
    pub symbol_after: bool,
    /// The date layout: one of [`DATE_LAYOUTS`] or another made of the
    /// same parts.
    pub date: String,
}

impl Default for DataFieldFormat {
    fn default() -> Self {
        DataFieldFormat {
            field: String::new(),
            kind: DataKind::Text,
            decimals: 2,
            thousands: true,
            decimal_comma: false,
            symbol: "$".into(),
            symbol_after: false,
            date: DATE_LAYOUTS[0].into(),
        }
    }
}

impl DataFieldFormat {
    /// A field shown as typed, to start from.
    pub fn new(field: &str) -> Self {
        DataFieldFormat {
            field: field.to_string(),
            ..Default::default()
        }
    }

    /// The value `raw` as this format shows it; as typed when it is not
    /// a number (or a date) the format can read.
    pub fn show(&self, raw: &str) -> String {
        let raw_t = raw.trim();
        if raw_t.is_empty() {
            return raw.to_string();
        }
        match self.kind {
            DataKind::Text => raw.to_string(),
            DataKind::Number | DataKind::Currency | DataKind::Percent => {
                let Some(v) = read_number(raw_t, self.decimal_comma) else {
                    return raw.to_string();
                };
                let n = self.number(v.abs());
                let minus = if v < 0.0 && n.chars().any(|c| c.is_ascii_digit() && c != '0') {
                    "-"
                } else {
                    ""
                };
                match self.kind {
                    DataKind::Currency if self.symbol_after => format!("{minus}{n} {}", self.symbol),
                    DataKind::Currency => format!("{minus}{}{n}", self.symbol),
                    DataKind::Percent => format!("{minus}{n}%"),
                    _ => format!("{minus}{n}"),
                }
            }
            DataKind::Date => match read_date(raw_t) {
                Some((y, m, d)) => layout_date(&self.date, y, m, d),
                None => raw.to_string(),
            },
        }
    }

    /// `v` (not negative) with the decimals, the grouping and the marks.
    fn number(&self, v: f64) -> String {
        let decimals = self.decimals.min(9) as usize;
        let fixed = format!("{v:.decimals$}");
        let (int, frac) = fixed.split_once('.').unwrap_or((&fixed, ""));
        let (point, group) = if self.decimal_comma { (',', '.') } else { ('.', ',') };
        let mut out = String::new();
        let digits: Vec<char> = int.chars().collect();
        for (i, c) in digits.iter().enumerate() {
            if self.thousands && i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(group);
            }
            out.push(*c);
        }
        if !frac.is_empty() {
            out.push(point);
            out.push_str(frac);
        }
        out
    }
}

/// A number typed with or without a money sign, grouping marks or a
/// percent sign: "$1,250.50", "1.250,50 €", "12%". `decimal_comma` reads
/// a comma as the decimal mark.
pub fn read_number(raw: &str, decimal_comma: bool) -> Option<f64> {
    let kept: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .collect();
    if !kept.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let plain = if decimal_comma {
        kept.replace('.', "").replace(',', ".")
    } else {
        kept.replace(',', "")
    };
    plain.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A date typed as year-month-day ("2026-11-27") or day/month/year
/// ("27/11/2026", "27.11.26"): its year, month and day.
pub fn read_date(raw: &str) -> Option<(i32, u32, u32)> {
    let parts: Vec<&str> = raw
        .split(['-', '/', '.', ' '])
        .filter(|p| !p.is_empty())
        .collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let num = |s: &str| s.parse::<i64>().ok();
    let (y, m, d) = if a.len() == 4 {
        (num(a)?, num(b)?, num(c)?)
    } else {
        let mut y = num(c)?;
        if c.len() <= 2 {
            y += 2000;
        }
        (y, num(b)?, num(a)?)
    };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=days).contains(&d) || !(1..=9999).contains(&y) {
        return None;
    }
    Some((y as i32, m as u32, d as u32))
}

/// The date laid out by `layout` (YYYY, YY, MM, M, DD, D and other
/// characters as they are).
pub fn layout_date(layout: &str, y: i32, m: u32, d: u32) -> String {
    let mut out = String::new();
    let mut rest = layout;
    while !rest.is_empty() {
        let (text, len) = if rest.starts_with("YYYY") {
            (format!("{y:04}"), 4)
        } else if rest.starts_with("YY") {
            (format!("{:02}", y.rem_euclid(100)), 2)
        } else if rest.starts_with("MM") {
            (format!("{m:02}"), 2)
        } else if rest.starts_with('M') {
            (m.to_string(), 1)
        } else if rest.starts_with("DD") {
            (format!("{d:02}"), 2)
        } else if rest.starts_with('D') {
            (d.to_string(), 1)
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            (c.to_string(), c.len_utf8())
        };
        out.push_str(&text);
        rest = &rest[len..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(kind: DataKind) -> DataFieldFormat {
        DataFieldFormat {
            kind,
            ..DataFieldFormat::new("Cost")
        }
    }

    #[test]
    fn numbers_money_and_percentages_show_as_set() {
        let n = of(DataKind::Number);
        assert_eq!(n.show("1250.5"), "1,250.50");
        assert_eq!(n.show("-1234567"), "-1,234,567.00");
        assert_eq!(n.show("not a number"), "not a number");
        assert_eq!(n.show(""), "");
        let n = DataFieldFormat {
            decimals: 0,
            thousands: false,
            ..n
        };
        assert_eq!(n.show("1250.5"), "1250");
        let m = of(DataKind::Currency);
        assert_eq!(m.show("$1,250.5"), "$1,250.50");
        let eu = DataFieldFormat {
            decimal_comma: true,
            symbol: "€".into(),
            symbol_after: true,
            ..m
        };
        assert_eq!(eu.show("1250,5"), "1.250,50 €");
        assert_eq!(eu.show("1.250,5"), "1.250,50 €");
        let p = DataFieldFormat {
            decimals: 1,
            ..of(DataKind::Percent)
        };
        assert_eq!(p.show("12.34"), "12.3%");
        assert_eq!(of(DataKind::Text).show("1250.5"), "1250.5");
    }

    #[test]
    fn dates_read_and_lay_out() {
        assert_eq!(read_date("2026-11-27"), Some((2026, 11, 27)));
        assert_eq!(read_date("27/11/2026"), Some((2026, 11, 27)));
        assert_eq!(read_date("27.11.26"), Some((2026, 11, 27)));
        assert_eq!(read_date("31/02/2026"), None);
        assert_eq!(read_date("29/02/2028"), Some((2028, 2, 29)));
        assert_eq!(read_date("soon"), None);
        let d = |layout: &str| DataFieldFormat {
            date: layout.into(),
            ..of(DataKind::Date)
        };
        assert_eq!(d("DD/MM/YYYY").show("2026-11-07"), "07/11/2026");
        assert_eq!(d("MM/DD/YYYY").show("7/11/2026"), "11/07/2026");
        assert_eq!(d("D/M/YY").show("2026-01-05"), "5/1/26");
        assert_eq!(d("YYYY-MM-DD").show("next week"), "next week");
    }
}
