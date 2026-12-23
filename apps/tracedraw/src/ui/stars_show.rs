//! A short thank-you shown once over the dimmed window when TraceDraw
//! reached a milestone of stars on GitHub: stars falling while the
//! count climbs, the last one flying into a Star button that then reads
//! the milestone, and a line asking for a star. It takes every click
//! and key while it plays (a few seconds); then the message stays with
//! the Star button (it opens the project's page) and an OK button,
//! which (or Enter, Escape) closes it and the window is as it was. The
//! star in Help > About plays it (it no longer shows by itself at the
//! first start after the update). It only paints: the document,
//! the selection and undo are untouched. Nothing is asked of the
//! network: the milestone is written here.

use crate::i18n::tr;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Pos2, Rect, Sense, Vec2};

/// The stars on GitHub it celebrates (and the stars of its rain).
pub(crate) const MILESTONE: u32 = 1000;

/// Whether the milestone was reached: off until it is, then on for the
/// release after it (nothing is looked up online).
pub(crate) const REACHED: bool = true;

/// Phase times in seconds.
const CARD_FROM: f64 = 0.45;
const RAIN_FROM: f64 = 0.1;
const RAIN_TO: f64 = 3.4;
/// The last star: from the top of the window into the Star button.
const LAST_FROM: f64 = 4.2;
const LAST_TO: f64 = 5.4;
/// When the rain is over and the OK button shows.
const OK_FROM: f64 = 5.8;
/// How long it takes to fade away after OK.
const FADE: f64 = 0.4;

/// GitHub's star yellow.
const GOLD: Color32 = Color32::from_rgb(0xE3, 0xB3, 0x41);

fn start_id() -> Id {
    Id::new("stars_show_start")
}
fn close_id() -> Id {
    Id::new("stars_show_close")
}
fn ok_id() -> Id {
    Id::new("stars_show_ok")
}
fn hover_id() -> Id {
    Id::new("stars_show_hover")
}
fn pointer_id() -> Id {
    Id::new("stars_show_pointer")
}
fn star_btn_id() -> Id {
    Id::new("stars_show_star_btn")
}
fn open_id() -> Id {
    Id::new("stars_show_open")
}

/// What the pointer is over.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Over {
    #[default]
    Nothing,
    Ok,
    Star,
}

/// Plays it from the start (the star in Help > About).
pub(crate) fn replay(ctx: &Context) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        d.insert_temp(start_id(), now);
        d.remove::<f64>(close_id());
        d.remove::<Pos2>(pointer_id());
    });
    ctx.request_repaint();
}

/// Whether it is playing now.
#[cfg(test)]
pub(crate) fn playing(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<f64>(start_id())).is_some()
}

/// Before the window is drawn: while it plays (from the star in Help >
/// About) takes this frame's keys and clicks away from everything under
/// it. It no longer plays by itself at the first start.
pub(crate) fn begin(ctx: &Context) {
    let Some(start) = ctx.data(|d| d.get_temp::<f64>(start_id())) else {
        return;
    };
    // Once the rain is over, OK (or Enter, Escape, Space) closes it and
    // the Star button opens the project's page.
    let ok = ctx.data(|d| d.get_temp::<Rect>(ok_id()));
    let star_btn = ctx.data(|d| d.get_temp::<Rect>(star_btn_id()));
    let closing = ctx.data(|d| d.get_temp::<f64>(close_id())).is_some();
    let over = |p: Pos2| {
        if ok.is_some_and(|r| r.contains(p)) {
            Over::Ok
        } else if star_btn.is_some_and(|r| r.contains(p)) {
            Over::Star
        } else {
            Over::Nothing
        }
    };
    // The editor gets an empty pointer state while the cover is up. Keep
    // the cover's position between frames, including ones with no movement.
    let last_pos = ctx.data(|d| d.get_temp::<Pos2>(pointer_id()));
    let (now, pointer_pos, close, open) = ctx.input(|i| {
        let mut pointer_pos = i.pointer.hover_pos().or(last_pos);
        let mut close = false;
        let mut open = false;
        for e in &i.events {
            match e {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => {
                    pointer_pos = Some(*pos);
                    match over(*pos) {
                        Over::Ok => close = true,
                        Over::Star => open = true,
                        Over::Nothing => {}
                    }
                }
                egui::Event::PointerMoved(pos) | egui::Event::PointerButton { pos, .. } => {
                    pointer_pos = Some(*pos);
                }
                egui::Event::PointerGone | egui::Event::WindowFocused(false) => pointer_pos = None,
                egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Escape | egui::Key::Space,
                    pressed: true,
                    ..
                } => close = true,
                _ => {}
            }
        }
        (i.time, pointer_pos, close, open)
    });
    ctx.data_mut(|d| {
        if let Some(pos) = pointer_pos {
            d.insert_temp(pointer_id(), pos);
        } else {
            d.remove::<Pos2>(pointer_id());
        }
        d.insert_temp(hover_id(), pointer_pos.map_or(Over::Nothing, over));
    });
    if !closing && now - start >= OK_FROM {
        if close {
            ctx.data_mut(|d| d.insert_temp(close_id(), now));
        } else if open {
            ctx.data_mut(|d| d.insert_temp(open_id(), true));
        }
    }
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            !matches!(
                e,
                egui::Event::Key { .. }
                    | egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::PointerButton { .. }
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::Zoom(_)
                    | egui::Event::Rotate(_)
                    | egui::Event::Touch { .. }
                    | egui::Event::Ime(_)
            )
        });
        i.pointer = Default::default();
        i.smooth_scroll_delta = Vec2::ZERO;
        i.keys_down.clear();
    });
}

/// After the window is drawn: paints it over everything, a cover that
/// takes the pointer. True when the Star button was clicked (the
/// caller opens the project's page).
pub(crate) fn show(ctx: &Context) -> bool {
    let Some(start) = ctx.data(|d| d.get_temp::<f64>(start_id())) else {
        return false;
    };
    let open = ctx.data_mut(|d| d.remove_temp::<bool>(open_id())).unwrap_or(false);
    let now = ctx.input(|i| i.time);
    let t = now - start;
    let close = ctx.data(|d| d.get_temp::<f64>(close_id()));
    if close.is_some_and(|c| now - c >= FADE) {
        ctx.data_mut(|d| {
            d.remove::<f64>(start_id());
            d.remove::<f64>(close_id());
            d.remove::<Rect>(ok_id());
            d.remove::<Rect>(star_btn_id());
            d.remove::<Pos2>(pointer_id());
        });
        ctx.request_repaint();
        return open;
    }
    let out = close.map_or(1.0, |c| 1.0 - ((now - c) / FADE) as f32);
    let hover = ctx.data(|d| d.get_temp::<Over>(hover_id())).unwrap_or_default();
    let screen = ctx.viewport_rect();
    egui::Area::new(Id::new("stars_show_cover"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click_and_drag());
        });
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("stars_show")));
    let (ok, star_btn) = paint(&painter, screen, t as f32, out.clamp(0.0, 1.0), hover);
    ctx.data_mut(|d| {
        for (id, r) in [(ok_id(), ok), (star_btn_id(), star_btn)] {
            match r {
                Some(r) => {
                    d.insert_temp(id, r);
                }
                None => d.remove::<Rect>(id),
            }
        }
    });
    if hover != Over::Nothing && ok.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    // Still while it waits for OK: no frames needed but on input.
    if t < OK_FROM + 0.5 || close.is_some() || stars_left(screen, t as f32) {
        ctx.request_repaint();
    }
    open
}

/// A small integer hash, the same every frame for the same input.
fn hash(a: u32, b: u32) -> u32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0xC2B2_AE3D);
    x ^= x >> 13;
    x
}

fn unit(a: u32, b: u32) -> f32 {
    (hash(a, b) % 10_000) as f32 / 10_000.0
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Overshoots a little before it settles at 1 (a pop).
fn pop(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) - 1.0;
    let s = 1.9;
    1.0 + x * x * ((s + 1.0) * x + s)
}

/// A five-pointed star (`r` to its tips), turned by `turn` radians.
pub(crate) fn star(mesh: &mut Mesh, c: Pos2, r: f32, turn: f32, color: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(Vertex {
        pos: c,
        uv: WHITE_UV,
        color,
    });
    for k in 0..10 {
        let a = turn - std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
        let rr = if k % 2 == 0 { r } else { r * 0.45 };
        mesh.vertices.push(Vertex {
            pos: c + Vec2::angled(a) * rr,
            uv: WHITE_UV,
            color,
        });
    }
    for k in 0..10u32 {
        mesh.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 10);
    }
}

/// The stars of the rain; the last one of the milestone flies into the
/// Star button on its own.
const RAIN: u32 = MILESTONE - 1;

/// When star `i` of the rain starts falling: they come slowly at
/// first, then faster, the last one at RAIN_TO.
fn start_of(i: u32) -> f32 {
    let f = (i as f32 + unit(i, 9) * 0.9) / RAIN as f32;
    RAIN_FROM as f32 + (RAIN_TO - RAIN_FROM) as f32 * f.sqrt()
}

/// The count shown (the stars fallen so far), grouped the language's
/// way: as the milestone is written in the language ("1,000", "1.000",
/// "1 000").
fn count_text(n: u32) -> String {
    let digits = n.to_string();
    let written = tr("stars.milestone");
    let sep = written
        .strip_prefix('1')
        .and_then(|r| r.strip_suffix("000"))
        .unwrap_or(",");
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(&sep);
        }
        out.push(ch);
    }
    out
}

/// The fall speed of star `i` (points a second).
fn speed_of(i: u32, size: f32) -> f32 {
    430.0 + 300.0 * unit(i, 2) + size * 8.0
}

fn size_of(i: u32) -> f32 {
    4.0 + 14.0 * unit(i, 1).powf(2.2)
}

/// Whether any star of the rain is still on its way at `t`.
fn stars_left(screen: Rect, t: f32) -> bool {
    (0..RAIN).any(|i| {
        let local = t - start_of(i);
        local < 0.0 || local * speed_of(i, size_of(i)) < screen.height() + 40.0
    })
}

/// Paints it at `t` seconds, `out` its fading (1 shown, 0 gone); gives
/// the boxes of the OK and Star buttons once they take clicks.
fn paint(
    painter: &egui::Painter,
    screen: Rect,
    t: f32,
    out: f32,
    hover: Over,
) -> (Option<Rect>, Option<Rect>) {
    let shown = smooth(0.0, 0.4, t) * out;
    painter.rect_filled(
        screen,
        0.0,
        Color32::from_rgba_unmultiplied(6, 10, 18, (165.0 * shown) as u8),
    );

    // The rain: all the stars of the milestone but the last, each
    // falling once, its own start, speed, size, sway and turn.
    let mut mesh = Mesh::default();
    let mut fallen = 0;
    for i in 0..RAIN {
        let local = t - start_of(i);
        if local < 0.0 {
            continue;
        }
        fallen += 1;
        let size = size_of(i);
        let speed = speed_of(i, size);
        let y = screen.top() - 20.0 + local * speed;
        if y > screen.bottom() + 20.0 {
            continue;
        }
        let x = screen.left()
            + unit(i, 4) * screen.width()
            + (local * (0.8 + unit(i, 5)) + unit(i, 6) * 6.0).sin() * 14.0;
        let turn = local * (unit(i, 7) - 0.5) * 3.0;
        let twinkle = 0.75 + 0.25 * (local * 7.0 + i as f32).sin();
        let color = if unit(i, 8) < 0.18 {
            Color32::from_rgb(0xFF, 0xF4, 0xD6)
        } else {
            GOLD
        };
        let a = out * twinkle * (0.55 + 0.45 * size / 18.0);
        star(&mut mesh, Pos2::new(x, y), size, turn, color.gamma_multiply(a));
    }
    painter.add(mesh);

    // The card in the middle.
    let k = pop((t - CARD_FROM as f32) / 0.45);
    let card_in = smooth(CARD_FROM as f32, CARD_FROM as f32 + 0.25, t) * out;
    if card_in <= 0.0 {
        return (None, None);
    }
    let w = 520.0_f32.min(screen.width() - 40.0);
    let mut job = egui::text::LayoutJob::simple(
        tr("stars.body"),
        FontId::proportional(15.0),
        Color32::from_rgb(0xC9, 0xD1, 0xD9).gamma_multiply(smooth(1.0, 1.4, t) * out),
        w - 64.0,
    );
    job.halign = egui::Align::Center;
    let body = painter.layout_job(job);
    let h = 340.0 + body.size().y;
    let c = screen.center();
    let card = Rect::from_center_size(c, Vec2::new(w, h) * (0.88 + 0.12 * k));
    painter.rect(
        card.expand(6.0),
        egui::CornerRadius::same(22),
        Color32::from_black_alpha((60.0 * card_in) as u8),
        egui::Stroke::NONE,
        egui::StrokeKind::Outside,
    );
    painter.rect(
        card,
        egui::CornerRadius::same(16),
        Color32::from_rgb(0x0D, 0x11, 0x17).gamma_multiply(0.96 * card_in),
        egui::Stroke::new(1.0, Color32::from_rgb(0x30, 0x36, 0x3D).gamma_multiply(card_in)),
        egui::StrokeKind::Inside,
    );

    let mut y = card.top() + 34.0;
    // The big star, with a soft glow, popping in.
    let sk = pop((t - CARD_FROM as f32 - 0.1) / 0.5).max(0.0);
    let star_c = Pos2::new(c.x, y + 30.0);
    for (r, a) in [(50.0, 0.05), (40.0, 0.07), (30.0, 0.09)] {
        painter.circle_filled(star_c, r * sk, GOLD.gamma_multiply(a * card_in));
    }
    let mut glow = Mesh::default();
    star(&mut glow, star_c, 32.0 * sk, 0.0, GOLD.gamma_multiply(card_in));
    painter.add(glow);
    y += 76.0;

    painter.text(
        Pos2::new(c.x, y),
        Align2::CENTER_TOP,
        count_text(if t >= LAST_TO as f32 { MILESTONE } else { fallen }),
        crate::theme::bold(52.0),
        Color32::WHITE.gamma_multiply(card_in),
    );
    y += 64.0;
    painter.text(
        Pos2::new(c.x, y),
        Align2::CENTER_TOP,
        tr("stars.title"),
        crate::theme::bold(22.0),
        GOLD.gamma_multiply(card_in),
    );
    y += 40.0;
    painter.galley(Pos2::new(c.x, y), body, Color32::WHITE);

    // The Star button, as on the project's page: the last star flies
    // into it and its count reads the milestone.
    let landed = t >= LAST_TO as f32;
    let count = if landed { MILESTONE } else { fallen };
    let btn_in = smooth(1.0, 1.4, t) * out;
    let label = painter.layout_no_wrap("Star".into(), crate::theme::bold(14.0), Color32::WHITE);
    let num = painter.layout_no_wrap(
        count_text(count),
        crate::theme::bold(12.5),
        Color32::WHITE,
    );
    let pill_w = num.size().x.max(26.0) + 14.0;
    let btn_w = 12.0 + 18.0 + 6.0 + label.size().x + 8.0 + pill_w + 8.0;
    let btn = Rect::from_center_size(Pos2::new(c.x, card.bottom() - 96.0), Vec2::new(btn_w, 34.0));
    let lit = smooth(LAST_TO as f32, LAST_TO as f32 + 0.6, t);
    let (fill, edge) = if hover == Over::Star {
        (Color32::from_rgb(0x2A, 0x31, 0x3C), Color32::from_rgb(0x4B, 0x53, 0x5D))
    } else {
        (Color32::from_rgb(0x21, 0x26, 0x2D), Color32::from_rgb(0x3D, 0x44, 0x4D))
    };
    let edge = lerp_color(edge, GOLD, (1.0 - lit) * if landed { 1.0 } else { 0.0 });
    painter.rect(
        btn,
        egui::CornerRadius::same(7),
        fill.gamma_multiply(btn_in),
        egui::Stroke::new(1.0, edge.gamma_multiply(btn_in)),
        egui::StrokeKind::Inside,
    );
    let icon = Pos2::new(btn.left() + 12.0 + 9.0, btn.center().y);
    let mut m = Mesh::default();
    if landed {
        let k = pop((t - LAST_TO as f32) / 0.35);
        star(&mut m, icon, 8.5 * k, 0.0, GOLD.gamma_multiply(btn_in));
    } else {
        // An outline star: the star in the text colour with the
        // button's colour inside.
        let grey = Color32::from_rgb(0x91, 0x98, 0xA1);
        star(&mut m, icon, 8.5, 0.0, grey.gamma_multiply(btn_in));
        star(&mut m, icon, 5.6, 0.0, fill.gamma_multiply(btn_in));
    }
    painter.add(m);
    let text_c = Color32::from_rgb(0xF0, 0xF6, 0xFC).gamma_multiply(btn_in);
    painter.galley(
        Pos2::new(icon.x + 9.0 + 6.0, btn.center().y - label.size().y / 2.0),
        label,
        text_c,
    );
    let pill = Rect::from_min_size(
        Pos2::new(btn.right() - 8.0 - pill_w, btn.center().y - 10.0),
        Vec2::new(pill_w, 20.0),
    );
    painter.rect_filled(
        pill,
        egui::CornerRadius::same(10),
        Color32::from_rgb(0x30, 0x36, 0x3D).gamma_multiply(btn_in),
    );
    painter.galley(pill.center() - num.size() / 2.0, num, text_c);

    // The last star: from the top of the window, a curve into the
    // button's star, a short trail behind it, a burst where it lands.
    let flight = |u: f32| {
        let from = Pos2::new(c.x + screen.width() * 0.28, screen.top() - 30.0);
        let ctrl = Pos2::new(c.x + screen.width() * 0.30, icon.y - 40.0);
        let u = u.clamp(0.0, 1.0);
        let a = from.to_vec2() * (1.0 - u) * (1.0 - u);
        let b = ctrl.to_vec2() * 2.0 * u * (1.0 - u);
        let e = icon.to_vec2() * u * u;
        Pos2::new(0.0, 0.0) + a + b + e
    };
    let span = (LAST_TO - LAST_FROM) as f32;
    let mut m = Mesh::default();
    if t >= LAST_FROM as f32 && !landed {
        let u = (t - LAST_FROM as f32) / span;
        let ease = |u: f32| u * u * (3.0 - 2.0 * u);
        let head = flight(ease(u));
        let head_r = 34.0 - 25.5 * ease(u);
        for (r, a) in [(2.2, 0.10), (1.6, 0.16)] {
            painter.circle_filled(head, head_r * r, GOLD.gamma_multiply(a * out));
        }
        for k in (0..10).rev() {
            let uk = u - k as f32 * 0.02;
            if uk < 0.0 {
                continue;
            }
            let size = 34.0 - 25.5 * ease(uk);
            let a = if k == 0 { 1.0 } else { 0.4 * (1.0 - k as f32 / 10.0) };
            star(&mut m, flight(ease(uk)), size * if k == 0 { 1.0 } else { 0.8 }, uk * 4.0, GOLD.gamma_multiply(a * out));
        }
    }
    if landed && t < LAST_TO as f32 + 0.6 {
        let f = (t - LAST_TO as f32) / 0.6;
        for k in 0..8 {
            let dir = Vec2::angled(k as f32 * std::f32::consts::TAU / 8.0);
            star(&mut m, icon + dir * (6.0 + 26.0 * f), 3.5 * (1.0 - f), f * 3.0, GOLD.gamma_multiply((1.0 - f) * out));
        }
    }
    painter.add(m);

    // The OK button, once the rain is over.
    let ok_in = smooth(OK_FROM as f32, OK_FROM as f32 + 0.3, t) * out;
    let star_btn = (t >= OK_FROM as f32).then_some(btn);
    if ok_in <= 0.0 {
        return (None, star_btn);
    }
    let ok = Rect::from_center_size(Pos2::new(c.x, card.bottom() - 40.0), Vec2::new(132.0, 36.0));
    let fill = if hover == Over::Ok {
        Color32::from_rgb(0x2E, 0xA0, 0x43)
    } else {
        Color32::from_rgb(0x23, 0x86, 0x36)
    };
    painter.rect(
        ok,
        egui::CornerRadius::same(8),
        fill.gamma_multiply(ok_in),
        egui::Stroke::new(1.0, Color32::from_white_alpha(40).gamma_multiply(ok_in)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        ok.center(),
        Align2::CENTER_CENTER,
        tr("dialog.ok"),
        crate::theme::bold(15.0),
        Color32::WHITE.gamma_multiply(ok_in),
    );
    ((t >= OK_FROM as f32).then_some(ok), star_btn)
}

fn lerp_color(a: Color32, b: Color32, f: f32) -> Color32 {
    let f = f.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_is_grouped_and_ends_at_the_milestone() {
        crate::i18n::set_language("en");
        assert_eq!(count_text(0), "0");
        assert_eq!(count_text(MILESTONE), "1,000");
        let n = (0..RAIN).filter(|&i| start_of(i) <= RAIN_TO as f32).count();
        assert_eq!(n as u32 + 1, MILESTONE, "the rain and the last star");
        assert!(RAIN_TO < LAST_TO && LAST_TO < OK_FROM);
    }

    fn frame(ctx: &Context, time: f64, events: Vec<egui::Event>) -> bool {
        frame_output(ctx, time, events).0
    }

    /// One frame: whether a click got past the cover, whether the Star
    /// button asked for the project's page, and the displayed pointer.
    fn frame_output(
        ctx: &Context,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (bool, bool, egui::CursorIcon) {
        let input = egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            events,
            ..Default::default()
        };
        let mut pressed = false;
        let mut open = false;
        let mut out = ctx.run_ui(input, |ui| {
            begin(ui.ctx());
            pressed = ui.input(|i| i.pointer.any_pressed());
            open = show(ui.ctx());
        });
        out.textures_delta.clear();
        (pressed, open, out.platform_output.cursor_icon)
    }

    fn click(pos: Pos2) -> Vec<egui::Event> {
        [true, false]
            .map(|pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    }

    #[test]
    fn it_takes_the_clicks_until_ok_closes_it() {
        let ctx = crate::theme::ui_context();
        replay(&ctx);
        let corner = Pos2::new(10.0, 10.0);
        assert!(!frame(&ctx, 0.0, vec![]));
        assert!(!frame(&ctx, 1.0, click(corner)));
        // The rain is over: it waits for OK, a click elsewhere does nothing.
        assert!(!frame(&ctx, OK_FROM + 1.0, click(corner)));
        assert!(!frame(&ctx, OK_FROM + 20.0, click(corner)));
        assert!(playing(&ctx));
        let btn = ctx.data(|d| d.get_temp::<Rect>(star_btn_id())).expect("Star shows");
        let (pressed, open, _) = frame_output(&ctx, OK_FROM + 20.5, click(btn.center()));
        assert!(!pressed);
        assert!(open, "the Star button asks for the page and stays");
        assert!(playing(&ctx));
        let ok = ctx.data(|d| d.get_temp::<Rect>(ok_id())).expect("OK shows");
        assert!(!frame(&ctx, OK_FROM + 21.0, click(ok.center())));
        frame(&ctx, OK_FROM + 21.0 + FADE + 0.1, vec![]);
        assert!(!playing(&ctx));
        assert!(frame(&ctx, OK_FROM + 23.0, click(corner)));
    }

    #[test]
    fn ok_keeps_its_pointer_while_hovered_and_closes_on_click() {
        let ctx = crate::theme::ui_context();
        replay(&ctx);
        let ready = OK_FROM + 1.0;
        frame(&ctx, ready, vec![]);
        let ok = ctx.data(|d| d.get_temp::<Rect>(ok_id())).expect("OK shows");
        let pos = ok.center();
        let cursor = |time, events| frame_output(&ctx, time, events).2;
        assert_eq!(
            cursor(ready + 0.1, vec![egui::Event::PointerMoved(pos)]),
            egui::CursorIcon::PointingHand,
        );
        assert_eq!(
            cursor(ready + 0.2, vec![]),
            egui::CursorIcon::PointingHand,
        );
        assert_eq!(
            cursor(ready + 0.3, vec![egui::Event::PointerGone]),
            egui::CursorIcon::Default,
        );

        let click = click(pos);
        assert!(!frame(&ctx, ready + 0.4, vec![click[0].clone()]));
        assert!(playing(&ctx), "the cover waits for release");
        assert!(!frame(&ctx, ready + 0.5, vec![click[1].clone()]));
        frame(&ctx, ready + 0.5 + FADE + 0.1, vec![]);
        assert!(!playing(&ctx));
    }

    #[test]
    fn enter_closes_it_once_the_rain_is_over() {
        let ctx = crate::theme::ui_context();
        replay(&ctx);
        let enter = || {
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        frame(&ctx, 0.0, vec![]);
        frame(&ctx, 1.0, enter());
        frame(&ctx, 1.0 + FADE + 0.1, vec![]);
        assert!(playing(&ctx), "Enter before the end does nothing");
        frame(&ctx, OK_FROM + 0.5, enter());
        frame(&ctx, OK_FROM + 0.5 + FADE + 0.1, vec![]);
        assert!(!playing(&ctx));
    }
}
