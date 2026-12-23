//! One drag stays one drag whatever the device (#5353).
//!
//! A graphics tablet's pen can lift for an instant in the middle of a
//! drag (its tip pressure drops below the contact threshold), and on
//! Windows a pen also reaches egui twice, as a touch turned into pointer
//! events and as the mouse. egui then sees the primary button released
//! and pressed again, or pressed twice, and every tool takes that as a
//! drag ending and a new one beginning: an envelope drag was saved as a
//! long row of small undo steps (150 Ctrl+Z did not bring the circle
//! back), a distortion added a new distortion each time.
//!
//! This filter runs on the frame's raw input before egui sees it:
//!
//! - a press while the button is already down, and a release while it is
//!   up, are dropped (the same press or release reported twice);
//! - a release that ends a drag (the pointer moved since the press) is
//!   held for [`HOLD`] seconds, with the pointer moves after it. A press
//!   near where it was released within that time drops both, and the
//!   held moves go on as part of the drag; otherwise the release and the
//!   moves are let through as they came, a little later.
//!
//! A click (no move) and a double click pass at once and untouched.

use egui::{Event, PointerButton, Pos2};

/// How long a release that ends a drag waits for the press that would
/// carry the drag on, seconds.
pub const HOLD: f64 = 0.12;

/// How far from the release, in points, a press still carries the drag
/// on.
const NEAR: f32 = 12.0;

/// How far the pointer moves after a press before the press is a drag,
/// in points.
const MOVED: f32 = 3.0;

#[derive(Debug, Clone)]
struct Held {
    release: Event,
    at: Pos2,
    since: f64,
    moves: Vec<Event>,
}

/// The primary button's state between frames.
#[derive(Debug, Clone, Default)]
pub struct DragChatter {
    pressed_at: Option<Pos2>,
    moved: bool,
    held: Option<Held>,
    /// The pointer left the window or the window lost focus since the
    /// press: the button may have been let go where no release was seen,
    /// so the next press is a new one, and a release still ends the
    /// press it belongs to (#6686: the release that came back after the
    /// pointer left was dropped as a second one, and the drag went on).
    gone: bool,
}

fn primary(e: &Event) -> Option<(bool, Pos2)> {
    match e {
        Event::PointerButton {
            button: PointerButton::Primary,
            pressed,
            pos,
            ..
        } => Some((*pressed, *pos)),
        _ => None,
    }
}

impl DragChatter {
    fn id() -> egui::Id {
        egui::Id::new("tracedraw-drag-chatter")
    }

    /// Filter the frame's raw input (the app's raw input hook), asking
    /// for a frame when a held release is due.
    pub fn filter_raw_input(ctx: &egui::Context, raw: &mut egui::RawInput) {
        let now = raw.time.unwrap_or_else(|| ctx.input(|i| i.time));
        let wait = ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<DragChatter>(Self::id())
                .filter(&mut raw.events, now)
        });
        if let Some(wait) = wait {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
        }
    }

    /// The events as egui should see them at time `now` (seconds);
    /// `Some(seconds)` while a release is held, until it is due.
    pub fn filter(&mut self, events: &mut Vec<Event>, now: f64) -> Option<f64> {
        let mut out = Vec::with_capacity(events.len());
        if self.held.as_ref().is_some_and(|h| now - h.since >= HOLD) {
            self.let_go(&mut out);
        }
        for e in events.drain(..) {
            if let Some(held) = self.held.as_mut() {
                match (&e, primary(&e)) {
                    (_, Some((true, pos))) if pos.distance(held.at) <= NEAR => {
                        // The drag goes on: the release and this press go.
                        let held = self.held.take().expect("held");
                        out.extend(held.moves);
                        continue;
                    }
                    (Event::PointerMoved(_), _) => {
                        held.moves.push(e);
                        continue;
                    }
                    _ => self.let_go(&mut out),
                }
            }
            match primary(&e) {
                Some((true, pos)) => {
                    if self.pressed_at.is_some() && !self.gone {
                        // Pressed twice: the second press is the same one.
                        continue;
                    }
                    self.pressed_at = Some(pos);
                    self.moved = false;
                    self.gone = false;
                }
                Some((false, pos)) => {
                    if self.pressed_at.is_none() {
                        // Released twice.
                        continue;
                    }
                    if self.gone {
                        // Ended where the window could not follow: let it
                        // through now.
                        self.pressed_at = None;
                        self.moved = false;
                        self.gone = false;
                        out.push(e);
                        continue;
                    }
                    if self.moved {
                        self.held = Some(Held {
                            release: e,
                            at: pos,
                            since: now,
                            moves: Vec::new(),
                        });
                        continue;
                    }
                    self.pressed_at = None;
                }
                None => {
                    if let (Event::PointerMoved(p), Some(at)) = (&e, self.pressed_at) {
                        if p.distance(at) > MOVED {
                            self.moved = true;
                        }
                    }
                    if matches!(e, Event::PointerGone | Event::WindowFocused(false))
                        && self.pressed_at.is_some()
                    {
                        self.gone = true;
                    }
                }
            }
            out.push(e);
        }
        *events = out;
        self.held.as_ref().map(|h| HOLD - (now - h.since))
    }

    /// The held release goes out, with the moves after it.
    fn let_go(&mut self, out: &mut Vec<Event>) {
        if let Some(h) = self.held.take() {
            out.push(h.release);
            out.extend(h.moves);
        }
        self.pressed_at = None;
        self.moved = false;
        self.gone = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(x: f32, y: f32, pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(x, y),
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn moved(x: f32, y: f32) -> Event {
        Event::PointerMoved(egui::pos2(x, y))
    }

    fn presses(events: &[Event]) -> Vec<bool> {
        events.iter().filter_map(|e| primary(e).map(|p| p.0)).collect()
    }

    /// #6686: the pointer leaves the window (or the window loses focus)
    /// during a drag and the button is let go after: that release reaches
    /// egui once, at once, and nothing is left held; a press after it is
    /// a new press.
    #[test]
    fn a_release_after_the_pointer_left_ends_the_drag() {
        for gone in [Event::PointerGone, Event::WindowFocused(false)] {
            let mut f = DragChatter::default();
            let mut ev = vec![button(10.0, 10.0, true)];
            f.filter(&mut ev, 0.0);
            assert_eq!(presses(&ev), [true]);
            let mut ev = vec![moved(40.0, 25.0)];
            f.filter(&mut ev, 0.016);
            let mut ev = vec![gone.clone()];
            f.filter(&mut ev, 0.032);
            let mut ev = vec![button(45.0, 30.0, false)];
            let wait = f.filter(&mut ev, 0.048);
            assert_eq!(presses(&ev), [false], "{gone:?}");
            assert!(wait.is_none());
            let mut ev = Vec::new();
            assert!(f.filter(&mut ev, 0.3).is_none());
            assert!(ev.is_empty());
            // Left with the button down and pressed again on coming back
            // (the release was never seen): the new press goes through.
            let mut ev = vec![button(10.0, 10.0, true), gone.clone()];
            f.filter(&mut ev, 0.4);
            let mut ev = vec![button(12.0, 12.0, true)];
            f.filter(&mut ev, 0.5);
            assert_eq!(presses(&ev), [true], "{gone:?}");
        }
    }

    /// A pen that lifts for an instant in the middle of a drag: egui sees
    /// one press and one release, and every move.
    #[test]
    fn a_pen_that_lifts_mid_drag_makes_one_drag() {
        let mut f = DragChatter::default();
        let mut all = Vec::new();
        let mut t = 0.0;
        let frame = |f: &mut DragChatter, mut ev: Vec<Event>, t: f64, all: &mut Vec<Event>| {
            f.filter(&mut ev, t);
            all.extend(ev);
        };
        frame(&mut f, vec![moved(10.0, 10.0), button(10.0, 10.0, true)], t, &mut all);
        for k in 1..60 {
            t += 0.016;
            let x = 10.0 + k as f32;
            let mut ev = vec![moved(x, 10.0)];
            // Every fifth frame the tip lifts and lands again.
            if k % 5 == 0 {
                ev.push(button(x, 10.0, false));
                ev.push(moved(x + 0.2, 10.0));
            }
            if k % 5 == 1 && k > 1 {
                ev.push(button(x, 10.0, true));
            }
            frame(&mut f, ev, t, &mut all);
        }
        t += 0.016;
        frame(&mut f, vec![button(70.0, 10.0, false)], t, &mut all);
        assert_eq!(presses(&all), [true], "the release waits");
        t += HOLD;
        frame(&mut f, Vec::new(), t, &mut all);
        assert_eq!(presses(&all), [true, false]);
        let moves = all.iter().filter(|e| matches!(e, Event::PointerMoved(_))).count();
        assert_eq!(moves, 1 + 59 + 11, "every move reaches egui");
    }

    /// The same press reported twice (a pen as a touch and as the mouse).
    #[test]
    fn a_press_or_release_reported_twice_counts_once() {
        let mut f = DragChatter::default();
        let mut ev = vec![
            button(5.0, 5.0, true),
            button(5.0, 5.0, true),
            button(5.0, 5.0, false),
            button(5.0, 5.0, false),
        ];
        f.filter(&mut ev, 0.0);
        assert_eq!(presses(&ev), [true, false]);
    }

    /// Clicks and double clicks pass at once; a drag released for good
    /// ends a moment later, at the release, with the moves after it.
    #[test]
    fn clicks_pass_and_a_real_release_ends_the_drag() {
        let mut f = DragChatter::default();
        let mut ev = vec![
            button(5.0, 5.0, true),
            button(5.0, 5.0, false),
            button(5.0, 5.0, true),
            button(5.0, 5.0, false),
        ];
        assert_eq!(f.filter(&mut ev, 0.0), None);
        assert_eq!(presses(&ev), [true, false, true, false]);
        let mut ev = vec![button(5.0, 5.0, true), moved(30.0, 5.0), button(30.0, 5.0, false)];
        assert!(f.filter(&mut ev, 1.0).is_some());
        assert_eq!(presses(&ev), [true]);
        let mut ev = vec![moved(200.0, 200.0)];
        f.filter(&mut ev, 1.05);
        assert!(ev.is_empty(), "moves wait behind the release");
        let mut ev = vec![moved(210.0, 200.0)];
        f.filter(&mut ev, 1.0 + HOLD);
        assert_eq!(presses(&ev), [false]);
        assert!(matches!(ev[1], Event::PointerMoved(p) if p.x == 200.0));
        assert_eq!(ev.len(), 3);
        // A press far away after a release: a new drag at once.
        let mut ev = vec![
            button(5.0, 5.0, true),
            moved(30.0, 5.0),
            button(30.0, 5.0, false),
            button(300.0, 300.0, true),
        ];
        f.filter(&mut ev, 3.0);
        assert_eq!(presses(&ev), [true, false, true]);
        // A key after a held release lets the release go first.
        let mut f = DragChatter::default();
        let key = Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let mut ev = vec![
            button(5.0, 5.0, true),
            moved(30.0, 5.0),
            button(30.0, 5.0, false),
            key,
        ];
        f.filter(&mut ev, 0.0);
        assert_eq!(presses(&ev), [true, false]);
        assert!(matches!(ev.last(), Some(Event::Key { .. })));
    }
}
