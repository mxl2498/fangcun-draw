//! Tools > Recolor: every colour of the selected objects turned round
//! the hue circle, made more or less saturated, lighter or darker, or
//! tinted with one colour, each colour keeping its lightness next to the
//! others so the drawing's shading stays (`Command::Recolor`, see
//! `tracedraw_core::recolor`). The change shows on the drawing while the
//! dialog is open; OK keeps it as one undo step, Cancel takes it back.
//! Each colour of the selection is listed with the colour it becomes, so
//! any of them can be swapped for another one by one (#3609).
//! See docs/behavior/recolor.md.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::dialogs::window;
use crate::ui::tips::RichTip;
use egui::{Context, RichText};
use tracedraw_core::recolor::{recolor_document, Recolor};
use tracedraw_core::{Color, Command, ShapeId};

/// The dialog's values.
#[derive(Debug, Clone, PartialEq)]
pub struct RecolorState {
    pub recolor: Recolor,
    /// Tint on, with the colour in `tint_color`.
    pub tint_on: bool,
    pub tint_color: Color,
    /// The objects it works on (the selection when it opened).
    pub shapes: Vec<ShapeId>,
    /// Each colour of those objects and the colour it becomes (the same
    /// colour until one is picked for it).
    pub colors: Vec<(Color, Color)>,
    /// The colours picked in the list, to change together (D#4203).
    pub picked: Vec<bool>,
    /// The colour Replace Picked gives the picked colours.
    pub replace_with: Color,
    /// How close (0 to 100) Pick Similar takes colours to the first one
    /// picked.
    pub similar: f32,
    /// The colour wheel's markers move together, keeping the colours'
    /// harmony (#5582); off, each marker moves its colour alone.
    pub linked: bool,
    /// The harmony rule Apply Harmony turns the colours' hues to.
    pub harmony: crate::palette_gen::Rule,
    /// How many colours Reduce Colors leaves.
    pub reduce_to: usize,
    /// How much of the drawing each colour covers, 0 to 1 of the whole
    /// (#5582, prominent colours); the same order as `colors`.
    pub weights: Vec<f64>,
    /// Colours left out of the recolouring: they keep their colour
    /// whatever the wheel, the harmony or the sliders do (#5582).
    pub excluded: Vec<bool>,
    /// The wheel's radius is brightness instead of saturation.
    pub wheel_brightness: bool,
    /// The wheel drawn in steps (12 hues, 4 rings) instead of smooth.
    pub wheel_segmented: bool,
    /// The colour a double-click on its marker opened for exact editing.
    pub editing: Option<usize>,
    /// Replace Family's colours and how close (CIEDE2000) a colour must
    /// be to `family_from` to go with it (#5583).
    pub family_from: Color,
    pub family_to: Color,
    pub family_tolerance: f32,
    /// How many times Shuffle was pressed (picks the next order).
    pub shuffles: u64,
    /// The marker being dragged on the wheel and its last place (hue,
    /// saturation).
    drag: Option<(usize, f64, f64)>,
    /// What the drawing shows now.
    shown: Option<Recolor>,
}

impl RecolorState {
    pub fn new(shapes: Vec<ShapeId>) -> Self {
        RecolorState {
            recolor: Recolor::default(),
            tint_on: false,
            tint_color: Color::rgb8(30, 110, 220),
            shapes,
            colors: Vec::new(),
            picked: Vec::new(),
            replace_with: Color::rgb8(220, 40, 40),
            similar: 15.0,
            linked: true,
            harmony: crate::palette_gen::Rule::Complementary,
            reduce_to: 3,
            weights: Vec::new(),
            excluded: Vec::new(),
            wheel_brightness: false,
            wheel_segmented: false,
            editing: None,
            family_from: Color::rgb8(200, 30, 30),
            family_to: Color::rgb8(30, 90, 200),
            family_tolerance: 25.0,
            shuffles: 0,
            drag: None,
            shown: None,
        }
    }

    /// What the values ask for.
    pub fn asked(&self) -> Recolor {
        Recolor {
            tint: self.tint_on.then_some(self.tint_color),
            swaps: self
                .colors
                .iter()
                .enumerate()
                .filter_map(|(i, (from, to))| {
                    if self.is_excluded(i) {
                        // Left out: kept as it is, whatever the sliders do.
                        Some((*from, *from))
                    } else {
                        (from != to).then_some((*from, *to))
                    }
                })
                .collect(),
            ..self.recolor.clone()
        }
    }
}

impl RecolorState {
    /// Whether colour `i` is left out of the recolouring.
    pub fn is_excluded(&self, i: usize) -> bool {
        self.excluded.get(i).copied().unwrap_or(false)
    }

    /// Leave colour `i` out (it goes back to its own colour) or take it in
    /// again (#5582).
    pub fn toggle_excluded(&mut self, i: usize) {
        if i >= self.colors.len() {
            return;
        }
        self.excluded.resize(self.colors.len(), false);
        self.excluded[i] = !self.excluded[i];
        if self.excluded[i] {
            self.colors[i].1 = self.colors[i].0;
        }
    }

    /// The colours in order of how much of the drawing they cover, the
    /// most first (#5582, prominent colours); picks, weights and left-out
    /// marks move with them.
    pub fn order_by_use(&mut self) {
        let n = self.colors.len();
        self.weights.resize(n, 0.0);
        self.picked.resize(n, false);
        self.excluded.resize(n, false);
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|a, b| self.weights[*b].total_cmp(&self.weights[*a]));
        self.colors = order.iter().map(|&i| self.colors[i]).collect();
        self.weights = order.iter().map(|&i| self.weights[i]).collect();
        self.picked = order.iter().map(|&i| self.picked[i]).collect();
        self.excluded = order.iter().map(|&i| self.excluded[i]).collect();
        self.editing = None;
    }

    /// Every picked colour becomes `to` (D#4203).
    pub fn replace_picked(&mut self, to: Color) {
        for (i, (_, t)) in self.colors.iter_mut().enumerate() {
            if self.picked.get(i).copied().unwrap_or(false)
                && !self.excluded.get(i).copied().unwrap_or(false)
            {
                *t = to;
            }
        }
    }

    /// Pick every colour within `similar` (0 to 100, as far as black is
    /// from white) of the first one picked, or of the first colour.
    pub fn pick_similar(&mut self) {
        self.picked.resize(self.colors.len(), false);
        let Some(first) = self
            .picked
            .iter()
            .position(|p| *p)
            .or((!self.colors.is_empty()).then_some(0))
        else {
            return;
        };
        let rgb = |c: Color| c.to_rgb_f32();
        let base = rgb(self.colors[first].0);
        let reach = self.similar.clamp(0.0, 100.0) / 100.0 * 3f32.sqrt();
        for (i, (c, _)) in self.colors.iter().enumerate() {
            let v = rgb(*c);
            let d = ((v[0] - base[0]).powi(2) + (v[1] - base[1]).powi(2) + (v[2] - base[2]).powi(2)).sqrt();
            if d <= reach + 1e-6 {
                self.picked[i] = true;
            }
        }
    }
}

impl RecolorState {
    /// The colour the wheel's harmony goes from: the first picked, else
    /// the first colour.
    pub fn base_index(&self) -> usize {
        self.picked.iter().position(|p| *p).unwrap_or(0)
    }

    /// Marker `i` dragged on the wheel to hue `h` and saturation `s`
    /// (#5582): its colour takes them, keeping its lightness; linked,
    /// every colour turns by the same hue and its saturation scales
    /// alike, so the colours keep their harmony.
    pub fn move_marker(&mut self, i: usize, h: f64, s: f64) {
        use crate::palette_gen::{from_hsl, to_hsl};
        if self.is_excluded(i) {
            return;
        }
        if self.wheel_brightness {
            self.move_marker_brightness(i, h, s);
            return;
        }
        let Some(&(_, to)) = self.colors.get(i) else { return };
        let (h0, s0, _) = to_hsl(to);
        let s = s.clamp(0.0, 1.0);
        if !self.linked {
            let (_, _, l) = to_hsl(to);
            self.colors[i].1 = from_hsl(h, s, l);
            return;
        }
        let dh = h - h0;
        let ratio = if s0 > 1e-3 { s / s0 } else { 1.0 };
        let excluded = self.excluded.clone();
        for (k, (_, t)) in self.colors.iter_mut().enumerate() {
            if excluded.get(k).copied().unwrap_or(false) {
                continue;
            }
            let (hk, sk, lk) = to_hsl(*t);
            let sk2 = if k == i { s } else { (sk * ratio).clamp(0.0, 1.0) };
            *t = from_hsl(hk + dh, sk2, lk);
        }
    }

    /// Marker `i` dragged to hue `h` and brightness `v` on the
    /// brightness wheel (#5582): its colour takes them, keeping its
    /// saturation; linked, every colour turns by the same hue and its
    /// brightness scales alike.
    fn move_marker_brightness(&mut self, i: usize, h: f64, v: f64) {
        let Some(&(_, to)) = self.colors.get(i) else { return };
        let (h0, s0, v0) = to.to_hsb();
        let v = v.clamp(0.0, 1.0);
        if !self.linked {
            self.colors[i].1 = Color::from_hsb(h, s0, v);
            return;
        }
        let dh = h - h0;
        let ratio = if v0 > 1e-3 { v / v0 } else { 1.0 };
        for k in 0..self.colors.len() {
            if self.is_excluded(k) {
                continue;
            }
            let (hk, sk, vk) = self.colors[k].1.to_hsb();
            let vk2 = if k == i { v } else { (vk * ratio).clamp(0.0, 1.0) };
            self.colors[k].1 = Color::from_hsb((hk + dh).rem_euclid(360.0), sk, vk2);
        }
    }

    /// Apply Harmony (#5582): the colours' hues turned to the rule's,
    /// from the base colour's hue, each keeping its saturation and
    /// lightness so the shading stays. Greys stay grey.
    pub fn apply_harmony(&mut self) {
        use crate::palette_gen::{from_hsl, to_hsl};
        if self.colors.is_empty() {
            return;
        }
        let base = self.base_index().min(self.colors.len() - 1);
        let (hb, _, _) = to_hsl(self.colors[base].1);
        let hues = self.harmony.hues();
        // The colours by how far round the wheel they are from the base,
        // so neighbours keep to one hue of the rule.
        let mut order: Vec<usize> = (0..self.colors.len()).collect();
        order.sort_by(|a, b| {
            let d = |k: usize| (to_hsl(self.colors[k].1).0 - hb).rem_euclid(360.0);
            d(*a).total_cmp(&d(*b))
        });
        let n = order.len();
        for (rank, k) in order.into_iter().enumerate() {
            let (_, sk, lk) = to_hsl(self.colors[k].1);
            if sk < 0.02 || self.is_excluded(k) {
                continue;
            }
            let slot = (rank * hues.len() / n.max(1)).min(hues.len() - 1);
            let h = if k == base { hb } else { hb + hues[slot] };
            self.colors[k].1 = from_hsl(h, sk, lk);
        }
    }

    /// Reduce Colors (#5582): the colours become at most `n`, the two
    /// closest (as the eye sees them) merged again and again into the
    /// one used first.
    pub fn reduce_colors(&mut self, n: usize) {
        let n = n.max(1);
        loop {
            let mut distinct: Vec<Color> = Vec::new();
            for (k, (_, t)) in self.colors.iter().enumerate() {
                if !self.is_excluded(k) && !distinct.contains(t) {
                    distinct.push(*t);
                }
            }
            if distinct.len() <= n {
                return;
            }
            let mut best = (0, 1, f32::INFINITY);
            for a in 0..distinct.len() {
                for b in a + 1..distinct.len() {
                    let d = distinct[a].delta_e2000(distinct[b]);
                    if d < best.2 {
                        best = (a, b, d);
                    }
                }
            }
            // The colour covering more of the drawing stays.
            let used = |c: Color| -> f64 {
                self.colors
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, t))| *t == c)
                    .map(|(k, _)| self.weights.get(k).copied().unwrap_or(0.0))
                    .sum()
            };
            let (mut keep, mut gone) = (distinct[best.0], distinct[best.1]);
            if used(gone) > used(keep) {
                std::mem::swap(&mut keep, &mut gone);
            }
            let excluded = self.excluded.clone();
            for (k, (_, t)) in self.colors.iter_mut().enumerate() {
                if *t == gone && !excluded.get(k).copied().unwrap_or(false) {
                    *t = keep;
                }
            }
        }
    }
}

/// One colour moved along with a family (#5583, smart replacement):
/// `c` keeps how it differs from `from` (lightness, chroma ratio, hue
/// turn, in OKLCh) but around `to`, so the shading of the family stays.
pub fn family_shift(c: Color, from: Color, to: Color) -> Color {
    let lch = |c: Color| {
        let [l, a, b] = c.to_oklab();
        (l, (a * a + b * b).sqrt(), b.atan2(a))
    };
    let (lc, cc, hc) = lch(c);
    let (lf, cf, hf) = lch(from);
    let (lt, ct, ht) = lch(to);
    let l = (lt + (lc - lf)).clamp(0.0, 1.0);
    let chroma = if cf > 0.02 { cc * ct / cf } else { ct };
    let chroma = chroma.clamp(0.0, 0.4);
    let h = ht + (hc - hf);
    Color::from_oklab([l, chroma * h.cos(), chroma * h.sin()])
}

impl RecolorState {
    /// Replace Family (#5583, smart replacement): every colour that is
    /// within `tolerance` (CIEDE2000) of `from` becomes the same shade of
    /// `to` that it was of `from`; left-out colours stay. How many
    /// colours took it.
    pub fn replace_family(&mut self, from: Color, to: Color, tolerance: f32) -> usize {
        let mut n = 0;
        for k in 0..self.colors.len() {
            if self.is_excluded(k) {
                continue;
            }
            let orig = self.colors[k].0;
            if orig.delta_e2000(from) <= tolerance {
                self.colors[k].1 = family_shift(orig, from, to);
                n += 1;
            }
        }
        n
    }

    /// Map to Palette (#5582, #5583 colour transfer): the colours, from
    /// darkest to lightest, take the palette's colours from darkest to
    /// lightest (each its share of the palette), so light parts stay
    /// light and dark parts dark.
    pub fn map_to_palette(&mut self, palette: &[Color]) {
        if palette.is_empty() {
            return;
        }
        let lum = |c: Color| c.to_oklab()[0];
        let mut pal: Vec<Color> = palette.to_vec();
        pal.sort_by(|a, b| lum(*a).total_cmp(&lum(*b)));
        let mut idx: Vec<usize> = (0..self.colors.len()).filter(|k| !self.is_excluded(*k)).collect();
        idx.sort_by(|a, b| lum(self.colors[*a].0).total_cmp(&lum(self.colors[*b].0)));
        let n = idx.len();
        for (rank, k) in idx.into_iter().enumerate() {
            let slot = if n <= 1 { pal.len() / 2 } else { rank * (pal.len() - 1) / (n - 1) };
            self.colors[k].1 = pal[slot.min(pal.len() - 1)];
        }
    }

    /// Shuffle (#5582, random recolouring): the new colours of the
    /// colours taken in change places among them; `seed` picks the order.
    pub fn shuffle(&mut self, seed: u64) {
        let idx: Vec<usize> = (0..self.colors.len()).filter(|k| !self.is_excluded(*k)).collect();
        if idx.len() < 2 {
            return;
        }
        let mut targets: Vec<Color> = idx.iter().map(|&k| self.colors[k].1).collect();
        let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
        for i in (1..targets.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let j = (x % (i as u64 + 1)) as usize;
            targets.swap(i, j);
        }
        // Never the same order back: a shuffle that changed nothing turns
        // the list by one.
        if idx.iter().zip(&targets).all(|(&k, t)| self.colors[k].1 == *t) {
            targets.rotate_left(1);
        }
        for (k, t) in idx.into_iter().zip(targets) {
            self.colors[k].1 = t;
        }
    }

    /// Invert (#5582): each new colour becomes its opposite in RGB.
    pub fn invert_targets(&mut self) {
        for k in 0..self.colors.len() {
            if !self.is_excluded(k) {
                let [r, g, b] = self.colors[k].1.to_rgb_f32();
                self.colors[k].1 = Color::Rgb { r: 1.0 - r, g: 1.0 - g, b: 1.0 - b };
            }
        }
    }

    /// Leave black, white and the greys out of the recolouring (#5582,
    /// preserve neutrals).
    pub fn leave_neutrals_out(&mut self) {
        self.excluded.resize(self.colors.len(), false);
        for k in 0..self.colors.len() {
            let [_, a, b] = self.colors[k].0.to_oklab();
            if (a * a + b * b).sqrt() < 0.02 && !self.excluded[k] {
                self.excluded[k] = true;
                self.colors[k].1 = self.colors[k].0;
            }
        }
    }
}

/// The colour wheel (#5582): hue round it, saturation out from the
/// middle, a marker on each colour as it will be (the base colour's
/// larger); a drag on a marker moves its colour, linked colours moving
/// with it. True when a colour changed.
fn color_wheel(ui: &mut egui::Ui, st: &mut RecolorState, size: f32) -> bool {
    use crate::palette_gen::to_hsl;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let c = rect.center();
    let r = size / 2.0 - 6.0;
    let painter = ui.painter_at(rect.expand(2.0));
    // The wheel: rings of segments, each its hue and saturation, at the
    // middle lightness.
    let mut mesh = egui::Mesh::default();
    // Smooth: many thin rings; in steps: 12 hues, 4 rings, with gaps.
    let (rings, segs) = if st.wheel_segmented { (4, 12) } else { (8, 48) };
    let bright = st.wheel_brightness;
    let col = |h: f64, s: f64| {
        let c = if bright {
            Color::from_hsb(h, 1.0, s)
        } else {
            crate::palette_gen::from_hsl(h, s, 0.5)
        };
        let [cr, cg, cb] = c.to_rgb8();
        egui::Color32::from_rgb(cr, cg, cb)
    };
    let at = |h: f64, s: f64| {
        let a = (h as f32).to_radians();
        egui::pos2(c.x + a.cos() * r * s as f32, c.y - a.sin() * r * s as f32)
    };
    let gap = if st.wheel_segmented { 0.02 } else { 0.0 };
    for ring in 0..rings {
        let (s0, s1) = (ring as f64 / rings as f64, (ring + 1) as f64 / rings as f64);
        for seg in 0..segs {
            let (h0, h1) = (seg as f64 * 360.0 / segs as f64, (seg + 1) as f64 * 360.0 / segs as f64);
            // In steps each cell is one flat colour, its middle's.
            let mid = ((h0 + h1) / 2.0, (s0 + s1) / 2.0);
            let base = mesh.vertices.len() as u32;
            let (hg, sg) = (gap * 360.0 / segs as f64 * 4.0, gap);
            for (h, s) in [(h0 + hg, s0 + sg), (h1 - hg, s0 + sg), (h1 - hg, s1 - sg), (h0 + hg, s1 - sg)] {
                let shade = if st.wheel_segmented { col(mid.0, mid.1) } else { col(h, s) };
                mesh.colored_vertex(at(h, s.max(0.0)), shade);
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.circle_stroke(c, r, egui::Stroke::new(1.0, crate::theme::Tokens::control_border()));
    let base = st.base_index();
    let marks: Vec<(egui::Pos2, f64, f64)> = st
        .colors
        .iter()
        .map(|(_, t)| {
            let (h, s) = if bright {
                let (h, _, v) = t.to_hsb();
                (h, v)
            } else {
                let (h, s, _) = to_hsl(*t);
                (h, s)
            };
            (at(h, s), h, s)
        })
        .collect();
    // Linked colours: a line from the middle to each.
    if st.linked {
        for (k, (p, _, _)) in marks.iter().enumerate() {
            if st.is_excluded(k) {
                continue;
            }
            painter.line_segment([c, *p], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(170)));
        }
    }
    let to_hs = |p: egui::Pos2| {
        let v = p - c;
        let h = f64::from((-v.y).atan2(v.x).to_degrees()).rem_euclid(360.0);
        let s = f64::from(v.length() / r).clamp(0.0, 1.0);
        (h, s)
    };
    let mut changed = false;
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            st.drag = marks
                .iter()
                .enumerate()
                .map(|(i, (m, h, s))| (i, m.distance(p), *h, *s))
                .filter(|(_, d, _, _)| *d <= 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _, h, s)| (i, h, s));
        }
    }
    if let (Some((i, _, _)), Some(p)) = (st.drag, resp.interact_pointer_pos()) {
        if resp.dragged() {
            let (h, s) = to_hs(p);
            st.move_marker(i, h, s);
            st.drag = Some((i, h, s));
            changed = true;
        }
    }
    if resp.drag_stopped() {
        st.drag = None;
    }
    // A click on a marker makes its colour the base (the one harmony and
    // linked moves go from); a double-click opens it for exact values.
    let near = |p: egui::Pos2| {
        marks
            .iter()
            .enumerate()
            .map(|(i, (m, _, _))| (i, m.distance(p)))
            .filter(|(_, d)| *d <= 10.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    if resp.double_clicked() {
        if let Some(i) = resp.interact_pointer_pos().and_then(near) {
            st.editing = Some(i);
        }
    } else if resp.clicked() {
        if let Some(i) = resp.interact_pointer_pos().and_then(near) {
            st.picked = (0..st.colors.len()).map(|k| k == i).collect();
        }
    }
    for (i, ((p, _, _), (_, t))) in marks.iter().zip(&st.colors).enumerate() {
        if st.is_excluded(i) {
            // Left out: a hollow grey ring.
            painter.circle_stroke(*p, 4.5, egui::Stroke::new(1.5, egui::Color32::GRAY));
            continue;
        }
        let [cr, cg, cb] = t.to_rgb8();
        let rad = if i == base { 7.5 } else { 5.5 };
        painter.circle(
            *p,
            rad,
            egui::Color32::from_rgb(cr, cg, cb),
            egui::Stroke::new(if i == base { 2.5 } else { 1.5 }, egui::Color32::WHITE),
        );
        painter.circle_stroke(*p, rad + 1.0, egui::Stroke::new(1.0, egui::Color32::BLACK));
    }
    let _ = resp.rich_tip(crate::ui::tips::pair("recolor.wheel", "recolor.wheel_desc"));
    changed
}

/// Every colour of `shapes` (and what they hold), each once, in the order
/// met; registration colour left out.
pub fn colors_of(doc: &tracedraw_core::Document, shapes: &[ShapeId]) -> Vec<Color> {
    let seen = std::cell::RefCell::new(Vec::<Color>::new());
    for id in shapes {
        if let Some(s) = doc.find_shape(*id) {
            let mut s = s.clone();
            tracedraw_core::color_convert::map_shape_colors(&mut s, &|c| {
                let mut seen = seen.borrow_mut();
                if !matches!(c, Color::Registration) && !seen.contains(&c) {
                    seen.push(c);
                }
                c
            });
        }
    }
    seen.into_inner()
}

/// How much of the drawing each colour of `colors` covers, 0 to 1 of
/// the whole (#5582): a fill counts its object's area (a gradient shares
/// it among its colours), an outline its length times its width.
pub fn color_use(
    doc: &tracedraw_core::Document,
    shapes: &[ShapeId],
    colors: &[Color],
) -> Vec<f64> {
    use tracedraw_core::{Shape, ShapeKind};
    fn walk(s: &Shape, colors: &[Color], out: &mut [f64]) {
        match &s.kind {
            ShapeKind::Group { children } => {
                children.iter().for_each(|c| walk(c, colors, out));
                return;
            }
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, colors, out);
                contents.iter().for_each(|c| walk(c, colors, out));
                return;
            }
            _ => {}
        }
        let b = s.own_visual_bounds();
        let (w, h) = (b.width().abs(), b.height().abs());
        if !(w.is_finite() && h.is_finite()) {
            return;
        }
        let fill = tracedraw_core::select_same::fill_colors(&s.fill, true);
        let share = w * h / fill.len().max(1) as f64;
        let mut add = |c: Color, v: f64| {
            if let Some(k) = colors.iter().position(|x| *x == c) {
                out[k] += v;
            }
        };
        for c in fill {
            add(c, share);
        }
        if let Some(st) = &s.stroke {
            add(st.color, 2.0 * (w + h) * st.width.max(0.0));
        }
    }
    let mut out = vec![0.0; colors.len()];
    for id in shapes {
        if let Some(s) = doc.find_shape(*id) {
            walk(s, colors, &mut out);
        }
    }
    let total: f64 = out.iter().sum();
    if total > 0.0 {
        out.iter_mut().for_each(|v| *v /= total);
    }
    out
}

impl App {
    /// Tools > Recolor: its dialog, for the selected objects.
    pub fn recolor_dialog(&mut self) {
        if self.selection.is_empty() {
            self.status = tr("recolor.nothing_selected");
            return;
        }
        let mut st = RecolorState::new(self.selection.clone());
        let colors = colors_of(self.doc(), &st.shapes);
        st.weights = color_use(self.doc(), &st.shapes, &colors);
        st.colors = colors.into_iter().map(|c| (c, c)).collect();
        // The most used colours first (#5582, prominent colours).
        st.order_by_use();
        self.dialog = crate::ui::dialogs::Dialog::Recolor(st);
    }

    /// Recolour `shapes` by `r` as one undo step; the status line says how
    /// many colours changed. False when none did.
    pub fn recolor_shapes(&mut self, shapes: Vec<ShapeId>, r: Recolor) -> bool {
        if shapes.is_empty() || r.is_identity() {
            return false;
        }
        // How many colours change, on a copy (the drawing's data is shared).
        let mut copy = self.doc().clone();
        let n = recolor_document(&mut copy, &shapes, &r);
        if n == 0 {
            self.status = tr("recolor.none");
            return false;
        }
        self.run(Command::Recolor { shapes, recolor: r });
        self.status = trf("recolor.done", &[("n", &n.to_string())]);
        true
    }

    /// Show the dialog's values on the drawing: taken back and made anew
    /// only when a value changes.
    pub fn preview_recolor(&mut self, st: &mut RecolorState) {
        let now = st.asked();
        if st.shown.as_ref() == Some(&now) && self.recolor_preview != now.is_identity() {
            return;
        }
        self.end_recolor_preview();
        if !now.is_identity() {
            self.engine.begin_preview();
            self.recolor_preview = true;
            let _ = self.engine.run(&Command::Recolor {
                shapes: st.shapes.clone(),
                recolor: now.clone(),
            });
        }
        st.shown = Some(now);
    }

    /// Take back what the Recolor dialog shows on the drawing.
    pub fn end_recolor_preview(&mut self) {
        if std::mem::take(&mut self.recolor_preview) {
            self.engine.withdraw_preview();
        }
    }
}

/// The space between a colour of the selection, the ">" and the colour
/// it becomes, in the Recolor dialog's list.
const PAIR_GAP: f32 = 2.0;

/// The size of one entry of the Recolor dialog's list of colours: the
/// colour's swatch ([`color_chip`]), ">" and the colour button it becomes
/// (#6006).
fn recolor_pair_size(ui: &egui::Ui) -> egui::Vec2 {
    let arrow = egui::WidgetText::from(">")
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body)
        .size();
    let h = ui.spacing().interact_size.y.max(arrow.y).max(18.0);
    egui::vec2(18.0 + PAIR_GAP + arrow.x + PAIR_GAP + 40.0, h)
}

/// A swatch of `c` (not clickable), with its values as the tip.
fn color_chip(ui: &mut egui::Ui, c: Color) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(18.0, 18.0), egui::Sense::click());
    let [r, g, b] = c.to_rgb8();
    ui.painter()
        .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, crate::theme::Tokens::control_border()),
        egui::StrokeKind::Inside,
    );
    resp.on_hover_text(crate::ui::palette::swatch_tip("", c))
}

/// A slider row: label, slider, value.
fn slider(ui: &mut egui::Ui, key: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.label(tr(key));
    ui.add(
        egui::Slider::new(v, range)
            .step_by(1.0)
            .suffix(if key == "recolor.hue" { "°" } else { "%" }),
    );
    ui.end_row();
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut RecolorState, close: &mut bool) {
    let mut help = false;
    let mut ok = false;
    let mut reset = false;
    window(ctx, tr("recolor.title")).show(ctx, |ui| {
        ui.set_width(400.0);
        egui::Grid::new("recolor_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut st.tint_on, tr("recolor.tint"));
                });
                ui.add_enabled_ui(st.tint_on, |ui| {
                    crate::ui::color_picker::color_button(ui, &mut st.tint_color);
                });
                ui.end_row();
                slider(ui, "recolor.hue", &mut st.recolor.hue, -180.0..=180.0);
                slider(
                    ui,
                    "recolor.saturation",
                    &mut st.recolor.saturation,
                    -100.0..=100.0,
                );
                slider(
                    ui,
                    "recolor.lightness",
                    &mut st.recolor.lightness,
                    -100.0..=100.0,
                );
            });
        // The colours on a wheel, harmony and reduction (#5582).
        if !st.colors.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                color_wheel(ui, st, 170.0);
                ui.vertical(|ui| {
                    ui.toggle_value(&mut st.linked, tr("recolor.link"))
                        .rich_tip(crate::ui::tips::pair("recolor.link", "recolor.link_desc"));
                    // What the wheel shows (#5582): saturation or
                    // brightness out from the middle, smooth or in steps.
                    ui.horizontal(|ui| {
                        ui.toggle_value(&mut st.wheel_brightness, tr("recolor.wheel_brightness"))
                            .rich_tip(crate::ui::tips::pair("recolor.wheel_brightness", "recolor.wheel_brightness_desc"));
                        ui.toggle_value(&mut st.wheel_segmented, tr("recolor.wheel_segmented"))
                            .rich_tip(crate::ui::tips::pair("recolor.wheel_segmented", "recolor.wheel_segmented_desc"));
                    });
                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("recolor_harmony")
                        .selected_text(tr(st.harmony.key()))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for r in crate::palette_gen::Rule::ALL {
                                ui.selectable_value(&mut st.harmony, r, tr(r.key()));
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::pair("recolor.harmony", "recolor.harmony_desc"));
                    if ui
                        .ibutton("recolor.apply_harmony")
                        .rich_tip(crate::ui::tips::pair("recolor.apply_harmony", "recolor.harmony_desc"))
                        .clicked()
                    {
                        st.apply_harmony();
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let mut n = st.reduce_to as f64;
                        if ui
                            .add(crate::ui::field::NumField::new(&mut n).range(1.0..=64.0).max_decimals(0).width(44.0))
                            .rich_tip(crate::ui::tips::pair("recolor.reduce", "recolor.reduce_desc"))
                            .changed()
                        {
                            st.reduce_to = n as usize;
                        }
                        if ui
                            .ibutton("recolor.reduce")
                            .rich_tip(crate::ui::tips::pair("recolor.reduce", "recolor.reduce_desc"))
                            .clicked()
                        {
                            st.reduce_colors(st.reduce_to);
                        }
                    });
                });
            });
            // The colour a double-click on its marker opened.
            if let Some(i) = st.editing.filter(|i| *i < st.colors.len()) {
                ui.horizontal(|ui| {
                    ui.label(tr("recolor.editing"));
                    color_chip(ui, st.colors[i].0);
                    ui.label(">");
                    crate::ui::color_picker::color_button(ui, &mut st.colors[i].1);
                    if ui.small_button("×").on_hover_text(tr("recolor.editing_done")).clicked() {
                        st.editing = None;
                    }
                });
            }
        }
        // Each colour of the selection and the one it becomes (#3609).
        if !st.colors.is_empty() {
            ui.add_space(6.0);
            ui.strong(tr("recolor.colors"));
            st.picked.resize(st.colors.len(), false);
            st.excluded.resize(st.colors.len(), false);
            let mut toggle_out: Vec<usize> = Vec::new();
            egui::ScrollArea::vertical()
                .max_height(150.0)
                .show(ui, |ui| {
                    // Each pair laid out at its known size, so that the
                    // row wraps at the dialog's width: a pair placed as a
                    // row of its own size unknown beforehand never
                    // wrapped, and many colours pushed the dialog past
                    // the screen's edge (#6006).
                    let pair = recolor_pair_size(ui);
                    ui.horizontal_wrapped(|ui| {
                        for (i, (from, to)) in st.colors.iter_mut().enumerate() {
                            ui.allocate_ui_with_layout(pair, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.push_id(("recolor_swap", i), |ui| {
                                    ui.spacing_mut().item_spacing.x = PAIR_GAP;
                                    // A click on the colour picks it to
                                    // change with others (D#4203).
                                    let picked = &mut st.picked[i];
                                    let used = st.weights.get(i).copied().unwrap_or(0.0);
                                    let left_out = st.excluded.get(i).copied().unwrap_or(false);
                                    let r = color_chip(ui, *from).on_hover_text(trf(
                                        "recolor.use_share",
                                        &[("n", &format!("{:.0}", used * 100.0))],
                                    ));
                                    if r.clicked() {
                                        *picked = !*picked;
                                    }
                                    // A right click leaves the colour out
                                    // of the recolouring, or takes it in
                                    // again (#5582).
                                    if r.secondary_clicked() {
                                        toggle_out.push(i);
                                    }
                                    if left_out {
                                        ui.painter().line_segment(
                                            [r.rect.left_bottom(), r.rect.right_top()],
                                            egui::Stroke::new(2.0, egui::Color32::RED),
                                        );
                                    }
                                    if *picked {
                                        ui.painter().rect_stroke(
                                            r.rect.expand(2.0),
                                            3.0,
                                            egui::Stroke::new(2.0, crate::theme::Tokens::ACCENT),
                                            egui::StrokeKind::Outside,
                                        );
                                    }
                                    ui.label(">");
                                    crate::ui::color_picker::color_button(ui, to);
                                });
                            });
                        }
                    });
                });
            for i in toggle_out {
                st.toggle_excluded(i);
            }
            ui.label(RichText::new(tr("recolor.colors_note")).weak());
            // Several colours at once (D#4203): pick them (a click on
            // each, all, or those close to the first), then give them all
            // one colour.
            ui.horizontal_wrapped(|ui| {
                if ui.ibutton("recolor.pick_all").clicked() {
                    st.picked.iter_mut().for_each(|p| *p = true);
                }
                if ui.ibutton("recolor.pick_none").clicked() {
                    st.picked.iter_mut().for_each(|p| *p = false);
                }
                if ui
                    .ibutton("recolor.by_use")
                    .rich_tip(crate::ui::tips::pair("recolor.by_use", "recolor.by_use_desc"))
                    .clicked()
                {
                    st.order_by_use();
                }
                if ui
                    .ibutton("recolor.pick_similar")
                    .on_hover_text(tr("recolor.pick_similar_tip"))
                    .clicked()
                {
                    st.pick_similar();
                }
                ui.add(
                    egui::Slider::new(&mut st.similar, 0.0..=100.0)
                        .suffix(" %")
                        .fixed_decimals(0),
                );
            });
            let any = st.picked.iter().any(|p| *p);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(any, |ui| {
                    let mut to = st.replace_with;
                    crate::ui::color_picker::color_button(ui, &mut to);
                    st.replace_with = to;
                    if ui.ibutton("recolor.replace_picked").clicked() {
                        st.replace_picked(to);
                    }
                });
            });
            // Smart replacement (#5583): a whole colour family to another,
            // its shades kept.
            ui.horizontal(|ui| {
                ui.label(tr("recolor.family"));
                crate::ui::color_picker::color_button(ui, &mut st.family_from);
                ui.label(">");
                crate::ui::color_picker::color_button(ui, &mut st.family_to);
                ui.add(
                    egui::Slider::new(&mut st.family_tolerance, 1.0..=60.0)
                        .fixed_decimals(0),
                )
                .rich_tip(crate::ui::tips::pair("recolor.family_tolerance", "recolor.family_tolerance_desc"));
                if ui
                    .ibutton("recolor.replace_family")
                    .rich_tip(crate::ui::tips::pair("recolor.replace_family", "recolor.replace_family_desc"))
                    .clicked()
                {
                    let (f, t, tol) = (st.family_from, st.family_to, st.family_tolerance);
                    st.replace_family(f, t, tol);
                }
            });
            // Palette transfer, random order, inverse and neutrals kept
            // (#5582).
            ui.horizontal_wrapped(|ui| {
                let palette = app.palette_gen.colors.clone();
                if ui
                    .add_enabled(!palette.is_empty(), crate::ui::btn_icons::Ib::new("recolor.map_palette"))
                    .rich_tip(crate::ui::tips::pair("recolor.map_palette", "recolor.map_palette_desc"))
                    .clicked()
                {
                    st.map_to_palette(&palette);
                }
                if ui
                    .ibutton("recolor.shuffle")
                    .rich_tip(crate::ui::tips::pair("recolor.shuffle", "recolor.shuffle_desc"))
                    .clicked()
                {
                    st.shuffles += 1;
                    let seed = st.shuffles;
                    st.shuffle(seed);
                }
                if ui
                    .ibutton("recolor.invert")
                    .rich_tip(crate::ui::tips::pair("recolor.invert", "recolor.invert_desc"))
                    .clicked()
                {
                    st.invert_targets();
                }
                if ui
                    .ibutton("recolor.keep_neutrals")
                    .rich_tip(crate::ui::tips::pair("recolor.keep_neutrals", "recolor.keep_neutrals_desc"))
                    .clicked()
                {
                    st.leave_neutrals_out();
                }
            });
        }
        ui.add_space(4.0);
        ui.checkbox(&mut st.recolor.spots, tr("recolor.spots"));
        ui.add_space(4.0);
        ui.label(RichText::new(tr("recolor.note")).weak());
        ui.add_space(4.0);
        reset = ui.ibutton("recolor.reset").clicked();
        let (o, h) = crate::ui::dialogs::help_ok_cancel(ui, close);
        ok = o;
        help = h;
    });
    if reset {
        st.recolor = Recolor {
            spots: st.recolor.spots,
            ..Recolor::default()
        };
        st.tint_on = false;
        for (from, to) in st.colors.iter_mut() {
            *to = *from;
        }
        st.excluded.iter_mut().for_each(|e| *e = false);
    }
    if help {
        app.open_dialog_help();
    }
    if ok {
        app.end_recolor_preview();
        let shapes = st.shapes.clone();
        app.recolor_shapes(shapes, st.asked());
    } else if *close {
        app.end_recolor_preview();
    } else {
        app.preview_recolor(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::dialogs::Dialog;
    use tracedraw_core::{Fill, ShapeKind};

    fn rect(app: &mut App, c: Color) -> ShapeId {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(c),
        });
        id
    }

    fn fill_of(app: &App, id: ShapeId) -> Option<Fill> {
        app.doc().find_shape(id).map(|s| s.fill.clone())
    }

    /// The width of the Recolor dialog opened on `n` objects of as many
    /// colours, on a 1920 x 1040 window.
    fn dialog_width(n: usize) -> f32 {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let ids: Vec<ShapeId> = (0..n)
            .map(|i| rect(&mut app, Color::rgb8((i * 4) as u8, (255 - i * 3) as u8, (i * 7 % 255) as u8)))
            .collect();
        app.select(ids);
        app.recolor_dialog();
        let id = egui::Id::new(("chrome_dialog", tr("recolor.title")));
        let mut width = 0.0;
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1040.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(&mut app, ui));
            out.textures_delta.clear();
            width = ctx.memory(|m| m.area_rect(id)).expect("the dialog").width();
        }
        width
    }

    /// #6006: many colours in the selection wrap into rows; the dialog
    /// keeps the width it has with two (a row that never wrapped made it
    /// 4800 px wide with 60 colours, past the screen).
    #[test]
    fn many_colours_wrap_and_keep_the_dialog_on_the_screen() {
        let two = dialog_width(2);
        let many = dialog_width(60);
        assert!(many <= two + 1.0, "{many} vs {two}");
        assert!(many < 1000.0, "{many}");
    }

    /// The dialog shows the change while open, Cancel takes it back with
    /// no step left, OK keeps it as one step that Undo takes back.
    #[test]
    fn preview_cancel_and_ok_as_one_step() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let a = rect(&mut app, red);
        let b = rect(&mut app, red);
        app.select(vec![a]);
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        let steps = app.engine.history_labels().0.len();
        st.recolor.hue = 120.0;
        app.preview_recolor(&mut st);
        assert_ne!(fill_of(&app, a), Some(Fill::Solid(red)), "shown");
        assert_eq!(
            fill_of(&app, b),
            Some(Fill::Solid(red)),
            "only the selection"
        );
        app.end_recolor_preview();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)), "cancel");
        assert_eq!(app.engine.history_labels().0.len(), steps);
        st.shown = None;
        app.preview_recolor(&mut st);
        app.end_recolor_preview();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        let turned = fill_of(&app, a);
        assert_ne!(turned, Some(Fill::Solid(red)));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        app.undo();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)));
    }

    /// D#4203: several colours picked (close reds by Pick Similar) all
    /// take one colour at once; the far one stays.
    #[test]
    fn several_picked_colours_take_one_colour() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let red2 = Color::rgb8(210, 50, 45);
        let blue = Color::rgb8(40, 40, 200);
        let ids = vec![rect(&mut app, red), rect(&mut app, red2), rect(&mut app, blue)];
        app.select(ids.clone());
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        let at = |c: Color| st.colors.iter().position(|(f, _)| *f == c).expect("listed");
        let (ir, ir2, ib) = (at(red), at(red2), at(blue));
        st.picked = vec![false; st.colors.len()];
        st.picked[ir] = true;
        st.similar = 10.0;
        st.pick_similar();
        assert!(st.picked[ir] && st.picked[ir2] && !st.picked[ib], "{:?}", st.picked);
        let green = Color::rgb8(40, 160, 40);
        st.replace_picked(green);
        app.end_recolor_preview();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        assert_eq!(fill_of(&app, ids[0]), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, ids[1]), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, ids[2]), Some(Fill::Solid(blue)));
    }

    /// The dialog lists each colour of the selection; one swapped for
    /// another changes only where that colour is, in the selection, as
    /// one step; Reset takes the swaps back (#3609).
    #[test]
    fn each_colour_of_the_selection_can_be_swapped() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        let green = Color::rgb8(40, 160, 40);
        let a = rect(&mut app, red);
        let b = rect(&mut app, blue);
        let c = rect(&mut app, red);
        for id in [a, b, c] {
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: None,
            });
        }
        app.select(vec![a, b]);
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        assert_eq!(st.colors, vec![(red, red), (blue, blue)]);
        assert!(st.asked().is_identity());
        st.colors[0].1 = green;
        app.preview_recolor(&mut st);
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(green)), "shown");
        app.end_recolor_preview();
        let steps = app.engine.history_labels().0.len();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, b), Some(Fill::Solid(blue)), "not swapped");
        assert_eq!(fill_of(&app, c), Some(Fill::Solid(red)), "not selected");
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        app.undo();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)));
    }

    #[test]
    fn nothing_selected_opens_nothing() {
        let mut app = App::headless();
        app.show_welcome = false;
        app.recolor_dialog();
        assert!(!matches!(app.dialog, Dialog::Recolor(_)));
    }

    /// #5582: a marker moved on the wheel moves its colour alone, or with
    /// the colours linked all of them by the same turn.
    #[test]
    fn wheel_markers_move_one_colour_or_all_linked() {
        use crate::palette_gen::to_hsl;
        let mut st = RecolorState::new(Vec::new());
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        st.colors = vec![(red, red), (blue, blue)];
        st.linked = false;
        st.move_marker(0, 120.0, 0.5);
        let (h, s, l) = to_hsl(st.colors[0].1);
        assert!((h - 120.0).abs() < 1.0 && (s - 0.5).abs() < 0.02);
        assert!((l - to_hsl(red).2).abs() < 0.01, "lightness kept");
        assert_eq!(st.colors[1].1, blue, "the other stays");
        st.colors = vec![(red, red), (blue, blue)];
        st.linked = true;
        let hb = to_hsl(blue).0;
        st.move_marker(0, 30.0, to_hsl(red).1);
        let turned = to_hsl(st.colors[1].1).0;
        let d = (turned - (hb + 30.0)).rem_euclid(360.0);
        assert!(d.min(360.0 - d) < 1.5, "{turned}");
    }

    #[test]
    fn harmony_and_reduction_change_the_targets() {
        use crate::palette_gen::to_hsl;
        let mut st = RecolorState::new(Vec::new());
        let cs = [
            Color::rgb8(200, 40, 40),
            Color::rgb8(205, 45, 42),
            Color::rgb8(40, 200, 40),
            Color::rgb8(128, 128, 128),
        ];
        st.colors = cs.iter().map(|c| (*c, *c)).collect();
        st.harmony = crate::palette_gen::Rule::Complementary;
        st.apply_harmony();
        let hues: Vec<f64> = st.colors.iter().map(|(_, t)| to_hsl(*t).0).collect();
        assert!(hues[0].abs() < 1.0 || (hues[0] - 360.0).abs() < 1.0);
        let opposite = |h: f64| {
            let d = (h - 180.0).rem_euclid(360.0);
            d.min(360.0 - d) < 2.0
        };
        assert!(opposite(hues[2]), "{hues:?}");
        assert_eq!(st.colors[3].1, cs[3], "grey stays grey");
        let mut st = RecolorState::new(Vec::new());
        st.colors = cs.iter().map(|c| (*c, *c)).collect();
        st.reduce_colors(3);
        assert_eq!(st.colors[1].1, cs[0], "the two near reds merge");
        st.reduce_colors(1);
        assert!(st.colors.iter().all(|(_, t)| *t == st.colors[0].1));
    }

    /// #5582: the colours come most used first, each with its share; a
    /// colour left out keeps its colour whatever the sliders, the wheel,
    /// the harmony and the reduction do.
    #[test]
    fn prominent_colours_first_and_left_out_colours_stay() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        let small = rect(&mut app, red);
        let big = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 40.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill { shapes: vec![big], fill: Fill::Solid(blue) });
        app.select(vec![small, big]);
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else { panic!("open") };
        let mut st = st.clone();
        assert_eq!(st.colors[0].0, blue, "the big one first");
        assert!(st.weights[0] > 0.9 && st.weights[1] < 0.1, "{:?}", st.weights);
        // Blue left out: the hue slider turns red only.
        st.toggle_excluded(0);
        st.recolor.hue = 120.0;
        st.move_marker(0, 10.0, 0.5);
        st.apply_harmony();
        st.reduce_colors(1);
        app.end_recolor_preview();
        let shapes = st.shapes.clone();
        assert!(app.recolor_shapes(shapes, st.asked()));
        assert_eq!(fill_of(&app, big), Some(Fill::Solid(blue)), "left out");
        assert_ne!(fill_of(&app, small), Some(Fill::Solid(red)), "turned");
        // Taken in again, it may change.
        st.toggle_excluded(0);
        assert!(!st.is_excluded(0));
    }

    /// #5582: on the brightness wheel a drag changes hue and brightness
    /// and keeps the saturation; linked, the others turn alike.
    #[test]
    fn family_palette_shuffle_invert_and_neutrals() {
        let mut st = RecolorState::new(Vec::new());
        let red = Color::rgb8(200, 30, 30);
        let dark_red = Color::rgb8(110, 15, 15);
        let blue = Color::rgb8(30, 60, 200);
        let grey = Color::rgb8(128, 128, 128);
        st.colors = vec![(red, red), (dark_red, dark_red), (blue, blue), (grey, grey)];
        // The red family goes green; the dark red stays darker than the red.
        let green = Color::rgb8(30, 170, 60);
        assert_eq!(st.replace_family(red, green, 30.0), 2);
        let (h, _, _) = crate::palette_gen::to_hsl(st.colors[1].1);
        assert!((90.0..=160.0).contains(&h), "hue {h}");
        assert!(st.colors[1].1.to_oklab()[0] < st.colors[0].1.to_oklab()[0]);
        assert_eq!(st.colors[2].1, blue);
        assert!(st.colors[0].1.delta_e2000(green) < 2.0, "the reference lands on the new colour");
        // Neutrals out: the grey keeps its colour from here on.
        st.leave_neutrals_out();
        assert!(st.is_excluded(3) && !st.is_excluded(0));
        // Palette by lightness: darkest to darkest.
        let pal = [Color::rgb8(250, 240, 200), Color::rgb8(20, 20, 60)];
        st.map_to_palette(&pal);
        assert_eq!(st.colors[1].1, pal[1]);
        assert_eq!(st.colors[3].1, grey);
        // Shuffle changes the order, keeps the set; invert flips.
        let before: Vec<Color> = st.colors.iter().map(|c| c.1).collect();
        st.shuffle(1);
        let after: Vec<Color> = st.colors.iter().map(|c| c.1).collect();
        assert_ne!(before, after);
        assert_eq!(after[3], grey);
        let mut a = after.clone();
        let mut b = before.clone();
        a.sort_by_key(|c| c.to_rgb8());
        b.sort_by_key(|c| c.to_rgb8());
        assert_eq!(a, b);
        st.invert_targets();
        assert_eq!(st.colors[3].1, grey);
        let [r, _, _] = st.colors[0].1.to_rgb_f32();
        let [r0, _, _] = after[0].to_rgb_f32();
        assert!((r + r0 - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_brightness_wheel_moves_hue_and_brightness() {
        let mut st = RecolorState::new(Vec::new());
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        st.colors = vec![(red, red), (blue, blue)];
        st.wheel_brightness = true;
        st.linked = false;
        st.move_marker(0, 120.0, 0.4);
        let (h, s, v) = st.colors[0].1.to_hsb();
        assert!((h - 120.0).abs() < 1.5 && (v - 0.4).abs() < 0.02, "{h} {v}");
        assert!((s - red.to_hsb().1).abs() < 0.02, "saturation kept");
        assert_eq!(st.colors[1].1, blue);
        st.colors = vec![(red, red), (blue, blue)];
        st.linked = true;
        st.move_marker(0, red.to_hsb().0 + 40.0, red.to_hsb().2);
        let turned = st.colors[1].1.to_hsb().0;
        let d = (turned - (blue.to_hsb().0 + 40.0)).rem_euclid(360.0);
        assert!(d.min(360.0 - d) < 1.5, "{turned}");
    }
}
