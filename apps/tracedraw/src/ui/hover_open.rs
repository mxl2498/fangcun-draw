//! Options > Display > Open lists on hover: resting the pointer on a
//! button that has a list (a toolbox flyout, a drop-down list, a menu
//! button) opens the list with no click. A list opened this way closes
//! again when the pointer leaves the button and the list.

use egui::{Context, Id, Response};

/// Seconds the pointer rests on a button before its list opens, so the
/// lists of the buttons it only passes over stay shut.
pub const REST: f64 = 0.35;

fn flag_id() -> Id {
    Id::new("hover_opens_lists")
}

fn opened_id() -> Id {
    Id::new("hover_opened_list")
}

/// Sets the option for this frame (from the settings, once a frame).
pub fn set_enabled(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(flag_id(), on));
}

/// Whether the option is on.
pub fn enabled(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(flag_id()).unwrap_or(false))
}

/// Whether the pointer has rested [`REST`] seconds on `resp`, with the
/// option on and no button held.
pub fn rested(resp: &Response) -> bool {
    let ctx = &resp.ctx;
    let id = resp.id.with("hover_rest");
    if !enabled(ctx) || !resp.hovered() || !resp.enabled() || ctx.input(|i| i.pointer.any_down())
    {
        ctx.data_mut(|d| d.remove::<f64>(id));
        return false;
    }
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if now - since >= REST {
        true
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
        false
    }
}

/// Called after drawing a button whose list is the egui popup `popup_id`:
/// a rest on the button opens the list (when no other list is open, or
/// the one open was opened by hovering too); a list opened so closes when
/// the pointer leaves the button and the list, and stays open when the
/// button is clicked out of habit.
pub fn popup(resp: &Response, popup_id: Id) {
    let ctx = &resp.ctx;
    if !enabled(ctx) {
        return;
    }
    let ours = ctx.data(|d| d.get_temp::<Id>(opened_id()));
    let open = egui::Popup::is_id_open(ctx, popup_id);
    if open {
        if ours != Some(popup_id) {
            return;
        }
        let list = ctx.memory(|m| m.area_rect(popup_id));
        let zone = list
            .map_or(resp.rect, |l| l.union(resp.rect))
            .expand(16.0);
        let away = ctx
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|p| !zone.contains(p));
        if away {
            egui::Popup::close_id(ctx, popup_id);
            ctx.data_mut(|d| d.remove::<Id>(opened_id()));
        }
        return;
    }
    // Opened by hovering and closed by a click on the button: open again.
    if ours == Some(popup_id) && resp.clicked() {
        egui::Popup::open_id(ctx, popup_id);
        return;
    }
    let other_open = egui::Popup::is_any_open(ctx)
        && !ours.is_some_and(|o| egui::Popup::is_id_open(ctx, o));
    if !other_open && rested(resp) {
        egui::Popup::open_id(ctx, popup_id);
        ctx.data_mut(|d| d.insert_temp(opened_id(), popup_id));
        ctx.request_repaint();
    }
}

/// [`popup`] for an egui combo box or menu button: its list is the popup
/// egui names after the button.
pub fn button_list(resp: &Response) {
    popup(resp, egui::Popup::default_response_id(resp));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the option on, a rest on a button opens its list, and moving
    /// away closes it; off, nothing opens.
    #[test]
    fn a_rest_on_a_button_opens_its_list_and_leaving_closes_it() {
        let ctx = Context::default();
        let popup_id = Id::new("test_list");
        let mut frame = |pos: egui::Pos2, dt: f64, on: bool| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            ));
            input.time = Some(ctx.input(|i| i.time) + dt);
            input.events.push(egui::Event::PointerMoved(pos));
            let mut out = ctx.run_ui(input, |ui| {
                set_enabled(ui.ctx(), on);
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let resp = ui.button("list");
                    popup(&resp, popup_id);
                });
            });
            out.textures_delta.clear();
            egui::Popup::is_id_open(&ctx, popup_id)
        };
        let on_button = egui::pos2(20.0, 15.0);
        let far = egui::pos2(380.0, 280.0);
        assert!(!frame(on_button, 0.0, false));
        assert!(!frame(on_button, 1.0, false), "off: no list");
        assert!(!frame(on_button, 0.1, true));
        let mut opened = false;
        for _ in 0..5 {
            opened |= frame(on_button, 0.2, true);
        }
        assert!(opened, "the rest opens the list");
        assert!(!frame(far, 0.1, true), "leaving closes it");
    }
}
