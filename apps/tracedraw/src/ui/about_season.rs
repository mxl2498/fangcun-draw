//! A greeting for the About banner on one day of the year: a small figure
//! in a red coat and hat with a white beard and a sack climbing down a
//! ladder from the sky and waving, falling flakes and the words of the day.
//! Only paints over the banner; nothing else changes.

use egui::{Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// The local date the greeting shows on (month, day).
const DAY: (i8, i8) = (12, 25);

/// Whether `(month, day)` is the greeting's day.
fn is_the_day(month: i8, day: i8) -> bool {
    (month, day) == DAY
}

/// Whether today, by the computer's own clock and time zone, is the day.
pub(crate) fn today() -> bool {
    let d = jiff::Zoned::now().date();
    is_the_day(d.month(), d.day())
}

const RED: Color32 = Color32::from_rgb(0xD6, 0x2A, 0x2A);
const RED_DARK: Color32 = Color32::from_rgb(0xA8, 0x1C, 0x22);
const FUR: Color32 = Color32::from_rgb(0xF7, 0xF7, 0xF4);
const FUR_SHADE: Color32 = Color32::from_rgb(0xDD, 0xE3, 0xEA);
const SKIN: Color32 = Color32::from_rgb(0xF6, 0xC9, 0xA6);
const CHEEK: Color32 = Color32::from_rgba_premultiplied(0x58, 0x23, 0x23, 0x70);
const NOSE: Color32 = Color32::from_rgb(0xE8, 0x8A, 0x7A);
const INK: Color32 = Color32::from_rgb(0x22, 0x1E, 0x26);
const GOLD: Color32 = Color32::from_rgb(0xE3, 0xB3, 0x41);
const SACK: Color32 = Color32::from_rgb(0x8A, 0x5A, 0x36);
const SACK_LIGHT: Color32 = Color32::from_rgb(0xA8, 0x74, 0x4A);
const OUTLINE: Color32 = Color32::from_rgb(0x2A, 0x12, 0x18);

/// The text of the greeting.
pub(crate) const TEXT: &str = "Merry Christmas!";

/// Rungs of the ladder below the banner's top edge.
const RUNGS: usize = 10;
/// Seconds to climb down one rung.
const RUNG: f64 = 0.42;
/// Seconds of the hop off the foot of the ladder.
const HOP: f64 = 0.5;
/// Seconds of the walk away from the ladder.
const WALK: f64 = 1.0;
/// Seconds of the wave.
const WAVE: f64 = 3.0;
/// Seconds of the fade at the end.
const FADE: f64 = 0.45;
/// Seconds with nobody there before the next climb.
const REST: f64 = 0.6;
/// One full loop of the scene.
const LOOP: f64 = RUNGS as f64 * RUNG + HOP + WALK + WAVE + FADE + REST;

/// Paint the greeting into the banner `rect` at `time` seconds.
pub(crate) fn paint(painter: &Painter, rect: Rect, time: f64) {
    flakes(painter, rect, time);
    let k = rect.height() / 136.0;
    let ladder = Ladder::new(rect, k);
    ladder.paint(painter);
    let pose = pose(&ladder, time % LOOP, k);
    figure(painter, &pose, 0.5 * k);
    let words = painter.layout_no_wrap(
        TEXT.to_owned(),
        FontId::proportional(15.5 * k),
        Color32::WHITE,
    );
    let at = Pos2::new(
        rect.left() + rect.width() * 0.765 - words.size().x / 2.0,
        rect.top() + 9.0 * k,
    );
    painter.galley(
        at + Vec2::new(1.0, 1.0),
        words.clone(),
        Color32::from_black_alpha(90),
    );
    painter.galley(at, words, Color32::WHITE);
}

/// A few soft flakes over the right half of the banner, drifting down
/// slowly and wrapping round.
fn flakes(painter: &Painter, rect: Rect, time: f64) {
    const AT: [(f32, f32, f32); 16] = [
        (0.47, 0.30, 1.6),
        (0.52, 0.72, 1.2),
        (0.56, 0.48, 2.0),
        (0.60, 0.86, 1.4),
        (0.63, 0.12, 1.1),
        (0.67, 0.38, 1.5),
        (0.70, 0.78, 2.1),
        (0.73, 0.58, 1.2),
        (0.88, 0.55, 1.7),
        (0.92, 0.82, 1.3),
        (0.95, 0.36, 2.0),
        (0.97, 0.66, 1.1),
        (0.78, 0.30, 1.4),
        (0.84, 0.92, 1.0),
        (0.90, 0.10, 1.2),
        (0.81, 0.70, 1.6),
    ];
    for (i, (x, y, r)) in AT.into_iter().enumerate() {
        let fall = (time as f32 * (0.018 + 0.006 * r)) % 1.0;
        let yy = (y + fall) % 1.0;
        let sway = (time as f32 * 0.9 + i as f32 * 1.7).sin() * 3.0;
        let c = Pos2::new(
            rect.left() + rect.width() * x + sway,
            rect.top() + rect.height() * yy,
        );
        painter.circle_filled(c, r * 2.2, Color32::from_white_alpha(18));
        painter.circle_filled(c, r, Color32::from_white_alpha(200));
    }
}

/// A wooden ladder coming down from above the banner's top edge to the
/// snow, as if from the sky.
struct Ladder {
    /// The middle of the ladder.
    x: f32,
    /// Half the distance between the two rails.
    half: f32,
    /// Where the rails start, above the banner.
    top: f32,
    /// The ground at its foot.
    ground: f32,
    /// Where the walk away from the ladder ends.
    end_x: f32,
    k: f32,
}

impl Ladder {
    fn new(rect: Rect, k: f32) -> Self {
        let ground = rect.bottom() - 9.0 * k;
        Self {
            x: rect.left() + rect.width() * 0.625,
            half: 12.0 * k,
            top: rect.top() - 6.0 * k,
            ground,
            end_x: rect.left() + rect.width() * 0.84,
            k,
        }
    }

    /// Height of rung `i` (0 at the banner's top edge, RUNGS at the ground).
    fn rung(&self, i: f32) -> f32 {
        let first = self.top + 6.0 * self.k;
        first + (self.ground - first) * i / RUNGS as f32
    }

    fn paint(&self, painter: &Painter) {
        let k = self.k;
        // A snow bank along the ground.
        painter.add(Shape::ellipse_filled(
            Pos2::new((self.x + self.end_x) / 2.0, self.ground + 7.0 * k),
            Vec2::new((self.end_x - self.x) / 2.0 + 30.0 * k, 7.0 * k),
            Color32::from_rgb(0xE6, 0xEE, 0xF8).gamma_multiply(0.92),
        ));
        let wood = Color32::from_rgb(0xB0, 0x74, 0x40);
        let wood_dark = Color32::from_rgb(0x6E, 0x42, 0x22);
        let foot = self.ground + 1.0 * k;
        // Rungs between the rails, every one with a cap of snow.
        for i in 1..RUNGS {
            let y = self.rung(i as f32);
            let a = Pos2::new(self.x - self.half, y);
            let b = Pos2::new(self.x + self.half, y);
            painter.line_segment([a, b], Stroke::new(3.4 * k, wood_dark));
            painter.line_segment(
                [a - Vec2::new(0.0, 0.6 * k), b - Vec2::new(0.0, 0.6 * k)],
                Stroke::new(2.0 * k, wood),
            );
            painter.add(Shape::rect_filled(
                Rect::from_min_max(
                    Pos2::new(self.x - self.half * 0.7, y - 3.0 * k),
                    Pos2::new(self.x + self.half * 0.4, y - 1.2 * k),
                ),
                CornerRadius::same((1.0 * k) as u8),
                FUR,
            ));
        }
        // The two rails, lit on their left edge.
        for side in [-1.0f32, 1.0] {
            let x = self.x + side * self.half;
            painter.line_segment(
                [Pos2::new(x, self.top), Pos2::new(x, foot)],
                Stroke::new(4.6 * k, wood_dark),
            );
            painter.line_segment(
                [
                    Pos2::new(x - 0.9 * k, self.top),
                    Pos2::new(x - 0.9 * k, foot),
                ],
                Stroke::new(1.8 * k, wood),
            );
        }
    }
}

/// Where the figure is and what it is doing.
struct Pose {
    /// Its feet.
    feet: Pos2,
    /// Raise of each boot (left, right), in base units.
    lift: (f32, f32),
    /// Turn of each arm from hanging down (0) to straight up (pi), the
    /// left one turning out to the left and the right one to the right.
    arms: (f32, f32),
    /// Opacity, for the fade at the end of the loop.
    alpha: f32,
}

fn smooth(x: f64) -> f32 {
    let x = x.clamp(0.0, 1.0) as f32;
    x * x * (3.0 - 2.0 * x)
}

/// The pose at `t` seconds into the loop.
fn pose(ladder: &Ladder, t: f64, k: f32) -> Pose {
    let climb = RUNGS as f64 * RUNG;
    if t < climb {
        // Down one rung at a time: a foot first, then the weight, the
        // hands taking turns higher up the rails.
        let u = t / RUNG;
        let i = u.floor();
        let s = u - i;
        let e = smooth(s);
        let y = ladder.rung(i as f32 + e);
        let reach = (std::f32::consts::PI * s as f32).sin();
        let even = (i as usize).is_multiple_of(2);
        let (hi, lo) = (2.25, 1.8);
        let arms = if even { (hi, lo) } else { (lo, hi) };
        let lift = if even {
            (0.0, 7.0 * reach)
        } else {
            (7.0 * reach, 0.0)
        };
        return Pose {
            feet: Pos2::new(ladder.x, y),
            lift,
            arms,
            alpha: 1.0,
        };
    }
    let foot = Pos2::new(ladder.x, ladder.ground);
    let off = Pos2::new(ladder.x + ladder.half + 16.0 * k, ladder.ground);
    let u = t - climb;
    if u < HOP {
        // A little hop off the foot of the ladder.
        let s = u / HOP;
        let e = smooth(s);
        let arc = (std::f32::consts::PI * s as f32).sin();
        return Pose {
            feet: Pos2::new(foot.x + (off.x - foot.x) * e, ladder.ground - arc * 8.0 * k),
            lift: (4.0 * arc, 4.0 * arc),
            arms: (2.0 * (1.0 - e) + 0.5 * arc, 2.0 * (1.0 - e) + 0.5 * arc),
            alpha: 1.0,
        };
    }
    let u = u - HOP;
    if u < WALK {
        let e = smooth(u / WALK);
        let step = (u * 9.0).sin() as f32;
        return Pose {
            feet: Pos2::new(
                off.x + (ladder.end_x - off.x) * e,
                ladder.ground - step.abs() * 1.5 * k,
            ),
            lift: (step.max(0.0) * 6.0, (-step).max(0.0) * 6.0),
            arms: (0.25 * step, -0.25 * step),
            alpha: 1.0,
        };
    }
    // Raise the right arm and wave, then fade away until the next climb.
    let w = u - WALK;
    let up = smooth(w / 0.35);
    let wave = (w * 9.0).sin() as f32 * 0.35;
    let fade = 1.0 - smooth((w - WAVE) / FADE);
    Pose {
        feet: Pos2::new(ladder.end_x, ladder.ground),
        lift: (0.0, 0.0),
        arms: (0.0, up * (2.55 + wave)),
        alpha: fade,
    }
}

/// The figure for `pose`, `k` times the base size (about 92 points tall
/// at 1).
fn figure(painter: &Painter, pose: &Pose, k: f32) {
    let feet = pose.feet;
    let a = pose.alpha;
    if a <= 0.0 {
        return;
    }
    let c = |col: Color32| col.gamma_multiply(a);
    let p = |x: f32, y: f32| Pos2::new(feet.x + x * k, feet.y + y * k);
    let v = |x: f32, y: f32| Vec2::new(x * k, y * k);
    let line = Stroke::new((1.6 * k).max(0.8), c(OUTLINE));
    let ellipse = |at: Pos2, r: Vec2, fill: Color32| {
        Shape::Ellipse(egui::epaint::EllipseShape {
            center: at,
            radius: r,
            fill: c(fill),
            stroke: line,
            angle: 0.0,
        })
    };
    let disc = |at: Pos2, r: f32, fill: Color32| Shape::circle_filled(at, r * k, c(fill));
    let round = |r: f32| CornerRadius::same((r * k) as u8);
    let mut s: Vec<Shape> = Vec::with_capacity(64);

    // Shadow on the ground.
    s.push(Shape::ellipse_filled(
        p(0.0, 1.0),
        v(22.0, 3.5),
        Color32::from_black_alpha((60.0 * a) as u8),
    ));
    // The sack over the left shoulder, behind everything.
    s.push(ellipse(p(-17.0, -48.0), v(15.0, 17.0), SACK));
    s.push(ellipse(p(-21.0, -52.0), v(6.0, 7.0), SACK_LIGHT));
    s.push(Shape::line_segment(
        [p(-9.0, -60.0), p(-4.0, -64.0)],
        Stroke::new(2.5 * k, c(GOLD)),
    ));
    // Legs and boots, each lifted by its own amount.
    for (side, lift) in [(-1.0f32, pose.lift.0), (1.0, pose.lift.1)] {
        let y = -lift;
        s.push(Shape::rect_filled(
            Rect::from_center_size(p(side * 7.5, -9.0 + y), v(9.0, 10.0)),
            round(2.0),
            c(RED_DARK),
        ));
        s.push(Shape::rect_filled(
            Rect::from_center_size(p(side * 8.5, -3.5 + y), v(14.0, 8.0)),
            round(3.0),
            c(INK),
        ));
        s.push(Shape::rect_filled(
            Rect::from_center_size(p(side * 8.5 - 2.0, -6.0 + y), v(5.0, 1.6)),
            round(0.8),
            c(Color32::from_white_alpha(70)),
        ));
    }
    let arm = |from: Pos2, to: Pos2| Shape::line_segment([from, to], Stroke::new(11.0 * k, c(RED)));
    // Arms, each turned out from hanging down, with a white cuff and a
    // dark mitten.
    for (side, ang) in [(-1.0f32, pose.arms.0), (1.0, pose.arms.1)] {
        let shoulder = p(side * 13.5, -38.0);
        let dir = Vec2::new(side * ang.sin(), ang.cos());
        let hand = shoulder + dir * 16.0 * k;
        s.push(arm(shoulder, hand));
        s.push(Shape::circle_filled(shoulder, 5.5 * k, c(RED)));
        s.push(Shape::circle_filled(hand, 5.5 * k, c(RED)));
        s.push(Shape::circle_filled(hand + dir * 3.5 * k, 4.0 * k, c(FUR)));
        s.push(Shape::circle_filled(hand + dir * 8.0 * k, 4.3 * k, c(INK)));
    }
    // Coat: a round body, darker on its right, with white fur down the
    // front and along the hem.
    s.push(ellipse(p(0.0, -27.0), v(21.0, 19.0), RED));
    s.push(Shape::ellipse_filled(
        p(6.0, -24.0),
        v(13.0, 15.0),
        c(RED_DARK.gamma_multiply(0.45)),
    ));
    s.push(Shape::ellipse_filled(
        p(-8.0, -34.0),
        v(6.0, 5.0),
        c(Color32::from_white_alpha(40)),
    ));
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -27.0), v(6.0, 30.0)),
        round(2.0),
        c(FUR),
    ));
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -11.5), v(40.0, 7.0)),
        round(3.5),
        c(FUR),
    ));
    // Belt and buckle.
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -25.0), v(42.0, 6.0)),
        round(1.0),
        c(INK),
    ));
    s.push(Shape::rect_stroke(
        Rect::from_center_size(p(0.0, -25.0), v(9.0, 7.5)),
        round(1.0),
        Stroke::new(1.8 * k, c(GOLD)),
        egui::StrokeKind::Middle,
    ));
    // Beard behind the face's lower half.
    s.push(ellipse(p(0.0, -46.0), v(15.0, 14.5), FUR));
    s.push(Shape::ellipse_filled(
        p(0.0, -41.0),
        v(9.0, 7.0),
        c(FUR_SHADE),
    ));
    // Face.
    s.push(Shape::Circle(egui::epaint::CircleShape {
        center: p(0.0, -60.0),
        radius: 11.0 * k,
        fill: c(SKIN),
        stroke: line,
    }));
    s.push(disc(p(-6.5, -56.5), 2.8, CHEEK));
    s.push(disc(p(6.5, -56.5), 2.8, CHEEK));
    s.push(disc(p(-4.0, -61.5), 1.7, INK));
    s.push(disc(p(4.0, -61.5), 1.7, INK));
    s.push(disc(p(-3.5, -62.2), 0.6, Color32::WHITE));
    s.push(disc(p(4.5, -62.2), 0.6, Color32::WHITE));
    // Eyebrows and moustache.
    s.push(Shape::ellipse_filled(p(-4.5, -65.5), v(3.2, 1.3), c(FUR)));
    s.push(Shape::ellipse_filled(p(4.5, -65.5), v(3.2, 1.3), c(FUR)));
    s.push(ellipse(p(-4.4, -53.5), v(5.2, 2.7), FUR));
    s.push(ellipse(p(4.4, -53.5), v(5.2, 2.7), FUR));
    s.push(disc(p(0.0, -56.3), 2.6, NOSE));
    // Hat: a red cone bending to the right, a white band and a white bobble.
    s.push(Shape::convex_polygon(
        vec![
            p(-12.0, -67.0),
            p(-7.0, -80.0),
            p(4.0, -87.0),
            p(12.0, -67.0),
        ],
        c(RED),
        line,
    ));
    s.push(Shape::convex_polygon(
        vec![
            p(-7.0, -80.0),
            p(4.0, -87.0),
            p(17.0, -83.0),
            p(15.0, -78.0),
        ],
        c(RED_DARK),
        line,
    ));
    s.push(Shape::Rect(egui::epaint::RectShape::new(
        Rect::from_center_size(p(0.0, -68.5), v(28.0, 7.0)),
        round(3.5),
        c(FUR),
        line,
        egui::StrokeKind::Middle,
    )));
    s.push(Shape::Circle(egui::epaint::CircleShape {
        center: p(17.5, -79.5),
        radius: 4.4 * k,
        fill: c(FUR),
        stroke: line,
    }));
    painter.extend(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_shows_only_on_the_twenty_fifth_of_december() {
        assert!(is_the_day(12, 25));
        for (m, d) in [
            (12, 24),
            (12, 26),
            (12, 4),
            (1, 1),
            (11, 25),
            (1, 25),
            (6, 15),
        ] {
            assert!(!is_the_day(m, d), "{m}/{d}");
        }
        let mut count = 0;
        let mut date = jiff::civil::date(2027, 1, 1);
        while date.year() == 2027 {
            if is_the_day(date.month(), date.day()) {
                count += 1;
            }
            date = date.tomorrow().unwrap();
        }
        assert_eq!(count, 1);
    }

    #[test]
    fn the_greeting_paints() {
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 400.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), egui::vec2(510.0, 136.0));
            for t in [0.0, 0.3, 1.5, 3.0, 4.3, 4.9, 5.5, 7.0, 9.5] {
                paint(ui.painter(), rect, t);
            }
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}
