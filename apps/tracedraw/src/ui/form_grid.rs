//! A twelve-column grid for laying out panel options (#4540): a row is
//! split into columns that each span part of twelve, with a fixed gutter
//! between them, so labels, fields and buttons of every row of a panel
//! start at the same places. A row whose columns add up to more than
//! twelve goes on to a new line; in a panel narrower than
//! [`STACK_BELOW`] each column takes a line of its own, so nothing is
//! cut. See `docs/behavior/form-grid.md`.
//!
//! ```ignore
//! form_grid::row(ui, |r| {
//!     r.label(4, "docker.area");
//!     r.col(8, |ui| ui.label("12.5 mm²"));
//! });
//! ```

use crate::i18n::tr;
use crate::theme::Tokens;
use egui::{Align, Layout, Rect, Ui, UiBuilder};

/// The columns a row is split into.
pub const COLUMNS: u8 = 12;
/// The room between two columns, points.
pub const GUTTER: f32 = 6.0;
/// A row narrower than this stacks its columns, one per line.
pub const STACK_BELOW: f32 = 180.0;

/// A row being laid out: where its columns go.
pub struct Row<'a> {
    ui: &'a mut Ui,
    left: f32,
    width: f32,
    /// The columns of the current line already taken.
    used: u8,
    /// The top of the current line, and the lowest bottom so far.
    top: f32,
    bottom: f32,
    stacked: bool,
    /// The places of the columns laid out, for the tests.
    pub placed: Vec<Rect>,
}

impl Row<'_> {
    /// The left edge and width of a column starting after `used` columns
    /// and spanning `span`.
    fn place(&self, used: u8, span: u8) -> (f32, f32) {
        if self.stacked {
            return (self.left, self.width);
        }
        let unit = (self.width + GUTTER) / f32::from(COLUMNS);
        let x = self.left + unit * f32::from(used);
        (x, (unit * f32::from(span) - GUTTER).max(1.0))
    }

    /// A column spanning `span` of twelve, with `add` drawing its content
    /// from its left edge, centred on the line.
    pub fn col<R>(&mut self, span: u8, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.col_with(span, Layout::left_to_right(Align::Center), add)
    }

    /// [`Row::col`] with the content laid out by `layout` (right-aligned
    /// for a label, top-down for a stack of fields).
    pub fn col_with<R>(&mut self, span: u8, layout: Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
        let span = span.clamp(1, COLUMNS);
        if self.stacked || self.used + span > COLUMNS {
            // A new line under the lowest column so far.
            if self.used > 0 {
                self.top = self.bottom + self.ui.spacing().item_spacing.y;
            }
            self.used = 0;
        }
        let (x, w) = self.place(self.used, span);
        let h = self.ui.spacing().interact_size.y;
        let rect = Rect::from_min_size(egui::pos2(x, self.top), egui::vec2(w, h));
        let mut child = self
            .ui
            .new_child(UiBuilder::new().max_rect(rect).layout(layout));
        let out = add(&mut child);
        let used = child.min_rect();
        let bottom = used.bottom().max(rect.bottom());
        self.bottom = self.bottom.max(bottom);
        self.placed.push(Rect::from_min_max(
            rect.min,
            egui::pos2(rect.right(), bottom),
        ));
        self.used += span;
        out
    }

    /// An empty column spanning `span`: what follows starts after it.
    pub fn skip(&mut self, span: u8) {
        self.col(span, |_| ());
    }

    /// A label column: the text of `key` (without its colon) in the
    /// dimmer text colour, right-aligned against the field after it.
    pub fn label(&mut self, span: u8, key: &str) {
        let text = tr(key);
        let text = text.trim_end_matches([':', '\u{ff1a}']).to_owned();
        self.label_text(span, &text);
    }

    /// [`Row::label`] with a ready text.
    pub fn label_text(&mut self, span: u8, text: &str) {
        let stacked = self.stacked;
        let layout = if stacked {
            Layout::left_to_right(Align::Center)
        } else {
            Layout::right_to_left(Align::Center)
        };
        self.col_with(span, layout, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(text).color(Tokens::text_dim())).truncate(),
            );
        });
    }
}

/// Lay out one row of the grid across the room left in `ui`.
pub fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Row) -> R) -> R {
    row_placed(ui, add).0
}

/// [`row`], with the places its columns took.
pub fn row_placed<R>(ui: &mut Ui, add: impl FnOnce(&mut Row) -> R) -> (R, Vec<Rect>) {
    let left = ui.cursor().left();
    let width = ui.available_width().max(1.0);
    let top = ui.cursor().top();
    let mut r = Row {
        left,
        width,
        used: 0,
        top,
        bottom: top,
        stacked: width < STACK_BELOW,
        placed: Vec::new(),
        ui,
    };
    let out = add(&mut r);
    let (bottom, placed) = (r.bottom, std::mem::take(&mut r.placed));
    ui.allocate_rect(
        Rect::from_min_max(egui::pos2(left, top), egui::pos2(left + width, bottom)),
        egui::Sense::hover(),
    );
    (out, placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lay(width: f32, spans: &[u8]) -> Vec<Rect> {
        let ctx = crate::theme::ui_context();
        let mut placed = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            ui.allocate_ui(egui::vec2(width, 400.0), |ui| {
                ui.set_max_width(width);
                placed = row_placed(ui, |r| {
                    for &s in spans {
                        r.col(s, |ui| ui.label("x"));
                    }
                })
                .1;
            });
        });
        out.textures_delta.clear();
        placed
    }

    /// Columns split twelve parts of the row with a gutter between them:
    /// a 4 and an 8 start at a third of the row, a 6 and a 6 at half.
    #[test]
    fn columns_take_their_part_of_twelve() {
        let p = lay(306.0, &[4, 8]);
        assert_eq!(p.len(), 2);
        let left = p[0].left();
        let unit = (306.0 + GUTTER) / 12.0;
        assert!((p[1].left() - (left + unit * 4.0)).abs() < 0.01, "{p:?}");
        assert!((p[0].width() - (unit * 4.0 - GUTTER)).abs() < 0.01);
        assert!((p[1].right() - (left + 306.0)).abs() < 0.01, "{p:?}");
        assert_eq!(p[0].top(), p[1].top(), "one line");
        let q = lay(306.0, &[6, 6]);
        assert!((q[1].left() - (q[0].left() + unit * 6.0)).abs() < 0.01);
    }

    /// More than twelve goes on to a new line; a narrow panel stacks
    /// every column, full width.
    #[test]
    fn rows_wrap_past_twelve_and_stack_when_narrow() {
        let p = lay(300.0, &[8, 8]);
        assert!(p[1].top() > p[0].top(), "{p:?}");
        assert_eq!(p[1].left(), p[0].left());
        let n = lay(150.0, &[4, 8]);
        assert!(n[1].top() > n[0].top(), "{n:?}");
        assert!((n[0].width() - 150.0).abs() < 0.01 && (n[1].width() - 150.0).abs() < 0.01);
    }
}
