//! Text > Number in Sequence (D#4344): the selected texts (also inside
//! selected groups) are numbered in a run, as they lie on the page:
//! along the rows, top row first and left to right, or down the
//! columns. In each text the last run of digits becomes its number, so
//! "Nº 001" keeps its "Nº "; a text without digits gets the number at
//! its end. One undo step; the texts stay editable. See
//! docs/behavior/text.md, Number in sequence.

use crate::app::App;
use crate::i18n::tr;
use crate::ui::tips::RichTip;
use tracedraw_core::document::{ShapeKind, TextSpan};
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Command, ShapeId};

/// The dialog's settings, kept for the next time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberTexts {
    pub start: i64,
    pub step: i64,
    /// Numbers with fewer digits get zeros in front.
    pub digits: u32,
    /// Down the columns, left column first, instead of along the rows.
    pub by_columns: bool,
}

impl Default for NumberTexts {
    fn default() -> Self {
        NumberTexts {
            start: 1,
            step: 1,
            digits: 0,
            by_columns: false,
        }
    }
}

impl NumberTexts {
    /// The `i`th number of the run, padded.
    pub fn number(&self, i: usize) -> String {
        let v = self
            .start
            .saturating_add(self.step.saturating_mul(i64::try_from(i).unwrap_or(i64::MAX)));
        let width = self.digits.min(30) as usize;
        if v < 0 {
            format!("-{:0width$}", v.unsigned_abs())
        } else {
            format!("{v:0width$}")
        }
    }
}

/// `spans` with their last run of ASCII digits replaced by `number` (in
/// the style of the run's first digit), or `number` added at the end of
/// the last span when they have no digits.
pub fn with_number(spans: &[TextSpan], number: &str) -> Vec<TextSpan> {
    let chars: Vec<(usize, char)> = spans
        .iter()
        .enumerate()
        .flat_map(|(i, s)| s.text.chars().map(move |c| (i, c)))
        .collect();
    let mut out: Vec<TextSpan> = spans.to_vec();
    let Some(end) = chars.iter().rposition(|(_, c)| c.is_ascii_digit()) else {
        if let Some(last) = out.last_mut() {
            last.text.push_str(number);
        }
        return out;
    };
    let mut start = end;
    while start > 0 && chars[start - 1].1.is_ascii_digit() {
        start -= 1;
    }
    for s in &mut out {
        s.text.clear();
    }
    for (k, (i, c)) in chars.iter().enumerate() {
        if k == start {
            out[*i].text.push_str(number);
        } else if !(start..=end).contains(&k) {
            out[*i].text.push(*c);
        }
    }
    // Spans the digits emptied go, as long as one is left.
    let keep: Vec<TextSpan> = out.iter().filter(|s| !s.text.is_empty()).cloned().collect();
    if keep.is_empty() {
        out.truncate(1);
        out
    } else {
        keep
    }
}

/// The objects in reading order: in rows from the top, each row left to
/// right (or in columns from the left, each top to bottom). Two objects
/// share a row when the second's middle is above the first one's bottom
/// (y grows upwards).
pub fn reading_order(items: &[(ShapeId, Rect)], by_columns: bool) -> Vec<ShapeId> {
    // Columns are rows of the drawing turned a quarter: x for -y.
    let key = |r: &Rect| {
        if by_columns {
            (r.x0, r.x1, -r.center().y)
        } else {
            (-r.y1, -r.y0, r.center().x)
        }
    };
    let mut sorted: Vec<(ShapeId, (f64, f64, f64))> =
        items.iter().map(|(id, r)| (*id, key(r))).collect();
    sorted.sort_by(|a, b| (a.1 .0 + a.1 .1).total_cmp(&(b.1 .0 + b.1 .1)));
    let mut out = Vec::with_capacity(sorted.len());
    let mut row: Vec<(ShapeId, (f64, f64, f64))> = Vec::new();
    let mut row_end = f64::NEG_INFINITY;
    for it in sorted {
        let mid = (it.1 .0 + it.1 .1) / 2.0;
        if !row.is_empty() && mid > row_end {
            row.sort_by(|a, b| a.1 .2.total_cmp(&b.1 .2));
            out.extend(row.drain(..).map(|(id, _)| id));
        }
        if row.is_empty() {
            row_end = it.1 .1;
        }
        row.push(it);
    }
    row.sort_by(|a, b| a.1 .2.total_cmp(&b.1 .2));
    out.extend(row.into_iter().map(|(id, _)| id));
    out
}

impl App {
    /// The selected texts, also those inside selected groups, with their
    /// boxes on the page.
    fn texts_to_number(&self) -> Vec<(ShapeId, Rect)> {
        fn walk(s: &tracedraw_core::Shape, out: &mut Vec<ShapeId>) {
            match &s.kind {
                ShapeKind::Text { .. } => out.push(s.id),
                ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
                _ => {}
            }
        }
        let mut ids = Vec::new();
        for s in self.selected_shapes() {
            walk(&s, &mut ids);
        }
        ids.into_iter()
            .filter_map(|id| self.doc().shape_on_page(id).map(|s| (id, s.bounds())))
            .collect()
    }

    pub fn open_number_texts(&mut self) {
        if self.texts_to_number().is_empty() {
            self.status = tr("status.number_texts_none");
            return;
        }
        self.dialog = crate::ui::dialogs::Dialog::NumberTexts(self.last_number_texts);
    }

    /// Number the selected texts as `st` says; one undo step. Returns how
    /// many texts were numbered.
    pub fn number_texts(&mut self, st: &NumberTexts) -> usize {
        self.last_number_texts = *st;
        let order = reading_order(&self.texts_to_number(), st.by_columns);
        let mut cmds = Vec::new();
        for (i, id) in order.iter().enumerate() {
            let Some(ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path,
            }) = self.doc().find_shape(*id).map(|s| s.kind.clone())
            else {
                continue;
            };
            let spans = with_number(&spans, &st.number(i));
            cmds.push(Command::SetShapeKind {
                shape: *id,
                kind: ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path,
                },
            });
        }
        if cmds.is_empty() {
            self.status = tr("status.number_texts_none");
            return 0;
        }
        let n = cmds.len();
        if let Err(e) = self.engine.run_batch("Number in Sequence", &cmds) {
            self.status = e.to_string();
            return 0;
        }
        n
    }
}

/// The dialog: start, step, digits and the order.
pub fn dialog(app: &mut App, ctx: &egui::Context, st: &mut NumberTexts, close: &mut bool) {
    crate::ui::dialogs::window(ctx, tr("dialog.number_texts")).show(ctx, |ui| {
        ui.set_width(320.0);
        ui.label(tr("dialog.number_texts_desc"));
        ui.add_space(4.0);
        let whole = |ui: &mut egui::Ui, v: &mut f64, lo: f64, hi: f64, key: &str| {
            ui.add(
                crate::ui::field::NumField::new(v)
                    .range(lo..=hi)
                    .speed(0.2)
                    .fixed_decimals(0),
            )
            .rich_tip(crate::ui::tips::keyed(key));
        };
        egui::Grid::new("number_texts").num_columns(2).show(ui, |ui| {
            for (key, v) in [("serials.start", &mut st.start), ("serials.step", &mut st.step)] {
                ui.label(tr(key));
                let mut x = *v as f64;
                whole(ui, &mut x, -1e12, 1e12, key);
                *v = x.round() as i64;
                ui.end_row();
            }
            ui.label(tr("serials.digits"));
            let mut x = f64::from(st.digits);
            whole(ui, &mut x, 0.0, 30.0, "serials.digits");
            st.digits = x.round().clamp(0.0, 30.0) as u32;
            ui.end_row();
            ui.label(tr("serials.order"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.by_columns, false, tr("serials.order_rows"))
                    .rich_tip(crate::ui::tips::keyed("serials.order_rows"));
                ui.radio_value(&mut st.by_columns, true, tr("serials.order_columns"))
                    .rich_tip(crate::ui::tips::keyed("serials.order_columns"));
            });
            ui.end_row();
        });
        let n = app.texts_to_number().len();
        let mut shown: Vec<String> = (0..n.min(4)).map(|i| st.number(i)).collect();
        if n > 4 {
            shown.push("…".into());
        }
        ui.add_space(4.0);
        ui.weak(crate::i18n::trf(
            "serials.preview",
            &[("n", &n.to_string()), ("list", &shown.join(", "))],
        ));
        ui.add_space(6.0);
        if crate::ui::dialogs::ok_cancel(ui, close) {
            let st = *st;
            app.number_texts(&st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Point;

    fn span(t: &str) -> TextSpan {
        TextSpan::new(t, "Arial", 12.0)
    }

    fn joined(spans: &[TextSpan]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn the_last_digits_become_the_number() {
        assert_eq!(joined(&with_number(&[span("Nº 001")], "042")), "Nº 042");
        assert_eq!(joined(&with_number(&[span("Ticket 12 of 300")], "7")), "Ticket 12 of 7");
        assert_eq!(joined(&with_number(&[span("Ticket ")], "7")), "Ticket 7");
        // Digits across two styles: the number takes the first one's.
        let mut bold = span("23");
        bold.bold = true;
        let out = with_number(&[span("A-1"), bold, span(" end")], "5");
        assert_eq!(joined(&out), "A-5 end");
        assert!(!out[0].bold);
    }

    #[test]
    fn numbers_are_padded_and_stepped() {
        let st = NumberTexts {
            start: 8,
            step: 2,
            digits: 3,
            by_columns: false,
        };
        assert_eq!((st.number(0), st.number(2)), ("008".into(), "012".into()));
        let down = NumberTexts {
            start: 1,
            step: -1,
            digits: 2,
            by_columns: false,
        };
        assert_eq!(down.number(3), "-02");
    }

    #[test]
    fn reading_order_goes_by_rows_or_columns() {
        let r = |x: f64, y: f64| Rect::new(x, y, x + 10.0, y + 5.0);
        // Two rows of two, the right ones a little lower (y up).
        let items = [
            (ShapeId(1), r(20.0, 49.0)),
            (ShapeId(2), r(0.0, 0.0)),
            (ShapeId(3), r(0.0, 50.0)),
            (ShapeId(4), r(20.0, -1.0)),
        ];
        let ids = |v: Vec<ShapeId>| v.iter().map(|i| i.0).collect::<Vec<_>>();
        assert_eq!(ids(reading_order(&items, false)), vec![3, 1, 2, 4]);
        assert_eq!(ids(reading_order(&items, true)), vec![3, 2, 1, 4]);
    }

    /// D#4344: four texts laid in a grid are numbered along the rows, in
    /// one undo step, their own words kept.
    #[test]
    fn selected_texts_are_numbered_in_one_step() {
        let mut app = App::headless();
        let mut ids = Vec::new();
        for (x, y) in [(60.0, 100.0), (10.0, 100.0), (10.0, 50.0), (60.0, 50.0)] {
            app.start_text(Point::new(x, y), None);
            app.text_insert("Nº 000");
            app.finish_text();
            ids.push(app.selection[0]);
        }
        app.select(ids.clone());
        let st = NumberTexts {
            digits: 3,
            ..Default::default()
        };
        assert_eq!(app.number_texts(&st), 4);
        let text = |app: &App, id: ShapeId| match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { spans, .. } => joined(spans),
            _ => String::new(),
        };
        assert_eq!(
            ids.iter().map(|i| text(&app, *i)).collect::<Vec<_>>(),
            vec!["Nº 002", "Nº 001", "Nº 003", "Nº 004"]
        );
        assert_eq!(app.engine.undo_label(), Some("Number in Sequence"));
        app.undo();
        assert_eq!(text(&app, ids[0]), "Nº 000");
    }
}
