//! Deterministic Chinese instructions and units (B01).
//!
//! The local parser turns a short Chinese instruction into one structured
//! intent before any model is asked (spec: 先解析确定性指令，无法匹配再按
//! 设置请求模型). It recognises:
//! - moves in the four directions: 上移 / 下移 / 左移 / 右移 (also 向上 /
//!   向下 / 向左 / 向右 and 往上 / 往下 / 往左 / 往右, with an optional
//!   移动 / 挪动 / 平移 after the direction);
//! - font size changes: 字号增加 / 增大 / 提高 / 加大 / 上调 / 加 / + and
//!   字号减少 / 减小 / 降低 / 缩小 / 下调 / 减 / -, followed by a
//!   percentage;
//! - units: mm and 毫米, cm and 厘米 / 公分 (converted to millimetres
//!   once, here), and percentages with % or ％.
//!
//! Page coordinates are millimetres with the origin at the top left, so
//! 上移 and 左移 produce negative offsets and 下移 and 右移 positive ones
//! (see `docs/fangcun/a03-command-map.md`). A negative distance reverses
//! the direction, as in the A07 form.

use crate::assistant::movement::{MoveDirection, MAX_DISTANCE_MM};

/// The largest font-size change accepted, in percent (increase 1000% and
/// decrease under 100%).
pub const MAX_FONT_PERCENT: f64 = 1000.0;

/// One structured intent parsed from a local instruction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Intent {
    /// Move the selected objects by `distance_mm` in `direction`.
    Move {
        direction: MoveDirection,
        distance_mm: f64,
    },
    /// Scale the font size by `factor`: +20% is 1.2, -10% is 0.9.
    ScaleFont { factor: f64 },
}

/// Why an instruction could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// Nothing (or only spaces) was typed.
    Empty,
    /// No known direction or font-size phrase was found.
    Unrecognized,
    /// A direction was named but no number follows it.
    MissingNumber,
    /// The number is malformed.
    BadNumber,
    /// A move has no unit.
    MissingUnit,
    /// The unit is not mm, 毫米, cm, 厘米 or 公分.
    UnknownUnit,
    /// The distance or percentage is zero.
    Zero,
    /// The distance or the font-size change is out of range.
    OutOfRange,
    /// A font-size change has no trailing %.
    MissingPercent,
    /// The percentage is malformed.
    BadPercent,
}

const DIRECTION_WORDS: [(&str, MoveDirection); 12] = [
    ("上移", MoveDirection::Up),
    ("向上", MoveDirection::Up),
    ("往上", MoveDirection::Up),
    ("下移", MoveDirection::Down),
    ("向下", MoveDirection::Down),
    ("往下", MoveDirection::Down),
    ("左移", MoveDirection::Left),
    ("向左", MoveDirection::Left),
    ("往左", MoveDirection::Left),
    ("右移", MoveDirection::Right),
    ("向右", MoveDirection::Right),
    ("往右", MoveDirection::Right),
];

const FONT_UP: [&str; 7] = ["增加", "增大", "加大", "提高", "上调", "加", "+"];
const FONT_DOWN: [&str; 7] = ["减少", "减小", "降低", "缩小", "下调", "减", "-"];
const MOVE_FILLERS: [&str; 3] = ["移动", "挪动", "平移"];

/// Normalize full-width digits and signs so one code path parses them.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.trim().chars() {
        let mapped = match c {
            '０'..='９' => char::from_u32('0' as u32 + (c as u32 - '０' as u32)).unwrap_or(c),
            '％' => '%',
            '．' => '.',
            '－' | '−' => '-',
            '\u{3000}' => ' ',
            _ => c,
        };
        out.push(mapped);
    }
    out
}

/// Parse one Chinese instruction into a structured [`Intent`].
pub fn parse(text: &str) -> Result<Intent, ParseError> {
    let s = normalize(text);
    if s.is_empty() {
        return Err(ParseError::Empty);
    }
    if let Some(pos) = s.find("字号") {
        return parse_font_size(&s, pos);
    }
    parse_move(&s)
}

/// Words and punctuation that separate the steps of one sentence
/// (spec: 同一句内先移动再改字号).
const SEPARATORS: [&str; 12] = [
    "然后", "接着", "随后", "并且", "同时", "之后", "再", "，", ",", "；", ";", "。",
];

/// Parse a sentence that may hold several instructions, in order: for
/// example "上移 3 毫米，字号增加 20%" is a move followed by a font
/// scale. Each clause is parsed by [`parse`]; empty clauses are skipped
/// (a leading "再" as in "再往上 2 毫米" is not a separator of its own).
pub fn parse_all(text: &str) -> Result<Vec<Intent>, ParseError> {
    let normalized = normalize(text);
    if normalized.is_empty() {
        return Err(ParseError::Empty);
    }
    let clauses = split_clauses(&normalized);
    if clauses.is_empty() {
        return Err(ParseError::Empty);
    }
    let mut intents = Vec::with_capacity(clauses.len());
    for clause in clauses {
        intents.push(parse(clause)?);
    }
    Ok(intents)
}

/// Split `text` at the earliest separator, repeatedly, dropping empty
/// clauses. The slices borrow from `text`.
fn split_clauses(text: &str) -> Vec<&str> {
    let mut clauses = Vec::new();
    let mut rest = text;
    loop {
        let mut found: Option<(usize, usize)> = None;
        for separator in SEPARATORS {
            if let Some(position) = rest.find(separator) {
                let better = match found {
                    None => true,
                    Some((best, length)) => {
                        position < best || (position == best && separator.len() > length)
                    }
                };
                if better {
                    found = Some((position, separator.len()));
                }
            }
        }
        match found {
            Some((position, length)) => {
                let head = rest[..position].trim();
                if !head.is_empty() {
                    clauses.push(head);
                }
                rest = &rest[position + length..];
            }
            None => {
                let tail = rest.trim();
                if !tail.is_empty() {
                    clauses.push(tail);
                }
                break;
            }
        }
    }
    clauses
}

fn parse_font_size(s: &str, pos: usize) -> Result<Intent, ParseError> {
    let after = s[pos + "字号".len()..].trim();
    let mut sign: Option<i32> = None;
    let mut rest = "";
    for word in FONT_UP {
        if let Some(r) = after.strip_prefix(word) {
            sign = Some(1);
            rest = r.trim();
            break;
        }
    }
    if sign.is_none() {
        for word in FONT_DOWN {
            if let Some(r) = after.strip_prefix(word) {
                sign = Some(-1);
                rest = r.trim();
                break;
            }
        }
    }
    let Some(sign) = sign else {
        return Err(ParseError::Unrecognized);
    };
    let Some(number) = rest.strip_suffix('%') else {
        return Err(ParseError::MissingPercent);
    };
    let number = number.trim();
    if number.is_empty() {
        return Err(ParseError::MissingPercent);
    }
    let value: f64 = number.parse().map_err(|_| ParseError::BadPercent)?;
    if !value.is_finite() || value > 100_000.0 {
        return Err(ParseError::OutOfRange);
    }
    if value == 0.0 {
        return Err(ParseError::Zero);
    }
    if value < 0.0 {
        return Err(ParseError::BadPercent);
    }
    let factor = if sign > 0 {
        1.0 + value / 100.0
    } else {
        1.0 - value / 100.0
    };
    if !(factor > 0.0) || factor > 1.0 + MAX_FONT_PERCENT / 100.0 {
        return Err(ParseError::OutOfRange);
    }
    Ok(Intent::ScaleFont { factor })
}

fn parse_move(s: &str) -> Result<Intent, ParseError> {
    // The earliest direction phrase wins: text before it ("再", "把标题")
    // names what to move, not what to do.
    let mut found: Option<(usize, usize, MoveDirection)> = None;
    for (word, direction) in DIRECTION_WORDS {
        if let Some(pos) = s.find(word) {
            let better = match found {
                None => true,
                Some((p, len, _)) => pos < p || (pos == p && word.len() > len),
            };
            if better {
                found = Some((pos, word.len(), direction));
            }
        }
    }
    let Some((pos, len, direction)) = found else {
        return Err(ParseError::Unrecognized);
    };
    let mut rest = s[pos + len..].trim();
    for filler in MOVE_FILLERS {
        if let Some(r) = rest.strip_prefix(filler) {
            rest = r.trim();
            break;
        }
    }
    if rest.is_empty() {
        return Err(ParseError::MissingNumber);
    }

    // The number: optional sign, digits and one decimal point.
    let mut number = String::new();
    let mut seen_digit = false;
    let mut end = 0usize;
    for (i, ch) in rest.char_indices() {
        let allowed = match ch {
            '0'..='9' => {
                seen_digit = true;
                true
            }
            '.' => true,
            '-' | '+' => i == 0,
            _ => false,
        };
        if !allowed {
            break;
        }
        number.push(ch);
        end = i + ch.len_utf8();
    }
    if !seen_digit {
        return Err(if number.is_empty() {
            ParseError::MissingNumber
        } else {
            ParseError::BadNumber
        });
    }
    let value: f64 = number.parse().map_err(|_| ParseError::BadNumber)?;
    if !value.is_finite() {
        return Err(ParseError::BadNumber);
    }
    let unit = rest[end..].trim();
    if unit.is_empty() {
        return Err(ParseError::MissingUnit);
    }
    let scale = match unit.to_ascii_lowercase().as_str() {
        "mm" | "毫米" => 1.0,
        "cm" | "厘米" | "公分" => 10.0,
        _ => return Err(ParseError::UnknownUnit),
    };
    if value == 0.0 {
        return Err(ParseError::Zero);
    }
    let distance_mm = value * scale;
    if !distance_mm.is_finite() || distance_mm.abs() > MAX_DISTANCE_MM {
        return Err(ParseError::OutOfRange);
    }
    Ok(Intent::Move {
        direction,
        distance_mm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn moved(text: &str) -> (MoveDirection, f64) {
        match parse(text) {
            Ok(Intent::Move {
                direction,
                distance_mm,
            }) => (direction, distance_mm),
            other => panic!("{text}: expected a move, got {other:?}"),
        }
    }

    fn scaled(text: &str) -> f64 {
        match parse(text) {
            Ok(Intent::ScaleFont { factor }) => factor,
            other => panic!("{text}: expected a font scale, got {other:?}"),
        }
    }

    #[test]
    fn recognises_moves_in_all_four_directions_with_mm_and_cm() {
        assert_eq!(moved("上移 3 毫米"), (MoveDirection::Up, 3.0));
        assert_eq!(moved("下移 1.5 mm"), (MoveDirection::Down, 1.5));
        assert_eq!(moved("左移 50 毫米"), (MoveDirection::Left, 50.0));
        assert_eq!(moved("右移 2.5 cm"), (MoveDirection::Right, 25.0));
        assert_eq!(moved("右移 2.5 厘米"), (MoveDirection::Right, 25.0));
        assert_eq!(moved("左移 1 公分"), (MoveDirection::Left, 10.0));
        assert_eq!(moved("向上 2 毫米"), (MoveDirection::Up, 2.0));
        assert_eq!(moved("往下 1 cm"), (MoveDirection::Down, 10.0));
        assert_eq!(moved("向左移动 4 毫米"), (MoveDirection::Left, 4.0));
        assert_eq!(moved("把标题右移3mm"), (MoveDirection::Right, 3.0));
    }

    #[test]
    fn recognises_font_size_increases_and_decreases_by_percentage() {
        assert!(close(scaled("字号增加 20%"), 1.2));
        assert!(close(scaled("字号增大 20%"), 1.2));
        assert!(close(scaled("字号加大 50%"), 1.5));
        assert!(close(scaled("字号提高 100%"), 2.0));
        assert!(close(scaled("字号加 10%"), 1.1));
        assert!(close(scaled("字号 +25%"), 1.25));
        assert!(close(scaled("字号减少 10%"), 0.9));
        assert!(close(scaled("字号减小 25%"), 0.75));
        assert!(close(scaled("字号降低 50%"), 0.5));
        assert!(close(scaled("字号缩小 10%"), 0.9));
        assert!(close(scaled("字号减 5%"), 0.95));
        assert!(close(scaled("字号 -10%"), 0.9));
    }

    #[test]
    fn handles_full_width_digits_signs_and_spacing() {
        assert_eq!(moved("上移３毫米"), (MoveDirection::Up, 3.0));
        assert!(close(scaled("字号增加２０％"), 1.2));
        assert_eq!(moved("右移　1.25　cm"), (MoveDirection::Right, 12.5));
        assert!(close(scaled("字号减少 １２．５%"), 0.875));
    }

    #[test]
    fn the_specification_examples_parse() {
        assert_eq!(moved("上移 3 mm"), (MoveDirection::Up, 3.0));
        assert_eq!(moved("上移 3 毫米"), (MoveDirection::Up, 3.0));
        assert!(close(scaled("字号增加 20%"), 1.2));
        assert_eq!(moved("再往上 2 毫米"), (MoveDirection::Up, 2.0));
    }

    #[test]
    fn negative_distances_reverse_direction_and_zero_is_refused() {
        assert_eq!(moved("上移 -3 毫米"), (MoveDirection::Up, -3.0));
        assert_eq!(moved("右移 -2.5 cm"), (MoveDirection::Right, -25.0));
        assert_eq!(parse("上移 0 毫米"), Err(ParseError::Zero));
        assert_eq!(parse("字号增加 0%"), Err(ParseError::Zero));
    }

    #[test]
    fn precision_from_centimetres_to_millimetres_stays_within_a_hundredth() {
        let (_, d) = moved("上移 2.35 厘米");
        assert!((d - 23.5).abs() < 0.01);
        let (_, d) = moved("左移 0.1 cm");
        assert!((d - 1.0).abs() < 0.01);
        let (_, d) = moved("下移 12.7 mm");
        assert!((d - 12.7).abs() < 0.01);
    }

    #[test]
    fn bad_inputs_give_their_own_errors() {
        assert_eq!(parse(""), Err(ParseError::Empty));
        assert_eq!(parse("   "), Err(ParseError::Empty));
        assert_eq!(parse("随便说点什么"), Err(ParseError::Unrecognized));
        assert_eq!(parse("字号调整 20%"), Err(ParseError::Unrecognized));
        assert_eq!(parse("上移"), Err(ParseError::MissingNumber));
        assert_eq!(parse("右移 abc mm"), Err(ParseError::MissingNumber));
        assert_eq!(parse("右移 . mm"), Err(ParseError::BadNumber));
        assert_eq!(parse("上移 3"), Err(ParseError::MissingUnit));
        assert_eq!(parse("上移 3 像素"), Err(ParseError::UnknownUnit));
        assert_eq!(parse("上移 999999999 mm"), Err(ParseError::OutOfRange));
        assert_eq!(parse("字号增加 20"), Err(ParseError::MissingPercent));
        assert_eq!(parse("字号增加 很多%"), Err(ParseError::BadPercent));
        assert_eq!(parse("字号增加 -20%"), Err(ParseError::BadPercent));
        assert_eq!(parse("字号减少 100%"), Err(ParseError::OutOfRange));
        assert_eq!(parse("字号增加 5000%"), Err(ParseError::OutOfRange));
    }

    #[test]
    fn a_sentence_holds_several_instructions_in_order() {
        let intents = parse_all("上移 3 毫米，字号增加 20%").expect("two instructions");
        assert_eq!(intents.len(), 2);
        assert_eq!(
            intents[0],
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 3.0
            }
        );
        match intents[1] {
            Intent::ScaleFont { factor } => assert!(close(factor, 1.2)),
            other => panic!("expected a font scale, got {other:?}"),
        }

        let intents = parse_all("把标题上移 3 mm 然后字号增加 20%").expect("two instructions");
        assert_eq!(intents.len(), 2);
        assert_eq!(
            intents[0],
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 3.0
            }
        );

        let intents = parse_all("上移 3 毫米再右移 2 毫米，然后把字号减少 10%").expect("three");
        assert_eq!(intents.len(), 3);
        assert_eq!(
            intents[1],
            Intent::Move {
                direction: MoveDirection::Right,
                distance_mm: 2.0
            }
        );
        match intents[2] {
            Intent::ScaleFont { factor } => assert!(close(factor, 0.9)),
            other => panic!("expected a font scale, got {other:?}"),
        }

        let intents = parse_all("下移 1.5 cm 并且字号增加 20%").expect("two instructions");
        assert_eq!(intents.len(), 2);
        assert_eq!(
            intents[0],
            Intent::Move {
                direction: MoveDirection::Down,
                distance_mm: 15.0
            }
        );

        let intents = parse_all("先左移 4 毫米，然后字号提高 50%").expect("two instructions");
        assert_eq!(intents.len(), 2);
        assert_eq!(
            intents[0],
            Intent::Move {
                direction: MoveDirection::Left,
                distance_mm: 4.0
            }
        );
        match intents[1] {
            Intent::ScaleFont { factor } => assert!(close(factor, 1.5)),
            other => panic!("expected a font scale, got {other:?}"),
        }
    }

    #[test]
    fn one_instruction_is_a_sequence_of_one_and_bad_clauses_fail() {
        let one = parse_all("字号增加 20%").expect("one instruction");
        assert_eq!(one.len(), 1);
        match one[0] {
            Intent::ScaleFont { factor } => assert!(close(factor, 1.2)),
            other => panic!("expected a font scale, got {other:?}"),
        }
        // A leading "再" is part of the phrase, not an empty clause.
        assert_eq!(
            parse_all("再往上 2 毫米").expect("one instruction"),
            vec![Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 2.0
            }]
        );
        assert_eq!(parse_all("上移 3 毫米；字号 +25%").expect("two").len(), 2);
        assert_eq!(parse_all(""), Err(ParseError::Empty));
        assert_eq!(parse_all("   "), Err(ParseError::Empty));
        assert_eq!(parse_all("，，"), Err(ParseError::Empty));
        assert_eq!(
            parse_all("上移 3 毫米，随便说点什么"),
            Err(ParseError::Unrecognized)
        );
        assert_eq!(
            parse_all("上移，字号增加 20%"),
            Err(ParseError::MissingNumber)
        );
    }
}
