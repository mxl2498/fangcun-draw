//! A short painted overlay over the drawing area. It only paints: the
//! document, the selection and undo are untouched, and any key or click
//! ends it. Its state lives in egui's temporary data, not in the app.

use egui::{Align2, Color32, FontId, Id, Key, LayerId, Order, Pos2, Rect, Ui};

const P: [u8; 41] = [
    0x0F, 0x17, 0x54, 0xD4, 0xFE, 0xBB, 0xEC, 0xDA, 0xB5, 0xA1, 0xFC, 0xAD, 0x99, 0x74,
    0x7E, 0x3D, 0x66, 0x52, 0x22, 0x25, 0x7E, 0x39, 0x11, 0xE2, 0xFA, 0xEB, 0x8C, 0xF5,
    0xA3, 0xB5, 0x94, 0xCD, 0xA8, 0x6E, 0x73, 0x49, 0x5A, 0x1B, 0x0A, 0x75, 0x23,
];
const L: [u8; 23] = [
    0x12, 0x26, 0x24, 0xD1, 0xD7, 0xBB, 0xEA, 0xFC, 0x90, 0x9B, 0x94, 0xAD, 0xB7, 0x5A,
    0x1A, 0x50, 0x78, 0x19, 0x64, 0x05, 0x11, 0x3F, 0x30,
];
const GLYPHS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ@#$%&*+=<>?:";

fn unpack(b: &[u8]) -> String {
    b.iter()
        .enumerate()
        .map(|(i, c)| (c ^ (0x5Au32 + i as u32 * 13) as u8) as char)
        .collect()
}

fn pattern() -> Vec<Key> {
    unpack(&P).split(' ').filter_map(Key::from_name).collect()
}

fn lines() -> Vec<String> {
    unpack(&L).lines().map(str::to_owned).collect()
}

/// Phase times in seconds.
const SETTLE_FROM: f64 = 0.8;
const SETTLE_TO: f64 = 3.6;
const HOLD_TO: f64 = 6.4;
const FALL_TO: f64 = 8.2;
const END: f64 = 9.0;

fn seq_id() -> Id {
    Id::new("cv_fx_a")
}
fn start_id() -> Id {
    Id::new("cv_fx_b")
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

fn glyph(a: u32, b: u32) -> char {
    GLYPHS[hash(a, b) as usize % GLYPHS.len()] as char
}

/// The local date the overlay answers on (month, day).
const DAY: (i8, i8) = (12, 4);

fn on_the_day() -> bool {
    let today = jiff::Zoned::now().date();
    (today.month(), today.day()) == DAY
}

/// How many keys of `seq` are now typed in a row.
fn advance(seq: &[Key], at: usize, key: Key) -> usize {
    if seq[at] == key {
        at + 1
    } else if key == seq[0] {
        if at >= 2 && seq[..at].iter().all(|k| *k == seq[0]) {
            at
        } else {
            1
        }
    } else {
        0
    }
}

/// Listens for keys (when `listen`) and paints the running overlay over
/// `canvas`.
pub(crate) fn tick(ui: &Ui, canvas: Rect, listen: bool) {
    let ctx = ui.ctx();
    let now = ui.input(|i| i.time);
    let running = ctx.data(|d| d.get_temp::<f64>(start_id()));
    let (keys, clicked) = ui.input(|i| {
        let keys: Vec<Key> = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(*key),
                _ => None,
            })
            .collect();
        (keys, i.pointer.any_pressed())
    });
    if let Some(start) = running {
        let t = now - start;
        if t >= END || ((!keys.is_empty() || clicked) && t > 0.3) {
            ctx.data_mut(|d| d.remove::<f64>(start_id()));
            ctx.request_repaint();
            return;
        }
        let painter = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::new("cv_fx")))
            .with_clip_rect(canvas);
        paint(&painter, canvas, t as f32);
        ctx.request_repaint();
        return;
    }
    if !listen || keys.is_empty() || !on_the_day() {
        return;
    }
    let seq = pattern();
    let mut at = ctx.data(|d| d.get_temp::<usize>(seq_id())).unwrap_or(0);
    for k in keys {
        at = advance(&seq, at, k);
        if at == seq.len() {
            ctx.data_mut(|d| {
                d.insert_temp(start_id(), now);
                d.insert_temp(seq_id(), 0usize);
            });
            ctx.request_repaint();
            return;
        }
    }
    ctx.data_mut(|d| d.insert_temp(seq_id(), at));
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn green(level: f32, alpha: f32) -> Color32 {
    let l = level.clamp(0.0, 1.0);
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (90.0 + 165.0 * l) as u8;
    let rb = if l > 0.92 { (200.0 * (l - 0.92) / 0.08) as u8 } else { 20 };
    Color32::from_rgba_unmultiplied(rb, g, rb, a)
}

fn paint(painter: &egui::Painter, canvas: Rect, t: f32) {
    let fade_in = smooth(0.0, 0.5, t);
    let fade_out = 1.0 - smooth(FALL_TO as f32, END as f32, t);
    let shown = fade_in * fade_out;
    painter.rect_filled(
        canvas,
        0.0,
        Color32::from_rgba_unmultiplied(0, 8, 0, (225.0 * shown) as u8),
    );

    // Columns.
    let cell = 16.0_f32;
    let font = FontId::monospace(cell * 0.9);
    let cols = (canvas.width() / cell).ceil() as u32 + 1;
    let rows = canvas.height() / cell;
    let trail = 18.0_f32;
    let col_alpha = shown * (1.0 - 0.55 * smooth(SETTLE_TO as f32, HOLD_TO as f32, t));
    for c in 0..cols {
        let speed = 14.0 + 16.0 * unit(c, 1); // rows a second
        let delay = unit(c, 2) * 1.2;
        let period = (rows + trail) / speed + 0.4 + unit(c, 3) * 1.5;
        let x = canvas.left() + c as f32 * cell + cell * 0.5;
        let local = t - delay;
        if local < 0.0 {
            continue;
        }
        let lap = (local / period).floor();
        let head = (local - lap * period) * speed;
        let flicker = (t * 9.0) as u32;
        for k in 0..trail as u32 {
            let row = head - k as f32;
            if row < -1.0 || row > rows + 1.0 {
                continue;
            }
            let r = row.floor();
            let level = if k == 0 { 1.0 } else { 0.8 - 0.75 * (k as f32 / trail) };
            let ch = glyph(c * 7919 + r as u32, flicker / (1 + k % 3));
            painter.text(
                Pos2::new(x, canvas.top() + r * cell + cell * 0.5),
                Align2::CENTER_CENTER,
                ch,
                font.clone(),
                green(level, col_alpha * (1.0 - k as f32 / trail).powf(0.6)),
            );
        }
    }

    let lines = lines();
    let longest = lines.iter().map(|l| l.len()).max().unwrap_or(1) as f32;
    let big = (canvas.width() * 0.8 / longest).clamp(14.0, 64.0).min(canvas.height() * 0.22);
    let big_font = FontId::monospace(big);
    let gap = big * 1.35;
    let top = canvas.center().y - gap * (lines.len() as f32 - 1.0) * 0.5;
    for (li, line) in lines.iter().enumerate() {
        let n = line.chars().count() as f32;
        let y_rest = top + li as f32 * gap;
        for (ci, ch) in line.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let id = (li * 64 + ci) as u32;
            let x = canvas.center().x + (ci as f32 - (n - 1.0) * 0.5) * big * 0.78;
            let land = SETTLE_FROM as f32
                + unit(id, 11) * (SETTLE_TO - SETTLE_FROM - 0.8) as f32;
            let drop = 0.8; // seconds from the top to its place
            let leave = HOLD_TO as f32 + unit(id, 12) * 0.9;
            let (y, settled, alpha) = if t < land - drop {
                continue;
            } else if t < land {
                let f = (t - (land - drop)) / drop;
                (canvas.top() + (y_rest - canvas.top()) * f * f.sqrt(), false, f.sqrt())
            } else if t < leave {
                (y_rest, true, 1.0)
            } else {
                let f = t - leave;
                (y_rest + 0.5 * 2200.0 * f * f, false, 1.0)
            };
            let flash = 1.0 - smooth(land, land + 0.35, t);
            let shown_ch = if settled || t >= leave {
                ch
            } else {
                glyph(id, (t * 14.0) as u32)
            };
            let pos = Pos2::new(x, y);
            if settled {
                painter.text(
                    pos,
                    Align2::CENTER_CENTER,
                    shown_ch,
                    FontId::monospace(big * 1.08),
                    green(0.6, 0.35 * fade_out),
                );
            }
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                shown_ch,
                big_font.clone(),
                green(if settled { 0.9 + 0.1 * flash } else { 1.0 }, alpha * fade_out),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seq: &[Key], keys: &[Key]) -> bool {
        let mut at = 0;
        for k in keys {
            at = advance(seq, at, *k);
            if at == seq.len() {
                return true;
            }
        }
        false
    }

    #[test]
    fn starts_only_when_complete() {
        let seq = pattern();
        assert_eq!(seq.len(), 10);
        assert_eq!(lines().len(), 2);
        assert!(run(&seq, &seq));
        assert!(!run(&seq, &seq[..9]));
        let mut extra = vec![seq[0]];
        extra.extend_from_slice(&seq);
        assert!(run(&seq, &extra));
        let mut noise = vec![Key::X, seq[2]];
        noise.extend_from_slice(&seq);
        assert!(run(&seq, &noise));
        let mut broken = seq.clone();
        broken[4] = seq[5];
        assert!(!run(&seq, &broken));
    }
}
