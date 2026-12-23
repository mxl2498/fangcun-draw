//! The Palette Generator panel's work (#4564): a palette of 3 to 10
//! colours worked out from a base colour by a harmony rule, colours
//! locked to keep them while the rest are generated again (Space or
//! Generate picks a new harmonious palette at random), the whole
//! palette's hue, saturation and lightness moved together (which keeps
//! the harmony) or one colour changed alone, and a gallery of saved
//! palettes with names, tags and collections, kept between sessions.
//!
//! A palette goes to the drawing in several ways: onto the selected
//! objects (the lightest colour on the largest object, the darkest on
//! text, the others in between), into the document palette, as a palette
//! of the Palettes list, as a harmony of colour styles (objects then
//! follow a later change), or to a palette file (.gpl, .ase, .tdpal) or
//! a list of hex values on the clipboard. See
//! `docs/behavior/palette-generator.md`.

use crate::app::App;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use tracedraw_core::{Color, Command, ShapeKind};

/// The fewest and most colours of a palette.
pub const MIN_COLORS: usize = 3;
pub const MAX_COLORS: usize = 10;

/// The rules a palette is worked out by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Monochromatic,
    #[default]
    Analogous,
    Complementary,
    SplitComplementary,
    Triadic,
    /// Two complementary pairs 60° apart (a rectangle on the wheel).
    TetradicRectangle,
    /// Four hues 90° apart.
    TetradicSquare,
    /// Two neighbouring hues and their complements.
    DoubleComplementary,
    /// The base's own family from very light to nearly black (#5585):
    /// pastel tints, the full colour, then deeper and darker shades.
    Shades,
}

impl Rule {
    pub const ALL: [Rule; 9] = [
        Rule::Monochromatic,
        Rule::Analogous,
        Rule::Complementary,
        Rule::SplitComplementary,
        Rule::Triadic,
        Rule::TetradicRectangle,
        Rule::TetradicSquare,
        Rule::DoubleComplementary,
        Rule::Shades,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Rule::Monochromatic => "harmony.monochromatic",
            Rule::Analogous => "harmony.analogous",
            Rule::Complementary => "harmony.complementary",
            Rule::SplitComplementary => "harmony.split_complementary",
            Rule::Triadic => "harmony.triadic",
            Rule::TetradicRectangle => "palgen.rule_rectangle",
            Rule::TetradicSquare => "palgen.rule_square",
            Rule::DoubleComplementary => "palgen.rule_double",
            Rule::Shades => "palgen.rule_shades",
        }
    }

    /// The hue turns of the rule's main colours from the base, degrees.
    pub(crate) fn hues(self) -> &'static [f64] {
        match self {
            Rule::Monochromatic | Rule::Shades => &[0.0],
            Rule::Analogous => &[0.0, -30.0, 30.0, -60.0, 60.0],
            Rule::Complementary => &[0.0, 180.0],
            Rule::SplitComplementary => &[0.0, 150.0, 210.0],
            Rule::Triadic => &[0.0, 120.0, 240.0],
            Rule::TetradicRectangle => &[0.0, 60.0, 180.0, 240.0],
            Rule::TetradicSquare => &[0.0, 90.0, 180.0, 270.0],
            Rule::DoubleComplementary => &[0.0, 30.0, 180.0, 210.0],
        }
    }
}

/// The colours a drag of the Whole Palette sliders began with
/// ([`Generator::baseline`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Baseline {
    colors: Vec<Color>,
    base: Color,
}

/// The hue, saturation and lightness the This Color sliders show for
/// `c`: those last set there (`kept`) while they still give this colour,
/// else the colour's own (#5710). A colour taken to grey, white or black
/// has no hue or saturation of its own, so the sliders jumped to zero
/// and the way back gave another colour.
pub fn hsl_for_sliders(c: Color, kept: Option<(f64, f64, f64)>) -> (f64, f64, f64) {
    match kept {
        Some((h, s, l)) if from_hsl(h, s, l) == c => (h, s, l),
        _ => to_hsl(c),
    }
}

/// HSL of a colour: hue 0..360, saturation and lightness 0..1.
pub fn to_hsl(c: Color) -> (f64, f64, f64) {
    let [r, g, b] = c.to_rgb_f32();
    let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-9);
    let h = if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

/// The RGB colour of an HSL triple.
pub fn from_hsl(h: f64, s: f64, l: f64) -> Color {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::Rgb {
        r: (r + m) as f32,
        g: (g + m) as f32,
        b: (b + m) as f32,
    }
}

/// The palette of `n` colours (3 to 10) rule `rule` makes from `base`.
/// The rule's hues come first (the base first of all); more colours are
/// lighter and darker steps of them, so every colour keeps to the
/// rule's hues.
pub fn generate(base: Color, rule: Rule, n: usize) -> Vec<Color> {
    let n = n.clamp(MIN_COLORS, MAX_COLORS);
    let (h, s, l) = to_hsl(base);
    if rule == Rule::Shades {
        return shades(base, n);
    }
    if rule == Rule::Monochromatic {
        // Lightness steps round the base's, from dark to light, with the
        // base itself among them.
        let lo = (l - 0.35).max(0.08);
        let hi = (l + 0.35).min(0.95);
        let mut out: Vec<Color> = (0..n)
            .map(|i| {
                let t = i as f64 / (n - 1) as f64;
                let li = lo + (hi - lo) * t;
                // Lighter steps a little less saturated, as tints are.
                from_hsl(h, (s * (1.0 - 0.3 * t)).clamp(0.0, 1.0), li)
            })
            .collect();
        let nearest = (0..n)
            .min_by(|a, b| {
                let la = to_hsl(out[*a]).2;
                let lb = to_hsl(out[*b]).2;
                (la - l).abs().total_cmp(&(lb - l).abs())
            })
            .unwrap_or(0);
        out[nearest] = base;
        return out;
    }
    let hues = rule.hues();
    let mut out = Vec::with_capacity(n);
    // Steps of lightness for the second, third ... round of hues.
    let steps = [0.0, 0.22, -0.22, 0.38, -0.38];
    'outer: for (round, dl) in steps.iter().enumerate() {
        for (k, dh) in hues.iter().enumerate() {
            if out.len() >= n {
                break 'outer;
            }
            if round == 0 && k == 0 {
                out.push(base);
                continue;
            }
            let li = (l + dl).clamp(0.08, 0.95);
            // The later rounds soften the saturation a little.
            let si = (s * (1.0 - 0.15 * round as f64)).clamp(0.0, 1.0);
            out.push(from_hsl(h + dh, si, li));
        }
    }
    out
}

/// `n` colours of `base`'s family, lightest first (#5585): from a tint
/// near white through pastel and soft steps, the colour itself at full
/// strength, to deep, wine-dark and near-black shades. A grey base gives
/// greys.
pub fn shades(base: Color, n: usize) -> Vec<Color> {
    let n = n.clamp(MIN_COLORS, MAX_COLORS);
    let (h, s, l) = to_hsl(base);
    let mut out: Vec<Color> = (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            // Lightness from 0.96 down to 0.08.
            let li = 0.96 - 0.88 * t;
            // Saturation fullest round the middle, softer for the pale
            // tints and a little for the darkest shades.
            let sat = if li > 0.5 {
                s * (0.55 + 0.45 * (0.96 - li) / 0.46)
            } else {
                s * (0.75 + 0.25 * (li - 0.08) / 0.42)
            };
            from_hsl(h, sat.clamp(0.0, 1.0), li)
        })
        .collect();
    // The base itself takes the step nearest its lightness.
    if let Some(k) = (0..n).min_by(|a, b| {
        let la = to_hsl(out[*a]).2;
        let lb = to_hsl(out[*b]).2;
        (la - l).abs().total_cmp(&(lb - l).abs())
    }) {
        out[k] = base;
    }
    out
}

/// How the Palette Generator writes each colour's code (#5585): one
/// form at a time, under each swatch and for Copy Codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodeFormat {
    #[default]
    Hex,
    Rgb,
    Cmyk,
    Hsl,
    Lab,
}

impl CodeFormat {
    pub const ALL: [CodeFormat; 5] =
        [CodeFormat::Hex, CodeFormat::Rgb, CodeFormat::Cmyk, CodeFormat::Hsl, CodeFormat::Lab];

    pub fn name(self) -> &'static str {
        match self {
            CodeFormat::Hex => "HEX",
            CodeFormat::Rgb => "RGB",
            CodeFormat::Cmyk => "CMYK",
            CodeFormat::Hsl => "HSL",
            CodeFormat::Lab => "Lab",
        }
    }

    /// `c` written this way: "#FF0000", "RGB (255, 0, 0)", "C0 M100 Y100
    /// K0" (the CMYK the colour settings give), "HSL (0°, 100%, 50%)",
    /// "Lab (53, 80, 67)". A CMYK or spot colour keeps its own inks.
    pub fn code(self, c: Color) -> String {
        match self {
            CodeFormat::Hex => c.to_hex().to_uppercase(),
            CodeFormat::Rgb => {
                let [r, g, b] = c.to_rgb8();
                format!("RGB ({r}, {g}, {b})")
            }
            CodeFormat::Cmyk => {
                let (cc, m, y, k) = match c {
                    Color::Cmyk { c, m, y, k } | Color::Spot { c, m, y, k, .. } => (c, m, y, k),
                    other => match other.convert_to("CMYK") {
                        Color::Cmyk { c, m, y, k } => (c, m, y, k),
                        _ => (0.0, 0.0, 0.0, 1.0),
                    },
                };
                let p = |v: f32| (v * 100.0).round() as i32;
                format!("C{} M{} Y{} K{}", p(cc), p(m), p(y), p(k))
            }
            CodeFormat::Hsl => {
                let (h, s, l) = to_hsl(c);
                format!("HSL ({:.0}°, {:.0}%, {:.0}%)", h, s * 100.0, l * 100.0)
            }
            CodeFormat::Lab => {
                let [r, g, b] = c.to_rgb_f32();
                let (l, a, bb) = tracedraw_core::color::rgb_to_lab(r, g, b);
                format!("Lab ({:.0}, {:.0}, {:.0})", l, a, bb)
            }
        }
    }
}

/// A value the expanded list of codes can show for each colour (#5585).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Hex,
    Rgb,
    /// Red, green and blue as 0 to 1.
    RgbUnit,
    Cmyk,
    Hsl,
    Hsb,
    Lab,
    Lch,
    OkLab,
    OkLch,
    /// The grey of the same lightness, 0 (black) to 100 %.
    Gray,
    /// Whether CMYK printing can give the colour.
    Gamut,
}

impl Detail {
    pub const ALL: [Detail; 12] = [
        Detail::Hex,
        Detail::Rgb,
        Detail::RgbUnit,
        Detail::Cmyk,
        Detail::Hsl,
        Detail::Hsb,
        Detail::Lab,
        Detail::Lch,
        Detail::OkLab,
        Detail::OkLch,
        Detail::Gray,
        Detail::Gamut,
    ];

    /// Its column title; Gray and Gamut by language key.
    pub fn name(self) -> &'static str {
        match self {
            Detail::Hex => "HEX",
            Detail::Rgb => "RGB",
            Detail::RgbUnit => "RGB 0-1",
            Detail::Cmyk => "CMYK",
            Detail::Hsl => "HSL",
            Detail::Hsb => "HSB",
            Detail::Lab => "Lab",
            Detail::Lch => "LCH",
            Detail::OkLab => "OKLab",
            Detail::OkLch => "OKLCH",
            Detail::Gray => "palgen.detail_gray",
            Detail::Gamut => "palgen.detail_gamut",
        }
    }

    /// `c` as this value, numbers only ("255, 0, 0"); Gamut gives "ok"
    /// or "!" (outside what CMYK printing gives).
    pub fn value(self, c: Color) -> String {
        let [r, g, b] = c.to_rgb_f32();
        let lch = |l: f32, a: f32, b: f32, scale: f32| {
            let h = b.atan2(a).to_degrees().rem_euclid(360.0);
            (l, a.hypot(b) * scale, h)
        };
        match self {
            Detail::Hex => c.to_hex().to_uppercase(),
            Detail::Rgb => {
                let [r, g, b] = c.to_rgb8();
                format!("{r}, {g}, {b}")
            }
            Detail::RgbUnit => format!("{r:.3}, {g:.3}, {b:.3}"),
            Detail::Cmyk => CodeFormat::Cmyk.code(c),
            Detail::Hsl => {
                let (h, s, l) = to_hsl(c);
                format!("{:.0}°, {:.0}%, {:.0}%", h, s * 100.0, l * 100.0)
            }
            Detail::Hsb => {
                let (h, s, v) = c.to_hsb();
                format!("{:.0}°, {:.0}%, {:.0}%", h, s * 100.0, v * 100.0)
            }
            Detail::Lab => {
                let (l, a, bb) = tracedraw_core::color::rgb_to_lab(r, g, b);
                format!("{l:.1}, {a:.1}, {bb:.1}")
            }
            Detail::Lch => {
                let (l, a, bb) = tracedraw_core::color::rgb_to_lab(r, g, b);
                let (l, c, h) = lch(l, a, bb, 1.0);
                format!("{l:.1}, {c:.1}, {h:.0}°")
            }
            Detail::OkLab => {
                let [l, a, bb] = c.to_oklab();
                format!("{l:.3}, {a:.3}, {bb:.3}")
            }
            Detail::OkLch => {
                let [l, a, bb] = c.to_oklab();
                let (l, c, h) = lch(l, a, bb, 1.0);
                format!("{l:.3}, {c:.3}, {h:.0}°")
            }
            Detail::Gray => {
                let (l, _, _) = tracedraw_core::color::rgb_to_lab(r, g, b);
                format!("{:.0}%", l.clamp(0.0, 100.0))
            }
            Detail::Gamut => {
                if c.in_cmyk_gamut(3.0) { "ok".into() } else { "!".into() }
            }
        }
    }
}

/// A random number source for Generate (splitmix64).
fn next(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// A saved palette of the gallery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedPalette {
    pub name: String,
    pub tags: Vec<String>,
    /// The collection (project) it is filed under; empty for none.
    pub collection: String,
    pub colors: Vec<Color>,
}

/// What each swatch of a chart put on the page carries under it (#5711).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwatchLabel {
    None,
    Hex,
    Values,
}

impl SwatchLabel {
    pub const ALL: [SwatchLabel; 3] = [SwatchLabel::None, SwatchLabel::Hex, SwatchLabel::Values];

    pub fn key(self) -> &'static str {
        match self {
            SwatchLabel::None => "palgen.chart_label_none",
            SwatchLabel::Hex => "palgen.chart_label_hex",
            SwatchLabel::Values => "palgen.chart_label_values",
        }
    }
}

/// Insert Swatches on Page (#5711): how the chart is laid out, in
/// millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct SwatchChart {
    /// Swatches across before the next row; 0 puts them all in one row.
    pub columns: usize,
    pub width: f64,
    pub height: f64,
    pub gap: f64,
    pub label: SwatchLabel,
}

impl Default for SwatchChart {
    fn default() -> Self {
        SwatchChart {
            columns: 0,
            width: 20.0,
            height: 20.0,
            gap: 4.0,
            label: SwatchLabel::Hex,
        }
    }
}

impl SwatchChart {
    /// The rectangle of swatch `i`, its top left corner at the origin.
    pub fn cell(&self, i: usize) -> tracedraw_core::geometry::Rect {
        let (w, h, gap) = self.sizes();
        let cols = self.columns.max(1);
        let (col, row) = if self.columns == 0 { (i, 0) } else { (i % cols, i / cols) };
        let x = col as f64 * (w + gap);
        let y = row as f64 * (h + gap + self.label_room());
        tracedraw_core::geometry::Rect::new(x, y, x + w, y + h)
    }

    /// Width, height and gap kept to sizes that print.
    fn sizes(&self) -> (f64, f64, f64) {
        let fix = |v: f64, lo: f64, d: f64| if v.is_finite() { v.clamp(lo, 1000.0) } else { d };
        (fix(self.width, 1.0, 20.0), fix(self.height, 1.0, 20.0), fix(self.gap, 0.0, 4.0))
    }

    /// The room a label takes under its swatch.
    pub fn label_room(&self) -> f64 {
        if self.label == SwatchLabel::None {
            0.0
        } else {
            self.label_size_pt() * 0.3528 * 1.6
        }
    }

    /// A label's size: small enough to stay under its swatch.
    pub fn label_size_pt(&self) -> f64 {
        (self.sizes().0 * 0.35).clamp(4.0, 10.0)
    }
}

/// The colour a chart swatch is painted with: a CMYK, spot or
/// registration colour stays as it is; the others come in the model
/// chosen for the drawing.
pub fn chart_color(c: Color, model: &'static str) -> Color {
    match c {
        Color::Cmyk { .. } | Color::Spot { .. } | Color::Registration => c,
        _ => c.convert_to(model),
    }
}

/// The generator's state while TraceDraw runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Generator {
    pub base: Color,
    pub rule: Rule,
    pub count: usize,
    /// The palette shown, `count` colours.
    pub colors: Vec<Color>,
    /// Colours kept as they are when the palette is generated again.
    pub locked: Vec<bool>,
    /// The colour chosen for its own sliders.
    pub current: usize,
    /// The colour model the palette is handed to the drawing in: "RGB",
    /// "CMYK", "HSL", "Lab".
    pub model: &'static str,
    pub seed: u64,
    /// The name and tags typed for Save, and the gallery's filter.
    pub name: String,
    pub tags: String,
    pub collection: String,
    pub filter: String,
    /// The hex list typed or pasted for Import.
    pub hex_text: String,
    /// Insert Swatches on Page's layout (#5711).
    pub chart: SwatchChart,
    /// The form each colour's code is shown and copied in (#5585).
    pub code: CodeFormat,
    /// The values the expanded list shows for each colour (#5585).
    pub details: Vec<Detail>,
    /// The base colour's code as typed (#5585).
    pub base_text: String,
    /// The palettes Generate made, oldest first, and the one shown
    /// (#5585, Back and Forward); at most [`HISTORY`] kept.
    pub history: Vec<(Color, Rule, Vec<Color>)>,
    pub history_at: usize,
}

/// How many generated palettes Back can go through.
pub const HISTORY: usize = 50;

impl Default for Generator {
    fn default() -> Self {
        let base = Color::rgb8(0x2A, 0x9D, 0x8F);
        let rule = Rule::Analogous;
        let count = 5;
        Generator {
            base,
            rule,
            count,
            colors: generate(base, rule, count),
            locked: vec![false; count],
            current: 0,
            model: "RGB",
            seed: 0x5EED,
            name: String::new(),
            tags: String::new(),
            collection: String::new(),
            filter: String::new(),
            hex_text: String::new(),
            chart: SwatchChart::default(),
            code: CodeFormat::Hex,
            details: vec![Detail::Hex, Detail::Rgb, Detail::Cmyk, Detail::Lab],
            base_text: String::new(),
            history: Vec::new(),
            history_at: 0,
        }
    }
}

impl Generator {
    /// The expanded list as text to paste in a spreadsheet: a title row,
    /// then a row per colour, the values chosen split by tabs (#5585).
    /// `title` turns a language key (Gray, Gamut) into its words.
    pub fn details_table(&self, title: &dyn Fn(&str) -> String) -> String {
        let mut out = self
            .details
            .iter()
            .map(|d| title(d.name()))
            .collect::<Vec<_>>()
            .join("\t");
        for c in &self.colors {
            out.push('\n');
            out.push_str(
                &self.details.iter().map(|d| d.value(*c)).collect::<Vec<_>>().join("\t"),
            );
        }
        out
    }

    /// The base colour set from a code typed: "#2a9d8f", "2A9D8F" or
    /// "rgb(42, 157, 143)" (#5585). False when the text is no colour.
    pub fn set_base_from_text(&mut self, text: &str) -> bool {
        let t = text.trim();
        let parsed = Color::from_hex(t).or_else(|| {
            let inner = t
                .trim_start_matches(|ch: char| ch.is_ascii_alphabetic() || ch == ' ')
                .trim_start_matches('(')
                .trim_end_matches(')');
            let v: Vec<u8> = inner
                .split(|ch: char| ch == ',' || ch.is_whitespace())
                .filter(|x| !x.is_empty())
                .map(|x| x.parse::<u8>())
                .collect::<Result<_, _>>()
                .ok()?;
            (v.len() == 3).then(|| Color::rgb8(v[0], v[1], v[2]))
        });
        match parsed {
            Some(c) => {
                self.base = c;
                self.regenerate();
                true
            }
            None => false,
        }
    }

    /// The palette worked out again from the base and rule; locked
    /// colours stay.
    pub fn regenerate(&mut self) {
        self.count = self.count.clamp(MIN_COLORS, MAX_COLORS);
        let fresh = generate(self.base, self.rule, self.count);
        self.locked.resize(self.count, false);
        let out = fresh
            .iter()
            .enumerate()
            .map(|(i, f)| match (self.locked[i], self.colors.get(i)) {
                (true, Some(c)) => *c,
                _ => *f,
            })
            .collect();
        self.colors = out;
        self.current = self.current.min(self.count - 1);
    }

    /// Generate (Space): a new base colour and rule picked at random (a
    /// locked colour, if any, gives the base), the unlocked colours made
    /// again.
    pub fn shuffle(&mut self) {
        self.remember();
        self.shuffle_colors();
        self.remember();
    }

    /// The palette shown kept in the history, after the one shown; what
    /// came after it there goes (a new branch), as Undo does.
    fn remember(&mut self) {
        let now = (self.base, self.rule, self.colors.clone());
        if self.history.get(self.history_at) == Some(&now) {
            return;
        }
        if !self.history.is_empty() {
            self.history.truncate(self.history_at + 1);
        }
        self.history.push(now);
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        self.history_at = self.history.len() - 1;
    }

    /// Whether Back (`-1`) or Forward (`1`) has a palette to show.
    pub fn can_step(&self, by: isize) -> bool {
        let to = self.history_at as isize + by;
        !self.history.is_empty() && to >= 0 && (to as usize) < self.history.len()
    }

    /// Back (`-1`) or Forward (`1`) through the generated palettes
    /// (#5585): the palette, its base and rule come back; locks stay.
    pub fn step(&mut self, by: isize) {
        if !self.can_step(by) {
            return;
        }
        self.history_at = (self.history_at as isize + by) as usize;
        let (base, rule, colors) = self.history[self.history_at].clone();
        self.base = base;
        self.rule = rule;
        self.count = colors.len();
        self.locked.resize(self.count, false);
        self.colors = colors;
        self.current = self.current.min(self.count.saturating_sub(1));
    }

    fn shuffle_colors(&mut self) {
        let locked_base = (0..self.colors.len()).find(|i| self.locked.get(*i) == Some(&true));
        self.rule = Rule::ALL[(next(&mut self.seed) * Rule::ALL.len() as f64) as usize % Rule::ALL.len()];
        self.base = match locked_base {
            Some(i) => self.colors[i],
            None => {
                let h = next(&mut self.seed) * 360.0;
                let s = 0.45 + 0.4 * next(&mut self.seed);
                let l = 0.38 + 0.27 * next(&mut self.seed);
                from_hsl(h, s, l)
            }
        };
        // The locked base keeps its place; the rest follow the rule.
        let fresh = generate(self.base, self.rule, self.count);
        let mut pool = fresh.into_iter();
        if locked_base.is_some() {
            pool.next();
        }
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            if self.locked.get(i) == Some(&true) {
                out.push(self.colors[i]);
            } else {
                out.push(pool.next().unwrap_or(self.base));
            }
        }
        self.colors = out;
    }

    /// The palette's hue turned by `dh` degrees and its saturation and
    /// lightness moved by `ds` and `dl` (-1 to 1), every colour alike, so
    /// the harmony stays; locked colours too, as they belong to it.
    pub fn adjust_all(&mut self, dh: f64, ds: f64, dl: f64) {
        for c in &mut self.colors {
            let (h, s, l) = to_hsl(*c);
            *c = from_hsl(h + dh, s + ds, l + dl);
        }
        let (h, s, l) = to_hsl(self.base);
        self.base = from_hsl(h + dh, s + ds, l + dl);
    }

    /// The colours as they are, for [`Generator::adjust_all_from`].
    pub fn baseline(&self) -> Baseline {
        Baseline {
            colors: self.colors.clone(),
            base: self.base,
        }
    }

    /// [`Generator::adjust_all`] counted from the colours `from` holds
    /// (those a drag of the Whole Palette sliders began with), not from
    /// the colours as they are now (#5710): each step of a drag was put
    /// on top of the last one's result, so a colour that reached white,
    /// black or grey on the way lost its hue or its saturation, and the
    /// slider back at zero gave other colours than it started from. No
    /// change at all gives the colours of `from` exactly.
    pub fn adjust_all_from(&mut self, from: &Baseline, dh: f64, ds: f64, dl: f64) {
        self.colors = from.colors.clone();
        self.base = from.base;
        if dh != 0.0 || ds != 0.0 || dl != 0.0 {
            self.adjust_all(dh, ds, dl);
        }
    }

    /// The colours in the chosen model.
    pub fn output(&self) -> Vec<Color> {
        self.colors.iter().map(|c| c.convert_to(self.model)).collect()
    }

    /// The colours' codes in the form chosen, one per line (#5585).
    pub fn code_list(&self) -> String {
        self.colors.iter().map(|c| self.code.code(*c)).collect::<Vec<_>>().join("\n")
    }

    /// The colours as hex values, one per line.
    pub fn hex_list(&self) -> String {
        self.colors.iter().map(|c| c.to_hex()).collect::<Vec<_>>().join("\n")
    }

    /// Load colours from a list of hex values (any separators); false
    /// when it holds none.
    pub fn load_hex(&mut self, text: &str) -> bool {
        let colors: Vec<Color> = text
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter_map(|w| Color::from_hex(w.trim().trim_start_matches('#')).or_else(|| Color::from_hex(w.trim())))
            .take(MAX_COLORS)
            .collect();
        if colors.is_empty() {
            return false;
        }
        self.load(&colors);
        true
    }

    /// Show `colors` (a saved palette) in the generator.
    pub fn load(&mut self, colors: &[Color]) {
        let colors: Vec<Color> = colors.iter().take(MAX_COLORS).copied().collect();
        if colors.is_empty() {
            return;
        }
        self.base = colors[0];
        self.count = colors.len().max(MIN_COLORS);
        let mut c = colors;
        while c.len() < self.count {
            let last = *c.last().unwrap_or(&self.base);
            let (h, s, l) = to_hsl(last);
            c.push(from_hsl(h, s, (l + 0.2).min(0.95)));
        }
        self.colors = c;
        self.locked = vec![false; self.count];
        self.current = 0;
    }
}

/// The gallery's palettes `filter` (a word of the name, a tag or the
/// collection, any case) lets through, with their places.
pub fn filtered<'a>(saved: &'a [SavedPalette], filter: &str) -> Vec<(usize, &'a SavedPalette)> {
    let f = filter.trim().to_lowercase();
    saved
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            f.is_empty()
                || p.name.to_lowercase().contains(&f)
                || p.collection.to_lowercase().contains(&f)
                || p.tags.iter().any(|t| t.to_lowercase().contains(&f))
        })
        .collect()
}

/// Which colour of `colors` each object gets (#4564): the objects, text
/// apart, largest first, take the colours lightest first; text takes the
/// darkest. Returns the colour's place for each object, in order.
pub fn assign(colors: &[Color], objects: &[(f64, bool)]) -> Vec<usize> {
    if colors.is_empty() {
        return Vec::new();
    }
    let mut by_light: Vec<usize> = (0..colors.len()).collect();
    by_light.sort_by(|a, b| to_hsl(colors[*b]).2.total_cmp(&to_hsl(colors[*a]).2));
    let darkest = *by_light.last().unwrap_or(&0);
    let mut order: Vec<usize> = (0..objects.len()).filter(|i| !objects[*i].1).collect();
    order.sort_by(|a, b| objects[*b].0.total_cmp(&objects[*a].0));
    let mut out = vec![darkest; objects.len()];
    // The darkest is for text when there is any: the shapes cycle through
    // the others.
    let any_text = objects.iter().any(|o| o.1);
    let pool: Vec<usize> = if any_text && by_light.len() > 1 {
        by_light[..by_light.len() - 1].to_vec()
    } else {
        by_light.clone()
    };
    for (k, i) in order.into_iter().enumerate() {
        out[i] = pool[k % pool.len()];
    }
    out
}

impl App {
    /// Insert Swatches on Page (#5711): every colour of the palette, in
    /// its order, as a rectangle on the active page (with its hex or
    /// values under it when asked), all in one group centred on the
    /// page. One undo step takes the whole chart away.
    pub fn insert_palette_swatches(
        &mut self,
        colors: &[Color],
        chart: &SwatchChart,
    ) -> Option<tracedraw_core::ShapeId> {
        use tracedraw_core::document::{Shape, TextAlign, TextSpan};
        use tracedraw_core::geometry::{Point, Rect};
        use tracedraw_core::style::Fill;
        if colors.is_empty() {
            return None;
        }
        let layer = self.active_layer()?;
        let mut block: Option<Rect> = None;
        for i in 0..colors.len() {
            let c = chart.cell(i);
            let c = Rect::new(c.x0, c.y0, c.x1, c.y1 + chart.label_room());
            block = Some(block.map_or(c, |b| b.union(c)));
        }
        let b = block?;
        let centre = self.page_rect().center();
        let dx = centre.x - (b.x0 + b.x1) / 2.0;
        let dy = centre.y - (b.y0 + b.y1) / 2.0;
        let size = chart.label_size_pt();
        let font = self.text_default_font.clone();
        let mut kids = Vec::new();
        for (i, c) in colors.iter().enumerate() {
            let r = chart.cell(i);
            let r = Rect::new(r.x0 + dx, r.y0 + dy, r.x1 + dx, r.y1 + dy);
            let mut s = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: Default::default(),
                },
            );
            s.fill = Fill::Solid(*c);
            s.stroke = None;
            kids.push(s);
            let text = match chart.label {
                SwatchLabel::None => continue,
                SwatchLabel::Hex => c.to_hex(),
                SwatchLabel::Values => crate::app::color_description_in(self.doc(), *c),
            };
            let mut t = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new(&text, &font, size)],
                    origin: Point::new((r.x0 + r.x1) / 2.0, r.y1 + size * 0.3528 * 1.25),
                    frame: None,
                    align: TextAlign::Center,
                    para: Default::default(),
                    on_path: None,
                },
            );
            t.fill = Fill::Solid(Color::BLACK);
            t.stroke = None;
            kids.push(t);
        }
        let id = self.engine.new_shape_id();
        let mut group = Shape::new(id, ShapeKind::Group { children: kids });
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(tr("palgen.chart_name"));
        self.run(Command::AddShape { layer, shape: group });
        self.select(vec![id]);
        Some(id)
    }

    /// The first selected object's colour: its fill's, or its outline's
    /// when it has no fill (#5585, the palette's base from an object).
    pub fn selected_fill_color(&self) -> Option<Color> {
        let id = *self.selection.first()?;
        let s = self.doc().find_shape(id)?;
        tracedraw_core::select_same::fill_colors(&s.fill, true)
            .into_iter()
            .next()
            .or_else(|| s.stroke.as_ref().map(|st| st.color))
    }

    /// Apply to Selection: the palette's colours as fills of the selected
    /// objects (see [`assign`]), one undo step. False with nothing
    /// selected.
    pub fn apply_palette_to_selection(&mut self, colors: &[Color]) -> bool {
        let shapes = self.selected_shapes();
        if shapes.is_empty() || colors.is_empty() {
            return false;
        }
        let objects: Vec<(f64, bool)> = shapes
            .iter()
            .map(|s| {
                let b = tracedraw_core::geometry::Shape::bounding_box(&s.page_path());
                (b.area().abs(), matches!(s.kind, ShapeKind::Text { .. }))
            })
            .collect();
        let pick = assign(colors, &objects);
        let cmds: Vec<Command> = shapes
            .iter()
            .zip(pick)
            .map(|(s, k)| Command::SetFill {
                shapes: vec![s.id],
                fill: tracedraw_core::Fill::Solid(colors[k]),
            })
            .collect();
        if let Err(e) = self.engine.run_batch("Apply Palette", &cmds) {
            self.status = e.to_string();
            return false;
        }
        true
    }

    /// Apply to Selection: one object takes the colour picked in the
    /// palette (`picked`); more objects share the palette out. One object
    /// always took the lightest colour, whatever was picked (#6156).
    pub fn apply_generated_palette(&mut self, colors: &[Color], picked: usize) -> bool {
        if self.selection.len() == 1 {
            if let Some(c) = colors.get(picked) {
                return self.apply_palette_to_selection(std::slice::from_ref(c));
            }
        }
        self.apply_palette_to_selection(colors)
    }

    /// The palette's colours added to the document palette, one step.
    pub fn palette_to_document(&mut self, colors: &[Color]) {
        let mut all = self.doc().palette.clone();
        for c in colors {
            if !all.contains(c) {
                all.push(*c);
            }
        }
        if all != self.doc().palette {
            self.run(Command::SetDocumentPalette { colors: all });
        }
    }

    /// The palette as a palette of the Palettes list (My Palettes), named
    /// `name`; its index.
    pub fn palette_as_user_palette(&mut self, name: &str, colors: &[Color]) -> Option<usize> {
        let i = self.new_palette(name)?;
        let named: Vec<(String, Color)> = colors.iter().map(|c| (c.to_hex(), *c)).collect();
        self.set_palette_colors(i, named);
        Some(i)
    }

    /// The palette as a harmony of colour styles named `name`: objects
    /// filled with a style follow later changes to it. One step.
    pub fn palette_as_color_styles(&mut self, name: &str, colors: &[Color]) {
        let mut styles = self.doc().color_styles.clone();
        let taken: Vec<String> = crate::color_styles::harmonies(&styles);
        let wanted = if name.trim().is_empty() {
            tr("docker.palette_generator")
        } else {
            name.trim().to_string()
        };
        let harmony = if taken.contains(&wanted) {
            crate::color_styles::fresh_name(&wanted, &taken)
        } else {
            wanted
        };
        let mut names: Vec<String> = styles.iter().map(|s| s.name.clone()).collect();
        for (k, c) in colors.iter().enumerate() {
            let n = crate::color_styles::fresh_name(&format!("{harmony} {}", k + 1), &names);
            names.push(n.clone());
            styles.push(tracedraw_core::document::ColorStyle {
                name: n,
                color: *c,
                harmony: Some(harmony.clone()),
            });
        }
        self.run(Command::SetColorStyles { styles });
    }

    /// Save the generator's palette to the gallery (a palette of the same
    /// name is replaced), kept between sessions.
    pub fn save_generated_palette(&mut self, g: &Generator) {
        let name = if g.name.trim().is_empty() {
            let taken: Vec<String> = self.settings.saved_palettes.iter().map(|p| p.name.clone()).collect();
            crate::color_styles::fresh_name(&tr("palgen.default_name"), &taken)
        } else {
            g.name.trim().to_string()
        };
        let p = SavedPalette {
            name: name.clone(),
            tags: g
                .tags
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            collection: g.collection.trim().to_string(),
            colors: g.colors.clone(),
        };
        match self.settings.saved_palettes.iter().position(|q| q.name == name) {
            Some(i) => self.settings.saved_palettes[i] = p,
            None => self.settings.saved_palettes.push(p),
        }
        self.status = crate::i18n::trf("status.palette_saved", &[("name", &name)]);
    }

    /// Write `colors` as a palette file (by its extension: .gpl, .ase,
    /// .tdpal, .xml).
    pub fn export_generated_palette(&mut self, name: &str, colors: &[Color]) {
        let pal = crate::palette::Palette {
            name: if name.trim().is_empty() { tr("palgen.default_name") } else { name.trim().to_string() },
            key: "",
            colors: colors.iter().map(|c| (c.to_hex(), *c)).collect(),
            builtin: false,
            path: None,
        };
        let label = |ext: &str| crate::palette::filter_label(&tr("file.palettes"), &[ext]);
        crate::files::Dialog::new()
            .add_filter(label("gpl"), &["gpl"])
            .add_filter(label("ase"), &["ase"])
            .add_filter(label("tdpal"), &["tdpal"])
            .set_file_name(format!("{}.gpl", pal.name))
            .save_file(self, move |app, path| {
                if let Err(e) = crate::palette::save_palette(&pal, &path) {
                    app.status = e;
                }
            });
    }

    /// Open a palette file into the generator (its first ten colours).
    pub fn import_palette_file(&mut self) {
        crate::files::Dialog::new()
            .add_filter(
                crate::palette::filter_label(&tr("file.palettes"), crate::palette::PALETTE_EXTENSIONS),
                crate::palette::PALETTE_EXTENSIONS,
            )
            .pick_file(self, |app, path| match crate::palette::load_palette(&path) {
                Ok(p) => {
                    let colors: Vec<Color> = p.colors.iter().map(|(_, c)| *c).collect();
                    app.palette_gen.load(&colors);
                    app.palette_gen.name = p.name;
                }
                Err(e) => app.status = e,
            });
    }

    /// The ids of the selected objects, for tests.
    #[cfg(test)]
    fn sel_ids(&self) -> Vec<tracedraw_core::ShapeId> {
        self.selection.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_palettes_go_back_and_forward() {
        let mut g = Generator::default();
        let first = g.colors.clone();
        assert!(!g.can_step(-1));
        g.shuffle();
        let second = g.colors.clone();
        g.shuffle();
        let third = g.colors.clone();
        assert!(g.can_step(-1) && !g.can_step(1));
        g.step(-1);
        assert_eq!(g.colors, second);
        g.step(-1);
        assert_eq!(g.colors, first);
        g.step(1);
        g.step(1);
        assert_eq!(g.colors, third);
        // A new palette after going back drops what came after.
        g.step(-1);
        g.shuffle();
        assert!(!g.can_step(1));
        assert!(g.history.len() <= HISTORY);
    }

    #[test]
    fn details_table_and_base_from_code() {
        let mut g = Generator::default();
        assert!(g.set_base_from_text("#FF0000"));
        assert_eq!(g.base, Color::rgb8(255, 0, 0));
        assert!(g.set_base_from_text("rgb(0, 128, 255)"));
        assert_eq!(g.base, Color::rgb8(0, 128, 255));
        assert!(!g.set_base_from_text("nope"));
        g.details = vec![Detail::Hex, Detail::Rgb];
        let t = g.details_table(&|k| k.to_string());
        assert_eq!(t.lines().count(), g.colors.len() + 1);
        assert!(t.lines().nth(1).unwrap().split('\t').count() >= 2);
    }

    fn hue_of(c: Color) -> f64 {
        to_hsl(c).0
    }

    fn near(a: f64, b: f64) -> bool {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d) < 1.0
    }

    #[test]
    fn hsl_round_trips() {
        for c in [
            Color::rgb8(255, 0, 0),
            Color::rgb8(42, 157, 143),
            Color::rgb8(233, 196, 106),
            Color::rgb8(10, 10, 10),
        ] {
            let (h, s, l) = to_hsl(c);
            let back = from_hsl(h, s, l).to_rgb8();
            let want = c.to_rgb8();
            for k in 0..3 {
                assert!((i32::from(back[k]) - i32::from(want[k])).abs() <= 1, "{c:?}");
            }
        }
    }

    /// Each rule keeps to its hues: the base first, then the rule's
    /// turns; more colours are lighter and darker steps of them.
    #[test]
    fn rules_keep_to_their_hues() {
        let base = from_hsl(200.0, 0.7, 0.5);
        let tri = generate(base, Rule::Triadic, 6);
        assert_eq!(tri.len(), 6);
        assert_eq!(tri[0], base);
        assert!(near(hue_of(tri[1]), 320.0) && near(hue_of(tri[2]), 80.0));
        // The second round: the same hues, lighter.
        assert!(near(hue_of(tri[3]), 200.0));
        assert!(to_hsl(tri[3]).2 > to_hsl(tri[0]).2);
        let sq = generate(base, Rule::TetradicSquare, 4);
        let hues: Vec<f64> = sq.iter().map(|c| hue_of(*c)).collect();
        for (h, want) in hues.iter().zip([200.0, 290.0, 20.0, 110.0]) {
            assert!(near(*h, want), "{hues:?}");
        }
        let mono = generate(base, Rule::Monochromatic, 5);
        assert!(mono.contains(&base));
        assert!(mono.iter().all(|c| to_hsl(*c).1 < 0.05 || near(hue_of(*c), 200.0)));
        let l: Vec<f64> = mono.iter().map(|c| to_hsl(*c).2).collect();
        assert!(l.first() < l.last(), "dark to light: {l:?}");
        for rule in Rule::ALL {
            for n in [3, 5, 10] {
                assert_eq!(generate(base, rule, n).len(), n);
            }
        }
    }

    /// #5710: the Whole Palette sliders count from the colours a drag
    /// began with, and the This Color sliders keep what they set, so
    /// going away and back gives the colours again.
    #[test]
    fn adjustments_taken_back_give_the_colours_again() {
        let mut g = Generator::default();
        g.shuffle();
        let start = g.colors.clone();
        let from = g.baseline();
        // Out to white, then to grey, then back: step on step this lost
        // the hues and the saturations.
        let mut stepped = Generator::default();
        stepped.colors = start.clone();
        for (dh, ds, dl) in [(0.0, 0.0, 1.0), (0.0, -1.0, 0.0), (0.0, 1.0, -1.0)] {
            stepped.adjust_all(dh, ds, dl);
        }
        assert_ne!(stepped.colors, start, "the steps alone do not come back");
        for (dh, ds, dl) in [(0.0, 0.0, 1.0), (90.0, -1.0, 0.5), (0.0, 0.0, 0.0)] {
            g.adjust_all_from(&from, dh, ds, dl);
        }
        assert_eq!(g.colors, start);
        // In between, the change is the whole one from the start.
        g.adjust_all_from(&from, 40.0, 0.0, 0.0);
        let mut once = Generator::default();
        once.colors = start.clone();
        once.adjust_all(40.0, 0.0, 0.0);
        assert_eq!(g.colors, once.colors);

        // One colour: saturation to zero and back keeps the hue.
        let c = from_hsl(210.0, 0.6, 0.4);
        let grey = from_hsl(210.0, 0.0, 0.4);
        assert_eq!(to_hsl(grey).0, 0.0, "grey has no hue of its own");
        let shown = hsl_for_sliders(grey, Some((210.0, 0.0, 0.4)));
        assert_eq!(shown, (210.0, 0.0, 0.4));
        assert_eq!(from_hsl(shown.0, 0.6, shown.2), c);
        // What was kept for another colour is not used.
        assert_eq!(hsl_for_sliders(c, Some((10.0, 0.2, 0.9))), to_hsl(c));
        assert_eq!(hsl_for_sliders(c, None), to_hsl(c));
    }

    /// Locked colours stay through Generate; the rest change, and the
    /// same seed gives the same palettes.
    #[test]
    fn locked_colours_stay_when_generated_again() {
        let mut g = Generator::default();
        g.locked[2] = true;
        let kept = g.colors[2];
        let before = g.colors.clone();
        g.shuffle();
        assert_eq!(g.colors[2], kept);
        assert_ne!(g.colors, before);
        let mut a = Generator::default();
        let mut b = Generator::default();
        a.shuffle();
        b.shuffle();
        assert_eq!(a.colors, b.colors);
        // Moving the whole palette keeps the hue differences.
        let mut g = Generator::default();
        g.rule = Rule::Triadic;
        g.regenerate();
        let d0 = (hue_of(g.colors[1]) - hue_of(g.colors[0])).rem_euclid(360.0);
        g.adjust_all(40.0, 0.0, 0.0);
        let d1 = (hue_of(g.colors[1]) - hue_of(g.colors[0])).rem_euclid(360.0);
        assert!((d0 - d1).abs() < 1.0, "{d0} {d1}");
    }

    #[test]
    fn hex_lists_and_the_gallery_filter() {
        let mut g = Generator::default();
        assert!(g.load_hex("#264653, 2a9d8f; E9C46A\nf4a261 #e76f51 nonsense"));
        assert_eq!(g.count, 5);
        assert_eq!(g.colors[0].to_rgb8(), [0x26, 0x46, 0x53]);
        assert!(!g.load_hex("no colours here"));
        let text = g.hex_list();
        let mut h = Generator::default();
        assert!(h.load_hex(&text));
        assert_eq!(h.colors, g.colors);
        let saved = vec![
            SavedPalette {
                name: "Beach".into(),
                tags: vec!["summer".into()],
                collection: "Brand A".into(),
                colors: g.colors.clone(),
            },
            SavedPalette {
                name: "Forest".into(),
                ..Default::default()
            },
        ];
        assert_eq!(filtered(&saved, "").len(), 2);
        assert_eq!(filtered(&saved, "SUMMER")[0].0, 0);
        assert_eq!(filtered(&saved, "brand")[0].0, 0);
        assert_eq!(filtered(&saved, "for")[0].0, 1);
    }

    /// Apply to Selection: the largest object gets the lightest colour,
    /// text the darkest; one undo step. The gallery keeps saved palettes
    /// in the settings; the document palette and colour styles take
    /// them.
    #[test]
    fn a_palette_goes_onto_the_selection_and_the_document() {
        let colors = vec![
            Color::rgb8(20, 20, 20),
            Color::rgb8(240, 240, 240),
            Color::rgb8(120, 60, 60),
        ];
        assert_eq!(assign(&colors, &[(1.0, false), (100.0, false), (5.0, true)]), vec![2, 1, 0]);
        let mut app = App::headless();
        let layer = app.active_layer().expect("layer");
        let mut ids = Vec::new();
        for (w, h) in [(100.0, 100.0), (10.0, 10.0)] {
            let id = app.engine.new_shape_id();
            let shape = tracedraw_core::Shape::new(
                id,
                ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, w, h),
                    radius: 0.0,
                    corners: None,
                },
            );
            app.run(Command::AddShape { layer, shape });
            ids.push(id);
        }
        app.select(ids.clone());
        assert_eq!(app.sel_ids().len(), 2);
        let before = app.engine.history_labels().0.len();
        assert!(app.apply_palette_to_selection(&colors));
        assert_eq!(app.engine.history_labels().0.len(), before + 1);
        let fill = |app: &App, id| app.doc().find_shape(id).expect("s").fill.clone();
        assert_eq!(fill(&app, ids[0]), tracedraw_core::Fill::Solid(colors[1]));
        assert_eq!(fill(&app, ids[1]), tracedraw_core::Fill::Solid(colors[2]));
        app.palette_to_document(&colors);
        assert!(colors.iter().all(|c| app.doc().palette.contains(c)));
        app.palette_as_color_styles("Sea", &colors);
        let st = &app.doc().color_styles;
        assert_eq!(st.iter().filter(|s| s.harmony.as_deref() == Some("Sea")).count(), 3);
        let mut g = Generator::default();
        g.name = "Mine".into();
        g.tags = "a, b".into();
        app.save_generated_palette(&g);
        app.save_generated_palette(&g);
        assert_eq!(app.settings.saved_palettes.len(), 1, "the same name is replaced");
        assert_eq!(app.settings.saved_palettes[0].tags, vec!["a".to_string(), "b".to_string()]);
        let i = app.palette_as_user_palette("Gen", &colors).expect("palette");
        assert_eq!(app.palettes[i].colors.len(), 3);
    }

    /// #6156: Apply to Selection with one object selected fills it with
    /// the colour picked in the palette, not the lightest; with more the
    /// palette is shared out as before.
    #[test]
    fn one_object_takes_the_picked_colour() {
        let colors = vec![
            Color::rgb8(0xdd, 0x66, 0x4d),
            Color::rgb8(0xf2, 0xb8, 0xac),
            Color::rgb8(0xe3, 0x96, 0x85),
            Color::rgb8(0xf9, 0xee, 0xec),
        ];
        let mut app = App::headless();
        let mut ids = Vec::new();
        for w in [100.0, 10.0] {
            ids.push(
                app.new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, w, w),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect"),
            );
        }
        let fill = |app: &App, id| app.doc().find_shape(id).expect("s").fill.clone();
        app.select(vec![ids[0]]);
        assert!(app.apply_generated_palette(&colors, 2));
        assert_eq!(fill(&app, ids[0]), tracedraw_core::Fill::Solid(colors[2]), "the picked colour");
        app.select(ids.clone());
        assert!(app.apply_generated_palette(&colors, 2));
        assert_eq!(fill(&app, ids[0]), tracedraw_core::Fill::Solid(colors[3]), "the lightest on the largest");
    }

    /// #5711: eight reds go on the page as one group of rectangles in
    /// their order, a CMYK colour stays CMYK, and one Undo takes the
    /// chart away and nothing else.
    #[test]
    fn swatches_go_on_the_page_as_one_undoable_chart() {
        use tracedraw_core::document::Shape;
        use tracedraw_core::style::Fill;
        let mut app = App::headless();
        let before = app.doc().clone();
        let mut colors: Vec<Color> = (0..7).map(|i| Color::rgb8(255 - i * 20, 0, 0)).collect();
        let cmyk = Color::Cmyk { c: 0.0, m: 1.0, y: 0.8, k: 0.1 };
        colors.push(chart_color(cmyk, "RGB"));
        let chart = SwatchChart { columns: 4, label: SwatchLabel::Values, ..Default::default() };
        let id = app.insert_palette_swatches(&colors, &chart).expect("chart");
        let group = app.doc().find_shape(id).expect("group").clone();
        let ShapeKind::Group { children } = &group.kind else { panic!("a group") };
        let rects: Vec<&Shape> =
            children.iter().filter(|s| matches!(s.kind, ShapeKind::Rect { .. })).collect();
        assert_eq!(rects.len(), 8);
        assert_eq!(children.len(), 16, "a label under each");
        for (s, c) in rects.iter().zip(&colors) {
            assert_eq!(s.fill, Fill::Solid(*c));
        }
        assert!(matches!(rects[7].fill, Fill::Solid(Color::Cmyk { .. })), "CMYK kept");
        // Two rows of four, centred on the page.
        let page = app.page_rect();
        let ShapeKind::Rect { rect: first, .. } = rects[0].kind else { unreachable!() };
        let ShapeKind::Rect { rect: last, .. } = rects[3].kind else { unreachable!() };
        assert!(((first.x0 + last.x1) / 2.0 - page.center().x).abs() < 1e-6);
        let ShapeKind::Rect { rect: r0, .. } = rects[0].kind else { unreachable!() };
        let ShapeKind::Rect { rect: r4, .. } = rects[4].kind else { unreachable!() };
        assert!((r0.x0 - r4.x0).abs() < 1e-9 && r4.y0 > r0.y1);
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        assert_eq!(
            serde_json::to_string(&app.doc().pages).unwrap(),
            serde_json::to_string(&before.pages).unwrap()
        );
    }

    #[test]
    fn one_row_and_a_grid_lay_swatches_out() {
        let row = SwatchChart::default();
        assert_eq!(row.cell(5).y0, 0.0);
        assert!((row.cell(1).x0 - 24.0).abs() < 1e-9);
        let grid = SwatchChart { columns: 3, label: SwatchLabel::None, ..Default::default() };
        assert_eq!(grid.cell(3).x0, 0.0);
        assert!((grid.cell(3).y0 - 24.0).abs() < 1e-9);
        let odd = SwatchChart { width: f64::NAN, gap: -5.0, ..Default::default() };
        assert!(odd.cell(1).x0.is_finite() && odd.cell(1).x0 >= 20.0);
    }

    /// #5585: a red's family runs from a tint near white to a shade
    /// near black, all of its hue, the red itself among them.
    #[test]
    fn shades_run_from_nearly_white_to_nearly_black() {
        let red = Color::rgb8(220, 30, 30);
        let fam = generate(red, Rule::Shades, 10);
        assert_eq!(fam.len(), 10);
        assert!(fam.contains(&red));
        let ls: Vec<f64> = fam.iter().map(|c| to_hsl(*c).2).collect();
        assert!(ls[0] > 0.9 && ls[9] < 0.15, "{ls:?}");
        assert!(ls.windows(2).all(|w| w[0] >= w[1] - 1e-9), "lightest first: {ls:?}");
        for c in &fam {
            assert!(near(hue_of(*c), hue_of(red)), "{c:?}");
        }
    }

    #[test]
    fn codes_show_in_the_form_chosen() {
        let red = Color::rgb8(255, 0, 0);
        assert_eq!(CodeFormat::Hex.code(red), "#FF0000");
        assert_eq!(CodeFormat::Rgb.code(red), "RGB (255, 0, 0)");
        assert_eq!(CodeFormat::Hsl.code(red), "HSL (0°, 100%, 50%)");
        assert_eq!(
            CodeFormat::Cmyk.code(Color::Cmyk { c: 0.0, m: 1.0, y: 0.8, k: 0.1 }),
            "C0 M100 Y80 K10",
            "CMYK kept"
        );
        assert!(CodeFormat::Lab.code(red).starts_with("Lab (5"));
        let mut g = Generator::default();
        g.load(&[red, Color::rgb8(0, 0, 255), Color::rgb8(0, 255, 0)]);
        g.code = CodeFormat::Rgb;
        assert_eq!(g.code_list().lines().next(), Some("RGB (255, 0, 0)"));
    }
}
