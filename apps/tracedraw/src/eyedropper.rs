//! Colour and Attributes eyedroppers.
//!
//! Both tools have two phases. In the sample phase a click reads from the
//! object under the pointer; in the apply phase a click writes what was
//! sampled to the object under the pointer. Shift inverts the phase for one
//! click, and Esc clears the sample. The Colour eyedropper reads a solid
//! fill (or the pixel of a bitmap, averaged over the sample size) and
//! applies it to the fill, or to the outline when the click is on the
//! outline or Shift is held. The Attributes
//! eyedropper copies the ticked groups: object properties (outline, fill,
//! text), transformations (size, rotation, position) and effects
//! (opacity, drop shadow, live effects).

use crate::app::App;
use tracedraw_core::{
    document::{Shadow, ShapeKind, TextSpan},
    geometry::{Affine, Point},
    id::ShapeId,
    live::Effect,
    Color, Command, Fill, Stroke,
};

/// What the last "outline or fill" answer for the pointer was worked out
/// from: the point, the zoom, the page and the drawing's revision.
pub type OutlineKey = (i64, i64, i64, tracedraw_core::id::PageId, u64);

/// A decoded picture, shared with the readout's cache.
type Picture = std::sync::Arc<image::RgbaImage>;

/// The colour of the painted pixels around (`fx`, `fy`) of `img`, over a
/// box of `n` x `n` pixels, each as much as it covers; `None` where none
/// is painted.
fn painted_average(img: &image::RgbaImage, fx: f64, fy: f64, n: u32) -> Option<Color> {
    let n = n.max(1) as i64;
    let half = (n - 1) / 2;
    let (mut r, mut g, mut b, mut a) = (0u64, 0u64, 0u64, 0u64);
    for dy in -half..(n - half) {
        for dx in -half..(n - half) {
            let x = fx.floor() as i64 + dx;
            let y = fy.floor() as i64 + dy;
            if x < 0 || y < 0 || x >= img.width() as i64 || y >= img.height() as i64 {
                continue;
            }
            let px = img.get_pixel(x as u32, y as u32);
            let w = px[3] as u64;
            r += px[0] as u64 * w;
            g += px[1] as u64 * w;
            b += px[2] as u64 * w;
            a += w;
        }
    }
    let ch = |v: u64| (v.checked_div(a)).map(|v| v.min(255) as u8);
    Some(Color::rgb8(ch(r)?, ch(g)?, ch(b)?))
}

/// Whether object `s` shows other colours than its fill's one colour:
/// a gradient or other fill of several colours, a transparency, a merge
/// mode or a live effect (a lens reads its own colour). Those are read
/// as shown (#4051); a plain solid fill keeps its own colour, in its own
/// model (a CMYK colour stays CMYK).
fn shows_other_than_its_fill(s: &tracedraw_core::Shape) -> bool {
    let several = !matches!(s.fill, Fill::Solid(_) | Fill::None);
    let effects = s
        .effects
        .iter()
        .any(|e| !matches!(e, tracedraw_core::live::Effect::Lens(_)));
    (several && !matches!(s.kind, ShapeKind::Bitmap { .. })) || s.opacity < 1.0 || effects
}

/// Whether a transparency is all that makes `s` show other than its own
/// colour: one plain fill (or a picture) seen through, no gradient and
/// no other effect. Its own colour is then known, and is what the
/// eyedropper reads with "Pick the real colour of see-through objects"
/// on (#5661).
fn only_see_through(s: &tracedraw_core::Shape) -> bool {
    use tracedraw_core::live::Effect;
    let plain = matches!(s.fill, Fill::Solid(_) | Fill::None)
        || matches!(s.kind, ShapeKind::Bitmap { .. });
    let veiled = s.opacity < 1.0
        || s.effects.iter().any(|e| matches!(e, Effect::Transparency { .. }));
    plain
        && veiled
        && s.effects
            .iter()
            .all(|e| matches!(e, Effect::Transparency { .. } | Effect::Lens(_)))
}

/// Whether the outline of `s` lets what lies beneath show through: the
/// object's opacity below 1, or a transparency on its outline (or on
/// fill and outline) that is not wholly opaque. A merge mode alone at
/// full opacity is not: the outline keeps its own colour (#5369, #5185).
fn outline_see_through(s: &tracedraw_core::Shape) -> bool {
    use tracedraw_core::live::Effect;
    s.opacity < 1.0
        || s.effects.iter().any(|e| match e {
            Effect::Transparency { mask, target, .. } => {
                let opaque =
                    matches!(mask, Fill::Solid(c) if c.to_rgb_f32().iter().all(|v| *v >= 0.999));
                *target != 0 && !opaque
            }
            _ => false,
        })
}

/// The colour model `colors` were all made in (a spot colour counts as
/// its process colour's), when they share one other than RGB: what they
/// show is read back in it, not in the screen's RGB (#4403, #4438).
fn shared_model(colors: impl IntoIterator<Item = Color>) -> Option<&'static str> {
    let mut model = None;
    for c in colors {
        let m = match c {
            Color::Registration => continue,
            Color::Spot { .. } => c.process().model_name(),
            c => c.model_name(),
        };
        match model {
            None => model = Some(m),
            Some(prev) if prev != m => return None,
            _ => {}
        }
    }
    model.filter(|m| *m != "RGB")
}

/// The inks (cyan, magenta, yellow, black) any of `colors` uses; all
/// four when none uses one (or none is a CMYK colour).
fn inks_of(colors: &[Color]) -> [bool; 4] {
    let mut inks = [false; 4];
    for c in colors {
        let c = match c {
            Color::Spot { .. } => c.process(),
            c => *c,
        };
        if let Color::Cmyk { c, m, y, k } = c {
            for (i, v) in [c, m, y, k].into_iter().enumerate() {
                inks[i] |= v > 0.001;
            }
        }
    }
    if inks.iter().any(|i| *i) {
        inks
    } else {
        [true; 4]
    }
}

/// `found`, read back from the screen colour `rgb` (0..1), with each ink
/// moved to an amount the colours under the pointer use (alone, or two
/// of them overprinted, as Multiply mixes them), or to a whole percent,
/// when the screen shows that colour the same to within two levels of
/// 255. The screen keeps only 256 levels a channel, so a yellow of Y100
/// read back as Y98 and cyan over yellow as C96 Y100 (#4784).
fn snap_to_known_inks(found: Color, rgb: [f32; 3], known: &[Color]) -> Color {
    let Color::Cmyk { c, m, y, k } = found else {
        return found;
    };
    let found = [c, m, y, k];
    let inks: Vec<[f32; 4]> = known
        .iter()
        .map(|c| match c {
            Color::Spot { .. } => c.process(),
            c => *c,
        })
        .filter_map(|c| match c {
            Color::Cmyk { c, m, y, k } => Some([c, m, y, k]),
            _ => None,
        })
        .take(12)
        .collect();
    let mut options: [Vec<f32>; 4] = Default::default();
    for (i, o) in options.iter_mut().enumerate() {
        let mut add = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            if !o.iter().any(|w| (w - v).abs() < 1e-4) {
                o.push(v);
            }
        };
        add(found[i]);
        if found[i] == 0.0 {
            continue;
        }
        for a in &inks {
            add(a[i]);
            for b in &inks {
                add(a[i] + b[i]);
            }
        }
        add((found[i] * 100.0).round() / 100.0);
        o.truncate(10);
    }
    let target = rgb.map(|v| (v * 255.0).round());
    let off = |v: [f32; 4]| -> f32 {
        let o = Color::Cmyk { c: v[0], m: v[1], y: v[2], k: v[3] }.to_rgb_f32();
        (0..3)
            .map(|i| ((o[i] * 255.0).round() - target[i]).abs())
            .fold(0.0, f32::max)
    };
    // Each ink is "known" when it is an amount a colour under the pointer
    // uses: the reading with the most known inks wins, then the closest.
    let is_known = |i: usize, v: f32| {
        v == 0.0
            || inks.iter().any(|a| {
                (a[i] - v).abs() < 1e-4
                    || inks.iter().any(|b| ((a[i] + b[i]).min(1.0) - v).abs() < 1e-4)
            })
    };
    let mut best = (found, 0usize, off(found));
    for &c in &options[0] {
        for &m in &options[1] {
            for &y in &options[2] {
                for &k in &options[3] {
                    let v = [c, m, y, k];
                    let e = off(v);
                    if e > 2.0 {
                        continue;
                    }
                    let n = (0..4).filter(|&i| is_known(i, v[i])).count();
                    if n > best.1 || (n == best.1 && e < best.2) {
                        best = (v, n, e);
                    }
                }
            }
        }
    }
    let [c, m, y, k] = best.0;
    Color::Cmyk { c, m, y, k }
}

/// The CMYK colour made of the inks in `inks` only that the screen shows
/// as `rgb` (0..1), each ink in whole tenths of a percent: what a
/// gradient, a see-through or merged object of those inks shows, read
/// back as ink amounts. Converting the screen colour through the press
/// profile instead put a little of every ink in: a yellow of C0 M0 Y100
/// came back C3 M0 Y88, a blue of C100 M100 Y0 as C100 M98 Y12 (#4672).
fn cmyk_shown_as(rgb: [f32; 3], inks: [bool; 4]) -> Color {
    let idx: Vec<usize> = (0..4).filter(|i| inks[*i]).collect();
    let n = idx.len();
    let full = |x: &[f64]| -> [f32; 4] {
        let mut v = [0f32; 4];
        for (j, &i) in idx.iter().enumerate() {
            v[i] = x[j] as f32;
        }
        v
    };
    let shown = |x: &[f64]| -> [f64; 3] {
        let [c, m, y, k] = full(x);
        let o = Color::Cmyk { c, m, y, k }.to_rgb_f32();
        [o[0] as f64, o[1] as f64, o[2] as f64]
    };
    let t = [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64];
    let mut x = vec![0.5f64; n];
    for _ in 0..60 {
        let f0 = shown(&x);
        let r: Vec<f64> = (0..3).map(|i| f0[i] - t[i]).collect();
        // Jacobian by small steps, inwards at the ends of the range.
        let mut jac = vec![[0f64; 3]; n];
        for j in 0..n {
            let h = if x[j] > 0.5 { -1e-3 } else { 1e-3 };
            let mut xs = x.clone();
            xs[j] += h;
            let f1 = shown(&xs);
            for i in 0..3 {
                jac[j][i] = (f1[i] - f0[i]) / h;
            }
        }
        // (JᵀJ + λI) dx = -Jᵀr, solved by elimination.
        let mut a = vec![vec![0f64; n + 1]; n];
        for p in 0..n {
            for q in 0..n {
                a[p][q] = (0..3).map(|i| jac[p][i] * jac[q][i]).sum::<f64>();
            }
            a[p][p] += 1e-6;
            a[p][n] = -(0..3).map(|i| jac[p][i] * r[i]).sum::<f64>();
        }
        for col in 0..n {
            let piv = (col..n)
                .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
                .unwrap_or(col);
            a.swap(col, piv);
            let d = a[col][col];
            if d.abs() < 1e-12 {
                continue;
            }
            for row in 0..n {
                if row != col {
                    let f = a[row][col] / d;
                    for k in col..=n {
                        a[row][k] -= f * a[col][k];
                    }
                }
            }
        }
        let mut moved = 0f64;
        for j in 0..n {
            let d = a[j][j];
            let dx = if d.abs() < 1e-12 { 0.0 } else { a[j][n] / d };
            let nx = (x[j] + dx).clamp(0.0, 1.0);
            moved = moved.max((nx - x[j]).abs());
            x[j] = nx;
        }
        if moved < 1e-6 {
            break;
        }
    }
    let snap = |v: f32| {
        let v = (v * 1000.0).round() / 1000.0;
        if v < 0.006 {
            0.0
        } else if v > 0.994 {
            1.0
        } else {
            v
        }
    };
    let [c, m, y, k] = full(&x);
    Color::Cmyk {
        c: snap(c),
        m: snap(m),
        y: snap(y),
        k: snap(k),
    }
}

/// The colours a fill is made of.
fn fill_colors(f: &Fill) -> Vec<Color> {
    match f {
        Fill::Solid(c) => vec![*c],
        Fill::Fountain(g) => g.stops.iter().map(|s| s.color).collect(),
        _ => Vec::new(),
    }
}

/// The CMYK inks of the pixels around (`fx`, `fy`) of a `w` x `h` picture
/// in `planes` (its cyan, magenta, yellow and black channels one under
/// the other, 255 full ink), averaged over a box of `n` x `n` pixels.
/// `None` when the planes do not fit the picture.
fn ink_average(
    planes: &image::RgbaImage,
    w: u32,
    h: u32,
    fx: f64,
    fy: f64,
    n: u32,
) -> Option<Color> {
    if planes.width() != w || planes.height() != h.checked_mul(4)? {
        return None;
    }
    let n = i64::from(n.max(1));
    let half = (n - 1) / 2;
    let mut sum = [0u64; 4];
    let mut cnt = 0u64;
    for dy in -half..(n - half) {
        for dx in -half..(n - half) {
            let x = fx.floor() as i64 + dx;
            let y = fy.floor() as i64 + dy;
            if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
                continue;
            }
            for (k, v) in sum.iter_mut().enumerate() {
                *v += u64::from(planes.get_pixel(x as u32, y as u32 + k as u32 * h)[0]);
            }
            cnt += 1;
        }
    }
    let ink = |k: usize| Some(sum[k].checked_div(cnt)? as f32 / 255.0);
    Some(Color::Cmyk {
        c: ink(0)?,
        m: ink(1)?,
        y: ink(2)?,
        k: ink(3)?,
    })
}

/// What the colour eyedroppers show beside the pointer while it hovers
/// (#990): the colour under it, the palette or ink name it has, and its
/// values in the drawing's colour model. Worked out again only when the
/// pointer moves, the drawing changes or Shift is pressed or released;
/// the last picture read stays decoded, so hovering a bitmap does not
/// decode it each frame.
#[derive(Default)]
pub struct HoverReadout {
    /// The pointer (page position in 1/1000 mm), the drawing's revision,
    /// Shift, and whether a picker asked: the input the reading is for.
    key: Option<ReadoutKey>,
    /// The picture decoded last, by its bytes.
    picture: Option<(tracedraw_core::SharedBytes, Picture)>,
    /// What the readout shows, none when nothing is under the pointer.
    pub reading: Option<Reading>,
    /// How many times the colour was worked out, and pictures decoded
    /// (for the tests).
    pub computed: u64,
    pub decoded: u64,
}

impl std::fmt::Debug for HoverReadout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HoverReadout")
            .field("reading", &self.reading)
            .finish()
    }
}

/// The pointer (page position in 1/1000 mm), the zoom (for the hit
/// tolerance), the page, the drawing's revision, Shift, and whether a
/// picker asked.
type ReadoutKey = (i64, i64, i64, tracedraw_core::PageId, u64, bool, bool);

/// The readout's content.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub color: Color,
    /// The palette colour's or spot ink's name; empty for none.
    pub name: String,
    /// The values in the drawing's model, one per line, then the hex.
    pub lines: Vec<String>,
}

/// The readout for `c`: its values in its own model, whatever the
/// drawing's, one component a line: a colour converted to RGB reads as
/// RGB (#1254), one set in HSB, HSL, Lab, YIQ or grayscale in that model
/// (#2612: they all read as CMYK), a spot ink as its tint; then its hex
/// value. `_mode`, the drawing's model, no longer changes the reading.
pub fn reading_of(
    c: Color,
    name: String,
    _mode: tracedraw_core::document::PrimaryColorMode,
) -> Reading {
    let mut lines: Vec<String> = match c {
        Color::Hsb { .. } | Color::Hsl { .. } | Color::Lab { .. } | Color::Yiq { .. } => {
            crate::app::color_description(c)
                .split(' ')
                .map(str::to_string)
                .collect()
        }
        _ => crate::ui::palette::color_lines(c)
            .lines()
            .map(str::to_string)
            .collect(),
    };
    lines.push(c.to_hex().to_uppercase());
    Reading {
        color: c,
        name,
        lines,
    }
}

/// How far (mm) the drop shadow, blurs, glows and feathers of `s` and
/// of the objects in it spread past their outlines.
fn spread_of(s: &tracedraw_core::Shape, depth: u32) -> f64 {
    use tracedraw_core::live::Effect;
    let mut r: f64 = 0.0;
    if let Some(sh) = &s.shadow {
        r = r.max(sh.blur.abs() + sh.offset.x.abs().max(sh.offset.y.abs()));
    }
    for e in &s.effects {
        r = r.max(match e {
            Effect::OuterShadow { offset, blur, .. } => blur.abs() + offset.hypot(),
            Effect::Glow { blur, .. } => blur.abs(),
            Effect::GaussianBlur { radius, pins } => {
                tracedraw_core::live::blur_reach(*radius, pins)
            }
            Effect::Feather { radius } => radius.abs(),
            _ => 0.0,
        });
    }
    if depth < 16 {
        match &s.kind {
            ShapeKind::Group { children } => {
                for c in children {
                    r = r.max(spread_of(c, depth + 1));
                }
            }
            ShapeKind::ClipFrame { contents, .. } => {
                for c in contents {
                    r = r.max(spread_of(c, depth + 1));
                }
            }
            _ => {}
        }
    }
    if r.is_finite() {
        r.min(1000.0)
    } else {
        0.0
    }
}

impl App {
    /// The colour eyedropper's readout, while a colour eyedropper waits
    /// to sample: the Colour Eyedropper in Select mode, or a colour
    /// picker's eyedropper (`picker`). `p` is the pointer on the page.
    /// Cheap when nothing changed since the last frame.
    pub fn hover_reading(&mut self, p: Point, shift: bool, picker: bool) -> Option<&Reading> {
        let q = |v: f64| (v * 1000.0).round() as i64;
        let key = (
            q(p.x),
            q(p.y),
            q(self.view.zoom as f64),
            self.page,
            self.engine.revision(),
            shift && !picker,
            picker,
        );
        if self.eyedropper_hover.key != Some(key) {
            let mut cache = std::mem::take(&mut self.eyedropper_hover.picture);
            let mut decoded = 0;
            let mut decode = |png: &tracedraw_core::SharedBytes| -> Option<Picture> {
                if let Some((b, img)) = &cache {
                    if tracedraw_core::SharedBytes::ptr_eq(b, png) {
                        return Some(img.clone());
                    }
                }
                decoded += 1;
                let img = std::sync::Arc::new(image::load_from_memory(png).ok()?.to_rgba8());
                cache = Some((png.clone(), img.clone()));
                Some(img)
            };
            let c = if picker {
                // A picker's click takes the fill, else the outline, else
                // the paper's white.
                Some(
                    self.sample_color_with(p, false, &mut decode)
                        .or_else(|| self.sample_color_with(p, true, &mut decode))
                        .unwrap_or(Color::WHITE),
                )
            } else {
                self.sample_color_with(p, shift, &mut decode)
            };
            let reading = c.map(|c| {
                let name = self.color_name(c);
                reading_of(c, name, self.doc().metadata.primary_color_mode)
            });
            self.eyedropper_hover.picture = cache;
            self.eyedropper_hover.reading = reading;
            self.eyedropper_hover.key = Some(key);
            self.eyedropper_hover.computed += 1;
            self.eyedropper_hover.decoded += decoded;
        }
        self.eyedropper_hover.reading.as_ref()
    }

    /// The name `c` has: a spot ink's, or a palette colour's.
    pub fn color_name(&self, c: Color) -> String {
        if let Color::Spot { ink, .. } = c {
            if let Some(i) = self.doc().ink(ink) {
                return i.name.clone();
            }
        }
        // A built-in palette's name in the interface's language (#6395).
        crate::palette::shown_color_name(&crate::ui::palette::name_of(self, c), c)
    }

    /// The document palette's eyedropper clicked at `p`: the colour
    /// there joins the palette, the outline's with Shift held, as the
    /// Colour Eyedropper reads it. Only the fill was read, so an
    /// outline colour could not be taken (#3093).
    pub fn sample_into_document_palette(&mut self, p: Point, outline: bool) {
        if let Some(c) = self.sample_color_at(p, outline) {
            self.add_to_document_palette(c);
        }
    }

    /// Does a colour eyedropper wait to sample, so the colour under the
    /// pointer is shown beside it: the Colour Eyedropper in Select mode,
    /// or the document palette's eyedropper, which showed nothing
    /// (#3093). A colour picker's eyedropper is asked for apart.
    pub fn color_readout_wanted(&self, resample: bool) -> bool {
        self.eyedropper_sampling(resample) || self.pending_palette_sample
    }

    /// Shift pressed and let go with nothing else (no click, no other key
    /// or modifier) while the Colour Eyedropper is the tool: Select
    /// becomes Apply (once a colour was sampled) and Apply becomes Select
    /// (#4723). Shift+click still puts the colour on the outline.
    pub fn eyedropper_shift_tap_frame(&mut self, ctx: &egui::Context) {
        if self.tool != crate::tools::Tool::ColorEyedropper || ctx.text_edit_focused() {
            self.eyedropper_shift_tap = None;
            return;
        }
        let (shift, other) = ctx.input(|i| {
            let m = i.modifiers;
            let other = m.ctrl
                || m.alt
                || m.command
                || i.pointer.any_down()
                || i.pointer.any_pressed()
                || i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))
                });
            (m.shift, other)
        });
        match (self.eyedropper_shift_tap, shift) {
            (None, true) => self.eyedropper_shift_tap = Some(!other),
            (Some(clean), true) => self.eyedropper_shift_tap = Some(clean && !other),
            (Some(true), false) if !other => {
                self.eyedropper_shift_tap = None;
                if self.eyedropper_apply {
                    self.eyedropper_apply = false;
                } else if self.eyedropper_color.is_some() {
                    self.eyedropper_apply = true;
                }
            }
            (_, false) => self.eyedropper_shift_tap = None,
        }
    }

    /// Does the Colour Eyedropper wait to sample (Select mode)?
    pub fn eyedropper_sampling(&self, resample: bool) -> bool {
        self.tool == crate::tools::Tool::ColorEyedropper
            && (resample || !(self.eyedropper_apply && self.eyedropper_color.is_some()))
    }
}

/// Which groups the Attributes eyedropper copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AttrGroups {
    pub outline: bool,
    pub fill: bool,
    pub text: bool,
    /// The transparency (uniform, or a fountain, pattern or texture
    /// mask, with its merge mode), also without the other effects
    /// (#1338).
    pub transparency: bool,
    pub size: bool,
    pub rotation: bool,
    pub position: bool,
    pub effects: bool,
}

impl Default for AttrGroups {
    fn default() -> Self {
        AttrGroups {
            outline: true,
            fill: true,
            text: true,
            transparency: true,
            size: false,
            rotation: false,
            position: false,
            effects: false,
        }
    }
}

/// What the Attributes eyedropper picked up.
#[derive(Clone, Debug, PartialEq)]
pub struct SampledAttrs {
    pub fill: Fill,
    pub stroke: Option<Stroke>,
    pub text: Option<TextSpan>,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub center: Point,
    pub opacity: f64,
    pub shadow: Option<Shadow>,
    pub effects: Vec<Effect>,
    /// The object the fill was read from, which a mesh fill is fitted
    /// from.
    pub fill_source: Option<Box<tracedraw_core::Shape>>,
    /// Read from a picture: the fill is the colour of its pixels where
    /// it was clicked, and it gives no outline, so a target keeps its own
    /// (#6434).
    pub from_picture: bool,
}

/// Rotation of a shape's transform in radians (angle of its x axis).
pub fn rotation_of(t: Affine) -> f64 {
    let c = t.as_coeffs();
    c[1].atan2(c[0])
}

/// The colour a lens lays over what lies beneath, for the lenses that
/// have one; `None` for the others (Invert, Magnify and the like show
/// what is beneath in their own way).
fn lens_color(l: &tracedraw_core::live::Lens) -> Option<Color> {
    use tracedraw_core::live::Lens;
    match l {
        Lens::Transparency { color, .. }
        | Lens::ColorAdd { color, .. }
        | Lens::ColorLimit { color, .. }
        | Lens::TintedGrayscale { color } => Some(*color),
        Lens::Wireframe { fill, .. } => Some(*fill),
        _ => None,
    }
}

impl App {
    /// The usual hit test, else the topmost unfilled closed object whose
    /// interior contains `p`: what the paint bucket fills, and what a
    /// connector or blend drag starts from and ends on.
    pub fn hit_test_inside(&self, p: Point) -> Option<ShapeId> {
        if let Some(id) = self.hit_test(p) {
            return Some(id);
        }
        for layer in self.page_layers().into_iter().rev() {
            if !layer.visible || layer.locked {
                continue;
            }
            for s in layer.shapes.iter().rev() {
                if s.locked || !s.visible || !s.bounds().contains(p) {
                    continue;
                }
                if crate::tools2::point_in_path(&s.page_path(), p) {
                    return Some(s.id);
                }
            }
        }
        None
    }

    /// The colour under `p`, locked objects included: a bitmap pixel
    /// (averaged over the sample box), else the solid fill (first stop of
    /// a fountain), else the outline.
    /// With `outline` the outline colour is read first.
    /// The object read is the innermost one under `p`: a group's child, a
    /// clip frame's content (#403: a picture in a frame gave nothing).
    pub fn sample_color_at(&self, p: Point, outline: bool) -> Option<Color> {
        self.sample_color_with(p, outline, &mut |png| {
            image::load_from_memory(png)
                .ok()
                .map(|i| std::sync::Arc::new(i.to_rgba8()))
        })
    }

    /// The colour the drawing shows at `p`, all objects and their effects
    /// drawn over the paper, averaged over the eyedropper's sample size
    /// in pixels of the window (#4051).
    pub fn shown_color_at(&self, p: Point) -> Option<Color> {
        let px_per_mm = f64::from(self.view.zoom);
        let px_per_mm = if px_per_mm.is_finite() && px_per_mm > 0.0 {
            px_per_mm
        } else {
            96.0 / 25.4
        };
        let n = self.eyedropper_sample.max(1);
        let half = f64::from(n) / px_per_mm / 2.0;
        // Drawn with a margin of what blurs, glows and shadows spread
        // over around `p`: drawn alone, the few pixels read had nothing
        // round them to blur, so a blurred object's soft edge read as
        // the paper and its middle as the sharp fill (#5849).
        let margin = ((self.effect_reach_at(p) * px_per_mm).ceil()).clamp(0.0, 256.0) as u32;
        let grow = half + f64::from(margin) / px_per_mm;
        let area =
            tracedraw_core::geometry::Rect::new(p.x - grow, p.y - grow, p.x + grow, p.y + grow);
        let pm =
            tracedraw_render::render_area_image(self.doc(), self.page, area, px_per_mm * 25.4)?;
        let (mut r, mut g, mut b, mut cnt) = (0u64, 0u64, 0u64, 0u64);
        for y in margin..(margin + n).min(pm.height()) {
            for x in margin..(margin + n).min(pm.width()) {
                let Some(px) = pm.pixel(x, y) else { continue };
                let c = px.demultiply();
                r += u64::from(c.red());
                g += u64::from(c.green());
                b += u64::from(c.blue());
                cnt += 1;
            }
        }
        let ch = |v: u64| v.checked_div(cnt).map(|v| v.min(255) as u8);
        Some(Color::rgb8(ch(r)?, ch(g)?, ch(b)?))
    }

    /// How far (mm) the blurs, glows, feathers and drop shadows of the
    /// objects reaching `p` spread past their own outline: what must be
    /// drawn round `p` for the colour shown there to be right.
    fn effect_reach_at(&self, p: Point) -> f64 {
        let mut reach: f64 = 0.0;
        for l in self.page_layers().into_iter().filter(|l| l.visible) {
            for s in l.shapes.iter().filter(|s| s.visible) {
                // A blur of three box passes spreads three times its
                // radius.
                let r = 3.0 * spread_of(s, 0);
                if r > 0.0 && self.visual_bounds(s).inflate(r, r).contains(p) {
                    reach = reach.max(r);
                }
            }
        }
        reach.clamp(0.0, 100.0)
    }

    /// [`App::sample_color_at`] with the pictures decoded by `decode`
    /// (the hover readout keeps the last one decoded).
    fn sample_color_with(
        &self,
        p: Point,
        outline: bool,
        decode: &mut dyn FnMut(&tracedraw_core::SharedBytes) -> Option<Picture>,
    ) -> Option<Color> {
        self.sample_color_from(None, p, outline, decode)
    }

    /// The colour at `p` of the topmost picture there, whatever objects
    /// lie over it (#4083: Alt+click with the Colour Eyedropper, to read
    /// the photo being traced from under the shapes drawn on it). `None`
    /// with no picture at `p`.
    pub fn sample_picture_beneath(&self, p: Point) -> Option<Color> {
        fn walk(s: &tracedraw_core::Shape, parent: Affine, p: Point) -> Option<tracedraw_core::Shape> {
            if !s.visible {
                return None;
            }
            let t = parent * s.transform;
            match &s.kind {
                ShapeKind::Bitmap { rect, .. } => {
                    rect.contains(t.inverse() * p).then(|| {
                        let mut c = s.clone();
                        c.transform = t;
                        c
                    })
                }
                ShapeKind::Group { children } => children.iter().rev().find_map(|c| walk(c, t, p)),
                ShapeKind::ClipFrame { contents, .. } => {
                    contents.iter().rev().find_map(|c| walk(c, t, p))
                }
                _ => None,
            }
        }
        let leaf = self
            .page_layers()
            .into_iter()
            .rev()
            .filter(|l| l.visible)
            .flat_map(|l| l.shapes.iter().rev())
            .find_map(|s| walk(s, Affine::IDENTITY, p))?;
        self.sample_color_from(Some(leaf), p, false, &mut |png| {
            image::load_from_memory(png)
                .ok()
                .map(|i| std::sync::Arc::new(i.to_rgba8()))
        })
    }

    /// `c`, shown on the see-through outline (colour `own`) of `s` at
    /// `p`, in the outline colour's model: a CMYK outline reads back in
    /// its own inks and those of the other objects beneath, not in its
    /// fill's (it covers its fill there) (#5369, #5185).
    fn outline_shown_in_model(
        &self,
        s: &tracedraw_core::Shape,
        own: Color,
        c: Color,
        p: Point,
    ) -> Color {
        match shared_model([own]) {
            Some("CMYK") => {
                let fill = fill_colors(&s.fill);
                let mut known: Vec<Color> = self
                    .colors_at(p)
                    .into_iter()
                    .filter(|k| !fill.contains(k))
                    .collect();
                known.push(own);
                let rgb = c.to_rgb_f32();
                snap_to_known_inks(cmyk_shown_as(rgb, inks_of(&known)), rgb, &known)
            }
            Some(m) => c.convert_to(m),
            None => c,
        }
    }

    /// `c`, a colour shown on screen at `p`, in the colour model `m` of
    /// the objects there: in CMYK, made of the inks those objects use
    /// (#4672), else converted.
    fn shown_in_model(&self, c: Color, m: &'static str, p: Point) -> Color {
        if m == "CMYK" {
            let known = self.colors_at(p);
            let rgb = c.to_rgb_f32();
            snap_to_known_inks(cmyk_shown_as(rgb, inks_of(&known)), rgb, &known)
        } else {
            c.convert_to(m)
        }
    }

    /// The fill colours of every visible object whose box holds `p`, in
    /// groups and clip frames too, and of the drop shadows reaching it.
    fn colors_at(&self, p: Point) -> Vec<Color> {
        fn walk(s: &tracedraw_core::Shape, p: Point, out: &mut Vec<Color>) {
            if !s.visible {
                return;
            }
            match &s.kind {
                ShapeKind::Group { children } => {
                    for c in children {
                        walk(c, p, out);
                    }
                }
                ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, p, out);
                    for c in contents {
                        walk(c, p, out);
                    }
                }
                _ => {
                    if s.bounds().contains(p) {
                        out.extend(fill_colors(&s.fill));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for l in self.page_layers().into_iter().filter(|l| l.visible) {
            for s in &l.shapes {
                walk(s, p, &mut out);
                if let Some(sh) = s.shadow.as_ref().filter(|_| s.visible) {
                    if self.shadow_reaches(s, sh, p) {
                        out.push(self.shadow_color(sh));
                    }
                }
            }
        }
        out
    }

    /// Whether the drop shadow `sh` of `s` reaches `p`.
    fn shadow_reaches(&self, s: &tracedraw_core::Shape, sh: &tracedraw_core::Shadow, p: Point) -> bool {
        let b = self.visual_bounds(s);
        let reach = (sh.blur.abs() * 2.0).min(1000.0);
        (b + sh.offset)
            .union(b)
            .inflate(reach, reach)
            .contains(p)
    }

    /// Whether a drop shadow shows at `p` over what lies there: one
    /// reaches it and `p` is not inside the object casting it (which
    /// covers its own shadow).
    fn shadow_over(&self, p: Point) -> bool {
        self.page_layers()
            .into_iter()
            .filter(|l| l.visible)
            .flat_map(|l| l.shapes.iter())
            .filter(|s| s.visible)
            .any(|s| {
                s.shadow
                    .as_ref()
                    .is_some_and(|sh| self.shadow_reaches(s, sh, p))
                    && !crate::tools2::point_in_path(&s.page_path(), p)
            })
    }

    /// The colour model of the drop shadow of the topmost object whose
    /// shadow reaches `p`, when not RGB.
    fn shadow_model_at(&self, p: Point) -> Option<&'static str> {
        self.page_layers()
            .into_iter()
            .rev()
            .filter(|l| l.visible)
            .flat_map(|l| l.shapes.iter().rev())
            .filter(|s| s.visible)
            .find_map(|s| {
                let sh = s.shadow.as_ref()?;
                let b = self.visual_bounds(s);
                let reach = (sh.blur.abs() * 2.0).min(1000.0);
                (b + sh.offset)
                    .union(b)
                    .inflate(reach, reach)
                    .contains(p)
                    .then(|| shared_model([self.shadow_color(sh)]))
            })
            .flatten()
    }

    /// The colour a drop shadow is read in: its own, but the plain RGB
    /// black every new shadow starts with is the document's black, 100 %
    /// K in a CMYK document, so the shadow reads in CMYK there (#5849).
    fn shadow_color(&self, sh: &tracedraw_core::Shadow) -> Color {
        if sh.color == Color::BLACK {
            self.doc().metadata.primary_color_mode.black()
        } else {
            sh.color
        }
    }

    /// The colour model of the fill of the topmost object with an effect
    /// (a blur, a glow, a feather…) whose drawing reaches `p` beyond its
    /// outline, when not RGB: a blurred CMYK object's soft edge reads in
    /// CMYK, not in the screen's RGB (#5849).
    fn effect_model_at(&self, p: Point) -> Option<&'static str> {
        self.page_layers()
            .into_iter()
            .rev()
            .filter(|l| l.visible)
            .flat_map(|l| l.shapes.iter().rev())
            .filter(|s| s.visible)
            .find(|s| {
                let r = 3.0 * spread_of(s, 0);
                (shows_other_than_its_fill(s) || s.raster_fx.is_some())
                    && self.visual_bounds(s).inflate(r, r).contains(p)
            })
            .and_then(|s| shared_model(fill_colors(&s.fill)))
    }

    /// [`App::sample_color_with`] reading `leaf` (page space) when given,
    /// its own pixels, not what is drawn over it.
    fn sample_color_from(
        &self,
        leaf: Option<tracedraw_core::Shape>,
        p: Point,
        outline: bool,
        decode: &mut dyn FnMut(&tracedraw_core::SharedBytes) -> Option<Picture>,
    ) -> Option<Color> {
        let beneath = leaf.is_some();
        let s = if let Some(s) = leaf {
            s
        } else if outline {
            self.leaf_to_read(p)?
        } else {
            match self.leaf_to_read_color(p) {
                Some(s) => s,
                // No object here: a drop shadow, a glow, a blend's step
                // or the paper may still show; its colour is read as
                // shown (#4051).
                None => {
                    let c = self.shown_color_at(p).filter(|c| *c != Color::WHITE)?;
                    // A drop shadow reads in its colour's model (#4438),
                    // a blur's or a glow's edge in its object's (#5849).
                    let model = self.shadow_model_at(p).or_else(|| self.effect_model_at(p));
                    return Some(match model {
                        Some(m) => self.shown_in_model(c, m, p),
                        None => c,
                    });
                }
            }
        };
        let s = &s;
        // With the option on, an object that is only see-through gives
        // its own colour, not the mix shown with what lies beneath: the
        // picture traced from at half transparency gives its pixel, a
        // veiled shape its fill (#5661).
        let own = self.settings.eyedropper_through_transparency && only_see_through(s);
        if outline {
            if let Some(st) = &s.stroke {
                return Some(st.color);
            }
        } else if !beneath && self.shadow_over(p) {
            // A drop shadow cast over the object read (the square under a
            // shadowed circle) shows there: the colour is read as shown,
            // the shadow darkening it, not as the object's own fill
            // (#4672).
            if let Some(c) = self.shown_color_at(p) {
                return Some(match shared_model(self.colors_at(p)) {
                    Some(m) => self.shown_in_model(c, m, p),
                    None => c,
                });
            }
        }
        // On the outline of a filled object with a gradient, a
        // transparency or a merge mode: the outline's own colour, in its
        // own model. What shows there was read and given back in the
        // fill's inks, so a black outline round a yellow CMYK fill gave a
        // colour of yellow ink, or one no object had (#5185).
        if !outline && !beneath && !own && shows_other_than_its_fill(s) {
            if let Some(st) = s.stroke.as_ref().filter(|_| !matches!(s.fill, Fill::None)) {
                // Within the outline as drawn: a hairline does not take
                // the gradient's edge from it.
                let reach = crate::interaction::outline_reach(s, s.transform);
                if reach > 0.0 && crate::canvas::path_within(&s.page_path(), p, reach) {
                    // A see-through outline reads as it shows, what lies
                    // beneath coming through, in the outline's own model
                    // and inks, not the fill's (#5369).
                    if outline_see_through(s) {
                        if let Some(c) = self.shown_color_at(p) {
                            return Some(self.outline_shown_in_model(s, st.color, c, p));
                        }
                    }
                    return Some(st.color);
                }
            }
        }
        if !outline && !beneath && !own && shows_other_than_its_fill(s) {
            // A gradient, a transparency, a merge mode or an effect: the
            // colour is read as the drawing shows it there, with what
            // shows through, not as the object's first colour (#4051).
            if let Some(c) = self.shown_color_at(p) {
                // A gradient, a see-through or merged fill reads in the
                // model its colours were made in (CMYK, HSB, Lab…), not
                // as the screen's RGB (#4403, #4438).
                return Some(match shared_model(fill_colors(&s.fill)) {
                    Some(m) => self.shown_in_model(c, m, p),
                    None => c,
                });
            }
        }
        if let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            fx: _,
        } = &s.kind
        {
            let lp = s.transform.inverse() * p;
            if rect.contains(lp) && rect.width() > 0.0 && rect.height() > 0.0 {
                // A picture with the CMYK inks it was made or read with
                // gives them, not the screen pixels converted back: a red
                // of C0 M100 Y100 converted to a CMYK bitmap read C2 M99
                // Y96 (#2381).
                let fx = (lp.x - rect.x0) / rect.width() * *width_px as f64;
                let fy = (rect.y1 - lp.y) / rect.height() * *height_px as f64;
                if let Some(c) = s
                    .picture_inks
                    .as_deref()
                    .filter(|i| {
                        i.fits(png.as_slice())
                            && i.inks
                                == (0..4)
                                    .map(tracedraw_core::picture_inks::PictureInk::Process)
                                    .collect::<Vec<_>>()
                    })
                    .and_then(|i| decode(&i.png))
                    .and_then(|planes| {
                        ink_average(
                            &planes,
                            *width_px,
                            *height_px,
                            fx,
                            fy,
                            self.eyedropper_sample,
                        )
                    })
                {
                    return Some(c);
                }
                // Pictures keep the bytes they came with: PNG, JPEG and others.
                if let Some(img) = decode(png) {
                    let n = self.eyedropper_sample.max(1) as i64;
                    let half = (n - 1) / 2;
                    let (mut r, mut g, mut b, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    let mut see_through = false;
                    for dy in -half..(n - half) {
                        for dx in -half..(n - half) {
                            let x = fx.floor() as i64 + dx;
                            let y = fy.floor() as i64 + dy;
                            if x < 0 || y < 0 || x >= img.width() as i64 || y >= img.height() as i64
                            {
                                continue;
                            }
                            let px = img.get_pixel(x as u32, y as u32);
                            see_through |= px[3] < 255;
                            // Weighed by how much each pixel shows.
                            let a = px[3] as u64;
                            r += px[0] as u64 * a;
                            g += px[1] as u64 * a;
                            b += px[2] as u64 * a;
                            cnt += a;
                        }
                    }
                    // A see-through part of the picture (a cut-out's empty
                    // background, a soft edge) reads as the drawing shows
                    // it there, with what lies beneath: its hidden pixel
                    // colour (often white or black) was read, and applied
                    // it looked as if the object had gone transparent
                    // (#4166). Read beneath the shapes (Alt), a wholly
                    // empty spot gives nothing.
                    if see_through && !beneath {
                        if let Some(c) = self.shown_color_at(p) {
                            return Some(c);
                        }
                    }
                    if let (Some(r), Some(g), Some(b)) =
                        (r.checked_div(cnt), g.checked_div(cnt), b.checked_div(cnt))
                    {
                        // A bitmap in CMYK mode gives its colour in CMYK,
                        // so a picture converted with Convert Colors reads
                        // in the model it went to (#1254).
                        let c = Color::rgb8(r as u8, g as u8, b as u8);
                        return Some(if s.cmyk_bitmap {
                            c.convert_to("CMYK")
                        } else {
                            c
                        });
                    }
                }
            }
        }
        // An object with bitmap effects (Hue/Saturation/Lightness and the
        // others) shows its picture with them: the colour is read there,
        // as drawn, not from the fill they change (#2380).
        if let Some(fx) = s.raster_fx.as_deref().filter(|fx| {
            !fx.png.is_empty()
                && fx.width_px > 0
                && fx.height_px > 0
                && fx.rect.width() > 0.0
                && fx.rect.height() > 0.0
        }) {
            let lp = s.transform.inverse() * p;
            if fx.rect.contains(lp) {
                if let Some(c) = decode(&fx.png).and_then(|img| {
                    let px = (lp.x - fx.rect.x0) / fx.rect.width() * fx.width_px as f64;
                    let py = (fx.rect.y1 - lp.y) / fx.rect.height() * fx.height_px as f64;
                    painted_average(&img, px, py, self.eyedropper_sample)
                }) {
                    // In the model its fill was made in: a CMYK object
                    // blurred reads in CMYK (#5849).
                    return Some(match shared_model(fill_colors(&s.fill)) {
                        Some(m) => self.shown_in_model(c, m, p),
                        None => c,
                    });
                }
            }
        }
        // A lens draws its own colour over what lies beneath, not its fill
        // (an unfilled closed shape with a Transparency lens shows only
        // there): the colour read is the lens's (#2549).
        if let Some(c) = s.effects.iter().find_map(|e| match e {
            tracedraw_core::live::Effect::Lens(l) => lens_color(l),
            _ => None,
        }) {
            return Some(c);
        }
        // On the outline of a filled object: the outline's colour, as
        // it shows there (#3784: the fill's colour was read).
        if let Some(st) = s.stroke.as_ref().filter(|_| !matches!(s.fill, Fill::None)) {
            if self.on_outline(s, p) {
                return Some(st.color);
            }
        }
        match &s.fill {
            Fill::Solid(c) => Some(*c),
            Fill::Fountain(f) => f.stops.first().map(|st| st.color),
            // No fill: the outline's colour on the outline only. Inside an
            // unfilled object (picked there with Treat All Objects as
            // Filled) nothing of it shows, and its outline colour was read
            // as if it were the fill (#3499): nothing is read from it, so
            // the colour shown there is taken.
            _ => {
                let st = s.stroke.as_ref()?;
                let reach = crate::interaction::outline_reach(s, s.transform);
                let tol = self.object_pick_tol();
                crate::canvas::path_within(&s.page_path(), p, (tol * 1.5).max(reach + tol))
                    .then_some(st.color)
            }
        }
    }

    /// Whether `p` (page space) is on the drawn outline of `s`: within
    /// the outline's width, or half the click distance round a thin one;
    /// a little farther where there is no fill to click beside it.
    fn on_outline(&self, s: &tracedraw_core::Shape, p: Point) -> bool {
        if s.stroke.is_none() {
            return false;
        }
        let reach = crate::interaction::outline_reach(s, s.transform);
        let tol = self.object_pick_tol();
        let within = if matches!(s.fill, Fill::None) {
            (tol * 1.5).max(reach + tol)
        } else if reach > 0.0 {
            reach.max(tol * 0.5)
        } else {
            return false;
        };
        crate::canvas::path_within(&s.page_path(), p, within)
    }

    /// Whether a click applying a colour at `p` is on the outline of what
    /// it paints, so the colour goes to the outline (#5464): in a group
    /// the outline of the part under the pointer; for a clip frame the
    /// frame's own, as its contents are not painted.
    fn click_on_outline(&self, p: Point) -> bool {
        let Some(id) = self.hit_test_inside(p) else {
            return false;
        };
        let Ok((_, s)) = self.doc().shape(id) else {
            return false;
        };
        match &s.kind {
            ShapeKind::Group { .. } => self
                .leaf_of(id, p)
                .is_some_and(|leaf| self.on_outline(&leaf, p)),
            ShapeKind::ClipFrame { frame, .. } => {
                let mut frame = (**frame).clone();
                frame.transform_by(s.transform);
                self.on_outline(&frame, p)
            }
            _ => self.on_outline(s, p),
        }
    }

    /// Whether a click applying the sampled colour at `p` would colour
    /// the outline, for the pointer to show it (#5464): Shift held, the
    /// status bar's outline eyedropper, or the pointer on an outline. The
    /// pointer asks every frame, so the answer for a place is kept until
    /// the pointer, the zoom, the page or the drawing changes.
    pub fn applies_to_outline(&self, p: Option<Point>, shift: bool) -> bool {
        if shift || self.eyedropper_to_outline {
            return true;
        }
        if !self.settings.eyedropper_outline_click {
            return false;
        }
        let Some(p) = p else {
            return false;
        };
        let q = |v: f64| (v * 1000.0).round() as i64;
        let key = (
            q(p.x),
            q(p.y),
            q(f64::from(self.view.zoom)),
            self.page,
            self.engine.revision(),
        );
        match self.eyedropper_outline_hover.get() {
            Some((k, on)) if k == key => on,
            _ => {
                let on = self.click_on_outline(p);
                self.eyedropper_outline_hover.set(Some((key, on)));
                on
            }
        }
    }

    /// Apply a sampled colour to the object under `p`, to its outline when
    /// `outline` (a hairline is created when the object has none). Each
    /// outline, in a group too, keeps its width, dash and the rest.
    pub fn apply_color_at(&mut self, p: Point, c: Color, outline: bool) -> bool {
        let Some(id) = self.hit_test_inside(p) else {
            return false;
        };
        if outline {
            self.run(Command::PatchStroke {
                shapes: vec![id],
                stroke: Stroke {
                    color: c,
                    ..Stroke::default()
                },
                fields: vec![tracedraw_core::patch::StrokeField::Paint],
            });
        } else {
            self.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(c),
            });
        }
        true
    }

    /// Read every attribute group from the object under `p` (locked
    /// objects included).
    pub fn sample_attrs_at(&self, p: Point) -> Option<SampledAttrs> {
        self.sample_attrs_from(self.hit_test_to_read(p)?, p)
    }

    fn sample_attrs_from(&self, id: ShapeId, p: Point) -> Option<SampledAttrs> {
        let (_, s) = self.doc().shape(id).ok()?;
        // The outline, fill and text of the object clicked inside a
        // group or clip frame, which shows them (#1550: a group has none
        // of its own, and applying them took the fill and outline away);
        // the size, place and effects of the object as a whole.
        let shown = self
            .leaf_of(id, p)
            .unwrap_or_else(|| crate::copy_props::properties_source(s));
        let b = s.bounds();
        let text = match &shown.kind {
            ShapeKind::Text { spans, .. } => spans
                .iter()
                .find(|sp| !sp.text.is_empty())
                .or(spans.first())
                .cloned(),
            _ => None,
        };
        // A picture has no fill of its own: the colour of its pixels
        // clicked, as the Color Eyedropper reads it. Its fill (none)
        // made the objects it was applied to vanish (#6434).
        let picture_color = matches!(shown.kind, ShapeKind::Bitmap { .. })
            .then(|| self.sample_color_at(p, false))
            .flatten();
        let from_picture = picture_color.is_some();
        Some(SampledAttrs {
            fill: match picture_color {
                Some(c) => Fill::Solid(c),
                None => crate::copy_props::shown_fill(&shown),
            },
            stroke: crate::copy_props::shown_stroke(&shown),
            fill_source: (!from_picture).then(|| Box::new(shown.clone())),
            from_picture,
            text,
            width: b.width(),
            height: b.height(),
            rotation: rotation_of(s.transform),
            center: b.center(),
            opacity: s.opacity,
            shadow: s.shadow,
            effects: s.effects.clone(),
        })
    }

    /// Write the ticked groups of the sample to the object under `p`.
    pub fn apply_attrs_at(&mut self, p: Point, a: &SampledAttrs, g: AttrGroups) -> bool {
        let Some(id) = self.hit_test_inside(p) else {
            return false;
        };
        let Ok((_, s)) = self.doc().shape(id) else {
            return false;
        };
        let cmds = Self::attribute_commands(s, a, g);
        self.run_attribute_commands(&cmds)
    }

    fn run_attribute_commands(&mut self, cmds: &[Command]) -> bool {
        if cmds.is_empty() {
            return false;
        }
        if let Err(e) = self.engine.run_batch("Copy Attributes", cmds) {
            self.status = e.to_string();
            return false;
        }
        true
    }

    fn attribute_commands(
        s: &tracedraw_core::Shape,
        a: &SampledAttrs,
        g: AttrGroups,
    ) -> Vec<Command> {
        let id = s.id;
        let mut cmds = Vec::new();
        let shapes = vec![id];
        let targets = std::slice::from_ref(s);
        if g.fill {
            let src = a.fill_source.as_deref().unwrap_or(s);
            cmds.extend(crate::copy_props::fill_commands(&a.fill, src, targets));
        }
        if g.outline && !(a.from_picture && a.stroke.is_none()) {
            for mut command in crate::copy_props::clear_character_outlines(targets) {
                // Both colour resets replace the entire text kind. Do not
                // restore old character fills when clearing outlines.
                if let Command::SetShapeKind {
                    kind: ShapeKind::Text { spans, .. },
                    ..
                } = &mut command
                {
                    if g.fill {
                        for span in spans {
                            span.fill = None;
                        }
                    }
                }
                cmds.push(command);
            }
            cmds.push(Command::SetStroke {
                shapes: shapes.clone(),
                stroke: a.stroke.clone(),
            });
        }
        if g.text {
            if let Some(t) = &a.text {
                // The kind as the commands above left it (the
                // characters' own colours let go).
                let now = crate::copy_props::kind_after(&cmds, s);
                let mut kind = now.clone();
                if let ShapeKind::Text { spans, .. } = &mut kind {
                    for sp in spans.iter_mut() {
                        *sp = crate::copy_props::with_character_format(sp, t);
                    }
                    if kind != now {
                        cmds.push(Command::SetShapeKind { shape: id, kind });
                    }
                }
            }
        }
        if g.transparency && !g.effects {
            // The sampled transparency in place of the object's own; its
            // other effects stay.
            let mut effects: Vec<Effect> = s
                .effects
                .iter()
                .filter(|e| !matches!(e, Effect::Transparency { .. }))
                .cloned()
                .collect();
            effects.extend(
                a.effects
                    .iter()
                    .filter(|e| matches!(e, Effect::Transparency { .. }))
                    .cloned(),
            );
            if effects != s.effects {
                cmds.push(Command::SetEffects { shape: id, effects });
            }
            cmds.push(Command::SetOpacity {
                shapes: shapes.clone(),
                opacity: a.opacity,
            });
        }
        if g.effects {
            cmds.push(Command::SetOpacity {
                shapes: shapes.clone(),
                opacity: a.opacity,
            });
            cmds.push(Command::SetShadow {
                shapes: shapes.clone(),
                shadow: a.shadow,
            });
            cmds.push(Command::SetEffects {
                shape: id,
                effects: a.effects.clone(),
            });
        }
        // Transformations, about the object's centre: rotate to the sampled
        // angle, scale to the sampled size, then move to the sampled position.
        let b = s.bounds();
        let c = b.center();
        let mut t = Affine::IDENTITY;
        if g.rotation {
            t = Affine::rotate_about(a.rotation - rotation_of(s.transform), c) * t;
        }
        if g.size && b.width() > 1e-9 && b.height() > 1e-9 {
            let sx = a.width / b.width();
            let sy = a.height / b.height();
            t = Affine::translate(c.to_vec2())
                * Affine::scale_non_uniform(sx, sy)
                * Affine::translate(-c.to_vec2())
                * t;
        }
        if g.position {
            t = Affine::translate(a.center - c) * t;
        }
        if t != Affine::IDENTITY {
            cmds.push(Command::TransformShapes {
                shapes: shapes.clone(),
                transform: t,
            });
        }
        cmds
    }
    pub(crate) fn toggle_property_brush(&mut self) {
        self.property_brush = !self.property_brush;
        // Leaving the brush must not arm the ordinary eyedropper's
        // advanced settings (which may include size and position).
        self.eyedropper_apply = self.brush_source().is_some();
    }

    /// A style sample belongs to one drawing. A different tab may reuse
    /// the same shape ids. Do not let a click there apply the old sample.
    pub(crate) fn brush_source(&self) -> Option<ShapeId> {
        let (drawing, page, id) = self.eyedropper_source?;
        (self.property_brush
            && self.engine.instance() == drawing
            && page == self.page
            && self.eyedropper_attrs.is_some())
        .then_some(id)
    }

    pub(crate) fn cancel_brush_sample(&mut self) {
        self.eyedropper_source = None;
        self.eyedropper_attrs = None;
        self.eyedropper_apply = false;
    }

    /// Both a painted object and the explicit selection action go through
    /// the same all-or-nothing guard. Never fall back to the whole page.
    pub(crate) fn brush_attributes(&mut self, ids: &[ShapeId]) -> bool {
        use crate::assistant::guard;
        let (Some(source), Some(sample)) = (self.brush_source(), self.eyedropper_attrs.as_ref())
        else {
            self.status = crate::i18n::tr("hint.bar_attrs");
            return false;
        };
        let mut seen = std::collections::HashSet::new();
        let targets: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&id| id != source && seen.insert(id))
            .collect();
        let report = guard::check_ids(self, &targets, &guard::GuardPolicy::default());
        if report.total != targets.len() {
            self.status = crate::i18n::tr("eyedropper.invalid_targets");
            return false;
        }
        if !report.can_apply() {
            // The status bar has one line and no detailed guard list.
            self.status = match report.objects.iter().flat_map(|o| &o.issues).next() {
                Some(issue) if !report.read_only => issue.message(),
                _ => report.headline(),
            };
            return false;
        }
        // check_ids skips missing objects. A selection from an earlier
        // frame can also name an object outside this page or a group
        // containing a locked child. Reject the entire set in these cases.
        let layers = self.page_layers();
        let locked = self.locked_ids();
        let focus = self.focus_target();
        let mut cmds = Vec::new();
        for &id in &targets {
            let Ok((layer, shape)) = self.doc().shape(id) else {
                self.status = crate::i18n::tr("eyedropper.invalid_targets");
                return false;
            };
            if !layers.iter().any(|l| l.id == layer.id)
                || !self.layer_in_reach(layer.id)
                || self.outside_clip_edit(id)
                || locked.contains(&id)
                // A stale selection must obey the same scope as a click.
                // In a focused container only children can be picked, and
                // the strict guard above already rejects loose children.
                || focus.is_some_and(|f| {
                    id != f
                        || matches!(shape.kind, ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. })
                })
            {
                self.status = crate::i18n::tr("eyedropper.invalid_targets");
                return false;
            }
            // The ordinary eyedropper still honours its saved advanced
            // options. The brush never applies transforms or other effects.
            cmds.extend(Self::attribute_commands(
                shape,
                sample,
                AttrGroups::default(),
            ));
        }
        if !self.run_attribute_commands(&cmds) {
            return false;
        }
        self.status = crate::i18n::trf("eyedropper.applied", &[("n", &targets.len().to_string())]);
        true
    }

    /// Clicks of both eyedropper tools. In Select mode a click samples and
    /// switches to Apply mode; in Apply mode a click applies. For the
    /// colour eyedropper Shift reads or writes the outline colour; for the
    /// attributes eyedropper Shift samples again for this click. With
    /// `resample` (Ctrl held, #1302) either tool samples again in Apply
    /// mode; the colour eyedropper's Ctrl+Shift+click reads the outline
    /// first.
    pub fn eyedropper_click(&mut self, p: Point, attributes: bool, shift: bool, resample: bool) {
        if attributes {
            if self.property_brush && self.brush_source().is_some() && !shift && !resample {
                // A locked shape on top must block the click, not let it
                // through to the object below. In focus, try the empty
                // interior of that object alone, never the entire page.
                let target = self.hit_test_to_read(p).or_else(|| {
                    let Some(id) = self.focus_target() else {
                        return self.hit_test_inside(p);
                    };
                    let (_, s) = self.doc().shape(id).ok()?;
                    (s.bounds().contains(p) && crate::tools2::point_in_path(&s.page_path(), p))
                        .then_some(id)
                });
                if let Some(id) = target {
                    self.brush_attributes(&[id]);
                }
                return;
            }
            let apply = !self.property_brush
                && self.eyedropper_apply
                && self.eyedropper_attrs.is_some()
                && !shift
                && !resample;
            if apply {
                if let Some(a) = self.eyedropper_attrs.clone() {
                    let g = self.eyedropper_groups;
                    self.apply_attrs_at(p, &a, g);
                }
                // Back to sampling by itself, where the bar asks for it:
                // no key has to be held (#2380).
                if self.settings.eyedropper_sample_after_apply {
                    self.eyedropper_apply = false;
                }
            } else if let Some(id) = self.hit_test_to_read(p) {
                let Some(a) = self.sample_attrs_from(id, p) else {
                    return;
                };
                self.eyedropper_source = Some((self.engine.instance(), self.page, id));
                self.eyedropper_attrs = Some(a);
                self.eyedropper_apply = true;
                self.status = crate::i18n::tr("status.sampled_attrs");
            }
        } else if self.mask.picking {
            self.pick_mask_color_at(p);
        } else {
            let apply = self.eyedropper_apply && self.eyedropper_color.is_some() && !resample;
            // Started from the status bar's outline part: the colour goes
            // to the outline, as with Shift (#4671); sampling still reads
            // the fill first.
            let to_outline = shift || self.eyedropper_to_outline;
            if apply {
                if let Some(c) = self.eyedropper_color {
                    // A plain click on an outline colours the outline, as
                    // sampling reads it there (#5464).
                    let on_outline =
                        self.settings.eyedropper_outline_click && self.click_on_outline(p);
                    self.apply_color_at(p, c, to_outline || on_outline);
                }
                if self.settings.eyedropper_sample_after_apply {
                    self.eyedropper_apply = false;
                }
            } else if let Some(c) = self.sample_color_at(p, shift) {
                // Read from an object of the selection (the picture just
                // placed, still selected): the colour is kept for Apply,
                // not put back onto that selection. On a picture it went
                // in as the picture's fill, the picture itself changed
                // and nothing was left to apply elsewhere (#4166).
                let from_selection = self
                    .hit_test_to_read(p)
                    .is_some_and(|id| self.selection.contains(&id));
                if from_selection {
                    self.keep_sampled_color(c);
                } else {
                    self.took_sampled_color(c, to_outline);
                }
            }
        }
    }

    /// A click of the Color Eyedropper with Options > Edit > "Eyedropper
    /// colours the selection" on and objects selected (#5666): a plain
    /// click gives them the fill and outline of the object clicked, one
    /// undo step; Shift+click gives them the colour clicked on as their
    /// fill or outline, whichever X chose, Alt the other one. False when
    /// the click is left to the eyedropper as usual: the option off,
    /// nothing selected, a click on the selection itself or on nothing.
    pub fn eyedropper_to_selection_click(&mut self, p: Point, shift: bool, alt: bool) -> bool {
        if !self.settings.eyedropper_to_selection || self.selection.is_empty() || self.mask.picking
        {
            return false;
        }
        let Some(id) = self.hit_test_to_read(p) else {
            return false;
        };
        if self.selection.contains(&id) {
            return false;
        }
        let targets: Vec<tracedraw_core::Shape> =
            self.selected_rc().as_ref().clone();
        if targets.is_empty() {
            return false;
        }
        if shift || alt {
            let Some(c) = self.sample_color_at(p, false) else {
                return false;
            };
            self.keep_sampled_color(c);
            if self.color_target_outline != alt {
                self.apply_outline_color(Some(c));
            } else {
                self.apply_fill(Fill::Solid(c));
            }
            return true;
        }
        let Some(a) = self.sample_attrs_at(p) else {
            return false;
        };
        let src = a.fill_source.as_deref().cloned().unwrap_or_else(|| targets[0].clone());
        let mut cmds = crate::copy_props::fill_commands(&a.fill, &src, &targets);
        cmds.extend(crate::copy_props::clear_character_outlines(&targets));
        cmds.push(Command::SetStroke {
            shapes: targets.iter().map(|t| t.id).collect(),
            stroke: a.stroke.clone(),
        });
        if let Err(e) = self.engine.run_batch("Copy Attributes", &cmds) {
            self.status = e.to_string();
            return false;
        }
        if let Fill::Solid(c) = a.fill {
            self.keep_sampled_color(c);
        }
        self.eyedropper_apply = false;
        true
    }

    /// X with Options > Edit > "X, Shift+X and D for fill and outline"
    /// on (#5666): the Color Eyedropper's Shift+click colours the outline
    /// instead of the fill, or the fill again.
    pub fn toggle_color_target(&mut self) {
        self.color_target_outline = !self.color_target_outline;
        self.status = crate::i18n::tr(if self.color_target_outline {
            "status.color_target_outline"
        } else {
            "status.color_target_fill"
        });
    }

    /// D with the same option on (#5666): the selected objects take the
    /// fill and outline new objects of their kind get (Default
    /// Properties), one undo step.
    pub fn default_fill_outline(&mut self) {
        let targets: Vec<tracedraw_core::Shape> =
            self.selected_rc().as_ref().clone();
        let mut cmds = Vec::new();
        for t in &targets {
            let mut d = t.clone();
            self.apply_defaults(&mut d);
            let one = std::slice::from_ref(t);
            cmds.extend(crate::copy_props::fill_commands(&d.fill, &d, one));
            cmds.extend(crate::copy_props::clear_character_outlines(one));
            cmds.push(Command::SetStroke {
                shapes: vec![t.id],
                stroke: d.stroke.clone(),
            });
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Copy Attributes", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The Color Eyedropper's sampled colour kept for Apply and shown in
    /// the Color docker, without going onto the selection.
    fn keep_sampled_color(&mut self, c: Color) {
        self.eyedropper_color = Some(c);
        self.eyedropper_apply = true;
        crate::ui::color_docker::take_sampled_color(self, c);
        self.status = crate::i18n::trf(
            "status.sampled_color",
            &[("c", &crate::app::color_description(c))],
        );
    }

    /// A colour the Color Eyedropper sampled, from an object or from the
    /// window's pixels (#3040): it is kept, the tool goes on to Apply, and
    /// with objects selected it goes straight onto them.
    pub fn took_sampled_color(&mut self, c: Color, shift: bool) {
        self.keep_sampled_color(c);
        // With objects selected the colour goes straight onto them, as a
        // palette swatch would: the fill, or the outline with Shift, in
        // one undo step (#2551).
        if !self.selection.is_empty() {
            if shift {
                self.apply_outline_color(Some(c));
            } else {
                self.apply_fill(Fill::Solid(c));
            }
            // Done with the eyedropper where its bar asks for it: the Pick
            // tool comes back, the objects still selected (#3995).
            if self.settings.eyedropper_pick_after_apply && !self.eyedropper_screen {
                self.set_tool(crate::tools::Tool::Pick);
            }
            // One colour taken by the One-Shot Color Eyedropper (#6565):
            // the tool used before it comes back.
            if self.eyedropper_one_shot && self.tool == crate::tools::Tool::ColorEyedropper {
                let back = match self.previous_tool {
                    crate::tools::Tool::ColorEyedropper => crate::tools::Tool::Pick,
                    t => t,
                };
                self.set_tool(back);
            }
        }
        self.eyedropper_one_shot = false;
    }

    /// The One-Shot Color Eyedropper command (#6565, no shortcut at
    /// first): the Color Eyedropper, sampling, for one colour. A click on
    /// the drawing (or pressed in the window and let go anywhere on the
    /// screen, where the system lets the screen be read) gives the
    /// selection that colour as its fill, Shift+click as its outline, and
    /// the tool used before comes back. With nothing selected the colour
    /// is kept for Apply, as the Color Eyedropper does.
    pub fn one_shot_eyedropper(&mut self) {
        self.docker_eyedropper();
        self.eyedropper_one_shot = true;
        self.status = crate::i18n::tr("menu.tools.one_shot_eyedropper_desc");
    }

    /// The Color docker's eyedropper button: the Color Eyedropper tool,
    /// sampling. After a colour was picked the tool stays in Apply mode
    /// (the bucket), and the button only chose the tool again, so it could
    /// not go back to picking (discussion #2673). The colour picked last
    /// is kept for the docker's "Use" button.
    pub fn docker_eyedropper(&mut self) {
        self.set_tool(crate::tools::Tool::ColorEyedropper);
        self.eyedropper_apply = false;
        self.mask.picking = false;
        self.eyedropper_to_outline = false;
    }

    /// The eyedroppers beside the status bar's fill and outline (#4671):
    /// the Color Eyedropper, sampling; the colour then goes to the fill
    /// of the objects clicked, or to their outline from the outline part.
    pub fn status_eyedropper(&mut self, outline: bool) {
        self.docker_eyedropper();
        self.eyedropper_to_outline = outline;
    }

    /// Esc or the Select Color button: back to sampling.
    pub fn eyedropper_reset(&mut self) {
        self.eyedropper_color = None;
        self.cancel_brush_sample();
        self.property_brush = false;
        self.mask.picking = false;
    }

    /// The eyedropper of Image > Color Mask: the next click on the
    /// drawing picks the colour for the slot chosen in the docker.
    pub fn start_mask_color_pick(&mut self) {
        self.mask.picking = true;
        self.set_tool(crate::tools::Tool::ColorEyedropper);
    }

    /// A click of the Color Mask's eyedropper (#2479): the colour under
    /// `p` (a picture's pixel) goes into the chosen slot, which is turned
    /// on, and the tool used before comes back, the picture still
    /// selected for Apply. Each
    /// pick samples: the second one applied the first colour to the
    /// picture as a fill instead, the Colour Eyedropper being in its
    /// Apply mode, so only one colour of an imported picture could be
    /// picked. A click on nothing keeps the eyedropper waiting.
    fn pick_mask_color_at(&mut self, p: Point) {
        use crate::bitmap_fx::MASK_SLOTS;
        let Some(c) = self.sample_color_at(p, false) else {
            return;
        };
        let i = self.mask.picked.min(MASK_SLOTS - 1);
        self.mask.slots[i].color = c;
        self.mask.slots[i].on = true;
        self.mask.seen = Some(c);
        self.mask.picking = false;
        self.status = crate::i18n::trf(
            "status.sampled_color",
            &[("c", &crate::app::color_description(c))],
        );
        let back = match self.previous_tool {
            crate::tools::Tool::ColorEyedropper => crate::tools::Tool::Pick,
            t => t,
        };
        self.set_tool(back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn rect(app: &mut App, r: Rect) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        })
        .expect("shape")
    }

    #[test]
    fn property_brush_preserves_geometry_and_undoes_every_target_in_one_step() {
        use tracedraw_core::geometry::Size;
        let mut app = App::headless();
        let text = |span, x| ShapeKind::Text {
            spans: vec![span],
            origin: Point::new(x, 20.0),
            frame: Some(Size::new(30.0 + x, 18.0)),
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        };
        let mut from = TextSpan::new("Source", "Sans", 18.0);
        from.bold = true;
        from.italic = true;
        let fill = Fill::Solid(Color::rgb8(17, 59, 126));
        let stroke = Stroke::new(Color::rgb8(74, 17, 66), 0.8);
        from.fill = Some(fill.clone());
        from.outline = Some(stroke.clone());
        let source = app.new_shape(text(from, 0.0)).unwrap();
        app.run(Command::SetOpacity {
            shapes: vec![source],
            opacity: 0.4,
        });
        let mask = Effect::Transparency {
            mask: Fill::Fountain(Default::default()),
            merge: tracedraw_core::live::MergeMode::Multiply,
            target: 2,
        };
        app.run(Command::SetEffects {
            shape: source,
            effects: vec![mask.clone()],
        });
        let mut old = TextSpan::new("Keep me", "Serif", 11.0);
        old.fill = Some(Fill::Solid(Color::rgb8(255, 10, 5)));
        old.outline = Some(Stroke::new(Color::rgb8(10, 240, 0), 0.3));
        let word = app.new_shape(text(old, 40.0)).unwrap();
        let box_id = rect(&mut app, Rect::new(10.0, 70.0, 55.0, 85.0));
        app.select(vec![word, box_id]);
        let selection = app.selection.clone();
        let snapshot =
            |app: &App| [source, word, box_id].map(|id| app.doc().find_shape(id).unwrap().clone());
        let before = snapshot(&app);
        let depth = app.engine.undo_len();
        app.property_brush = true;
        // Resolve the text directly so the test does not rely on the host's fonts.
        app.eyedropper_attrs = app.sample_attrs_from(source, Point::new(2.0, 22.0));
        app.eyedropper_source = Some((app.engine.instance(), app.page, source));
        assert!(app.brush_attributes(&[source, word, box_id, word]));
        assert_eq!(app.selection, selection);
        assert_eq!(app.engine.undo_len(), depth + 1);
        let after = snapshot(&app);
        assert_eq!(after[0], before[0]);
        for i in 1..=2 {
            assert_eq!(after[i].fill, fill);
            assert_eq!(after[i].stroke.as_ref(), Some(&stroke));
            assert_eq!(after[i].opacity, 0.4);
            assert_eq!(after[i].effects, vec![mask.clone()]);
            assert_eq!(after[i].transform, before[i].transform);
        }
        assert_eq!(after[2].kind, before[2].kind);
        let ShapeKind::Text {
            spans,
            origin,
            frame,
            ..
        } = &after[1].kind
        else {
            panic!("text")
        };
        assert_eq!(*origin, Point::new(40.0, 20.0));
        assert_eq!(*frame, Some(Size::new(70.0, 18.0)));
        assert_eq!(spans[0].text, "Keep me");
        assert_eq!(spans[0].font_family, "Sans");
        assert_eq!(spans[0].size_pt, 18.0);
        assert!(spans[0].bold && spans[0].italic);
        assert!(spans[0].fill.is_none() && spans[0].outline.is_none());
        app.undo();
        assert_eq!(snapshot(&app), before);
        app.redo();
        assert_eq!(snapshot(&app), after);
    }

    #[test]
    fn property_brush_repeats_resamples_and_cancels_without_copying_transforms() {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        app.settings.eyedropper_sample_after_apply = true;
        app.property_brush = true;
        app.eyedropper_groups.size = true;
        app.eyedropper_groups.rotation = true;
        app.eyedropper_groups.position = true;
        app.eyedropper_groups.effects = true;
        let options = app.eyedropper_groups;
        let src = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 20.0));
        let a = rect(&mut app, Rect::new(40.0, 0.0, 65.0, 10.0));
        let b = rect(&mut app, Rect::new(80.0, 0.0, 95.0, 15.0));
        let fill = Fill::Solid(Color::rgb8(167, 11, 35));
        app.run(Command::SetFill {
            shapes: vec![src],
            fill: fill.clone(),
        });
        let n = app.engine.undo_len();
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert_eq!(app.brush_source(), Some(src));
        assert!(!app.brush_attributes(&[src]));
        for (i, (id, x)) in [(a, 45.0), (b, 85.0)].into_iter().enumerate() {
            let before = app.doc().find_shape(id).unwrap().bounds();
            app.eyedropper_click(Point::new(x, 5.0), true, false, false);
            assert_eq!(app.engine.undo_len(), n + i + 1);
            let t = app.doc().find_shape(id).unwrap();
            assert_eq!(t.fill, fill);
            assert_eq!(t.bounds(), before);
        }
        app.eyedropper_click(Point::new(45.0, 5.0), true, true, false);
        assert_eq!(app.brush_source(), Some(a));
        app.cancel_brush_sample();
        assert!(!app.brush_attributes(&[b]));
        assert!(app.eyedropper_attrs.is_none());
        app.eyedropper_click(Point::new(85.0, 5.0), true, false, false);
        assert_eq!(app.brush_source(), Some(b));
        app.toggle_property_brush();
        assert!(!app.property_brush && !app.eyedropper_apply);
        // The next ordinary click samples instead of transferring b's size.
        app.eyedropper_click(Point::new(45.0, 5.0), true, false, false);
        app.toggle_property_brush();
        assert_eq!(app.brush_source(), Some(a));
        app.eyedropper_reset();
        assert!(!app.property_brush && app.brush_source().is_none());
        assert_eq!(app.eyedropper_groups, options);
        assert_eq!(app.engine.undo_len(), n + 2);
    }

    #[test]
    fn property_brush_rejects_mixed_stale_and_other_drawing_targets() {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        app.property_brush = true;
        let src = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let r = Rect::new(40.0, 0.0, 55.0, 15.0);
        let a = rect(&mut app, r);
        let b = rect(&mut app, r);
        app.run(Command::SetOpacity {
            shapes: vec![src],
            opacity: 0.25,
        });
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert_eq!(app.brush_source(), Some(src));
        let before = app.doc().find_shape(a).unwrap().clone();
        app.run(Command::SetLocked {
            shapes: vec![b],
            locked: true,
        });
        let n = app.engine.undo_len();
        assert!(!app.brush_attributes(&[a, b]));
        app.eyedropper_click(Point::new(45.0, 5.0), true, false, false);
        assert_eq!(app.engine.undo_len(), n);
        app.run(Command::SetLocked {
            shapes: vec![b],
            locked: false,
        });
        app.run(Command::SetVisible {
            shapes: vec![b],
            visible: false,
        });
        let depth = app.engine.undo_len();
        assert!(!app.brush_attributes(&[a, b]));
        assert!(!app.brush_attributes(&[a, ShapeId(u64::MAX)]));
        assert_eq!(app.doc().find_shape(a), Some(&before));
        assert_eq!(app.engine.undo_len(), depth);
        // Simulate a late failure after a valid command in the same batch.
        assert!(!app.run_attribute_commands(&[
            Command::SetOpacity {
                shapes: vec![a],
                opacity: 0.25
            },
            Command::SetOpacity {
                shapes: vec![ShapeId(u64::MAX)],
                opacity: 0.5
            },
        ]));
        assert_eq!(app.doc().find_shape(a), Some(&before));
        assert_eq!(app.engine.undo_len(), depth);
        app.open_document(tracedraw_core::Document::default(), None);
        let other = rect(&mut app, r);
        assert!(app.brush_source().is_none());
        assert!(!app.brush_attributes(&[other]));
        assert_eq!(app.engine.undo_len(), 1);
    }

    fn sampled_property_brush() -> (App, ShapeId, ShapeId, ShapeId) {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        app.property_brush = true;
        let src = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let target = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let outside = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        app.run(Command::SetOpacity {
            shapes: vec![src],
            opacity: 0.25,
        });
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert_eq!(app.brush_source(), Some(src));
        (app, src, target, outside)
    }

    #[test]
    fn property_brush_focus_blocks_click_through_and_still_paints_the_focused_object() {
        let (mut app, _, target, outside) = sampled_property_brush();
        app.focus_on(target);
        let depth = app.engine.undo_len();
        let original = app.doc().find_shape(outside).unwrap().clone();
        let miss = Point::new(45.0, 5.0);
        assert_eq!(app.hit_test_to_read(miss), None);
        app.eyedropper_click(miss, true, false, false);
        assert_eq!(app.engine.undo_len(), depth);
        assert_eq!(app.doc().find_shape(outside), Some(&original));
        app.eyedropper_click(Point::new(25.0, 5.0), true, false, false);
        assert_eq!(app.doc().find_shape(target).unwrap().opacity, 0.25);
        assert_eq!(app.engine.undo_len(), depth + 1);
        // With the normal pick setting, the inside of an empty outline
        // still accepts a brush click on the focused object itself.
        app.exit_focus();
        app.settings.treat_all_filled = false;
        app.run(Command::SetFill {
            shapes: vec![outside],
            fill: Fill::None,
        });
        app.focus_on(outside);
        assert_eq!(app.hit_test_to_read(miss), None);
        app.eyedropper_click(miss, true, false, false);
        assert_eq!(app.doc().find_shape(outside).unwrap().opacity, 0.25);
    }

    #[test]
    fn property_brush_focus_rejects_a_stale_mixed_selection_as_one_batch() {
        let (mut app, _, a, b) = sampled_property_brush();
        let snapshot = |app: &App| [a, b].map(|id| app.doc().find_shape(id).unwrap().clone());
        let before = snapshot(&app);
        let depth = app.engine.undo_len();
        app.focus_on(a);
        assert!(!app.brush_attributes(&[a, b]));
        app.exit_focus();
        app.clip_frame_edit = Some((b, Default::default()));
        assert!(!app.brush_attributes(&[a, b]));
        assert_eq!(snapshot(&app), before);
        assert_eq!(app.engine.undo_len(), depth);
        app.clip_frame_edit = None;
        assert!(app.brush_attributes(&[a, b]));
        assert_eq!(app.engine.undo_len(), depth + 1);
    }

    #[test]
    fn property_brush_focus_never_replaces_a_group_member_with_its_parent() {
        let (mut app, src, a, b) = sampled_property_brush();
        let fill = Fill::Solid(Color::rgb8(34, 71, 123));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: fill.clone(),
        });
        app.run(Command::Group { shapes: vec![a, b] });
        let group = app.doc().ancestors(a)[0];
        let on_member = Point::new(25.0, 5.0);
        app.focus_on(group);
        let before = app.doc().find_shape(group).unwrap().clone();
        let depth = app.engine.undo_len();
        assert_eq!(app.hit_test_to_read(on_member), Some(a));
        // The strict guard blocks edits to loose children. Neither a click
        // on one nor a stale selection of the whole group may paint it.
        app.eyedropper_click(on_member, true, false, false);
        assert!(!app.brush_attributes(&[group]));
        assert_eq!(app.doc().find_shape(group), Some(&before));
        assert_eq!(app.engine.undo_len(), depth);
        app.exit_focus();
        // Normal sampling still reads the exact child under the pointer.
        app.eyedropper_click(on_member, true, true, false);
        assert_eq!(app.brush_source(), Some(group));
        assert!(app.brush_attributes(&[src]));
        assert_eq!(app.doc().find_shape(src).unwrap().fill, fill);
    }

    /// #4051: a gradient is read where it is sampled, a half transparent
    /// object with what shows through it; a plain fill keeps its colour.
    #[test]
    fn gradients_and_transparency_are_read_as_shown() {
        use tracedraw_core::style::{Fountain, FountainKind};
        let mut app = App::headless();
        let ramp = rect(&mut app, Rect::new(0.0, 0.0, 100.0, 20.0));
        app.run(Command::SetFill {
            shapes: vec![ramp],
            fill: Fill::Fountain(Fountain::two(
                FountainKind::Linear,
                Color::rgb8(0, 0, 0),
                Color::rgb8(255, 255, 255),
                0.0,
            )),
        });
        app.select(Vec::new());
        let grey = |c: Color| c.to_rgb8()[0];
        let left = app.sample_color_at(Point::new(10.0, 10.0), false).expect("left");
        let right = app.sample_color_at(Point::new(90.0, 10.0), false).expect("right");
        assert!(grey(left) < 60 && grey(right) > 195, "{left:?} {right:?}");
        // Blue at half opacity over red reads as their mix.
        let red = rect(&mut app, Rect::new(0.0, 30.0, 40.0, 60.0));
        app.run(Command::SetFill {
            shapes: vec![red],
            fill: Fill::Solid(Color::rgb8(255, 0, 0)),
        });
        let blue = rect(&mut app, Rect::new(20.0, 30.0, 60.0, 60.0));
        app.run(Command::SetFill {
            shapes: vec![blue],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        app.run(Command::SetOpacity {
            shapes: vec![blue],
            opacity: 0.5,
        });
        app.select(Vec::new());
        let [r, g, b] = app
            .sample_color_at(Point::new(30.0, 45.0), false)
            .expect("mix")
            .to_rgb8();
        assert!(r > 90 && r < 170 && b > 90 && b < 170 && g < 40, "{r} {g} {b}");
        // Over the paper, half blue reads light blue.
        let [r, _, b] = app
            .sample_color_at(Point::new(50.0, 45.0), false)
            .expect("light")
            .to_rgb8();
        assert!(r > 90 && b > 240, "{r} {b}");
        // A plain fill keeps its own colour, in its own model.
        let cmyk = rect(&mut app, Rect::new(70.0, 30.0, 90.0, 60.0));
        let c = Color::Cmyk {
            c: 1.0,
            m: 0.0,
            y: 0.0,
            k: 0.0,
        };
        app.run(Command::SetFill {
            shapes: vec![cmyk],
            fill: Fill::Solid(c),
        });
        app.select(Vec::new());
        assert_eq!(app.sample_color_at(Point::new(80.0, 45.0), false), Some(c));
        // #4403: a gradient of CMYK colours reads in CMYK, its cyan end
        // mostly cyan ink.
        let ramp = rect(&mut app, Rect::new(0.0, 70.0, 100.0, 90.0));
        app.run(Command::SetFill {
            shapes: vec![ramp],
            fill: Fill::Fountain(Fountain::two(
                FountainKind::Linear,
                c,
                Color::Cmyk {
                    c: 0.0,
                    m: 0.0,
                    y: 1.0,
                    k: 0.0,
                },
                0.0,
            )),
        });
        app.select(Vec::new());
        match app.sample_color_at(Point::new(5.0, 80.0), false) {
            Some(Color::Cmyk { c, y, .. }) => assert!(c > 0.6 && y < 0.4, "{c} {y}"),
            other => panic!("not CMYK: {other:?}"),
        }
    }

    /// #5661: with the option on, a see-through shape or picture gives
    /// its own colour, not the mix with what shows through; off (the
    /// default) it reads as shown, and a gradient always does.
    #[test]
    fn see_through_objects_give_their_own_colour_when_asked() {
        let mut app = App::headless();
        assert!(!app.settings.eyedropper_through_transparency);
        let red = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 30.0));
        app.run(Command::SetFill {
            shapes: vec![red],
            fill: Fill::Solid(Color::rgb8(255, 0, 0)),
        });
        let blue = rect(&mut app, Rect::new(20.0, 0.0, 60.0, 30.0));
        app.run(Command::SetFill {
            shapes: vec![blue],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        app.run(Command::SetOpacity {
            shapes: vec![blue],
            opacity: 0.5,
        });
        // A picture of one orange, half see-through, beside them.
        let mut img = image::RgbaImage::new(8, 8);
        for px in img.pixels_mut() {
            *px = image::Rgba([240, 120, 40, 255]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("png");
        let pic = app.engine.new_shape_id();
        let mut shape = tracedraw_core::Shape::new(
            pic,
            ShapeKind::Bitmap {
                rect: Rect::new(70.0, 0.0, 100.0, 30.0),
                width_px: 8,
                height_px: 8,
                png: png.into(),
                fx: None,
            },
        );
        shape.fill = Fill::None;
        shape.stroke = None;
        let layer = app.active_layer().expect("a layer");
        app.run(Command::AddShape { layer, shape });
        app.run(Command::SetOpacity {
            shapes: vec![pic],
            opacity: 0.5,
        });
        app.select(Vec::new());
        let over_red = Point::new(30.0, 15.0);
        let on_picture = Point::new(85.0, 15.0);
        let [r, _, b] = app.sample_color_at(over_red, false).expect("mix").to_rgb8();
        assert!(r > 90 && b < 170, "off: read as shown, {r} {b}");
        let [r, g, _] = app.sample_color_at(on_picture, false).expect("pale").to_rgb8();
        assert!(r > 240 && g > 170, "off: the picture's pale mix with the paper, {r} {g}");
        app.settings.eyedropper_through_transparency = true;
        assert_eq!(
            app.sample_color_at(over_red, false),
            Some(Color::rgb8(0, 0, 255)),
            "the see-through shape's own fill"
        );
        assert_eq!(
            app.sample_color_at(on_picture, false),
            Some(Color::rgb8(240, 120, 40)),
            "the see-through picture's own pixel"
        );
    }

    /// #4672: a colour shown on screen reads back as the inks of the
    /// objects there, exactly for a colour of those inks.
    #[test]
    fn a_shown_cmyk_colour_reads_back_as_its_inks() {
        let cmyk = |c: f32, m: f32, y: f32, k: f32| Color::Cmyk { c, m, y, k };
        for (col, inks) in [
            (cmyk(0.0, 0.0, 1.0, 0.0), [false, true, true, false]),
            (cmyk(0.0, 1.0, 1.0, 0.0), [false, true, true, false]),
            (cmyk(1.0, 1.0, 0.0, 0.0), [true, true, false, false]),
            (cmyk(1.0, 0.0, 0.0, 0.0), [true, true, false, false]),
            (cmyk(1.0, 0.0, 1.0, 0.0), [true, true, true, false]),
            (cmyk(0.0, 0.5, 1.0, 0.0), [false, true, true, false]),
            (cmyk(0.0, 0.0, 0.0, 0.5), [false, false, false, true]),
        ] {
            let back = cmyk_shown_as(col.to_rgb_f32(), inks);
            let (Color::Cmyk { c, m, y, k }, Color::Cmyk { c: c0, m: m0, y: y0, k: k0 }) =
                (back, col)
            else {
                panic!("{back:?}")
            };
            for (a, b) in [(c, c0), (m, m0), (y, y0), (k, k0)] {
                assert!((a - b).abs() < 0.011, "{col:?} read {back:?}");
            }
        }
    }

    /// #4672: a CMYK gradient reads its own inks at its ends (yellow
    /// C0 M0 Y100 came back C3 M0 Y88), and a drop shadow cast over the
    /// object beneath darkens what is read there.
    /// #4784: a screen colour a level or two off an ink amount the
    /// colours there use reads back as that amount: Y100 at the end of a
    /// red to yellow gradient, cyan and yellow overprinted as C100 Y100.
    #[test]
    fn cmyk_readings_snap_to_the_inks_in_use() {
        let cmyk = |c: f32, m: f32, y: f32, k: f32| Color::Cmyk { c, m, y, k };
        let red = cmyk(0.0, 1.0, 1.0, 0.0);
        let yellow = cmyk(0.0, 0.0, 1.0, 0.0);
        let cyan = cmyk(1.0, 0.0, 0.0, 0.0);
        let near = |col: Color, d: f32| {
            let o = col.to_rgb_f32();
            [o[0], (o[1] - d / 255.0).max(0.0), o[2]]
        };
        let rgb = near(yellow, 1.0);
        let read = snap_to_known_inks(cmyk_shown_as(rgb, inks_of(&[red, yellow])), rgb, &[red, yellow]);
        assert_eq!(read, yellow);
        let both = cmyk(1.0, 0.0, 1.0, 0.0);
        let rgb = near(both, 1.0);
        let read = snap_to_known_inks(cmyk_shown_as(rgb, inks_of(&[cyan, yellow])), rgb, &[cyan, yellow]);
        assert_eq!(read, both);
    }

    #[test]
    fn cmyk_gradients_and_shadows_read_as_shown() {
        use tracedraw_core::style::{Fountain, FountainKind};
        let mut app = App::headless();
        let red = Color::Cmyk { c: 0.0, m: 1.0, y: 1.0, k: 0.0 };
        let yellow = Color::Cmyk { c: 0.0, m: 0.0, y: 1.0, k: 0.0 };
        let ramp = rect(&mut app, Rect::new(0.0, 0.0, 100.0, 20.0));
        app.run(Command::SetFill {
            shapes: vec![ramp],
            fill: Fill::Fountain(Fountain::two(FountainKind::Linear, red, yellow, 0.0)),
        });
        app.select(Vec::new());
        match app.sample_color_at(Point::new(99.5, 10.0), false) {
            Some(Color::Cmyk { c, m, y, k }) => {
                assert!(c == 0.0 && k == 0.0 && m < 0.03 && y > 0.98, "{c} {m} {y} {k}")
            }
            other => panic!("not CMYK: {other:?}"),
        }
        match app.sample_color_at(Point::new(0.5, 10.0), false) {
            Some(Color::Cmyk { c, m, y, k }) => {
                assert!(c == 0.0 && k == 0.0 && m > 0.97 && y > 0.98, "{c} {m} {y} {k}")
            }
            other => panic!("not CMYK: {other:?}"),
        }
        // A square, and a circle over it casting a shadow down and right.
        let square = rect(&mut app, Rect::new(0.0, 40.0, 60.0, 100.0));
        let cyan = Color::Cmyk { c: 1.0, m: 0.0, y: 0.0, k: 0.0 };
        app.run(Command::SetFill {
            shapes: vec![square],
            fill: Fill::Solid(cyan),
        });
        let caster = rect(&mut app, Rect::new(10.0, 50.0, 40.0, 80.0));
        app.run(Command::SetFill {
            shapes: vec![caster],
            fill: Fill::Solid(Color::Cmyk { c: 1.0, m: 1.0, y: 0.0, k: 0.0 }),
        });
        let mut sh = tracedraw_core::Shadow::default();
        sh.color = Color::Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 1.0 };
        sh.offset = tracedraw_core::geometry::Vec2::new(4.0, 4.0);
        sh.blur = 0.0;
        sh.opacity = 0.5;
        app.run(Command::SetShadow {
            shapes: vec![caster],
            shadow: Some(sh),
        });
        app.select(Vec::new());
        // Just past the caster's corner, in its shadow: darker than cyan.
        let p = Point::new(42.0, 82.0);
        let read = app.sample_color_at(p, false).expect("read");
        assert_ne!(read, cyan, "the shadow was left out");
        let [r0, g0, b0] = cyan.to_rgb8();
        let [r, g, b] = read.to_rgb8();
        assert!(u32::from(r) + u32::from(g) + u32::from(b) + 30 < u32::from(r0) + u32::from(g0) + u32::from(b0), "{read:?}");
        // Away from the shadow the square reads its own cyan.
        assert_eq!(app.sample_color_at(Point::new(55.0, 45.0), false), Some(cyan));
    }

    /// #4438: a gradient, a see-through fill and a drop shadow read in
    /// the model their colours were made in, HSB, Lab or CMYK, not RGB;
    /// colours of mixed models read in RGB.
    #[test]
    fn shown_colours_read_in_the_model_they_were_made_in() {
        use tracedraw_core::style::{Fountain, FountainKind};
        let mut app = App::headless();
        let hsb = rect(&mut app, Rect::new(0.0, 0.0, 100.0, 20.0));
        app.run(Command::SetFill {
            shapes: vec![hsb],
            fill: Fill::Fountain(Fountain::two(
                FountainKind::Linear,
                Color::Hsb { h: 0.0, s: 1.0, b: 1.0 },
                Color::Hsb { h: 240.0, s: 1.0, b: 1.0 },
                0.0,
            )),
        });
        let lab = rect(&mut app, Rect::new(0.0, 30.0, 40.0, 50.0));
        app.run(Command::SetFill {
            shapes: vec![lab],
            fill: Fill::Solid(Color::Lab { l: 50.0, a: 60.0, b: 30.0 }),
        });
        app.run(Command::SetOpacity {
            shapes: vec![lab],
            opacity: 0.5,
        });
        let mixed = rect(&mut app, Rect::new(0.0, 60.0, 100.0, 80.0));
        app.run(Command::SetFill {
            shapes: vec![mixed],
            fill: Fill::Fountain(Fountain::two(
                FountainKind::Linear,
                Color::Hsb { h: 0.0, s: 1.0, b: 1.0 },
                Color::rgb8(0, 0, 255),
                0.0,
            )),
        });
        let shadowed = rect(&mut app, Rect::new(120.0, 40.0, 140.0, 60.0));
        app.run(Command::SetFill {
            shapes: vec![shadowed],
            fill: Fill::Solid(Color::rgb8(250, 250, 0)),
        });
        app.run(Command::SetShadow {
            shapes: vec![shadowed],
            shadow: Some(tracedraw_core::Shadow {
                offset: tracedraw_core::geometry::Vec2::new(6.0, -6.0),
                opacity: 1.0,
                blur: 0.0,
                color: Color::Cmyk {
                    c: 0.0,
                    m: 0.0,
                    y: 0.0,
                    k: 1.0,
                },
                ..Default::default()
            }),
        });
        app.select(Vec::new());
        let model = |app: &App, p: Point| app.sample_color_at(p, false).map(|c| c.model_name());
        assert_eq!(model(&app, Point::new(5.0, 10.0)), Some("HSB"));
        assert_eq!(model(&app, Point::new(20.0, 40.0)), Some("Lab"));
        assert_eq!(model(&app, Point::new(5.0, 70.0)), Some("RGB"));
        // The shadow alone, beside the object.
        let off = app.sample_color_at(Point::new(143.0, 37.0), false);
        assert_eq!(off.map(|c| c.model_name()), Some("CMYK"), "{off:?}");
    }

    /// An object with a Hue/Saturation/Lightness effect gives the colour
    /// it shows (#2380): a red turned green by the hue reads green, and
    /// paints the next object green; it read the red of its fill.
    #[test]
    fn the_colour_of_an_object_with_a_bitmap_effect_is_read_as_shown() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 20.0, 20.0));
        let b = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(220, 0, 0)),
        });
        let mut hsl = crate::fx::new_effect("hue_saturation_lightness");
        hsl.params.insert("hue".into(), 120.0);
        app.select(vec![a]);
        app.add_bitmap_effect(hsl);
        assert!(
            app.doc().find_shape(a).expect("a").raster_fx.is_some(),
            "{}",
            app.status
        );
        app.select(Vec::new());
        app.eyedropper_click(Point::new(10.0, 10.0), false, false, false);
        let [r, g, b8] = app.eyedropper_color.expect("sampled").to_rgb8();
        assert!(g > 150 && r < 60 && b8 < 60, "{r} {g} {b8}");
        app.eyedropper_click(Point::new(45.0, 5.0), false, false, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(sb.fill, Fill::Solid(Color::rgb8(r, g, b8)));
    }

    /// #5849: in a CMYK document, a CMYK object with a Gaussian Blur, a
    /// drop shadow of the black every shadow starts with and an object
    /// with a bitmap blur read in CMYK, inside and on the soft edge
    /// beyond the outline; they read in RGB.
    #[test]
    fn effects_read_in_cmyk_in_a_cmyk_document() {
        use tracedraw_core::document::PrimaryColorMode;
        let mut app = App::headless();
        let mode = |app: &mut App, m: PrimaryColorMode| {
            let mut md = app.doc().metadata.clone();
            md.primary_color_mode = m;
            app.run(Command::SetMetadata { metadata: md });
        };
        mode(&mut app, PrimaryColorMode::Cmyk);
        let magenta = Color::Cmyk { c: 0.0, m: 1.0, y: 0.0, k: 0.0 };
        let blurred = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        app.run(Command::SetFill {
            shapes: vec![blurred],
            fill: Fill::Solid(magenta),
        });
        app.run(Command::SetEffects {
            shape: blurred,
            effects: vec![tracedraw_core::live::Effect::GaussianBlur {
                radius: 4.0,
                pins: Vec::new(),
            }],
        });
        let shadowed = rect(&mut app, Rect::new(100.0, 0.0, 120.0, 20.0));
        app.run(Command::SetFill {
            shapes: vec![shadowed],
            fill: Fill::Solid(Color::Cmyk { c: 0.0, m: 0.0, y: 1.0, k: 0.0 }),
        });
        app.run(Command::SetShadow {
            shapes: vec![shadowed],
            shadow: Some(tracedraw_core::Shadow {
                offset: tracedraw_core::geometry::Vec2::new(6.0, -6.0),
                opacity: 1.0,
                blur: 0.0,
                ..Default::default()
            }),
        });
        let fx = rect(&mut app, Rect::new(0.0, 100.0, 20.0, 120.0));
        app.run(Command::SetFill {
            shapes: vec![fx],
            fill: Fill::Solid(Color::Cmyk { c: 1.0, m: 0.0, y: 0.0, k: 0.0 }),
        });
        let mut blur = crate::fx::new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 3.0);
        app.select(vec![fx]);
        app.add_bitmap_effect(blur);
        assert!(app.doc().find_shape(fx).expect("fx").raster_fx.is_some(), "{}", app.status);
        app.select(Vec::new());
        let model = |app: &App, p: Point| app.sample_color_at(p, false).map(|c| c.model_name());
        assert_eq!(model(&app, Point::new(20.0, 20.0)), Some("CMYK"), "blur inside");
        assert_eq!(model(&app, Point::new(41.5, 20.0)), Some("CMYK"), "blur edge");
        // Just inside the outline the blur fades the magenta: it read
        // the sharp fill, drawn with nothing round it to blur.
        assert_ne!(app.sample_color_at(Point::new(39.0, 20.0), false), Some(magenta));
        assert_eq!(model(&app, Point::new(123.0, -3.0)), Some("CMYK"), "shadow");
        assert_eq!(model(&app, Point::new(10.0, 110.0)), Some("CMYK"), "bitmap blur");
        // The shadow alone reads its black ink.
        match app.sample_color_at(Point::new(123.0, -3.0), false) {
            Some(Color::Cmyk { c, m, y, k }) => {
                assert!(c < 0.05 && m < 0.05 && y < 0.05 && k > 0.9, "{c} {m} {y} {k}")
            }
            other => panic!("not CMYK: {other:?}"),
        }
        // In an RGB document the starting black stays RGB.
        mode(&mut app, PrimaryColorMode::Rgb);
        assert_eq!(model(&app, Point::new(123.0, -3.0)), Some("RGB"), "rgb document");
    }

    /// A colour the Color Eyedropper samples shows in the Colour panel
    /// as its new colour too, ready to apply or tweak; the panel kept
    /// the colour it had before.
    #[test]
    fn a_sampled_colour_becomes_the_colour_panels_new_colour() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 20.0, 20.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(30, 120, 210)),
        });
        app.select(Vec::new());
        app.color_model = 0;
        app.eyedropper_click(Point::new(10.0, 10.0), false, false, false);
        assert_eq!(app.mixer_color.to_rgb8(), [30, 120, 210]);
    }

    /// #3499: with Treat All Objects as Filled, a click inside an
    /// unfilled rectangle with a green outline read the green as its
    /// fill. Inside, nothing of it shows: nothing is read from it (the
    /// colour shown there is taken from the window); on its outline the
    /// green is read, and Shift reads the outline anywhere.
    #[test]
    fn an_unfilled_object_gives_its_outline_colour_on_the_outline_only() {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::None,
        });
        let green = Color::rgb8(0, 160, 0);
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                color: green,
                ..Default::default()
            }),
        });
        let inside = Point::new(20.0, 20.0);
        assert_eq!(app.hit_test_to_read(inside), Some(a), "picked inside");
        assert_eq!(app.sample_color_at(inside, false), None);
        assert!(app.eyedropper_wants_screen(inside, false, false));
        assert_eq!(
            app.sample_color_at(Point::new(0.0, 20.0), false),
            Some(green)
        );
        assert_eq!(app.sample_color_at(inside, true), Some(green));
    }

    /// #3856: with Treat All Objects as Filled, an unfilled rectangle
    /// lying over a filled one kept the eyedropper from reading the
    /// colour through it; inside, the object beneath is read.
    #[test]
    fn an_unfilled_object_lets_the_colour_beneath_be_read() {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        let below = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 30.0));
        app.run(Command::SetFill {
            shapes: vec![below],
            fill: Fill::Solid(Color::rgb8(200, 30, 40)),
        });
        let above = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        app.run(Command::SetFill {
            shapes: vec![above],
            fill: Fill::None,
        });
        assert_eq!(app.hit_test(Point::new(20.0, 20.0)), Some(above));
        assert_eq!(
            app.sample_color_at(Point::new(20.0, 20.0), false),
            Some(Color::rgb8(200, 30, 40))
        );
    }

    /// #3784: pointing at the outline of a filled object reads the
    /// outline's colour; it read the fill's. Inside, the fill is read.
    #[test]
    fn a_filled_object_gives_its_outline_colour_on_the_outline() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        let red = Color::rgb8(220, 0, 0);
        let blue = Color::rgb8(0, 0, 200);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                color: blue,
                width: 4.0,
                ..Default::default()
            }),
        });
        assert_eq!(
            app.sample_color_at(Point::new(20.0, 20.0), false),
            Some(red)
        );
        assert_eq!(
            app.sample_color_at(Point::new(0.0, 20.0), false),
            Some(blue)
        );
        // Inside the outline's band, just within the edge.
        assert_eq!(
            app.sample_color_at(Point::new(1.5, 20.0), false),
            Some(blue)
        );
    }

    /// #5464: in Apply mode a plain click on the outline colours the
    /// outline, which keeps its width; a click inside fills.
    #[test]
    fn a_plain_click_on_an_outline_colours_the_outline() {
        let mut app = App::headless();
        app.settings.eyedropper_outline_click = true;
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        let b = rect(&mut app, Rect::new(60.0, 0.0, 100.0, 40.0));
        let red = Color::rgb8(220, 0, 0);
        let blue = Color::rgb8(0, 0, 200);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                color: blue,
                width: 4.0,
                ..Default::default()
            }),
        });
        app.run(Command::SetStroke {
            shapes: vec![b],
            stroke: None,
        });
        app.select(Vec::new());
        app.eyedropper_click(Point::new(20.0, 20.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(red));
        app.eyedropper_click(Point::new(0.0, 20.0), false, false, false);
        let s = app.doc().find_shape(a).expect("a");
        assert_eq!(s.fill, Fill::Solid(red));
        assert_eq!(
            s.stroke.as_ref().map(|st| (st.color, st.width)),
            Some((red, 4.0))
        );
        // No outline to click: the edge fills and none appears.
        app.eyedropper_click(Point::new(60.0, 20.0), false, false, false);
        let s = app.doc().find_shape(b).expect("b");
        assert_eq!(s.fill, Fill::Solid(red));
        assert!(s.stroke.is_none());
        // Inside, the fill is painted, not the outline.
        app.eyedropper_color = Some(blue);
        app.eyedropper_click(Point::new(20.0, 20.0), false, false, false);
        let s = app.doc().find_shape(a).expect("a");
        assert_eq!(s.fill, Fill::Solid(blue));
        assert_eq!(s.stroke.as_ref().map(|st| st.color), Some(red));
    }

    /// #5464: off at first, a plain click on an outline fills as before
    /// and the pointer is the plain bucket.
    #[test]
    fn outline_clicks_wait_for_their_option() {
        let mut app = App::headless();
        assert!(!app.settings.eyedropper_outline_click);
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        let blue = Color::rgb8(0, 0, 200);
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                color: blue,
                width: 4.0,
                ..Default::default()
            }),
        });
        app.select(Vec::new());
        let red = Color::rgb8(220, 0, 0);
        app.eyedropper_color = Some(red);
        app.eyedropper_apply = true;
        assert!(!app.applies_to_outline(Some(Point::new(0.0, 20.0)), false));
        app.eyedropper_click(Point::new(0.0, 20.0), false, false, false);
        let s = app.doc().find_shape(a).expect("a");
        assert_eq!(s.fill, Fill::Solid(red));
        assert_eq!(s.stroke.as_ref().map(|st| st.color), Some(blue));
    }

    /// #5464: the pointer's answer follows the place it is over and the
    /// drawing as it is edited.
    #[test]
    fn the_pointer_knows_when_it_is_on_an_outline() {
        let mut app = App::headless();
        app.settings.eyedropper_outline_click = true;
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                width: 4.0,
                ..Default::default()
            }),
        });
        let edge = Some(Point::new(0.0, 20.0));
        let inside = Some(Point::new(20.0, 20.0));
        assert!(app.applies_to_outline(edge, false));
        assert!(!app.applies_to_outline(inside, false));
        assert!(app.applies_to_outline(inside, true));
        assert!(app.applies_to_outline(edge, false));
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: None,
        });
        assert!(!app.applies_to_outline(edge, false), "edited");
    }

    /// #5464: the outline of an object in a group: every outline of the
    /// group takes the colour and keeps its own width.
    #[test]
    fn a_click_on_an_outline_in_a_group_keeps_each_width() {
        let mut app = App::headless();
        app.settings.eyedropper_outline_click = true;
        let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        let b = rect(&mut app, Rect::new(60.0, 0.0, 100.0, 40.0));
        for (id, width) in [(a, 4.0), (b, 2.0)] {
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: Some(tracedraw_core::Stroke {
                    width,
                    ..Default::default()
                }),
            });
        }
        app.run(Command::Group { shapes: vec![a, b] });
        app.select(Vec::new());
        let red = Color::rgb8(220, 0, 0);
        app.eyedropper_color = Some(red);
        app.eyedropper_apply = true;
        app.eyedropper_click(Point::new(0.0, 20.0), false, false, false);
        for (id, width) in [(a, 4.0), (b, 2.0)] {
            let s = app.doc().find_shape(id).expect("child");
            assert_eq!(
                s.stroke.as_ref().map(|st| (st.color, st.width)),
                Some((red, width))
            );
        }
    }

    #[test]
    fn colour_eyedropper_samples_fill_then_applies_to_fill_or_outline() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(200, 10, 10)),
        });
        app.select(Vec::new());
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(Color::rgb8(200, 10, 10)));
        // An unfilled object is hit inside too when applying.
        app.eyedropper_click(Point::new(25.0, 5.0), false, false, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(sb.fill, Fill::Solid(Color::rgb8(200, 10, 10)));
        // Shift+click in the apply phase colours the outline.
        app.eyedropper_click(Point::new(25.0, 5.0), false, true, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(
            sb.stroke.as_ref().map(|s| s.color),
            Some(Color::rgb8(200, 10, 10))
        );
    }

    /// Discussion #2673: after a colour was picked, the Color docker's
    /// eyedropper button goes back to picking; the next click on the
    /// drawing samples instead of pouring the colour picked before.
    #[test]
    fn the_docker_eyedropper_button_goes_back_to_picking() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let (red, green) = (Color::rgb8(200, 10, 10), Color::rgb8(10, 200, 10));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::Solid(green),
        });
        app.select(Vec::new());
        app.docker_eyedropper();
        assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert!(app.eyedropper_apply, "the bucket, after picking");
        app.docker_eyedropper();
        assert!(!app.eyedropper_apply, "picking again");
        assert_eq!(app.eyedropper_color, Some(red), "the colour is kept");
        app.eyedropper_click(Point::new(25.0, 5.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(green));
        let fill = |id| app.doc().find_shape(id).expect("shape").fill.clone();
        assert_eq!(fill(b), Fill::Solid(green), "sampled, not poured over");
    }

    /// With "Sample again after applying" on, each eyedropper goes back
    /// to sampling after the object it was applied to, so the next click
    /// picks up a colour without a key held; off, it stays in Apply mode
    /// as before (#2380).
    #[test]
    fn the_eyedropper_samples_again_after_applying_when_asked() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let target = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        let (red, green) = (Color::rgb8(200, 10, 10), Color::rgb8(10, 200, 10));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::Solid(green),
        });
        app.select(Vec::new());
        let fill = |app: &App, id| app.doc().find_shape(id).expect("shape").fill.clone();
        // Off: sample, apply, and the next click applies again.
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        app.eyedropper_click(Point::new(45.0, 5.0), false, false, false);
        assert_eq!(fill(&app, target), Fill::Solid(red));
        assert!(app.eyedropper_apply, "stays in Apply mode");
        // On: after applying, the next click samples.
        app.eyedropper_reset();
        app.settings.eyedropper_sample_after_apply = true;
        app.eyedropper_click(Point::new(25.0, 5.0), false, false, false);
        assert!(app.eyedropper_apply);
        app.eyedropper_click(Point::new(45.0, 5.0), false, false, false);
        assert_eq!(fill(&app, target), Fill::Solid(green));
        assert!(!app.eyedropper_apply, "back to sampling");
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(red));
        assert_eq!(fill(&app, a), Fill::Solid(red), "sampling changes nothing");
        // The attributes eyedropper too.
        app.eyedropper_reset();
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert!(app.eyedropper_apply);
        app.eyedropper_click(Point::new(25.0, 5.0), true, false, false);
        assert_eq!(fill(&app, b), Fill::Solid(red));
        assert!(!app.eyedropper_apply);
    }

    /// An eyedropper chosen again (after the Pick tool, by Space or the
    /// toolbox) starts out sampling, not in Apply mode with the old
    /// colour (#2701); the colour stays for the Color docker.
    #[test]
    fn choosing_an_eyedropper_again_starts_sampling() {
        use crate::tools::Tool;
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let red = Color::rgb8(200, 10, 10);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.select(Vec::new());
        for tool in [Tool::ColorEyedropper, Tool::AttributesEyedropper] {
            app.choose_tool(tool);
            app.eyedropper_click(
                Point::new(5.0, 5.0),
                tool == Tool::AttributesEyedropper,
                false,
                false,
            );
            assert!(app.eyedropper_apply, "{tool:?}: the bucket, after picking");
            app.choose_tool(Tool::Pick);
            app.choose_tool(tool);
            assert!(!app.eyedropper_apply, "{tool:?}: sampling again");
        }
        assert_eq!(app.eyedropper_color, Some(red), "the colour is kept");
    }

    /// Ctrl+click in Apply mode samples again, with either eyedropper,
    /// and changes nothing on the drawing; the colour eyedropper's
    /// Ctrl+Shift+click reads the outline first (#1302).
    /// #4723: Shift pressed and let go alone switches Apply and Select;
    /// Shift held through a click does not.
    #[test]
    fn a_shift_tap_switches_select_and_apply() {
        let mut app = App::headless();
        app.tool = crate::tools::Tool::ColorEyedropper;
        app.eyedropper_color = Some(Color::rgb8(10, 20, 30));
        app.eyedropper_apply = true;
        let ctx = egui::Context::default();
        let mut step = |app: &mut App, shift: bool, events: Vec<egui::Event>| {
            let mods = egui::Modifiers {
                shift,
                ..Default::default()
            };
            let mut all = vec![egui::Event::ModifiersChanged(mods)];
            all.extend(events);
            let input = egui::RawInput {
                events: all,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.eyedropper_shift_tap_frame(ui.ctx()));
            out.textures_delta.clear();
        };
        step(&mut app, true, Vec::new());
        step(&mut app, false, Vec::new());
        assert!(!app.eyedropper_apply, "to Select");
        step(&mut app, true, Vec::new());
        step(&mut app, false, Vec::new());
        assert!(app.eyedropper_apply, "back to Apply");
        // Shift with a key pressed meanwhile: no switch.
        step(&mut app, true, Vec::new());
        let key = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        step(&mut app, true, vec![key]);
        step(&mut app, false, Vec::new());
        assert!(app.eyedropper_apply, "kept");
    }

    #[test]
    fn ctrl_click_samples_again_in_apply_mode() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let target = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(200, 10, 10)),
        });
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::Solid(Color::rgb8(10, 200, 10)),
        });
        app.select(Vec::new());
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert!(app.eyedropper_apply);
        let steps = app.engine.history_labels().0.len();
        app.eyedropper_click(Point::new(25.0, 5.0), false, false, true);
        assert_eq!(app.eyedropper_color, Some(Color::rgb8(10, 200, 10)));
        assert!(app.eyedropper_apply, "still in Apply mode");
        assert_eq!(
            app.engine.history_labels().0.len(),
            steps,
            "nothing changed"
        );
        app.eyedropper_click(Point::new(45.0, 5.0), false, false, false);
        let t = app.doc().find_shape(target).expect("target");
        assert_eq!(t.fill, Fill::Solid(Color::rgb8(10, 200, 10)));
        // Ctrl+Shift reads the outline first.
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(Stroke::new(Color::rgb8(10, 10, 200), 0.5)),
        });
        app.eyedropper_click(Point::new(5.0, 5.0), false, true, true);
        assert_eq!(app.eyedropper_color, Some(Color::rgb8(10, 10, 200)));
        // The colour eyedropper shows the readout while Ctrl is held.
        app.tool = crate::tools::Tool::ColorEyedropper;
        assert!(!app.eyedropper_sampling(false));
        assert!(app.eyedropper_sampling(true));
        // The attributes eyedropper: Ctrl samples again as Shift does.
        app.eyedropper_reset();
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        app.eyedropper_click(Point::new(25.0, 5.0), true, false, true);
        assert_eq!(
            app.eyedropper_attrs.as_ref().map(|a| a.fill.clone()),
            Some(Fill::Solid(Color::rgb8(10, 200, 10)))
        );
        assert!(app.eyedropper_apply);
    }

    /// Image > Color Mask's eyedropper picks a colour of an imported
    /// picture for each slot, one click each, and never paints the
    /// picture: the second pick applied the first colour to it as a fill
    /// (#2479). After a pick the tool used before comes back with the
    /// picture still selected; another tool or Esc ends a pick.
    #[test]
    fn color_mask_eyedropper_picks_each_colour_of_a_picture() {
        let mut app = App::headless();
        let img = image::RgbaImage::from_fn(40, 20, |x, _| {
            if x < 20 {
                image::Rgba([30, 160, 40, 255])
            } else {
                image::Rgba([200, 20, 30, 255])
            }
        });
        app.paste_as_bitmap(img);
        let pic = app.selection[0];
        let before = app.doc().find_shape(pic).expect("picture").clone();
        let b = before.bounds();
        let left = Point::new(b.x0 + b.width() * 0.25, b.center().y);
        let right = Point::new(b.x0 + b.width() * 0.75, b.center().y);
        for (slot, at, want) in [(0, left, [30, 160, 40]), (1, right, [200, 20, 30])] {
            app.mask.picked = slot;
            app.start_mask_color_pick();
            assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
            app.eyedropper_click(at, false, false, false);
            assert!(app.mask.slots[slot].on, "slot {slot} on");
            assert_eq!(app.mask.slots[slot].color.to_rgb8(), want, "slot {slot}");
            assert_eq!(app.tool, crate::tools::Tool::Pick, "back to Pick");
            assert_eq!(app.selection, vec![pic], "the picture stays selected");
        }
        let after = app.doc().find_shape(pic).expect("picture");
        assert_eq!(after.fill, before.fill, "the picture was not painted");
        // The Colour Eyedropper chosen later samples and applies as usual.
        app.set_tool(crate::tools::Tool::ColorEyedropper);
        app.eyedropper_click(right, false, false, false);
        assert_eq!(
            app.eyedropper_color.map(|c| c.to_rgb8()),
            Some([200, 20, 30])
        );
        assert!(!app.mask.slots[2].on, "no slot taken");
        // Another tool, or Esc, ends a pick not made.
        app.start_mask_color_pick();
        app.set_tool(crate::tools::Tool::Rectangle);
        assert!(!app.mask.picking);
        app.start_mask_color_pick();
        app.eyedropper_reset();
        assert!(!app.mask.picking);
    }

    /// Both eyedroppers read from a locked object (and from an object on
    /// a locked layer); applying to a locked object stays blocked (#365).
    #[test]
    fn eyedroppers_read_from_locked_objects_but_never_write_to_them() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(10, 120, 200)),
        });
        app.run(Command::SetLocked {
            shapes: vec![a, b],
            locked: true,
        });
        app.select(Vec::new());
        // The colour eyedropper.
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(Color::rgb8(10, 120, 200)));
        // The document palette's eyedropper reads the same.
        assert_eq!(
            app.sample_color_at(Point::new(5.0, 5.0), false),
            Some(Color::rgb8(10, 120, 200))
        );
        // The attributes eyedropper.
        let attrs = app
            .sample_attrs_at(Point::new(5.0, 5.0))
            .expect("attributes");
        assert_eq!(attrs.fill, Fill::Solid(Color::rgb8(10, 120, 200)));
        // Applying to the locked object does nothing.
        let before = app.doc().find_shape(b).expect("b").fill.clone();
        app.eyedropper_click(Point::new(25.0, 5.0), false, false, false);
        assert_eq!(app.doc().find_shape(b).expect("b").fill, before);
        // An object on a locked layer is read as well.
        app.run(Command::SetLocked {
            shapes: vec![a, b],
            locked: false,
        });
        let layer = app.doc().pages[0].layers[0].id;
        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        assert_eq!(
            app.sample_color_at(Point::new(5.0, 5.0), false),
            Some(Color::rgb8(10, 120, 200))
        );
        // Selection still ignores locked objects.
        assert_eq!(app.hit_test(Point::new(5.0, 5.0)), None);
    }

    #[test]
    fn attributes_eyedropper_copies_ticked_groups_only() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 20.0));
        let b = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(0, 0, 250)),
        });
        app.run(Command::SetOpacity {
            shapes: vec![a],
            opacity: 0.5,
        });
        app.select(Vec::new());
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert!(app.eyedropper_attrs.is_some());
        // Defaults: fill, outline and transparency, no transformations,
        // no effects.
        app.eyedropper_click(Point::new(45.0, 5.0), true, false, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(sb.fill, Fill::Solid(Color::rgb8(0, 0, 250)));
        assert!(
            (sb.opacity - 0.5).abs() < 1e-9,
            "the transparency comes too"
        );
        assert!((sb.bounds().width() - 10.0).abs() < 1e-9);
        // Tick size and effects: b takes a's size about its own centre.
        app.eyedropper_groups.size = true;
        app.eyedropper_groups.effects = true;
        app.eyedropper_click(Point::new(45.0, 5.0), true, false, false);
        let sb = app.doc().find_shape(b).expect("b");
        let bb = sb.bounds();
        assert!((bb.height() - 20.0).abs() < 1e-6, "{bb:?}");
        assert!((bb.center().x - 45.0).abs() < 1e-6, "{bb:?}");
        assert!((sb.opacity - 0.5).abs() < 1e-9);
        // Shift+click samples again instead of applying.
        app.eyedropper_click(Point::new(45.0, 5.0), true, true, false);
        let s = app.eyedropper_attrs.as_ref().expect("sample");
        assert!((s.height - 20.0).abs() < 1e-6);
    }

    /// #5185: on the outline of a CMYK filled object with a merge mode,
    /// a transparency or a gradient, the outline's own colour is read;
    /// what showed there was read in the fill's inks (a black outline
    /// round a yellow fill gave a colour no object had). Inside, the fill
    /// is still read as it shows.
    #[test]
    fn the_outline_colour_is_read_over_a_merged_cmyk_object() {
        use tracedraw_core::live::MergeMode;
        let yellow = Color::Cmyk { c: 0.0, m: 0.0, y: 1.0, k: 0.0 };
        let black = Color::Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 1.0 };
        for case in 0..3 {
            let mut app = App::headless();
            let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
            app.run(Command::SetFill {
                shapes: vec![a],
                fill: if case == 2 {
                    let mut f = tracedraw_core::style::Fountain::default();
                    f.stops[0].color = yellow;
                    if let Some(last) = f.stops.last_mut() {
                        last.color = Color::Cmyk { c: 1.0, m: 0.0, y: 0.0, k: 0.0 };
                    }
                    Fill::Fountain(f)
                } else {
                    Fill::Solid(yellow)
                },
            });
            app.run(Command::SetStroke {
                shapes: vec![a],
                stroke: Some(tracedraw_core::Stroke {
                    color: black,
                    width: 4.0,
                    ..Default::default()
                }),
            });
            if case == 0 {
                app.run(Command::SetEffects {
                    shape: a,
                    effects: vec![Effect::Transparency {
                        mask: Fill::Solid(Color::WHITE),
                        merge: MergeMode::Multiply,
                        target: 2,
                    }],
                });
            } else if case == 1 {
                app.run(Command::SetOpacity {
                    shapes: vec![a],
                    opacity: 0.5,
                });
            }
            if case == 1 {
                // Half see-through (#5369): the outline reads as it shows
                // over the white page, in its own black ink alone.
                for x in [0.0, 1.5] {
                    let got = app.sample_color_at(Point::new(x, 20.0), false);
                    let Some(Color::Cmyk { c, m, y, k }) = got else {
                        panic!("{got:?}");
                    };
                    assert!(c == 0.0 && m == 0.0 && y == 0.0, "{got:?}");
                    assert!((k - 0.5).abs() < 0.06, "{got:?}");
                }
            } else {
                assert_eq!(app.sample_color_at(Point::new(0.0, 20.0), false), Some(black), "case {case}");
                assert_eq!(app.sample_color_at(Point::new(1.5, 20.0), false), Some(black), "case {case}");
            }
            assert_ne!(app.sample_color_at(Point::new(20.0, 20.0), false), Some(black), "case {case}");
        }
    }

    /// #5369: a filled circle with an outline and a transparency; the
    /// eyedropper on the outline reads it as it shows, the page coming
    /// through, as inside it reads the fill; at full opacity it reads the
    /// outline's own colour.
    #[test]
    fn a_see_through_outline_is_read_as_shown() {
        for (opacity, effect) in [(1.0, false), (0.5, false), (1.0, true)] {
            let mut app = App::headless();
            let a = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
            app.run(Command::SetFill {
                shapes: vec![a],
                fill: Fill::Solid(Color::rgb8(250, 220, 30)),
            });
            let blue = Color::rgb8(20, 40, 200);
            app.run(Command::SetStroke {
                shapes: vec![a],
                stroke: Some(tracedraw_core::Stroke {
                    color: blue,
                    width: 4.0,
                    ..Default::default()
                }),
            });
            app.run(Command::SetOpacity { shapes: vec![a], opacity });
            if effect {
                app.run(Command::SetEffects {
                    shape: a,
                    effects: vec![Effect::Transparency {
                        mask: Fill::Solid(Color::rgb8(128, 128, 128)),
                        merge: tracedraw_core::live::MergeMode::Normal,
                        target: 2,
                    }],
                });
            }
            let got = app.sample_color_at(Point::new(0.0, 20.0), false).expect("a colour");
            if opacity == 1.0 && !effect {
                assert_eq!(got, blue);
                continue;
            }
            let [r, g, b] = got.to_rgb_f32();
            // Blue half over the white page: about (137, 147, 227).
            assert!((r * 255.0 - 137.0).abs() < 8.0, "{got:?}");
            assert!((g * 255.0 - 147.0).abs() < 8.0, "{got:?}");
            assert!((b * 255.0 - 227.0).abs() < 8.0, "{got:?}");
        }
    }

    /// The attributes eyedropper copies transparency by default, a
    /// fountain mask with its merge mode too, in place of the target's
    /// own and keeping its other effects; unticked, the target keeps its
    /// own (#1338: only the colour came across).
    #[test]
    fn attributes_eyedropper_copies_transparency() {
        use tracedraw_core::live::MergeMode;
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        let c = rect(&mut app, Rect::new(80.0, 0.0, 90.0, 10.0));
        let mask = Effect::Transparency {
            mask: Fill::Fountain(Default::default()),
            merge: MergeMode::Multiply,
            target: 2,
        };
        app.run(Command::SetEffects {
            shape: a,
            effects: vec![mask.clone()],
        });
        let warp = Effect::Perspective {
            corners: [
                Point::new(40.0, 0.0),
                Point::new(50.0, 0.0),
                Point::new(50.0, 10.0),
                Point::new(40.0, 10.0),
            ],
        };
        app.run(Command::SetEffects {
            shape: b,
            effects: vec![warp.clone()],
        });
        app.select(Vec::new());
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        app.eyedropper_click(Point::new(45.0, 5.0), true, false, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(sb.effects, vec![warp, mask.clone()]);
        // Unticked: c keeps having none.
        app.eyedropper_groups.transparency = false;
        app.eyedropper_click(Point::new(85.0, 5.0), true, false, false);
        let sc = app.doc().find_shape(c).expect("c");
        assert!(sc.effects.is_empty(), "{:?}", sc.effects);
        // A sample without transparency clears the target's.
        app.eyedropper_groups.transparency = true;
        app.eyedropper_click(Point::new(85.0, 5.0), true, true, false);
        app.eyedropper_click(Point::new(5.0, 5.0), true, false, false);
        assert!(app.doc().find_shape(a).expect("a").effects.is_empty());
    }

    /// Clear Transparency takes a fountain transparency and a uniform one
    /// away in one step, and is greyed with nothing to clear (#1338).
    #[test]
    fn clear_transparency_removes_masks_and_opacity() {
        use tracedraw_core::live::MergeMode;
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        app.run(Command::SetEffects {
            shape: a,
            effects: vec![Effect::Transparency {
                mask: Fill::Fountain(Default::default()),
                merge: MergeMode::Normal,
                target: 2,
            }],
        });
        app.run(Command::SetOpacity {
            shapes: vec![b],
            opacity: 0.4,
        });
        app.select(vec![a, b]);
        assert!(app.can_clear_transparency());
        let steps = app.engine.history_labels().0.len();
        app.clear_transparency();
        assert!(app.doc().find_shape(a).expect("a").effects.is_empty());
        assert!((app.doc().find_shape(b).expect("b").opacity - 1.0).abs() < 1e-9);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        assert!(!app.can_clear_transparency());
    }

    /// A picture covered by a filled shape gives its pixels to the Alt
    /// reading, the shape's own colour to the usual one (#4083: tracing a
    /// photo by hand, the photo's colour could not be read from under the
    /// shapes drawn over it). With no picture there, nothing.
    #[test]
    fn a_picture_under_a_shape_gives_its_colour_to_the_alt_reading() {
        let mut app = App::headless();
        let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([0, 160, 0, 255]));
        let id = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(id).unwrap().bounds();
        let over = rect(&mut app, b.inflate(1.0, 1.0));
        app.run(Command::SetFill {
            shapes: vec![over],
            fill: Fill::Solid(Color::rgb8(250, 0, 0)),
        });
        app.select(Vec::new());
        let p = b.center();
        assert_eq!(app.sample_color_at(p, false), Some(Color::rgb8(250, 0, 0)));
        assert_eq!(app.sample_picture_beneath(p), Some(Color::rgb8(0, 160, 0)));
        let off = Point::new(b.x1 + 50.0, b.y1 + 50.0);
        assert_eq!(app.sample_picture_beneath(off), None);
    }

    /// Tracing a photo: a plain click reads what the drawing shows there.
    /// Inside an outline drawn over the photo (no fill) it is the photo's
    /// colour; through a half transparent shape, the mix seen; on an
    /// opaque shape, the shape's own colour, and Alt reads the photo
    /// under it (#4083).
    #[test]
    fn a_plain_click_reads_what_shows_over_a_traced_photo() {
        let mut app = App::headless();
        let green = Color::rgb8(0, 160, 0);
        let img = image::RgbaImage::from_pixel(40, 40, image::Rgba([0, 160, 0, 255]));
        let id = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(id).unwrap().bounds();
        let p = b.center();
        // An outline only, over the photo.
        let outline = rect(&mut app, b.inflate(-b.width() / 4.0, -b.height() / 4.0));
        app.run(Command::SetFill {
            shapes: vec![outline],
            fill: Fill::None,
        });
        app.select(Vec::new());
        assert_eq!(app.sample_color_at(p, false), Some(green));
        // Filled red, half transparent: the mix shows.
        app.run(Command::SetFill {
            shapes: vec![outline],
            fill: Fill::Solid(Color::rgb8(255, 0, 0)),
        });
        app.run(Command::SetOpacity {
            shapes: vec![outline],
            opacity: 0.5,
        });
        app.select(Vec::new());
        let mixed = app.sample_color_at(p, false).expect("a colour");
        assert_ne!(mixed, green);
        assert_ne!(mixed, Color::rgb8(255, 0, 0));
        // Opaque: the shape's colour; Alt reads the photo.
        app.run(Command::SetOpacity {
            shapes: vec![outline],
            opacity: 1.0,
        });
        app.select(Vec::new());
        assert_eq!(app.sample_color_at(p, false), Some(Color::rgb8(255, 0, 0)));
        assert_eq!(app.sample_picture_beneath(p), Some(green));
    }

    /// Pictures give their pixels: placed alone, in a group, inside a clip
    /// frame, and kept as JPEG bytes (#403: pictures gave no colour).
    #[test]
    fn pictures_give_their_pixels_wherever_they_are() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        // Left half red, right half blue.
        let img = image::RgbaImage::from_fn(20, 20, |x, _| {
            if x < 10 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            }
        });
        let id = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(id).unwrap().bounds();
        let left = Point::new(b.x0 + b.width() * 0.25, b.center().y);
        let right = Point::new(b.x0 + b.width() * 0.75, b.center().y);
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        assert_eq!(app.sample_color_at(left, false), Some(red));
        assert_eq!(app.sample_color_at(right, false), Some(blue));
        // In a group with a rectangle beside it.
        let r = rect(&mut app, Rect::new(b.x1 + 10.0, b.y0, b.x1 + 20.0, b.y1));
        app.select(vec![id, r]);
        app.group_selection();
        assert_eq!(app.sample_color_at(left, false), Some(red));
        assert_eq!(app.sample_color_at(right, false), Some(blue));
        app.undo();
        // Inside a clip frame covering it.
        let frame = rect(&mut app, b.inflate(2.0, 2.0));
        app.run(Command::PlaceInside {
            contents: vec![id],
            frame,
        });
        assert!(
            matches!(
                app.doc().find_shape(frame).map(|s| &s.kind),
                Some(ShapeKind::ClipFrame { .. })
            ),
            "placed inside"
        );
        assert_eq!(app.sample_color_at(left, false), Some(red));
        assert_eq!(app.sample_color_at(right, false), Some(blue));
        // The frame out again, and the rectangle that was to be it.
        app.undo();
        app.undo();
        // A picture kept as JPEG bytes (as imported files carry them).
        let mut jpeg = Vec::new();
        let green = image::RgbImage::from_pixel(16, 16, image::Rgb([0, 200, 0]));
        image::DynamicImage::ImageRgb8(green)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        if let Some(ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            fx,
            ..
        }) = app.doc().find_shape(id).map(|s| s.kind.clone())
        {
            app.run(Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png: jpeg.into(),
                    fx,
                },
            });
        }
        let c = app
            .sample_color_at(left, false)
            .expect("a colour")
            .to_rgb8();
        assert!(c[0] < 20 && c[1] > 180 && c[2] < 20, "{c:?}");
        // Converted to CMYK: the picture gives CMYK colours, and the
        // readout shows C, M, Y, K; back to RGB, RGB again (#1254).
        app.select(vec![id]);
        let to = |target| crate::ui::convert_colors::ConvertColorsState {
            to: target,
            whole: false,
            spots: false,
        };
        assert!(app.convert_colors(&to(tracedraw_core::color_convert::ColorTarget::Cmyk)));
        let c = app.sample_color_at(left, false).expect("a colour");
        assert_eq!(c.model_name(), "CMYK", "{c:?}");
        let r = app
            .hover_reading(left, false, false)
            .cloned()
            .expect("read");
        assert!(r.lines[0].starts_with("C:"), "{:?}", r.lines);
        assert!(app.convert_colors(&to(tracedraw_core::color_convert::ColorTarget::Rgb)));
        let c = app.sample_color_at(left, false).expect("a colour");
        assert_eq!(c.model_name(), "RGB", "{c:?}");
        let r = app
            .hover_reading(left, false, false)
            .cloned()
            .expect("read");
        assert!(r.lines[0].starts_with("R:"), "{:?}", r.lines);
    }

    /// #3093: the document palette's eyedropper shows the readout while
    /// it waits, and takes the outline's colour with Shift.
    #[test]
    fn the_palette_eyedropper_reads_outlines_and_shows_the_colour() {
        let mut app = App::headless();
        let layer = app.active_layer().expect("a layer");
        let id = app.engine.new_shape_id();
        let mut s = tracedraw_core::Shape::new(
            id,
            ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        s.fill = Fill::Solid(Color::rgb8(255, 0, 0));
        s.stroke = Some(tracedraw_core::Stroke::new(Color::rgb8(0, 0, 255), 1.0));
        app.run(tracedraw_core::Command::AddShape { layer, shape: s });
        assert!(!app.color_readout_wanted(false));
        app.pending_palette_sample = true;
        assert!(app.color_readout_wanted(false));
        let inside = Point::new(10.0, 10.0);
        app.sample_into_document_palette(inside, false);
        app.sample_into_document_palette(inside, true);
        let pal = &app.doc().palette;
        assert!(pal.contains(&Color::rgb8(255, 0, 0)), "{pal:?}");
        assert!(pal.contains(&Color::rgb8(0, 0, 255)), "{pal:?}");
    }

    /// The readout names a palette colour and gives its values in the
    /// drawing's model and its hex; it is worked out again only when the
    /// pointer moves or the drawing changes, and a picture hovered is
    /// decoded once (#990).
    #[test]
    fn the_hover_readout_names_the_colour_and_keeps_its_work() {
        use tracedraw_core::document::PrimaryColorMode;
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let (name, c) = app
            .palette
            .iter()
            .find(|(n, c)| !n.is_empty() && matches!(c, Color::Cmyk { .. }))
            .cloned()
            .expect("a named CMYK colour");
        let id = rect(&mut app, Rect::new(10.0, 10.0, 50.0, 40.0));
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(c));
        let inside = Point::new(30.0, 25.0);
        let r = app
            .hover_reading(inside, false, false)
            .cloned()
            .expect("read");
        assert_eq!(r.color, c);
        assert_eq!(r.name, name);
        assert!(r.lines[0].starts_with("C:"), "{:?}", r.lines);
        assert_eq!(r.lines.len(), 5, "C, M, Y, K, hex: {:?}", r.lines);
        assert_eq!(r.lines[4], c.to_hex().to_uppercase());
        // Every colour reads in its own model whatever the drawing's:
        // CMYK and RGB (#1254), HSB, HSL, Lab, YIQ and grayscale too, one
        // component a line, then the hex (#2612: they read as CMYK).
        let cmyk = reading_of(c, String::new(), PrimaryColorMode::Rgb);
        assert!(cmyk.lines[0].starts_with("C:"), "{:?}", cmyk.lines);
        let red = Color::rgb8(200, 30, 30);
        for mode in [PrimaryColorMode::Rgb, PrimaryColorMode::Cmyk] {
            for (model, first) in [
                ("HSB", ["H:", "S:", "B:"]),
                ("HSL", ["H:", "S:", "L:"]),
                ("Lab", ["L:", "a:", "b:"]),
                ("YIQ", ["Y:", "I:", "Q:"]),
            ] {
                let v = red.convert_to(model);
                let r = reading_of(v, String::new(), mode);
                assert_eq!(r.lines.len(), 4, "{model}: {:?}", r.lines);
                for (line, start) in r.lines.iter().zip(first) {
                    assert!(line.starts_with(start), "{model}: {:?}", r.lines);
                }
                assert_eq!(r.lines[3], v.to_hex().to_uppercase());
            }
            let gray = reading_of(Color::Gray { v: 0.5 }, String::new(), mode);
            assert_eq!(gray.lines.len(), 2, "{:?}", gray.lines);
            assert!(!gray.lines[0].starts_with("C:"), "{:?}", gray.lines);
            assert!(gray.lines[0].contains("128"), "{:?}", gray.lines);
        }
        // A colour of no palette has no name.
        let odd = reading_of(Color::rgb8(1, 2, 3), String::new(), PrimaryColorMode::Cmyk);
        assert!(odd.lines[0].starts_with("R:"), "{:?}", odd.lines);
        assert_eq!(odd.lines.last().map(String::as_str), Some("#010203"));
        // Nothing worked out again while nothing changes.
        let n = app.eyedropper_hover.computed;
        for _ in 0..5 {
            app.hover_reading(inside, false, false);
        }
        assert_eq!(app.eyedropper_hover.computed, n);
        app.hover_reading(Point::new(31.0, 25.0), false, false);
        assert_eq!(app.eyedropper_hover.computed, n + 1, "the pointer moved");
        app.apply_fill(Fill::Solid(Color::rgb8(0, 255, 0)));
        let r = app.hover_reading(Point::new(31.0, 25.0), false, false);
        assert_eq!(r.map(|r| r.color), Some(Color::rgb8(0, 255, 0)), "edited");
        // Off every object: nothing to sample, but a picker gets white.
        assert!(app
            .hover_reading(Point::new(150.0, 200.0), false, false)
            .is_none());
        let r = app.hover_reading(Point::new(150.0, 200.0), false, true);
        assert_eq!(r.map(|r| r.color), Some(Color::WHITE));
        // A picture: decoded once however the pointer moves over it.
        let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([0, 0, 255, 255]));
        let pic = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(pic).unwrap().bounds();
        let before = app.eyedropper_hover.decoded;
        for i in 0..10 {
            let p = Point::new(b.x0 + b.width() * (0.1 + i as f64 * 0.08), b.center().y);
            let r = app.hover_reading(p, false, false);
            assert_eq!(r.map(|r| r.color), Some(Color::rgb8(0, 0, 255)));
        }
        assert_eq!(app.eyedropper_hover.decoded, before + 1);
    }

    #[test]
    fn rotation_of_reads_the_transform_angle() {
        let t = Affine::rotate(0.3);
        assert!((rotation_of(t) - 0.3).abs() < 1e-9);
    }

    /// A closed shape with a Transparency lens over other objects gives
    /// the lens's colour, filled or not, and is picked inside (#2549): an
    /// unfilled one gave the colour of the object beneath, a filled one
    /// its fill, which the lens does not draw.
    #[test]
    fn a_shape_with_a_transparency_lens_over_others_gives_its_colour() {
        use tracedraw_core::live::{Effect, Lens};
        let mut app = App::headless();
        let under = rect(&mut app, Rect::new(0.0, 0.0, 100.0, 100.0));
        app.run(Command::SetFill {
            shapes: vec![under],
            fill: Fill::Solid(Color::rgb8(200, 0, 0)),
        });
        let blue = Color::rgb8(0, 0, 200);
        let lens = Effect::Lens(Lens::Transparency {
            rate: 50.0,
            color: blue,
        });
        let unfilled = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 40.0, 40.0),
                arc: None,
            })
            .expect("ellipse");
        app.run(Command::SetFill {
            shapes: vec![unfilled],
            fill: Fill::None,
        });
        app.run(Command::SetEffects {
            shape: unfilled,
            effects: vec![lens.clone()],
        });
        let filled = rect(&mut app, Rect::new(60.0, 10.0, 90.0, 40.0));
        app.run(Command::SetFill {
            shapes: vec![filled],
            fill: Fill::Solid(Color::rgb8(0, 200, 0)),
        });
        app.run(Command::SetEffects {
            shape: filled,
            effects: vec![lens],
        });
        app.select(Vec::new());
        for (at, id) in [
            (Point::new(25.0, 25.0), unfilled),
            (Point::new(75.0, 25.0), filled),
        ] {
            assert_eq!(app.hit_test_to_read(at), Some(id));
            assert_eq!(app.sample_color_at(at, false), Some(blue));
        }
        // Outside the lens the object beneath is read as before.
        assert_eq!(
            app.sample_color_at(Point::new(50.0, 70.0), false),
            Some(Color::rgb8(200, 0, 0))
        );
    }

    /// #4166: a colour read from the picture that is selected (just
    /// placed) is kept for Apply; the picture is left as it is.
    #[test]
    fn a_colour_read_from_the_selected_picture_is_kept_for_apply() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([255, 0, 0, 255]));
        let pic = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(pic).unwrap().bounds();
        let target = rect(&mut app, Rect::new(b.x1 + 10.0, b.y0, b.x1 + 20.0, b.y1));
        app.select(vec![pic]);
        let before = app.doc().find_shape(pic).unwrap().clone();
        app.eyedropper_click(b.center(), false, false, false);
        let red = Color::rgb8(255, 0, 0);
        assert_eq!(app.eyedropper_color, Some(red));
        assert!(app.eyedropper_apply);
        let after = app.doc().find_shape(pic).unwrap();
        assert_eq!(after.fill, before.fill, "the picture keeps its fill");
        // Applied to the other object.
        let c = app.doc().find_shape(target).unwrap().bounds().center();
        app.eyedropper_click(c, false, false, false);
        assert_eq!(
            app.doc().find_shape(target).unwrap().fill,
            Fill::Solid(red)
        );
    }

    /// #6434: the Attributes Eyedropper on a picture takes the colour of
    /// its pixels clicked as the fill; the object it is applied to keeps
    /// its outline. Before, the picture's own fill (none) and outline
    /// (none) went across and the object vanished.
    #[test]
    fn the_attributes_eyedropper_on_a_picture_gives_its_colour() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([0, 160, 0, 255]));
        let pic = app.place_image_at(img, None, None).expect("picture");
        let b = app.doc().find_shape(pic).unwrap().bounds();
        let target = rect(&mut app, Rect::new(b.x1 + 10.0, b.y0, b.x1 + 20.0, b.y1));
        let stroke = app.doc().find_shape(target).unwrap().stroke.clone();
        assert!(stroke.is_some(), "the rectangle has an outline");
        app.select(Vec::new());
        app.eyedropper_click(b.center(), true, false, false);
        let c = app.doc().find_shape(target).unwrap().bounds().center();
        app.eyedropper_click(c, true, false, false);
        let t = app.doc().find_shape(target).unwrap();
        assert_eq!(t.fill, Fill::Solid(Color::rgb8(0, 160, 0)));
        assert_eq!(t.stroke, stroke);
    }

    /// #4166: a see-through part of a picture reads as shown there (the
    /// paper, here white), not as the hidden colour of its empty pixels;
    /// a solid part reads its own colour.
    #[test]
    fn a_see_through_part_of_a_picture_reads_as_shown() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        // Left half solid blue, right half empty pixels holding red.
        let img = image::RgbaImage::from_fn(20, 20, |x, _| {
            if x < 10 {
                image::Rgba([0, 0, 255, 255])
            } else {
                image::Rgba([255, 0, 0, 0])
            }
        });
        let pic = app.place_image_at(img, None, None).expect("picture");
        app.select(vec![]);
        let b = app.doc().find_shape(pic).unwrap().bounds();
        let left = Point::new(b.x0 + b.width() * 0.25, b.center().y);
        let right = Point::new(b.x0 + b.width() * 0.75, b.center().y);
        assert_eq!(app.sample_color_at(left, false), Some(Color::rgb8(0, 0, 255)));
        let c = app.sample_color_at(right, false).expect("a colour");
        assert_ne!(c, Color::rgb8(255, 0, 0), "{c:?}");
        let [r, g, bl] = c.to_rgb8();
        assert!(r > 240 && g > 240 && bl > 240, "{c:?}");
    }

    /// #6565: the One-Shot Color Eyedropper takes one colour from the
    /// drawing for the selection's fill (Shift: its outline) and the tool
    /// used before comes back; another tool chosen meanwhile ends it.
    #[test]
    fn the_one_shot_eyedropper_colours_the_selection_and_goes_back() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let red = Color::rgb8(200, 10, 10);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.select(vec![b]);
        app.set_tool(crate::tools::Tool::Rectangle);
        app.one_shot_eyedropper();
        assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.doc().find_shape(b).expect("b").fill, Fill::Solid(red));
        assert_eq!(app.tool, crate::tools::Tool::Rectangle);
        assert!(!app.eyedropper_one_shot);
        // Chosen and left for another tool: the eyedropper works as usual.
        app.one_shot_eyedropper();
        app.set_tool(crate::tools::Tool::Pick);
        assert!(!app.eyedropper_one_shot);
        app.set_tool(crate::tools::Tool::ColorEyedropper);
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
    }

    /// With objects selected, the colour sampled goes straight onto them
    /// (#2551): the fill, or the outline with Shift, in one undo step.
    #[test]
    fn a_sampled_colour_is_applied_to_the_selection() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let c = rect(&mut app, Rect::new(40.0, 0.0, 50.0, 10.0));
        let red = Color::rgb8(200, 10, 10);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.run(Command::SetFill {
            shapes: vec![b, c],
            fill: Fill::Solid(Color::rgb8(0, 0, 200)),
        });
        app.select(vec![b, c]);
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.eyedropper_color, Some(red));
        for id in [b, c] {
            assert_eq!(
                app.doc().find_shape(id).expect("shape").fill,
                Fill::Solid(red)
            );
        }
        assert_eq!(app.doc().find_shape(a).expect("a").fill, Fill::Solid(red));
        // One undo puts both back.
        app.engine.undo().expect("undo");
        for id in [b, c] {
            assert_eq!(
                app.doc().find_shape(id).expect("shape").fill,
                Fill::Solid(Color::rgb8(0, 0, 200))
            );
        }
        // Shift samples the outline colour and puts it on the outlines.
        let green = Color::rgb8(0, 150, 0);
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: Some(tracedraw_core::Stroke {
                color: green,
                ..Default::default()
            }),
        });
        app.select(vec![b]);
        app.eyedropper_reset();
        app.eyedropper_click(Point::new(5.0, 5.0), false, true, false);
        let sb = app.doc().find_shape(b).expect("b");
        assert_eq!(sb.stroke.as_ref().map(|s| s.color), Some(green));
        assert_eq!(sb.fill, Fill::Solid(Color::rgb8(0, 0, 200)));
    }

    /// #3995: with "Pick tool after applying to the selection" on, the
    /// Color Eyedropper hands over to the Pick tool once the sampled colour
    /// went onto the selection, which stays selected; off, it stays.
    #[test]
    fn the_pick_tool_comes_back_after_colouring_the_selection() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let red = Color::rgb8(200, 10, 10);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(red),
        });
        app.set_tool(crate::tools::Tool::ColorEyedropper);
        app.select(vec![b]);
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.tool, crate::tools::Tool::ColorEyedropper);
        app.settings.eyedropper_pick_after_apply = true;
        app.eyedropper_reset();
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::Solid(Color::rgb8(0, 0, 200)),
        });
        app.eyedropper_click(Point::new(5.0, 5.0), false, false, false);
        assert_eq!(app.doc().find_shape(b).expect("b").fill, Fill::Solid(red));
        assert_eq!(app.tool, crate::tools::Tool::Pick);
        assert_eq!(app.selection, vec![b]);
    }

    /// #5666: with Options > Edit > "Color Eyedropper: click gives the
    /// selection the clicked object's colors" on, a plain click gives the
    /// selection the fill and outline of the object clicked in one undo
    /// step; Shift+click the colour as the fill, or the outline once X
    /// chose it, and Alt the other one. Off, the outline stays as it was.
    #[test]
    fn the_eyedropper_option_colours_the_selection_from_the_object_clicked() {
        let red = Color::rgb8(200, 0, 0);
        let blue = Color::rgb8(0, 0, 200);
        let setup = |on: bool| {
            let mut app = App::headless();
            app.settings.eyedropper_to_selection = on;
            let a = rect(&mut app, Rect::new(0.0, 0.0, 20.0, 20.0));
            let b = rect(&mut app, Rect::new(40.0, 0.0, 60.0, 20.0));
            app.run(Command::SetFill {
                shapes: vec![b],
                fill: Fill::Solid(red),
            });
            app.run(Command::SetStroke {
                shapes: vec![b],
                stroke: Some(tracedraw_core::Stroke {
                    color: blue,
                    width: 2.0,
                    ..Default::default()
                }),
            });
            app.select(vec![a]);
            (app, a)
        };
        let inside_b = Point::new(50.0, 10.0);
        let (mut app, a) = setup(true);
        let before = app.doc().find_shape(a).expect("a").clone();
        assert!(app.eyedropper_to_selection_click(inside_b, false, false));
        let sa = app.doc().find_shape(a).expect("a").clone();
        assert_eq!(sa.fill, Fill::Solid(red));
        let st = sa.stroke.clone().expect("outline");
        assert_eq!((st.color, st.width), (blue, 2.0));
        assert_eq!(app.selection, vec![a], "the selection stays");
        app.undo();
        let back = app.doc().find_shape(a).expect("a");
        assert_eq!((&back.fill, &back.stroke), (&before.fill, &before.stroke), "one step");
        // Shift: the colour clicked on, as the fill.
        assert!(app.eyedropper_to_selection_click(inside_b, true, false));
        let sa = app.doc().find_shape(a).expect("a").clone();
        assert_eq!(sa.fill, Fill::Solid(red));
        assert_eq!(sa.stroke, before.stroke);
        // X chose the outline: Shift colours the outline, Alt the fill.
        app.undo();
        app.toggle_color_target();
        assert!(app.color_target_outline);
        assert!(app.eyedropper_to_selection_click(inside_b, true, false));
        let sa = app.doc().find_shape(a).expect("a").clone();
        assert_eq!(sa.stroke.as_ref().map(|s| s.color), Some(red));
        assert_eq!(sa.fill, before.fill);
        app.undo();
        assert!(app.eyedropper_to_selection_click(inside_b, false, true));
        assert_eq!(app.doc().find_shape(a).expect("a").fill, Fill::Solid(red));
        // A click on the selection itself or on nothing is left as usual.
        assert!(!app.eyedropper_to_selection_click(Point::new(10.0, 10.0), false, false));
        assert!(!app.eyedropper_to_selection_click(Point::new(200.0, 200.0), false, false));
        // Off: the eyedropper as it was; the outline is never taken.
        let (mut app, a) = setup(false);
        assert!(!app.eyedropper_to_selection_click(inside_b, false, false));
        app.eyedropper_click(inside_b, false, false, false);
        assert_eq!(app.doc().find_shape(a).expect("a").stroke, before.stroke);
    }

    /// #5666: D gives the selection the default fill and outline of its
    /// kind, in one undo step.
    #[test]
    fn d_gives_the_selection_the_default_fill_and_outline() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 20.0, 20.0));
        let first = app.doc().find_shape(a).expect("a").clone();
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::Solid(Color::rgb8(0, 150, 0)),
        });
        app.run(Command::SetStroke {
            shapes: vec![a],
            stroke: None,
        });
        app.select(vec![a]);
        app.default_fill_outline();
        let sa = app.doc().find_shape(a).expect("a");
        assert_eq!((&sa.fill, &sa.stroke), (&first.fill, &first.stroke));
        app.undo();
        assert_eq!(app.doc().find_shape(a).expect("a").stroke, None);
    }
}
