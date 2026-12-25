//! Text chunks: `font` (font table), `stlt` (style table) and `txsm` (text
//! content with its runs), plus the string encodings they use.
//!
//! Layouts follow the public declarative description of the format; see
//! `docs/cdr-format.md` for the status of each fact. Everything here is
//! tolerant: a malformed chunk yields `None` or a shorter result, never a
//! panic.

use crate::parse::Reader;

/// Points per coordinate unit (version 6+: 1/254000 inch).
const PT_PER_UNIT: f64 = 72.0 / 254000.0;
/// Points per coordinate unit before version 6 (1/1000 inch).
const PT_PER_UNIT16: f64 = 72.0 / 1000.0;

/// Upper bounds that keep hostile counts from allocating.
const MAX_FRAMES: usize = 4096;
const MAX_PARAGRAPHS: usize = 65536;
const MAX_RUNS: usize = 65536;
const MAX_CHARS: usize = 4_000_000;

/// Windows-1252 code points for bytes 0x80..0x9f (0 = undefined, mapped to
/// U+FFFD). Bytes below 0x80 and from 0xa0 are Latin-1.
const CP1252_HIGH: [u16; 32] = [
    0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017d, 0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc,
    0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
];

/// Decode single-byte text as Windows-1252, stopping at the first NUL.
pub(crate) fn decode_cp1252(b: &[u8]) -> String {
    b.iter()
        .take_while(|c| **c != 0)
        .map(|&c| {
            if (0x80..0xa0).contains(&c) {
                match CP1252_HIGH[(c - 0x80) as usize] {
                    0 => '\u{fffd}',
                    u => char::from_u32(u as u32).unwrap_or('\u{fffd}'),
                }
            } else {
                c as char
            }
        })
        .collect()
}

/// Decode version 17+ text whose characters are one byte each (Windows-1252)
/// except those flagged `wide`, which are a UTF-16LE unit of two bytes:
/// letters beyond Latin-1 such as "č" (0D 01) or "ř" (59 01). `None` when
/// the widths do not add up to the bytes stored.
pub(crate) fn decode_mixed_width(b: &[u8], wide: &[bool]) -> Option<String> {
    let needed: usize = wide.iter().map(|w| if *w { 2 } else { 1 }).sum();
    if needed != b.len() {
        return None;
    }
    let mut units: Vec<u16> = Vec::with_capacity(wide.len());
    let mut pos = 0;
    for w in wide {
        if *w {
            units.push(u16::from_le_bytes([*b.get(pos)?, *b.get(pos + 1)?]));
            pos += 2;
        } else {
            let c = *b.get(pos)?;
            let u = if (0x80..0xa0).contains(&c) {
                match CP1252_HIGH[(c - 0x80) as usize] {
                    0 => 0xfffd,
                    u => u,
                }
            } else {
                c as u16
            };
            units.push(u);
            pos += 1;
        }
    }
    Some(String::from_utf16_lossy(&units))
}

/// Decode UTF-16LE text, stopping at the first NUL unit.
pub(crate) fn decode_utf16le(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The code page a font record's character set names (the Windows
/// character set values): Latin (0, and the default, OEM and unknown
/// sets) reads as Windows-1252.
pub(crate) fn charset_encoding(charset: u8) -> Option<&'static encoding_rs::Encoding> {
    use encoding_rs::*;
    Some(match charset {
        128 => SHIFT_JIS,
        129 => EUC_KR,
        134 => GBK,
        136 => BIG5,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        163 => WINDOWS_1258,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => return None,
    })
}

/// Single-byte (or double-byte) text in the code page of the character set
/// `charset`, stopping at the first NUL. Symbol fonts (2) keep the byte
/// values, which symbol fonts map to their glyphs.
pub(crate) fn decode_charset(b: &[u8], charset: u8) -> String {
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    if charset == 2 {
        return b.iter().map(|&c| c as char).collect();
    }
    match charset_encoding(charset) {
        Some(enc) => enc.decode_without_bom_handling(b).0.into_owned(),
        None => decode_cp1252(b),
    }
}

/// The Unicode block of the letters a character set adds to the Latin
/// ones, for the sets whose script is not written with Latin letters.
fn charset_script(charset: u8) -> Option<std::ops::RangeInclusive<char>> {
    Some(match charset {
        161 => '\u{370}'..='\u{3ff}',
        177 => '\u{590}'..='\u{5ff}',
        178 => '\u{600}'..='\u{6ff}',
        204 => '\u{400}'..='\u{4ff}',
        222 => '\u{e00}'..='\u{e7f}',
        _ => return None,
    })
}

/// The text of a run in the code page of its character set, or in
/// Windows-1252 when that reading shows the run is Latin text set in a
/// font of another script (#2047: Spanish text in a font recorded with
/// the Arabic set opened with an Arabic letter for each a, i, o and u
/// acute, inside words of Latin letters). The run is Latin when more of
/// its words mix Latin letters with the set's own than are written in
/// the set's letters alone; a lone letter decides nothing.
pub(crate) fn decode_run(b: &[u8], charset: u8) -> String {
    let text = decode_charset(b, charset);
    let Some(script) = charset_script(charset) else {
        return text;
    };
    let latin = |c: char| c < '\u{250}' && c.is_alphabetic();
    let (mut mixed, mut own) = (0usize, 0usize);
    for word in text.split(|c: char| !(latin(c) || script.contains(&c))) {
        let letters = word.chars().filter(|c| script.contains(c)).count();
        if letters == 0 {
            continue;
        }
        if word.chars().any(latin) {
            mixed += 1;
        } else if letters > 1 {
            own += 1;
        }
    }
    if mixed > own {
        decode_charset(b, 0)
    } else {
        text
    }
}

/// The character set is one whose text differs from Windows-1252.
pub(crate) fn is_non_latin_charset(charset: u8) -> bool {
    charset == 2 || charset_encoding(charset).is_some()
}

/// Decoded `text_style_flags`: the low 18 bits name the face (one bit per
/// weight/italic combination), bits 18..20 underline, 21..23 overline,
/// 24..26 strike-through, 27..28 script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StyleFlags(pub u32);

impl StyleFlags {
    const BOLD_BITS: u32 = 0x400 | 0x800 | 0x1000 | 0x2000 | 0x4000 | 0x8000 | 0x1_0000 | 0x2_0000;
    const ITALIC_BITS: u32 = 0x2 | 0x8 | 0x20 | 0x80 | 0x200 | 0x800 | 0x2000 | 0x8000 | 0x2_0000;

    pub fn bold(self) -> bool {
        self.0 & 0x3ffff & Self::BOLD_BITS != 0
    }
    pub fn italic(self) -> bool {
        self.0 & 0x3ffff & Self::ITALIC_BITS != 0
    }
    /// The weight of the face the flags name (100 thin .. 900 heavy);
    /// `None` when no face bit is set.
    pub fn weight(self) -> Option<u16> {
        let face = self.0 & 0x3ffff;
        (face != 0).then(|| (face.trailing_zeros() as u16 / 2 + 1) * 100)
    }
    pub fn underline(self) -> bool {
        (self.0 >> 18) & 0x7 != 0
    }
    pub fn strikethrough(self) -> bool {
        (self.0 >> 24) & 0x7 != 0
    }
}

/// `font` chunk: id, family name and character set.
pub(crate) struct FontRec {
    pub id: u16,
    pub name: String,
    /// The Windows character set of the font's text (the low byte of the
    /// encoding field): 0 Latin, 204 Cyrillic, 238 Central European ...
    pub charset: u8,
}

/// `font`: id u16, encoding u16, style flags u32, 10 unknown bytes, name
/// to the end of the chunk (UTF-16LE from version 12, before that in the
/// code page of the encoding's character set).
pub(crate) fn read_font(d: &[u8], v: u16) -> Option<FontRec> {
    let mut r = Reader::new(d, false);
    let id = r.u16()?;
    let charset = (r.u16()? & 0xff) as u8;
    let _flags = r.u32()?;
    r.skip(10);
    let raw = d.get(r.pos..)?;
    let name = if v >= 12 {
        decode_utf16le(raw)
    } else {
        decode_charset(raw, charset)
    };
    let name = name.trim().to_string();
    if name.is_empty() {
        return None;
    }
    Some(FontRec { id, name, charset })
}

/// Character and paragraph properties a run or a style may set. `None`
/// means "inherit".
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RunStyle {
    pub font_id: Option<u16>,
    /// The character set of the text (before version 12; see
    /// [`decode_charset`]).
    pub charset: Option<u8>,
    pub family: Option<String>,
    pub size_pt: Option<f64>,
    pub flags: Option<StyleFlags>,
    pub bold: Option<bool>,
    /// The face's weight (400 regular, 600 semibold, 700 bold), set with
    /// `bold` when the file gives it.
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    pub fill_id: Option<u32>,
    pub outl_id: Option<u32>,
    /// Alignment code (0 none, 1 left, 2 centre, 3 right, 4 and 5 justify).
    pub align: Option<u32>,
    /// Line spacing as a factor of the character height (1.0 = 100 %).
    pub line_spacing: Option<f64>,
    /// Line spacing as a distance between baselines, mm (set instead of
    /// `line_spacing`).
    pub line_spacing_mm: Option<f64>,
    /// Character spacing as a fraction of the width of the space
    /// character (0 = none).
    pub char_spacing: Option<f64>,
    /// Word spacing as a fraction of the width of the space character
    /// (1 = the space as the font has it).
    pub word_spacing: Option<f64>,
    /// Paragraph indents in points: (left, first line, right).
    pub indent_pt: Option<(f64, f64, f64)>,
    /// The paragraph's tab stops (the style table's tab entries before
    /// version 16, the `tabs` member of a style string's paragraph from
    /// 16), mm from the frame's left edge.
    pub tabs: Option<Vec<tracedraw_core::TabStop>>,
    /// Version 16+ style strings: automatic hyphenation of the
    /// paragraph (`autoHyphenate`, "1" on, "0" off; #4685).
    pub hyphenate: Option<bool>,
    /// Version 16+ style strings: the space before and after a paragraph
    /// as factors of the character height (`beforeParaSpacing` 1.0 is no
    /// extra space, `afterParaSpacing` 0.0 none), and the unit they and
    /// the line spacing are given in (`spacingMethod`: 0 the character
    /// height, 1 points, 2 the point size; read in `paragraph_spacing`).
    pub para_before: Option<f64>,
    pub para_after: Option<f64>,
    pub spacing_method: Option<u32>,
    /// An inline uniform fill colour (version 16 and later style strings
    /// describe the run's fill as an object with its colour);
    /// `Some(None)` is no fill.
    pub fill_color: Option<Option<tracedraw_core::Color>>,
    /// Version 16+ style strings: the characters' own outline (the
    /// `outline` member of the `character` section, #4055); `Some(None)`
    /// is none (width 0), which leaves the object's outline on them.
    pub outline: Option<Option<tracedraw_core::Stroke>>,
    /// Version 16+ style strings: the underline and strikeout styles
    /// (single or double, thin or thick, under every character or the
    /// words only, #5579).
    pub underline: Option<tracedraw_core::LineStyle>,
    pub strikethrough: Option<tracedraw_core::LineStyle>,
    /// Version 16+ style strings: superscript or subscript (`script` 1
    /// and 2, #5579).
    pub position: Option<tracedraw_core::TextPosition>,
    /// Version 16+ style strings: the letters' case (`effect` 1 small
    /// capitals, 2 all capitals, 0 as typed; #5578).
    pub caps: Option<u8>,
    /// Version 16+ style strings: the capitals OpenType features the
    /// character section turns on (`smcp`, `c2sc`, `titl`... "1" on);
    /// `Some` once one of them is named, also when none is on (#5578).
    pub caps_features: Option<Vec<&'static str>>,
    /// Version 22+ style strings: the axes of a variable font set on the
    /// text (`font_axes`), as (tag, value) (#6364).
    pub font_axes: Option<Vec<(String, f64)>>,
    /// Version 16+ character records: the letter's range kerning, as a
    /// fraction of the width of the space character (#5578).
    pub range_kern: Option<f64>,
    /// Versions 7 to 15: a character's own placement, as (angle in
    /// degrees counter-clockwise, horizontal shift and vertical shift in
    /// percent of the font size, up positive).
    pub char_shift: Option<CharShift>,
    /// The font the style gives East Asian letters (the second script
    /// slot of a style table font entry, the `farEast` section of a
    /// version 16+ style string), when it is not the Latin one.
    pub asian: Option<ScriptFont>,
    /// The font the style gives right-to-left letters (Arabic, Persian,
    /// Hebrew...): the `RTL` section of a version 16+ style string, when
    /// it is not the Latin one. A version 27 file sets its Persian title
    /// at 154 pt there with the Latin slot at 24 pt on some letters, and
    /// the file means them all at 154 pt (#2886).
    pub rtl: Option<ScriptFont>,
}

/// The font settings of one script in a style: the style table's font
/// entries hold three (Latin, East Asian, other), the version 16+ style
/// strings `latin`, `farEast` and `RTL` sections.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ScriptFont {
    pub font_id: Option<u16>,
    pub charset: Option<u8>,
    pub family: Option<String>,
    pub size_pt: Option<f64>,
    pub flags: Option<StyleFlags>,
    pub bold: Option<bool>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
}

impl ScriptFont {
    /// The font settings of `s` as a script's font.
    pub fn of(s: &RunStyle) -> ScriptFont {
        ScriptFont {
            font_id: s.font_id,
            charset: s.charset,
            family: s.family.clone(),
            size_pt: s.size_pt,
            flags: s.flags,
            bold: s.bold,
            weight: s.weight,
            italic: s.italic,
        }
    }

    /// Whether the font differs from the Latin settings of `s` in a way
    /// that changes how letters are drawn.
    pub fn differs_from(&self, s: &RunStyle) -> bool {
        let font_set = self.font_id.is_some() || self.family.is_some();
        (font_set && (self.font_id != s.font_id || self.family != s.family))
            || (self.size_pt.is_some() && self.size_pt != s.size_pt)
            || (self.flags.is_some() && self.flags != s.flags)
            || (self.bold.is_some() && self.bold != s.bold)
            || (self.italic.is_some() && self.italic != s.italic)
    }
}

/// Whether a version 16+ run language (`CHS`, `CHT`, `CHC`, `JPN`,
/// `KOR`...) is an East Asian one.
fn is_east_asian_locale(locale: &str) -> bool {
    let l = locale.trim_end_matches('\0').to_ascii_uppercase();
    l.starts_with("CH") || l == "JPN" || l == "KOR" || l == "ZHH" || l == "ZHM" || l == "ZHI"
}

/// Whether a character is set in the East Asian font of a style: the
/// ideographs, kana, hangul, bopomofo, the CJK symbols and punctuation,
/// the enclosed and compatibility forms and the full-width forms.
pub(crate) fn is_east_asian(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x11FF
            | 0x2E80..=0x2FDF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3100..=0x312F
            | 0x3130..=0x318F
            | 0x3190..=0x31FF
            | 0x3200..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
            | 0x20000..=0x3FFFF
    )
}

/// Whether a character is set in the right-to-left font of a style:
/// Hebrew, Arabic (with its supplements and presentation forms), Syriac,
/// Thaana and N'Ko letters, and the Arabic digits and punctuation.
pub(crate) fn is_rtl_script(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
    )
}

/// Which of a style's fonts a character is set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Script {
    Latin,
    EastAsian,
    Rtl,
}

/// `text` cut into runs by the font of the style they are set in, East
/// Asian, right-to-left or the Latin one for the rest, with the script
/// of each. Only the scripts asked for (`asian`, `rtl`) are cut off; the
/// others count as Latin. Characters of no script (spaces, line breaks,
/// common punctuation, the joiners and direction marks) go with the run
/// before them, or with the run after them at the start, so that a
/// word's letters stay one run and join.
pub(crate) fn split_scripts(text: &str, asian: bool, rtl: bool) -> Vec<(String, Script)> {
    let mut out: Vec<(String, Script)> = Vec::new();
    let mut pending = String::new();
    for c in text.chars() {
        let neutral = c.is_whitespace()
            || c.is_ascii_punctuation()
            || c.is_control()
            || matches!(c as u32, 0x200B..=0x200F | 0x2028..=0x202E | 0x2066..=0x2069);
        if neutral {
            match out.last_mut() {
                Some(last) => last.0.push(c),
                None => pending.push(c),
            }
            continue;
        }
        let script = if asian && is_east_asian(c) {
            Script::EastAsian
        } else if rtl && is_rtl_script(c) {
            Script::Rtl
        } else {
            Script::Latin
        };
        match out.last_mut() {
            Some(last) if last.1 == script => last.0.push(c),
            _ => {
                let mut s = std::mem::take(&mut pending);
                s.push(c);
                out.push((s, script));
            }
        }
    }
    if !pending.is_empty() {
        out.push((pending, Script::Latin));
    }
    out
}

/// A character moved and turned on its own (style flags 0x08, 0x10 and
/// 0x20 of a version 7 to 15 text run).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct CharShift {
    /// Degrees, counter-clockwise, about the character's origin.
    pub angle_deg: f64,
    /// Percent of the font size, positive to the right.
    pub x_pct: f64,
    /// Percent of the font size, positive up.
    pub y_pct: f64,
}

impl RunStyle {
    /// `self` on top of `base`: set fields win, unset ones inherit.
    pub fn over(&self, base: &RunStyle) -> RunStyle {
        RunStyle {
            font_id: self.font_id.or(base.font_id),
            charset: self.charset.or(base.charset),
            family: self.family.clone().or_else(|| base.family.clone()),
            size_pt: self.size_pt.or(base.size_pt),
            flags: self.flags.or(base.flags),
            bold: self.bold.or(base.bold),
            // The weight belongs to the bold setting it came with.
            weight: if self.bold.is_some() {
                self.weight
            } else {
                base.weight
            },
            italic: self.italic.or(base.italic),
            fill_id: self.fill_id.or(base.fill_id),
            outl_id: self.outl_id.or(base.outl_id),
            align: self.align.or(base.align),
            // The two ways of giving the spacing replace each other.
            line_spacing: if self.line_spacing.is_some() || self.line_spacing_mm.is_some() {
                self.line_spacing
            } else {
                base.line_spacing
            },
            line_spacing_mm: if self.line_spacing.is_some() || self.line_spacing_mm.is_some() {
                self.line_spacing_mm
            } else {
                base.line_spacing_mm
            },
            char_spacing: self.char_spacing.or(base.char_spacing),
            word_spacing: self.word_spacing.or(base.word_spacing),
            indent_pt: self.indent_pt.or(base.indent_pt),
            tabs: self.tabs.clone().or_else(|| base.tabs.clone()),
            hyphenate: self.hyphenate.or(base.hyphenate),
            para_before: self.para_before.or(base.para_before),
            para_after: self.para_after.or(base.para_after),
            spacing_method: self.spacing_method.or(base.spacing_method),
            fill_color: self.fill_color.or(base.fill_color),
            outline: self.outline.clone().or_else(|| base.outline.clone()),
            underline: self.underline.or(base.underline),
            strikethrough: self.strikethrough.or(base.strikethrough),
            position: self.position.or(base.position),
            caps: self.caps.or(base.caps),
            // The capitals features belong to the font they came with too:
            // a run naming a font of its own and none of them is set
            // without them (#6562: a title's small capitals, set on the
            // object's style for a face that has none, came to the
            // article's runs in another face and turned it to capitals).
            caps_features: if self.caps_features.is_some()
                || !(self.font_id.is_some() || self.family.is_some())
            {
                self.caps_features
                    .clone()
                    .or_else(|| base.caps_features.clone())
            } else {
                None
            },
            // The axes belong to the font they came with.
            font_axes: if self.font_id.is_some() || self.family.is_some() {
                self.font_axes.clone()
            } else {
                self.font_axes.clone().or_else(|| base.font_axes.clone())
            },
            range_kern: self.range_kern.or(base.range_kern),
            char_shift: self.char_shift.or(base.char_shift),
            // A style naming its own font sets it for every script; one
            // that only changes the size or the face keeps the base's
            // East Asian font at that size and face.
            asian: self.script_over(&self.asian, &base.asian),
            // The same for the right-to-left font (#2886).
            rtl: self.script_over(&self.rtl, &base.rtl),
        }
    }

    /// A script's font of `self` (`own`) on top of the base's (`base`):
    /// a style naming its own font sets it for every script; one that
    /// only changes the size or the face keeps the base's font of the
    /// script at that size and face.
    fn script_over(
        &self,
        own: &Option<ScriptFont>,
        base: &Option<ScriptFont>,
    ) -> Option<ScriptFont> {
        if self.font_id.is_some() || self.family.is_some() {
            return own.clone();
        }
        own.clone().or_else(|| {
            base.clone().map(|mut a| {
                if self.size_pt.is_some() {
                    a.size_pt = self.size_pt;
                }
                if self.flags.is_some() {
                    a.flags = self.flags;
                }
                if self.bold.is_some() {
                    a.bold = self.bold;
                    a.weight = self.weight;
                }
                if self.italic.is_some() {
                    a.italic = self.italic;
                }
                a
            })
        })
    }

    /// The style with its East Asian font in place of the Latin one, for
    /// the letters set in it.
    ///
    /// A Latin font in its vertical form (named with a leading `@`) makes
    /// the text vertical, whatever East Asian font the run names: a
    /// version 22 file of #3217 sets one column in `@站酷文艺体` for Latin
    /// letters and `站酷文艺体`, `Arial` and `@宋体` for the ideographs of
    /// its three runs, and the program that wrote it draws the whole
    /// column with its ideographs upright. The East Asian font then takes
    /// the `@` too, so the text reads as vertical (see
    /// `vertical_font_text`); the face itself is found without it.
    pub fn for_east_asian(&self) -> RunStyle {
        let Some(a) = &self.asian else {
            return self.clone();
        };
        let mut s = self.with_script_font(a);
        let latin_vertical = self
            .family
            .as_deref()
            .is_some_and(|f| f.starts_with('@') && f.len() > 1);
        if latin_vertical {
            if let Some(f) = s.family.as_mut().filter(|f| !f.starts_with('@')) {
                f.insert(0, '@');
            }
        }
        s
    }

    /// The style with its right-to-left font in place of the Latin one,
    /// for the Arabic, Persian or Hebrew letters set in it (#2886).
    pub fn for_rtl(&self) -> RunStyle {
        let Some(a) = &self.rtl else {
            return self.clone();
        };
        self.with_script_font(a)
    }

    /// The style with the script font `a` in place of the Latin one.
    fn with_script_font(&self, a: &ScriptFont) -> RunStyle {
        let mut s = self.clone();
        if a.font_id.is_some() || a.family.is_some() {
            s.font_id = a.font_id;
            s.family = a.family.clone();
            s.charset = a.charset.or(s.charset);
            // The Latin font's axes are not this font's.
            s.font_axes = None;
        }
        s.size_pt = a.size_pt.or(s.size_pt);
        s.flags = a.flags.or(s.flags);
        if a.bold.is_some() {
            s.bold = a.bold;
            s.weight = a.weight;
        }
        s.italic = a.italic.or(s.italic);
        s.asian = None;
        s.rtl = None;
        s
    }
}

/// One record of the `stlt` table after its indirections are resolved.
#[derive(Debug, Clone, Default)]
pub(crate) struct StyleRec {
    pub parent: u32,
    /// The sections the record holds: 1 fill and outline alone (a
    /// graphic style), 2 with the character and paragraph settings, 3
    /// with tabs and the rest (text styles).
    pub sections: u32,
    pub style: RunStyle,
}

/// A style table font entry's Latin and East Asian fonts: font id,
/// character set, size in points and style flags.
struct FontEntry {
    latin: (u16, u8, f64, StyleFlags),
    asian: (u16, u8, f64, StyleFlags),
}

/// A style's line spacing as the interval table gives it.
#[derive(Debug, Clone, Copy)]
enum LineSpacing {
    Factor(f64),
    Mm(f64),
}

/// `stlt`: count, mapping tables (fills, outlines, fonts, alignments,
/// intervals, set5, tabs, bullets, indents, hyphens, drop caps, set11),
/// then the style records. Returns (style id, record).
pub(crate) fn read_stlt(d: &[u8], v: u16, warn: &mut dyn FnMut(String)) -> Vec<(u32, StyleRec)> {
    let mut exact = false;
    if v != 8 {
        return read_stlt_set11(d, v, v >= 9, warn, &mut exact);
    }
    // Version 8 has two layouts (800 and the bidirectional 801, which has
    // the set11 table) that the major version cannot tell apart, and
    // files saved for 800 by newer releases hold the table too (both
    // version 8 saves of issue #1139, 2026-10-29). Both readings are
    // tried: the one that ends where the table ends without complaint
    // wins, else the one without complaint, else the one without the
    // table, with its complaints.
    let mut notes = Vec::new();
    let mut exact_without = false;
    let without = read_stlt_set11(d, v, false, &mut |m| notes.push(m), &mut exact_without);
    let mut notes_with = Vec::new();
    let mut exact_with = false;
    let with = read_stlt_set11(d, v, true, &mut |m| notes_with.push(m), &mut exact_with);
    let score = |styles: &[(u32, StyleRec)], notes: &[String], exact: bool| -> u8 {
        match (styles.is_empty(), notes.is_empty(), exact) {
            (true, _, _) => 0,
            (false, true, true) => 3,
            (false, true, false) => 2,
            (false, false, _) => 1,
        }
    };
    let use_with = score(&with, &notes_with, exact_with) > score(&without, &notes, exact_without);
    for m in if use_with { notes_with } else { notes } {
        warn(m);
    }
    if use_with {
        with
    } else {
        without
    }
}

/// [`read_stlt`] with the set11 table present or not. `exact` tells
/// whether every record was read and the last one ended where the table
/// ends.
fn read_stlt_set11(
    d: &[u8],
    v: u16,
    has_set11: bool,
    warn: &mut dyn FnMut(String),
    exact: &mut bool,
) -> Vec<(u32, StyleRec)> {
    let v16 = v < 6;
    let coord_size = if v16 { 2 } else { 4 };
    let mut r = Reader::new(d, v16);
    let Some(num_records) = r.u32() else {
        return Vec::new();
    };
    if num_records == 0 {
        return Vec::new();
    }
    // Entry tables: (id, 4 unknown, value) with an optional tail.
    fn read_entries(r: &mut Reader, extra: usize) -> Option<std::collections::HashMap<u32, u32>> {
        let n = r.u32()? as usize;
        let size = 12 + extra;
        let n = n.min(r.remaining() / size);
        let mut m = std::collections::HashMap::with_capacity(n);
        for _ in 0..n {
            let id = r.u32()?;
            r.skip(4);
            let value = r.u32()?;
            r.skip(extra);
            m.insert(id, value);
        }
        Some(m)
    }
    let Some(fills) = read_entries(&mut r, if v >= 13 { 48 } else { 0 }) else {
        return Vec::new();
    };
    let Some(outls) = read_entries(&mut r, 0) else {
        return Vec::new();
    };
    // Fonts: id, unknown 12 (before 10) / 20, then three scripts (Latin,
    // East Asian, other): font id u16 and encoding u16 each, a size
    // coord each (one for all before 10) and style flags u32 each. A
    // version 14 file (#955) sets Chinese titles in the East Asian slot
    // (a script font at 54 pt) with Arial at 12 pt in the Latin one; a
    // real version 9 file and the version 7 to 9 saves of the program
    // that reads them hold one size and three flags (read as three sizes
    // and one flags word before 2026-10-29).
    let font_gap = if v < 10 { 12 } else { 20 };
    let size_slots = if v >= 10 { 3 } else { 1 };
    let font_size = 4 + font_gap + 3 * 4 + size_slots * coord_size + 12;
    let Some(nf) = r.u32() else {
        return Vec::new();
    };
    let nf = (nf as usize).min(r.remaining() / font_size);
    let mut fonts: std::collections::HashMap<u32, FontEntry> =
        std::collections::HashMap::with_capacity(nf);
    let pt_per_unit = if v16 { PT_PER_UNIT16 } else { PT_PER_UNIT };
    for _ in 0..nf {
        let Some(id) = r.u32() else {
            return Vec::new();
        };
        r.skip(font_gap);
        let mut ids = [(0u16, 0u16); 3];
        for slot in &mut ids {
            let (Some(font_id), Some(enc)) = (r.u16(), r.u16()) else {
                return Vec::new();
            };
            *slot = (font_id, enc);
        }
        let mut sizes = [0.0f64; 3];
        for s in sizes.iter_mut().take(size_slots) {
            let Some(size) = r.sint() else {
                return Vec::new();
            };
            *s = size as f64 * pt_per_unit;
        }
        if size_slots == 1 {
            sizes = [sizes[0]; 3];
        }
        let mut flags = [0u32; 3];
        for f in &mut flags {
            let Some(x) = r.u32() else {
                return Vec::new();
            };
            *f = x;
        }
        let latin = (
            ids[0].0,
            (ids[0].1 & 0xff) as u8,
            sizes[0],
            StyleFlags(flags[0]),
        );
        let asian = (
            ids[1].0,
            (ids[1].1 & 0xff) as u8,
            sizes[1],
            StyleFlags(flags[1]),
        );
        fonts.insert(id, FontEntry { latin, asian });
    }
    let Some(aligns) = read_entries(&mut r, 0) else {
        return Vec::new();
    };
    // Tables we do not use: skip by their fixed record sizes.
    let skip_table = |r: &mut Reader, size: usize| -> Option<()> {
        let n = r.u32()? as usize;
        let n = n.min(r.remaining() / size.max(1));
        r.skip(n * size);
        Some(())
    };
    // Intervals: id, 8 unknown, character spacing i32 (millionths), 4
    // unknown, word spacing i32 (millionths, 1 000 000 the space as it
    // is; #2586: 1 107 391 beside a character spacing of 107 391 in a
    // version 18 file), line spacing, 20 unknown, the line spacing's unit u32: 0
    // (and 2) millionths of the character height, 1 a distance in
    // coordinate units (7 pt stored as 24 694 in a version 12 file whose
    // multi-line text otherwise collapses onto one line).
    let coord_mm = 25.4 / 72.0 * if v16 { PT_PER_UNIT16 } else { PT_PER_UNIT };
    let Some(ni) = r.u32() else {
        return Vec::new();
    };
    let ni = (ni as usize).min(r.remaining() / 52);
    let mut intervals: std::collections::HashMap<u32, (f64, Option<f64>, LineSpacing)> =
        std::collections::HashMap::with_capacity(ni);
    for _ in 0..ni {
        let (Some(id), _, Some(ch), _, Some(word), Some(ln), _, Some(unit)) = (
            r.u32(),
            r.skip(8),
            r.u32(),
            r.skip(4),
            r.u32(),
            r.u32(),
            r.skip(20),
            r.u32(),
        ) else {
            return Vec::new();
        };
        let line = if unit == 1 {
            LineSpacing::Mm(ln as i32 as f64 * coord_mm)
        } else {
            LineSpacing::Factor(ln as i32 as f64 / 1_000_000.0)
        };
        // Zero is taken as not given (files that leave the field empty).
        let word = word as i32 as f64 / 1_000_000.0;
        let word = (word > 0.0 && word <= 20.0).then_some(word);
        intervals.insert(id, (ch as i32 as f64 / 1_000_000.0, word, line));
    }
    if skip_table(&mut r, 152).is_none() {
        return Vec::new();
    }
    let Some(tab_entries) = read_tab_table(&mut r, v) else {
        return Vec::new();
    };
    // Bullets have a variable size.
    let Some(nb) = r.u32() else {
        return Vec::new();
    };
    for _ in 0..(nb as usize).min(4096) {
        if r.remaining() == 0 {
            break;
        }
        r.skip(40);
        if v >= 14 {
            r.skip(4);
        }
        if v >= 13 {
            let Some(ind) = r.u32() else { break };
            r.skip(if ind != 0 { 68 } else { 12 });
        } else {
            r.skip(20);
            if v >= 10 {
                r.skip(8);
            }
            let Some(ind) = r.u32() else { break };
            if ind != 0 {
                r.skip(8);
            }
            r.skip(8);
        }
    }
    // Indents: id, 12 unknown, right, first line, left (coordinates).
    let indent_size = 4 + 12 + 3 * coord_size;
    let Some(nind) = r.u32() else {
        return Vec::new();
    };
    let nind = (nind as usize).min(r.remaining() / indent_size);
    let mut indents: std::collections::HashMap<u32, (f64, f64, f64)> =
        std::collections::HashMap::with_capacity(nind);
    let unit_pt = if v16 { PT_PER_UNIT16 } else { PT_PER_UNIT };
    for _ in 0..nind {
        let (Some(id), _, Some(right), Some(first), Some(left)) =
            (r.u32(), r.skip(12), r.sint(), r.sint(), r.sint())
        else {
            return Vec::new();
        };
        indents.insert(
            id,
            (
                left as f64 * unit_pt,
                first as f64 * unit_pt,
                right as f64 * unit_pt,
            ),
        );
    }
    if skip_table(&mut r, 32 + if v >= 13 { 4 } else { 0 }).is_none()
        || skip_table(&mut r, 28).is_none()
    {
        return Vec::new();
    }
    // The set11 table exists from the CDR 8 variant (801) on (the caller
    // says whether to read it).
    if has_set11 && skip_table(&mut r, 12).is_none() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for _ in 0..(num_records as usize).min(65536) {
        let (Some(num), Some(style_id), Some(parent), _, Some(len)) =
            (r.u32(), r.u32(), r.u32(), r.skip(8), r.u32())
        else {
            break;
        };
        let bytes = (len as usize).saturating_mul(if v >= 12 { 2 } else { 1 });
        if bytes > r.remaining() {
            warn(format!(
                "stlt record {style_id}: name longer than the chunk"
            ));
            break;
        }
        r.skip(bytes);
        let (Some(fill_ref), Some(outl_ref)) = (r.u32(), r.u32()) else {
            break;
        };
        let mut style = RunStyle {
            fill_id: fills.get(&fill_ref).copied(),
            outl_id: outls.get(&outl_ref).copied(),
            ..RunStyle::default()
        };
        if num > 1 {
            let (Some(font_ref), Some(align_ref), Some(interval_ref), Some(_set5)) =
                (r.u32(), r.u32(), r.u32(), r.u32())
            else {
                break;
            };
            if let Some((ch, word, ln)) = intervals.get(&interval_ref) {
                match *ln {
                    LineSpacing::Factor(f) if f > 0.0 && f.is_finite() => {
                        style.line_spacing = Some(f);
                    }
                    LineSpacing::Mm(mm) if mm > 0.0 && mm.is_finite() => {
                        style.line_spacing_mm = Some(mm);
                    }
                    _ => {}
                }
                if ch.is_finite() && ch.abs() <= 20.0 {
                    style.char_spacing = Some(*ch);
                }
                style.word_spacing = *word;
            }
            if has_set11 {
                r.skip(4);
            }
            if let Some(entry) = fonts.get(&font_ref) {
                let (font_id, charset, pt, flags) = entry.latin;
                style.font_id = Some(font_id);
                style.charset = Some(charset);
                if pt > 0.0 && pt.is_finite() {
                    style.size_pt = Some(pt);
                }
                style.flags = Some(flags);
                // The East Asian slot, when it names another font, size
                // or face than the Latin one.
                let (a_id, a_charset, a_pt, a_flags) = entry.asian;
                if a_id != 0 && (a_id != font_id || a_pt != pt || a_flags != flags) {
                    style.asian = Some(ScriptFont {
                        font_id: Some(a_id),
                        charset: Some(a_charset),
                        size_pt: (a_pt > 0.0 && a_pt.is_finite()).then_some(a_pt),
                        flags: Some(a_flags),
                        ..ScriptFont::default()
                    });
                }
            }
            style.align = aligns.get(&align_ref).copied();
        }
        if num > 2 {
            // tab, bullet, indent, hyphen and drop cap ids.
            let (Some(tab_ref), Some(_bullet), Some(indent_ref), Some(_hyphen), Some(_drop)) =
                (r.u32(), r.u32(), r.u32(), r.u32(), r.u32())
            else {
                break;
            };
            if let Some(t) = tab_entries.get(&tab_ref) {
                style.tabs = Some(t.clone());
            }
            if let Some(ind) = indents.get(&indent_ref) {
                if ind.0.is_finite() && ind.1.is_finite() && ind.2.is_finite() {
                    style.indent_pt = Some(*ind);
                }
            }
        }
        out.push((style_id, StyleRec { parent, sections: num, style }));
    }
    *exact = out.len() == num_records as usize && r.remaining() == 0;
    out
}

/// The most columns a text frame is read with (versions 7 to 15).
const MAX_COLUMNS: u32 = 64;

/// The size of a style table tab entry (versions 7 to 15).
pub(crate) const TAB_ENTRY_SIZE: usize = 784;
/// The stops a style table tab entry holds at most.
pub(crate) const TAB_ENTRY_STOPS: usize = 64;

/// A tab stop kind as files give it: 0 left, 1 right (the right stops of
/// the first #1852 samples confirmed by the previews they carry), 2
/// centre and 3 decimal (the #1852 combination files, versions 7 to 21:
/// a frame each of left, centre and right stops, from top to bottom 0, 2
/// and 1, and menus with decimal stops, 3). Codes no file has shown read
/// as left.
pub(crate) fn tab_kind_of(code: u32) -> tracedraw_core::TabKind {
    match code {
        1 => tracedraw_core::TabKind::Right,
        2 => tracedraw_core::TabKind::Center,
        3 => tracedraw_core::TabKind::Decimal,
        _ => tracedraw_core::TabKind::Left,
    }
}

/// The code a file holds for a tab stop kind ([`tab_kind_of`]).
pub(crate) fn tab_code(kind: tracedraw_core::TabKind) -> u32 {
    match kind {
        tracedraw_core::TabKind::Left => 0,
        tracedraw_core::TabKind::Right => 1,
        tracedraw_core::TabKind::Center => 2,
        tracedraw_core::TabKind::Decimal => 3,
    }
}

/// The tab entries of a style table (versions 7 to 15; earlier ones are
/// skipped by their size): each is 784 bytes, an id, 4 bytes, the number
/// of stops (u16), the leader spacing (u16), the leader character (u32),
/// then 64 slots of 12 bytes, of which the first `count` are stops: 1
/// for a stop with a leader and 0 without (#5347), the kind
/// ([`tab_kind_of`]) and the position (i32, coordinate units from the
/// frame's left edge). Files of the #1852 samples, versions 7 to 15,
/// all hold this layout; their root style lists the program's defaults
/// (a left stop every 12.7 mm).
fn read_tab_table(
    r: &mut Reader,
    v: u16,
) -> Option<std::collections::HashMap<u32, Vec<tracedraw_core::TabStop>>> {
    let n = r.u32()? as usize;
    let n = n.min(r.remaining() / TAB_ENTRY_SIZE);
    let mut out = std::collections::HashMap::with_capacity(n);
    for _ in 0..n {
        let rec = r.b.get(r.pos..r.pos.checked_add(TAB_ENTRY_SIZE)?)?;
        r.skip(TAB_ENTRY_SIZE);
        if v < 7 {
            continue;
        }
        let word = |at: usize| -> Option<u32> {
            rec.get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let Some(id) = word(0) else { continue };
        let count = rec
            .get(8..10)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize)
            .min(TAB_ENTRY_STOPS);
        // The leader character, its code (a dot unless it says
        // otherwise), for the stops whose first word turns it on
        // (#5347, as version 16+ style strings give it).
        let leader = word(12)
            .and_then(char::from_u32)
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .unwrap_or('.');
        let mut stops = Vec::with_capacity(count);
        for k in 0..count {
            let at = 16 + k * 12;
            let (Some(on), Some(kind), Some(pos)) = (word(at), word(at + 4), word(at + 8)) else {
                break;
            };
            let mm = pos as i32 as f64 * PT_PER_UNIT * 25.4 / 72.0;
            if mm.is_finite() && (0.0..=10_000.0).contains(&mm) {
                let mut stop = tracedraw_core::TabStop::new(mm, tab_kind_of(kind));
                if on == 1 {
                    stop.leader = Some(leader);
                }
                stops.push(stop);
            }
        }
        out.insert(id, stops);
    }
    Some(out)
}

/// The `tabs` member of a version 16+ style string's paragraph: stops
/// separated by `|`, each three numbers: 1 for a stop with a leader and
/// 0 without (#5347), the kind ([`tab_kind_of`]) and the position in
/// coordinate units ("0,1,1681755" is a right stop 168.18 mm from the
/// frame's left edge). An empty string is no stops.
pub(crate) fn parse_tabs_member(s: &str) -> Option<Vec<tracedraw_core::TabStop>> {
    let mut out = Vec::new();
    for stop in s.split('|').map(str::trim).filter(|t| !t.is_empty()) {
        let nums: Vec<f64> = stop
            .split(',')
            .map(|n| n.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        let (Some(kind), Some(pos)) = (nums.get(1), nums.get(2)) else {
            return None;
        };
        let mm = pos * PT_PER_UNIT * 25.4 / 72.0;
        if !mm.is_finite() || !(0.0..=10_000.0).contains(&mm) || *kind < 0.0 {
            return None;
        }
        let mut stop = tracedraw_core::TabStop::new(mm, tab_kind_of(*kind as u32));
        // The first number turns the stop's leader on (#5347: the dotted
        // stop of an index, "1,1,508445", among stops of 0); its
        // character is the paragraph's `tabLeaderChar`, a dot unless it
        // says otherwise.
        if nums.first().is_some_and(|f| *f != 0.0) {
            stop.leader = Some('.');
        }
        out.push(stop);
        if out.len() >= TAB_ENTRY_STOPS * 4 {
            break;
        }
    }
    Some(out)
}

/// One styled run of text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextRun {
    pub text: String,
    pub style: RunStyle,
    /// Before version 12: the run's bytes, decoded in its font's code page
    /// once its style is resolved (`text` holds them read as
    /// Windows-1252).
    pub raw: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TextParagraph {
    pub style_id: u32,
    /// Paragraph-wide properties (version 16+ style strings); runs sit on top.
    pub base: RunStyle,
    pub runs: Vec<TextRun>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Txsm {
    /// At least one frame is fitted to a path (the path itself is a
    /// sibling object in the same group).
    pub on_path: bool,
    /// How the first frame fitted to a path sits on it (version 16+).
    pub path_settings: Option<PathSettings>,
    pub paragraphs: Vec<TextParagraph>,
    /// Version 16+ run records holding a style of their own while marked
    /// as applying none of its members (see `read_txsm_16`).
    pub inert_styles: usize,
    /// The settings of the first paragraph frame (version 16+: the style
    /// string of its frame record, holding its columns).
    pub frame_style: Option<String>,
    /// Version 16+: the style string of each frame the text runs through,
    /// in the order of `frame_ids`, each holding that frame's own
    /// columns (#6639).
    pub frame_styles: Vec<Option<String>>,
    /// Version 16+: the record's layout version (1700, 1800 ...).
    pub layout: Option<u16>,
    /// Version 16+ paragraph text (the frame flag clear): each
    /// paragraph's default style string as stored, for the checker.
    pub frame_text_styles: Vec<String>,
    /// Versions 7 to 15: the first frame's columns when it has several
    /// (their number and the gutter after the first, in file units).
    pub columns: Option<(u32, f64)>,
    /// Version 16+: the numbers (`spnd`) of the paragraph frames the text
    /// runs through, in order, the frame holding the record first. A text
    /// that continues in other frames lists them all; those frames keep
    /// no text record of their own (#4104, #2018).
    pub frame_ids: Vec<u32>,
}

/// How a text fitted to a path sits on it: the 40 bytes after the
/// on-path flag of a version 16+ `txsm` frame (assumed from a version 21
/// file: two texts on one circle, at its top and bottom).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PathSettings {
    /// 4: the middle of the text sits at `offset` (the only value seen).
    pub placement: u32,
    /// Along the baseline, from the path's start, in coordinate units.
    pub offset: i32,
    /// From the path to the baseline, in coordinate units; negative
    /// towards the inside of a closed path.
    pub distance: i32,
    /// Placed on the other side of the path (both flags seen together).
    pub mirror_h: bool,
    pub mirror_v: bool,
}

impl PathSettings {
    fn read(b: &[u8]) -> Option<PathSettings> {
        let word = |i: usize| -> Option<i32> {
            let w = b.get(i * 4..i * 4 + 4)?;
            Some(i32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        };
        Some(PathSettings {
            placement: word(1)? as u32,
            offset: word(4)?,
            distance: word(6)?,
            mirror_h: word(8)? != 0,
            mirror_v: word(9)? != 0,
        })
    }
}

/// `txsm`: two layouts, versions 7 to version 15 and version 16+. Versions before 7 are
/// not described and yield `None`.
pub(crate) fn read_txsm(
    d: &[u8],
    v: u16,
    charset: u8,
    warn: &mut dyn FnMut(String),
) -> Option<Txsm> {
    if v == 6 {
        return read_txsm_6(d);
    }
    if v < 6 {
        return read_txsm_5(d, v, warn);
    }
    if v >= 16 {
        read_txsm_16(d, v, charset, warn)
    } else if v == 8 {
        // Version 8 has two layouts (800 and the bidirectional 801) that
        // the major version cannot tell apart: frames of 32 or 34 bytes.
        // The shorter one first; when its counts are implausible, the
        // longer one.
        let mut notes = Vec::new();
        let short = read_txsm_7_frames(d, v, 32, &mut |m| notes.push(m));
        if short.is_some() && notes.is_empty() {
            return short;
        }
        let mut notes_long = Vec::new();
        let long = read_txsm_7_frames(d, v, 34, &mut |m| notes_long.push(m));
        let use_long = long.is_some() && notes_long.is_empty();
        for m in if use_long { notes_long } else { notes } {
            warn(m);
        }
        if use_long {
            long
        } else {
            short
        }
    } else {
        read_txsm_7(d, v, warn)
    }
}

/// Paragraphs of single-byte characters split at carriage returns (a line
/// feed after one is dropped), all at `size_pt`.
fn early_paragraphs(chars: &[u8], size_pt: Option<f64>) -> Txsm {
    let style = RunStyle {
        size_pt: size_pt.filter(|p| *p > 0.0 && p.is_finite()),
        ..RunStyle::default()
    };
    // Lines end with CR, or CR LF (version 5): the LF is not a character.
    let paragraphs = chars
        .split(|c| *c == b'\r')
        .map(|line| line.strip_prefix(b"\n").unwrap_or(line))
        .map(|line| TextParagraph {
            style_id: 0,
            base: RunStyle::default(),
            runs: split_byte_runs(line, &[(line.len(), style.clone())]),
        })
        .collect();
    Txsm {
        on_path: false,
        path_settings: None,
        paragraphs,
        inert_styles: 0,
        frame_style: None,
        frame_styles: Vec::new(),
        layout: None,
        frame_text_styles: Vec::new(),
        columns: None,
        frame_ids: Vec::new(),
    }
}

/// Version 5 text (one file): the font size at byte 40 (u16, thousandths
/// of an inch), the character count at 50 (u16), then a record of 8 bytes
/// a character: advance, an unknown word, the character (u16, its code
/// page) and the style. Version 4 is read the same way (assumed).
fn read_txsm_5(d: &[u8], v: u16, warn: &mut dyn FnMut(String)) -> Option<Txsm> {
    let word =
        |at: usize| -> Option<u16> { Some(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?])) };
    if v < 4 {
        warn(format!(
            "txsm layout of version {v} is not described; text skipped"
        ));
        return None;
    }
    let size = word(40)? as f64 * PT_PER_UNIT16;
    let n = word(50)? as usize;
    if 52 + n * 8 > d.len() {
        warn("version 5 text: character count past the record; text skipped".into());
        return None;
    }
    let chars: Vec<u8> = (0..n)
        .filter_map(|k| word(52 + k * 8 + 4).map(|c| c as u8))
        .collect();
    Some(early_paragraphs(&chars, Some(size)))
}

/// Version 6 text (one file, four texts): the number of 60-byte style
/// blocks at byte 96 (u32), the blocks from 100 (the first holding the
/// font size at 36, u32 in coordinate units), then the character count
/// (u32) and a record of 12 bytes a character: advance, the character
/// (u32, its code page) and flags.
fn read_txsm_6(d: &[u8]) -> Option<Txsm> {
    let dword = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes([
            *d.get(at)?,
            *d.get(at + 1)?,
            *d.get(at + 2)?,
            *d.get(at + 3)?,
        ]))
    };
    let blocks = dword(96)? as usize;
    if blocks == 0 || blocks > 1024 {
        return None;
    }
    let size = coord_pt(dword(100 + 36)? as i32);
    let at = 100 + 60 * blocks;
    let n = dword(at)? as usize;
    if n > MAX_CHARS || at + 4 + n * 12 > d.len() {
        return None;
    }
    let chars: Vec<u8> = (0..n)
        .filter_map(|k| dword(at + 4 + k * 12 + 4).map(|c| c as u8))
        .collect();
    Some(early_paragraphs(&chars, Some(size)))
}

fn coord_pt(raw: i32) -> f64 {
    raw as f64 * PT_PER_UNIT
}

fn read_txsm_7(d: &[u8], v: u16, warn: &mut dyn FnMut(String)) -> Option<Txsm> {
    read_txsm_7_frames(d, v, 32, warn)
}

/// [`read_txsm_7`] with the size of a version 8 text frame given.
fn read_txsm_7_frames(
    d: &[u8],
    v: u16,
    frame_v8: usize,
    warn: &mut dyn FnMut(String),
) -> Option<Txsm> {
    let mut r = Reader::new(d, false);
    let frame = r.u32()? != 0;
    r.skip(32);
    if v >= 15 {
        r.skip(1);
    }
    let mut any_on_path = false;
    if v < 8 {
        let on_path = r.u32()?;
        if on_path != 0 {
            any_on_path = true;
            r.skip(32);
        }
    }
    let nf = r.u32()? as usize;
    if nf > MAX_FRAMES {
        return None;
    }
    // The first frame's columns (count, gutter in file units) when it has
    // several.
    let mut out_columns: Option<(u32, f64)> = None;
    for _ in 0..nf {
        let _frame_id = r.u32()?;
        r.skip(48);
        if v >= 8 {
            let on_path = r.u32()?;
            if on_path != 0 {
                any_on_path = true;
                r.skip(4);
                if v >= 13 {
                    r.skip(8);
                }
                r.skip(28);
                if v >= 15 {
                    r.skip(8);
                }
            } else if v >= 15 {
                r.skip(8);
            }
        }
        if !frame {
            // Version 8: 32 bytes (800) or 34 (the bidirectional 801),
            // chosen by the caller. The block holds the frame's column
            // count (at byte 4, at byte 8 from version 15) and then a
            // width and a gutter (two i32) for each column, so a frame of
            // more than one column has 8 more bytes a column (#1852: the
            // two-column frames of the combination files, versions 7 to
            // 15).
            let at = r.pos + if v >= 15 { 8 } else { 4 };
            let word = |i: usize| {
                d.get(i..i + 4)
                    .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            };
            let columns = word(at).map_or(1, |n| n as u32);
            let extra = if (2..=MAX_COLUMNS).contains(&columns) {
                // The first column's gutter: after the count, 2 bytes
                // from version 8, and the column's width.
                let gutter = word(at + 4 + if v >= 8 { 2 } else { 0 } + 4);
                if out_columns.is_none() {
                    out_columns = gutter.filter(|g| *g >= 0).map(|g| (columns, f64::from(g)));
                }
                (columns as usize - 1) * 8
            } else {
                0
            };
            r.skip(
                extra
                    + if v >= 15 {
                        40
                    } else if v >= 14 {
                        36
                    } else if v > 8 {
                        34
                    } else if v == 8 {
                        frame_v8
                    } else {
                        36
                    },
            );
        } else if v >= 15 {
            r.skip(4);
        }
    }
    let np = r.u32()? as usize;
    if np > MAX_PARAGRAPHS {
        return None;
    }
    let mut out = Txsm {
        on_path: any_on_path,
        path_settings: None,
        paragraphs: Vec::new(),
        inert_styles: 0,
        frame_style: None,
        frame_styles: Vec::new(),
        layout: None,
        frame_text_styles: Vec::new(),
        columns: out_columns,
        frame_ids: Vec::new(),
    };
    for _ in 0..np {
        let style_id = r.u32()?;
        r.skip(1);
        // Version 13+ with the frame flag: one more byte; when it is 1,
        // 64 bytes follow (a version 14 file: the frame's id, -1, the
        // frame's matrix and 8 zero bytes, before text whose letters are
        // each moved and turned; #955), as in version 16 on.
        if v >= 13 && frame && r.u8()? == 1 {
            r.skip(64);
        }
        let ns = r.u32()? as usize;
        if ns > MAX_RUNS || ns > r.remaining() / 3 {
            return finish(out, warn, "style count");
        }
        let mut styles: Vec<(usize, RunStyle)> = Vec::with_capacity(ns);
        for _ in 0..ns {
            let n = r.u16()? as usize;
            let flags = r.u8()?;
            let fl3 = if v >= 8 { r.u8()? } else { 0 };
            let mut s = RunStyle::default();
            if flags & 0x01 != 0 {
                s.font_id = Some(r.u16()?);
                s.charset = Some((r.u16()? & 0xff) as u8);
            }
            if flags & 0x02 != 0 {
                s.flags = Some(StyleFlags(r.u32()?));
            }
            if flags & 0x04 != 0 {
                let pt = coord_pt(r.i32()?);
                if pt > 0.0 {
                    s.size_pt = Some(pt);
                }
            }
            // The character's angle (millionths of a degree) and its
            // horizontal and vertical shifts (hundredths of the font
            // size): a version 14 seal's ring of letters, each turned and
            // moved onto the ring (#955).
            let angle = if flags & 0x08 != 0 {
                Some(r.i32()?)
            } else {
                None
            };
            let dx = if flags & 0x10 != 0 {
                Some(r.i32()?)
            } else {
                None
            };
            let dy = if flags & 0x20 != 0 {
                Some(r.i32()?)
            } else {
                None
            };
            if angle.is_some() || dx.is_some() || dy.is_some() {
                s.char_shift = char_shift(angle, dx, dy);
            }
            if flags & 0x40 != 0 {
                s.fill_id = Some(r.u32()?);
                if v >= 13 {
                    r.skip(48);
                }
            }
            if flags & 0x80 != 0 {
                s.outl_id = Some(r.u32()?);
            }
            if fl3 & 0x02 != 0 {
                let len = r.u32()? as usize;
                r.skip(len.saturating_mul(2));
            }
            if fl3 & 0x08 != 0 {
                if v < 13 {
                    r.skip(4);
                } else {
                    let len = r.u32()? as usize;
                    r.skip(len.saturating_mul(2));
                }
            }
            if fl3 & 0x20 != 0 {
                // A flag byte. Version 15 reads it and, when it is set,
                // a 52-byte block follows it (a version 15 file: the
                // character count comes 1 and 53 bytes after it). Before,
                // the byte is peeked and starts a 4-byte block when set.
                let flag = *d.get(r.pos)?;
                if v >= 15 {
                    r.skip(if flag != 0 { 53 } else { 1 });
                } else if flag != 0 {
                    r.skip(4);
                }
            }
            styles.push((n, s));
        }
        let nc = r.u32()? as usize;
        if nc > MAX_CHARS {
            return finish(out, warn, "character count");
        }
        // One record a character; from version 12 they are 8 bytes and
        // bit 0 of the first marks a character stored in two bytes.
        let mut wide = Vec::new();
        let mut style_of = Vec::new();
        if v >= 12 {
            if nc > r.remaining() / 8 {
                return finish(out, warn, "character count");
            }
            wide.reserve(nc);
            style_of.reserve(nc);
            for _ in 0..nc {
                let first = r.u8()?;
                r.skip(1);
                let style = r.u8()?;
                wide.push(first & 1 != 0);
                style_of.push((style >> 1) as usize);
                r.skip(5);
            }
        } else {
            // Four bytes a character; the third numbers its style as from
            // version 12 (a version 8 file: "x\u{c4}y" in one font with
            // the middle letter, style 1, in a symbol font).
            if nc > r.remaining() / 4 {
                return finish(out, warn, "character count");
            }
            style_of.reserve(nc);
            for _ in 0..nc {
                r.skip(2);
                style_of.push((r.u8()? >> 1) as usize);
                r.skip(1);
            }
        }
        let nbytes = if v >= 12 { r.u32()? as usize } else { nc };
        let text = d.get(r.pos..r.pos.checked_add(nbytes)?)?;
        r.skip(nbytes);
        let has_path = r.u8()?;
        if has_path != 0 {
            r.skip(nc.saturating_mul(24));
        }
        // From version 12 a character is one byte (in its font's code
        // page) unless its record flags it as a UTF-16LE unit of two bytes
        // ("ć" in a Croatian word stored as 07 01 among single-byte
        // Portuguese letters). Text with every character in two bytes and
        // no flags is read as UTF-16.
        // Bits 1 to 7 of the third byte of a character's record (in
        // versions 8 to 11 too) number its style in the list above (a version 15 file: "MASS IN RUNNING ORDER 941 kg",
        // the figures 2, the rest 0 and 1). When they do, they decide the
        // runs; the lengths in the style list do not add up to the text.
        if style_of.iter().any(|i| *i != 0) && style_of.iter().all(|i| *i < styles.len()) {
            styles = runs_by_index(&style_of, &styles);
        }
        let any_wide = wide.iter().any(|w| *w);
        let runs = if v < 12 || (nbytes == nc && !any_wide) {
            split_byte_runs(text, &styles)
        } else if let Some(s) = decode_mixed_width(text, &wide) {
            split_runs(&s, &styles)
        } else if nbytes == nc.saturating_mul(2) {
            split_runs(&decode_utf16le(text), &styles)
        } else {
            warn(format!(
                "text of {nc} characters in {nbytes} bytes; read one byte per character"
            ));
            split_byte_runs(text, &styles)
        };
        out.paragraphs.push(TextParagraph {
            style_id,
            base: RunStyle::default(),
            runs,
        });
    }
    Some(out)
}

/// A character's placement from its raw fields (a shift of 100 is the
/// font size); values out of reason (shifts beyond 100 times the font
/// size) are dropped. A placement given as nought is kept: it puts the
/// letter back on the baseline under a paragraph style that raises its
/// letters (a version 27 menu's prices, "$1800" with a raised style and
/// the "8" set back to 0, the "00" left raised, #6663).
fn char_shift(angle: Option<i32>, dx: Option<i32>, dy: Option<i32>) -> Option<CharShift> {
    const MAX_SHIFT: i32 = 10_000;
    let dx = dx.unwrap_or(0);
    let dy = dy.unwrap_or(0);
    if dx.unsigned_abs() > MAX_SHIFT as u32 || dy.unsigned_abs() > MAX_SHIFT as u32 {
        return None;
    }
    let shift = CharShift {
        // Turned the short way: 347 degrees is -13.
        angle_deg: {
            let a = (f64::from(angle.unwrap_or(0)) / 1_000_000.0).rem_euclid(360.0);
            if a > 180.0 {
                a - 360.0
            } else {
                a
            }
        },
        x_pct: f64::from(dx),
        y_pct: f64::from(dy),
    };
    Some(shift)
}

/// `deg` half a turn on, the short way (-180 to 180).
fn half_turned(deg: f64) -> f64 {
    let a = (deg + 180.0).rem_euclid(360.0);
    if a > 180.0 {
        a - 360.0
    } else {
        a
    }
}

/// Runs of consecutive characters sharing a style index, each with the
/// style it names.
fn runs_by_index(style_of: &[usize], styles: &[(usize, RunStyle)]) -> Vec<(usize, RunStyle)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &i in style_of {
        match runs.last_mut() {
            Some((n, last)) if *last == i => *n += 1,
            _ => runs.push((1, i)),
        }
    }
    runs.into_iter()
        .filter_map(|(n, i)| styles.get(i).map(|(_, s)| (n, s.clone())))
        .collect()
}

/// Return what was read so far when a count is implausible.
fn finish(out: Txsm, warn: &mut dyn FnMut(String), what: &str) -> Option<Txsm> {
    warn(format!("txsm: implausible {what}; text truncated"));
    if out.paragraphs.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Cut `units` into runs of `n` units per style; a shortfall extends the
/// last run, and a surplus becomes a run with no properties. Never empty.
fn split_by_lengths<'t, T>(
    units: &'t [T],
    styles: &[(usize, RunStyle)],
) -> Vec<(&'t [T], RunStyle)> {
    let mut runs = Vec::new();
    let mut pos = 0usize;
    for (i, (n, s)) in styles.iter().enumerate() {
        let last = i + 1 == styles.len();
        let end = if last {
            units.len()
        } else {
            pos.saturating_add(*n).min(units.len())
        };
        if end > pos || last {
            runs.push((&units[pos..end], s.clone()));
        }
        pos = end;
    }
    if pos < units.len() {
        runs.push((&units[pos..], RunStyle::default()));
    }
    if runs.is_empty() {
        runs.push((units, RunStyle::default()));
    }
    runs
}

/// Cut `text` into runs of `n` letters per style (see
/// [`split_by_lengths`]). A letter is a UTF-16 unit, as files count them:
/// a letter beyond U+FFFF (an emoji) is two, a surrogate pair. Counted in
/// characters, every run after such a letter started one letter late.
fn split_runs(text: &str, styles: &[(usize, RunStyle)]) -> Vec<TextRun> {
    let units: Vec<u16> = text.encode_utf16().collect();
    split_by_lengths(&units, styles)
        .into_iter()
        .map(|(u, style)| TextRun {
            text: String::from_utf16_lossy(u),
            style,
            raw: None,
        })
        .collect()
}

/// Cut single-byte `text` (before version 12; it ends at the first NUL)
/// into runs of `n` bytes per style, each keeping its bytes for decoding
/// in its font's code page.
fn split_byte_runs(text: &[u8], styles: &[(usize, RunStyle)]) -> Vec<TextRun> {
    let text = &text[..text.iter().position(|c| *c == 0).unwrap_or(text.len())];
    split_by_lengths(text, styles)
        .into_iter()
        .map(|(b, style)| TextRun {
            text: decode_cp1252(b),
            style,
            raw: Some(b.to_vec()),
        })
        .collect()
}

fn read_style_string(r: &mut Reader, d: &[u8], v: u16, charset: u8) -> Option<String> {
    let len = r.u32()? as usize;
    let bytes = if v < 17 { len.saturating_mul(2) } else { len };
    let s = d.get(r.pos..r.pos.checked_add(bytes)?)?;
    r.skip(bytes);
    Some(if v < 17 {
        decode_utf16le(s)
    } else {
        decode_style_bytes(s, charset)
    })
}

/// A style string of version 17 on, held as bytes: UTF-8, as the object
/// style strings and the strings TraceDraw writes are, so a font named
/// in Chinese ("方正黑体_GBK") reads as named (#898); bytes that are not
/// UTF-8 read in the code page of the file's fonts (`charset`, the
/// character set most `font` records name: a file written on a Chinese
/// system holds the name in GBK, 134), else as Windows-1252, stopping at
/// the first NUL either way.
pub(crate) fn decode_style_bytes(b: &[u8], charset: u8) -> String {
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) if charset != 2 && is_non_latin_charset(charset) => decode_charset(b, charset),
        Err(_) => decode_cp1252(b),
    }
}

/// Whether a style string starts at `at`: its length, then (after any
/// white space) the `{` that opens it, in UTF-16 before version 17.
fn style_string_at(d: &[u8], at: usize, v: u16) -> bool {
    let Some(len) = d
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    else {
        return false;
    };
    let unit = if v < 17 { 2 } else { 1 };
    let Some(body) = len
        .checked_mul(unit)
        .and_then(|n| d.get(at + 4..at + 4 + n))
    else {
        return false;
    };
    body.iter().step_by(unit).find(|c| !c.is_ascii_whitespace()) == Some(&b'{')
}

fn read_txsm_16(d: &[u8], v: u16, charset: u8, warn: &mut dyn FnMut(String)) -> Option<Txsm> {
    let mut r = Reader::new(d, false);
    // Not zero: the frame layout of the records below (artistic text has
    // it too in version 21, with all bits set).
    let frame = r.u32()? != 0;
    r.skip(32);
    let layout = r.u16()?;
    r.skip(3);
    let nf = r.u32()? as usize;
    if nf > MAX_FRAMES {
        return None;
    }
    let mut any_on_path = false;
    let mut path_settings = None;
    let mut frame_style = None;
    let mut frame_styles = Vec::with_capacity(nf);
    let mut frame_ids = Vec::with_capacity(nf);
    for _ in 0..nf {
        frame_ids.push(r.u32()?);
        r.skip(48);
        let on_path = r.u32()?;
        if on_path != 0 {
            any_on_path = true;
            if path_settings.is_none() {
                path_settings = d.get(r.pos..r.pos + 40).and_then(PathSettings::read);
            }
            r.skip(40);
        }
        r.skip(8);
        if !frame {
            // 0, the frame's height (negative), 0, its width, then its
            // settings (files of versions 19, 22 and 27).
            r.skip(16);
            let style = read_style_string(&mut r, d, v, charset)?;
            if frame_style.is_none() {
                frame_style = Some(style.clone());
            }
            frame_styles.push(Some(style));
        } else {
            frame_styles.push(None);
        }
    }
    let np = r.u32()? as usize;
    if np > MAX_PARAGRAPHS {
        return None;
    }
    let mut out = Txsm {
        on_path: any_on_path,
        path_settings,
        paragraphs: Vec::new(),
        inert_styles: 0,
        frame_style,
        frame_styles,
        layout: Some(layout),
        frame_text_styles: Vec::new(),
        columns: None,
        frame_ids,
    };
    let mut graphics = 0;
    for _ in 0..np {
        let style_id = r.u32()?;
        r.skip(1);
        let flag = if frame { r.u8()? } else { 0 };
        // Flag 1: 64 bytes follow, two u32 (4 and 0 seen), a matrix of
        // six f64 placing the line, then two u32 that read as the
        // horizontal and vertical mirror flags of text fitted to a path.
        // Both set turn every letter half a turn more than its own angle
        // says: the captions of a version 20 file (#4379), detached from
        // the bottom of their circles, hold letter angles of 139 to 220
        // degrees and the file's preview shows them upright, curving
        // under the circle (assumed from that one file).
        let mut turned = false;
        if flag == 1 {
            let word = |k: usize| {
                d.get(r.pos + k..r.pos + k + 4)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            };
            turned = word(56).is_some_and(|w| w == 1) && word(60).is_some_and(|w| w == 1);
            r.skip(64);
        }
        // Paragraph text of a layout before 1700 may hold the paragraph's
        // base style before its default (public notes), or only the
        // default, as the 84 paragraph texts of layout 1500 in a version
        // 21 file do (#1833: the record count follows it). A second string
        // is taken only when one starts there.
        let mut base = RunStyle::default();
        let mut first = read_style_string(&mut r, d, v, charset)?;
        if layout < 1700 && !frame && style_string_at(d, r.pos, v) {
            base = parse_style_string(&first);
            first = read_style_string(&mut r, d, v, charset)?;
        }
        if !frame {
            out.frame_text_styles.push(first.clone());
        }
        let default = parse_style_string(&first).over(&base);
        let nr = r.u32()? as usize;
        if nr > MAX_RUNS || nr > r.remaining() / 6 {
            return finish(out, warn, "style record count");
        }
        let mut records: Vec<RunStyle> = Vec::with_capacity(nr);
        let mut east_asian: Vec<bool> = Vec::with_capacity(nr);
        for _ in 0..nr {
            let _st1 = r.u16()?;
            let st2 = r.u16()?;
            let st3 = r.u16()?;
            // Bit 1: the run is a graphic placed in the line as a letter.
            // A word (0 in the samples), the graphic's byte count (u32)
            // and its bytes (a compressed Corel metafile that starts
            // "CMX3") come first (a version 18 file's two texts, each a
            // word with a graphic after its first letter, #3181: read
            // without them, the style string's length was taken from the
            // graphic and both texts were skipped). The graphic is not
            // drawn; its letter stays.
            if st3 & 0x02 != 0 {
                r.skip(2);
                let len = r.u32()? as usize;
                r.skip(len);
                graphics += 1;
            }
            if st2 == 0x3fff && st3 & 0x11 == 0x11 {
                let len = r.u32()? as usize;
                r.skip(if v >= 17 { len } else { len.saturating_mul(2) });
            }
            // Bit 2: the run's language (UTF-16 letters such as `ENU` or
            // `CHC`).
            let mut locale = String::new();
            if st3 & 0x04 != 0 {
                let len = r.u32()? as usize;
                if let Some(b) = d.get(r.pos..r.pos.saturating_add(len.saturating_mul(2))) {
                    locale = decode_utf16le(b);
                }
                r.skip(len.saturating_mul(2));
            }
            // Bit 3: the run is a print merge field. A word (0 in the
            // samples), the field name's length and its UTF-16 letters
            // follow the language (a version 24 file's twelve texts of
            // fields such as "EVTI", stored as the text "<EVTI>", #2969).
            if st3 & 0x08 != 0 {
                r.skip(2);
                let len = r.u16()? as usize;
                r.skip(len.saturating_mul(2));
            }
            // Every record ends with a style string, also one marked
            // with neither members nor a locale (0, 0): the files of
            // versions 16 to 27 that hold such records (the saves of
            // #1139 and #1297 of a text the program that wrote them had
            // made one record of) carry `{"character":{}}` there.
            let text = read_style_string(&mut r, d, v, charset)?;
            let style = parse_style_string(&text);
            // A style marked with no member applying is ignored by the
            // program that wrote the samples (TraceDraw wrote its runs so
            // until 0.28, #1297); it is read all the same.
            if st2 == 0 && style != RunStyle::default() {
                out.inert_styles += 1;
            }
            records.push(style);
            east_asian.push(is_east_asian_locale(&locale));
        }
        let nc = r.u32()? as usize;
        if nc > MAX_CHARS || nc > r.remaining() / 8 {
            return finish(out, warn, "character count");
        }
        let mut overrides = Vec::with_capacity(nc);
        let mut wide = Vec::with_capacity(nc);
        let mut kerns = Vec::with_capacity(nc);
        for _ in 0..nc {
            let flags = r.u16()?;
            let third = r.u8()?;
            let idx = third >> 1;
            r.skip(5);
            overrides.push(idx as usize);
            wide.push(flags & 1 != 0);
            kerns.push(range_kern(flags, third));
        }
        let nbytes = r.u32()? as usize;
        let text = d.get(r.pos..r.pos.checked_add(nbytes)?)?;
        r.skip(nbytes);
        let has_path = r.u8()?;
        if has_path != 0 {
            r.skip(nc.saturating_mul(24));
        }
        // From version 17 a character is one byte (Windows-1252) unless
        // its record's flag bit 0 is set: then it is a UTF-16LE unit of
        // two bytes (seen in a version 22 file: "č" stored as 0D 01, "ř" as
        // 59 01, "í" as ED). Version 16 files hold either UTF-16LE (two
        // bytes a character) or the same one-byte text.
        let text = if v >= 17 || nbytes != nc.saturating_mul(2) {
            match decode_mixed_width(text, &wide) {
                Some(s) => s,
                // Files saved by TraceDraw before 0.11.1 held the letters
                // Windows-1252 lacks as UTF-8, with no letter marked
                // (#368): such bytes, UTF-8 with exactly as many letters as
                // records, are read so (before the UTF-16 guess: Cyrillic
                // in UTF-8 is two bytes a letter too).
                None if !wide.iter().any(|w| *w)
                    && !text.is_ascii()
                    && std::str::from_utf8(text).is_ok_and(|t| t.chars().count() == nc) =>
                {
                    String::from_utf8_lossy(text).into_owned()
                }
                None if nbytes == nc * 2 => decode_utf16le(text),
                None => {
                    warn(format!(
                        "text of {nc} characters in {nbytes} bytes; read one byte per character"
                    ));
                    decode_cp1252(text)
                }
            }
        } else {
            decode_utf16le(text)
        };
        // Group consecutive characters sharing a style record. Each
        // record is a letter's, a UTF-16 unit: a letter beyond U+FFFF (an
        // emoji) has two, and the letters after it name the records after
        // its second.
        let mut runs: Vec<TextRun> = Vec::new();
        let mut i = 0usize;
        for ch in text.chars() {
            let idx = overrides.get(i).copied().unwrap_or(usize::MAX);
            let kern = kerns.get(i).copied().unwrap_or(0.0);
            i += ch.len_utf16();
            let mut style = match records.get(idx) {
                Some(s) => s.over(&default),
                None => default.clone(),
            };
            if kern != 0.0 {
                style.range_kern = Some(kern);
            }
            // Letters of a run in an East Asian language take the size
            // of the style's East Asian font, also the Latin letters and
            // digits among them: a version 22 file's Chinese captions hold
            // 148.8 pt in the Latin font and 37.1 pt in the East Asian
            // one, and the file's preview shows "3MM" and "UV" at 37.1 pt
            // beside the Chinese letters, while its all-English caption
            // takes its Latin size (#4740).
            if east_asian.get(idx).copied().unwrap_or(false) {
                if let Some(pt) = style.asian.as_ref().and_then(|a| a.size_pt) {
                    style.size_pt = Some(pt);
                }
            }
            if turned {
                if let Some(c) = style.char_shift.as_mut() {
                    c.angle_deg = half_turned(c.angle_deg);
                }
            }
            match runs.last_mut() {
                Some(last) if last.style == style => last.text.push(ch),
                _ => runs.push(TextRun {
                    text: ch.to_string(),
                    style,
                    raw: None,
                }),
            }
        }
        if runs.is_empty() {
            runs.push(TextRun {
                text: String::new(),
                style: default.clone(),
                raw: None,
            });
        }
        out.paragraphs.push(TextParagraph {
            style_id,
            base: default,
            runs,
        });
    }
    if graphics > 0 {
        warn(format!(
            "{graphics} graphic(s) placed in the text not drawn; their letters kept"
        ));
    }
    Some(out)
}

/// A version 16+ character record's range kerning, as a fraction of the
/// width of the space character: a signed number of 17 bits, its low 16
/// in the record's first word and its sign in bit 0 of its third byte
/// (whose other bits number the letter's style record), with bit 0 of the
/// word the wide-letter flag. 640 is the whole space: a version 27 file's
/// lines kerned by -20 % and +30 % hold -128 and 192 (#5578; the widths
/// of the lines in the reporter's screenshot agree with the width of the
/// space, not the em).
pub(crate) fn range_kern(word: u16, third: u8) -> f64 {
    let raw = (u32::from(word) & 0xfffe) | (u32::from(third & 1) << 16);
    let signed = if raw & 0x1_0000 != 0 {
        raw as i64 - 0x2_0000
    } else {
        raw as i64
    };
    signed as f64 / 640.0
}

/// The 17 bits of a range kerning of `share` of the space (see
/// [`range_kern`]), bit 0 clear: what a character record holds.
pub(crate) fn range_kern_raw(share: f64) -> u32 {
    if !share.is_finite() {
        return 0;
    }
    let n = (share * 640.0 / 2.0).round().clamp(-32768.0, 32767.0) as i32 * 2;
    (n as u32) & 0x1_fffe
}

/// How many line breaks a text's spans start with.
pub(crate) fn leading_breaks(spans: &[tracedraw_core::TextSpan]) -> usize {
    spans
        .iter()
        .flat_map(|s| s.text.chars())
        .take_while(|c| *c == '\n')
        .count()
}

/// Drop the first `n` characters of a text's spans, and the spans left
/// empty.
pub(crate) fn drop_leading_chars(spans: &mut Vec<tracedraw_core::TextSpan>, mut n: usize) {
    for s in spans.iter_mut() {
        if n == 0 {
            break;
        }
        let len = s.text.chars().count();
        let k = n.min(len);
        s.text = s.text.chars().skip(k).collect();
        n -= k;
    }
    spans.retain(|s| !s.text.is_empty());
}

/// A paragraph's carriage returns (not part of a CR LF pair) as line
/// separators (U+2028), the line break inside a paragraph: in version
/// 16+ paragraph text each paragraph is a record of its own, so a
/// carriage return inside one breaks the line only (#4162).
pub(crate) fn soft_line_breaks(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\r' && it.peek() != Some(&'\n') {
            out.push('\u{2028}');
        } else {
            out.push(c);
        }
    }
    out
}

/// Text with its paragraph ends as `\n`: files end lines with a carriage
/// return (`\r`, version 21 artistic text), a CR LF pair, a paragraph
/// separator or a vertical tab. A line separator (U+2028) stays: it is
/// the line break inside a paragraph (Shift+Enter), which TraceDraw
/// writes as it is, so a saved break came back as a new paragraph, with
/// the first-line indent, the space before and a bullet of its own.
pub(crate) fn line_breaks(text: &str) -> String {
    if !text.contains(['\r', '\u{2029}', '\u{0B}']) {
        return text.to_string();
    }
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{2029}', '\u{0B}'], "\n")
}

/// Minimal JSON value for the version 16+ style strings.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            Json::Str(s) => s.trim().parse().ok(),
            Json::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
}

/// Lenient recursive-descent JSON parser (depth and size bounded). An
/// object's style string is asked for each of its sections in turn (the
/// mitre limit, the winding, the transparency...), and many objects share
/// one, so the strings parsed last are kept, each parsed once (#3200: a
/// drawing of 50 000 objects opened half a second slower than in 0.42,
/// most of it parsing the same strings again).
fn parse_json(s: &str) -> Option<std::rc::Rc<Json>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    /// Strings kept; past it the cache starts again.
    const KEEP: usize = 4096;
    /// Longer strings (a whole text's styles) are parsed each time.
    const LONGEST: usize = 64 * 1024;
    thread_local! {
        static PARSED: RefCell<HashMap<String, Option<Rc<Json>>>> = RefCell::new(HashMap::new());
    }
    let parse = || {
        let chars: Vec<char> = s.chars().collect();
        let mut pos = 0usize;
        json_value(&chars, &mut pos, 0).map(Rc::new)
    };
    if s.len() > LONGEST {
        return parse();
    }
    if let Some(hit) = PARSED.with(|p| p.borrow().get(s).cloned()) {
        return hit;
    }
    let v = parse();
    PARSED.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() >= KEEP {
            p.clear();
        }
        p.insert(s.to_string(), v.clone());
    });
    v
}

fn json_ws(c: &[char], pos: &mut usize) {
    while *pos < c.len() && c[*pos].is_whitespace() {
        *pos += 1;
    }
}

fn json_value(c: &[char], pos: &mut usize, depth: usize) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    json_ws(c, pos);
    match *c.get(*pos)? {
        '{' => {
            *pos += 1;
            let mut items = Vec::new();
            loop {
                json_ws(c, pos);
                match c.get(*pos)? {
                    '}' => {
                        *pos += 1;
                        break;
                    }
                    ',' => {
                        *pos += 1;
                    }
                    _ => {
                        let key = match json_value(c, pos, depth + 1)? {
                            Json::Str(k) => k,
                            Json::Num(n) => n.to_string(),
                            _ => return None,
                        };
                        json_ws(c, pos);
                        if *c.get(*pos)? != ':' {
                            return None;
                        }
                        *pos += 1;
                        let v = json_value(c, pos, depth + 1)?;
                        if items.len() < 1024 {
                            items.push((key, v));
                        }
                    }
                }
            }
            Some(Json::Obj(items))
        }
        '[' => {
            *pos += 1;
            let mut items = Vec::new();
            loop {
                json_ws(c, pos);
                match c.get(*pos)? {
                    ']' => {
                        *pos += 1;
                        break;
                    }
                    ',' => {
                        *pos += 1;
                    }
                    _ => {
                        let v = json_value(c, pos, depth + 1)?;
                        if items.len() < 1024 {
                            items.push(v);
                        }
                    }
                }
            }
            Some(Json::Arr(items))
        }
        '"' | '\'' => {
            let quote = c[*pos];
            *pos += 1;
            let mut s = String::new();
            loop {
                let ch = *c.get(*pos)?;
                *pos += 1;
                match ch {
                    '\\' => {
                        let e = *c.get(*pos)?;
                        *pos += 1;
                        match e {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            'u' => {
                                let hex: String = c.get(*pos..*pos + 4)?.iter().collect();
                                *pos += 4;
                                let n = u32::from_str_radix(&hex, 16).ok()?;
                                s.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                            }
                            other => s.push(other),
                        }
                    }
                    q if q == quote => break,
                    other => s.push(other),
                }
            }
            Some(Json::Str(s))
        }
        't' | 'f' | 'n' => {
            let rest: String = c[*pos..].iter().take(5).collect();
            if rest.starts_with("true") {
                *pos += 4;
                Some(Json::Bool(true))
            } else if rest.starts_with("false") {
                *pos += 5;
                Some(Json::Bool(false))
            } else if rest.starts_with("null") {
                *pos += 4;
                Some(Json::Null)
            } else {
                None
            }
        }
        _ => {
            let start = *pos;
            while *pos < c.len()
                && (c[*pos].is_ascii_digit() || matches!(c[*pos], '-' | '+' | '.' | 'e' | 'E'))
            {
                *pos += 1;
            }
            if start == *pos {
                return None;
            }
            let s: String = c[start..*pos].iter().collect();
            s.parse().ok().map(Json::Num)
        }
    }
}

/// The underline or strikeout style a style string's number names (#5579:
/// 1 single thin, 2 single thin on the words only, 5 double thin, 6
/// double thin on the words only; 3 and 4, single thick and its words
/// only, assumed from the order). Another number other than 0 is a
/// single thin line.
pub(crate) fn line_style(n: f64) -> tracedraw_core::LineStyle {
    use tracedraw_core::LineStyle as L;
    match n as i64 {
        0 => L::None,
        2 => L::SingleThinWord,
        3 => L::SingleThick,
        4 => L::SingleThickWord,
        5 => L::DoubleThin,
        6 => L::DoubleThinWord,
        _ if n.is_finite() && n > 0.0 => L::SingleThin,
        _ => L::None,
    }
}

/// The style string's number for a line style ([`line_style`] read back).
pub(crate) fn line_style_code(style: tracedraw_core::LineStyle) -> u8 {
    use tracedraw_core::LineStyle as L;
    match style {
        L::None => 0,
        L::SingleThin => 1,
        L::SingleThinWord => 2,
        L::SingleThick => 3,
        L::SingleThickWord => 4,
        L::DoubleThin => 5,
        L::DoubleThinWord => 6,
    }
}

/// Font size as stored in a style string: values above 1000 are taken as
/// coordinate units, smaller ones as points (assumed).
fn style_size_pt(n: f64) -> Option<f64> {
    if !n.is_finite() || n <= 0.0 {
        return None;
    }
    Some(if n > 1000.0 { n * PT_PER_UNIT } else { n })
}

/// The OpenType features of capitals a version 16+ style string's
/// character section names by their tags, "1" on and "0" off (a version
/// 27 file sets small capitals with `smcp`, small capitals from capitals
/// with `c2sc` and titling capitals with `titl`, #5578; the others are
/// assumed to follow the same pattern).
pub(crate) const CAPS_FEATURES: [&str; 6] = ["smcp", "c2sc", "pcap", "c2pc", "unic", "titl"];

/// Apply one (key, value) pair of a style string to `s`, matching keys
/// loosely so both the JSON and the `key:value;` spellings work.
fn apply_style_key(s: &mut RunStyle, key: &str, value: &Json) {
    let k = key.to_ascii_lowercase();
    // Version 16+ style strings write numbers as strings ("1024").
    let number = match value {
        Json::Str(t) => t.trim().parse::<f64>().ok().map(Json::Num),
        _ => None,
    };
    let value = number.as_ref().unwrap_or(value);
    if k == "underline" || k == "strikeout" || k == "strikethrough" {
        if let Some(n) = value.num() {
            let style = line_style(n);
            if k == "underline" {
                s.underline = Some(style);
            } else {
                s.strikethrough = Some(style);
            }
        }
        return;
    }
    if k == "effect" {
        if let Some(n) = value.num() {
            s.caps = Some(match n as i64 {
                1 => 1,
                2 => 2,
                _ => 0,
            });
        }
        return;
    }
    if let Some(tag) = CAPS_FEATURES.iter().find(|t| **t == k) {
        let list = s.caps_features.get_or_insert_with(Vec::new);
        if value.num().is_some_and(|n| n != 0.0) && !list.contains(tag) {
            list.push(tag);
        }
        return;
    }
    if k == "script" {
        if let Some(n) = value.num() {
            s.position = Some(match n as i64 {
                1 => tracedraw_core::TextPosition::Superscript,
                2 => tracedraw_core::TextPosition::Subscript,
                _ => tracedraw_core::TextPosition::Normal,
            });
        }
        return;
    }
    if k.contains("overline") {
        return;
    }
    if k.contains("weight") {
        // The style code of the style tables: a power of two whose
        // exponent counts weights in steps (64 = 400, 1024 = 600,
        // 4096 = 700; an odd exponent is the italic of the weight below,
        // as the embedded faces of a version 19 file confirm for 64,
        // 1024 and 4096). Other numbers are CSS weights.
        if let Some(n) = value.num() {
            let code = n as u64;
            if n >= 1.0 && n.fract() == 0.0 && code.is_power_of_two() && code < 1 << 18 {
                let f = StyleFlags(code as u32);
                s.bold = Some(f.bold());
                s.weight = f.weight();
                if f.italic() {
                    s.italic = Some(true);
                }
            } else if (100.0..=1000.0).contains(&n) {
                s.bold = Some(n >= 600.0);
                s.weight = Some((n / 100.0).round() as u16 * 100);
            }
            return;
        }
    }
    if k.contains("size") {
        if let Some(pt) = value.num().and_then(style_size_pt) {
            s.size_pt = Some(pt);
        }
    } else if k.contains("weight") || k.contains("bold") {
        match value {
            Json::Str(w) => {
                let w = w.to_ascii_lowercase();
                s.bold = Some(w.contains("bold") || w.contains("heavy") || w.contains("black"));
            }
            other => {
                if let Some(n) = other.num() {
                    s.bold = Some(n >= 600.0 || (n > 0.0 && n <= 1.0));
                    s.weight = (100.0..=1000.0)
                        .contains(&n)
                        .then(|| (n / 100.0).round() as u16 * 100);
                }
            }
        }
    } else if k.contains("italic") || k == "style" || k.contains("font-style") {
        match value {
            Json::Str(w) => {
                let w = w.to_ascii_lowercase();
                if w.contains("italic") || w.contains("oblique") {
                    s.italic = Some(true);
                } else if k.contains("italic") {
                    s.italic = Some(false);
                }
            }
            other => {
                if let Some(n) = other.num() {
                    if k.contains("italic") {
                        s.italic = Some(n != 0.0);
                    } else if n >= 0.0 && n <= u32::MAX as f64 {
                        s.flags = Some(StyleFlags(n as u32));
                    }
                }
            }
        }
    } else if k.contains("fill") {
        if let Some(n) = value.num() {
            if n >= 0.0 && n <= u32::MAX as f64 {
                s.fill_id = Some(n as u32);
            }
        }
    } else if k.contains("outl") || k == "line" {
        if let Some(n) = value.num() {
            if n >= 0.0 && n <= u32::MAX as f64 {
                s.outl_id = Some(n as u32);
            }
        }
    } else if k.contains("justif") || k.contains("align") {
        match value {
            // A word ("center"); numbers written as strings ("2") are codes.
            Json::Str(a) if a.trim().parse::<f64>().is_err() => {
                let a = a.to_ascii_lowercase();
                s.align = Some(if a.contains("cent") {
                    2
                } else if a.contains("right") {
                    3
                } else if a.contains("just") || a.contains("full") {
                    4
                } else {
                    1
                });
            }
            other => {
                // The style table's numbering: 2 centres the lines on one
                // another (seen in version 19 and 21 files); 3 right and
                // 4, 5 justify are assumed; 0 and 1 read as left.
                if let Some(n) = other.num() {
                    if (0.0..=5.0).contains(&n) {
                        s.align = Some(match n as u32 {
                            0 => 1,
                            k => k,
                        });
                    }
                }
            }
        }
    } else if k.contains("axes") {
        // `font_axes`: the axes of a variable font, not a font's name
        // (#1238: read as the name, every such text lost its font and
        // the missing fonts box listed the axes instead); the values set
        // on the text (#6364).
        if let Json::Str(t) = value {
            s.font_axes = Some(font_axes(t));
        }
    } else if k.contains("font") || k.contains("family") || k.contains("face") {
        match value {
            Json::Num(n) if *n >= 0.0 && *n <= u16::MAX as f64 => s.font_id = Some(*n as u16),
            Json::Str(name) if !name.trim().is_empty() => {
                if let Ok(n) = name.trim().parse::<u16>() {
                    s.font_id = Some(n);
                } else {
                    s.family = Some(name.trim().to_string());
                }
            }
            _ => {}
        }
    }
}

/// The axes of `font_axes` (#6364): each entry is
/// `<10>TAG<29>TAG flag value min max default `, the tag a big-endian
/// number of its four letters (2003072104 is `wdth`), as the files of
/// version 24 hold them (a width of 87.5 between 75 and 100, default
/// 100). Axes at their default are left out; entries that do not read
/// are skipped.
pub(crate) fn font_axes(t: &str) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for entry in t.split("<10>").skip(1) {
        let Some((_, rest)) = entry.split_once("<29>") else {
            continue;
        };
        let mut words = rest.split_whitespace();
        let Some(tag) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
            continue;
        };
        let tag = tag.to_be_bytes();
        if !tag.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
            continue;
        }
        let tag = String::from_utf8_lossy(&tag).trim_end().to_string();
        let nums: Vec<f64> = words.map_while(|w| w.parse::<f64>().ok()).collect();
        let Some(&value) = nums.get(1).filter(|v| v.is_finite()) else {
            continue;
        };
        if tag.is_empty() || nums.get(4).is_some_and(|d| (d - value).abs() < 1e-9) {
            continue;
        }
        if out.len() < 16 && !out.iter().any(|(t, _)| *t == tag) {
            out.push((tag, value));
        }
    }
    out
}

fn apply_style_object(s: &mut RunStyle, obj: &Json, depth: usize) {
    if depth > 8 {
        return;
    }
    if let Json::Obj(items) = obj {
        for (k, v) in items {
            match (k.as_str(), v) {
                // An inline fill: the run's colour. Its own keys (type,
                // overprint, screens) are not run settings.
                ("fill", Json::Obj(_)) => {
                    if let Some(c) = inline_fill_color(v) {
                        s.fill_color = Some(c);
                    }
                }
                // The characters' own outline (#4055); the frame is not
                // read. The Latin font settings apply to the text, the
                // East Asian ones to its East Asian letters, the
                // right-to-left ones to its Arabic, Persian or Hebrew
                // letters (#2886).
                ("outline", Json::Obj(_)) => {
                    if let Some(o) = inline_outline(v) {
                        s.outline = Some(o);
                    }
                }
                ("frame", Json::Obj(_)) => {}
                ("farEast" | "RTL", Json::Obj(_)) => {
                    let mut f = RunStyle::default();
                    apply_style_object(&mut f, v, depth + 1);
                    if f.font_id.is_some() || f.family.is_some() || f.size_pt.is_some() {
                        let font = Some(ScriptFont::of(&f));
                        if k == "RTL" {
                            s.rtl = font;
                        } else {
                            s.asian = font;
                        }
                    }
                }
                ("paragraph", Json::Obj(p)) => apply_paragraph_object(s, p),
                ("character", Json::Obj(c)) => {
                    apply_style_object(s, v, depth + 1);
                    // A letter's own angle (millionths of a degree) and
                    // shifts (hundredths of the font size), as version 7
                    // to 15 records keep them: a version 20 file's
                    // captions, every letter turned and moved onto an
                    // arc under its icon (#4379). Read straight before.
                    let member = |name: &str| {
                        c.iter().find(|(k, _)| k == name).and_then(|(_, v)| match v {
                            Json::Str(t) => t.trim().parse::<f64>().ok(),
                            Json::Num(n) => Some(*n),
                            _ => None,
                        })
                    };
                    let whole = |x: Option<f64>| {
                        x.filter(|n| n.is_finite() && n.abs() < 2.0e9)
                            .map(|n| n.round() as i32)
                    };
                    let (angle, dx, dy) = (
                        whole(member("angle")),
                        whole(member("h_shift")),
                        whole(member("v_shift")),
                    );
                    if angle.is_some() || dx.is_some() || dy.is_some() {
                        s.char_shift = char_shift(angle, dx, dy);
                    }
                }
                (_, Json::Obj(_)) => apply_style_object(s, v, depth + 1),
                _ => apply_style_key(s, k, v),
            }
        }
    }
}

/// The `paragraph` section of a version 16+ style string: line spacing as
/// a millionth of the line height (1000000 = 100 %, assumed from a version
/// 21 file holding the default), the space before and after the paragraph
/// in the same unit and the unit itself (`spacingMethod`), alignment; the
/// underline, overline and
/// strikeout geometry keys are left out (their names would read as
/// outline references).
fn apply_paragraph_object(s: &mut RunStyle, items: &[(String, Json)]) {
    // The leader character of the paragraph's stops (`tabLeaderChar`).
    let mut leader: Option<char> = None;
    apply_paragraph_members(s, items, &mut leader);
    if let (Some(c), Some(tabs)) = (leader, s.tabs.as_mut()) {
        for t in tabs.iter_mut().filter(|t| t.leader.is_some()) {
            t.leader = Some(c);
        }
    }
}

/// The character of a `tabLeaderChar` member: its code as four
/// little-endian bytes in hex ("2e000000" is a dot); `None` for anything
/// else or a blank.
pub(crate) fn leader_char_of(t: &str) -> Option<char> {
    let t = t.trim();
    if t.len() != 8 {
        return None;
    }
    let n = u32::from_str_radix(t, 16).ok()?.swap_bytes();
    char::from_u32(n).filter(|c| !c.is_whitespace() && !c.is_control())
}

/// The members of [`apply_paragraph_object`], the leader character kept
/// in `leader`.
fn apply_paragraph_members(
    s: &mut RunStyle,
    items: &[(String, Json)],
    leader: &mut Option<char>,
) {
    for (k, v) in items {
        let lk = k.to_ascii_lowercase();
        if matches!(v, Json::Obj(_) | Json::Arr(_)) {
            continue;
        }
        if lk == "tabs" {
            if let Json::Str(t) = v {
                if let Some(tabs) = parse_tabs_member(t) {
                    s.tabs = Some(tabs);
                }
            }
            continue;
        }
        if lk == "tableaderchar" {
            if let Json::Str(t) = v {
                if let Some(c) = leader_char_of(t) {
                    *leader = Some(c);
                }
            }
            continue;
        }
        if lk.starts_with("tableader") {
            continue;
        }
        if lk == "autohyphenate" {
            if let Some(n) = v.num() {
                s.hyphenate = Some(n != 0.0);
            }
            continue;
        }
        if lk == "beforeparaspacing" || lk == "afterparaspacing" {
            if let Some(n) = v.num() {
                let f = n / 1_000_000.0;
                if f.is_finite() && (0.0..100.0).contains(&f) {
                    if lk.starts_with("before") {
                        s.para_before = Some(f);
                    } else {
                        s.para_after = Some(f);
                    }
                }
            }
            continue;
        }
        if lk == "spacingmethod" {
            if let Some(n) = v.num() {
                if (0.0..=16.0).contains(&n) {
                    s.spacing_method = Some(n as u32);
                }
            }
            continue;
        }
        if lk == "interlinespacing" {
            if let Some(n) = v.num() {
                let f = n / 1_000_000.0;
                if f.is_finite() && f > 0.0 && f < 100.0 {
                    s.line_spacing = Some(f);
                }
            }
            continue;
        }
        // Character and word spacing, millionths of the space's width
        // (#6938: they were skipped, and a file's spacing came back as
        // the defaults).
        if lk == "intercharspacing" || lk == "interwordspacing" {
            if let Some(n) = v.num() {
                let f = n / 1_000_000.0;
                if lk == "intercharspacing" && f.is_finite() && f.abs() <= 20.0 {
                    s.char_spacing = Some(f);
                } else if lk == "interwordspacing" && f.is_finite() && (0.0..=20.0).contains(&f) {
                    s.word_spacing = Some(f);
                }
            }
            continue;
        }
        if lk.contains("underline")
            || lk.contains("overline")
            || lk.contains("strikeout")
            || lk.starts_with("thin")
            || lk.starts_with("thick")
            || lk.starts_with("dbl")
            || lk.starts_with("inter")
            || lk.contains("spacing")
        {
            continue;
        }
        apply_style_key(s, k, v);
    }
}

/// The mitre limit (degrees) in an object's version 16+ style string:
/// `outline.miterLimit` (a file of version 27 holds "28.955024..." for an
/// outline its program shows with a limit of 29 degrees, #384).
pub(crate) fn object_miter_limit(style: &str) -> Option<f64> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(outline) = &items.iter().find(|(k, _)| k == "outline")?.1 else {
        return None;
    };
    outline
        .iter()
        .find(|(k, _)| k == "miterLimit")
        .and_then(|(_, v)| v.num())
        .filter(|a| a.is_finite() && *a > 0.0)
        .map(|a| {
            a.clamp(
                *tracedraw_core::Stroke::MITER_LIMIT_RANGE.start(),
                *tracedraw_core::Stroke::MITER_LIMIT_RANGE.end(),
            )
        })
}

/// The place of an object's outline in its version 16+ style string:
/// `outline.justification`, 0 centred on the path, 1 inside, 2 outside
/// (#5502: three squares of a version 27 file, each with its setting
/// named in its text; the outline record has no field for it). `None`
/// when the string names none.
pub(crate) fn object_outline_position(style: &str) -> Option<tracedraw_core::OutlinePosition> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(outline) = &items.iter().find(|(k, _)| k == "outline")?.1 else {
        return None;
    };
    let code = outline.iter().find(|(k, _)| k == "justification")?.1.num()?;
    Some(outline_position(Some(code)))
}

/// The vertical place of a paragraph text frame's lines in a version 16+
/// style string: `frame.v_justify`, 0 top, 1 centre, 2 bottom and 3 the
/// lines spread over the frame's height (#5423: table cells of a version 27
/// file, each with its setting named in its text). `None` when the string
/// does not give it.
pub(crate) fn frame_v_justify(style: &str) -> Option<u32> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(frame) = &items.iter().find(|(k, _)| k == "frame")?.1 else {
        return None;
    };
    frame
        .iter()
        .find(|(k, _)| k == "v_justify")
        .and_then(|(_, v)| v.num())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as u32)
}

/// Whether an object's version 16+ style string fills it with the
/// nonzero rule: `fill.winding` "1" (#1919: a version 27 file whose traced
/// lettering is made of overlapping parts, drawn filled where they overlap
/// in the program that wrote it and in the page preview it carries) or
/// "0" (even-odd). `None` without it.
pub(crate) fn object_fill_winding(style: &str) -> Option<bool> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(fill) = &items.iter().find(|(k, _)| k == "fill")?.1 else {
        return None;
    };
    let w = fill.iter().find(|(k, _)| k == "winding")?.1.num()?;
    if w == 1.0 {
        Some(true)
    } else if w == 0.0 {
        Some(false)
    } else {
        None
    }
}

/// The transparency of each colour of a version 16+ fountain fill, from
/// the object's style string (#3866): `fill.primaryAlpha` for the first
/// colour, `fill.secondaryAlpha` for the last (0 clear, 255 opaque; 255
/// when missing), and the third field of each `intermediateColors` entry
/// (`position:colour:alpha:...`, position in percent). As (position 0 to
/// 1 from the first colour, opacity) pairs in order of position; `None`
/// when the fill is not a fountain or every colour is opaque.
pub(crate) fn object_fill_stop_opacity(style: &str) -> Option<Vec<(f64, f32)>> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(fill) = &items.iter().find(|(k, _)| k == "fill")?.1 else {
        return None;
    };
    let get = |key: &str| fill.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    if get("type").and_then(Json::num) != Some(2.0) {
        return None;
    }
    let alpha = |key: &str| get(key).and_then(Json::num).unwrap_or(255.0);
    let mut stops = vec![(0.0, alpha("primaryAlpha")), (1.0, alpha("secondaryAlpha"))];
    if let Some(Json::Arr(list)) = get("intermediateColors") {
        for entry in list {
            let Json::Str(s) = entry else { continue };
            let parts: Vec<&str> = s.split(':').collect();
            let (Some(pos), Some(a)) = (
                parts.first().and_then(|p| p.trim().parse::<f64>().ok()),
                parts.get(2).and_then(|p| p.trim().parse::<f64>().ok()),
            ) else {
                continue;
            };
            stops.push(((pos / 100.0).clamp(0.0, 1.0), a));
        }
    }
    if stops.iter().all(|(_, a)| *a >= 255.0) {
        return None;
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(
        stops
            .into_iter()
            .map(|(p, a)| (p, (a / 255.0).clamp(0.0, 1.0) as f32))
            .collect(),
    )
}

/// The opacity an object's version 16+ style string gives it: its
/// `transparency` section's `uniformTransparency` is the share of the
/// object that lets the background through (0.3 draws it at 70 %: the
/// colours of a version 19 file's preview match that). Without it, the
/// mean of `startTransparency` and `endTransparency` (a graded
/// transparency drawn uniform, assumed). `None` for an empty section.
pub(crate) fn object_opacity(style: &str) -> Option<f64> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(tr) = &items.iter().find(|(k, _)| k == "transparency")?.1 else {
        return None;
    };
    let get = |key: &str| {
        tr.iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.num())
            .filter(|n| n.is_finite())
    };
    let amount = match get("uniformTransparency") {
        Some(u) => u,
        None => (get("startTransparency")? + get("endTransparency")?) / 2.0,
    };
    Some((1.0 - amount).clamp(0.0, 1.0))
}

/// Whether an object's version 16+ style string gives its `transparency`
/// section a `fill` of `type` 1 (uniform, as in fill sections): a version
/// 24 file keeps the amount of such a transparency in argument 8000, not in
/// the style string (#1706).
pub(crate) fn object_transparency_is_uniform_fill(style: &str) -> bool {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t);
    let Some(Json::Obj(items)) = json.as_deref() else {
        return false;
    };
    let Some((_, Json::Obj(tr))) = items.iter().find(|(k, _)| k == "transparency") else {
        return false;
    };
    let Some((_, Json::Obj(fill))) = tr.iter().find(|(k, _)| k == "fill") else {
        return false;
    };
    fill.iter()
        .find(|(k, _)| k == "type")
        .and_then(|(_, v)| v.num())
        .is_some_and(|n| n == 1.0)
}

/// The `type` of the `fill` of an object's version 16+ style string
/// `transparency` section: 1 uniform, 2 fountain, others patterns and
/// textures, as in fill sections (#2960). 0 in an object without the
/// transparency argument is a transparency taken off, whose amounts are
/// leftovers (#1238).
pub(crate) fn object_transparency_fill_type(style: &str) -> Option<i64> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let (_, Json::Obj(tr)) = items.iter().find(|(k, _)| k == "transparency")? else {
        return None;
    };
    let (_, Json::Obj(fill)) = tr.iter().find(|(k, _)| k == "fill")? else {
        return None;
    };
    let n = fill.iter().find(|(k, _)| k == "type")?.1.num()?;
    n.is_finite().then_some(n as i64)
}

/// Whether an object's version 16+ style string holds an empty
/// `transparency` section (`{}`): no transparency, whatever argument 8000
/// holds (#1706, #2960).
pub(crate) fn object_transparency_is_empty(style: &str) -> bool {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t);
    let Some(Json::Obj(items)) = json.as_deref() else {
        return false;
    };
    matches!(
        items.iter().find(|(k, _)| k == "transparency"),
        Some((_, Json::Obj(tr))) if tr.is_empty()
    )
}

/// The merge mode code of an object's version 16+ style string
/// transparency (`transparency` > `mode`), when it is not 0. The codes
/// are the merge modes of the scripting interface (#1238: 7 Add, 8
/// Subtract, 9 Multiply and 29 Overlay in a version 27 drawing, told by
/// its reference picture); `parse::style_merge_mode` maps them.
pub(crate) fn object_transparency_merge_code(style: &str) -> Option<i64> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t);
    let Some(Json::Obj(items)) = json.as_deref() else {
        return None;
    };
    let (_, Json::Obj(tr)) = items.iter().find(|(k, _)| k == "transparency")? else {
        return None;
    };
    let n = tr.iter().find(|(k, _)| k == "mode")?.1.num()?;
    (n.is_finite() && n != 0.0).then_some(n as i64)
}

/// A graded transparency from an object's version 16+ style string: its
/// `transparency` section with a fountain `fill` (`type` 2) becomes a
/// mask whose lightness is the opacity, with the target it applies to
/// (`appliesTo`: 0 fill, 1 outline, 2 both). The mask's colours are the
/// fill's `primaryColor` (first) and `secondaryColor` (last) greys:
/// `GRAY255,USER,<0..255>,...`, 255 opaque (version 18 and 20 tutorial
/// files: the start and end amounts read 0 and 1 whichever grey comes
/// first, so the greys tell the direction). `fountainType` 1 to 4 is
/// linear, radial, conical and square as in fill records; `angle` is in
/// degrees, the centre offsets in percent of the object and a `xScale` or
/// `yScale` under 1 a padded edge, as the doubles of version 16+ fill
/// records; a radial run instead reaches `xScale` and `yScale` times half
/// the object's width and height from its centre. `None` for other
/// transparencies.
pub(crate) fn object_transparency_mask(style: &str) -> Option<(tracedraw_core::Fill, u8)> {
    use tracedraw_core::{Color, Fill, Fountain, FountainKind, Stop};
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let field = |obj: &[(String, Json)], key: &str| -> Option<Json> {
        obj.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };
    let Json::Obj(tr) = field(items, "transparency")? else {
        return None;
    };
    let Json::Obj(fill) = field(&tr, "fill")? else {
        return None;
    };
    let num = |obj: &[(String, Json)], key: &str| {
        field(obj, key)
            .and_then(|v| v.num())
            .filter(|n| n.is_finite())
    };
    if num(&fill, "type")? as i64 != 2 {
        return None;
    }
    let grey = |key: &str| -> Option<f32> {
        let Json::Str(s) = field(&fill, key)? else {
            return None;
        };
        let mut parts = s.split(',');
        if parts.next()?.starts_with("GRAY") {
            let v: f32 = parts.nth(1)?.trim().parse().ok()?;
            return Some((v / 255.0).clamp(0.0, 1.0));
        }
        // A node given in another model (RGB, CMYK) counts by its
        // lightness, as the record's fountain does (#3095: only greys
        // were read, and such a transparency opened solid).
        let [r, g, b] = parse_color_spec(&s)?.to_rgb_f32_builtin();
        Some((r * 0.2126 + g * 0.7152 + b * 0.0722).clamp(0.0, 1.0))
    };
    let (mut first, mut last) = (grey("primaryColor")?, grey("secondaryColor")?);
    // The section's start and end amounts run the nodes' transparency
    // from the one to the other: 0 and 1 in every file seen, whichever
    // grey comes first. A run from 1 down to 0 is taken as the reversed
    // transparency (#2736: Reverse Fill on a radial transparency drew as
    // the plain one; manual node edits swap the greys instead). Assumed:
    // no file with a reversed transparency has been seen.
    let amount = |key: &str| num(&tr, key).filter(|v| (0.0..=1.0).contains(v));
    if let (Some(s), Some(e)) = (amount("startTransparency"), amount("endTransparency")) {
        if e < s {
            let run = |g: f32| {
                let t = f64::from(1.0 - g);
                (1.0 - (s + (e - s) * t)).clamp(0.0, 1.0) as f32
            };
            first = run(first);
            last = run(last);
        }
    }
    let kind = match num(&fill, "fountainType").unwrap_or(1.0) as i64 {
        2 => FountainKind::Radial,
        3 => FountainKind::Conical,
        4 => FountainKind::Square,
        _ => FountainKind::Linear,
    };
    let pct = |key: &str| (num(&fill, key).unwrap_or(0.0) / 100.0).clamp(-1.0, 1.0);
    let extent = num(&fill, "xScale")
        .unwrap_or(1.0)
        .min(num(&fill, "yScale").unwrap_or(1.0));
    let edge_pad = if extent > 0.0 && extent < 1.0 {
        ((1.0 - extent) / 2.0).clamp(0.0, 0.49)
    } else {
        0.0
    };
    let mut fountain = Fountain {
        kind,
        stops: vec![
            Stop::new(0.0, Color::Gray { v: first }),
            Stop::new(1.0, Color::Gray { v: last }),
        ],
        angle: num(&fill, "angle").unwrap_or(0.0).rem_euclid(360.0),
        offset: tracedraw_core::geometry::Point::new(pct("xCenterOffset"), pct("yCenterOffset")),
        edge_pad,
        ..Default::default()
    };
    // A radial run whose scales are 1 ends at the object's edge, half
    // its width from the centre (#2735: circles whose transparency is
    // solid at the rim in the reporter's screenshots; read as an edge pad
    // the run reached the box's corners, half the diagonal, and the rim
    // stayed part way). The run is placed by nodes in half sizes, the
    // scales the radius across and down.
    if kind == FountainKind::Radial {
        let sx = num(&fill, "xScale").unwrap_or(1.0).abs();
        let sy = num(&fill, "yScale").unwrap_or(sx).abs();
        if (1e-3..=1e3).contains(&sx) && (1e-3..=1e3).contains(&sy) {
            let c = fountain.offset;
            fountain.edge_pad = 0.0;
            fountain.handles = Some(tracedraw_core::style::FountainHandles {
                start: c,
                end: tracedraw_core::geometry::Point::new(c.x + sx, c.y),
                skew: tracedraw_core::geometry::Point::new(c.x, c.y + sy),
            });
        }
    }
    crate::mirror_centred_stops(&mut fountain);
    let target = num(&tr, "appliesTo").unwrap_or(2.0).clamp(0.0, 2.0) as u8;
    Some((Fill::Fountain(fountain), target))
}

/// The columns of a paragraph frame from its version 16+ settings (the
/// style string of its `txsm` frame record, or the object's): their
/// number and the gap between the first two, in file units, when there
/// are several. `columns` lists each column's width and the gap after it
/// (`"197607,0"`: one column, in files of versions 19 to 27; several
/// columns assumed listed alike, as TraceDraw writes them).
pub(crate) fn frame_columns(style: &str) -> Option<(u32, f64)> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(frame) = &items.iter().find(|(k, _)| k == "frame")?.1 else {
        return None;
    };
    let Json::Str(cols) = &frame.iter().find(|(k, _)| k == "columns")?.1 else {
        return None;
    };
    let v = column_numbers(cols)?;
    let n = v.len().div_ceil(2);
    if !(2..=64).contains(&n) {
        return None;
    }
    let gap = v.get(1).copied().filter(|g| g.is_finite() && *g >= 0.0)?;
    Some((n as u32, gap))
}

/// The numbers of a frame's `columns` setting, each column's width and
/// the gap after it. A file of version 27 with two columns lists them
/// `"556846,127000|556846,0"`, a bar between columns; a comma between all
/// of them is read too. The bar was not, so such a frame lost its columns
/// (#3506).
fn column_numbers(cols: &str) -> Option<Vec<f64>> {
    cols.split([',', '|'])
        .map(|p| p.trim().parse::<f64>().ok())
        .collect()
}

/// The width of a paragraph frame from an object's version 16+ style
/// string, in file units: its `frame` section's `columns` lists each
/// column's width and the gutter after it (`"623721,0"`: one column); the
/// frame is the columns with the gutters between them (seen in a version
/// 21 file with one column; several columns assumed alike).
pub(crate) fn frame_width_units(style: &str) -> Option<f64> {
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(frame) = &items.iter().find(|(k, _)| k == "frame")?.1 else {
        return None;
    };
    let Json::Str(cols) = &frame.iter().find(|(k, _)| k == "columns")?.1 else {
        return None;
    };
    let v = column_numbers(cols)?;
    if v.is_empty() {
        return None;
    }
    // Widths at even places, gutters at odd ones; the last gutter is
    // outside the frame.
    let widths: f64 = v.iter().step_by(2).sum();
    let gutters: f64 = v
        .iter()
        .skip(1)
        .step_by(2)
        .take(v.len().div_ceil(2).saturating_sub(1))
        .sum();
    let w = widths + gutters;
    (w.is_finite() && w > 0.0).then_some(w)
}

/// The colour of an inline fill object of a version 16+ style string:
/// `type` 1 is a uniform fill whose `primaryColor` reads
/// `MODEL,PALETTE,v1,v2,...` (`CMYK255` on 0..255 and `CMYK` on 0..100,
/// both seen in a version 21 file; `RGB255` and `GRAY255` assumed alike);
/// `type` 0 is no fill (`Some(None)`). Other fill types give `None` (the
/// object's fill applies).
fn inline_fill_color(fill: &Json) -> Option<Option<tracedraw_core::Color>> {
    let Json::Obj(items) = fill else {
        return None;
    };
    let get = |key: &str| items.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match get("type").and_then(Json::num) {
        Some(0.0) => return Some(None),
        Some(1.0) => {}
        _ => return None,
    }
    let Json::Str(spec) = get("primaryColor")? else {
        return None;
    };
    parse_color_spec(spec).map(Some)
}

/// An inline outline of a version 16+ style string (#4055):
/// `{"width":"5000","color":"CMYK100,USER,...","behindFill":"0",
/// "joinType":"0","miterLimit":"5",...}`, the width in 1/254000 inch
/// (10000 to the millimetre). `Some(None)` for width 0 (no outline of
/// the characters' own), `None` when the width is not given.
fn inline_outline(outline: &Json) -> Option<Option<tracedraw_core::Stroke>> {
    use tracedraw_core::{LineCap, LineJoin, Stroke};
    let Json::Obj(items) = outline else {
        return None;
    };
    let get = |key: &str| items.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let width = get("width").and_then(Json::num)?;
    if !width.is_finite() || width <= 0.0 {
        return Some(None);
    }
    let color = match get("color") {
        Some(Json::Str(spec)) => parse_color_spec(spec).unwrap_or(tracedraw_core::Color::BLACK),
        _ => tracedraw_core::Color::BLACK,
    };
    let mut st = Stroke::new(color, width / 10_000.0);
    let flag = |key: &str| get(key).and_then(Json::num).is_some_and(|n| n != 0.0);
    st.behind_fill = flag("behindFill");
    st.scale_with_object = flag("scaleWithObject");
    // Where the outline lies on the letters (#4356): 0 centred, 1 inside,
    // 2 outside; any other value, or none, centred.
    st.position = outline_position(get("justification").and_then(Json::num));
    st.join = match get("joinType").and_then(Json::num) {
        Some(1.0) => LineJoin::Round,
        Some(2.0) => LineJoin::Bevel,
        _ => LineJoin::Miter,
    };
    st.cap = match get("endCaps").and_then(Json::num) {
        Some(1.0) => LineCap::Round,
        Some(2.0) => LineCap::Square,
        _ => LineCap::Butt,
    };
    if let Some(a) = get("miterLimit")
        .and_then(Json::num)
        .filter(|a| a.is_finite() && *a > 0.0)
    {
        st.miter_limit = a.clamp(
            *Stroke::MITER_LIMIT_RANGE.start(),
            *Stroke::MITER_LIMIT_RANGE.end(),
        );
    }
    if let Some(Json::Str(spec)) = get("dashDotSpec") {
        st.dash = dash_dot_spec(spec);
    }
    Some(Some(st))
}

/// A painterly brush stroke's settings in the style string of its linked
/// group (object type 39, version 27, #6562): `painter` holds the brush
/// (`category` and `variant`), its `size` in 1/254000 inch, its
/// `transparency` (0 to 100) and `seed`; `outline.color` its colour.
/// The brush is taken as the nearest of ours by its names.
pub(crate) fn painter_outline(
    style: &str,
) -> Option<(tracedraw_core::Color, f64, tracedraw_core::painterly::Painterly)> {
    use tracedraw_core::painterly::{Painterly, PainterlyBrush as B};
    let t = style.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let json = parse_json(t)?;
    let Json::Obj(items) = &*json else {
        return None;
    };
    let Json::Obj(painter) = &items.iter().find(|(k, _)| k == "painter")?.1 else {
        return None;
    };
    let get = |key: &str| painter.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let size = get("size").and_then(Json::num)? / 10_000.0;
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    let text = |key: &str| match get(key) {
        Some(Json::Str(s)) => s.to_lowercase(),
        _ => String::new(),
    };
    let names = format!("{} {}", text("variant"), text("category"));
    let brush = [
        ("chalk", B::Chalk),
        ("charcoal", B::Charcoal),
        ("pastel", B::Pastel),
        ("crayon", B::Pastel),
        ("ink", B::InkWash),
        ("wisp", B::InkWash),
        ("water", B::Watercolor),
        ("fluid", B::Watercolor),
        ("dry", B::DryBrush),
        ("fur", B::Fur),
        ("hair", B::Fur),
        ("spray", B::Spray),
        ("air", B::Spray),
        ("speck", B::Speckle),
        ("splat", B::Speckle),
        ("cloud", B::Cloud),
        ("smoke", B::Cloud),
        ("ribbon", B::Ribbon),
    ]
    .iter()
    .find(|(word, _)| names.contains(word))
    .map_or(B::Bristle, |(_, b)| *b);
    let mut p = Painterly::new(brush);
    p.transparency = get("transparency")
        .and_then(Json::num)
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0));
    if let Some(seed) = get("seed").and_then(Json::num).filter(|v| v.is_finite() && *v >= 0.0) {
        p.seed = seed.min(f64::from(u32::MAX)) as u32;
    }
    let color = items
        .iter()
        .find(|(k, _)| k == "outline")
        .and_then(|(_, o)| match o {
            Json::Obj(o) => o.iter().find(|(k, _)| k == "color").map(|(_, v)| v),
            _ => None,
        })
        .and_then(|v| match v {
            Json::Str(spec) => parse_color_spec(spec),
            _ => None,
        })
        .unwrap_or(tracedraw_core::Color::BLACK);
    Some((color, size, p))
}

/// The dash pattern of a style string outline's `dashDotSpec` (#5608):
/// the count of lengths, then the lengths in widths of the line ("2,1,1",
/// the dotted line of the guides' style of a version 27 file); "0" or
/// anything else that does not add up is a solid line.
pub(crate) fn dash_dot_spec(spec: &str) -> Vec<f64> {
    let nums: Vec<f64> = spec
        .split(',')
        .map(|t| t.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .unwrap_or_default();
    match nums.split_first() {
        Some((n, rest))
            if *n >= 1.0
                && *n as usize == rest.len()
                && rest.iter().all(|d| d.is_finite() && *d >= 0.0)
                && rest.iter().any(|d| *d > 0.0) =>
        {
            rest.to_vec()
        }
        _ => Vec::new(),
    }
}

/// The place of a character outline from its style string's
/// `justification` (#4356): 0 centred on the letters' edges, 1 inside,
/// 2 outside; others centred.
pub(crate) fn outline_position(code: Option<f64>) -> tracedraw_core::OutlinePosition {
    use tracedraw_core::OutlinePosition;
    match code {
        Some(1.0) => OutlinePosition::Inside,
        Some(2.0) => OutlinePosition::Outside,
        _ => OutlinePosition::Center,
    }
}

/// The `justification` code [`outline_position`] reads for `position`.
pub(crate) fn outline_position_code(position: tracedraw_core::OutlinePosition) -> u8 {
    use tracedraw_core::OutlinePosition;
    match position {
        OutlinePosition::Center => 0,
        OutlinePosition::Inside => 1,
        OutlinePosition::Outside => 2,
    }
}

/// A colour written `MODEL,PALETTE,v1,v2,...` in version 16+ style strings.
pub(crate) fn parse_color_spec(spec: &str) -> Option<tracedraw_core::Color> {
    use tracedraw_core::Color;
    let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
    let model = parts.first()?.to_ascii_uppercase();
    let nums: Vec<f64> = parts
        .iter()
        .skip(2)
        .map_while(|p| p.parse::<f64>().ok())
        .collect();
    let unit = |v: f64, max: f64| (v / max).clamp(0.0, 1.0) as f32;
    let c = match model.as_str() {
        "CMYK255" if nums.len() >= 4 => Color::cmyk_pct(
            unit(nums[0], 255.0) * 100.0,
            unit(nums[1], 255.0) * 100.0,
            unit(nums[2], 255.0) * 100.0,
            unit(nums[3], 255.0) * 100.0,
        ),
        // `CMYK100` holds its inks on 0..255 too where a value passes
        // 100 (an orange outline written "CMYK100,USER,0,152,255,0,100",
        // #4055), else on 0..100.
        "CMYK100" if nums.len() >= 4 => {
            let max = if nums[..4].iter().any(|v| *v > 100.0) {
                255.0
            } else {
                100.0
            };
            Color::cmyk_pct(
                unit(nums[0], max) * 100.0,
                unit(nums[1], max) * 100.0,
                unit(nums[2], max) * 100.0,
                unit(nums[3], max) * 100.0,
            )
        }
        "CMYK" if nums.len() >= 4 => Color::cmyk_pct(
            unit(nums[0], 100.0) * 100.0,
            unit(nums[1], 100.0) * 100.0,
            unit(nums[2], 100.0) * 100.0,
            unit(nums[3], 100.0) * 100.0,
        ),
        "RGB255" | "RGB" if nums.len() >= 3 => Color::rgb8(
            nums[0].clamp(0.0, 255.0) as u8,
            nums[1].clamp(0.0, 255.0) as u8,
            nums[2].clamp(0.0, 255.0) as u8,
        ),
        "GRAY255" | "GRAYSCALE" | "GRAY" if !nums.is_empty() => {
            let g = nums[0].clamp(0.0, 255.0) as u8;
            Color::rgb8(g, g, g)
        }
        _ => return None,
    };
    Some(c)
}

/// version 16+ style string: a JSON object with `character` and `paragraph`
/// sections (font, size, fill, outline, justify), or a `key:value;` list.
/// Unknown keys are ignored.
pub(crate) fn parse_style_string(s: &str) -> RunStyle {
    let mut out = RunStyle::default();
    let t = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if t.is_empty() {
        return out;
    }
    if t.starts_with('{') {
        if let Some(json) = parse_json(t) {
            apply_style_object(&mut out, &json, 0);
            return out;
        }
    }
    for item in t.split(';') {
        let mut kv = item.splitn(2, [':', '=']);
        let (Some(k), Some(v)) = (kv.next(), kv.next()) else {
            continue;
        };
        let v = v.trim().trim_matches('"');
        let value = match v.parse::<f64>() {
            Ok(n) => Json::Num(n),
            Err(_) => Json::Str(v.to_string()),
        };
        apply_style_key(&mut out, k.trim(), &value);
    }
    out
}

#[cfg(test)]
mod tests {
    /// The object style string of a version 27 file whose outline its
    /// program shows with a mitre limit of 29 degrees (#384).
    #[test]
    fn the_mitre_limit_comes_from_the_outline_of_the_style_string() {
        let st = r#"{"StackedBitmapEffects":{},"fill":{"type":"0"},"outline":{"angle":"0","joinType":"0","miterLimit":"28.95502400000000164936864166520535945892333984375","width":"2238"},"transparency":{}}"#;
        let a = object_miter_limit(st).expect("a limit");
        assert!((a - 28.955024).abs() < 1e-6, "{a}");
        assert_eq!(object_miter_limit(r#"{"outline":{"width":"1"}}"#), None);
        assert_eq!(
            object_miter_limit(r#"{"outline":{"miterLimit":"x"}}"#),
            None
        );
        assert_eq!(
            object_miter_limit(r#"{"outline":{"miterLimit":"500"}}"#),
            Some(179.0)
        );
    }

    use super::*;

    /// A style string asked for several sections is parsed once; a
    /// string that is not JSON stays unread every time (#3200).
    #[test]
    fn a_style_string_is_parsed_once() {
        let st = r#"{"fill":{"winding":"1"},"outline":{"miterLimit":"45"},"transparency":{}}"#;
        let a = parse_json(st).expect("parsed");
        let b = parse_json(st).expect("parsed");
        assert!(std::rc::Rc::ptr_eq(&a, &b));
        assert_eq!(object_fill_winding(st), Some(true));
        assert_eq!(object_miter_limit(st), Some(45.0));
        assert!(object_transparency_is_empty(st));
        assert!(parse_json("{not json").is_none());
        assert!(parse_json("{not json").is_none());
    }

    /// #3866: a version 23 rectangle whose fountain runs from yellow, 0 %
    /// transparent, through orange at 61 % with 61 % transparency, to
    /// red, wholly transparent (the reporter's own description of the
    /// file); the circle under it shows through in the file's preview.
    #[test]
    fn fountain_colours_take_their_transparency_from_the_style_string() {
        let st = r#"{"fill":{"secondaryAlpha":"0","type":"2","primaryAlpha":"255","intermediateColors":["61:CMYK100,USER,0,156,255,0,100,00000000-0000-0000-0000-000000000000:99:0:50"],"secondaryColor":"CMYK255,USER,0,255,255,0,100,u","primaryColor":"CMYK255,USER,0,0,255,0,100,u"},"transparency":{}}"#;
        let a = object_fill_stop_opacity(st).expect("graded");
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], (0.0, 1.0));
        assert!((a[1].0 - 0.61).abs() < 1e-9 && (a[1].1 - 99.0 / 255.0).abs() < 1e-6);
        assert_eq!(a[2], (1.0, 0.0));
        // Only the last alpha given: the first colour stays opaque.
        let two = r#"{"fill":{"type":"2","secondaryAlpha":"0","intermediateColors":[]}}"#;
        assert_eq!(object_fill_stop_opacity(two), Some(vec![(0.0, 1.0), (1.0, 0.0)]));
        // Every colour opaque, or a plain fill: nothing to do.
        let opaque = r#"{"fill":{"type":"2","primaryAlpha":"255","secondaryAlpha":"255"}}"#;
        assert_eq!(object_fill_stop_opacity(opaque), None);
        assert_eq!(object_fill_stop_opacity(r#"{"fill":{"type":"1","secondaryAlpha":"0"}}"#), None);
    }

    /// #4379: a version 16+ letter keeps its own angle and shifts in the
    /// character section of its style string; a paragraph whose mirror
    /// flags are both set turns its letters half a turn more.
    #[test]
    fn letters_keep_their_angle_and_shifts_from_the_style_string() {
        let st = r#"{"character":{"angle":"138933112","outline":{"angle":"0"},"latin":{"font":"Arial","size":"49389"},"h_shift":"236","v_shift":"192"}}"#;
        let c = parse_style_string(st).char_shift.expect("a shift");
        assert!((c.angle_deg - 138.933112).abs() < 1e-9, "{c:?}");
        assert_eq!((c.x_pct, c.y_pct), (236.0, 192.0));
        assert!((half_turned(c.angle_deg) + 41.066888).abs() < 1e-9);
        assert!((half_turned(-170.0) - 10.0).abs() < 1e-9);
        // An upright letter with no shift keeps that nought (#6663); a
        // style naming no placement has none.
        let plain = r#"{"character":{"angle":"0","h_shift":"0","v_shift":"0"}}"#;
        assert_eq!(parse_style_string(plain).char_shift, Some(CharShift::default()));
        assert_eq!(parse_style_string(r#"{"character":{}}"#).char_shift, None);
        // Under a paragraph style that raises its letters by 45 % (the
        // "00" of a price "$1800"), the "8" set back to nought sits on
        // the baseline; a letter naming nothing keeps the raise.
        let raised = parse_style_string(r#"{"character":{"latin":{"font":"Arial","size":"41883"},"v_shift":"45"}}"#);
        assert_eq!(parse_style_string(plain).over(&raised).char_shift, Some(CharShift::default()));
        let left = parse_style_string(r#"{"character":{}}"#).over(&raised).char_shift.expect("kept");
        assert_eq!(left.y_pct, 45.0);
    }

    /// Style strings of version 17 on are UTF-8: a font named in Chinese
    /// keeps its name; bytes that are not UTF-8 read in the code page of
    /// the file's fonts (GBK on a Chinese system), else as Windows-1252
    /// (#898).
    #[test]
    fn byte_style_strings_read_as_utf8_or_the_fonts_code_page() {
        let json = r#"{"character":{"latin":{"font":"方正黑体_GBK","size":"128819"}}}"#;
        let s = parse_style_string(&decode_style_bytes(json.as_bytes(), 0));
        assert_eq!(s.family.as_deref(), Some("方正黑体_GBK"));
        assert_eq!(decode_style_bytes(b"Caf\xe9\0x", 0), "Caf\u{e9}");
        assert_eq!(decode_style_bytes(b"ab\0cd", 0), "ab");
        // The record as read from a text chunk: length, then the bytes.
        let mut d = (json.len() as u32).to_le_bytes().to_vec();
        d.extend_from_slice(json.as_bytes());
        let mut r = Reader::new(&d, false);
        let read = read_style_string(&mut r, &d, 19, 0).expect("string");
        assert!(read.contains("方正黑体_GBK"), "{read}");
        // The same string in GBK, as a file written on a Chinese system
        // holds it: read in the fonts' code page (134), garbled in
        // Windows-1252 without it.
        let gbk = encoding_rs::GBK.encode(json).0.into_owned();
        assert!(std::str::from_utf8(&gbk).is_err());
        let s = parse_style_string(&decode_style_bytes(&gbk, 134));
        assert_eq!(s.family.as_deref(), Some("方正黑体_GBK"));
        assert_ne!(
            parse_style_string(&decode_style_bytes(&gbk, 0))
                .family
                .as_deref(),
            Some("方正黑体_GBK")
        );
        // Big5 and Shift JIS the same way; a Latin or symbol set falls
        // back to Windows-1252.
        let big5 = encoding_rs::BIG5
            .encode("{\"character\":{\"latin\":{\"font\":\"華康黑體\"}}}")
            .0
            .into_owned();
        assert_eq!(
            parse_style_string(&decode_style_bytes(&big5, 136))
                .family
                .as_deref(),
            Some("華康黑體")
        );
        assert_eq!(decode_style_bytes(b"Caf\xe9", 2), "Caf\u{e9}");
        let mut d = (gbk.len() as u32).to_le_bytes().to_vec();
        d.extend_from_slice(&gbk);
        let mut r = Reader::new(&d, false);
        let read = read_style_string(&mut r, &d, 19, 134).expect("string");
        assert!(read.contains("方正黑体_GBK"), "{read}");
    }

    /// A style table tab entry (versions 7 to 15, #1852): id, 4 bytes,
    /// the stop count, the leader spacing and character, then 64 slots of
    /// (0, kind, position); built here from that layout, the values those
    /// of the samples' right stop at 168.1755 mm and the default grid's
    /// first left stop at 12.7 mm.
    #[test]
    fn style_table_tab_entries_give_kinds_and_positions() {
        let entry = |id: u32, stops: &[(u32, i32)]| {
            let mut b = Vec::new();
            b.extend_from_slice(&id.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
            b.extend_from_slice(&(stops.len() as u16).to_le_bytes());
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&u32::from(b'.').to_le_bytes());
            for (kind, pos) in stops {
                b.extend_from_slice(&0u32.to_le_bytes());
                b.extend_from_slice(&kind.to_le_bytes());
                b.extend_from_slice(&pos.to_le_bytes());
            }
            b.resize(TAB_ENTRY_SIZE, 0);
            b
        };
        let mut d = 2u32.to_le_bytes().to_vec();
        d.extend(entry(7, &[(0, 127_000), (0, 254_000)]));
        d.extend(entry(9, &[(1, 1_681_755)]));
        d.extend_from_slice(&[0xaa; 4]);
        let mut r = Reader::new(&d, false);
        let t = read_tab_table(&mut r, 12).expect("table");
        assert_eq!(r.remaining(), 4, "the table ends after its entries");
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let grid = &t[&7];
        assert_eq!(grid.len(), 2);
        assert!(close(grid[0].pos, 12.7) && grid[0].kind == tracedraw_core::TabKind::Left);
        assert!(close(grid[1].pos, 25.4));
        let right = &t[&9];
        assert!(close(right[0].pos, 168.1755), "{right:?}");
        assert_eq!(right[0].kind, tracedraw_core::TabKind::Right);
        // A count past the 64 slots reads the slots; a short table stops.
        let mut d = 1u32.to_le_bytes().to_vec();
        let mut e = entry(3, &[]);
        e[8..10].copy_from_slice(&500u16.to_le_bytes());
        d.extend(e);
        let mut r = Reader::new(&d, false);
        assert_eq!(read_tab_table(&mut r, 12).expect("table")[&3].len(), 64);
        let mut r = Reader::new(&d[..100], false);
        assert!(read_tab_table(&mut r, 12).expect("table").is_empty());
    }

    /// The `tabs` member of a version 16+ paragraph style string: stops
    /// of (0, kind, position) separated by `|` (#1852).
    #[test]
    fn style_string_tabs_give_kinds_and_positions() {
        let s = parse_style_string(
            r#"{"paragraph":{"tabs":"0,1,1681755","tabLeaderSpacing":"1","tabLeaderChar":"2e000000"}}"#,
        );
        let t = s.tabs.expect("stops");
        assert_eq!(t.len(), 1);
        assert!((t[0].pos - 168.1755).abs() < 1e-9);
        assert_eq!(t[0].kind, tracedraw_core::TabKind::Right);
        let t = parse_tabs_member("0,0,127000|0,0,254000").expect("stops");
        assert_eq!(t.len(), 2);
        assert!((t[1].pos - 25.4).abs() < 1e-9);
        assert_eq!(parse_tabs_member("").expect("none"), Vec::new());
        assert!(parse_tabs_member("0,x,5").is_none());
        assert!(parse_tabs_member("0,1").is_none());
        assert_eq!(t[0].leader, None);
        // #5347: an index's dotted right stop ("1,1,...") among stops
        // without a leader, its character from `tabLeaderChar`.
        let s = parse_style_string(
            r#"{"paragraph":{"tabLeaderChar": "2d000000","tabs": "0,0,126875|1,1,508445|0,0,762000"}}"#,
        );
        let t = s.tabs.expect("stops");
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].leader, None);
        assert_eq!(t[1].leader, Some('-'));
        assert_eq!(t[1].kind, tracedraw_core::TabKind::Right);
        assert_eq!(t[2].leader, None);
        let t = parse_tabs_member("1,1,508445").expect("stops");
        assert_eq!(t[0].leader, Some('.'));
        assert_eq!(leader_char_of("2e000000"), Some('.'));
        assert_eq!(leader_char_of("20000000"), None);
        // A code no file has shown reads as a left stop.
        assert_eq!(tab_kind_of(7), tracedraw_core::TabKind::Left);
        assert_eq!(tab_code(tracedraw_core::TabKind::Right), 1);
        assert_eq!(tab_code(tracedraw_core::TabKind::Left), 0);
    }

    /// The four tab stop kinds of the #1852 combination files (versions 7
    /// to 21, one frame each of left, centre and right stops and menus
    /// with decimal stops): 0 left, 1 right, 2 centre, 3 decimal, read
    /// and written alike.
    #[test]
    fn tab_kinds_centre_and_decimal_have_their_codes() {
        use tracedraw_core::TabKind;
        for (code, kind) in [
            (0, TabKind::Left),
            (1, TabKind::Right),
            (2, TabKind::Center),
            (3, TabKind::Decimal),
        ] {
            assert_eq!(tab_kind_of(code), kind);
            assert_eq!(tab_code(kind), code);
        }
        let t = parse_tabs_member("0,2,799758|0,3,1788584").expect("stops");
        assert_eq!(t[0].kind, TabKind::Center);
        assert_eq!(t[1].kind, TabKind::Decimal);
    }

    #[test]
    fn early_text_lines_end_at_cr_or_cr_lf() {
        let t = early_paragraphs(b"ab\r\ncd\ref", Some(10.0));
        let lines: Vec<String> = t
            .paragraphs
            .iter()
            .map(|p| p.runs.iter().map(|r| r.text.clone()).collect())
            .collect();
        assert_eq!(lines, ["ab", "cd", "ef"]);
    }

    #[test]
    fn version_5_and_6_texts_are_read() {
        let texts = |t: &Txsm| -> Vec<String> {
            t.paragraphs
                .iter()
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
                .collect()
        };
        // Version 5: size 500 thousandths of an inch (36 pt), "Hi".
        let mut v5 = vec![0u8; 52];
        v5[40..42].copy_from_slice(&500u16.to_le_bytes());
        v5[50..52].copy_from_slice(&2u16.to_le_bytes());
        for c in [b'H', b'i'] {
            v5.extend_from_slice(&[0x10, 0x01, 0, 0, c, 0, 9, 0]);
        }
        let t = read_txsm(&v5, 5, 0, &mut |_| {}).expect("text");
        assert_eq!(texts(&t), ["Hi"]);
        let size = t.paragraphs[0].runs[0].style.size_pt.unwrap();
        assert!((size - 36.0).abs() < 1e-9);
        // Version 6: one style block with a 10 mm size, "A\rB" as two
        // paragraphs.
        let mut v6 = vec![0u8; 160];
        v6[96..100].copy_from_slice(&1u32.to_le_bytes());
        v6[136..140].copy_from_slice(&100_000u32.to_le_bytes());
        v6.extend_from_slice(&3u32.to_le_bytes());
        for c in [b'A', b'\r', b'B'] {
            v6.extend_from_slice(&50_000u32.to_le_bytes());
            v6.extend_from_slice(&(c as u32).to_le_bytes());
            v6.extend_from_slice(&0x1000_0000u32.to_le_bytes());
        }
        let t = read_txsm(&v6, 6, 0, &mut |_| {}).expect("text");
        assert_eq!(texts(&t), ["A", "B"]);
        let size = t.paragraphs[0].runs[0].style.size_pt.unwrap();
        assert!((size - 100_000.0 * 72.0 / 254000.0).abs() < 1e-9);
        // Cut anywhere: nothing panics.
        for cut in 0..v6.len() {
            let _ = read_txsm(&v6[..cut], 6, 0, &mut |_| {});
        }
        for cut in 0..v5.len() {
            let _ = read_txsm(&v5[..cut], 5, 0, &mut |_| {});
        }
    }

    #[test]
    fn cp1252_maps_the_high_half() {
        assert_eq!(
            decode_cp1252(&[0x41, 0x80, 0x93, 0xe9, 0x00, 0x42]),
            "A\u{20ac}\u{201c}é"
        );
    }

    #[test]
    fn latin_runs_in_a_font_of_another_script_read_as_latin() {
        // "Economia" with i acute, "manana" with n tilde, "mas" with a
        // acute: Windows-1256 has an Arabic letter or mark at each.
        let es = [b'E', b'c', b'o', b'n', b'o', b'm', 0xed, b'a'];
        assert_eq!(decode_charset(&es, 178), "Econom\u{64a}a");
        assert_eq!(decode_run(&es, 178), "Econom\u{ed}a");
        assert_eq!(
            decode_run(&[b'm', b'a', 0xf1, b'a', b'n', b'a'], 178),
            "ma\u{f1}ana"
        );
        // The same in a font of the Cyrillic, Greek or Hebrew set.
        assert_eq!(decode_run(&[b'c', b'a', b'f', 0xe9], 204), "caf\u{e9}");
        assert_eq!(decode_run(&[b'm', 0xe1, b's'], 161), "m\u{e1}s");
        assert_eq!(decode_run(&[b'm', 0xe1, b's'], 177), "m\u{e1}s");
        // Text of the set's own script stays, with Latin words beside it
        // and even one joined to a word.
        let ar = [0xe3, 0xd1, 0xcd, 0xc8, 0xc7];
        assert_eq!(decode_run(&ar, 178), "\u{645}\u{631}\u{62d}\u{628}\u{627}");
        let mut both = ar.to_vec();
        both.extend_from_slice(b" PDF ");
        both.extend_from_slice(&ar);
        both.extend_from_slice(b"PDF");
        assert_eq!(decode_run(&both, 178), decode_charset(&both, 178));
        assert_eq!(
            decode_run(
                &[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2, b' ', b'c', b'a', b'f'],
                204
            ),
            "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} caf"
        );
        // Scripts written with Latin letters are read in their code page.
        assert_eq!(
            decode_run(&[0xa3, 0xf3, 0x64, 0x9f], 238),
            decode_charset(&[0xa3, 0xf3, 0x64, 0x9f], 238)
        );
        // A lone letter decides nothing.
        assert_eq!(decode_run(&[0xe1], 178), "\u{644}");
    }

    #[test]
    fn old_text_reads_in_the_code_page_of_its_character_set() {
        // Cyrillic, Central European, Greek, Turkish, Baltic, Japanese.
        assert_eq!(
            decode_charset(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2], 204),
            "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}"
        );
        assert_eq!(
            decode_charset(&[0xa3, 0xf3, 0x64, 0x9f], 238),
            "\u{141}\u{f3}d\u{17a}"
        );
        assert_eq!(
            decode_charset(&[0xc3, 0xe5, 0xe9, 0xe1], 161),
            "\u{393}\u{3b5}\u{3b9}\u{3b1}"
        );
        assert_eq!(
            decode_charset(&[0xf0, 0xfd, 0xfe], 162),
            "\u{11f}\u{131}\u{15f}"
        );
        assert_eq!(decode_charset(&[0xe0, 0xf0], 186), "\u{105}\u{161}");
        assert_eq!(
            decode_charset(&[0x93, 0xfa, 0x96, 0x7b], 128),
            "\u{65e5}\u{672c}"
        );
        // Latin and unknown sets read as Windows-1252; symbol fonts keep
        // the byte values; text ends at a NUL.
        assert_eq!(decode_charset(&[0x80, 0xe9], 0), "\u{20ac}\u{e9}");
        assert_eq!(decode_charset(&[0x80, 0xe9], 77), "\u{20ac}\u{e9}");
        assert_eq!(decode_charset(&[0x41, 0x80, 0xf0], 2), "A\u{80}\u{f0}");
        assert_eq!(decode_charset(&[0xcf, 0, 0xf0], 204), "\u{41f}");
        assert!(is_non_latin_charset(204) && is_non_latin_charset(2));
        assert!(!is_non_latin_charset(0) && !is_non_latin_charset(1));
        // A cut double-byte character is replaced, not a panic.
        assert_eq!(decode_charset(&[0x41, 0x93], 128), "A\u{fffd}");
    }

    #[test]
    fn style_flags_bold_italic_underline() {
        assert!(StyleFlags(0x1000).bold());
        assert!(!StyleFlags(0x1000).italic());
        assert!(StyleFlags(0x2000).bold() && StyleFlags(0x2000).italic());
        assert!(StyleFlags(0x80).italic() && !StyleFlags(0x80).bold());
        assert!(!StyleFlags(0x40).bold());
        assert!(StyleFlags(1 << 18).underline());
        assert!(StyleFlags(1 << 24).strikethrough());
        assert!(!StyleFlags(0x40).underline());
    }

    /// The version 21 style string: the run's colour from its inline
    /// fill, the Latin font, the size; the outline's and the paragraph's
    /// own keys (behindFill, overline geometry) are not run settings.
    #[test]
    fn version_21_style_strings_give_the_inline_colour() {
        let s = parse_style_string(
            r#"{"character":{"fill":{"type":"1","primaryColor":"CMYK255,USER,0,255,255,0,100,u"},
            "outline":{"behindFill":"0","width":"762"},
            "RTL":{"font":"Other","size":"9999999"},
            "latin":{"font":"Example Script","weight":"64","italic":"0","size":"128819"}},
            "paragraph":{"interLineSpacing":"1200000","thinOverlineThickness":"45455","dblUnderline1Distance":"-90909"}}"#,
        );
        assert_eq!(s.family.as_deref(), Some("Example Script"));
        assert!((s.size_pt.expect("size") - 36.5156).abs() < 1e-3);
        assert_eq!(s.bold, Some(false));
        assert_eq!(s.fill_id, None);
        assert_eq!(s.outl_id, None);
        assert_eq!(
            s.fill_color,
            Some(Some(tracedraw_core::Color::cmyk_pct(
                0.0, 100.0, 100.0, 0.0
            )))
        );
        assert!((s.line_spacing.expect("spacing") - 1.2).abs() < 1e-9);
        // No fill, and colour specs in the other spellings.
        let s = parse_style_string(r#"{"character":{"fill":{"type":"0"}}}"#);
        assert_eq!(s.fill_color, Some(None));
        assert_eq!(
            parse_color_spec("CMYK,USER,0,0,0,100,100,x"),
            Some(tracedraw_core::Color::cmyk_pct(0.0, 0.0, 0.0, 100.0))
        );
        assert_eq!(
            parse_color_spec("RGB255,USER,255,128,0,100,x"),
            Some(tracedraw_core::Color::rgb8(255, 128, 0))
        );
        assert_eq!(parse_color_spec("PANTONE,X,1"), None);
        assert_eq!(parse_color_spec(""), None);
        // The frame's width: the columns and the gutters between them.
        assert_eq!(
            frame_width_units(r#"{"frame":{"columns":"623721,0","equalWidthColumns":"1"}}"#),
            Some(623721.0)
        );
        assert_eq!(
            frame_width_units(r#"{"frame":{"columns":"100,10,100,10"}}"#),
            Some(210.0)
        );
        assert_eq!(frame_width_units(r#"{"frame":{}}"#), None);
        // Version 27, two columns: a bar between the columns (#3506).
        let two = r#"{"frame":{"columns":"556846,127000|556846,0","equalWidthColumns":"1"}}"#;
        assert_eq!(frame_columns(two), Some((2, 127000.0)));
        assert_eq!(frame_width_units(two), Some(556846.0 * 2.0 + 127000.0));
        assert_eq!(frame_width_units(r#"{"frame":{"columns":"x"}}"#), None);
        assert_eq!(frame_width_units("not json"), None);
    }

    /// #6639: a text running through frames of 2, 3 and 7 columns (a
    /// version 27 file) lists each frame with its own settings in the
    /// record of the first; every frame's columns are kept, not only the
    /// first's, so the frames it runs on into open with theirs.
    #[test]
    fn each_frame_a_text_runs_through_keeps_its_own_columns() {
        let styles = [
            r#"{"frame":{"columns":"882035,127000|882035,0","equalWidthColumns":"1"}}"#,
            r#"{"frame":{"columns":"550437,127000|550437,127000|550437,0","equalWidthColumns":"1"}}"#,
            r#"{"frame":{"columns":"161295,127000|161295,127000|161295,127000|161295,127000|161295,127000|161295,127000|161295,0"}}"#,
        ];
        let mut d = Vec::new();
        d.extend(0u32.to_le_bytes()); // the frame records hold settings
        d.extend([0; 32]);
        d.extend(2700u16.to_le_bytes());
        d.extend([0; 3]);
        d.extend((styles.len() as u32).to_le_bytes());
        for (i, st) in styles.iter().enumerate() {
            d.extend((10 + i as u32).to_le_bytes());
            d.extend([0; 48]);
            d.extend(0u32.to_le_bytes()); // not on a path
            d.extend([0; 8 + 16]);
            d.extend((st.len() as u32).to_le_bytes());
            d.extend(st.as_bytes());
        }
        d.extend(0u32.to_le_bytes()); // no paragraphs
        let t = read_txsm_16(&d, 27, 0, &mut |_| {}).expect("txsm");
        assert_eq!(t.frame_ids, [10, 11, 12]);
        let columns: Vec<_> = t
            .frame_styles
            .iter()
            .map(|s| s.as_deref().and_then(frame_columns))
            .collect();
        assert_eq!(
            columns,
            [Some((2, 127000.0)), Some((3, 127000.0)), Some((7, 127000.0))]
        );
    }

    /// #5423: a version 27 table whose four cells name their vertical
    /// placement in their text: each frame record's settings, pretty
    /// printed as the file holds them, give 0 top, 1 centre, 2 bottom and
    /// 3 the lines spread over the height.
    #[test]
    fn the_frame_settings_give_the_vertical_place_of_the_lines() {
        let at = |v: &str| {
            frame_v_justify(&format!(
                "{{\n  \"frame\": {{\n    \"v_justify\": \"{v}\"\n  }}\n}}"
            ))
        };
        assert_eq!(at("0"), Some(0));
        assert_eq!(at("1"), Some(1));
        assert_eq!(at("2"), Some(2));
        assert_eq!(at("3"), Some(3));
        assert_eq!(
            frame_v_justify(r#"{"frame":{"baselineGridSpacing":"49389","v_justify":"0"}}"#),
            Some(0)
        );
        assert_eq!(frame_v_justify(r#"{"frame":{}}"#), None);
        assert_eq!(frame_v_justify(r#"{"paragraph":{"justify":"2"}}"#), None);
        assert_eq!(frame_v_justify("not json"), None);
    }

    /// A version 24 run's own outline (#4055): 5000 units is 0.5 mm, the
    /// `CMYK100` colour on 0..255 an orange; width 0 is no outline.
    #[test]
    fn a_character_outline_is_read_from_the_style_string() {
        let st = r#"{"character":{"fill":{"type":"1","primaryColor":"CMYK,USER,0,0,0,100,100,u"},"outline":{"width":"5000","color":"CMYK100,USER,0,152,255,0,100,00000000-0000-0000-0000-000000000000","behindFill":"0","type":"0","miterLimit":"5","joinType":"0"},"latin":{"font":"Arial","size":"1354667"}}}"#;
        let s = parse_style_string(st);
        let Some(Some(o)) = s.outline else {
            panic!("{:?}", s.outline);
        };
        assert!((o.width - 0.5).abs() < 1e-9, "{o:?}");
        assert_eq!(o.color.to_rgb8(), tracedraw_core::Color::cmyk_pct(0.0, 152.0 / 2.55, 100.0, 0.0).to_rgb8());
        assert!(!o.behind_fill);
        assert_eq!(o.join, tracedraw_core::LineJoin::Miter);
        let none = parse_style_string(r#"{"character":{"outline":{"width":"0","color":"CMYK,USER,0,0,0,100,100,u"}}}"#);
        assert_eq!(none.outline, Some(None));
        assert!(parse_color_spec("CMYK100,USER,0,60,100,0,100,u").is_some_and(|c| c.to_rgb8() == tracedraw_core::Color::cmyk_pct(0.0, 60.0, 100.0, 0.0).to_rgb8()));
    }

    #[test]
    fn style_strings_give_the_object_transparency() {
        let o = object_opacity(
            r#"{"transparency":{"startTransparency":"0.3","endTransparency":"1","uniformTransparency":"0.3","mode":"0"},"fill":{}}"#,
        );
        assert!((o.unwrap() - 0.7).abs() < 1e-9);
        let o =
            object_opacity(r#"{"transparency":{"startTransparency":"0","endTransparency":"1"}}"#);
        assert!((o.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(object_opacity(r#"{"transparency":{},"fill":{}}"#), None);
        assert_eq!(object_opacity(r#"{"fill":{}}"#), None);
    }

    #[test]
    fn a_merge_mode_other_than_normal_is_named() {
        // Normal (0), as every file seen holds it, or no mode: nothing.
        for normal in [
            r#"{"transparency":{"mode":"0","uniformTransparency":"0.3"}}"#,
            r#"{"transparency":{}}"#,
            r#"{"fill":{"mode":"3"}}"#,
            "not json",
        ] {
            assert_eq!(object_transparency_merge_code(normal), None, "{normal}");
        }
        let s = r#"{"transparency":{"fill":{"type":"1"},"mode":"4","uniformTransparency":"0"}}"#;
        assert_eq!(object_transparency_merge_code(s), Some(4));
    }

    #[test]
    fn radial_transparency_reaches_the_object_edge() {
        // #2735: a radial transparency of scale 1 ends at the object's
        // edge, half its width from the centre, not at its box's corners.
        use tracedraw_core::geometry::{Point, Rect};
        use tracedraw_core::{Fill, FountainKind};
        let style = |scale: &str| {
            format!(
                r#"{{"transparency":{{"fill":{{"type":"2","fountainType":"2","angle":"0","xCenterOffset":"0","yCenterOffset":"0","xScale":"{scale}","yScale":"{scale}","primaryColor":"GRAY255,USER,0,100,0","secondaryColor":"GRAY255,USER,255,100,0"}},"appliesTo":"2"}}}}"#
            )
        };
        let b = Rect::new(0.0, 0.0, 40.0, 40.0);
        for (scale, radius) in [("1", 20.0), ("0.5", 10.0)] {
            let (mask, _) = object_transparency_mask(&style(scale)).expect("mask");
            let Fill::Fountain(f) = mask else {
                panic!("{mask:?}")
            };
            assert_eq!(f.kind, FountainKind::Radial);
            assert_eq!(f.edge_pad, 0.0);
            // The run's end, at the rim, and its centre.
            let at = |x: f64| f.param_at(b, Point::new(x, 20.0)).expect("placed");
            assert!(
                (at(20.0 + radius) - 1.0).abs() < 1e-9,
                "{scale}: {}",
                at(20.0 + radius)
            );
            assert!(at(20.0).abs() < 1e-9);
            // Centre first: the file's first colour, the rim's, is last.
            assert_eq!(
                f.stops.last().map(|s| s.color),
                Some(tracedraw_core::Color::Gray { v: 0.0 })
            );
        }
    }

    #[test]
    fn graded_transparency_becomes_a_mask() {
        use tracedraw_core::{Color, Fill, FountainKind};
        let style = r#"{"fill":{},"transparency":{"mode":"0","fill":{"type":"2","fountainType":"1","angle":"-90","xCenterOffset":"10","yCenterOffset":"-5","xScale":"0.8","yScale":"1","primaryColor":"GRAY255,USER,255,100,0","secondaryColor":"GRAY255,USER,0,100,0"},"appliesTo":"0","startTransparency":"0","endTransparency":"1"}}"#;
        let (mask, target) = object_transparency_mask(style).expect("mask");
        assert_eq!(target, 0);
        let Fill::Fountain(f) = mask else {
            panic!("{mask:?}")
        };
        assert_eq!(f.kind, FountainKind::Linear);
        assert!((f.angle - 270.0).abs() < 1e-9);
        assert!((f.offset.x - 0.1).abs() < 1e-9 && (f.offset.y + 0.05).abs() < 1e-9);
        assert!((f.edge_pad - 0.1).abs() < 1e-9);
        assert_eq!(f.stops[0].color, Color::Gray { v: 1.0 });
        assert_eq!(f.stops[1].color, Color::Gray { v: 0.0 });
        // A uniform transparency, a pattern one or none: no mask.
        for other in [
            r#"{"transparency":{"fill":{"type":"0"},"uniformTransparency":"0.4"}}"#,
            r#"{"transparency":{"fill":{"type":"10"},"startTransparency":"0","endTransparency":"1"}}"#,
            r#"{"transparency":{}}"#,
            r#"{"fill":{}}"#,
            r#"{"transparency":{"fill":{"type":"2","primaryColor":"CMYK,USER,0,0,0,0"}}}"#,
        ] {
            assert!(object_transparency_mask(other).is_none(), "{other}");
        }
        assert_eq!(object_opacity("not json"), None);
        let o = object_opacity(r#"{"transparency":{"uniformTransparency":"7"}}"#);
        assert_eq!(o, Some(0.0));
    }

    #[test]
    fn style_string_weights_are_style_codes() {
        let latin = |inner: &str| parse_style_string(&format!(r#"{{"latin":{{{inner}}}}}"#));
        let s = latin(r#""weight":"64","italic":"0""#);
        assert_eq!((s.bold, s.italic), (Some(false), Some(false)));
        // 1024 is a 600 weight (a semibold face), 4096 a 700 one.
        assert_eq!(latin(r#""weight":"1024""#).bold, Some(true));
        assert_eq!(latin(r#""weight":"4096""#).bold, Some(true));
        // The weights the codes stand for.
        assert_eq!(latin(r#""weight":"64""#).weight, Some(400));
        assert_eq!(latin(r#""weight":"1024""#).weight, Some(600));
        assert_eq!(latin(r#""weight":"4096""#).weight, Some(700));
        assert_eq!(latin(r#""weight":"8192""#).weight, Some(700));
        assert_eq!(StyleFlags(0x10).weight(), Some(300));
        assert_eq!(StyleFlags(0x2_0000).weight(), Some(900));
        assert_eq!(StyleFlags(1 << 18).weight(), None);
        // An odd exponent is the italic of a weight.
        let s = latin(r#""weight":"8192""#);
        assert_eq!((s.bold, s.italic), (Some(true), Some(true)));
        assert_eq!(latin(r#""weight":"128""#).italic, Some(true));
        // CSS weights and words still read.
        assert_eq!(latin(r#""weight":700"#).bold, Some(true));
        assert_eq!(latin(r#""weight":"400""#).bold, Some(false));
        assert_eq!(latin(r#""fontWeight":"bold""#).bold, Some(true));
        // Italic, underline and strikeout written as "1" or "0".
        let s = latin(r#""italic":"1","underline":"1","strikeout":"0","overline":"1""#);
        assert_eq!(s.italic, Some(true));
        assert_eq!(s.underline, Some(tracedraw_core::LineStyle::SingleThin));
        assert_eq!(s.strikethrough, Some(tracedraw_core::LineStyle::None));
        assert_eq!(s.outl_id, None);
        // Line kinds and the character position (#5579).
        use tracedraw_core::{LineStyle as L, TextPosition as P};
        for (code, kind) in [
            ("2", L::SingleThinWord),
            ("5", L::DoubleThin),
            ("6", L::DoubleThinWord),
        ] {
            let s = latin(&format!(r#""strikeout":"{code}","underline":"{code}""#));
            assert_eq!((s.strikethrough, s.underline), (Some(kind), Some(kind)));
            assert_eq!(line_style_code(kind).to_string(), code);
        }
        assert_eq!(latin(r#""script":"1""#).position, Some(P::Superscript));
        assert_eq!(latin(r#""script":"2""#).position, Some(P::Subscript));
        assert_eq!(latin(r#""script":"0""#).position, Some(P::Normal));
        assert_eq!(latin(r#""size":"1""#).position, None);
    }

    /// #5578: a version 27 file's lines kerned by -20 % and +30 % of
    /// the space, set in all capitals, small capitals, small capitals
    /// from capitals and titling capitals.
    #[test]
    fn range_kerning_and_capitals_come_from_the_records_and_styles() {
        // The first word and the third byte of the records.
        assert!((range_kern(0xff80, 0x01) + 0.2).abs() < 1e-12);
        assert!((range_kern(0xff80, 0x03) + 0.2).abs() < 1e-12);
        assert!((range_kern(0x00c0, 0x02) - 0.3).abs() < 1e-12);
        // The wide flag and the record number are no kerning.
        assert_eq!(range_kern(0x0001, 0x04), 0.0);
        for share in [-0.2, 0.3, 0.0, -1.0, 2.5] {
            let raw = range_kern_raw(share);
            assert_eq!(raw & 1, 0);
            let back = range_kern(raw as u16, (raw >> 16) as u8);
            assert!((back - share).abs() < 1.0 / 320.0, "{share} {back}");
        }
        let character = |inner: &str| {
            parse_style_string(&format!(
                r#"{{"character":{{{inner}"latin":{{"effect":"0","font":"Arial"}}}}}}"#
            ))
        };
        let plain = character("");
        assert_eq!((plain.caps, plain.caps_features.clone()), (Some(0), None));
        let all = parse_style_string(r#"{"character":{"latin":{"effect":"2"}}}"#);
        assert_eq!(all.caps, Some(2));
        let small = character(r#""smcp":"1","titl":"0","#);
        assert_eq!(small.caps_features, Some(vec!["smcp"]));
        let from_caps = character(r#""c2sc":"1","#);
        assert_eq!(from_caps.caps_features, Some(vec!["c2sc"]));
        // A record naming none keeps the paragraph's.
        let over = RunStyle::default().over(&small);
        assert_eq!(over.caps_features, Some(vec!["smcp"]));
        // One naming a font of its own and none of them goes without
        // (#6562); one naming them keeps its own.
        let other_font = parse_style_string(r#"{"character":{"latin":{"font":"Calibri"}}}"#);
        assert_eq!(other_font.over(&small).caps_features, None);
        assert_eq!(small.over(&plain).caps_features, Some(vec!["smcp"]));
    }

    #[test]
    fn line_breaks_become_newlines() {
        assert_eq!(line_breaks("Fazendo\rum bolo"), "Fazendo\num bolo");
        assert_eq!(
            line_breaks("a\r\nb\u{2028}c\u{2029}d\u{0B}e"),
            "a\nb\u{2028}c\nd\ne"
        );
        assert_eq!(line_breaks("plain"), "plain");
        assert_eq!(soft_line_breaks("a\rb\r\nc"), "a\u{2028}b\r\nc");
        assert_eq!(soft_line_breaks("plain"), "plain");
    }

    /// #1238: version 27 style strings hold the axes of a variable font
    /// in `font_axes` after `font`; read as a font name it replaced the
    /// real one, so the text was drawn with a substitute and the missing
    /// fonts box named the axes.
    #[test]
    fn font_axes_are_not_a_font_name() {
        for axes in [
            "<10>2003265652<29>2003265652 0 400 200 700 400 ",
            "",
            "7",
            "<",
        ] {
            let s = parse_style_string(&format!(
                r#"{{"character":{{"latin":{{"charset":"0","font":"Example Serif","font_axes":"{axes}","italic":"0","size":"136823"}}}}}}"#
            ));
            assert_eq!(s.family.as_deref(), Some("Example Serif"), "{axes:?}");
            assert_eq!(s.font_id, None, "{axes:?}");
        }
    }

    /// #6364: the axes set on a text in a variable font are read from
    /// `font_axes`, each entry's flag, value, minimum, maximum and
    /// default: the width at 87.5 is kept, the weight at its default
    /// 400 is left out.
    #[test]
    fn font_axes_give_the_values_set_on_the_text() {
        let s = parse_style_string(
            r#"{"character":{"latin":{"font":"Bahnschrift","font_axes":"<10>2003072104<29>2003072104 0 87.5 75 100 100 <10>2003265652<29>2003265652 0 400 300 700 400 ","size":"136823"}}}"#,
        );
        assert_eq!(s.family.as_deref(), Some("Bahnschrift"));
        assert_eq!(s.font_axes, Some(vec![("wdth".to_string(), 87.5)]));
        assert_eq!(
            font_axes("<10>2003265652<29>2003265652 0 650 300 700 400 "),
            vec![("wght".to_string(), 650.0)]
        );
        for odd in ["", "7", "<", "<10>x<29>y 0 1", "<10>2003265652<29>2003265652 0"] {
            assert!(font_axes(odd).is_empty(), "{odd:?}");
        }
    }

    #[test]
    fn style_string_json_and_key_value_forms() {
        let s = parse_style_string(
            r#"{"character":{"font":7,"size":304800,"fill":12},"paragraph":{"justify":"2"}}"#,
        );
        assert_eq!(s.font_id, Some(7));
        assert!((s.size_pt.unwrap() - 86.4).abs() < 1e-6);
        assert_eq!(s.fill_id, Some(12));
        // "justify" 2 centres, as in the style table.
        assert_eq!(s.align, Some(2));
        let align =
            |j: &str| parse_style_string(&format!(r#"{{"paragraph":{{"justify":"{j}"}}}}"#)).align;
        assert_eq!(align("0"), Some(1));
        assert_eq!(align("1"), Some(1));
        assert_eq!(align("2"), Some(2));
        assert_eq!(align("3"), Some(3));
        assert_eq!(align("4"), Some(4));
        assert_eq!(align("9"), None);
        let s = parse_style_string("font-family:Times New Roman;font-size:12;font-weight:bold");
        assert_eq!(s.family.as_deref(), Some("Times New Roman"));
        assert_eq!(s.size_pt, Some(12.0));
        assert_eq!(s.bold, Some(true));
        assert_eq!(parse_style_string("").size_pt, None);
        assert_eq!(parse_style_string("{broken").size_pt, None);
    }

    /// A Latin font in its vertical form (`@`) gives the East Asian font
    /// of the run the `@` too, as the ideographs of a version 22 column
    /// of #3217 are set in faces named without it under an `@` Latin face.
    #[test]
    fn a_vertical_latin_font_makes_the_east_asian_one_vertical() {
        for (east, read) in [
            ("站酷文艺体", "@站酷文艺体"),
            ("Arial", "@Arial"),
            ("@宋体", "@宋体"),
        ] {
            let s = parse_style_string(&format!(
                r#"{{"character":{{"latin":{{"font":"@站酷文艺体"}},"farEast":{{"font":"{east}"}}}}}}"#
            ));
            assert_eq!(s.for_east_asian().family.as_deref(), Some(read), "{east}");
        }
        // Under a horizontal Latin face the East Asian one stays as named.
        let s = parse_style_string(
            r#"{"character":{"latin":{"font":"Arial"},"farEast":{"font":"SimSun"}}}"#,
        );
        assert_eq!(s.for_east_asian().family.as_deref(), Some("SimSun"));
    }

    #[test]
    fn split_scripts_cuts_east_asian_runs() {
        assert!(is_east_asian('荣') && is_east_asian('〇') && is_east_asian('ア'));
        assert!(!is_east_asian('A') && !is_east_asian('é') && !is_east_asian('5'));
        let (l, a) = (Script::Latin, Script::EastAsian);
        assert_eq!(
            split_scripts("Ab 荣誉, 250g铜版纸\n", true, false),
            vec![
                ("Ab ".to_string(), l),
                ("荣誉, ".to_string(), a),
                ("250g".to_string(), l),
                ("铜版纸\n".to_string(), a),
            ]
        );
        // Neutral characters at the start go with the first run.
        assert_eq!(
            split_scripts(" 在", true, false),
            vec![(" 在".to_string(), a)]
        );
        assert_eq!(
            split_scripts(" \n", true, false),
            vec![(" \n".to_string(), l)]
        );
        assert!(split_scripts("", true, false).is_empty());
    }

    #[test]
    fn style_string_far_east_section_is_the_east_asian_font() {
        let s = parse_style_string(
            r#"{"character":{"latin":{"font":"Arial","size":"42333"},"farEast":{"font":"Script Han","size":"190500","weight":"4096"}}}"#,
        );
        assert_eq!(s.family.as_deref(), Some("Arial"));
        let a = s.asian.as_ref().expect("far east font");
        assert_eq!(a.family.as_deref(), Some("Script Han"));
        assert!(a.differs_from(&s));
        let ea = s.for_east_asian();
        assert_eq!(ea.family.as_deref(), Some("Script Han"));
        assert!((ea.size_pt.unwrap() - 54.0).abs() < 1e-3);
        assert_eq!(ea.bold, Some(true));
        assert!(ea.asian.is_none());
        // A run naming its own font sets it for every script; one that
        // only changes the size keeps the East Asian font at that size.
        let own = RunStyle {
            family: Some("Verdana".into()),
            ..RunStyle::default()
        };
        assert!(own.over(&s).asian.is_none());
        let sized = RunStyle {
            size_pt: Some(20.0),
            ..RunStyle::default()
        };
        let o = sized.over(&s);
        assert_eq!(o.asian.as_ref().and_then(|a| a.size_pt), Some(20.0));
        assert_eq!(
            o.asian.as_ref().and_then(|a| a.family.clone()).as_deref(),
            Some("Script Han")
        );
        // Alike settings in both sections make no second run.
        let same = parse_style_string(
            r#"{"character":{"latin":{"font":"Arial","size":"42333"},"farEast":{"font":"Arial","size":"42333"}}}"#,
        );
        assert!(!same.asian.as_ref().unwrap().differs_from(&same));
    }

    /// #2886: the `RTL` section of a style string is the font of the
    /// Arabic, Persian and Hebrew letters; a run changing only the size
    /// keeps it at that size; the joiners and direction marks between
    /// letters stay in their word's run.
    #[test]
    fn style_string_rtl_section_is_the_right_to_left_font() {
        let s = parse_style_string(
            r#"{"character":{"RTL":{"font":"IRNazanin","size":"543325"},"latin":{"font":"Arial","size":"84667"}}}"#,
        );
        assert_eq!(s.family.as_deref(), Some("Arial"));
        let r = s.rtl.as_ref().expect("right-to-left font");
        assert_eq!(r.family.as_deref(), Some("IRNazanin"));
        assert!(r.differs_from(&s));
        let rs = s.for_rtl();
        assert_eq!(rs.family.as_deref(), Some("IRNazanin"));
        assert!(
            (rs.size_pt.unwrap() - 154.0).abs() < 0.1,
            "{:?}",
            rs.size_pt
        );
        assert!(rs.rtl.is_none());
        let sized = RunStyle {
            size_pt: Some(20.0),
            ..RunStyle::default()
        };
        assert_eq!(sized.over(&s).rtl.and_then(|r| r.size_pt), Some(20.0));
        assert!(is_rtl_script('ب') && is_rtl_script('ש') && is_rtl_script('ﻻ'));
        assert!(!is_rtl_script('A') && !is_rtl_script('5') && !is_rtl_script('荣'));
        let (l, r) = (Script::Latin, Script::Rtl);
        assert_eq!(
            split_scripts("Ab می\u{200c}بینید 12", false, true),
            vec![
                ("Ab ".to_string(), l),
                ("می\u{200c}بینید ".to_string(), r),
                ("12".to_string(), l),
            ]
        );
        // East Asian letters are cut off only when asked for.
        assert_eq!(
            split_scripts("荣ب", false, true),
            vec![("荣".to_string(), l), ("ب".to_string(), r)]
        );
    }

    #[test]
    fn split_runs_covers_the_whole_text() {
        let styles = vec![
            (2usize, RunStyle::default()),
            (
                1usize,
                RunStyle {
                    bold: Some(true),
                    ..RunStyle::default()
                },
            ),
        ];
        let runs = split_runs("abcd", &styles);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "ab");
        assert_eq!(runs[1].text, "cd");
        assert_eq!(split_runs("xyz", &[]).len(), 1);
    }

    /// A version 15 artistic text record (frame layout, one frame, one
    /// paragraph) with three styles: a locale only, 8 pt, and 8 pt with
    /// the flag byte of fl3 0x20 (`block` set or not); `index` numbers
    /// each letter's style in its record.
    fn txsm15(text: &str, index: &[u8], block: bool) -> Vec<u8> {
        let mut d = vec![0xff; 4];
        d.extend_from_slice(&[0; 33]);
        d.extend_from_slice(&1u32.to_le_bytes()); // frames
        d.extend_from_slice(&7u32.to_le_bytes()); // frame id
        d.extend_from_slice(&[0; 48]); // matrix
        d.extend_from_slice(&0u32.to_le_bytes()); // not on a path
        d.extend_from_slice(&[0; 8 + 4]);
        d.extend_from_slice(&1u32.to_le_bytes()); // paragraphs
        d.extend_from_slice(&9u32.to_le_bytes()); // style id
        d.extend_from_slice(&[0, 0]);
        d.extend_from_slice(&3u32.to_le_bytes()); // styles
                                                  // Lengths that do not add up to the text, as in the file.
        d.extend_from_slice(&[0x21, 0, 0, 0x08]);
        d.extend_from_slice(&3u32.to_le_bytes());
        d.extend_from_slice(&[b'C', 0, b'S', 0, b'Y', 0]);
        let size = 28222i32.to_le_bytes(); // 8 pt
        d.extend_from_slice(&[0x21, 0, 0x04, 0]);
        d.extend_from_slice(&size);
        d.extend_from_slice(&[3, 0, 0x04, 0x20]);
        d.extend_from_slice(&size);
        if block {
            d.push(1);
            d.extend_from_slice(&[0xab; 52]);
        } else {
            d.push(0);
        }
        d.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for i in index {
            d.extend_from_slice(&[0, 0, i << 1, 0, 0, 0, 0, 0]);
        }
        d.extend_from_slice(&(text.len() as u32).to_le_bytes());
        d.extend_from_slice(text.as_bytes());
        d.push(0); // no path
        d
    }

    #[test]
    fn version_15_letters_take_the_style_their_records_number() {
        let index = [0, 0, 0, 0, 2, 2, 2, 1, 1, 1];
        for block in [false, true] {
            let mut warnings = Vec::new();
            let t = read_txsm(&txsm15("MASS 941kg", &index, block), 15, 0, &mut |w| {
                warnings.push(w)
            })
            .expect("txsm");
            assert!(warnings.is_empty(), "{warnings:?}");
            let runs: Vec<(&str, Option<f64>)> = t.paragraphs[0]
                .runs
                .iter()
                .map(|r| {
                    (
                        r.text.as_str(),
                        r.style.size_pt.map(|p| (p * 10.0).round() / 10.0),
                    )
                })
                .collect();
            assert_eq!(
                runs,
                [("MASS", None), (" 94", Some(8.0)), ("1kg", Some(8.0))],
                "block {block}"
            );
        }
        // With every record naming style 0 the lengths still cut the runs.
        let t =
            read_txsm(&txsm15("MASS 941kg", &[0; 10], false), 15, 0, &mut |_| {}).expect("txsm");
        assert_eq!(t.paragraphs[0].runs[0].text.len(), 10);
    }

    /// A version 8 text record (frame layout, one frame, one paragraph)
    /// with a base style over every letter and a second style naming font
    /// 7 in character set 2; `index` numbers each letter's style.
    fn txsm8(text: &[u8], index: &[u8]) -> Vec<u8> {
        let mut d = vec![0xff; 4];
        d.extend_from_slice(&[0; 32]);
        d.extend_from_slice(&1u32.to_le_bytes()); // frames
        d.extend_from_slice(&7u32.to_le_bytes()); // frame id
        d.extend_from_slice(&[0; 48]); // matrix
        d.extend_from_slice(&0u32.to_le_bytes()); // not on a path
        d.extend_from_slice(&1u32.to_le_bytes()); // paragraphs
        d.extend_from_slice(&9u32.to_le_bytes()); // style id
        d.push(0);
        d.extend_from_slice(&2u32.to_le_bytes()); // styles
        d.extend_from_slice(&[text.len() as u8, 0, 0, 0]);
        d.extend_from_slice(&[1, 0, 0x05, 0, 7, 0, 2, 0]);
        d.extend_from_slice(&28222i32.to_le_bytes()); // 8 pt
        d.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for i in index {
            d.extend_from_slice(&[0, 0, i << 1, 0]);
        }
        d.extend_from_slice(text);
        d.push(0); // no path
        d
    }

    /// A version 8 paragraph text whose frames take `frame_bytes`.
    fn txsm8_frames(text: &[u8], frame_bytes: usize) -> Vec<u8> {
        let mut d = vec![0; 4]; // not a frame
        d.extend_from_slice(&[0; 32]);
        d.extend_from_slice(&1u32.to_le_bytes()); // frames
        d.extend_from_slice(&7u32.to_le_bytes()); // frame id
        d.extend_from_slice(&[0; 48]); // matrix
        d.extend_from_slice(&0u32.to_le_bytes()); // not on a path
        d.extend_from_slice(&vec![0; frame_bytes]);
        d.extend_from_slice(&1u32.to_le_bytes()); // paragraphs
        d.extend_from_slice(&9u32.to_le_bytes()); // style id
        d.push(0);
        d.extend_from_slice(&1u32.to_le_bytes()); // styles
        d.extend_from_slice(&[text.len() as u8, 0, 0, 0]);
        d.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for _ in text {
            d.extend_from_slice(&[0, 0, 0, 0]);
        }
        d.extend_from_slice(text);
        d.push(0); // no path
        d
    }

    /// Version 8 text frames of 32 bytes (800) and of 34 (the
    /// bidirectional 801) are both read.
    #[test]
    fn version_8_frames_of_either_layout() {
        for bytes in [32, 34] {
            let mut notes = Vec::new();
            let t = read_txsm(&txsm8_frames(b"Lorem", bytes), 8, 0, &mut |w| notes.push(w))
                .expect("txsm");
            assert!(notes.is_empty(), "{bytes}: {notes:?}");
            assert_eq!(t.paragraphs[0].runs[0].text, "Lorem", "{bytes}");
        }
    }

    #[test]
    fn version_8_letters_take_the_style_their_records_number() {
        let t =
            read_txsm(&txsm8(b"x\xc4y", &[0, 1, 0]), 8, 0, &mut |w| panic!("{w}")).expect("txsm");
        let runs: Vec<(&str, Option<u16>)> = t.paragraphs[0]
            .runs
            .iter()
            .map(|r| (r.text.as_str(), r.style.font_id))
            .collect();
        assert_eq!(runs, [("x", None), ("\u{c4}", Some(7)), ("y", None)]);
        // Records that all name style 0 leave the lengths to cut the runs.
        let t = read_txsm(&txsm8(b"x\xc4y", &[0, 0, 0]), 8, 0, &mut |_| {}).expect("txsm");
        assert_eq!(t.paragraphs[0].runs[0].text, "x\u{c4}y");
    }

    /// A version 24 artistic text whose second style record is a print
    /// merge field (bit 3 of its third word), as in the file of #2969.
    fn txsm24_merge_field(field: &str, text: &[u8]) -> Vec<u8> {
        fn style(b: &mut Vec<u8>, s: &str) {
            b.extend_from_slice(&(s.len() as u32).to_le_bytes());
            b.extend_from_slice(s.as_bytes());
        }
        fn utf16(b: &mut Vec<u8>, s: &str) {
            for u in s.encode_utf16() {
                b.extend_from_slice(&u.to_le_bytes());
            }
        }
        let mut b = Vec::new();
        b.extend_from_slice(&u32::MAX.to_le_bytes()); // frame layout
        b.extend_from_slice(&[0; 32]);
        b.extend_from_slice(&1800u16.to_le_bytes());
        b.extend_from_slice(&[0; 3]);
        b.extend_from_slice(&1u32.to_le_bytes()); // one frame
        b.extend_from_slice(&32u32.to_le_bytes());
        b.extend_from_slice(&[0; 48]);
        b.extend_from_slice(&0u32.to_le_bytes()); // not on a path
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(&1u32.to_le_bytes()); // one paragraph
        b.extend_from_slice(&13u32.to_le_bytes());
        b.extend_from_slice(&[0, 0]);
        style(
            &mut b,
            r#"{"character":{"latin":{"font":"Arial","size":"12700"}}}"#,
        );
        b.extend_from_slice(&2u32.to_le_bytes()); // two records
        for (st, merge) in [([7u16, 0, 0x04], false), ([1, 0x3fff, 0x1c], true)] {
            for w in st {
                b.extend_from_slice(&w.to_le_bytes());
            }
            b.extend_from_slice(&3u32.to_le_bytes());
            utf16(&mut b, "PTB");
            if merge {
                b.extend_from_slice(&0u16.to_le_bytes());
                b.extend_from_slice(&(field.len() as u16).to_le_bytes());
                utf16(&mut b, field);
                style(&mut b, r#"{"character":{"latin":{"font":"Gabriola"}}}"#);
            } else {
                style(&mut b, r#"{"character":{}}"#);
            }
        }
        b.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for _ in text {
            b.extend_from_slice(&[0, 0, 1 << 1, 0, 0, 0, 0, 0]);
        }
        b.extend_from_slice(&(text.len() as u32).to_le_bytes());
        b.extend_from_slice(text);
        b.push(0); // no letter positions
        b
    }

    #[test]
    fn version_24_text_of_a_print_merge_field_is_read() {
        let d = txsm24_merge_field("EVTI", b"\xa0<EVTI>");
        let t = read_txsm(&d, 24, 0, &mut |w| panic!("{w}")).expect("txsm");
        let runs: Vec<(&str, Option<&str>)> = t.paragraphs[0]
            .runs
            .iter()
            .map(|r| (r.text.as_str(), r.style.family.as_deref()))
            .collect();
        assert_eq!(runs, [("\u{a0}<EVTI>", Some("Gabriola"))]);
        // Field names of other lengths keep the records after them in step.
        let d = txsm24_merge_field("DS", b"\xa0<DS>");
        let t = read_txsm(&d, 24, 0, &mut |w| panic!("{w}")).expect("txsm");
        assert_eq!(t.paragraphs[0].runs[0].text, "\u{a0}<DS>");
        // A record cut inside the field name is not read past the end.
        for cut in 0..d.len() {
            let _ = read_txsm(&d[..cut], 24, 0, &mut |_| {});
        }
    }

    /// #4740: a version 22 caption whose own look is in Chinese (its plain
    /// record's language `CHC`) sets its Latin letters at the East Asian
    /// font's size, as the file's preview shows them; a run in English
    /// keeps the Latin size, and so does a whole text in English.
    #[test]
    fn letters_of_an_east_asian_language_run_take_the_east_asian_size() {
        fn style(b: &mut Vec<u8>, s: &str) {
            b.extend_from_slice(&(s.len() as u32).to_le_bytes());
            b.extend_from_slice(s.as_bytes());
        }
        fn txsm(own: &str, text: &[u8], marks: &[u8]) -> Vec<u8> {
            let mut b = Vec::new();
            b.extend_from_slice(&u32::MAX.to_le_bytes()); // frame layout
            b.extend_from_slice(&[0; 32]);
            b.extend_from_slice(&1800u16.to_le_bytes());
            b.extend_from_slice(&[0; 3]);
            b.extend_from_slice(&1u32.to_le_bytes()); // one frame
            b.extend_from_slice(&32u32.to_le_bytes());
            b.extend_from_slice(&[0; 48]);
            b.extend_from_slice(&0u32.to_le_bytes()); // not on a path
            b.extend_from_slice(&[0; 8]);
            b.extend_from_slice(&1u32.to_le_bytes()); // one paragraph
            b.extend_from_slice(&13u32.to_le_bytes());
            b.extend_from_slice(&[0, 0]);
            style(
                &mut b,
                r#"{"character":{"farEast":{"font":"Hei","size":"131025"},"latin":{"font":"Hei","size":"525004"}}}"#,
            );
            b.extend_from_slice(&2u32.to_le_bytes()); // two records
            for (st, locale, s) in [
                ([7u16, 0, 0x04], own, r#"{"character":{}}"#),
                ([2, 0x3fff, 0x14], "ENU", r#"{"character":{"latin":{"size":"131025"}}}"#),
            ] {
                for w in st {
                    b.extend_from_slice(&w.to_le_bytes());
                }
                b.extend_from_slice(&3u32.to_le_bytes());
                for u in locale.encode_utf16() {
                    b.extend_from_slice(&u.to_le_bytes());
                }
                style(&mut b, s);
            }
            b.extend_from_slice(&(marks.len() as u32).to_le_bytes());
            for m in marks {
                b.extend_from_slice(&[0, 0, m << 1, 0, 0, 0, 0, 0]);
            }
            b.extend_from_slice(&(text.len() as u32).to_le_bytes());
            b.extend_from_slice(text);
            b.push(0); // no letter positions
            b
        }
        let sizes = |own: &str| -> Vec<(String, f64)> {
            let d = txsm(own, b"3MMx25", &[0, 0, 0, 0, 1, 1]);
            let t = read_txsm(&d, 22, 0, &mut |w| panic!("{w}")).expect("txsm");
            t.paragraphs[0]
                .runs
                .iter()
                .map(|r| (r.text.clone(), (r.style.size_pt.unwrap_or(0.0) * 10.0).round() / 10.0))
                .collect()
        };
        assert_eq!(sizes("CHC"), [("3MMx25".to_string(), 37.1)]);
        assert_eq!(
            sizes("ENU"),
            [("3MMx".to_string(), 148.8), ("25".to_string(), 37.1)]
        );
        assert!(is_east_asian_locale("CHS") && is_east_asian_locale("JPN"));
        assert!(!is_east_asian_locale("ENU") && !is_east_asian_locale(""));
    }

    /// A version 18 artistic text whose second style record is a graphic
    /// placed in the line (bit 1 of its third word: a word, the graphic's
    /// byte count and its bytes before the locale), as the two texts of
    /// the file of #3181 hold one after their first letter. The text is
    /// read, the graphic left out with a warning.
    #[test]
    fn version_18_text_with_a_graphic_in_the_line_is_read() {
        fn style(b: &mut Vec<u8>, s: &str) {
            b.extend_from_slice(&(s.len() as u32).to_le_bytes());
            b.extend_from_slice(s.as_bytes());
        }
        let graphic = b"CMX3\x1b\0\0\0\x16\0\0\0Corel Binary Meta File\x01\0\0\0";
        let mut b = Vec::new();
        b.extend_from_slice(&1u32.to_le_bytes()); // frame layout
        b.extend_from_slice(&[0; 32]);
        b.extend_from_slice(&1700u16.to_le_bytes());
        b.extend_from_slice(&[0; 3]);
        b.extend_from_slice(&1u32.to_le_bytes()); // one frame
        b.extend_from_slice(&32u32.to_le_bytes());
        b.extend_from_slice(&[0; 48]);
        b.extend_from_slice(&0u32.to_le_bytes()); // not on a path
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(&1u32.to_le_bytes()); // one paragraph
        b.extend_from_slice(&66u32.to_le_bytes());
        b.extend_from_slice(&[0, 0]);
        style(
            &mut b,
            r#"{"character":{"latin":{"font":"Arial","size":"12700"}}}"#,
        );
        b.extend_from_slice(&2u32.to_le_bytes()); // two records
        for (st, picture) in [([6u16, 0, 0x04], false), ([1, 0x3fff, 0x06], true)] {
            for w in st {
                b.extend_from_slice(&w.to_le_bytes());
            }
            if picture {
                b.extend_from_slice(&0u16.to_le_bytes());
                b.extend_from_slice(&(graphic.len() as u32).to_le_bytes());
                b.extend_from_slice(graphic);
            }
            b.extend_from_slice(&3u32.to_le_bytes());
            for u in "ENS".encode_utf16() {
                b.extend_from_slice(&u.to_le_bytes());
            }
            if picture {
                style(&mut b, r#"{"character":{"latin":{"font":"Gabriola"}}}"#);
            } else {
                style(&mut b, r#"{"character":{}}"#);
            }
        }
        let text = b"G\xa0rass";
        b.extend_from_slice(&(text.len() as u32).to_le_bytes());
        for k in 0..text.len() {
            let idx = if k == 1 { 1u8 } else { 0 };
            b.extend_from_slice(&[0, 0, idx << 1, 0, 0, 0, 0, 0]);
        }
        b.extend_from_slice(&(text.len() as u32).to_le_bytes());
        b.extend_from_slice(text);
        b.push(0); // no letter positions
        let mut warnings = Vec::new();
        let t = read_txsm(&b, 18, 0, &mut |w| warnings.push(w)).expect("txsm");
        let all: String = t.paragraphs[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(all, "G\u{a0}rass");
        assert_eq!(
            t.paragraphs[0].runs[1].style.family.as_deref(),
            Some("Gabriola")
        );
        assert!(
            warnings.iter().any(|w| w.contains("graphic")),
            "{warnings:?}"
        );
        // A record cut inside the graphic is not read past the end.
        for cut in 0..b.len() {
            let _ = read_txsm(&b[..cut], 18, 0, &mut |_| {});
        }
    }
    /// #5502: an object's outline place comes from `outline.justification`
    /// of its style string; a string naming none gives none.
    #[test]
    fn an_objects_outline_place_is_in_its_style_string() {
        use tracedraw_core::OutlinePosition;
        let st = |j: &str| format!(r#"{{"fill":{{}},"outline":{{"behindFill":"1","justification":"{j}","width":"25000"}},"transparency":{{}}}}"#);
        assert_eq!(object_outline_position(&st("1")), Some(OutlinePosition::Inside));
        assert_eq!(object_outline_position(&st("2")), Some(OutlinePosition::Outside));
        assert_eq!(object_outline_position(&st("0")), Some(OutlinePosition::Center));
        assert_eq!(object_outline_position(r#"{"outline":{"width":"100"}}"#), None);
    }

}
