//! Dimension lines. A dimension is a group of its lines, its arrowheads
//! and its label, with what it measures and its style in the group's
//! object data (`dimension`), so it can be drawn again: when its style
//! changes, and when it is moved, scaled, turned or skewed, which bakes
//! the transform into the measured points so the value follows the new
//! size (dynamic dimensioning) and the label stays upright text.
//!
//! Linear dimensions (Parallel, Horizontal or Vertical, Segment) measure
//! the distance between two points along their line; angular ones the
//! angle at a centre between two points. The label is the value in the
//! style's units through the drawing scale (degrees for angles), with the
//! chosen decimals, the units' sign when shown, a prefix and a suffix; it
//! sits above the dimension line, in a gap in it, or below; a linear
//! one's runs along its line or stays horizontal.
//!
//! The label can be edited in place like any text (#644): typed text that
//! still holds the measured value keeps it live, what is around it
//! becoming the prefix and suffix; text without it stays as typed. Its
//! font, size and colour become the style's. Break Apart frees the lines,
//! the arrowheads and the label as objects of their own.

use crate::app::{App, Units};
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use tracedraw_core::{
    document::{Shape, ShapeKind, TextAlign, TextSpan},
    geometry::{Affine, BezPath, Point, Rect, Shape as _, Vec2},
    Color, Command, Fill, ShapeId, Stroke,
};

/// The object data key holding a dimension.
pub const DATA_KEY: &str = "dimension";

/// Where the label sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextPosition {
    #[default]
    Above,
    Centered,
    Below,
}

impl TextPosition {
    pub const ALL: [TextPosition; 3] = [
        TextPosition::Above,
        TextPosition::Centered,
        TextPosition::Below,
    ];

    pub fn key(self) -> &'static str {
        match self {
            TextPosition::Above => "dimension.text_above",
            TextPosition::Centered => "dimension.text_centered",
            TextPosition::Below => "dimension.text_below",
        }
    }
}

/// Where a linear dimension's label sits along its line (#1500): in
/// the middle, toward the start (the first point measured) or the end,
/// or outside the extension lines past either one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelAlong {
    #[default]
    Middle,
    Start,
    End,
    OutsideStart,
    OutsideEnd,
}

impl LabelAlong {
    pub const ALL: [LabelAlong; 5] = [
        LabelAlong::Middle,
        LabelAlong::Start,
        LabelAlong::End,
        LabelAlong::OutsideStart,
        LabelAlong::OutsideEnd,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LabelAlong::Middle => "dimension.along_middle",
            LabelAlong::Start => "dimension.along_start",
            LabelAlong::End => "dimension.along_end",
            LabelAlong::OutsideStart => "dimension.along_outside_start",
            LabelAlong::OutsideEnd => "dimension.along_outside_end",
        }
    }

    /// The label's middle, as a distance from the middle of a line `len`
    /// long toward its end (negative: toward its start), for a label
    /// reaching `half` along the line either way, with arrowheads
    /// `arrow` long at the ends. A label that does not fit between the
    /// arrowheads stays in the middle.
    fn offset(self, len: f64, half: f64, arrow: f64) -> f64 {
        let inside = (len / 2.0 - half - GAP - arrow).max(0.0);
        let outside = len / 2.0 + 2.0 * GAP + half;
        match self {
            LabelAlong::Middle => 0.0,
            LabelAlong::Start => -inside,
            LabelAlong::End => inside,
            LabelAlong::OutsideStart => -outside,
            LabelAlong::OutsideEnd => outside,
        }
    }

    fn outside(self) -> bool {
        matches!(self, LabelAlong::OutsideStart | LabelAlong::OutsideEnd)
    }
}

/// The marks at the ends of the dimension line (#475).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrowStyle {
    /// A filled triangle.
    #[default]
    Filled,
    /// Two strokes, open.
    Open,
    /// A filled dot.
    Dot,
    /// An architect's tick across the line.
    Tick,
    /// Nothing.
    None,
}

impl ArrowStyle {
    pub const ALL: [ArrowStyle; 5] = [
        ArrowStyle::Filled,
        ArrowStyle::Open,
        ArrowStyle::Dot,
        ArrowStyle::Tick,
        ArrowStyle::None,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ArrowStyle::Filled => "dimension.arrow_filled",
            ArrowStyle::Open => "dimension.arrow_open",
            ArrowStyle::Dot => "dimension.arrow_dot",
            ArrowStyle::Tick => "dimension.arrow_tick",
            ArrowStyle::None => "dimension.arrow_none",
        }
    }
}

/// How a dimension's label reads and sits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DimensionStyle {
    /// Decimals, 0 to 6.
    pub precision: u8,
    /// A unit id (`Units::id`); empty for the drawing's units.
    pub units: String,
    pub show_units: bool,
    pub prefix: String,
    pub suffix: String,
    pub text_position: TextPosition,
    /// Where a linear dimension's label sits along its line (#1500).
    pub label_along: LabelAlong,
    /// Label size, points.
    pub text_size: f64,
    /// The label's font; empty for the font of new text (as before the
    /// style had one).
    pub font: String,
    /// The colour of the lines and arrowheads, and of the label (#475).
    pub line_color: Color,
    pub text_color: Color,
    /// The label's text background, set on it with the Text tool: kept
    /// when the dimension is drawn again (#3347).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_background: Option<Fill>,
    /// The lines' width, mm; 0 for a hairline.
    pub line_width: f64,
    pub arrows: ArrowStyle,
    /// The lines' ends and corners rounded.
    pub round_ends: bool,
    /// How far the extension lines stay from the measured points, and
    /// how far they run past the dimension line, mm (#644).
    pub extension_gap: f64,
    pub extension_overshoot: f64,
    /// A linear dimension's label stays horizontal instead of running
    /// along its line.
    pub horizontal_text: bool,
    /// The extension lines meet the dimension line (or arc) in a corner
    /// instead of running past it, rounded by the corner radius, mm
    /// (#641).
    pub joined: bool,
    pub corner_radius: f64,
    /// A linear label in fractions (halves, quarters... down to 64ths as
    /// the precision rises) instead of decimals (#1436).
    pub fractional: bool,
    /// A linear label in feet and inches, 2' 3.5" (with `fractional`,
    /// 2' 3 1/2"), whatever the units (#4056): see [`Notation`].
    pub feet_inches: bool,
}

/// How a linear dimension writes its length (#4056): with decimals, in
/// fractions, or in feet and inches, the inches with decimals
/// (engineering) or in fractions (architectural).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notation {
    Decimal,
    Fractional,
    Engineering,
    Architectural,
}

impl Notation {
    pub const ALL: [Notation; 4] = [
        Notation::Decimal,
        Notation::Fractional,
        Notation::Engineering,
        Notation::Architectural,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Notation::Decimal => "options.decimal",
            Notation::Fractional => "options.fractional",
            Notation::Engineering => "dimension.notation_engineering",
            Notation::Architectural => "dimension.notation_architectural",
        }
    }

    /// A sample of the notation: 1.25 or 1 1/4 at precision 2, and
    /// 14.5 inches in feet and inches.
    pub fn sample(self, precision: u8) -> String {
        let decimals = precision.min(6) as usize;
        match self {
            Notation::Decimal => format!("{:.decimals$}", 1.25),
            Notation::Fractional => fraction_text(1.25, precision.max(2)),
            Notation::Engineering | Notation::Architectural => {
                feet_inches_text(14.5, self == Notation::Architectural, precision.max(1))
            }
        }
    }
}

impl DimensionStyle {
    /// The style's [`Notation`].
    pub fn notation(&self) -> Notation {
        match (self.feet_inches, self.fractional) {
            (false, false) => Notation::Decimal,
            (false, true) => Notation::Fractional,
            (true, false) => Notation::Engineering,
            (true, true) => Notation::Architectural,
        }
    }

    pub fn set_notation(&mut self, n: Notation) {
        self.fractional = matches!(n, Notation::Fractional | Notation::Architectural);
        self.feet_inches = matches!(n, Notation::Engineering | Notation::Architectural);
    }
}

/// `inches` in feet and inches (#4056): 2' 3.5" with `precision`
/// decimals, or with `fraction`, 2' 3 1/2" in fractions down to
/// `2^precision`; a length under a foot is inches alone, and inches
/// that round up to 12 carry into the feet.
pub fn feet_inches_text(inches: f64, fraction: bool, precision: u8) -> String {
    let sign = if inches < 0.0 { "-" } else { "" };
    let a = inches.abs();
    // Rounded first, so 11.999 inches read 1' 0".
    let step = if fraction {
        1.0 / f64::from(1u32 << precision.min(6))
    } else {
        10f64.powi(-i32::from(precision.min(6)))
    };
    let a = (a / step).round() * step;
    let feet = (a / 12.0 + 1e-9).floor();
    let rest = (a - feet * 12.0).max(0.0);
    let rest_text = if fraction {
        fraction_text(rest, precision)
    } else {
        let decimals = precision.min(6) as usize;
        format!("{rest:.decimals$}")
    };
    if sign == "-" && a == 0.0 {
        return "0\"".to_string();
    }
    if feet >= 1.0 {
        format!("{sign}{feet}' {rest_text}\"")
    } else {
        format!("{sign}{rest_text}\"")
    }
}

/// What new angular dimensions take instead of the linear style's
/// decimals, units sign, prefix and suffix (Options > Tools > Angular
/// Dimension, #1436).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AngularDefaults {
    pub precision: u8,
    pub show_units: bool,
    pub prefix: String,
    pub suffix: String,
}

impl Default for AngularDefaults {
    fn default() -> Self {
        AngularDefaults {
            precision: 2,
            show_units: true,
            prefix: String::new(),
            suffix: String::new(),
        }
    }
}

impl AngularDefaults {
    /// `style` with these in place of its own.
    pub fn apply(&self, style: &DimensionStyle) -> DimensionStyle {
        DimensionStyle {
            precision: self.precision.min(6),
            show_units: self.show_units,
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            ..style.clone()
        }
    }

    /// These read back from `style`.
    pub fn from_style(style: &DimensionStyle) -> AngularDefaults {
        AngularDefaults {
            precision: style.precision.min(6),
            show_units: style.show_units,
            prefix: style.prefix.clone(),
            suffix: style.suffix.clone(),
        }
    }
}

/// `v` in fractions with a denominator of up to `2^precision`, reduced:
/// "2", "3/4", "1 1/2", "-1 1/8".
pub fn fraction_text(v: f64, precision: u8) -> String {
    let den = 1i64 << precision.min(6);
    let total = (v.abs() * den as f64).round() as i64;
    let sign = if v < 0.0 && total != 0 { "-" } else { "" };
    let (whole, mut num) = (total / den, total % den);
    if num == 0 {
        return format!("{sign}{whole}");
    }
    let mut d = den;
    while num % 2 == 0 {
        num /= 2;
        d /= 2;
    }
    if whole == 0 {
        format!("{sign}{num}/{d}")
    } else {
        format!("{sign}{whole} {num}/{d}")
    }
}

impl Default for DimensionStyle {
    fn default() -> Self {
        DimensionStyle {
            precision: 2,
            units: String::new(),
            show_units: true,
            prefix: String::new(),
            suffix: String::new(),
            text_position: TextPosition::Above,
            label_along: LabelAlong::Middle,
            text_size: 10.0,
            font: String::new(),
            line_color: Color::BLACK,
            text_color: Color::BLACK,
            text_background: None,
            line_width: 0.0,
            arrows: ArrowStyle::Filled,
            round_ends: false,
            extension_gap: 0.0,
            extension_overshoot: OVERSHOOT,
            horizontal_text: false,
            joined: false,
            corner_radius: 0.0,
            fractional: false,
            feet_inches: false,
        }
    }
}

impl DimensionStyle {
    /// The corner radius of joined lines, kept finite and in range.
    fn radius(&self) -> f64 {
        if self.corner_radius.is_finite() {
            self.corner_radius.clamp(0.0, 100.0)
        } else {
            0.0
        }
    }

    /// How much larger than their usual size the arrowheads are drawn:
    /// 1 up to a line [`ARROW_LINE`] wide, then in step with the line, so
    /// a thick line does not cover them (#4319).
    fn arrow_scale(&self) -> f64 {
        let w = self.line_width.min(50.0);
        if w.is_finite() && w > ARROW_LINE {
            w / ARROW_LINE
        } else {
            1.0
        }
    }

    /// The extension gap and overshoot, kept finite and in range.
    fn lengths(&self) -> (f64, f64) {
        let ok = |v: f64, d: f64| {
            if v.is_finite() {
                v.clamp(0.0, 100.0)
            } else {
                d
            }
        };
        (
            ok(self.extension_gap, 0.0),
            ok(self.extension_overshoot, OVERSHOOT),
        )
    }
}

/// What a dimension measures, in its group's space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Measure {
    /// From `a` to `b`, the dimension line through `at`.
    Linear { a: Point, b: Point, at: Point },
    /// The angle at `center` from `a` to `b` (counterclockwise), the arc
    /// through `at`.
    Angular {
        center: Point,
        a: Point,
        b: Point,
        at: Point,
    },
}

/// A dimension: what it measures and how it reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub measure: Measure,
    #[serde(default)]
    pub style: DimensionStyle,
    /// A label typed in place that no longer holds the measured value: it
    /// shows as typed (#644).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// How the label was last drawn, to tell an edit made to it in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<DrawnLabel>,
    /// The measured points that sit on a node or a segment of an object:
    /// they follow it when it is moved, resized or reshaped (#838, #1178).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<Anchor>,
}

/// A measured point held to a node of an object, or to a point along one
/// of its segments (an edge, its midpoint or any point on it, #1178).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    /// Which point: 0 the first (`a`), 1 the second (`b`), 2 an angle's
    /// centre.
    pub point: u8,
    pub shape: ShapeId,
    /// The node's place among the object's nodes ([`node_points`]); not
    /// read when `segment` is set.
    pub node: usize,
    /// On a segment instead of a node: the segment's place among the
    /// outline's segments ([`segment_point`]) and where along it the
    /// point sits (0 at its start, 1 at its end). Kept as a share of the
    /// segment, so a stretched edge keeps the point at the same share of
    /// its length. Absent in files saved before 0.19.13 (a node anchor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<(usize, f64)>,
}

impl Anchor {
    /// Where the anchor is on `s` now (page space); `None` when the node
    /// or segment it names is gone.
    pub fn place_on(&self, s: &Shape) -> Option<Point> {
        match self.segment {
            Some((i, t)) => segment_point(s, i, t),
            None => node_points(s).get(self.node).copied(),
        }
    }
}

/// The nodes of `s` on the page, in order: what an anchor's `node` counts.
pub fn node_points(s: &Shape) -> Vec<Point> {
    tracedraw_core::nodes::nodes(&s.page_path())
        .into_iter()
        .map(|n| n.pos)
        .collect()
}

/// The point at share `t` of segment `i` of `s` on the page (the
/// segments of its page path in order, what an anchor's `segment`
/// counts); `None` when it has no segment `i`.
pub fn segment_point(s: &Shape, i: usize, t: f64) -> Option<Point> {
    use tracedraw_core::geometry::ParamCurve;
    let seg = s.page_path().segments().nth(i)?;
    let p = seg.eval(t.clamp(0.0, 1.0));
    finite(p).then_some(p)
}

/// A dimension's label as it was drawn: its text, the measured value as it
/// read in it, its font, and the drawing scale it was measured at (0 when
/// not known: drawn before the scale was noted).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawnLabel {
    pub text: String,
    pub value: String,
    pub font: String,
    pub scale: f64,
}

impl DrawnLabel {
    /// Whether the label was measured at another drawing scale than
    /// `scale` (#5636); not when the scale it was drawn at is not known.
    fn at_other_scale(&self, scale: f64) -> bool {
        self.scale > 0.0 && (self.scale - scale).abs() > 1e-9 * scale.max(1.0)
    }
}

/// Where `value` stands in `text` as a whole number (no digit or decimal
/// sign right before it, no digit or decimal part right after): its byte
/// offset.
fn find_value(text: &str, value: &str) -> Option<usize> {
    if value.is_empty() {
        return None;
    }
    text.match_indices(value).map(|(i, _)| i).find(|&i| {
        let before = text[..i].chars().next_back();
        let after = text[i + value.len()..].chars().next();
        let mut rest = text[i + value.len()..].chars();
        let decimals = matches!(rest.next(), Some('.' | ','))
            && rest.next().is_some_and(|c| c.is_ascii_digit());
        !before.is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',')
            && !after.is_some_and(|c| c.is_ascii_digit())
            && !decimals
    })
}

/// Arrowheads: length and half width, mm, for lines up to
/// [`ARROW_LINE`] wide.
const ARROW_LEN: f64 = 3.0;
const ARROW_HALF: f64 = 1.0;
/// The widest line, mm, the arrowheads keep their size for; a wider line
/// makes them larger in step, each half width twice the line's width
/// (#4319).
const ARROW_LINE: f64 = ARROW_HALF / 2.0;
/// Gap between the label and its line, and how far extension lines run
/// past the dimension line, mm.
const GAP: f64 = 1.0;
const OVERSHOOT: f64 = 2.0;

/// The handle length, as a share of the leg, that makes a cubic a
/// quarter circle.
const KAPPA: f64 = 0.552_284_749_8;

/// A corner from `p_in` through `corner` to `p_out`, rounded: a line to
/// `p_in`, then a cubic that leaves and meets the legs along them.
fn round_corner(path: &mut BezPath, p_in: Point, corner: Point, p_out: Point) {
    path.line_to(p_in);
    path.curve_to(
        p_in + (corner - p_in) * KAPPA,
        p_out + (corner - p_out) * KAPPA,
        p_out,
    );
}

/// The straight polyline `pts` with its inner corners rounded by
/// `radius` (each cut back at most half of an inner leg, the whole of an
/// end leg); a radius of 0 keeps sharp corners.
fn rounded_polyline(path: &mut BezPath, pts: &[Point], radius: f64) {
    let Some((&first, rest)) = pts.split_first() else {
        return;
    };
    path.move_to(first);
    let n = pts.len();
    for w in pts.windows(3).enumerate() {
        let (i, &[prev, corner, next]) = w else {
            continue;
        };
        let i = i + 1;
        let (lin, lout) = ((corner - prev).hypot(), (next - corner).hypot());
        let share = |end: bool| if end { 1.0 } else { 0.5 };
        let cut = radius
            .min(lin * share(i == 1))
            .min(lout * share(i + 2 == n));
        if cut <= 1e-9 || lin <= 1e-9 || lout <= 1e-9 {
            path.line_to(corner);
            continue;
        }
        let p_in = corner - (corner - prev) * (cut / lin);
        let p_out = corner + (next - corner) * (cut / lout);
        round_corner(path, p_in, corner, p_out);
    }
    if let Some(&last) = rest.last() {
        path.line_to(last);
    }
}

/// The arc round `center` at radius `r` from angle `from` to `to`,
/// added to `path` as a few clean curves, with no move to its start.
fn arc_to(path: &mut BezPath, center: Point, r: f64, from: f64, to: f64) {
    if to - from <= 1e-9 {
        return;
    }
    kurbo::Arc {
        center,
        radii: Vec2::new(r, r),
        start_angle: from,
        sweep_angle: to - from,
        x_rotation: 0.0,
    }
    .append_iter(0.01)
    .for_each(|el| path.push(el));
}

/// Whether a shape is a dimension group, without reading its data (cheap
/// enough for every frame).
pub fn is_dimension(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Group { .. }) && shape.data.iter().any(|(k, _)| k == DATA_KEY)
}

#[cfg(test)]
thread_local! {
    /// Walks made by [`dimension_artwork_ids`] on this thread, for tests.
    static ARTWORK_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The IDs of dimension groups and their generated children. Imported files
/// can preserve dimension metadata while changing shape IDs; old anchors can
/// then resolve to dimension artwork by coincidence.
fn dimension_artwork_ids(doc: &tracedraw_core::Document) -> std::collections::HashSet<ShapeId> {
    #[cfg(test)]
    ARTWORK_SCANS.with(|n| n.set(n.get() + 1));
    fn collect(s: &Shape, in_dimension: bool, ids: &mut std::collections::HashSet<ShapeId>) {
        let in_dimension = in_dimension || is_dimension(s);
        if in_dimension {
            ids.insert(s.id);
        }
        match &s.kind {
            ShapeKind::Group { children } => {
                children.iter().for_each(|c| collect(c, in_dimension, ids));
            }
            ShapeKind::ClipFrame { frame, contents } => {
                collect(frame, in_dimension, ids);
                contents.iter().for_each(|c| collect(c, in_dimension, ids));
            }
            _ => {}
        }
    }

    let mut ids = std::collections::HashSet::new();
    for shape in doc.all_layers().flat_map(|layer| &layer.shapes) {
        collect(shape, false, &mut ids);
    }
    ids
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

impl Dimension {
    /// A dimension of `measure` in `style`, its label the measured one.
    pub fn new(measure: Measure, style: DimensionStyle) -> Dimension {
        Dimension {
            measure,
            style,
            text: None,
            drawn: None,
            anchors: Vec::new(),
        }
    }

    /// The dimension a shape holds (a group made by the dimension tools).
    pub fn of(shape: &Shape) -> Option<Dimension> {
        if !matches!(shape.kind, ShapeKind::Group { .. }) {
            return None;
        }
        let (_, v) = shape.data.iter().find(|(k, _)| k == DATA_KEY)?;
        let d: Dimension = serde_json::from_str(v).ok()?;
        let ok = match d.measure {
            Measure::Linear { a, b, at } => finite(a) && finite(b) && finite(at),
            Measure::Angular { center, a, b, at } => {
                finite(center) && finite(a) && finite(b) && finite(at)
            }
        };
        ok.then_some(d)
    }

    /// The same dimension with its points moved through `t`.
    pub fn transformed(&self, t: Affine) -> Dimension {
        let measure = match self.measure {
            Measure::Linear { a, b, at } => Measure::Linear {
                a: t * a,
                b: t * b,
                at: t * at,
            },
            Measure::Angular { center, a, b, at } => Measure::Angular {
                center: t * center,
                a: t * a,
                b: t * b,
                at: t * at,
            },
        };
        Dimension {
            measure,
            ..self.clone()
        }
    }

    /// Measured point `i` (as [`Anchor::point`] counts them).
    pub fn point(&self, i: u8) -> Option<Point> {
        match (self.measure, i) {
            (Measure::Linear { a, .. } | Measure::Angular { a, .. }, 0) => Some(a),
            (Measure::Linear { b, .. } | Measure::Angular { b, .. }, 1) => Some(b),
            (Measure::Angular { center, .. }, 2) => Some(center),
            _ => None,
        }
    }

    /// Measured point `i` moved to `p`.
    fn set_point(&mut self, i: u8, p: Point) {
        match (&mut self.measure, i) {
            (Measure::Linear { a, .. } | Measure::Angular { a, .. }, 0) => *a = p,
            (Measure::Linear { b, .. } | Measure::Angular { b, .. }, 1) => *b = p,
            (Measure::Angular { center, .. }, 2) => *center = p,
            _ => {}
        }
    }

    /// The measured value: page millimetres for a length, degrees for an
    /// angle.
    pub fn value(&self) -> f64 {
        match self.measure {
            Measure::Linear { a, b, .. } => (b - a).hypot(),
            Measure::Angular { center, a, b, .. } => sweep(center, a, b).to_degrees(),
        }
    }

    /// The measured value as the label shows it: the number with the
    /// style's decimals and the units' sign when shown.
    pub fn value_text(&self, drawing_units: Units) -> String {
        let s = &self.style;
        let decimals = s.precision.min(6) as usize;
        match self.measure {
            Measure::Linear { .. } => {
                let units = if s.units.is_empty() {
                    drawing_units
                } else {
                    Units::from_id(&s.units)
                };
                if s.feet_inches {
                    // Feet and inches carry their own signs (#4056).
                    let inches = Units::Inches.world_from_mm(self.value());
                    return feet_inches_text(inches, s.fractional, s.precision);
                }
                let v = units.world_from_mm(self.value());
                let unit = if s.show_units {
                    format!(" {}", units.short())
                } else {
                    String::new()
                };
                if s.fractional {
                    format!("{}{unit}", fraction_text(v, s.precision))
                } else {
                    format!("{v:.decimals$}{unit}")
                }
            }
            Measure::Angular { .. } => {
                let unit = if s.show_units { "\u{b0}" } else { "" };
                format!("{:.decimals$}{unit}", self.value())
            }
        }
    }

    /// The label: the text typed for it, else prefix, value, units,
    /// suffix.
    pub fn label(&self, drawing_units: Units) -> String {
        match &self.text {
            Some(t) => t.clone(),
            None => format!(
                "{}{}{}",
                self.style.prefix,
                self.value_text(drawing_units),
                self.style.suffix
            ),
        }
    }

    /// The label's font: the style's, else `font` (that of new text).
    fn font<'a>(&'a self, font: &'a str) -> &'a str {
        if self.style.font.trim().is_empty() {
            font
        } else {
            self.style.font.as_str()
        }
    }

    /// The same dimension, noting how its label is drawn now.
    pub fn noting_drawn(mut self, font: &str, drawing_units: Units) -> Dimension {
        self.drawn = Some(self.drawn_label(font, drawing_units));
        self
    }

    fn drawn_label(&self, font: &str, drawing_units: Units) -> DrawnLabel {
        DrawnLabel {
            text: self.label(drawing_units),
            value: self.value_text(drawing_units),
            font: self.font(font).to_string(),
            scale: crate::app::drawing_scale(),
        }
    }

    /// The dimension with what was done to the children of its group `g`
    /// read back (`None` when nothing was): a label edited in place, its
    /// font, size and colour; a label deleted brings the measured one
    /// back, as does a part missing; an empty label changes nothing while
    /// it is being typed (`editing`; when its editing ends it is
    /// deleted), else it brings the measured one back. Compared with
    /// how the label was last drawn, so new units or a new default font
    /// leave it as it is; `seen` stands for that for a dimension saved
    /// before labels were noted, from when an edit of it began. Only the
    /// first span's font and size are read; bold, italic and the looks of
    /// other spans go.
    pub fn read_back(
        &self,
        g: &Shape,
        seen: Option<&DrawnLabel>,
        editing: Option<ShapeId>,
    ) -> Option<Dimension> {
        let ShapeKind::Group { children } = &g.kind else {
            return None;
        };
        // A dimension saved before labels were noted has nothing to compare
        // with: its label reads as drawn (new units or a new default font
        // since would look like an edit).
        let Some(drawn) = self.drawn.clone().or_else(|| seen.cloned()) else {
            return (children.len() != 3).then(|| self.clone());
        };
        let mut next = self.clone();
        let mut redraw = children.len() != 3;
        let label = children
            .iter()
            .find(|c| matches!(c.kind, ShapeKind::Text { .. }));
        match label.map(|l| (l, &l.kind)) {
            Some((l, ShapeKind::Text { spans, .. })) => {
                let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                let blank = text.trim().is_empty();
                if blank && editing != Some(l.id) {
                    next.text = None;
                    redraw = true;
                } else if text != drawn.text && !blank {
                    if let Some(i) = find_value(&text, &drawn.value) {
                        next.text = None;
                        next.style.prefix = text[..i].to_string();
                        next.style.suffix = text[i + drawn.value.len()..].to_string();
                    } else {
                        next.text = Some(text);
                    }
                }
                if let Some(sp) = spans.first() {
                    if sp.font_family != drawn.font && !sp.font_family.trim().is_empty() {
                        next.style.font = sp.font_family.clone();
                    }
                    let size = self.style.text_size.clamp(1.0, 500.0);
                    if sp.size_pt.is_finite() && (sp.size_pt - size).abs() > 1e-9 {
                        next.style.text_size = sp.size_pt.clamp(1.0, 500.0);
                    }
                    // The text background set on the label stays when its
                    // colour changes or the object it measures moves.
                    next.style.text_background = sp.background.clone();
                }
                if let Fill::Solid(c) = l.fill {
                    next.style.text_color = c;
                }
                // The lines' outline colour (an outline colour picked for
                // the dimension).
                let lines = children
                    .iter()
                    .find(|c| matches!(c.kind, ShapeKind::Path { .. }));
                if let Some(st) = lines.and_then(|c| c.stroke.as_ref()) {
                    next.style.line_color = st.color;
                }
            }
            _ => next.text = None,
        }
        (next != *self || redraw).then_some(next)
    }

    /// The group's children: lines, arrowheads, label (ids from `ids`).
    pub fn shapes(&self, ids: [ShapeId; 3], font: &str, drawing_units: Units) -> [Shape; 3] {
        let text = self.label(drawing_units);
        let font = self.font(font);
        let (ext_gap, overshoot) = self.style.lengths();
        let mut label = Shape::new(
            ids[2],
            ShapeKind::Text {
                spans: vec![TextSpan::new(
                    text.clone(),
                    font.to_string(),
                    self.style.text_size.clamp(1.0, 500.0),
                )],
                origin: Point::ZERO,
                frame: None,
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            },
        );
        if let ShapeKind::Text { spans, .. } = &mut label.kind {
            spans[0].background = self.style.text_background.clone();
        }
        label.fill = Fill::Solid(self.style.text_color);
        label.stroke = None;
        // The label's own box: its width and how far it reaches below and
        // above its baseline.
        let tb = label.local_path().bounding_box();
        let tb = if tb.width().is_finite() && tb.height().is_finite() && tb.width() > 0.0 {
            tb
        } else {
            // No outlines (no font): a box from the size alone.
            let h = self.style.text_size * 25.4 / 72.0;
            Rect::new(0.0, 0.0, h * 0.55 * text.chars().count() as f64, h * 0.7)
        };
        let mut lines = BezPath::new();
        let mut arrows = BezPath::new();
        // The open and tick marks are strokes, drawn with the lines.
        let mut marks = BezPath::new();
        let style = self.style.arrows;
        // Arrowheads grow with a thick line, or the line covers them
        // (#4319).
        let k = self.style.arrow_scale();
        let (arrow_len, arrow_half) = (ARROW_LEN * k, ARROW_HALF * k);
        let mut arrow = |tip: Point, back_dir: Vec2| {
            let n = Vec2::new(-back_dir.y, back_dir.x);
            let back = tip + back_dir * arrow_len;
            match style {
                ArrowStyle::Filled => {
                    arrows.move_to(tip);
                    arrows.line_to(back + n * arrow_half);
                    arrows.line_to(back - n * arrow_half);
                    arrows.close_path();
                }
                ArrowStyle::Open => {
                    marks.move_to(back + n * arrow_half);
                    marks.line_to(tip);
                    marks.line_to(back - n * arrow_half);
                }
                ArrowStyle::Dot => {
                    arrows.extend(kurbo::Circle::new(tip, arrow_half).path_elements(0.01));
                }
                ArrowStyle::Tick => {
                    // At 45 degrees across the line.
                    let d = (n + back_dir) * (arrow_len * 0.5 / 2f64.sqrt());
                    marks.move_to(tip - d);
                    marks.line_to(tip + d);
                }
                ArrowStyle::None => {}
            }
        };
        let pos = self.style.text_position;
        match self.measure {
            Measure::Linear { a, b, at } => {
                let len = (b - a).hypot();
                let dir = if len > 1e-9 {
                    (b - a) / len
                } else {
                    Vec2::new(1.0, 0.0)
                };
                let n = Vec2::new(-dir.y, dir.x);
                let off = (at - a).dot(n);
                let side = if off < 0.0 { -n } else { n };
                let (a2, b2) = (a + n * off, b + n * off);
                // Extension lines, from a gap off the measured points to
                // past the dimension line.
                let gap = ext_gap.min(off.abs());
                let joined = self.style.joined;
                if !joined {
                    for (p, q) in [(a, a2), (b, b2)] {
                        lines.move_to(p + side * gap);
                        lines.line_to(q + side * overshoot);
                    }
                }
                let (a1, b1) = (a + side * gap, b + side * gap);
                // The label reads left to right, upright.
                let read = if dir.x < -1e-9 || (dir.x.abs() <= 1e-9 && dir.y < 0.0) {
                    -dir
                } else {
                    dir
                };
                let up = Vec2::new(-read.y, read.x);
                let horizontal = self.style.horizontal_text;
                // How far the label reaches along the line from its middle.
                let half = if horizontal {
                    (tb.width() * dir.x.abs() + tb.height() * dir.y.abs()) / 2.0
                } else {
                    tb.width() / 2.0
                };
                // The label's middle on the line: the line's middle,
                // toward either end, or past an extension line (#1500).
                let along = self.style.label_along;
                let arrow_len = if self.style.arrows == ArrowStyle::None {
                    0.0
                } else {
                    arrow_len
                };
                let mid = a2.midpoint(b2) + dir * along.offset(len, half, arrow_len);
                // The dimension line, with a gap for a centred label.
                // Joined, the extension lines run into it in a corner
                // (#641).
                let radius = self.style.radius();
                if pos == TextPosition::Centered && !along.outside() && len > 2.0 * (half + GAP) {
                    let (g1, g2) = (mid - dir * (half + GAP), mid + dir * (half + GAP));
                    if joined {
                        rounded_polyline(&mut lines, &[a1, a2, g1], radius);
                        rounded_polyline(&mut lines, &[g2, b2, b1], radius);
                    } else {
                        lines.move_to(a2);
                        lines.line_to(g1);
                        lines.move_to(g2);
                        lines.line_to(b2);
                    }
                } else if joined {
                    rounded_polyline(&mut lines, &[a1, a2, b2, b1], radius);
                } else {
                    lines.move_to(a2);
                    lines.line_to(b2);
                }
                // A label outside the extension lines above or below the
                // line sits on the line run on to its far edge.
                if along.outside() && pos != TextPosition::Centered {
                    let (end, out) = if along == LabelAlong::OutsideStart {
                        (a2, -dir)
                    } else {
                        (b2, dir)
                    };
                    lines.move_to(end);
                    lines.line_to(mid + out * half);
                }
                arrow(a2, dir);
                arrow(b2, -dir);
                if horizontal {
                    // Upright, its middle off the line's middle by its
                    // reach across the line.
                    let reach = (tb.width() * up.x.abs() + tb.height() * up.y.abs()) / 2.0;
                    let c = match pos {
                        TextPosition::Above => mid + up * (GAP + reach),
                        TextPosition::Below => mid - up * (GAP + reach),
                        TextPosition::Centered => mid,
                    };
                    let origin = c - Vec2::new(tb.x0 + tb.width() / 2.0, (tb.y0 + tb.y1) / 2.0);
                    label.transform = Affine::translate(origin.to_vec2());
                } else {
                    let baseline = match pos {
                        TextPosition::Above => mid + up * (GAP - tb.y0),
                        TextPosition::Below => mid - up * (GAP + tb.y1),
                        TextPosition::Centered => mid - up * ((tb.y0 + tb.y1) / 2.0),
                    };
                    let origin = baseline - read * (tb.x0 + half);
                    label.transform =
                        Affine::translate(origin.to_vec2()) * Affine::rotate(read.atan2());
                }
            }
            Measure::Angular { center, a, b, at } => {
                let a0 = (a - center).atan2();
                let sw = sweep(center, a, b);
                let r = (at - center).hypot().max(1.0);
                let ray = |t: f64| Vec2::new(t.cos(), t.sin());
                let joined = self.style.joined && sw > 1e-6;
                if !joined {
                    for t in [a0, a0 + sw] {
                        lines.move_to(center + ray(t) * ext_gap.min(r));
                        lines.line_to(center + ray(t) * (r + overshoot));
                    }
                }
                let mid = a0 + sw / 2.0;
                let (w, h) = (tb.width(), tb.height());
                // A centred label leaves a gap in the arc.
                let gap = if pos == TextPosition::Centered {
                    ((w / 2.0 + GAP) / r).min(sw / 2.0)
                } else {
                    0.0
                };
                let a1 = a0 + sw;
                if joined {
                    // From the first side's gap out to the arc, round it
                    // and back in along the second side (#641). Each
                    // corner is cut by the radius along the side and the
                    // same length along the arc.
                    let g = ext_gap.min(r);
                    let piece = if gap > 0.0 { sw / 2.0 - gap } else { sw / 2.0 };
                    let cut = self
                        .style
                        .radius()
                        .min(r - g)
                        .min(r * piece.max(0.0))
                        .max(0.0);
                    let delta = cut / r;
                    lines.move_to(center + ray(a0) * g);
                    if cut > 1e-9 {
                        round_corner(
                            &mut lines,
                            center + ray(a0) * (r - cut),
                            center + ray(a0) * r,
                            center + ray(a0 + delta) * r,
                        );
                    } else {
                        lines.line_to(center + ray(a0) * r);
                    }
                    if gap > 0.0 {
                        arc_to(&mut lines, center, r, a0 + delta, mid - gap);
                        lines.move_to(center + ray(mid + gap) * r);
                        arc_to(&mut lines, center, r, mid + gap, a1 - delta);
                    } else {
                        arc_to(&mut lines, center, r, a0 + delta, a1 - delta);
                    }
                    if cut > 1e-9 {
                        // Out of the arc into the second side.
                        let (from, corner, to) = (
                            center + ray(a1 - delta) * r,
                            center + ray(a1) * r,
                            center + ray(a1) * (r - cut),
                        );
                        lines.curve_to(
                            from + (corner - from) * KAPPA,
                            to + (corner - to) * KAPPA,
                            to,
                        );
                    }
                    lines.line_to(center + ray(a1) * g);
                }
                // The arc as a few clean curves (#640), broken for a
                // centred label.
                let mut arc = |from: f64, to: f64| {
                    if to - from <= 1e-9 {
                        return;
                    }
                    lines.move_to(center + ray(from) * r);
                    arc_to(&mut lines, center, r, from, to);
                };
                if joined {
                    // Drawn above.
                } else if gap > 0.0 {
                    arc(a0, mid - gap);
                    arc(mid + gap, a0 + sw);
                } else {
                    arc(a0, a0 + sw);
                }
                // Arrowheads along the arc at both ends.
                if sw > 1e-6 {
                    arrow(center + ray(a0) * r, Vec2::new(-a0.sin(), a0.cos()));
                    arrow(center + ray(a1) * r, Vec2::new(a1.sin(), -a1.cos()));
                }
                // The label upright, its middle out from, on or inside the
                // arc.
                let reach = (w * mid.cos().abs() + h * mid.sin().abs()) / 2.0;
                let p = match pos {
                    TextPosition::Above => center + ray(mid) * (r + GAP + reach),
                    TextPosition::Centered => center + ray(mid) * r,
                    TextPosition::Below => center + ray(mid) * (r - GAP - reach).max(0.0),
                };
                let origin = p - Vec2::new(tb.x0 + w / 2.0, (tb.y0 + tb.y1) / 2.0);
                label.transform = Affine::translate(origin.to_vec2());
            }
        }
        lines.extend(marks);
        let mut line = Shape::new(
            ids[0],
            ShapeKind::Path {
                path: lines,
                closed: false,
            },
        );
        line.fill = Fill::None;
        let mut stroke = if self.style.line_width > 1e-9 {
            Stroke::new(self.style.line_color, self.style.line_width.min(50.0))
        } else {
            Stroke::hairline(self.style.line_color)
        };
        if self.style.round_ends {
            stroke.cap = tracedraw_core::LineCap::Round;
            stroke.join = tracedraw_core::LineJoin::Round;
        }
        line.stroke = Some(stroke);
        let mut heads = Shape::new(
            ids[1],
            ShapeKind::Path {
                path: arrows,
                closed: true,
            },
        );
        heads.fill = Fill::Solid(self.style.line_color);
        heads.stroke = None;
        [line, heads, label]
    }
}

/// The counterclockwise angle at `center` from `a` to `b`, 0 to a turn.
fn sweep(center: Point, a: Point, b: Point) -> f64 {
    let s = (b - center).atan2() - (a - center).atan2();
    if s < 0.0 {
        s + std::f64::consts::TAU
    } else {
        s
    }
}

/// The group that draws the dimension `d`: its lines, arrowheads and
/// label (ids `ids`) in a group `group` that keeps the dimension, so it
/// stays live. Scripts make theirs with it too (#2348).
pub fn group_of(
    d: Dimension,
    ids: [ShapeId; 3],
    group: ShapeId,
    font: &str,
    drawing_units: Units,
) -> Shape {
    let d = d.noting_drawn(font, drawing_units);
    let children = d.shapes(ids, font, drawing_units);
    let mut g = Shape::new(
        group,
        ShapeKind::Group {
            children: children.to_vec(),
        },
    );
    g.data = with_data(Vec::new(), &d);
    g
}

pub(crate) fn with_data(mut data: Vec<(String, String)>, d: &Dimension) -> Vec<(String, String)> {
    data.retain(|(k, _)| k != DATA_KEY);
    if let Ok(v) = serde_json::to_string(d) {
        data.push((DATA_KEY.into(), v));
    }
    data
}

/// The anchors of `d`'s points (page space) that sit on a node of an
/// object of `layers`, or else on one of its segments (an edge, its
/// midpoint or any point along it, #1178): within `tol` mm of it. A node
/// wins over a segment, so a corner stays a corner. The Dimension tool
/// reaches 3 pixels. Scripts can anchor at explicit coordinates, including
/// coordinates of objects inside a closed clip frame (#2348).
pub(crate) fn anchors_on(
    layers: &[&tracedraw_core::Layer],
    d: &Dimension,
    tol: f64,
) -> Vec<Anchor> {
    anchors_on_with_edge_tol(layers, d, tol, tol, true)
}

fn collect_measurable_shapes<'a>(
    s: &'a Shape,
    parent: Affine,
    include_clip_contents: bool,
    out: &mut Vec<(&'a Shape, Affine)>,
) {
    if is_dimension(s) || !s.visible {
        return;
    }
    match &s.kind {
        ShapeKind::Group { children } => {
            let next = parent * s.transform;
            for c in children {
                collect_measurable_shapes(c, next, include_clip_contents, out);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            let next = parent * s.transform;
            collect_measurable_shapes(frame, next, include_clip_contents, out);
            if include_clip_contents {
                for c in contents {
                    collect_measurable_shapes(c, next, include_clip_contents, out);
                }
            }
        }
        _ => out.push((s, parent)),
    }
}

fn anchors_on_with_edge_tol(
    layers: &[&tracedraw_core::Layer],
    d: &Dimension,
    node_tol: f64,
    edge_tol: f64,
    include_clip_contents: bool,
) -> Vec<Anchor> {
    use tracedraw_core::geometry::ParamCurveNearest;
    let reach = node_tol.max(edge_tol);
    let mut shapes = Vec::new();
    for layer in layers {
        if !layer.visible {
            continue;
        }
        for s in &layer.shapes {
            collect_measurable_shapes(s, Affine::IDENTITY, include_clip_contents, &mut shapes);
        }
    }
    let mut out = Vec::new();
    for i in 0..3u8 {
        let Some(p) = d.point(i) else {
            continue;
        };
        let mut node_best: Option<(Anchor, f64)> = None;
        let mut edge_best: Option<(Anchor, f64)> = None;
        for &(s, parent) in &shapes {
            let path = parent * s.page_path();
            if !path.bounding_box().inflate(reach, reach).contains(p) {
                continue;
            }
            for (node, q) in tracedraw_core::nodes::nodes(&path).into_iter().enumerate() {
                let dist = (q.pos - p).hypot();
                if dist <= node_tol && node_best.is_none_or(|b| dist < b.1) {
                    let a = Anchor {
                        point: i,
                        shape: s.id,
                        node,
                        segment: None,
                    };
                    node_best = Some((a, dist));
                }
            }
            if node_best.is_some() {
                continue;
            }
            for (index, seg) in path.segments().enumerate() {
                let n = seg.nearest(p, 1e-6);
                let dist = n.distance_sq.sqrt();
                if dist <= edge_tol && edge_best.is_none_or(|b| dist < b.1) {
                    let a = Anchor {
                        point: i,
                        shape: s.id,
                        node: 0,
                        segment: Some((index, n.t)),
                    };
                    edge_best = Some((a, dist));
                }
            }
        }
        out.extend(node_best.or(edge_best).map(|b| b.0));
    }
    out
}

/// How far Add Dimensions puts the dimension lines from the box they
/// measure, mm.
pub const ADD_DIMENSIONS_GAP: f64 = 5.0;

/// The page box of a dimension group's label, if it has one.
fn label_bounds(g: &Shape) -> Option<Rect> {
    let ShapeKind::Group { children } = &g.kind else {
        return None;
    };
    children
        .iter()
        .filter(|c| matches!(c.kind, ShapeKind::Text { .. }))
        .map(|c| (g.transform * c.transform).transform_rect_bbox(c.local_bounds()))
        .find(|b| b.is_finite())
}

/// The dimensions Add Dimensions draws for the box `r` (page space, y
/// up): its width along the bottom and its height along the right, each
/// `gap` (mm, [`ADD_DIMENSIONS_GAP`] unless set in the Dimension tool's
/// options, #3530) away from it.
pub fn box_measures(r: Rect, gap: f64) -> [Measure; 2] {
    [
        Measure::Linear {
            a: Point::new(r.x0, r.y0),
            b: Point::new(r.x1, r.y0),
            at: Point::new((r.x0 + r.x1) / 2.0, r.y0 - gap),
        },
        Measure::Linear {
            a: Point::new(r.x1, r.y0),
            b: Point::new(r.x1, r.y1),
            at: Point::new(r.x1 + gap, (r.y0 + r.y1) / 2.0),
        },
    ]
}

impl App {
    /// A new dimension on the active layer, in the bar's style, one undo
    /// step.
    pub fn add_dimension(&mut self, measure: Measure, label: &'static str) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let g = self.dimension_group(measure);
        let group = g.id;
        if let Err(e) = self.engine.run_batch(
            label,
            &[Command::AddShape {
                layer,
                shape: g.clone(),
            }],
        ) {
            self.status = e.to_string();
            return;
        }
        // A macro being recorded makes it again (#2348).
        self.note_recorded(&[Command::AddShape { layer, shape: g }]);
        self.select(vec![group]);
    }

    /// Object > Insert > Add Dimensions: a horizontal dimension along the
    /// bottom and a vertical one along the right of the selection's box,
    /// or with `each`, of every selected object's own box, in the
    /// Dimension tool's style and units, [`ADD_DIMENSIONS_GAP`] away; one
    /// undo step. Dimensions in the selection are not measured. The new
    /// dimensions are selected.
    pub fn add_dimensions(&mut self, each: bool) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let boxes: Vec<Rect> = self
            .selected_shapes()
            .iter()
            .filter(|s| !is_dimension(s))
            .map(|s| s.bounds())
            .filter(|r| r.is_finite() && (r.width() > 1e-9 || r.height() > 1e-9))
            .collect();
        let boxes = if each {
            boxes
        } else {
            boxes
                .into_iter()
                .reduce(|a, b| a.union(b))
                .into_iter()
                .collect()
        };
        let mut cmds = Vec::new();
        let mut ids = Vec::new();
        let gap = self.add_dimensions_gap();
        for r in boxes {
            for (i, m) in box_measures(r, gap).into_iter().enumerate() {
                // A flat box has no height (or width) to measure.
                let extent = if i == 0 { r.width() } else { r.height() };
                if extent <= 1e-9 {
                    continue;
                }
                let mut g = self.dimension_group(m);
                // A label too large for the gap (a large font) would sit
                // over the object: the line moves out until it clears
                // the box (#5445).
                let push = label_bounds(&g).map_or(0.0, |l| {
                    if i == 0 {
                        l.y1 - r.y0
                    } else {
                        r.x1 - l.x0
                    }
                });
                if push > 1e-9 && push.is_finite() {
                    let m = box_measures(r, gap + push)[i];
                    g = self.dimension_group(m);
                }
                ids.push(g.id);
                cmds.push(Command::AddShape { layer, shape: g });
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Add Dimensions", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.note_recorded(&cmds);
        self.select(ids);
    }

    /// How far Add Dimensions puts its lines from the box, mm: the
    /// distance set in the Dimension tool's options, never less than 0 or
    /// more than a metre.
    pub fn add_dimensions_gap(&self) -> f64 {
        let g = self.settings.add_dimensions_gap;
        if g.is_finite() {
            g.clamp(0.0, 1000.0)
        } else {
            ADD_DIMENSIONS_GAP
        }
    }

    /// A dimension group for `measure` in the bar's style, its points held
    /// to the objects they sit on.
    pub(crate) fn dimension_group(&mut self, measure: Measure) -> Shape {
        let mut d = Dimension::new(measure, self.style_for(&measure));
        d.anchors = self.anchors_for(&d);
        let ids = [
            self.engine.new_shape_id(),
            self.engine.new_shape_id(),
            self.engine.new_shape_id(),
        ];
        let group = self.engine.new_shape_id();
        group_of(d, ids, group, &self.text_font, self.units)
    }

    /// The anchors of `d`'s points (page space) that sit on a node of an
    /// object on the page, or else on one of its segments: within 3
    /// pixels of it (see [`anchors_on`]).
    fn anchors_for(&self, d: &Dimension) -> Vec<Anchor> {
        let node_tol = (3.0 / self.view.zoom.max(1e-6) as f64).max(1e-3);
        let edge_tol = self.snap_tolerance().max(node_tol);
        anchors_on_with_edge_tol(&self.page_layers(), d, node_tol, edge_tol, false)
    }

    /// `d` (dimension group `g`'s) with its anchored points on their nodes
    /// or segments again, the dimension line or arc moved as far as they
    /// moved on average; anchors whose object, node or segment is gone
    /// let go. `None` when
    /// nothing changes. A dimension moved on its own (its group has a
    /// transform the anchored points do not follow) stays held (#1492):
    /// its anchored points go back on the object and only the rest (the
    /// dimension line or arc, and a point held to nothing) keeps the
    /// group's transform. Only Break Apart frees it.
    fn follow_anchors(
        &self,
        g: &Shape,
        d: &Dimension,
        dimension_artwork: &std::collections::HashSet<ShapeId>,
    ) -> Option<Dimension> {
        if d.anchors.is_empty() {
            return None;
        }
        let doc = self.doc();
        let parent = doc.parent_transform(g.id).unwrap_or(Affine::IDENTITY);
        let to_page = parent * g.transform;
        if to_page.determinant().abs() <= 1e-12 {
            // Flattened: no space to bring the held points back into.
            return None;
        }
        let to_local = to_page.inverse();
        let mut next = d.clone();
        next.anchors.clear();
        let mut moved: Vec<Vec2> = Vec::new();
        for a in &d.anchors {
            // Dimension metadata can outlive its ShapeIds in interchange
            // files. Do not follow an ID that now names dimension artwork.
            if dimension_artwork.contains(&a.shape) {
                continue;
            }
            let target = doc
                .find_shape(a.shape)
                .and_then(|s| a.place_on(s))
                .map(|q| doc.parent_transform(a.shape).unwrap_or(Affine::IDENTITY) * q)
                .map(|q| to_local * q);
            let (Some(target), Some(now)) = (target, d.point(a.point)) else {
                continue;
            };
            next.anchors.push(*a);
            if (target - now).hypot() > 1e-9 {
                moved.push(target - now);
                next.set_point(a.point, target);
            }
        }
        if moved.is_empty() && next.anchors.len() == d.anchors.len() {
            return None;
        }
        // Moved by itself, not with what it measures: the held points are
        // back on the object (in the group's own space, so the group's
        // transform, baked in when it is drawn again, leaves them there),
        // while the line or arc keeps the move.
        let by_itself = g.transform != Affine::IDENTITY;
        // The line or arc moves only when what it measures moved as one
        // (every held point by the same step); an object resized or
        // reshaped under one end leaves it in place, so a distance that
        // did not change keeps its dimension where it was (#4224).
        let rigid = moved.len() == d.anchors.len()
            && moved
                .first()
                .is_some_and(|m0| moved.iter().all(|m| (*m - *m0).hypot() <= 1e-6));
        if !moved.is_empty() && !by_itself && rigid {
            let shift = moved.iter().fold(Vec2::ZERO, |s, v| s + *v) / moved.len() as f64;
            match &mut next.measure {
                Measure::Linear { at, .. } | Measure::Angular { at, .. } => *at += shift,
            }
        } else if !moved.is_empty() && !by_itself {
            // Resized under it: a linear dimension's line keeps its
            // distance from the measured points, following them across
            // the line by as much as they moved on average, so one along
            // an edge stays outside it when the object grows in
            // proportion (#4431); along the line it stays (#4224).
            if let Measure::Linear { a, b, .. } = d.measure {
                let len = (b - a).hypot();
                let across: Vec<f64> = if len > 1e-9 {
                    let dir = (b - a) / len;
                    let n = Vec2::new(-dir.y, dir.x);
                    d.anchors
                        .iter()
                        .filter_map(|an| {
                            let was = d.point(an.point)?;
                            let now = next.point(an.point)?;
                            Some((now - was).dot(n))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                // Only when both ends are held: one end alone moving
                // across turns the line, which stays where it was.
                if let (true, Measure::Linear { at, .. }) = (across.len() == 2, &mut next.measure) {
                    let dir = (b - a) / len;
                    *at += Vec2::new(-dir.y, dir.x) * ((across[0] + across[1]) / 2.0);
                }
            }
        }
        Some(next)
    }

    /// Parallel, Horizontal or Vertical and Segment dimensions: from `a` to
    /// `b`, the line through `offset_at`.
    pub fn create_dimension(&mut self, a: Point, b: Point, offset_at: Point) {
        self.add_dimension(
            Measure::Linear {
                a,
                b,
                at: offset_at,
            },
            "Dimension",
        );
    }

    /// An angular dimension: at `center` from `a` to `b`, the arc through
    /// `label_at`.
    pub fn create_angular_dimension(&mut self, center: Point, a: Point, b: Point, label_at: Point) {
        self.add_dimension(
            Measure::Angular {
                center,
                a,
                b,
                at: label_at,
            },
            "Angular Dimension",
        );
    }

    /// The commands that draw dimension group `g` (as it is in its
    /// parent) again from `d`, its own transform baked in.
    fn redraw_commands(&mut self, g: &Shape, d: &Dimension) -> Vec<Command> {
        let ids = match &g.kind {
            ShapeKind::Group { children } if children.len() == 3 => {
                [children[0].id, children[1].id, children[2].id]
            }
            _ => [
                self.engine.new_shape_id(),
                self.engine.new_shape_id(),
                self.engine.new_shape_id(),
            ],
        };
        redraw_with(self.doc(), g, d, ids, &self.text_font, self.units)
    }
}

/// The settings of a dimension style that `after` changes from `before`,
/// by the names the style is saved with.
fn style_changes(
    before: &DimensionStyle,
    after: &DimensionStyle,
) -> serde_json::Map<String, serde_json::Value> {
    let (Ok(serde_json::Value::Object(b)), Ok(serde_json::Value::Object(a))) =
        (serde_json::to_value(before), serde_json::to_value(after))
    else {
        return serde_json::Map::new();
    };
    a.into_iter().filter(|(k, v)| b.get(k) != Some(v)).collect()
}

/// `style` with the settings `changes` names (by the names the style is
/// saved with) set as it gives them; an unknown name or a value of the
/// wrong kind is an error.
pub(crate) fn style_with(
    style: &DimensionStyle,
    changes: &serde_json::Map<String, serde_json::Value>,
) -> Result<DimensionStyle, String> {
    let serde_json::Value::Object(mut s) = serde_json::to_value(style).map_err(|e| e.to_string())?
    else {
        return Err("no style".into());
    };
    let known: Vec<String> = match serde_json::to_value(DimensionStyle {
        text_background: Some(Fill::Solid(Color::BLACK)),
        ..DimensionStyle::default()
    }) {
        Ok(serde_json::Value::Object(m)) => m.keys().cloned().collect(),
        _ => Vec::new(),
    };
    for (k, v) in changes {
        if !known.contains(k) {
            return Err(format!("no dimension style setting {k:?}"));
        }
        s.insert(k.clone(), v.clone());
    }
    serde_json::from_value(serde_json::Value::Object(s)).map_err(|e| e.to_string())
}

/// The commands drawing the dimension group `g` again as `d` says, its
/// parts taking `ids`; a script's dimension style goes the same way as
/// the bar's (#4026).
pub(crate) fn redraw_with(
    doc: &tracedraw_core::Document,
    g: &Shape,
    d: &Dimension,
    ids: [ShapeId; 3],
    font: &str,
    units: Units,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    let t = g.transform;
    let d = if t != Affine::IDENTITY && t.determinant().abs() > 1e-12 {
        // The group's transform goes into the points, the group back to
        // none (in page space: about its parent).
        let parent = doc.parent_transform(g.id).unwrap_or(Affine::IDENTITY);
        cmds.push(Command::TransformShapes {
            shapes: vec![g.id],
            transform: parent * t.inverse() * parent.inverse(),
        });
        d.transformed(t)
    } else {
        d.clone()
    };
    let d = d.noting_drawn(font, units);
    let children = d.shapes(ids, font, units);
    cmds.push(Command::SetShapeKind {
        shape: g.id,
        kind: ShapeKind::Group {
            children: children.to_vec(),
        },
    });
    cmds.push(Command::SetObjectData {
        shape: g.id,
        data: with_data(g.data.clone(), &d),
    });
    cmds
}

impl App {
    /// The selected dimensions.
    pub fn selected_dimensions(&self) -> Vec<(ShapeId, Dimension)> {
        self.selection
            .iter()
            .filter_map(|id| {
                let s = self.doc().find_shape(*id)?;
                Dimension::of(s).map(|d| (*id, d))
            })
            .collect()
    }

    /// The style a new dimension measuring `measure` takes: the bar's,
    /// with the angular decimals, sign, prefix and suffix for an angle.
    pub fn style_for(&self, measure: &Measure) -> DimensionStyle {
        match measure {
            Measure::Linear { .. } => self.dimension_style.clone(),
            Measure::Angular { .. } => self.settings.angular_dimension.apply(&self.dimension_style),
        }
    }

    /// The style the bar shows with nothing selected: the angular tool's
    /// for it, else the linear one.
    pub fn new_dimension_style(&self) -> DimensionStyle {
        if self.tool == crate::tools::Tool::AngularDimension {
            self.settings.angular_dimension.apply(&self.dimension_style)
        } else {
            self.dimension_style.clone()
        }
    }

    /// Change the style new dimensions take and the selected ones have,
    /// one undo step for the selected ones.
    pub fn set_dimension_style(&mut self, f: impl Fn(&mut DimensionStyle)) {
        if self.tool == crate::tools::Tool::AngularDimension {
            // The angular tool's bar: its decimals, sign, prefix and
            // suffix are the angular ones, the rest is shared.
            let linear = self.dimension_style.clone();
            let mut angular = self.settings.angular_dimension.apply(&linear);
            f(&mut angular);
            self.settings.angular_dimension = AngularDefaults::from_style(&angular);
            self.dimension_style = DimensionStyle {
                precision: linear.precision,
                show_units: linear.show_units,
                prefix: linear.prefix,
                suffix: linear.suffix,
                ..angular
            };
        } else {
            f(&mut self.dimension_style);
        }
        let mut cmds = Vec::new();
        let mut changed = serde_json::Map::new();
        for (id, mut d) in self.selected_dimensions() {
            let before = d.style.clone();
            f(&mut d.style);
            if d.style == before {
                continue;
            }
            changed.extend(style_changes(&before, &d.style));
            let Some(g) = self.doc().find_shape(id).cloned() else {
                continue;
            };
            cmds.extend(self.redraw_commands(&g, &d));
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Dimension Style", &cmds) {
            self.status = e.to_string();
            return;
        }
        // A macro being recorded sets the same on the dimensions selected
        // when it plays back (#4026).
        if !changed.is_empty() {
            let style = serde_json::Value::Object(changed).to_string();
            self.note_recorded_line(&format!("ActiveSelection.SetDimensionStyle({style});\n"));
        }
    }

    /// The first selected dimension (its data read once).
    pub fn first_selected_dimension(&self) -> Option<Dimension> {
        self.selection
            .iter()
            .find_map(|id| self.doc().find_shape(*id).and_then(Dimension::of))
    }

    /// The label of the dimension at `p` (page space), when the pointer is
    /// on it: the text to edit in place (#644).
    pub fn dimension_label_at(&self, p: Point) -> Option<ShapeId> {
        self.dimension_and_label_at(p).map(|(_, label)| label)
    }

    /// [`App::dimension_label_at`], with the dimension's group.
    fn dimension_and_label_at(&self, p: Point) -> Option<(ShapeId, ShapeId)> {
        let id = self.hit_test(p)?;
        let doc = self.doc();
        // In focus mode on a dimension the label itself is hit.
        fn holding(shapes: &[Shape], id: ShapeId) -> Option<&Shape> {
            shapes.iter().find_map(|s| match &s.kind {
                ShapeKind::Group { children } => {
                    if children.iter().any(|c| c.id == id) {
                        Some(s)
                    } else {
                        holding(children, id)
                    }
                }
                _ => None,
            })
        }
        let g = match doc.find_shape(id) {
            Some(s) if matches!(s.kind, ShapeKind::Text { .. }) => {
                doc.all_layers().find_map(|l| holding(&l.shapes, id))?
            }
            s => s?,
        };
        Dimension::of(g)?;
        let ShapeKind::Group { children } = &g.kind else {
            return None;
        };
        let label = children
            .iter()
            .find(|c| matches!(c.kind, ShapeKind::Text { .. }))?;
        let to_page = doc.parent_transform(label.id).unwrap_or(Affine::IDENTITY) * label.transform;
        let tol = 3.0 / self.view.zoom as f64;
        let b = (to_page * label.local_path()).bounding_box();
        (b.is_finite() && b.inflate(tol, tol).contains(p)).then_some((g.id, label.id))
    }

    /// A copy of the label of the dimension `group` as plain text (not a
    /// dimension: it keeps its font, size, colour and background), moved
    /// by `t` from where the label is, selected (#4405). False when
    /// `group` is not a dimension with a label.
    pub fn copy_dimension_label(&mut self, group: ShapeId, t: Affine) -> bool {
        let Some(layer) = self.active_layer() else {
            return false;
        };
        let doc = self.doc();
        let Some(g) = doc.find_shape(group).filter(|g| Dimension::of(g).is_some()) else {
            return false;
        };
        let ShapeKind::Group { children } = &g.kind else {
            return false;
        };
        let Some(label) = children
            .iter()
            .find(|c| matches!(c.kind, ShapeKind::Text { .. }))
            .cloned()
        else {
            return false;
        };
        let to_page = doc.parent_transform(label.id).unwrap_or(Affine::IDENTITY);
        let id = self.engine.new_shape_id();
        let mut text = crate::app::reid_pub(label, id, &mut self.engine);
        text.transform = t * to_page * text.transform;
        text.data.retain(|(k, _)| k != DATA_KEY);
        text.name = None;
        self.run(Command::AddShape { layer, shape: text });
        self.select(vec![id]);
        true
    }

    /// The selected dimension whose label is under `p` (page space): a
    /// move that began there and is let go as a copy copies only the
    /// label (#4405).
    pub fn selected_dimension_label_at(&self, p: Point) -> Option<ShapeId> {
        let (g, _) = self.dimension_and_label_at(p)?;
        (self.selection == [g]).then_some(g)
    }

    /// Edit the label of the dimension at `p` in place with the Text tool,
    /// the caret where the pointer is. False when no label is there.
    pub fn edit_dimension_label_at(&mut self, p: Point) -> bool {
        let Some((group, label)) = self.dimension_and_label_at(p) else {
            return false;
        };
        if self.tool != crate::tools::Tool::Text {
            self.set_tool(crate::tools::Tool::Text);
        }
        self.begin_dimension_label_edit(group, label);
        if let Some(idx) = self.text_hit_char(p) {
            self.text_set_caret_at(idx, false);
        }
        true
    }

    /// Edit the label `label` of dimension `group` in place. A dimension
    /// saved before labels were noted gets its label noted as it is now
    /// (in memory, see [`Dimension::read_back`]), so the edit is read back.
    pub fn begin_dimension_label_edit(&mut self, group: ShapeId, label: ShapeId) {
        let doc = self.doc();
        let d = doc.find_shape(group).and_then(Dimension::of);
        let spans = match doc.find_shape(label).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => Some(spans),
            _ => None,
        };
        if let (Some(d), Some(spans)) = (d, spans) {
            if d.drawn.is_none() {
                let seen = DrawnLabel {
                    text: spans.iter().map(|s| s.text.as_str()).collect(),
                    value: d.value_text(self.units),
                    font: spans
                        .first()
                        .map(|s| s.font_family.clone())
                        .unwrap_or_default(),
                    scale: crate::app::drawing_scale(),
                };
                self.dimension_labels_seen.insert(group, seen);
            }
        }
        self.begin_text_edit(label);
    }

    /// The commands that break the dimension `id` apart (`None` when it
    /// is not one on a layer of its own): its lines, arrowheads and label
    /// become objects of their own, arrowheads drawn with the lines
    /// leaving nothing behind (#644).
    pub(crate) fn dimension_break_commands(&self, id: ShapeId) -> Option<Vec<Command>> {
        let doc = self.doc();
        let g = doc.find_shape(id)?;
        Dimension::of(g)?;
        doc.locate(id).ok()?;
        let ShapeKind::Group { children } = &g.kind else {
            return None;
        };
        let empty: Vec<ShapeId> = children
            .iter()
            .filter(|c| match &c.kind {
                ShapeKind::Path { path, .. } => path.elements().is_empty(),
                _ => false,
            })
            .map(|c| c.id)
            .collect();
        let mut cmds = vec![Command::Ungroup { group: id }];
        if !empty.is_empty() {
            cmds.push(Command::DeleteShapes { shapes: empty });
        }
        Some(cmds)
    }

    /// Deleting `ids` when some are parts of a dimension (its label, its
    /// lines or its arrowheads, picked with Ctrl+click) and not the whole
    /// of it (#3348): the commands that break each such dimension apart
    /// first, so its other parts stay as objects of their own, and the
    /// shapes then to delete (those the break leaves). Deleting the part
    /// alone did nothing: the dimension drew it again at once. `None`
    /// when no part of a dimension is among `ids`.
    pub(crate) fn dimension_part_delete_commands(&self, ids: &[ShapeId]) -> Option<Vec<Command>> {
        let doc = self.doc();
        let groups: Vec<ShapeId> = doc
            .all_layers()
            .flat_map(|l| &l.shapes)
            .filter(|s| !ids.contains(&s.id) && Dimension::of(s).is_some())
            .filter(|s| match &s.kind {
                ShapeKind::Group { children } => children.iter().any(|c| ids.contains(&c.id)),
                _ => false,
            })
            .map(|s| s.id)
            .collect();
        if groups.is_empty() {
            return None;
        }
        let mut cmds: Vec<Command> = groups
            .into_iter()
            .filter_map(|g| self.dimension_break_commands(g))
            .flatten()
            .collect();
        // Parts the break already removes (empty arrowheads) are not
        // deleted twice.
        let gone: Vec<ShapeId> = cmds
            .iter()
            .flat_map(|c| match c {
                Command::DeleteShapes { shapes } => shapes.clone(),
                _ => Vec::new(),
            })
            .collect();
        let shapes: Vec<ShapeId> = ids.iter().copied().filter(|id| !gone.contains(id)).collect();
        if !shapes.is_empty() {
            cmds.push(Command::DeleteShapes { shapes });
        }
        Some(cmds)
    }

    /// The dimensions (not among `ids`) that measure one of the objects
    /// `ids` or an object inside them: those with a point held to it
    /// (#4211). Delete takes them along when the dimension bar's
    /// "Delete dimensions with the object" is on.
    pub(crate) fn dimensions_measuring(&self, ids: &[ShapeId]) -> Vec<ShapeId> {
        fn inside(s: &Shape, out: &mut Vec<ShapeId>) {
            out.push(s.id);
            match &s.kind {
                ShapeKind::Group { children } => children.iter().for_each(|c| inside(c, out)),
                ShapeKind::ClipFrame { frame, contents } => {
                    inside(frame, out);
                    contents.iter().for_each(|c| inside(c, out));
                }
                _ => {}
            }
        }
        let doc = self.doc();
        let mut gone = Vec::new();
        for id in ids {
            if let Some(s) = doc.find_shape(*id) {
                inside(s, &mut gone);
            }
        }
        doc.all_layers()
            .flat_map(|l| &l.shapes)
            .filter(|s| !ids.contains(&s.id))
            .filter(|s| {
                Dimension::of(s).is_some_and(|d| d.anchors.iter().any(|a| gone.contains(&a.shape)))
            })
            .map(|s| s.id)
            .collect()
    }

    /// The dimensions (not among `ids`) on the current page's own layers
    /// whose every held point is on one of the objects `ids` or inside
    /// them: those go with the objects to another page (#5235). A
    /// dimension also held to an object that stays is left.
    pub(crate) fn dimensions_measuring_on_page(&self, ids: &[ShapeId]) -> Vec<ShapeId> {
        fn inside(s: &Shape, out: &mut Vec<ShapeId>) {
            out.push(s.id);
            match &s.kind {
                ShapeKind::Group { children } => children.iter().for_each(|c| inside(c, out)),
                ShapeKind::ClipFrame { frame, contents } => {
                    inside(frame, out);
                    contents.iter().for_each(|c| inside(c, out));
                }
                _ => {}
            }
        }
        let doc = self.doc();
        let Ok(page) = doc.page(self.page) else {
            return Vec::new();
        };
        let mut going = Vec::new();
        for id in ids {
            if let Some(s) = doc.find_shape(*id) {
                inside(s, &mut going);
            }
        }
        page.layers
            .iter()
            .filter(|l| !l.locked)
            .flat_map(|l| &l.shapes)
            .filter(|s| !ids.contains(&s.id))
            .filter(|s| {
                Dimension::of(s).is_some_and(|d| {
                    !d.anchors.is_empty() && d.anchors.iter().all(|a| going.contains(&a.shape))
                })
            })
            .map(|s| s.id)
            .collect()
    }

    /// Dynamic dimensioning: dimensions moved, scaled, turned or skewed
    /// since the last look are drawn again with the transform in their
    /// points, and those whose label was edited in place with the edit
    /// read back (see [`Dimension::read_back`]), as part of the step that
    /// changed them. Runs once per change of the drawing.
    pub fn bake_dimensions(&mut self) {
        let revision = self.engine.revision();
        if revision == self.dimensions_checked {
            return;
        }
        // Only a step just recorded is followed up, never an undo, a redo
        // or a drawing just opened: those states are as they were left (a
        // step of its own here would lose the redo and keep undo there).
        if !self.engine.at_recorded_step() {
            self.dimensions_checked = revision;
            return;
        }
        type Seen = std::collections::HashMap<ShapeId, DrawnLabel>;
        let editing = self.text_edit.as_ref().map(|te| te.shape);
        // The scale labels are measured at, as this step left it (a new
        // drawing scale is this step's own).
        crate::app::set_drawing_scale(self.doc().metadata.rulers.world_per_page());
        let scale = crate::app::drawing_scale();
        fn walk(
            s: &Shape,
            out: &mut Vec<(Shape, Dimension, bool)>,
            seen: &Seen,
            editing: Option<ShapeId>,
            scale: f64,
        ) {
            if let Some(d) = Dimension::of(s) {
                match d.read_back(s, seen.get(&s.id), editing) {
                    Some(next) => out.push((s.clone(), next, true)),
                    None if s.transform != Affine::IDENTITY => out.push((s.clone(), d, true)),
                    // A measured label follows a new drawing scale (#5636).
                    None if d.text.is_none()
                        && d.drawn.as_ref().is_some_and(|dr| dr.at_other_scale(scale)) =>
                    {
                        out.push((s.clone(), d, true))
                    }
                    // Held to an object: drawn again if it moved (#838).
                    None if !d.anchors.is_empty() => out.push((s.clone(), d, false)),
                    None => {}
                }
                return;
            }
            match &s.kind {
                ShapeKind::Group { children } => {
                    children.iter().for_each(|c| walk(c, out, seen, editing, scale))
                }
                ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, out, seen, editing, scale);
                    contents.iter().for_each(|c| walk(c, out, seen, editing, scale));
                }
                _ => {}
            }
        }
        let mut changed = Vec::new();
        for layer in self.doc().all_layers() {
            for s in &layer.shapes {
                walk(s, &mut changed, &self.dimension_labels_seen, editing, scale);
            }
        }
        // One amend for all of them: a keystroke in a label costs one copy
        // of the drawing.
        let mut cmds = Vec::new();
        // The dimensions' own artwork is gathered only when a point held
        // to an object is to be followed: on a large drawing it was a
        // second walk of every object after each edit (#5911).
        let dimension_artwork = if changed.iter().any(|(_, d, _)| !d.anchors.is_empty()) {
            dimension_artwork_ids(self.doc())
        } else {
            std::collections::HashSet::new()
        };
        for (g, d, redraw) in changed {
            // Points held to an object follow it (#838).
            let followed = self.follow_anchors(&g, &d, &dimension_artwork);
            if followed.is_none() && !redraw {
                continue;
            }
            let d = followed.unwrap_or(d);
            // Drawn again, it notes its label itself.
            self.dimension_labels_seen.remove(&g.id);
            cmds.extend(self.redraw_commands(&g, &d));
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.amend_batch("Dimension", &cmds) {
                self.status = e.to_string();
            }
            // A colour being dragged goes on in the step it made (it is
            // that step, one revision on).
            let now = self.engine.revision();
            for (rev, _) in [&mut self.live_fill, &mut self.live_stroke]
                .into_iter()
                .flatten()
            {
                if *rev == revision {
                    *rev = now;
                }
            }
        }
        self.dimensions_checked = self.engine.revision();
    }
}

impl App {
    /// The nearest segment of an object on the page within 6 pixels of
    /// `p`: its two ends, the segment itself and the nearest point on it
    /// (page space).
    fn dimension_segment_at(
        &self,
        p: Point,
    ) -> Option<(Point, Point, tracedraw_core::geometry::PathSeg, Point)> {
        use tracedraw_core::geometry::{ParamCurve, ParamCurveNearest};
        let tol = 6.0 / self.view.zoom.max(1e-6) as f64;
        let mut shapes = Vec::new();
        for layer in self.page_layers() {
            if !layer.visible || layer.locked {
                continue;
            }
            for s in &layer.shapes {
                collect_measurable_shapes(s, Affine::IDENTITY, false, &mut shapes);
            }
        }
        let mut best: Option<(Point, Point, tracedraw_core::geometry::PathSeg, Point, f64)> = None;
        for (s, parent) in shapes {
            let path = parent * s.page_path();
            if !path.bounding_box().inflate(tol, tol).contains(p) {
                continue;
            }
            for seg in path.segments() {
                let near = seg.nearest(p, 1e-6);
                let d = near.distance_sq.sqrt();
                if d <= tol && best.is_none_or(|b| d < b.4) {
                    best = Some((seg.start(), seg.end(), seg, seg.eval(near.t), d));
                }
            }
        }
        best.map(|(a, b, seg, on, _)| (a, b, seg, on))
    }

    /// The nearest segment of an object on the page near `p`: its two ends
    /// (page space).
    pub fn segment_ends_at(&self, p: Point) -> Option<(Point, Point)> {
        self.dimension_segment_at(p).map(|(a, b, _, _)| (a, b))
    }

    /// The two points a linear dimension tool measures between, from the
    /// points clicked: Horizontal or Vertical keeps the larger of the two
    /// spans.
    fn measured_pair(&self, a: Point, b: Point) -> (Point, Point) {
        if self.tool == crate::tools::Tool::HorizontalVerticalDimension {
            if (b.x - a.x).abs() >= (b.y - a.y).abs() {
                (a, Point::new(b.x, a.y))
            } else {
                (a, Point::new(a.x, b.y))
            }
        } else {
            (a, b)
        }
    }

    /// The point the dimension tools take for `p`: with the constrain key
    /// (`ctrl`) held while the second point of a linear dimension, or a
    /// side of an angular one, is given, the leg from the first point (the
    /// vertex) keeps to steps of the constrain angle, as the curve tools
    /// do.
    pub fn dimension_point(&self, p: Point, ctrl: bool) -> Point {
        if !ctrl {
            return p;
        }
        let angular = self.tool == crate::tools::Tool::AngularDimension;
        let from = match (angular, &self.dimension_points[..]) {
            (false, [a]) => *a,
            (true, [center]) | (true, [center, _]) => *center,
            _ => return p,
        };
        crate::interaction::constrain_from(from, p, self.settings.constrain_angle)
    }

    /// The measure of the dimension being placed, as its label will show
    /// it (the property bar's units and decimals), with the pointer at
    /// `at`: the length while the second point or the dimension line is
    /// wanted, the angle while the angular tool's second side or its arc
    /// is (#2624). None before the first point.
    pub fn dimension_live_text(&self, at: Point) -> Option<String> {
        use crate::tools::Tool;
        let linear = matches!(
            self.tool,
            Tool::ParallelDimension | Tool::HorizontalVerticalDimension | Tool::SegmentDimension
        );
        let measure = match (self.tool, &self.dimension_points[..]) {
            (Tool::AngularDimension, [center, a]) => Measure::Angular {
                center: *center,
                a: *a,
                b: at,
                at,
            },
            (Tool::AngularDimension, [center, a, b]) => Measure::Angular {
                center: *center,
                a: *a,
                b: *b,
                at,
            },
            (_, [a]) if linear => {
                let (a, b) = self.measured_pair(*a, at);
                Measure::Linear { a, b, at }
            }
            (_, [a, b]) if linear => {
                let (a, b) = self.measured_pair(*a, *b);
                Measure::Linear { a, b, at }
            }
            _ => return None,
        };
        Some(Dimension::new(measure, self.style_for(&measure)).value_text(self.units))
    }

    /// The dimension the tool would make with the pointer at `at`, while
    /// its points are being given (for the preview).
    pub fn dimension_preview(&self, at: Point) -> Option<Dimension> {
        let pts = &self.dimension_points;
        let measure = match self.tool {
            crate::tools::Tool::AngularDimension => match pts[..] {
                [center, a, b] => Measure::Angular { center, a, b, at },
                _ => return None,
            },
            crate::tools::Tool::ParallelDimension
            | crate::tools::Tool::HorizontalVerticalDimension
            | crate::tools::Tool::SegmentDimension => match pts[..] {
                [a, b] => {
                    let (a, b) = self.measured_pair(a, b);
                    Measure::Linear { a, b, at }
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(Dimension::new(measure, self.style_for(&measure)))
    }

    /// The dimension tools' clicks and drags. Linear tools: a drag from
    /// one point to the other (or two clicks), then a click where the
    /// dimension line goes; the Segment tool's first click on a segment
    /// takes its two ends. Angular: the vertex, a point on each side, then
    /// where the arc goes.
    pub fn dimension_input(&mut self, response: &egui::Response, p: Point) {
        use crate::tools::Tool;
        use egui::PointerButton;
        let raw = p;
        let p = self.snap_point(p);
        if self.tool == Tool::SegmentDimension && self.dimension_points.is_empty() {
            if let Some((_, _, seg, on)) = self
                .dimension_segment_at(p)
                .or_else(|| self.dimension_segment_at(raw))
            {
                self.snap_mark.set(Some(crate::snap_points::Target {
                    point: on,
                    mode: crate::snap_points::SnapMode::Edge,
                    edge: Some(seg),
                }));
            }
        }
        let ctrl = response
            .ctx
            .input(|i| i.modifiers.command || i.modifiers.ctrl);
        let p = self.dimension_point(p, ctrl);
        let angular = self.tool == Tool::AngularDimension;
        if !angular {
            if response.drag_started_by(PointerButton::Primary) && self.dimension_points.is_empty()
            {
                let raw_origin = response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .map(|o| self.view.to_page(o))
                    .unwrap_or(raw);
                let origin = self.snap_point(raw_origin);
                if self.tool == Tool::SegmentDimension {
                    if let Some((a, b)) = self
                        .segment_ends_at(origin)
                        .or_else(|| self.segment_ends_at(raw_origin))
                    {
                        self.dimension_points = vec![a, b];
                        self.dimension_dragging = true;
                        return;
                    }
                }
                self.dimension_points.push(origin);
                self.dimension_dragging = true;
                return;
            }
            if response.drag_stopped() && self.dimension_dragging {
                self.dimension_dragging = false;
                if self.tool == Tool::SegmentDimension && self.dimension_points.len() == 2 {
                    let (a, b) = (self.dimension_points[0], self.dimension_points[1]);
                    let tol = 3.0 / self.view.zoom.max(1e-6) as f64;
                    if (p - a).hypot() > tol && (p - b).hypot() > tol {
                        self.dimension_points.clear();
                        let (a, b) = self.measured_pair(a, b);
                        self.create_dimension(a, b, p);
                    }
                    return;
                }
                let start = self.dimension_points.first().copied();
                if start.is_some_and(|s| (p - s).hypot() > 1e-6) {
                    self.dimension_points.push(p);
                } else {
                    self.dimension_points.clear();
                }
                return;
            }
        }
        if !response.clicked_by(PointerButton::Primary) {
            return;
        }
        if self.tool == Tool::SegmentDimension && self.dimension_points.is_empty() {
            if let Some((a, b)) = self.segment_ends_at(p).or_else(|| self.segment_ends_at(raw)) {
                self.dimension_points = vec![a, b];
                return;
            }
        }
        self.dimension_points.push(p);
        let pts = self.dimension_points.clone();
        match (angular, &pts[..]) {
            (true, [center, a, b, at]) => {
                self.dimension_points.clear();
                self.create_angular_dimension(*center, *a, *b, *at);
            }
            (false, [a, b, at]) => {
                self.dimension_points.clear();
                let (a, b) = self.measured_pair(*a, *b);
                self.create_dimension(a, b, *at);
            }
            _ => {}
        }
    }
}

impl App {
    /// The commands that convert the dimension `shape` to curves (`None`
    /// when it is not one): a group of plain curves, its lines, its
    /// arrowheads (when there are filled ones) and its label as curves,
    /// no longer a dimension (#640).
    pub(crate) fn dimension_curves_commands(&mut self, shape: &Shape) -> Option<Vec<Command>> {
        if !is_dimension(shape) {
            return None;
        }
        let ShapeKind::Group { children } = &shape.kind else {
            return None;
        };
        let symbols = self.doc().symbols.clone();
        let mut curves = Vec::new();
        for c in children {
            match &c.kind {
                ShapeKind::Path { path, .. } if path.elements().is_empty() => {}
                _ => {
                    let engine = &mut self.engine;
                    let mut next_id = || engine.new_shape_id();
                    curves.push(
                        c.converted_to_curves(&symbols, &mut next_id)
                            .unwrap_or_else(|| c.clone()),
                    );
                }
            }
        }
        let mut data = shape.data.clone();
        data.retain(|(k, _)| k != DATA_KEY);
        Some(vec![
            Command::SetShapeKind {
                shape: shape.id,
                kind: ShapeKind::Group { children: curves },
            },
            Command::SetObjectData {
                shape: shape.id,
                data,
            },
        ])
    }
}

/// The units list of the dimension bar: the drawing's units first.
pub fn units_choices() -> Vec<(String, String)> {
    let mut out = vec![(String::new(), tr("dimension.drawing_units"))];
    out.extend(Units::ALL.iter().map(|u| (u.id().to_string(), u.label())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label_of(app: &App, id: ShapeId) -> String {
        let g = app.doc().find_shape(id).expect("group");
        let ShapeKind::Group { children } = &g.kind else {
            panic!("not a group");
        };
        match &children[2].kind {
            ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
            other => panic!("{other:?}"),
        }
    }

    /// Add Dimensions puts its lines as far from the box as the distance
    /// set in the Dimension tool's options (#3530); 5 mm unless set.
    #[test]
    fn add_dimensions_takes_the_distance_set() {
        let mut app = App::headless();
        assert_eq!(app.add_dimensions_gap(), ADD_DIMENSIONS_GAP);
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.settings.add_dimensions_gap = 12.0;
        app.select(vec![a]);
        app.add_dimensions(false);
        let ats: Vec<Point> = app
            .selection
            .iter()
            .map(|id| {
                let g = app.doc().find_shape(*id).expect("dimension");
                match Dimension::of(g).expect("a dimension").measure {
                    Measure::Linear { at, .. } | Measure::Angular { at, .. } => at,
                }
            })
            .collect();
        assert_eq!(ats, [Point::new(35.0, -2.0), Point::new(72.0, 25.0)]);
        // Nothing odd comes of a value out of range.
        app.settings.add_dimensions_gap = f64::NAN;
        assert_eq!(app.add_dimensions_gap(), ADD_DIMENSIONS_GAP);
        app.settings.add_dimensions_gap = -4.0;
        assert_eq!(app.add_dimensions_gap(), 0.0);
    }

    /// A large label (20 pt and up) does not sit over the object Add
    /// Dimensions measures: the line moves out until the label clears
    /// the box; a small one keeps the distance set (#5445).
    #[test]
    fn add_dimensions_keeps_a_large_label_off_the_object() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let labels = |app: &App| -> Vec<(Rect, Point)> {
            app.selection
                .iter()
                .map(|id| {
                    let g = app.doc().find_shape(*id).expect("dimension");
                    let at = match Dimension::of(g).expect("a dimension").measure {
                        Measure::Linear { at, .. } | Measure::Angular { at, .. } => at,
                    };
                    (label_bounds(g).expect("label"), at)
                })
                .collect()
        };
        app.select(vec![a]);
        app.add_dimensions(false);
        let small = labels(&app);
        assert_eq!(small[0].1, Point::new(35.0, 5.0));
        assert_eq!(small[1].1, Point::new(65.0, 25.0));
        app.dimension_style.text_size = 36.0;
        app.select(vec![a]);
        app.add_dimensions(false);
        let big = labels(&app);
        let (bottom, right) = (big[0].0, big[1].0);
        assert!(bottom.y1 <= 10.0 + 1e-6, "{bottom:?}");
        assert!(right.x0 >= 60.0 - 1e-6, "{right:?}");
        assert!(big[0].1.y < 5.0 && big[1].1.x > 65.0, "{big:?}");
    }

    /// An edit on a drawing with no dimension holding an object does not
    /// walk the drawing a second time for the dimensions' artwork; one
    /// that holds an object still follows it (#5911).
    #[test]
    fn an_edit_without_held_dimensions_skips_the_artwork_walk() {
        let mut app = App::headless();
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.bake_dimensions();
        let before = ARTWORK_SCANS.with(|n| n.get());
        let mut moved = app.doc().find_shape(rect).expect("rect").clone();
        moved.transform = Affine::translate((5.0, 0.0));
        app.run(tracedraw_core::Command::ReplaceShapes {
            replacements: vec![(rect, moved)],
        });
        app.bake_dimensions();
        assert_eq!(ARTWORK_SCANS.with(|n| n.get()), before);
        // Measured by Add Dimensions, held to it: one walk for the batch.
        app.select(vec![rect]);
        app.add_dimensions(false);
        app.bake_dimensions();
        let before = ARTWORK_SCANS.with(|n| n.get());
        let mut moved = app.doc().find_shape(rect).expect("rect").clone();
        moved.transform = Affine::translate((10.0, 0.0));
        app.run(tracedraw_core::Command::ReplaceShapes {
            replacements: vec![(rect, moved)],
        });
        app.bake_dimensions();
        assert_eq!(ARTWORK_SCANS.with(|n| n.get()), before + 1);
    }

    /// A stale imported anchor must not follow the generated paths inside a
    /// dimension group as if they were ordinary drawing objects.
    #[test]
    fn dimension_releases_anchors_into_dimension_artwork() {
        let mut app = App::headless();
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![rect]);
        app.add_dimensions(false);
        let id = app.selection[0];
        let group = app.doc().find_shape(id).expect("dimension");
        let ShapeKind::Group { children } = &group.kind else {
            panic!("dimension group");
        };
        let generated_child = children[0].id;
        let artwork = dimension_artwork_ids(app.doc());
        assert!(artwork.contains(&id));
        assert!(artwork.contains(&generated_child));
        assert!(!artwork.contains(&rect));

        let mut stale = Dimension::of(group).expect("dimension data");
        stale.anchors = vec![Anchor {
            point: 0,
            shape: generated_child,
            node: 0,
            segment: None,
        }];
        let followed = app.follow_anchors(group, &stale, &artwork).expect("released");
        assert!(followed.anchors.is_empty());
    }

    /// Add Dimensions: the width along the bottom and the height along
    /// the right of the selection's box, 5 mm away, in the Dimension
    /// tool's style and units, as one undo step; with each object, a
    /// pair per object; dimensions in the selection are not measured.
    #[test]
    fn add_dimensions_measures_the_selection_and_each_object() {
        let mut app = App::headless();
        let rect = |app: &mut App, r: Rect| {
            app.new_shape(ShapeKind::Rect {
                rect: r,
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let a = rect(&mut app, Rect::new(10.0, 10.0, 60.0, 40.0));
        let b = rect(&mut app, Rect::new(80.0, 20.0, 100.0, 90.0));
        let measures = |app: &App| -> Vec<Measure> {
            app.selection
                .iter()
                .map(|id| {
                    let g = app.doc().find_shape(*id).expect("dimension");
                    Dimension::of(g).expect("a dimension").measure
                })
                .collect()
        };
        let linear = |a: (f64, f64), b: (f64, f64), at: (f64, f64)| Measure::Linear {
            a: Point::new(a.0, a.1),
            b: Point::new(b.0, b.1),
            at: Point::new(at.0, at.1),
        };
        // One object: 50 wide, 30 high.
        app.select(vec![a]);
        let steps = app.engine.history_labels().0.len();
        app.dimension_style.precision = 1;
        app.add_dimensions(false);
        assert_eq!(
            app.engine.history_labels().0.len(),
            steps + 1,
            "one undo step"
        );
        assert_eq!(
            measures(&app),
            [
                linear((10.0, 10.0), (60.0, 10.0), (35.0, 5.0)),
                linear((60.0, 10.0), (60.0, 40.0), (65.0, 25.0)),
            ]
        );
        let values: Vec<f64> = app
            .selection
            .iter()
            .map(|id| {
                Dimension::of(app.doc().find_shape(*id).expect("g"))
                    .expect("d")
                    .value()
            })
            .collect();
        assert_eq!(values, [50.0, 30.0]);
        let labels: Vec<String> = app.selection.iter().map(|id| label_of(&app, *id)).collect();
        assert!(labels[0].starts_with("50.0"), "{labels:?}");
        assert!(labels[1].starts_with("30.0"), "{labels:?}");
        // Below the box and to its right (y grows upwards).
        for id in &app.selection {
            let g = app.doc().find_shape(*id).expect("g");
            let r = g.bounds();
            assert!(
                r.y1 <= 10.0 + 1e-6 || r.x0 >= 60.0 - 1e-6,
                "{r:?} clear of the box"
            );
        }
        // Undo takes both away.
        app.undo();
        assert!(app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .all(|s| !is_dimension(s)));
        // Two objects: the box around both, or a pair each.
        app.select(vec![a, b]);
        app.add_dimensions(false);
        assert_eq!(
            measures(&app),
            [
                linear((10.0, 10.0), (100.0, 10.0), (55.0, 5.0)),
                linear((100.0, 10.0), (100.0, 90.0), (105.0, 50.0)),
            ]
        );
        let made = app.selection.clone();
        app.select(vec![a, b, made[0]]);
        app.add_dimensions(true);
        assert_eq!(
            measures(&app),
            [
                linear((10.0, 10.0), (60.0, 10.0), (35.0, 5.0)),
                linear((60.0, 10.0), (60.0, 40.0), (65.0, 25.0)),
                linear((80.0, 20.0), (100.0, 20.0), (90.0, 15.0)),
                linear((100.0, 20.0), (100.0, 90.0), (105.0, 55.0)),
            ],
            "the dimension selected is not measured"
        );
        // The units the tool's style names.
        app.dimension_style.units = "cm".into();
        app.select(vec![a]);
        app.add_dimensions(false);
        let label = label_of(&app, app.selection[0]);
        assert!(label.starts_with("5.0"), "{label}");
        // Nothing selected: nothing added.
        app.select(Vec::new());
        let steps = app.engine.history_labels().0.len();
        app.add_dimensions(false);
        assert_eq!(app.engine.history_labels().0.len(), steps);
    }

    /// A diameter dimension drawn across a circle: a click on the circle
    /// in the empty part of the dimension's box picks the circle; only
    /// the dimension's lines, arrowheads and label pick the dimension,
    /// with "Treat all objects as filled" on or off (#1493).
    #[test]
    fn a_dimension_over_a_circle_is_picked_only_on_its_parts() {
        let mut app = App::headless();
        app.view.zoom = 4.0;
        let circle = app
            .new_shape_styled(
                ShapeKind::Ellipse {
                    rect: Rect::new(30.0, 30.0, 70.0, 70.0),
                    arc: None,
                },
                |s| s.fill = Fill::Solid(Color::rgb8(200, 0, 0)),
            )
            .expect("circle");
        // Across the middle, its line drawn inside the circle.
        app.create_dimension(
            Point::new(30.0, 50.0),
            Point::new(70.0, 50.0),
            Point::new(50.0, 40.0),
        );
        let dim = app.selection[0];
        let g = app.doc().find_shape(dim).cloned().expect("dimension");
        let label = app.doc().find_shape(label_id(&app, dim)).cloned();
        let label_box = label.map(|l| app.visual_bounds(&l)).expect("label");
        let p = Point::new(40.0, 47.0);
        assert!(app.visual_bounds(&g).contains(p), "inside its box");
        assert!(!label_box.contains(p), "away from the label");
        assert_eq!(app.hit_test(p), Some(circle));
        assert_eq!(app.pick_at(p), Some(circle));
        // Its line, an extension line and its label pick it.
        assert_eq!(app.hit_test(Point::new(40.0, 40.0)), Some(dim));
        assert_eq!(app.hit_test(Point::new(30.0, 45.0)), Some(dim));
        assert_eq!(app.hit_test(label_box.center()), Some(dim));
        assert_eq!(app.hit_test(Point::new(31.0, 40.0)), Some(dim), "arrowhead");
        app.settings.treat_all_filled = false;
        assert_eq!(app.hit_test(p), Some(circle));
        assert_eq!(app.hit_test(Point::new(40.0, 40.0)), Some(dim));
    }

    /// #4405: a move begun on a dimension's label, let go as a copy,
    /// copies only the label, as plain text where it was let go; the
    /// dimension stays as it was.
    #[test]
    fn a_label_dragged_as_a_copy_becomes_plain_text() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        app.create_dimension(
            Point::new(10.0, 50.0),
            Point::new(70.0, 50.0),
            Point::new(40.0, 40.0),
        );
        let dim = app.selection[0];
        let label = app.doc().find_shape(label_id(&app, dim)).cloned().expect("label");
        let at = app.visual_bounds(&label).center();
        assert_eq!(app.selected_dimension_label_at(at), Some(dim));
        assert_eq!(app.selected_dimension_label_at(Point::new(10.0, 45.0)), None);
        let before = app.doc().find_shape(dim).cloned();
        assert!(app.copy_dimension_label(dim, Affine::translate((0.0, -30.0))));
        let copy = app.doc().find_shape(app.selection[0]).cloned().expect("copy");
        assert!(matches!(copy.kind, ShapeKind::Text { .. }));
        assert!(!is_dimension(&copy) && Dimension::of(&copy).is_none());
        let moved = app.visual_bounds(&copy).center();
        assert!((moved.y - (at.y - 30.0)).abs() < 1e-6 && (moved.x - at.x).abs() < 1e-6);
        assert_eq!(app.doc().find_shape(dim).cloned(), before, "the dimension stays");
        let words = |s: &Shape| match &s.kind {
            ShapeKind::Text { spans, .. } => spans.iter().map(|t| t.text.clone()).collect::<String>(),
            _ => String::new(),
        };
        assert_eq!(words(&copy), words(&label));
    }

    /// An object and its dimension duplicated (Ctrl+D) or copied and
    /// pasted together: the copied dimension measures the copied object
    /// and follows it, and the first one stays with the original (#3345).
    #[test]
    fn a_dimension_copied_with_its_object_measures_the_copy() {
        for paste in [false, true] {
            let mut app = App::headless();
            app.view.zoom = 1.0;
            let rect = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.create_dimension(
                Point::new(10.0, 10.0),
                Point::new(50.0, 10.0),
                Point::new(30.0, 0.0),
            );
            let dim = app.selection[0];
            app.select(vec![rect, dim]);
            if paste {
                app.copy();
                app.paste();
            } else {
                app.duplicate();
            }
            app.bake_dimensions();
            let copies = app.selection.clone();
            assert_eq!(copies.len(), 2, "{copies:?}");
            let dim_copy = *copies
                .iter()
                .find(|id| Dimension::of(app.doc().find_shape(**id).expect("copy")).is_some())
                .expect("the dimension's copy");
            let rect_copy = *copies.iter().find(|id| **id != dim_copy).expect("rect copy");
            let d = Dimension::of(app.doc().find_shape(dim_copy).expect("copy")).expect("data");
            assert_eq!(d.anchors.len(), 2, "{:?}", d.anchors);
            assert!(d.anchors.iter().all(|a| a.shape == rect_copy), "{:?}", d.anchors);
            // Twice as wide: the copy's dimension follows, the first stays.
            app.run(Command::TransformShapes {
                shapes: vec![rect_copy],
                transform: Affine::scale_non_uniform(2.0, 1.0),
            });
            app.bake_dimensions();
            let d = Dimension::of(app.doc().find_shape(dim_copy).expect("copy")).expect("data");
            assert!((d.value() - 80.0).abs() < 1e-6, "paste {paste}: {}", d.value());
            let d0 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
            assert!((d0.value() - 40.0).abs() < 1e-6, "{}", d0.value());
            assert!(d0.anchors.iter().all(|a| a.shape == rect));
        }
    }

    /// A dimension drawn between two nodes of an object holds to them:
    /// With "Delete dimensions with the object" on, deleting a measured
    /// object deletes its dimension in the same step (one Undo brings
    /// both back) and leaves a dimension of another object; off (the
    /// default), the dimension stays (#4211).
    #[test]
    fn deleting_a_measured_object_can_take_its_dimensions() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let a = rect(&mut app, 10.0);
        let b = rect(&mut app, 100.0);
        app.create_dimension(Point::new(10.0, 10.0), Point::new(50.0, 10.0), Point::new(30.0, 0.0));
        let dim_a = app.selection[0];
        app.create_dimension(Point::new(100.0, 10.0), Point::new(140.0, 10.0), Point::new(120.0, 0.0));
        let dim_b = app.selection[0];
        assert!(!app.settings.delete_dimensions_with_object, "off by default");
        app.select(vec![a]);
        app.delete_selection();
        assert!(app.doc().find_shape(dim_a).is_some(), "off: the dimension stays");
        app.undo();
        app.settings.delete_dimensions_with_object = true;
        app.select(vec![a]);
        app.delete_selection();
        assert!(app.doc().find_shape(a).is_none());
        assert!(app.doc().find_shape(dim_a).is_none(), "on: it goes too");
        assert!(app.doc().find_shape(dim_b).is_some() && app.doc().find_shape(b).is_some());
        app.undo();
        assert!(app.doc().find_shape(a).is_some() && app.doc().find_shape(dim_a).is_some());
    }

    /// resizing or moving the object takes the dimension along and its
    /// value follows; a dimension moved by itself stays held (#1492); one whose
    /// object is deleted lets go (#838).
    #[test]
    fn a_dimension_follows_the_object_it_measures() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.create_dimension(
            Point::new(10.0, 10.0),
            Point::new(50.0, 10.0),
            Point::new(30.0, 0.0),
        );
        let dim = app.selection[0];
        let d = || Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let d0 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert_eq!(d0.anchors.len(), 2, "{:?}", d0.anchors);
        assert!((d0.value() - 40.0).abs() < 1e-9);
        let _ = d;
        // Twice as wide, about its left side.
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((10.0, 0.0))
                * Affine::scale_non_uniform(2.0, 1.0)
                * Affine::translate((-10.0, 0.0)),
        });
        app.bake_dimensions();
        let d1 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert!((d1.value() - 80.0).abs() < 1e-6, "{}", d1.value());
        assert!(
            label_of(&app, dim).contains("80"),
            "{}",
            label_of(&app, dim)
        );
        // Moved: the dimension goes along, line and all.
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((0.0, 50.0)),
        });
        app.bake_dimensions();
        let d2 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let Measure::Linear { a, at, .. } = d2.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 60.0)).hypot() < 1e-6, "{a:?}");
        assert!((at.y - 50.0).abs() < 1e-6, "{at:?}");
        assert_eq!(d2.anchors.len(), 2);
        // The dimension moved by itself stays held (#1492): its measured
        // points stay on the corners, only its line moves.
        app.run(Command::TransformShapes {
            shapes: vec![dim],
            transform: Affine::translate((5.0, 5.0)),
        });
        app.bake_dimensions();
        let g = app.doc().find_shape(dim).expect("dim");
        assert_eq!(g.transform, Affine::IDENTITY);
        let d3 = Dimension::of(g).expect("data");
        assert_eq!(d3.anchors, d2.anchors);
        let Measure::Linear { a, b, at } = d3.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 60.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(90.0, 60.0)).hypot() < 1e-6, "{b:?}");
        assert!((at.y - 55.0).abs() < 1e-6, "{at:?}");
        assert!((d3.value() - 80.0).abs() < 1e-6);
        // And it still follows the object.
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((0.0, 10.0)),
        });
        app.bake_dimensions();
        let d4 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let Measure::Linear { a, at, .. } = d4.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 70.0)).hypot() < 1e-6, "{a:?}");
        assert!((at.y - 65.0).abs() < 1e-6, "{at:?}");
        assert_eq!(d4.anchors.len(), 2);
        // Turned or scaled by itself it stays held too: the points stay
        // on the corners, the line goes where the turn took it.
        app.run(Command::TransformShapes {
            shapes: vec![dim],
            transform: Affine::rotate_about(std::f64::consts::PI, Point::new(50.0, 70.0)),
        });
        app.bake_dimensions();
        let d5 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let Measure::Linear { a, b, at } = d5.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 70.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(90.0, 70.0)).hypot() < 1e-6, "{b:?}");
        assert!((at.y - 75.0).abs() < 1e-6, "{at:?}");
        assert_eq!(d5.anchors.len(), 2);
        // Break Apart is what frees it: the pieces are no dimension.
        app.select(vec![dim]);
        app.break_apart();
        assert!(app.doc().find_shape(dim).and_then(Dimension::of).is_none());
    }

    /// A vertical dimension beside a rectangle's right edge stays outside
    /// it when the rectangle grows in proportion (#4431: the line stayed
    /// where it was, inside the bigger rectangle).
    #[test]
    fn a_dimension_beside_an_edge_stays_outside_after_a_proportional_resize() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 27.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.create_dimension(
            Point::new(40.0, 10.0),
            Point::new(40.0, 27.0),
            Point::new(50.0, 18.0),
        );
        let dim = app.selection[0];
        let d0 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert_eq!(d0.anchors.len(), 2, "{:?}", d0.anchors);
        // Bigger in proportion about the top left corner.
        let k = 50.0 / 30.0;
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((10.0, 10.0))
                * Affine::scale(k)
                * Affine::translate((-10.0, -10.0)),
        });
        app.bake_dimensions();
        let d1 = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert!((d1.value() - 17.0 * k).abs() < 1e-6, "{}", d1.value());
        let Measure::Linear { a, at, .. } = d1.measure else {
            panic!("linear");
        };
        assert!((a.x - 60.0).abs() < 1e-6, "{a:?}");
        assert!((at.x - 70.0).abs() < 1e-6, "still 10 mm right of the edge: {at:?}");
    }

    /// A diameter dimension on a circle, its points on the circle's
    /// nodes, moved by itself: still held, the line moved along its
    /// normal; an angular dimension's vertex and sides stay too (#1492).
    #[test]
    fn a_dimension_moved_by_itself_stays_on_its_object() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let circle = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(30.0, 30.0, 70.0, 70.0),
                arc: None,
            })
            .expect("circle");
        let nodes = node_points(app.doc().find_shape(circle).expect("circle"));
        let (left, right) = (Point::new(30.0, 50.0), Point::new(70.0, 50.0));
        assert!(
            nodes.iter().any(|n| (*n - left).hypot() < 1e-6),
            "{nodes:?}"
        );
        app.create_dimension(left, right, Point::new(50.0, 20.0));
        let dim = app.selection[0];
        app.run(Command::TransformShapes {
            shapes: vec![dim],
            transform: Affine::translate((15.0, -6.0)),
        });
        app.bake_dimensions();
        let d = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert_eq!(d.anchors.len(), 2, "{:?}", d.anchors);
        let Measure::Linear { a, b, at } = d.measure else {
            panic!("linear");
        };
        assert!(
            (a - left).hypot() < 1e-6 && (b - right).hypot() < 1e-6,
            "{a:?} {b:?}"
        );
        assert!((at.y - 14.0).abs() < 1e-6, "{at:?}");
        // The circle moved: the dimension goes along.
        app.run(Command::TransformShapes {
            shapes: vec![circle],
            transform: Affine::translate((-20.0, 0.0)),
        });
        app.bake_dimensions();
        let d = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let Measure::Linear { a, .. } = d.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 50.0)).hypot() < 1e-6, "{a:?}");
        // Angular: the vertex on a corner of a rectangle, the sides on
        // its two other corners; moved by itself only its arc moves.
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(100.0, 100.0, 140.0, 130.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
        app.create_angular_dimension(
            Point::new(100.0, 100.0),
            Point::new(140.0, 100.0),
            Point::new(100.0, 130.0),
            Point::new(110.0, 110.0),
        );
        let ang = app.selection[0];
        let before = Dimension::of(app.doc().find_shape(ang).expect("angle")).expect("data");
        assert_eq!(before.anchors.len(), 3, "{:?}", before.anchors);
        app.run(Command::TransformShapes {
            shapes: vec![ang],
            transform: Affine::translate((5.0, 5.0)),
        });
        app.bake_dimensions();
        let after = Dimension::of(app.doc().find_shape(ang).expect("angle")).expect("data");
        assert_eq!(after.anchors, before.anchors);
        let Measure::Angular { center, a, b, at } = after.measure else {
            panic!("angular");
        };
        assert!(
            (center - Point::new(100.0, 100.0)).hypot() < 1e-6,
            "{center:?}"
        );
        assert!((a - Point::new(140.0, 100.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(100.0, 130.0)).hypot() < 1e-6, "{b:?}");
        assert!((at - Point::new(115.0, 115.0)).hypot() < 1e-6, "{at:?}");
    }

    /// A dimension drawn between two edges of a rectangle (not its
    /// corners) holds to them: moving the rectangle takes the dimension
    /// along, resizing it keeps each end at its share of the edge and
    /// the value follows; the anchors survive the file (#1178).
    #[test]
    fn a_dimension_between_two_edges_follows_the_object() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        // Left edge at 1/4 of its height, right edge at 3/4, 1 mm off the
        // right edge as a click lands.
        app.create_dimension(
            Point::new(10.0, 15.0),
            Point::new(51.0, 25.0),
            Point::new(30.0, 40.0),
        );
        let dim = app.selection[0];
        let read =
            |app: &App| Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        let d0 = read(&app);
        assert_eq!(d0.anchors.len(), 2, "{:?}", d0.anchors);
        assert!(
            d0.anchors.iter().all(|a| a.segment.is_some()),
            "{:?}",
            d0.anchors
        );
        // The step is followed up: the ends sit on the edges.
        app.bake_dimensions();
        let d0 = read(&app);
        let Measure::Linear { a, b, at: at0 } = d0.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(10.0, 15.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(50.0, 25.0)).hypot() < 1e-6, "{b:?}");
        // Moved: the dimension goes along, line and all.
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((20.0, 30.0)),
        });
        app.bake_dimensions();
        let d1 = read(&app);
        let Measure::Linear { a, b, at } = d1.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(30.0, 45.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(70.0, 55.0)).hypot() < 1e-6, "{b:?}");
        assert!((at - at0 - Vec2::new(20.0, 30.0)).hypot() < 1e-6, "{at:?}");
        assert_eq!(d1.anchors.len(), 2);
        // Twice as wide and twice as tall, about its top left corner: each
        // end keeps its share of its edge, the value follows.
        app.run(Command::TransformShapes {
            shapes: vec![rect],
            transform: Affine::translate((30.0, 40.0))
                * Affine::scale(2.0)
                * Affine::translate((-30.0, -40.0)),
        });
        app.bake_dimensions();
        let d2 = read(&app);
        let Measure::Linear { a, b, .. } = d2.measure else {
            panic!("linear");
        };
        assert!((a - Point::new(30.0, 50.0)).hypot() < 1e-6, "{a:?}");
        assert!((b - Point::new(110.0, 70.0)).hypot() < 1e-6, "{b:?}");
        assert!(
            label_of(&app, dim).contains(&format!("{:.0}", d2.value())),
            "{}",
            label_of(&app, dim)
        );
        assert_eq!(d2.anchors.len(), 2);
        // The rectangle given a new size as an object: still held.
        app.run(Command::SetShapeKind {
            shape: rect,
            kind: ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 50.0),
                radius: 0.0,
                corners: None,
            },
        });
        app.bake_dimensions();
        let d3 = read(&app);
        let Measure::Linear { a, b, .. } = d3.measure else {
            panic!("linear");
        };
        assert!(
            (a.x - 30.0).abs() < 1e-6 && (b.x - 70.0).abs() < 1e-6,
            "{a:?} {b:?}"
        );
        // The anchors are kept in the file.
        let path = std::env::temp_dir().join(format!(
            "tracedraw-dimension-edges-{}.tdraw",
            std::process::id()
        ));
        tracedraw_io::save_native(app.doc(), &path).expect("save");
        let doc = tracedraw_io::load_native(&path).expect("load");
        let _ = std::fs::remove_file(&path);
        let saved = Dimension::of(doc.find_shape(dim).expect("dim")).expect("data");
        assert_eq!(saved.anchors, d3.anchors);
        // A dimension of an older file, its anchors on nodes only, reads.
        let older: Anchor =
            serde_json::from_str(r#"{"point":0,"shape":1,"node":2}"#).expect("older anchor");
        assert_eq!(older.segment, None);
        assert_eq!(older.node, 2);
    }

    /// The object deleted: the dimension stays where it is and lets go.
    #[test]
    fn a_dimension_lets_go_of_a_deleted_object() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.create_dimension(
            Point::new(10.0, 10.0),
            Point::new(50.0, 10.0),
            Point::new(30.0, 0.0),
        );
        let dim = app.selection[0];
        app.run(Command::DeleteShapes { shapes: vec![rect] });
        app.bake_dimensions();
        let d = Dimension::of(app.doc().find_shape(dim).expect("dim")).expect("data");
        assert!(d.anchors.is_empty());
        assert!((d.value() - 40.0).abs() < 1e-9);
    }

    /// #3348: a dimension's label, picked on its own (Ctrl+click), goes
    /// on its own with Delete and the lines stay; its lines go on their
    /// own the same way; one Undo brings the whole dimension back.
    #[test]
    fn a_dimension_part_deletes_on_its_own() {
        for part_is_label in [true, false] {
            let mut app = App::headless();
            app.view.zoom = 1.0;
            app.create_dimension(
                Point::new(10.0, 10.0),
                Point::new(50.0, 10.0),
                Point::new(30.0, 0.0),
            );
            let dim = app.selection[0];
            let children = match &app.doc().find_shape(dim).expect("dim").kind {
                ShapeKind::Group { children } => children.clone(),
                _ => panic!("a group"),
            };
            let is_label = |c: &Shape| matches!(c.kind, ShapeKind::Text { .. });
            let part = children
                .iter()
                .find(|c| is_label(c) == part_is_label && !matches!(&c.kind, ShapeKind::Path { path, .. } if path.elements().is_empty()))
                .expect("part")
                .id;
            let kept: Vec<ShapeId> = children
                .iter()
                .filter(|c| is_label(c) != part_is_label)
                .filter(|c| !matches!(&c.kind, ShapeKind::Path { path, .. } if path.elements().is_empty()))
                .map(|c| c.id)
                .collect();
            app.select(vec![part]);
            app.delete_selection();
            app.bake_dimensions();
            assert!(app.doc().find_shape(part).is_none(), "the part is gone");
            assert!(app.doc().find_shape(dim).is_none(), "the dimension broke apart");
            for id in &kept {
                assert!(app.doc().find_shape(*id).is_some(), "the rest stays: {id:?}");
            }
            app.engine.undo().expect("undo");
            let back = app.doc().find_shape(dim).expect("the dimension is back");
            assert!(Dimension::of(back).is_some());
            assert!(app.doc().find_shape(part).is_some());
        }
    }

    /// The preview follows the pointer; Horizontal or Vertical keeps the
    /// larger span; a segment's ends are found under the pointer.
    #[test]
    fn previews_and_segments() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        app.tool = crate::tools::Tool::HorizontalVerticalDimension;
        assert!(app.dimension_preview(Point::ZERO).is_none());
        app.dimension_points = vec![Point::new(0.0, 0.0), Point::new(30.0, 4.0)];
        let d = app
            .dimension_preview(Point::new(10.0, 20.0))
            .expect("preview");
        assert_eq!(
            d.measure,
            Measure::Linear {
                a: Point::new(0.0, 0.0),
                b: Point::new(30.0, 0.0),
                at: Point::new(10.0, 20.0)
            }
        );
        app.dimension_points.clear();
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 50.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("shape");
        let (a, b) = app
            .segment_ends_at(Point::new(30.0, 10.5))
            .expect("segment");
        let (lo, hi) = if a.x < b.x { (a, b) } else { (b, a) };
        assert_eq!((lo, hi), (Point::new(10.0, 10.0), Point::new(50.0, 10.0)));
        assert!(app.segment_ends_at(Point::new(30.0, 20.0)).is_none());
    }

    #[test]
    fn dimension_tools_measure_clip_contents_only_while_editing_them() {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        let mut rectangle = |rect| {
            app.new_shape(ShapeKind::Rect {
                rect,
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle")
        };
        let frame = rectangle(Rect::new(40.0, 40.0, 160.0, 140.0));
        let art = rectangle(Rect::new(70.0, 70.0, 120.0, 110.0));
        app.place_inside(vec![art], frame);

        let near_art = Point::new(95.0, 71.0);
        let near_frame = Point::new(95.0, 41.0);
        let d = Dimension::new(
            Measure::Linear {
                a: Point::new(70.0, 70.0),
                b: Point::new(120.0, 70.0),
                at: Point::new(95.0, 60.0),
            },
            DimensionStyle::default(),
        );
        assert!(app.segment_ends_at(near_art).is_none());
        assert!(app.segment_ends_at(near_frame).is_some());
        assert!(app.anchors_for(&d).is_empty());
        assert_eq!(anchors_on(&app.page_layers(), &d, 3.0).len(), 2);

        app.select(vec![frame]);
        app.edit_clip_frame();
        assert!(app.segment_ends_at(near_art).is_some());
        let anchors = app.anchors_for(&d);
        assert_eq!(anchors.len(), 2);
        assert!(anchors.iter().all(|a| a.shape == art));
    }

    #[test]
    fn labels_follow_the_style() {
        let d = Dimension {
            measure: Measure::Linear {
                a: Point::new(0.0, 0.0),
                b: Point::new(25.4, 0.0),
                at: Point::new(0.0, 10.0),
            },
            style: DimensionStyle::default(),
            text: None,
            drawn: None,
            anchors: Vec::new(),
        };
        assert_eq!(d.label(Units::Millimeters), "25.40 mm");
        let inches = Dimension {
            style: DimensionStyle {
                units: "in".into(),
                precision: 3,
                prefix: "W ".into(),
                suffix: " max".into(),
                ..Default::default()
            },
            ..d.clone()
        };
        assert_eq!(inches.label(Units::Millimeters), "W 1.000 \" max");
        let bare = Dimension {
            style: DimensionStyle {
                show_units: false,
                precision: 0,
                ..Default::default()
            },
            ..d
        };
        assert_eq!(bare.label(Units::Millimeters), "25");
        let angle = Dimension {
            measure: Measure::Angular {
                center: Point::ZERO,
                a: Point::new(10.0, 0.0),
                b: Point::new(0.0, 10.0),
                at: Point::new(5.0, 5.0),
            },
            style: DimensionStyle {
                precision: 1,
                ..Default::default()
            },
            text: None,
            drawn: None,
            anchors: Vec::new(),
        };
        assert_eq!(angle.label(Units::Millimeters), "90.0\u{b0}");
    }

    /// The style's font, colours, line width, arrowheads and rounded ends
    /// reach the dimension's lines, heads and label; a style saved before
    /// they existed reads as before (#475).
    #[test]
    fn the_style_sets_the_look_of_lines_heads_and_label() {
        use tracedraw_core::LineCap;
        let red = Color::rgb8(200, 0, 0);
        let blue = Color::rgb8(0, 0, 200);
        let d = Dimension {
            measure: Measure::Linear {
                a: Point::new(0.0, 0.0),
                b: Point::new(50.0, 0.0),
                at: Point::new(0.0, 10.0),
            },
            style: DimensionStyle {
                font: "Some Font".into(),
                line_color: red,
                text_color: blue,
                line_width: 0.5,
                arrows: ArrowStyle::Open,
                round_ends: true,
                ..Default::default()
            },
            text: None,
            drawn: None,
            anchors: Vec::new(),
        };
        let ids = [ShapeId(1), ShapeId(2), ShapeId(3)];
        let [line, heads, label] = d.shapes(ids, "Arial", Units::Millimeters);
        let st = line.stroke.clone().expect("stroke");
        assert_eq!((st.color, st.width, st.cap), (red, 0.5, LineCap::Round));
        assert_eq!(label.fill, Fill::Solid(blue));
        match &label.kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].font_family, "Some Font"),
            _ => panic!("label"),
        }
        // Open heads are strokes with the lines: no filled heads.
        let heads_path = |s: &Shape| match &s.kind {
            ShapeKind::Path { path, .. } => path.elements().len(),
            _ => 0,
        };
        assert_eq!(heads_path(&heads), 0);
        let plain = Dimension {
            style: DimensionStyle::default(),
            ..d.clone()
        };
        let [pl, ph, plabel] = plain.shapes(ids, "Arial", Units::Millimeters);
        assert!(heads_path(&ph) > 0, "filled heads at first");
        assert!(
            line_count(&line) > line_count(&pl),
            "the open heads' strokes"
        );
        match &plabel.kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].font_family, "Arial"),
            _ => panic!("label"),
        }
        for a in [ArrowStyle::Dot, ArrowStyle::Tick, ArrowStyle::None] {
            let x = Dimension {
                style: DimensionStyle {
                    arrows: a,
                    ..Default::default()
                },
                ..d.clone()
            };
            let [_, h, _] = x.shapes(ids, "Arial", Units::Millimeters);
            assert_eq!(heads_path(&h) > 0, a == ArrowStyle::Dot, "{a:?}");
        }
        let old: DimensionStyle = serde_json::from_str(r#"{"precision":1}"#).expect("old");
        assert_eq!(old.line_color, Color::BLACK);
        assert_eq!(old.arrows, ArrowStyle::Filled);
        assert!(old.font.is_empty());
    }

    fn line_count(s: &Shape) -> usize {
        match &s.kind {
            ShapeKind::Path { path, .. } => path
                .elements()
                .iter()
                .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
                .count(),
            _ => 0,
        }
    }

    /// A dimension is a group that knows what it measures; its style is
    /// changed from the bar; scaling it changes the value it shows and
    /// leaves the group without a transform; undo takes both back.
    #[test]
    fn dimensions_redraw_for_their_style_and_their_size() {
        let mut app = App::headless();
        app.create_dimension(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Point::new(20.0, 10.0),
        );
        let id = app.selection[0];
        assert_eq!(label_of(&app, id), "40.00 mm");
        // The dimension line runs at y 10, the extension lines past it.
        let g = app.doc().find_shape(id).cloned().expect("group");
        assert!(g.bounds().y1 >= 12.0 - 1e-6, "{:?}", g.bounds());
        app.set_dimension_style(|s| {
            s.precision = 0;
            s.suffix = " long".into();
        });
        assert_eq!(label_of(&app, id), "40 mm long");
        assert_eq!(app.dimension_style.precision, 0);
        // Scale it by 2 about the origin: dynamic dimensioning.
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::scale(2.0),
        });
        let depth = app.engine.history_labels().0.len();
        app.bake_dimensions();
        assert_eq!(app.engine.history_labels().0.len(), depth);
        assert_eq!(label_of(&app, id), "80 mm long");
        let g = app.doc().find_shape(id).cloned().expect("group");
        assert_eq!(g.transform, Affine::IDENTITY);
        match Dimension::of(&g).expect("dimension").measure {
            Measure::Linear { b, .. } => assert_eq!(b, Point::new(80.0, 0.0)),
            other => panic!("{other:?}"),
        }
        app.undo();
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "40 mm long");
        // An angular dimension and a centred label.
        app.dimension_style.text_position = TextPosition::Centered;
        // Its decimals, prefix and suffix are the angular ones (#1436).
        app.settings.angular_dimension = AngularDefaults::from_style(&app.dimension_style);
        app.create_angular_dimension(
            Point::new(100.0, 0.0),
            Point::new(110.0, 0.0),
            Point::new(100.0, 10.0),
            Point::new(108.0, 8.0),
        );
        let a = app.selection[0];
        assert_eq!(label_of(&app, a), "90\u{b0} long");
        // Something that is not a dimension is not one.
        assert!(Dimension::of(&Shape::new(
            ShapeId(1),
            ShapeKind::Group { children: vec![] }
        ))
        .is_none());
    }

    fn label_id(app: &App, id: ShapeId) -> ShapeId {
        match &app.doc().find_shape(id).expect("group").kind {
            ShapeKind::Group { children } => children[2].id,
            other => panic!("{other:?}"),
        }
    }

    /// Edit the label of dimension `id` as the Text tool would, then let
    /// the frame read it back.
    fn type_label(app: &mut App, id: ShapeId, text: &str) {
        let lid = label_id(app, id);
        let mut t = app.doc().find_shape(lid).cloned().expect("label");
        if let ShapeKind::Text { spans, .. } = &mut t.kind {
            spans.truncate(1);
            spans[0].text = text.into();
        }
        app.run(Command::SetShapeKind {
            shape: lid,
            kind: t.kind,
        });
        app.bake_dimensions();
    }

    fn dimension(app: &App, id: ShapeId) -> Dimension {
        Dimension::of(app.doc().find_shape(id).expect("group")).expect("dimension")
    }

    fn forty(app: &mut App) -> ShapeId {
        app.create_dimension(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Point::new(20.0, 10.0),
        );
        app.selection[0]
    }

    /// #5636: a measured label follows a new drawing scale, in the step
    /// that set it; a label typed over stays as typed.
    #[test]
    fn labels_follow_the_drawing_scale() {
        let mut app = App::headless();
        app.dimension_style.precision = 0;
        app.dimension_style.show_units = false;
        let id = forty(&mut app);
        app.create_dimension(
            Point::new(0.0, 20.0),
            Point::new(40.0, 20.0),
            Point::new(20.0, 30.0),
        );
        let typed = app.selection[0];
        type_label(&mut app, typed, "Wall");
        assert_eq!(label_of(&app, id), "40");
        let hundred = crate::drawing_scale::PRESETS
            .iter()
            .find(|p| p.label == "1:100")
            .copied()
            .expect("1:100");
        app.set_drawing_scale_preset(&hundred);
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "4000");
        assert_eq!(label_of(&app, typed), "Wall");
        app.undo();
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "40");
        assert!((app.doc().metadata.rulers.world_per_page() - 1.0).abs() < 1e-9);
    }

    /// Break Apart frees a dimension's lines, arrowheads and label as
    /// objects of their own, selected, in one undo step; arrowheads drawn
    /// with the lines leave no empty object (#644).
    #[test]
    fn break_apart_frees_the_lines_heads_and_label() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let depth = app.engine.history_labels().0.len();
        app.break_apart();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        assert!(app.doc().find_shape(id).is_none(), "no dimension left");
        let top: Vec<Shape> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.clone())
            .collect();
        assert_eq!(top.len(), 3);
        assert_eq!(app.selection.len(), 3);
        assert!(top.iter().all(|s| Dimension::of(s).is_none()));
        assert!(top.iter().any(
            |s| matches!(&s.kind, ShapeKind::Text { spans, .. } if spans[0].text == "40.00 mm")
        ));
        app.undo();
        assert!(Dimension::of(app.doc().find_shape(id).expect("back")).is_some());
        // Open heads: the lines and the label.
        app.dimension_style.arrows = ArrowStyle::Open;
        let open = forty(&mut app);
        app.select(vec![open]);
        app.break_apart();
        assert_eq!(app.selection.len(), 2);
    }

    /// A label edited in place stays live while it holds the measured
    /// value (the text around it becomes the prefix and suffix, scaling
    /// changes the number); without it, it stays as typed until the
    /// measured value is asked back; a deleted label comes back measured;
    /// its font, size and colour become the style's (#644).
    #[test]
    fn a_label_edited_in_place_stays_linked() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let depth = app.engine.history_labels().0.len();
        type_label(&mut app, id, "W 40.00 mm max");
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let d = dimension(&app, id);
        assert_eq!(
            (d.style.prefix.as_str(), d.style.suffix.as_str()),
            ("W ", " max")
        );
        assert_eq!(d.text, None);
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::scale(2.0),
        });
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "W 80.00 mm max");
        // Without the number: as typed, whatever the size.
        type_label(&mut app, id, "About eighty");
        assert_eq!(dimension(&app, id).text.as_deref(), Some("About eighty"));
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::scale(0.5),
        });
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "About eighty");
        assert!(app
            .first_selected_dimension()
            .is_some_and(|d| d.text.is_some()));
        // The label's text deleted (its editing ended), the measured value
        // comes back.
        let lid = label_id(&app, id);
        app.run(Command::DeleteShapes { shapes: vec![lid] });
        app.bake_dimensions();
        assert_eq!(label_of(&app, id), "W 40.00 mm max");
        assert!(app
            .first_selected_dimension()
            .is_some_and(|d| d.text.is_none()));
        // A longer number is not the value with a prefix.
        let plain = forty(&mut app);
        type_label(&mut app, plain, "140.00 mm");
        let d = dimension(&app, plain);
        assert_eq!(d.text.as_deref(), Some("140.00 mm"));
        assert!(d.style.prefix.is_empty());
        // Deleted, the measured label comes back.
        let lid = label_id(&app, plain);
        app.run(Command::DeleteShapes { shapes: vec![lid] });
        app.bake_dimensions();
        assert_eq!(label_of(&app, plain), "40.00 mm");
        // Font, size and colour of the label become the style's.
        let lid = label_id(&app, plain);
        let mut t = app.doc().find_shape(lid).cloned().expect("label");
        if let ShapeKind::Text { spans, .. } = &mut t.kind {
            spans[0].font_family = "Other Font".into();
            spans[0].size_pt = 14.0;
        }
        let red = Color::rgb8(200, 0, 0);
        app.engine
            .run_batch(
                "Edit",
                &[
                    Command::SetShapeKind {
                        shape: lid,
                        kind: t.kind,
                    },
                    Command::SetFill {
                        shapes: vec![lid],
                        fill: Fill::Solid(red),
                    },
                ],
            )
            .expect("edit");
        app.bake_dimensions();
        let st = dimension(&app, plain).style;
        assert_eq!(
            (st.font.as_str(), st.text_size, st.text_color),
            ("Other Font", 14.0, red)
        );
        // Undo takes the edit and what was read back together.
        app.undo();
        app.bake_dimensions();
        assert_eq!(dimension(&app, plain).style.text_size, 10.0);
    }

    /// New units or a new font for new text do not make a measured label
    /// a typed one; a dimension saved before labels were noted reads its
    /// label as measured.
    #[test]
    fn new_units_or_default_font_keep_labels_measured() {
        let mut app = App::headless();
        let id = forty(&mut app);
        app.units = Units::Inches;
        app.text_font = "Another Font".into();
        app.run(Command::SetObjectData {
            shape: id,
            data: app.doc().find_shape(id).expect("g").data.clone(),
        });
        app.bake_dimensions();
        let d = dimension(&app, id);
        assert_eq!(d.text, None);
        assert!(d.style.font.is_empty() && d.style.prefix.is_empty());
        let mut old = d.clone();
        old.drawn = None;
        let json = serde_json::to_string(&old).expect("json");
        assert!(!json.contains("drawn") && !json.contains("\"text\""));
        let g = app.doc().find_shape(id).cloned().expect("g");
        assert_eq!(old.read_back(&g, None, None), None);
    }

    /// A linear dimension's label sits in the middle of its line, toward
    /// either end, or outside the extension lines, where the line runs
    /// on under it (#1500); a style saved before reads as the middle.
    #[test]
    fn the_label_sits_where_chosen_along_the_line() {
        let measure = Measure::Linear {
            a: Point::new(0.0, 0.0),
            b: Point::new(100.0, 0.0),
            at: Point::new(0.0, 10.0),
        };
        let ids = [ShapeId(1), ShapeId(2), ShapeId(3)];
        let placed = |along: LabelAlong| {
            let d = Dimension::new(
                measure,
                DimensionStyle {
                    label_along: along,
                    ..Default::default()
                },
            );
            let [lines, _, label] = d.shapes(ids, "Arial", Units::Millimeters);
            let reach = match &lines.kind {
                ShapeKind::Path { path, .. } => path.bounding_box(),
                _ => panic!("path"),
            };
            (label.transform.as_coeffs()[4], reach)
        };
        let (middle, plain) = placed(LabelAlong::Middle);
        let (start, _) = placed(LabelAlong::Start);
        let (end, _) = placed(LabelAlong::End);
        let (before, run_back) = placed(LabelAlong::OutsideStart);
        let (after, run_on) = placed(LabelAlong::OutsideEnd);
        assert!(start > 0.0 && start < middle - 10.0, "{start} {middle}");
        assert!(end < 100.0 && end > middle + 10.0, "{end} {middle}");
        assert!(before < -2.0, "{before}");
        assert!(after > 100.0, "{after}");
        assert!(plain.x0 > -1e-9 && plain.x1 < 100.0 + 1e-9, "{plain:?}");
        assert!(run_back.x0 < -2.0, "{run_back:?}");
        assert!(run_on.x1 > 102.0, "{run_on:?}");
        // A line too short for the label between its arrowheads keeps it
        // in the middle.
        assert_eq!(LabelAlong::Start.offset(10.0, 8.0, ARROW_LEN), 0.0);
        let old: DimensionStyle = serde_json::from_str(r#"{"precision":1}"#).expect("old");
        assert_eq!(old.label_along, LabelAlong::Middle);
    }

    /// The extension lines' gap and overshoot, the arrowheads' size and a
    /// horizontal label; a style saved before them reads as before.
    #[test]
    fn more_options_shape_the_dimension() {
        let measure = Measure::Linear {
            a: Point::new(0.0, 0.0),
            b: Point::new(30.0, 30.0),
            at: Point::new(0.0, 20.0),
        };
        let ids = [ShapeId(1), ShapeId(2), ShapeId(3)];
        let plain = Dimension::new(measure, DimensionStyle::default());
        let [pl, _, plabel] = plain.shapes(ids, "Arial", Units::Millimeters);
        let styled = Dimension::new(
            measure,
            DimensionStyle {
                extension_gap: 2.0,
                extension_overshoot: 5.0,
                horizontal_text: true,
                ..Default::default()
            },
        );
        let [l, _, label] = styled.shapes(ids, "Arial", Units::Millimeters);
        let first = |s: &Shape| match &s.kind {
            ShapeKind::Path { path, .. } => match (path.elements()[0], path.elements()[1]) {
                (
                    tracedraw_core::geometry::PathEl::MoveTo(a),
                    tracedraw_core::geometry::PathEl::LineTo(b),
                ) => (a, b),
                other => panic!("{other:?}"),
            },
            _ => panic!("path"),
        };
        let (a0, b0) = first(&pl);
        let (a1, b1) = first(&l);
        assert!(a0.distance(Point::ZERO) < 1e-9);
        assert!((a1.distance(Point::ZERO) - 2.0).abs() < 1e-9, "{a1:?}");
        assert!((b1.distance(a1) - (b0.distance(a0) + 3.0 - 2.0)).abs() < 1e-9);
        // The slanted label turns with its line, the horizontal one not.
        assert!(plabel.transform.as_coeffs()[1].abs() > 0.1);
        assert_eq!(label.transform.as_coeffs()[1], 0.0);
        let old: DimensionStyle = serde_json::from_str(r#"{"precision":1}"#).expect("old");
        assert_eq!(
            (
                old.extension_gap,
                old.extension_overshoot,
                old.horizontal_text
            ),
            (0.0, OVERSHOOT, false)
        );
        let odd = DimensionStyle {
            extension_overshoot: f64::NAN,
            extension_gap: f64::INFINITY,
            ..Default::default()
        };
        assert_eq!(odd.lengths(), (0.0, OVERSHOOT));
    }

    /// #4319: a thick line makes the arrowheads larger, so it does not
    /// cover them; a thin one keeps their usual size.
    #[test]
    fn arrowheads_grow_with_a_thick_line() {
        let measure = Measure::Linear {
            a: Point::new(0.0, 0.0),
            b: Point::new(100.0, 0.0),
            at: Point::new(0.0, 20.0),
        };
        let ids = [ShapeId(1), ShapeId(2), ShapeId(3)];
        let heads = |line_width: f64| {
            let d = Dimension::new(
                measure,
                DimensionStyle {
                    line_width,
                    ..Default::default()
                },
            );
            let [_, h, _] = d.shapes(ids, "Arial", Units::Millimeters);
            match &h.kind {
                ShapeKind::Path { path, .. } => path.bounding_box().height(),
                _ => panic!("path"),
            }
        };
        assert!((heads(0.0) - 2.0 * ARROW_HALF).abs() < 1e-6);
        assert!((heads(0.3) - 2.0 * ARROW_HALF).abs() < 1e-6);
        // 0.1 inch: the heads are four times as wide as the line.
        let w = 2.54;
        assert!((heads(w) - 4.0 * w).abs() < 1e-6, "{}", heads(w));
        assert!(heads(5.0) > 4.0 * 2.54);
    }

    /// Convert to Curves makes a dimension a group of plain curves: its
    /// lines, its filled arrowheads and its label as curves, no longer a
    /// dimension, in one undo step; an angle's arc is a few clean curves
    /// (#640).
    #[test]
    fn convert_to_curves_makes_a_dimension_plain_curves() {
        let mut app = App::headless();
        app.create_angular_dimension(
            Point::new(0.0, 0.0),
            Point::new(30.0, 0.0),
            Point::new(0.0, 30.0),
            Point::new(20.0, 20.0),
        );
        let id = app.selection[0];
        let g = app.doc().find_shape(id).cloned().expect("group");
        let ShapeKind::Group { children } = &g.kind else {
            panic!("group");
        };
        // Two sides and one arc of a few curves.
        let els = match &children[0].kind {
            ShapeKind::Path { path, .. } => path.elements().len(),
            _ => 0,
        };
        assert!(els <= 12, "{els} elements");
        assert!(app.can_convert_to_curves());
        let depth = app.engine.history_labels().0.len();
        app.convert_to_curves();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let g = app.doc().find_shape(id).cloned().expect("group");
        assert!(Dimension::of(&g).is_none() && !is_dimension(&g));
        let ShapeKind::Group { children } = &g.kind else {
            panic!("group");
        };
        assert_eq!(children.len(), 3);
        assert!(children
            .iter()
            .all(|c| matches!(c.kind, ShapeKind::Path { .. })));
        assert!(matches!(children[2].fill, Fill::Solid(_)));
        assert!(!app.can_convert_to_curves());
        // Not redrawn as a dimension again.
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::scale(2.0),
        });
        app.bake_dimensions();
        let g = app.doc().find_shape(id).cloned().expect("group");
        assert_ne!(g.transform, Affine::IDENTITY);
        // Open arrowheads leave no empty curve.
        app.dimension_style.arrows = ArrowStyle::Open;
        app.create_dimension(
            Point::new(0.0, 50.0),
            Point::new(40.0, 50.0),
            Point::new(20.0, 60.0),
        );
        let open = app.selection[0];
        app.convert_to_curves();
        match &app.doc().find_shape(open).expect("group").kind {
            ShapeKind::Group { children } => assert_eq!(children.len(), 2),
            other => panic!("{other:?}"),
        }
        app.undo();
        assert!(Dimension::of(app.doc().find_shape(open).expect("back")).is_some());
    }

    /// The label emptied while it is typed, then a click elsewhere with
    /// the Text tool (the empty label deleted and a new text started in
    /// the same frame): every step undoes and redoes, and a step undone
    /// is never followed up with a step of its own (#644).
    #[test]
    fn undo_after_an_emptied_label_goes_all_the_way_back() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let made = app.engine.history_labels().0.len();
        let lid = label_id(&app, id);
        app.set_tool(crate::tools::Tool::Text);
        app.begin_dimension_label_edit(id, lid);
        let mut spans = app.edit_spans().expect("spans");
        spans.truncate(1);
        spans[0].text.clear();
        app.set_edit_spans(spans);
        app.bake_dimensions();
        // Empty while typed: the measured value does not come back yet.
        assert_eq!(label_of(&app, id), "");
        let before_click = app.engine.history_labels().0.len();
        app.start_text(Point::new(100.0, 100.0), None);
        // finish_text read the deleted label back in its own step: the
        // drawing right after it already shows the measured label.
        assert_eq!(app.engine.history_labels().0.len(), before_click + 2);
        assert_eq!(label_of(&app, id), "40.00 mm", "measured again");
        app.text_insert("x");
        app.bake_dimensions();
        app.finish_text();
        app.bake_dimensions();
        let top = app.engine.history_labels().0.len();
        // Undone, the new text's step leaves the delete's step consistent,
        // and the look after an undo records no step of its own.
        app.undo();
        let depth = app.engine.history_labels().0.len();
        assert_eq!(label_of(&app, id), "40.00 mm");
        app.bake_dimensions();
        assert_eq!(
            app.engine.history_labels().0.len(),
            depth,
            "no step after undo"
        );
        assert_eq!(app.engine.history_labels().1.len(), 1, "redo kept");
        app.redo();
        app.bake_dimensions();
        assert_eq!(app.engine.history_labels().0.len(), top);
        for _ in made..top {
            app.undo();
            app.bake_dimensions();
        }
        assert_eq!(app.engine.history_labels().0.len(), made);
        assert_eq!(label_of(&app, id), "40.00 mm");
        assert_eq!(app.engine.history_labels().1.len(), top - made, "redo kept");
        for _ in made..top {
            app.redo();
            app.bake_dimensions();
        }
        assert_eq!(app.engine.history_labels().0.len(), top);
        assert_eq!(label_of(&app, id), "40.00 mm");
    }

    /// A decimal typed after the value makes another number, not a
    /// suffix; a dimension saved before labels were noted reads an edit
    /// begun in place; a fill picked for a selected dimension colours its
    /// label only, the lines and arrowheads keeping the line colour.
    #[test]
    fn decimals_older_dimensions_and_fills_read_back() {
        let mut app = App::headless();
        app.dimension_style.precision = 0;
        app.dimension_style.show_units = false;
        let id = forty(&mut app);
        assert_eq!(label_of(&app, id), "40");
        type_label(&mut app, id, "40.5");
        let d = dimension(&app, id);
        assert_eq!(d.text.as_deref(), Some("40.5"));
        assert!(d.style.suffix.is_empty());
        assert_eq!(find_value("40,5 x", "40"), None);
        assert_eq!(find_value("40. x", "40"), Some(0));
        // Older: no note of how the label was drawn.
        app.dimension_style = DimensionStyle::default();
        let old = forty(&mut app);
        let mut d = dimension(&app, old);
        d.drawn = None;
        let g = app.doc().find_shape(old).cloned().expect("g");
        app.run(Command::SetObjectData {
            shape: old,
            data: with_data(g.data, &d),
        });
        app.bake_dimensions();
        let lid = label_id(&app, old);
        app.begin_dimension_label_edit(old, lid);
        type_label(&mut app, old, "W 40.00 mm");
        let d = dimension(&app, old);
        assert_eq!(d.style.prefix, "W ");
        assert!(d.drawn.is_some() && app.dimension_labels_seen.is_empty());
        // A palette colour on the selected dimension.
        app.finish_text();
        app.select(vec![old]);
        let red = Color::rgb8(200, 0, 0);
        app.apply_fill(Fill::Solid(red));
        app.bake_dimensions();
        assert_eq!(dimension(&app, old).style.text_color, red);
        let ShapeKind::Group { children } = &app.doc().find_shape(old).expect("g").kind else {
            panic!("group");
        };
        assert_eq!(children[2].fill, Fill::Solid(red));
        assert_eq!(children[1].fill, Fill::Solid(Color::BLACK));
        assert_eq!(children[0].fill, Fill::None);
        let partial: DrawnLabel = serde_json::from_str(r#"{"text":"a"}"#).expect("drawn");
        assert_eq!(partial.value, "");
    }

    /// A colour dragged in a picker over a selected dimension stays one
    /// undo step while the label's colour is read back each frame; an
    /// outline colour picked for it becomes the line colour.
    #[test]
    fn a_dragged_fill_on_a_dimension_is_one_step() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let depth = app.engine.history_labels().0.len();
        for c in [10, 80, 160] {
            app.apply_fill_live(Fill::Solid(Color::rgb8(c, 0, 0)));
            app.bake_dimensions();
        }
        app.end_live_fill();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        assert_eq!(dimension(&app, id).style.text_color, Color::rgb8(160, 0, 0));
        let blue = Color::rgb8(0, 0, 200);
        let lines = match &app.doc().find_shape(id).expect("g").kind {
            ShapeKind::Group { children } => children[0].id,
            other => panic!("{other:?}"),
        };
        let mut st = app
            .doc()
            .find_shape(lines)
            .and_then(|s| s.stroke.clone())
            .expect("stroke");
        st.color = blue;
        app.run(Command::SetStroke {
            shapes: vec![lines],
            stroke: Some(st),
        });
        app.bake_dimensions();
        assert_eq!(dimension(&app, id).style.line_color, blue);
        // An empty label not being typed is the measured one.
        type_label(&mut app, id, " ");
        assert_eq!(label_of(&app, id), "40.00 mm");
    }

    /// A text background set on the label with the Text tool stays when
    /// the label's colour changes and when the dimension is moved (#3347).
    #[test]
    fn the_label_keeps_its_text_background() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let lid = label_id(&app, id);
        let black = Fill::Solid(Color::BLACK);
        let background = |app: &App| {
            let lid = label_id(app, id);
            match &app.doc().find_shape(lid).expect("label").kind {
                ShapeKind::Text { spans, .. } => spans[0].background.clone(),
                other => panic!("{other:?}"),
            }
        };
        let mut spans = match &app.doc().find_shape(lid).expect("label").kind {
            ShapeKind::Text { spans, .. } => spans.clone(),
            other => panic!("{other:?}"),
        };
        spans[0].background = Some(black.clone());
        app.set_text_spans(lid, spans);
        app.bake_dimensions();
        assert_eq!(dimension(&app, id).style.text_background, Some(black.clone()));
        let white = Color::WHITE;
        app.run(Command::SetFill {
            shapes: vec![label_id(&app, id)],
            fill: Fill::Solid(white),
        });
        app.bake_dimensions();
        assert_eq!(dimension(&app, id).style.text_color, white);
        assert_eq!(background(&app), Some(black.clone()), "after the colour");
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::translate((0.0, 15.0)),
        });
        app.bake_dimensions();
        assert_eq!(background(&app), Some(black), "after a move");
        assert_eq!(dimension(&app, id).style.text_color, white);
    }

    /// The label noted when an edit of an older dimension began is for
    /// that edit only: it goes when the editing ends and with the drawing
    /// left for another tab.
    #[test]
    fn noted_labels_go_with_the_edit() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let mut d = dimension(&app, id);
        d.drawn = None;
        let g = app.doc().find_shape(id).cloned().expect("g");
        app.run(Command::SetObjectData {
            shape: id,
            data: with_data(g.data, &d),
        });
        let lid = label_id(&app, id);
        app.begin_dimension_label_edit(id, lid);
        assert_eq!(app.dimension_labels_seen.len(), 1);
        app.finish_text();
        assert!(app.dimension_labels_seen.is_empty());
        app.begin_dimension_label_edit(id, lid);
        app.new_document();
        assert!(app.dimension_labels_seen.is_empty());
    }

    /// What a keystroke costs in a dimension's label (with its read-back
    /// and redraw) against one in a plain text, on a page of 400 objects
    /// and 50 dimensions:
    /// `cargo test --release -- --ignored frame_times_typing_in_a_dimension_label --nocapture`.
    #[test]
    #[ignore]
    fn frame_times_typing_in_a_dimension_label() {
        let mut app = App::headless();
        for i in 0..400 {
            let x = (i % 20) as f64 * 10.0;
            let y = (i / 20) as f64 * 10.0;
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, y, x + 8.0, y + 8.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        }
        let mut dims = Vec::new();
        for i in 0..50 {
            let y = 250.0 + i as f64 * 5.0;
            app.create_dimension(
                Point::new(0.0, y),
                Point::new(40.0, y),
                Point::new(20.0, y + 3.0),
            );
            dims.push(app.selection[0]);
        }
        app.bake_dimensions();
        let mut time = |app: &mut App| {
            let start = web_time::Instant::now();
            for _ in 0..100 {
                app.text_insert("x");
                app.bake_dimensions();
            }
            start.elapsed().as_secs_f64() * 1000.0 / 100.0
        };
        let lid = label_id(&app, dims[0]);
        app.begin_dimension_label_edit(dims[0], lid);
        let label = time(&mut app);
        app.finish_text();
        app.start_text(Point::new(300.0, 300.0), None);
        let plain = time(&mut app);
        println!("keystroke: dimension label {label:.3} ms, plain text {plain:.3} ms");
    }

    /// What a drag step of a rectangle costs on a page of 400 objects
    /// when 50 dimensions hold to it: on its edges (#1178) against on its
    /// corners (#838) and against 50 loose dimensions:
    /// `cargo test --release -- --ignored frame_times_dragging_an_object_with_dimensions --nocapture`.
    #[test]
    #[ignore]
    fn frame_times_dragging_an_object_with_dimensions() {
        let mut page = |place: fn(i: f64) -> (Point, Point)| {
            let mut app = App::headless();
            app.view.zoom = 1.0;
            for i in 0..400 {
                let x = (i % 20) as f64 * 10.0;
                let y = (i / 20) as f64 * 10.0;
                app.new_shape(ShapeKind::Rect {
                    rect: Rect::new(x, y, x + 8.0, y + 8.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            }
            let rect = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(300.0, 300.0, 400.0, 400.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            for i in 0..50 {
                let (a, b) = place(i as f64);
                app.create_dimension(a, b, Point::new(350.0, 420.0 + i as f64 * 2.0));
            }
            app.bake_dimensions();
            let start = web_time::Instant::now();
            for _ in 0..100 {
                app.run(Command::TransformShapes {
                    shapes: vec![rect],
                    transform: Affine::translate((0.5, 0.25)),
                });
                app.bake_dimensions();
            }
            start.elapsed().as_secs_f64() * 1000.0 / 100.0
        };
        let edges = page(|i| (Point::new(300.0, 310.0 + i), Point::new(400.0, 320.0 + i)));
        let nodes = page(|_| (Point::new(300.0, 300.0), Point::new(400.0, 300.0)));
        let loose = page(|i| (Point::new(100.0, 310.0 + i), Point::new(200.0, 320.0 + i)));
        println!(
            "drag step with 50 dimensions: on edges {edges:.3} ms, on corners {nodes:.3} ms, loose {loose:.3} ms"
        );
    }

    /// Joined, the extension lines run into the dimension line (or arc)
    /// in one curve with corners, nothing past them, the corners rounded
    /// by the corner radius; a centred label breaks it in two (#641).
    #[test]
    fn joined_lines_meet_in_rounded_corners() {
        use tracedraw_core::geometry::PathEl;
        let ids = [ShapeId(1), ShapeId(2), ShapeId(3)];
        let lines = |measure: Measure, style: DimensionStyle| {
            let [l, _, _] = Dimension::new(measure, style).shapes(ids, "Arial", Units::Millimeters);
            match l.kind {
                ShapeKind::Path { path, .. } => path,
                other => panic!("{other:?}"),
            }
        };
        let count =
            |p: &BezPath, f: fn(&PathEl) -> bool| p.elements().iter().filter(|e| f(e)).count();
        let moves = |p: &BezPath| count(p, |e| matches!(e, PathEl::MoveTo(_)));
        let curves = |p: &BezPath| count(p, |e| matches!(e, PathEl::CurveTo(..)));
        let linear = Measure::Linear {
            a: Point::new(0.0, 0.0),
            b: Point::new(40.0, 0.0),
            at: Point::new(20.0, 10.0),
        };
        let apart = lines(linear, DimensionStyle::default());
        assert_eq!(moves(&apart), 3, "off: three separate lines");
        let sharp = lines(
            linear,
            DimensionStyle {
                joined: true,
                ..Default::default()
            },
        );
        assert_eq!(moves(&sharp), 1);
        assert_eq!(curves(&sharp), 0);
        assert!(sharp
            .elements()
            .contains(&PathEl::LineTo(Point::new(0.0, 10.0))));
        // Nothing past the dimension line.
        assert!((sharp.bounding_box().y1 - 10.0).abs() < 1e-9);
        let round = lines(
            linear,
            DimensionStyle {
                joined: true,
                corner_radius: 2.0,
                ..Default::default()
            },
        );
        assert_eq!(moves(&round), 1);
        assert_eq!(curves(&round), 2);
        let corner = Point::new(0.0, 10.0);
        assert!(!round
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) if *p == corner)));
        assert!(round
            .elements()
            .contains(&PathEl::LineTo(Point::new(0.0, 8.0))));
        // A radius larger than the legs is cut back to fit them.
        let huge = lines(
            linear,
            DimensionStyle {
                joined: true,
                corner_radius: 100.0,
                ..Default::default()
            },
        );
        let bb = huge.bounding_box();
        assert!(bb.x0 >= -1e-9 && bb.x1 <= 40.0 + 1e-9 && bb.y1 <= 10.0 + 1e-9);
        let centred = lines(
            linear,
            DimensionStyle {
                joined: true,
                corner_radius: 2.0,
                text_position: TextPosition::Centered,
                ..Default::default()
            },
        );
        assert_eq!(moves(&centred), 2);
        // An angle: one curve from side to side through the arc.
        let angle = Measure::Angular {
            center: Point::ZERO,
            a: Point::new(30.0, 0.0),
            b: Point::new(0.0, 30.0),
            at: Point::new(14.0, 14.0),
        };
        let arc = lines(
            angle,
            DimensionStyle {
                joined: true,
                corner_radius: 3.0,
                ..Default::default()
            },
        );
        assert_eq!(moves(&arc), 1);
        assert!(curves(&arc) >= 3);
        match arc.elements().last() {
            Some(PathEl::LineTo(p)) => assert!(p.distance(Point::ZERO) < 1e-9),
            other => panic!("{other:?}"),
        }
        let r = Point::new(14.0, 14.0).distance(Point::ZERO);
        assert!(arc.bounding_box().x1 <= r + 1e-6, "nothing past the arc");
        let arc_centred = lines(
            angle,
            DimensionStyle {
                joined: true,
                corner_radius: 3.0,
                text_position: TextPosition::Centered,
                ..Default::default()
            },
        );
        assert_eq!(moves(&arc_centred), 2);
        // Styles saved before read with both off; a radius that is not a
        // finite number reads as none.
        let old: DimensionStyle = serde_json::from_str(r#"{"precision":1}"#).expect("old");
        assert_eq!((old.joined, old.corner_radius), (false, 0.0));
        let odd = DimensionStyle {
            corner_radius: f64::NAN,
            ..Default::default()
        };
        assert_eq!(odd.radius(), 0.0);
    }

    /// The bar's join and radius go to the selected dimension in one undo
    /// step and are kept in a saved .tdraw file (#641).
    #[test]
    fn joined_corners_are_kept_in_the_file() {
        let mut app = App::headless();
        let id = forty(&mut app);
        let before = app.doc().find_shape(id).cloned().expect("g");
        app.set_dimension_style(|s| {
            s.joined = true;
            s.corner_radius = 1.5;
        });
        let d = dimension(&app, id);
        assert!(d.style.joined);
        assert_eq!(d.style.corner_radius, 1.5);
        assert!(app.dimension_style.joined, "the next dimension too");
        let path = std::env::temp_dir().join(format!(
            "tracedraw-dimension-corners-{}.tdraw",
            std::process::id()
        ));
        tracedraw_io::save_native(app.doc(), &path).expect("save");
        let doc = tracedraw_io::load_native(&path).expect("load");
        let _ = std::fs::remove_file(&path);
        let g = doc.find_shape(id).expect("g");
        let read = Dimension::of(g).expect("dimension");
        assert!(read.style.joined);
        assert_eq!(read.style.corner_radius, 1.5);
        app.undo();
        assert_eq!(app.doc().find_shape(id), Some(&before));
    }

    /// Fractions: halves to 64ths as the precision rises, reduced.
    #[test]
    fn fractions_read_as_whole_and_parts() {
        assert_eq!(fraction_text(1.5, 2), "1 1/2");
        assert_eq!(fraction_text(0.75, 2), "3/4");
        assert_eq!(fraction_text(2.0, 3), "2");
        assert_eq!(fraction_text(2.03, 3), "2");
        assert_eq!(fraction_text(-1.125, 3), "-1 1/8");
        assert_eq!(fraction_text(0.3, 0), "0");
        assert_eq!(fraction_text(1.0 / 64.0, 6), "1/64");
    }

    /// Options > Tools > Dimension, Style Fractional: a linear label reads
    /// in fractions of the units; an angle stays in decimals (#1436).
    #[test]
    fn a_fractional_style_labels_lengths_in_fractions() {
        let style = DimensionStyle {
            fractional: true,
            precision: 3,
            units: "in".into(),
            ..Default::default()
        };
        let d = Dimension::new(
            Measure::Linear {
                a: Point::ZERO,
                b: Point::new(25.4 * 2.375, 0.0),
                at: Point::new(0.0, 5.0),
            },
            style.clone(),
        );
        assert_eq!(d.value_text(Units::Millimeters), "2 3/8 \"");
        let ang = Dimension::new(
            Measure::Angular {
                center: Point::ZERO,
                a: Point::new(10.0, 0.0),
                b: Point::new(0.0, 10.0),
                at: Point::new(5.0, 5.0),
            },
            DimensionStyle {
                precision: 1,
                ..style
            },
        );
        assert_eq!(ang.value_text(Units::Millimeters), "90.0\u{b0}");
    }

    /// Feet and inches (#4056): engineering with decimal inches,
    /// architectural with fractional ones, whatever the units; inches
    /// rounding up to 12 carry into the feet.
    #[test]
    fn feet_and_inches_label_lengths() {
        assert_eq!(feet_inches_text(27.5, false, 1), "2' 3.5\"");
        assert_eq!(feet_inches_text(27.5, true, 3), "2' 3 1/2\"");
        assert_eq!(feet_inches_text(9.25, true, 2), "9 1/4\"");
        assert_eq!(feet_inches_text(23.999, false, 2), "2' 0.00\"");
        assert_eq!(feet_inches_text(36.0, true, 4), "3' 0\"");
        assert_eq!(feet_inches_text(-14.0, false, 0), "-1' 2\"");
        let mut style = DimensionStyle {
            units: "mm".into(),
            precision: 3,
            ..Default::default()
        };
        style.set_notation(Notation::Architectural);
        assert_eq!(style.notation(), Notation::Architectural);
        let d = Dimension::new(
            Measure::Linear {
                a: Point::ZERO,
                b: Point::new(25.4 * 27.5, 0.0),
                at: Point::new(0.0, 5.0),
            },
            style.clone(),
        );
        assert_eq!(d.value_text(Units::Millimeters), "2' 3 1/2\"");
        style.set_notation(Notation::Engineering);
        style.precision = 1;
        let d = Dimension { style, ..d };
        assert_eq!(d.value_text(Units::Millimeters), "2' 3.5\"");
        for n in Notation::ALL {
            assert!(!n.sample(2).is_empty());
        }
    }

    /// Options > Tools > Angular Dimension: new angular dimensions take
    /// their own decimals, sign, prefix and suffix; the linear ones keep
    /// theirs, and the angular tool's bar changes only the angular ones
    /// (#1436).
    #[test]
    fn angular_dimensions_take_their_own_defaults() {
        let mut app = App::headless();
        app.dimension_style.precision = 3;
        app.settings.angular_dimension = AngularDefaults {
            precision: 0,
            show_units: true,
            prefix: "A=".into(),
            suffix: String::new(),
        };
        app.create_angular_dimension(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Point::new(0.0, 30.0),
            Point::new(10.0, 10.0),
        );
        let ang = app.selection[0];
        assert_eq!(label_of(&app, ang), "A=90\u{b0}");
        app.create_dimension(
            Point::new(0.0, 50.0),
            Point::new(40.0, 50.0),
            Point::new(20.0, 55.0),
        );
        let lin = app.selection[0];
        assert!(
            label_of(&app, lin).starts_with("40.000"),
            "{}",
            label_of(&app, lin)
        );
        app.select(Vec::new());
        app.set_tool(crate::tools::Tool::AngularDimension);
        app.set_dimension_style(|s| s.precision = 2);
        assert_eq!(app.settings.angular_dimension.precision, 2);
        assert_eq!(app.dimension_style.precision, 3, "the linear one stays");
        assert_eq!(app.new_dimension_style().prefix, "A=");
    }
}
