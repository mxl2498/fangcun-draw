//! The view's own motion between input events: the wheel zoom's glide,
//! whose length follows how fast the wheel turns (#1648) and which, with
//! Eased zoom glide on, eases in and out, carrying its speed into the
//! next notch (#5178), and the pan's slide after a flick (#831). A few float operations a frame, and a
//! repaint asked only while the view moves.

use crate::app::App;
use crate::view::View;
use egui::{Pos2, Vec2};

/// Time a glide takes to reach 90 % of its zoom when the wheel turns
/// slowly (a notch now and then), seconds.
pub const GLIDE_SLOW: f32 = 0.10;
/// The shortest glide, for the fastest wheel turns, seconds.
pub const GLIDE_FAST: f32 = 0.03;
/// An eased glide (Options > Tools > Zoom/Pan > Eased zoom glide, #5178)
/// takes this many times as long: 0.18 s for a slow wheel.
pub const EASED_LONGER: f32 = 1.8;
/// For a glide that eases in and out (a critically damped spring), the
/// spring's rate times the time to 90 %: (1 + x) e^-x = 0.1 at x = 3.89.
const RATE_TO_90: f32 = 3.89;
/// Wheel speed, notches a second, up to which the glide is the slow one;
/// faster turns shorten it in proportion, down to [`GLIDE_FAST`].
pub const SLOW_NOTCHES_PER_SECOND: f32 = 8.0;
/// The longest gap between notches still read as one turn of the wheel,
/// seconds: a notch after a longer pause counts as slow.
const TURN_GAP: f32 = 0.25;

/// The most a notch zooms, in steps, when the wheel turns fast with
/// Options > Tools > Zoom/Pan "Zoom more when the wheel turns fast" on
/// (#1648).
pub const MAX_WHEEL_BOOST: f32 = 4.0;

/// How many steps a notch zooms for a wheel turning `notches_per_second`
/// with that option on: one up to [`SLOW_NOTCHES_PER_SECOND`], then in
/// proportion to the speed, up to [`MAX_WHEEL_BOOST`].
pub fn wheel_boost(notches_per_second: f32) -> f32 {
    let s = notches_per_second.abs();
    if !s.is_finite() {
        return 1.0;
    }
    (s / SLOW_NOTCHES_PER_SECOND).clamp(1.0, MAX_WHEEL_BOOST)
}

/// The pointer for "Center mouse when zooming with the mouse wheel"
/// (#5839): a notch pans the point under the pointer to the middle and
/// sends the pointer there, but the system moves it a frame or more
/// later. Until then the pointer still reads where it was (`warp` holds
/// that place and the middle), and is taken as at the middle: read
/// where it was, the next notch panned the drawing a second time, so a
/// fast wheel left the point the zoom began on away from the pointer.
/// A pointer read anywhere else (moved by the system or the hand) ends
/// the wait.
pub fn pointer_after_warp(at: Pos2, warp: &mut Option<(Pos2, Pos2)>) -> Pos2 {
    if let Some((from, to)) = *warp {
        if (at - from).length() < 0.5 {
            return to;
        }
        *warp = None;
    }
    at
}

/// How long a glide takes to reach 90 % of its zoom for a wheel turning
/// `notches_per_second`.
pub fn glide_time(notches_per_second: f32) -> f32 {
    let s = notches_per_second.abs();
    if !s.is_finite() || s <= SLOW_NOTCHES_PER_SECOND {
        GLIDE_SLOW
    } else {
        (GLIDE_SLOW * SLOW_NOTCHES_PER_SECOND / s).max(GLIDE_FAST)
    }
}

/// The wheel zoom still to come and how fast it goes.
#[derive(Debug, Clone, Default)]
pub struct ZoomGlide {
    /// Natural log of the zoom factor still to apply.
    left: f32,
    /// How fast an eased glide zooms now, natural log of the zoom a
    /// second: a notch in the middle of a glide goes on from this speed
    /// instead of starting over, so a turn of several notches is one
    /// smooth motion.
    speed: f32,
    /// The glide eases in and out as a spring (#5178); otherwise each
    /// frame takes a share of what is left.
    eased: bool,
    /// The screen point the zoom goes about.
    anchor: Pos2,
    /// Time to reach 90 % of what is left, seconds.
    glide: f32,
    /// Input time of the last notch, seconds.
    last_notch: Option<f64>,
    /// The view the glide lands at: what the picture on its way is drawn
    /// for, and what the view is put at when the last bit is used.
    target: Option<View>,
    /// The view as the glide's last frame left it, to tell a view moved
    /// by something else (a pan, a pinch) from one the glide itself
    /// moved.
    applied: Option<View>,
    /// Input time of the last notch read for the wheel's speed (#1648).
    last_boost: Option<f64>,
}

impl ZoomGlide {
    /// The steps the `notches` of a wheel event at input time `now` zoom
    /// with "Zoom more when the wheel turns fast" on (#1648): the
    /// notches times [`wheel_boost`] of the wheel's speed, the notches
    /// over the time since the last event; a notch after a pause zooms
    /// one step.
    pub fn boosted_notches(&mut self, notches: f32, now: f64) -> f32 {
        if notches == 0.0 || !notches.is_finite() {
            return notches;
        }
        let gap = self
            .last_boost
            .map(|t| (now - t) as f32)
            .filter(|g| g.is_finite() && *g >= 0.0)
            .unwrap_or(TURN_GAP)
            .clamp(1.0 / 240.0, TURN_GAP);
        self.last_boost = Some(now);
        notches * wheel_boost(notches.abs() / gap)
    }

    /// Wheel `notches` at input time `now`, each zooming `step` times
    /// (above 1), about `anchor`, the view `view` where it is. The glide
    /// gets as long as the wheel's speed asks: the notches of this event
    /// over the time since the last one. The glide is aimed at the view
    /// zoomed by everything still to come at once (the frames of the
    /// glide multiply to it): the picture on its way is drawn for that
    /// view, and the view is put at it when the last bit is used.
    pub fn add(&mut self, notches: f32, step: f32, anchor: Pos2, now: f64, view: &View) {
        if notches == 0.0 || !notches.is_finite() || !(step > 0.0) || !step.is_finite() {
            return;
        }
        let gap = self
            .last_notch
            .map(|t| (now - t) as f32)
            .filter(|g| g.is_finite() && *g >= 0.0)
            .unwrap_or(TURN_GAP)
            .clamp(1.0 / 240.0, TURN_GAP);
        self.glide = glide_time(notches.abs() / gap);
        if self.eased {
            self.glide *= EASED_LONGER;
        }
        self.last_notch = Some(now);
        self.left += notches * step.ln();
        self.anchor = anchor;
        self.aim_from(view);
        self.applied = Some(*view);
    }

    /// Eased zoom glide on or off (Options > Tools > Zoom/Pan, #5178),
    /// for the notches that come next.
    pub fn set_eased(&mut self, eased: bool) {
        if eased != self.eased {
            self.eased = eased;
            self.speed = 0.0;
        }
    }

    /// Aim the glide at `view` zoomed by everything still to come at
    /// once.
    fn aim_from(&mut self, view: &View) {
        let mut target = *view;
        target.zoom_at(self.anchor, self.left.exp());
        self.target = Some(target);
    }

    /// The view the glide lands at, if any: the picture is drawn for it
    /// while the view is still on its way.
    pub fn target_view(&self) -> Option<View> {
        self.target
    }

    /// The view went somewhere the glide did not take it (a pan, a
    /// pinch): the glide lands from where the view is now, its aim
    /// folded into the new place. A frame the glide itself moved in (the
    /// usual) left the view where it put it: the aim stands.
    pub fn follow(&mut self, view: &View) {
        if !self.active() {
            return;
        }
        let unmoved = self
            .applied
            .is_some_and(|a| a.zoom == view.zoom && a.origin == view.origin);
        if !unmoved {
            self.aim_from(view);
        }
    }

    /// The glide has used its last bit (advance left nothing): the view
    /// is put at the view it was aimed at, which the turn's picture was
    /// drawn for, so the drawing is sharp when the glide ends instead of
    /// a render starting for a zoom a few bits off. While there is zoom
    /// still to come, the view is remembered as the glide left it.
    pub fn land(&mut self, view: &mut View) {
        if self.left == 0.0 {
            if let Some(target) = self.target.take() {
                *view = target;
            }
            self.applied = None;
        } else {
            self.applied = Some(*view);
        }
    }

    /// The zoom factor for a frame `dt` seconds long (1 when nothing is
    /// left). Each frame takes `1 - 0.1^(dt / glide)` of what is left;
    /// an eased glide moves as a critically damped spring toward the zoom
    /// still to come instead: it starts gently, eases out without going
    /// past, and keeps its speed when more notches come (#5178). The last
    /// bit goes at once, so a glide always ends.
    pub fn advance(&mut self, dt: f32) -> f32 {
        if self.left == 0.0 {
            self.speed = 0.0;
            return 1.0;
        }
        let glide = if self.glide > 0.0 {
            self.glide
        } else {
            GLIDE_SLOW
        };
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        if !self.eased {
            let share = 1.0 - 0.1f32.powf(dt / glide);
            let mut d = self.left * share;
            if (self.left - d).abs() < 1e-4 {
                d = self.left;
            }
            self.left -= d;
            return d.exp();
        }
        if !self.speed.is_finite() {
            self.speed = 0.0;
        }
        let w = RATE_TO_90 / glide;
        // The spring's exact step: the error e (zoom still to come) and
        // its rate of change (minus the speed).
        let e = self.left;
        let rate = -self.speed;
        let decay = (-w * dt).exp();
        let push = (rate + w * e) * dt;
        let e_next = (e + push) * decay;
        let rate_next = (rate - w * push) * decay;
        let mut d = e - e_next;
        self.speed = -rate_next;
        if e_next.abs() < 1e-4 && (self.speed.abs() * glide) < 1e-3 {
            d = self.left;
            self.speed = 0.0;
        }
        self.left -= d;
        if self.left == 0.0 {
            self.speed = 0.0;
        }
        d.exp()
    }

    /// The point the zoom goes about.
    pub fn anchor(&self) -> Pos2 {
        self.anchor
    }

    /// Some zoom is still to come.
    pub fn active(&self) -> bool {
        self.left != 0.0
    }

    /// The time the glide takes to reach 90 %, seconds.
    pub fn glide(&self) -> f32 {
        self.glide
    }

    /// Drop the zoom still to come.
    pub fn stop(&mut self) {
        self.left = 0.0;
        self.speed = 0.0;
        self.target = None;
        self.applied = None;
    }
}

/// Time constant of a flick's slide, seconds: the speed falls to 37 %
/// in this time (to 5 % in three times it).
pub const SLIDE_TIME: f32 = 0.30;
/// The slowest release that slides on, points a second.
pub const FLICK_SPEED: f32 = 150.0;
/// A slide stops under this speed, points a second.
const STOP_SPEED: f32 = 15.0;
/// A pointer held still this long before release slides nothing,
/// seconds.
const HELD_STILL: f64 = 0.06;
/// The fastest slide, points a second (a jittery last frame does not
/// throw the view away).
const MAX_SPEED: f32 = 8000.0;

/// Pan inertia (#831): a pan dragged and let go while moving keeps the
/// view sliding and easing out.
#[derive(Debug, Clone, Default)]
pub struct PanInertia {
    /// The drag's speed, points a second, smoothed over its last frames;
    /// while sliding, the slide's.
    velocity: Vec2,
    /// Input time of the last pan of the drag.
    last_move: f64,
    /// A pan drag is going on.
    dragging: bool,
    /// The view slides on after a flick.
    sliding: bool,
}

impl PanInertia {
    /// A pan drag moved the view by `delta` in a frame `dt` seconds long
    /// at input time `now`.
    pub fn track(&mut self, delta: Vec2, dt: f32, now: f64) {
        self.sliding = false;
        if !(dt > 0.0) || !dt.is_finite() || !delta.x.is_finite() || !delta.y.is_finite() {
            return;
        }
        let v = delta / dt.max(1.0 / 240.0);
        self.velocity = if self.dragging {
            self.velocity * 0.4 + v * 0.6
        } else {
            v
        };
        if delta != Vec2::ZERO {
            self.last_move = now;
        }
        self.dragging = true;
    }

    /// One frame `dt` seconds long at input time `now`: the pan the view
    /// slides by. `down` tells whether a pointer button is held (the drag
    /// ends when none is), `on` whether pan inertia is on.
    pub fn tick(&mut self, dt: f32, now: f64, down: bool, on: bool) -> Vec2 {
        if self.dragging && !down {
            self.dragging = false;
            let speed = self.velocity.length();
            self.sliding = on
                && now - self.last_move <= HELD_STILL
                && speed.is_finite()
                && speed >= FLICK_SPEED;
            if self.sliding && speed > MAX_SPEED {
                self.velocity *= MAX_SPEED / speed;
            }
        }
        if !self.sliding {
            return Vec2::ZERO;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let step = self.velocity * dt;
        self.velocity *= (-dt / SLIDE_TIME).exp();
        if self.velocity.length() < STOP_SPEED {
            self.stop();
        }
        step
    }

    /// The view slides on.
    pub fn sliding(&self) -> bool {
        self.sliding
    }

    /// End a slide (a press, a wheel turn).
    pub fn stop(&mut self) {
        self.sliding = false;
        self.velocity = Vec2::ZERO;
    }
}

impl App {
    /// A pan drag (the Pan tool, the middle button, two fingers) moves
    /// the view by `delta`; pan inertia follows its speed.
    pub fn pan_drag(&mut self, delta: Vec2, ctx: &egui::Context) {
        self.view.pan(delta);
        let (dt, now) = ctx.input(|i| (i.stable_dt, i.time));
        self.pan_inertia.track(delta, dt, now);
    }

    /// A middle-button drag pans the view by every bit the pointer went:
    /// from the press (not from where the drag began, a few pixels on)
    /// to the release, also when the last move comes in the frame of the
    /// release (#6394). True on the frames of the drag.
    pub fn middle_pan(&mut self, response: &egui::Response) -> bool {
        let dragging = response.dragged_by(egui::PointerButton::Middle);
        let stopped = response.drag_stopped_by(egui::PointerButton::Middle);
        if !dragging && !stopped {
            // A press, moves and release that came in one go: no drag was
            // seen, but the page still goes from the press to the release
            // (#6438: the whole drag was dropped). A press still held is
            // kept for the frame where its release comes.
            let (delta, held) = middle_burst(response, self.middle_pan_at.take());
            self.middle_pan_at = held;
            if let Some(delta) = delta {
                self.pan_drag(delta, &response.ctx);
                return true;
            }
            return false;
        }
        let (origin, latest, release) = response.ctx.input(|i| {
            let release = i.events.iter().find_map(|e| match e {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Middle,
                    pressed: false,
                    ..
                } => Some(*pos),
                _ => None,
            });
            (i.pointer.press_origin(), i.pointer.latest_pos(), release)
        });
        if self.middle_pan_at.is_none() && response.drag_started_by(egui::PointerButton::Middle) {
            self.middle_pan_at = origin;
        }
        let now = if stopped { release.or(latest) } else { latest };
        let delta = match (self.middle_pan_at, now) {
            (Some(at), Some(now)) => now - at,
            _ => response.drag_delta(),
        };
        if delta != Vec2::ZERO {
            self.pan_drag(delta, &response.ctx);
        }
        self.middle_pan_at = if stopped { None } else { now };
        true
    }

    /// Once a frame: the slide after a flick goes on (Options > Tools >
    /// Zoom/Pan > Pan inertia); a press or a wheel turn ends it.
    pub fn pan_inertia_tick(&mut self, ctx: &egui::Context) {
        let (dt, now, down, pressed, wheel) = ctx.input(|i| {
            (
                i.stable_dt,
                i.time,
                i.pointer.any_down(),
                i.pointer.any_pressed(),
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::MouseWheel { .. })),
            )
        });
        if (pressed || wheel) && self.pan_inertia.sliding() {
            self.pan_inertia.stop();
        }
        let d = self
            .pan_inertia
            .tick(dt, now, down, self.settings.pan_inertia);
        if d != Vec2::ZERO {
            self.view.pan(d);
        }
        if self.pan_inertia.sliding() {
            ctx.request_repaint();
        }
    }
}

/// How far a middle-button drag went that egui saw as no drag: its press
/// (in this frame, else `earlier`, a press of a frame before) and its
/// release both seen, the press on `response`'s area and the release
/// farther from it than a click goes. With it, the press of this frame
/// still held, if any.
fn middle_burst(response: &egui::Response, earlier: Option<Pos2>) -> (Option<Vec2>, Option<Pos2>) {
    let max_click = response.ctx.options(|o| o.input_options.max_click_dist);
    response.ctx.input(|i| {
        let mut press = earlier;
        let mut released = None;
        for e in &i.events {
            if let egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Middle,
                pressed,
                ..
            } = e
            {
                if *pressed {
                    press = response.rect.contains(*pos).then_some(*pos);
                    released = None;
                } else {
                    released = Some(*pos);
                }
            }
        }
        let Some(release) = released else {
            return (None, press.filter(|_| i.pointer.middle_down()));
        };
        let delta = press
            .map(|p| release - p)
            .filter(|d| d.length() > max_click);
        (delta, None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1648: with the option on, a slow wheel zooms a step a notch and a
    /// fast one more, up to four steps; a notch after a pause is one step.
    #[test]
    fn a_fast_wheel_zooms_more_a_notch() {
        assert_eq!(wheel_boost(2.0), 1.0);
        assert_eq!(wheel_boost(SLOW_NOTCHES_PER_SECOND), 1.0);
        assert_eq!(wheel_boost(16.0), 2.0);
        assert_eq!(wheel_boost(200.0), MAX_WHEEL_BOOST);
        assert_eq!(wheel_boost(f32::NAN), 1.0);
        let mut g = ZoomGlide::default();
        assert_eq!(g.boosted_notches(1.0, 10.0), 1.0);
        // Notches 1/40 s apart: 40 a second, the most.
        assert_eq!(g.boosted_notches(1.0, 10.025), MAX_WHEEL_BOOST);
        assert_eq!(g.boosted_notches(-1.0, 10.05), -MAX_WHEEL_BOOST);
        // After a pause, one step again.
        assert_eq!(g.boosted_notches(1.0, 12.0), 1.0);
    }

    /// A drag at `speed` points a second for a few frames, let go at once.
    fn flick(p: &mut PanInertia, speed: f32, t: &mut f64) {
        let dt = 1.0 / 60.0;
        for _ in 0..5 {
            *t += dt as f64;
            p.track(Vec2::new(speed * dt, 0.0), dt, *t);
            assert_eq!(
                p.tick(dt, *t, true, true),
                Vec2::ZERO,
                "no slide while held"
            );
        }
    }

    #[test]
    fn a_flick_slides_on_and_eases_out() {
        let mut p = PanInertia::default();
        let mut t = 1.0;
        flick(&mut p, 1200.0, &mut t);
        let dt = 1.0 / 60.0;
        t += dt as f64;
        let first = p.tick(dt, t, false, true);
        assert!(p.sliding());
        assert!((first.x - 1200.0 * dt).abs() < 1.0, "{first:?}");
        let mut total = first.x;
        let mut last = first.x;
        let mut frames = 0;
        while p.sliding() {
            t += dt as f64;
            let d = p.tick(dt, t, false, true);
            assert!(d.x <= last && d.x >= 0.0, "easing out: {d:?} after {last}");
            last = d.x;
            total += d.x;
            frames += 1;
            assert!(frames < 300, "the slide ends");
        }
        // About the speed times the slide's time constant.
        assert!((total - 1200.0 * SLIDE_TIME).abs() < 40.0, "{total}");
        assert_eq!(p.tick(dt, t, false, true), Vec2::ZERO);
    }

    #[test]
    fn no_slide_when_off_held_still_slow_or_stopped() {
        let dt = 1.0 / 60.0;
        // Off: nothing.
        let mut p = PanInertia::default();
        let mut t = 1.0;
        flick(&mut p, 1200.0, &mut t);
        assert_eq!(p.tick(dt, t + dt as f64, false, false), Vec2::ZERO);
        assert!(!p.sliding());
        // Held still before letting go: nothing.
        let mut p = PanInertia::default();
        flick(&mut p, 1200.0, &mut t);
        t += 0.2;
        p.track(Vec2::ZERO, dt, t);
        assert_eq!(p.tick(dt, t + dt as f64, false, true), Vec2::ZERO);
        // A slow drag: nothing.
        let mut p = PanInertia::default();
        flick(&mut p, FLICK_SPEED / 2.0, &mut t);
        assert_eq!(p.tick(dt, t + dt as f64, false, true), Vec2::ZERO);
        // A slide stopped (a press): nothing more; a new drag ends it too.
        let mut p = PanInertia::default();
        flick(&mut p, 1200.0, &mut t);
        assert_ne!(p.tick(dt, t + dt as f64, false, true), Vec2::ZERO);
        p.stop();
        assert_eq!(p.tick(dt, t + 2.0 * dt as f64, false, true), Vec2::ZERO);
        flick(&mut p, 1200.0, &mut t);
        p.tick(dt, t + dt as f64, false, true);
        assert!(p.sliding());
        p.track(Vec2::new(1.0, 0.0), dt, t + 2.0 * dt as f64);
        assert!(!p.sliding());
        // A wild last frame is capped.
        let mut p = PanInertia::default();
        flick(&mut p, 1.0e7, &mut t);
        let d = p.tick(dt, t + dt as f64, false, true);
        assert!(d.length() <= 8000.0 * dt + 1e-3, "{d:?}");
    }

    #[test]
    fn faster_wheel_turns_glide_shorter() {
        assert_eq!(glide_time(0.0), GLIDE_SLOW);
        assert_eq!(glide_time(SLOW_NOTCHES_PER_SECOND), GLIDE_SLOW);
        assert!(glide_time(16.0) < GLIDE_SLOW);
        assert!(glide_time(32.0) < glide_time(16.0));
        assert_eq!(glide_time(1000.0), GLIDE_FAST);
        assert_eq!(glide_time(f32::NAN), GLIDE_SLOW);
        // A notch after a pause glides slowly; one 30 ms after the last
        // glides shorter and applies more of itself in the first frame.
        let view = View::default();
        let mut g = ZoomGlide::default();
        g.add(1.0, 1.15, Pos2::ZERO, 10.0, &view);
        assert_eq!(g.glide(), GLIDE_SLOW);
        let slow_first = g.advance(1.0 / 60.0);
        g.stop();
        g.add(1.0, 1.15, Pos2::ZERO, 10.03, &view);
        assert!(g.glide() < GLIDE_SLOW / 2.0, "{}", g.glide());
        let fast_first = g.advance(1.0 / 60.0);
        assert!(fast_first > slow_first, "{fast_first} {slow_first}");
        // Several notches in one event after a pause: a fast turn too.
        let mut g = ZoomGlide::default();
        g.add(3.0, 1.15, Pos2::ZERO, 50.0, &view);
        assert!(g.glide() < GLIDE_SLOW);
    }

    #[test]
    fn a_glide_adds_up_to_the_steps_and_ends() {
        let view = View::default();
        let mut g = ZoomGlide::default();
        assert!(!g.active());
        assert_eq!(g.advance(0.016), 1.0);
        g.add(2.0, 1.25, Pos2::new(3.0, 4.0), 1.0, &view);
        g.add(-1.0, 1.25, Pos2::new(5.0, 6.0), 1.2, &view);
        assert_eq!(g.anchor(), Pos2::new(5.0, 6.0));
        let mut total = 1.0f32;
        let mut frames = 0;
        while g.active() {
            total *= g.advance(1.0 / 60.0);
            frames += 1;
            assert!(frames < 200, "the glide ends");
        }
        assert!((total - 1.25).abs() < 1e-3, "{total}");
        // Nothing for a frame of no time; nonsense is ignored.
        g.add(1.0, 1.15, Pos2::ZERO, 2.0, &view);
        assert_eq!(g.advance(0.0), 1.0);
        g.stop();
        assert!(!g.active());
        g.add(f32::NAN, 1.15, Pos2::ZERO, 3.0, &view);
        g.add(1.0, -2.0, Pos2::ZERO, 3.0, &view);
        assert!(!g.active());
    }

    /// The view the glide lands at is the one the picture was drawn for,
    /// to the bit: a glide's frames multiply to its step only to the last
    /// bits, and the landing puts the view at the aimed-at view, so no
    /// render is started for the difference.
    #[test]
    fn the_glide_lands_on_the_view_it_was_aimed_at() {
        let mut view = View::default();
        let z0 = view.zoom;
        let at = Pos2::new(400.0, 300.0);
        let mut g = ZoomGlide::default();
        g.add(1.0, 1.15, at, 1.0, &view);
        let aim = g.target_view().expect("aimed at a view");
        assert!((aim.zoom / (z0 * 1.15) - 1.0).abs() < 1e-4, "{aim:?}");
        let mut frames = 0;
        while g.active() {
            let f = g.advance(1.0 / 60.0);
            if f != 1.0 {
                view.zoom_at(at, f);
            }
            g.land(&mut view);
            frames += 1;
            assert!(frames < 200, "the glide ends");
        }
        assert_eq!(view.zoom, aim.zoom, "the landing zoom, to the bit");
        assert_eq!(view.origin, aim.origin, "the landing place, to the bit");
        assert!((view.zoom / z0 - 1.15).abs() < 1e-3, "a notch in all");
        // A landed glide aims at nothing more.
        assert!(g.target_view().is_none());
    }

    /// A pan while the glide goes: the glide lands from where the pan
    /// left the view, its aim folded into the new place, and the landing
    /// puts the view at that folded-in aim, the pan's place kept.
    #[test]
    fn a_pan_while_the_glide_goes_folds_into_its_landing() {
        let mut view = View::default();
        let at = Pos2::new(400.0, 300.0);
        let mut g = ZoomGlide::default();
        g.add(1.0, 1.15, at, 1.0, &view);
        // A frame of the glide, then a pan by hand.
        let f = g.advance(1.0 / 60.0);
        view.zoom_at(at, f);
        g.land(&mut view);
        assert!(g.active(), "still on its way");
        view.pan(Vec2::new(30.0, -10.0));
        let under = view.to_page(at);
        // The next frame: the aim follows the panned view.
        g.follow(&view);
        let aim = g.target_view().expect("aimed");
        let mut frames = 0;
        while g.active() {
            let f = g.advance(1.0 / 60.0);
            if f != 1.0 {
                view.zoom_at(at, f);
            }
            g.land(&mut view);
            frames += 1;
            assert!(frames < 200, "the glide ends");
        }
        assert_eq!(view.zoom, aim.zoom, "the landing zoom, to the bit");
        assert_eq!(view.origin, aim.origin, "the landing place, to the bit");
        // The pan is kept: the point the pan put under the anchor stays.
        let landed = view.to_page(at);
        assert!(
            (landed.x - under.x).abs() < 1e-3 && (landed.y - under.y).abs() < 1e-3,
            "{landed:?} {under:?}"
        );
    }

    /// The glide eases in, and a notch in the middle of a glide goes on
    /// from its speed instead of starting over (#5178): a turn of several
    /// notches is one smooth motion.
    #[test]
    fn the_glide_eases_in_and_carries_its_speed() {
        let view = View::default();
        let mut g = ZoomGlide::default();
        // Off at first: the first frame takes a large share at once.
        let step = 1.15f32;
        g.add(1.0, step, Pos2::ZERO, 1.0, &view);
        assert!(g.advance(1.0 / 60.0).ln() > 0.2 * step.ln());
        g.stop();
        g.set_eased(true);
        g.add(1.0, step, Pos2::ZERO, 5.0, &view);
        assert!((g.glide() - GLIDE_SLOW * EASED_LONGER).abs() < 1e-6);
        g.stop();
        g.add(1.0, step, Pos2::ZERO, 10.0, &view);
        let first = g.advance(1.0 / 60.0).ln();
        let second = g.advance(1.0 / 60.0).ln();
        assert!(first > 0.0 && first < 0.1 * step.ln(), "gentle start {first}");
        assert!(second > first, "speeding up {first} {second}");
        // Mid-glide, another notch: the next frame is no slower than the
        // last one (no restart from a standstill).
        let mut last = second;
        for _ in 0..3 {
            last = g.advance(1.0 / 60.0).ln();
        }
        g.add(1.0, step, Pos2::ZERO, 10.1, &view);
        let next = g.advance(1.0 / 60.0).ln();
        assert!(next >= last, "{last} {next}");
        // It eases out without going past: every frame zooms in.
        let mut frames = 0;
        while g.active() {
            let f = g.advance(1.0 / 60.0);
            assert!(f >= 1.0, "no overshoot {f}");
            frames += 1;
            assert!(frames < 200, "the glide ends");
        }
    }
}
