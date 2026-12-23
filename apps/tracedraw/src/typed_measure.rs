//! Measures typed while drawing (#6290, Options > Tools > Type measures
//! while drawing, off at first). With the Rectangle or Ellipse tool, after
//! a click or while the shape is dragged, typing "120;80" (or "120x80",
//! or "120,80" when no other separator is used) and Enter makes the shape
//! that wide and high from where it started. With the Freehand, Bezier,
//! Pen or Polyline tool, once a line has its first node, typing a length
//! (and after a separator an angle in degrees) and Enter adds the next
//! node that far away, toward the pointer when no angle is typed; the
//! line goes on. Values take a unit ("12 cm", "3in") or are in the
//! drawing's units. Backspace takes back a character and Esc drops what
//! was typed.

use crate::app::{App, Drag, Units};
use crate::tools::Tool;
use egui::{Event, Key, Modifiers};
use tracedraw_core::geometry::{Point, Vec2};

/// A length typed with an optional unit, in page millimetres; `units`
/// when none is given. `,` is taken as a decimal point (the value has no
/// other separator).
pub(crate) fn parse_length(text: &str, units: Units) -> Option<f64> {
    let t = text.trim().replace(',', ".");
    let split = t
        .find(|c: char| c.is_ascii_alphabetic() || c == '"' || c == '\'')
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let v: f64 = num.trim().parse().ok()?;
    let unit = match unit.trim() {
        "" => units,
        "\"" => Units::Inches,
        "'" => Units::Feet,
        u => Units::ALL.into_iter().find(|x| x.id() == u)?,
    };
    let mm = v * unit.world_mm();
    mm.is_finite().then_some(mm)
}

/// The angle typed after the length, degrees.
fn parse_angle(text: &str) -> Option<f64> {
    let v: f64 = text.trim().trim_end_matches('°').replace(',', ".").parse().ok()?;
    v.is_finite().then_some(v)
}

/// The two parts of what was typed: before and after `;`, `x`, `*` or a
/// tab, or else before and after the first `,`.
pub(crate) fn split_pair(text: &str) -> (&str, Option<&str>) {
    // An x between values, not the one of "px".
    let x = text.char_indices().find(|(i, c)| {
        matches!(c, 'x' | 'X') && !text[..*i].ends_with(['p', 'P'])
    });
    let cut = text
        .find([';', '*', '\t'])
        .or(x.map(|(i, _)| i))
        .or_else(|| text.find(','));
    match cut {
        Some(i) => {
            let sep = text[i..].chars().next().map_or(1, char::len_utf8);
            (&text[..i], Some(&text[i + sep..]))
        }
        None => (text, None),
    }
}

/// Width and height typed for a shape, page millimetres; a lone value is
/// both (a square or circle).
pub(crate) fn parse_size(text: &str, units: Units) -> Option<(f64, f64)> {
    let (a, b) = split_pair(text);
    let w = parse_length(a, units)?.abs();
    let h = match b {
        Some(b) if !b.trim().is_empty() => parse_length(b, units)?.abs(),
        _ => w,
    };
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// Length and angle typed for a segment; no angle when none was typed.
pub(crate) fn parse_segment(text: &str, units: Units) -> Option<(f64, Option<f64>)> {
    let (a, b) = split_pair(text);
    let len = parse_length(a, units)?;
    let angle = match b {
        Some(b) if !b.trim().is_empty() => Some(parse_angle(b)?),
        _ => None,
    };
    (len.abs() > 0.0).then_some((len, angle))
}

/// What the typing goes to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// A rectangle or ellipse from this corner (or centre).
    Shape(Point),
    /// The next segment of the line being drawn, from its last node.
    Segment(Point),
}

impl App {
    fn measure_target(&self) -> Option<Target> {
        if !self.settings.type_measures {
            return None;
        }
        match self.tool {
            Tool::Rectangle | Tool::Ellipse => match &self.drag {
                Drag::Box { start, .. } => Some(Target::Shape(*start)),
                Drag::None => self.measure_anchor.map(Target::Shape),
                _ => None,
            },
            Tool::Freehand | Tool::Bezier | Tool::Pen | Tool::Polyline => {
                let c = self.curve.as_ref()?;
                if c.dragging_handle || c.bspline {
                    return None;
                }
                c.nodes.last().map(|n| Target::Segment(n.0))
            }
            _ => None,
        }
    }

    /// Whether measures are being typed (the status bar shows them).
    pub fn typing_measure(&self) -> bool {
        !self.typed_measure.is_empty() && self.measure_target().is_some()
    }

    /// Take this frame's typing for a measure, before the keys pick
    /// tools or nudge: digits start it, then letters (units), separators,
    /// Backspace, Enter (applies it) and Esc (drops it) belong to it.
    pub(crate) fn measure_keys(&mut self, ctx: &egui::Context) {
        if self.measure_target().is_none() {
            self.typed_measure.clear();
            return;
        }
        let mut enter = false;
        let mut typed = std::mem::take(&mut self.typed_measure);
        ctx.input_mut(|i| {
            let mut taken = Vec::new();
            for (n, e) in i.events.iter().enumerate() {
                match e {
                    Event::Text(t) => {
                        for ch in t.chars() {
                            let starts = ch.is_ascii_digit() || matches!(ch, '.' | '-');
                            let goes_on = ch.is_ascii_alphanumeric()
                                || matches!(ch, '.' | ',' | ';' | '*' | '-' | ' ' | '"' | '\'' | '°');
                            if (typed.is_empty() && starts) || (!typed.is_empty() && goes_on) {
                                typed.push(ch);
                                taken.push(n);
                            }
                        }
                    }
                    Event::Key {
                        key,
                        pressed,
                        modifiers,
                        ..
                    } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
                        let printable = key.symbol_or_name().chars().count() == 1;
                        if typed.is_empty() {
                            // Only the keys that start a measure.
                            if matches!(
                                key,
                                Key::Num0
                                    | Key::Num1
                                    | Key::Num2
                                    | Key::Num3
                                    | Key::Num4
                                    | Key::Num5
                                    | Key::Num6
                                    | Key::Num7
                                    | Key::Num8
                                    | Key::Num9
                                    | Key::Period
                                    | Key::Minus
                            ) {
                                taken.push(n);
                            }
                            continue;
                        }
                        match key {
                            Key::Enter if *pressed => {
                                enter = true;
                                taken.push(n);
                            }
                            Key::Backspace if *pressed => {
                                typed.pop();
                                taken.push(n);
                            }
                            Key::Escape if *pressed => {
                                typed.clear();
                                taken.push(n);
                            }
                            Key::Tab if *pressed => {
                                typed.push('\t');
                                taken.push(n);
                            }
                            Key::Enter | Key::Backspace | Key::Escape | Key::Tab | Key::Space => {
                                taken.push(n)
                            }
                            _ if printable => taken.push(n),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            for n in taken.into_iter().rev() {
                i.events.remove(n);
            }
        });
        if enter {
            self.apply_measure(&typed);
            typed.clear();
        }
        self.typed_measure = typed;
        let _ = Modifiers::NONE;
    }

    /// Enter: the shape or the segment as typed. Nothing happens when the
    /// typing is not a measure.
    pub(crate) fn apply_measure(&mut self, typed: &str) {
        let Some(target) = self.measure_target() else {
            return;
        };
        let units = self.units;
        // Toward the pointer, else right and down the page.
        let pointer = self.pointer_page;
        match target {
            Target::Shape(at) => {
                let Some((w, h)) = parse_size(typed, units) else {
                    return;
                };
                let toward = match &self.drag {
                    Drag::Box { current, .. } => Some(*current),
                    _ => pointer,
                };
                let d = toward.map_or(Vec2::new(1.0, -1.0), |p| p - at);
                let sx = if d.x < 0.0 { -1.0 } else { 1.0 };
                let sy = if d.y > 0.0 { 1.0 } else { -1.0 };
                let far = at + Vec2::new(sx * w, sy * h);
                if let Drag::Box { current, .. } = &mut self.drag {
                    *current = far;
                    self.end_drag();
                } else {
                    self.select(Vec::new());
                    self.create_box_shape(at, far);
                    self.measure_anchor = None;
                }
            }
            Target::Segment(from) => {
                let Some((len, angle)) = parse_segment(typed, units) else {
                    return;
                };
                let dir = match angle {
                    Some(a) => Vec2::new(a.to_radians().cos(), a.to_radians().sin()),
                    None => {
                        let d = pointer.map_or(Vec2::new(1.0, 0.0), |p| p - from);
                        let l = d.hypot();
                        if l > 1e-9 {
                            d / l
                        } else {
                            Vec2::new(1.0, 0.0)
                        }
                    }
                };
                let to = from + dir * len;
                let ends = self.tool == Tool::Freehand && self.settings.curves.freehand_click_ends;
                if let Some(c) = self.curve.as_mut() {
                    c.nodes.push((to, None));
                    if ends && c.nodes.len() >= 2 {
                        self.finish_curve();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_are_read_with_units_and_separators() {
        let mm = Units::Millimeters;
        assert_eq!(parse_length("12", mm), Some(12.0));
        assert_eq!(parse_length("1,5", mm), Some(1.5));
        assert_eq!(parse_length("2 cm", mm), Some(20.0));
        assert_eq!(parse_length("1in", mm), Some(25.4));
        assert_eq!(parse_length("1\"", mm), Some(25.4));
        assert_eq!(parse_length("3", Units::Centimeters), Some(30.0));
        assert_eq!(parse_length("abc", mm), None);
        assert_eq!(parse_length("2 zz", mm), None);
        assert_eq!(parse_size("120,80", mm), Some((120.0, 80.0)));
        assert_eq!(parse_size("12,5;8", mm), Some((12.5, 8.0)));
        assert_eq!(parse_size("10x20", mm), Some((10.0, 20.0)));
        assert_eq!(parse_size("15", mm), Some((15.0, 15.0)));
        let px = parse_size("10px;20px", mm).expect("pixels");
        assert!((px.1 / px.0 - 2.0).abs() < 1e-9, "{px:?}");
        assert_eq!(parse_size("0;5", mm), None);
        assert_eq!(parse_segment("50", mm), Some((50.0, None)));
        assert_eq!(parse_segment("50\t30", mm), Some((50.0, Some(30.0))));
        assert_eq!(parse_segment("5cm;90", mm), Some((50.0, Some(90.0))));
    }
}
