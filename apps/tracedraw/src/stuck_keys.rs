//! Shift, Ctrl and Alt left held down by an on-screen keyboard (#6742).
//!
//! Some on-screen keyboards send Shift down for a capital letter and
//! never let it go. Once typing ended (no text field takes the keyboard
//! any more) that Shift went on changing what a click, a move or a scale
//! did until the program was started again. On Android, the keys held
//! when typing ends are let go.

/// What [`step`] keeps from frame to frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StuckKeys {
    /// A text field took the keyboard last frame.
    typing: bool,
    /// The keys held when typing ended were let go: the clicks' own
    /// record of the keys held is cleared too, until the keyboard reports
    /// its keys again.
    dropping: bool,
}

/// One frame of input: `typing` is whether a text field takes the
/// keyboard now, `held` the keys held as last reported. When typing ends
/// with keys held, they are let go (a change of the keys held to none
/// joins the frame's input), and the clicks that follow carry no keys,
/// until the keyboard reports a change of its keys.
pub fn step(state: &mut StuckKeys, raw: &mut egui::RawInput, typing: bool, held: egui::Modifiers) {
    let reported = raw
        .events
        .iter()
        .any(|e| matches!(e, egui::Event::ModifiersChanged(_)));
    if reported {
        state.dropping = false;
    } else if state.typing && !typing && held.any() {
        raw.events
            .insert(0, egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        state.dropping = true;
    }
    state.typing = typing;
    if state.dropping {
        for e in &mut raw.events {
            if let egui::Event::PointerButton { modifiers, .. } = e {
                *modifiers = egui::Modifiers::NONE;
            }
        }
    }
}

/// [`step`] for the frame about to run, on Android, with what it keeps
/// in `ctx`.
pub fn filter_raw_input(ctx: &egui::Context, raw: &mut egui::RawInput) {
    if !cfg!(target_os = "android") {
        return;
    }
    let id = egui::Id::new("stuck_keys");
    let mut state: StuckKeys = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let held = ctx.input(|i| i.modifiers);
    step(&mut state, raw, ctx.egui_wants_keyboard_input(), held);
    ctx.data_mut(|d| d.insert_temp(id, state));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            events,
            ..Default::default()
        }
    }

    fn click() -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::SHIFT,
        }
    }

    /// The keys held as a context sees them after `raw`'s frames.
    fn held_after(ctx: &egui::Context, raw: egui::RawInput) -> egui::Modifiers {
        let mut held = egui::Modifiers::NONE;
        let mut out = ctx.run_ui(raw, |ui| held = ui.input(|i| i.modifiers));
        out.textures_delta.clear();
        held
    }

    /// #6742: Shift left held by the on-screen keyboard after a capital
    /// letter in the Save As name is let go once the name is typed, and
    /// the clicks after it carry no Shift; a keyboard reporting its keys
    /// again counts as usual.
    #[test]
    fn shift_left_down_by_typing_is_let_go_when_typing_ends() {
        let ctx = egui::Context::default();
        let mut st = StuckKeys::default();
        // Typing the name, Shift reported down for a capital letter.
        let mut raw = frame(vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT)]);
        step(&mut st, &mut raw, true, egui::Modifiers::NONE);
        let held = held_after(&ctx, raw);
        assert!(held.shift);
        // Still typing: nothing changes.
        let mut raw = frame(Vec::new());
        step(&mut st, &mut raw, true, held);
        assert!(held_after(&ctx, raw).shift);
        // The field closed with Shift never let go: let go now.
        let mut raw = frame(vec![click()]);
        step(&mut st, &mut raw, false, held);
        let egui::Event::PointerButton { modifiers, .. } = raw.events[1] else {
            unreachable!()
        };
        assert!(!modifiers.shift);
        let held = held_after(&ctx, raw);
        assert!(!held.shift);
        // Clicks later carry none either.
        let mut raw = frame(vec![click()]);
        step(&mut st, &mut raw, false, held);
        let egui::Event::PointerButton { modifiers, .. } = raw.events[0] else {
            unreachable!()
        };
        assert!(!modifiers.shift);
        // A keyboard reporting Shift again: it counts.
        let mut raw = frame(vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT), click()]);
        step(&mut st, &mut raw, false, held);
        let egui::Event::PointerButton { modifiers, .. } = raw.events[1] else {
            unreachable!()
        };
        assert!(modifiers.shift);
        assert!(held_after(&ctx, raw).shift);
    }
}
