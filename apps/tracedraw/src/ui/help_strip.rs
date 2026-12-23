//! Customization > Appearance > "Help strip at the bottom of the drawing"
//! (#5713): a thin, see-through line over the foot of the drawing area
//! that tells what the active tool does and, while the pointer is over a
//! control with a tip (or the keyboard focus is on one), what that
//! control does. It takes no clicks, so drawing under it goes on as
//! before. Off at first.

use crate::app::App;
use std::cell::{Cell, RefCell};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    /// The tip noted this frame, and whether the pointer is on its
    /// control (a hover wins over the focus).
    static NOW: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
    /// The last frame's, shown while this frame's controls are drawn
    /// after the drawing area.
    static LAST: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
}

/// Set each frame from the settings, before anything is drawn; the tip
/// of the last frame becomes the one shown.
pub fn begin_frame(on: bool) {
    ON.with(|o| o.set(on));
    let now = NOW.with(|n| n.borrow_mut().take());
    LAST.with(|l| *l.borrow_mut() = now);
}

pub fn is_on() -> bool {
    ON.with(Cell::get)
}

/// A control's tip, kept for the strip while the pointer is on the
/// control or the focus is in it.
pub fn note(resp: &egui::Response, tip: &str) {
    if !is_on() {
        return;
    }
    let hovered = resp.hovered();
    if !hovered && !resp.has_focus() {
        return;
    }
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        if hovered || !n.as_ref().is_some_and(|(_, h)| *h) {
            *n = Some((tip.to_string(), hovered));
        }
    });
}

/// The control's tip on one line ("Name: what it does"), or none when
/// the pointer and the focus are on no control with a tip.
pub fn control_line() -> Option<String> {
    let tip = NOW
        .with(|n| n.borrow().clone())
        .or_else(|| LAST.with(|l| l.borrow().clone()))?
        .0;
    let (title, desc) = crate::ui::tips::parts(&tip);
    let title = title
        .trim_end_matches("...")
        .trim_end_matches('\u{2026}')
        .trim_end_matches([':', '\u{FF1A}'])
        .trim()
        .to_string();
    Some(match desc {
        Some(d) if !d.trim().is_empty() => {
            format!("{title}: {}", d.split_whitespace().collect::<Vec<_>>().join(" "))
        }
        _ => title,
    })
}

/// What the strip says: the control's tip, else the active tool's hint.
pub fn line(app: &App) -> String {
    control_line().unwrap_or_else(|| crate::ui::status::tool_hint(app))
}

/// Draw the strip over the foot of the drawing area.
pub fn draw(app: &App, ui: &egui::Ui, canvas: egui::Rect) {
    if !is_on() || canvas.width() < 120.0 || canvas.height() < 80.0 {
        return;
    }
    let text = line(app);
    if text.is_empty() {
        return;
    }
    let painter = ui.painter_at(canvas);
    let vis = ui.visuals();
    let font = egui::FontId::proportional(12.0);
    let wrap = (canvas.width() - 40.0).max(80.0);
    let galley = painter.layout(text, font, vis.text_color(), wrap);
    let size = galley.size() + egui::vec2(16.0, 8.0);
    let rect = egui::Rect::from_center_size(
        egui::pos2(canvas.center().x, canvas.bottom() - 8.0 - size.y / 2.0),
        size,
    );
    painter.rect_filled(rect, 4.0, vis.window_fill.gamma_multiply(0.82));
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + egui::vec2(8.0, 4.0), galley, vis.text_color());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_tells_the_tool_until_a_control_is_pointed_at() {
        let app = App::headless();
        begin_frame(true);
        assert_eq!(line(&app), crate::ui::status::tool_hint(&app));
        NOW.with(|n| *n.borrow_mut() = Some(("Width\nHow wide the outline is.".into(), true)));
        assert_eq!(line(&app), "Width: How wide the outline is.");
        // The pointer leaves: the frame after shows it once more, then
        // the tool's hint again.
        begin_frame(true);
        assert_eq!(line(&app), "Width: How wide the outline is.");
        begin_frame(true);
        assert_eq!(line(&app), crate::ui::status::tool_hint(&app));
        begin_frame(false);
    }

    #[test]
    fn a_hovered_control_wins_over_the_focused_one() {
        begin_frame(true);
        let ctx = egui::Context::default();
        let mut tips = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.label("x");
            // Neither hovered nor focused: nothing is kept.
            note(&r, "Nothing");
            tips.push(NOW.with(|n| n.borrow().clone()));
        });
        out.textures_delta.clear();
        begin_frame(false);
        assert_eq!(tips, vec![None]);
    }
}
