//! Frame-level input handling for the assistant instruction field.

use egui::{Event, ImeEvent, Key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Submit,
    InsertNewline,
    DismissPopup,
    CancelRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameResult {
    pub action: Option<Action>,
    pub canvas_shortcuts_enabled: bool,
}

#[derive(Debug, Default)]
pub struct FrameInput {
    composing: bool,
}

impl FrameInput {
    pub fn handle(
        &mut self,
        events: &[Event],
        field_focused: bool,
        popup_open: bool,
        request_running: bool,
    ) -> FrameResult {
        if !field_focused {
            self.composing = false;
            return FrameResult {
                action: None,
                canvas_shortcuts_enabled: true,
            };
        }

        let mut ime_event_this_frame = false;
        for event in events {
            match event {
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    self.composing = !text.is_empty();
                    ime_event_this_frame = true;
                }
                // Legacy backends may disable the IME without an empty preedit.
                #[allow(deprecated)]
                Event::Ime(ImeEvent::Commit(_) | ImeEvent::Disabled) => {
                    self.composing = false;
                    ime_event_this_frame = true;
                }
                _ => {}
            }
        }

        let action = if self.composing || ime_event_this_frame {
            None
        } else {
            events.iter().find_map(|event| match event {
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    repeat: false,
                    ..
                } if popup_open => Some(Action::DismissPopup),
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    repeat: false,
                    ..
                } if request_running => Some(Action::CancelRequest),
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if modifiers.shift => Some(Action::InsertNewline),
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(Action::Submit),
                _ => None,
            })
        };

        FrameResult {
            action,
            canvas_shortcuts_enabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{ImeEvent, Modifiers};

    fn key(key: Key, pressed: bool, repeat: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    }

    fn commit(text: &str) -> Event {
        Event::Ime(ImeEvent::Commit(text.into()))
    }

    #[test]
    fn ime_composition_or_confirmation_enter_does_not_submit() {
        let mut input = FrameInput::default();
        let enter = key(Key::Enter, true, false, Modifiers::NONE);

        let composing = input.handle(&[preedit("ni"), enter.clone()], true, false, false);
        assert_eq!(composing.action, None);

        let confirmed = input.handle(&[commit("你"), enter], true, false, false);
        assert_eq!(confirmed.action, None);
        assert!(!confirmed.canvas_shortcuts_enabled);
    }

    #[test]
    fn enter_submits_once_and_ignores_release_and_repeat() {
        let mut input = FrameInput::default();
        let events = [
            key(Key::Enter, true, false, Modifiers::NONE),
            key(Key::Enter, true, true, Modifiers::NONE),
            key(Key::Enter, false, false, Modifiers::NONE),
        ];
        let result = input.handle(&events, true, false, false);
        assert_eq!(result.action, Some(Action::Submit));
    }

    #[test]
    fn shift_enter_inserts_a_newline() {
        let mut input = FrameInput::default();
        let result = input.handle(
            &[key(
                Key::Enter,
                true,
                false,
                Modifiers {
                    shift: true,
                    ..Modifiers::NONE
                },
            )],
            true,
            false,
            false,
        );
        assert_eq!(result.action, Some(Action::InsertNewline));
    }

    #[test]
    fn escape_dismisses_popup_before_cancelling_request() {
        let mut input = FrameInput::default();
        let escape = key(Key::Escape, true, false, Modifiers::NONE);

        assert_eq!(
            input.handle(&[escape.clone()], true, true, true).action,
            Some(Action::DismissPopup)
        );
        assert_eq!(
            input.handle(&[escape], true, false, true).action,
            Some(Action::CancelRequest)
        );
    }

    #[test]
    fn focus_loss_restores_canvas_shortcuts_and_clears_composition() {
        let mut input = FrameInput::default();
        input.handle(&[preedit("ni")], true, false, false);

        let blurred = input.handle(
            &[key(Key::Enter, true, false, Modifiers::NONE)],
            false,
            false,
            false,
        );
        assert_eq!(blurred.action, None);
        assert!(blurred.canvas_shortcuts_enabled);

        let refocused = input.handle(
            &[key(Key::Enter, true, false, Modifiers::NONE)],
            true,
            false,
            false,
        );
        assert_eq!(refocused.action, Some(Action::Submit));
    }

    #[test]
    #[allow(deprecated)]
    fn disabled_ime_does_not_leave_enter_blocked() {
        let mut input = FrameInput::default();
        input.handle(&[preedit("ni")], true, false, false);
        let enter = key(Key::Enter, true, false, Modifiers::NONE);
        assert_eq!(
            input
                .handle(
                    &[Event::Ime(ImeEvent::Disabled), enter.clone()],
                    true,
                    false,
                    false
                )
                .action,
            None
        );
        assert_eq!(
            input.handle(&[enter], true, false, false).action,
            Some(Action::Submit)
        );
    }

    #[test]
    fn commit_after_enter_in_same_frame_cannot_submit() {
        let mut input = FrameInput::default();
        let enter = key(Key::Enter, true, false, Modifiers::NONE);
        assert_eq!(
            input
                .handle(&[enter, commit("你")], true, false, false)
                .action,
            None
        );
    }

    #[test]
    fn repeated_and_released_enter_alone_are_ignored() {
        let mut input = FrameInput::default();
        for event in [
            key(Key::Enter, true, true, Modifiers::NONE),
            key(Key::Enter, false, false, Modifiers::NONE),
        ] {
            assert_eq!(input.handle(&[event], true, false, false).action, None);
        }
    }

    #[test]
    fn empty_preedit_releases_the_next_enter() {
        let mut input = FrameInput::default();
        input.handle(&[preedit("ni")], true, false, false);
        let enter = key(Key::Enter, true, false, Modifiers::NONE);
        assert_eq!(
            input
                .handle(&[preedit(""), enter.clone()], true, false, false)
                .action,
            None
        );
        assert_eq!(
            input.handle(&[enter], true, false, false).action,
            Some(Action::Submit)
        );
    }
}
