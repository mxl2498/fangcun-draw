//! The Color docker (Shift+F11). Three buttons at the top show or hide
//! its views: the color viewer (a saturation and brightness square beside
//! a hue strip), the sliders of the chosen color model, and a palette's
//! swatches. Above them the selected object's color sits beside the new
//! one, with its hexadecimal code and the gamut warning; below them Fill
//! and Outline apply the new color to the selection (to both at once
//! while the lock is on) and a "..." button drops the other actions (No
//! Fill, No Outline, Swap Colors, Add to Document Palette, Add to Custom
//! Spot Colors, Add to Color Styles Palette). When the selection changes,
//! the new color becomes the selected object's fill.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};
use tracedraw_core::{Color, Command, Fill, ShapeId};

/// The models the sliders offer, by their names in `Color::convert_to`.
pub const MODELS: [&str; 7] = ["RGB", "CMYK", "HSB", "HSL", "Lab", "Grayscale", "YIQ"];

/// Whether the docker shows the new colour as HEX: chosen in the Model
/// list, over an RGB colour (#2606).
pub fn hex_view(app: &App) -> bool {
    app.color_docker.hex && MODELS.get(app.color_model) == Some(&"RGB")
}

/// The views the top buttons show or hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Viewer,
    Sliders,
    Palette,
}

/// What the docker keeps between frames.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorDockerState {
    /// Color viewer, sliders and palette shown.
    pub shown: [bool; 3],
    /// The hue the viewer shows, kept while the color has none (greys).
    pub hue: f32,
    /// The palette the palette view shows (index into `App::palettes`).
    pub palette: usize,
    /// The selection the new color was last taken from, with the fill it
    /// had then (a fill changed, as by Convert Colors, is taken again).
    synced: Option<(Vec<ShapeId>, Option<Color>)>,
    /// Spot colours: the tint they are applied at (percent; the inks'
    /// Fill and Outline, a spot swatch of the palette view) and the name
    /// a new ink gets.
    pub tint: f32,
    pub new_ink: String,
    /// The ink whose name is being typed over, and the name as typed
    /// (#2187); it is given on Enter or when the field is left.
    pub ink_rename: Option<(u32, String)>,
    /// Fill and outline locked together: Fill and Outline each give the
    /// selection the new colour as both, in one step.
    pub lock: bool,
    /// Apply while choosing: a colour picked in the viewer, the sliders,
    /// the code or the palette goes to the selection's fill at once (one
    /// undo step for a drag), with no need to press Fill (#4107).
    pub live: bool,
    /// HEX chosen in the Model list: the colour is kept in RGB and shown
    /// by its hexadecimal code, without sliders (#2606).
    pub hex: bool,
    /// The viewer as a hue wheel round a saturation and brightness
    /// triangle, in place of the square and strip (gear menu, #5664).
    /// Off at first.
    pub wheel: bool,
    /// A row of colours in harmony with the new one under the viewer,
    /// by the rule chosen (gear menu, #5664). Off at first.
    pub harmonies: bool,
    pub harmony_rule: crate::palette_gen::Rule,
}

impl Default for ColorDockerState {
    fn default() -> Self {
        ColorDockerState {
            shown: [true, true, false],
            hue: 0.0,
            palette: 0,
            synced: None,
            tint: 100.0,
            new_ink: String::new(),
            ink_rename: None,
            lock: false,
            // Off at first: Fill or Outline gives the colour (#5182).
            live: false,
            hex: false,
            wheel: false,
            harmonies: false,
            harmony_rule: crate::palette_gen::Rule::Complementary,
        }
    }
}

/// The solid color of the first selected object's fill, if it has one.
fn selected_fill(app: &App) -> Option<Color> {
    app.selected_rc().first().and_then(|s| match &s.fill {
        Fill::Solid(c) => Some(*c),
        _ => None,
    })
}

/// Take the new color from the selection when the selection changed, or
/// when its fill went to another colour model (Tools > Convert Colors). A
/// CMYK or RGB fill brings the sliders to its own model, so a fill
/// converted to RGB shows RGB values, not the CMYK ones of the model the
/// sliders were in (#1254). A fill changed within its model (a colour
/// applied, an undo) leaves the new colour as it is.
fn follow_selection(app: &mut App) {
    let fill = selected_fill(app);
    let same = app.color_docker.synced.as_ref().is_some_and(|(sel, f)| {
        sel.as_slice() == app.selection.as_slice()
            && f.map(|c| c.model_name()) == fill.map(|c| c.model_name())
    });
    app.color_docker.synced = Some((app.selection.clone(), fill));
    if same {
        return;
    }
    if let Some(c) = fill {
        if matches!(c, Color::Cmyk { .. } | Color::Rgb { .. }) {
            if let Some(m) = MODELS.iter().position(|m| *m == c.model_name()) {
                app.color_model = m;
            }
        }
        set_color(app, c);
    }
}

/// Make `c` the new color, in the sliders' model; the viewer keeps its
/// hue for a grey.
fn set_color(app: &mut App, c: Color) {
    let model = MODELS.get(app.color_model).copied().unwrap_or("CMYK");
    app.mixer_color = c.convert_to(model);
    let (h, s, _) = crate::ui::color_picker::viewer_point(app.mixer_color);
    if s > 1e-3 {
        app.color_docker.hue = h;
    }
}

/// A colour sampled by the Color Eyedropper becomes the docker's new
/// colour as well.
pub fn take_sampled_color(app: &mut App, c: Color) {
    set_color(app, c);
}

/// A 28 x 26 picture button, shaded while `on`.
fn view_button(ui: &mut Ui, view: View, tip: &str, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 26.0), Sense::click());
    if on {
        ui.painter().rect_filled(rect, 2.0, Tokens::tool_active());
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
    }
    let r = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    let p = ui.painter();
    match view {
        View::Viewer => {
            hsb_square(p, r, 0.0, 4);
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, Tokens::icon()),
                egui::StrokeKind::Inside,
            );
        }
        View::Sliders => {
            for (i, at) in [0.3f32, 0.75, 0.5].iter().enumerate() {
                let y = r.top() + 3.0 + i as f32 * 5.0;
                p.line_segment(
                    [Pos2::new(r.left(), y), Pos2::new(r.right(), y)],
                    Stroke::new(1.0, Tokens::icon()),
                );
                p.rect_filled(
                    Rect::from_center_size(
                        Pos2::new(r.left() + r.width() * at, y),
                        Vec2::new(3.0, 4.5),
                    ),
                    0.5,
                    Tokens::icon(),
                );
            }
        }
        View::Palette => {
            let colors = [
                Color32::from_rgb(0xED, 0x1C, 0x24),
                Color32::from_rgb(0xFF, 0xF2, 0x00),
                Color32::from_rgb(0x00, 0xA6, 0x51),
                Color32::from_rgb(0x00, 0xAE, 0xEF),
                Color32::from_rgb(0x2E, 0x31, 0x92),
                Color32::from_rgb(0xEC, 0x00, 0x8C),
                Color32::WHITE,
                Color32::from_gray(0x80),
                Color32::BLACK,
            ];
            for (i, c) in colors.iter().enumerate() {
                let cell = Rect::from_min_size(
                    r.min + Vec2::new((i % 3) as f32 * 5.5, (i / 3) as f32 * 5.5),
                    Vec2::splat(5.0),
                );
                p.rect_filled(cell, 0.0, *c);
                p.rect_stroke(
                    cell,
                    0.0,
                    Stroke::new(0.5, Tokens::icon()),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    resp.rich_tip(tip)
}

fn to32(c: [f32; 3]) -> Color32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(q(c[0]), q(c[1]), q(c[2]))
}

/// The saturation (left to right) and brightness (bottom to top) square
/// of `hue`, as an `n` x `n` grid of shaded cells.
fn hsb_square(p: &Painter, r: Rect, hue: f32, n: usize) {
    color_square(p, r, &square_colors(hue, "HSB", n), n);
}

/// The screen colours of the viewer's square for `hue` in `model`, as an
/// `(n + 1)` x `(n + 1)` grid of vertex colours, row by row from the top:
/// in CMYK the look of the inks each point gives (#907), in RGB that of
/// its colour through the RGB profile (#6064), else the saturation and
/// brightness of the hue.
fn square_colors(hue: f32, model: &str, n: usize) -> Vec<Color32> {
    let n = n.max(1);
    let mut out = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        for i in 0..=n {
            let s = i as f32 / n as f32;
            let v = 1.0 - j as f32 / n as f32;
            out.push(viewer_look(hue, s, v, model));
        }
    }
    out
}

/// The colours of the square `id` for `hue` in `model`, kept between
/// frames while the hue, the model and the colour engine stay the same:
/// CMYK looks cost more than a frame should spend on them every time.
fn cached_square_colors(
    ui: &Ui,
    id: egui::Id,
    hue: f32,
    model: &str,
    n: usize,
) -> std::sync::Arc<Vec<Color32>> {
    // The models shown through the profiles: a change of profile
    // recomputes their squares.
    let managed = match model {
        "CMYK" => 1u8,
        "RGB" if rgb_through_profile() => 2,
        _ => 0,
    };
    let engine = if managed > 0 {
        tracedraw_core::color::engine::icc().map_or(0usize, |e| std::sync::Arc::as_ptr(&e) as usize)
    } else {
        0
    };
    let key = (hue.to_bits(), managed, n, engine);
    type Cached = (u32, u8, usize, usize);
    let id = id.with("colors");
    if let Some((k, c)) = ui.data(|d| d.get_temp::<(Cached, std::sync::Arc<Vec<Color32>>)>(id)) {
        if k == key {
            return c;
        }
    }
    let c = std::sync::Arc::new(square_colors(hue, model, n));
    ui.data_mut(|d| d.insert_temp(id, (key, c.clone())));
    c
}

/// The viewer's square from its vertex colours (`n` x `n` cells).
fn color_square(p: &Painter, r: Rect, colors: &[Color32], n: usize) {
    let mut mesh = Mesh::default();
    let n = n.max(1);
    for j in 0..=n {
        for i in 0..=n {
            let pos = r.min
                + Vec2::new(
                    r.width() * i as f32 / n as f32,
                    r.height() * j as f32 / n as f32,
                );
            let c = colors
                .get(j * (n + 1) + i)
                .copied()
                .unwrap_or(Color32::GRAY);
            mesh.colored_vertex(pos, c);
        }
    }
    let w = (n + 1) as u32;
    for j in 0..n as u32 {
        for i in 0..n as u32 {
            let a = j * w + i;
            mesh.add_triangle(a, a + 1, a + w);
            mesh.add_triangle(a + 1, a + w + 1, a + w);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// The hue strip, red at the top through the spectrum to red again: each
/// hue's pure colour as `viewer_look` shows it in `model`.
fn hue_strip(p: &Painter, r: Rect, model: &str) {
    let mut mesh = Mesh::default();
    let n = 36u32;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let c = viewer_look(t * 360.0, 1.0, 1.0, model);
        let y = r.top() + r.height() * t;
        mesh.colored_vertex(Pos2::new(r.left(), y), c);
        mesh.colored_vertex(Pos2::new(r.right(), y), c);
    }
    for k in 0..n {
        let a = k * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    p.add(Shape::mesh(mesh));
}

/// Where the viewer's ring shows `color` (saturation, brightness): at
/// the point last `picked` while the colour is still the one it gave,
/// else where the colour's screen look sits (#761).
fn shown_point(picked: Option<(f32, f32, Color)>, color: Color) -> (f32, f32) {
    match picked {
        Some((s, b, c)) if c == color => (s, b),
        _ => {
            let (_, s, b) = crate::ui::color_picker::viewer_point(color);
            (s, b)
        }
    }
}

/// The color viewer: drag in the square for saturation and brightness,
/// in the strip for the hue. Some((h, s, b)) when changed.
pub(crate) fn viewer(ui: &mut Ui, hue: f32, color: Color) -> Option<(f32, f32, f32)> {
    let side = (ui.available_width() - 34.0).clamp(80.0, 220.0);
    let mut out = None;
    ui.horizontal(|ui| {
        let (square, sq) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        // The point last picked, while the colour is still the one it gave:
        // in a model such as CMYK many points give the same colour (all
        // the darkest ones give K 100, shown lighter than they are), and
        // the ring stays where it was put instead of jumping to where that
        // colour's screen look sits (#761).
        let picked_id = sq.id.with("picked");
        let (s, b) = shown_point(ui.data(|d| d.get_temp(picked_id)), color);
        ui.add_space(8.0);
        let (strip, st) = ui.allocate_exact_size(Vec2::new(18.0, side), Sense::click_and_drag());
        let model = crate::ui::color_picker::edit_model(color);
        let colors = cached_square_colors(ui, sq.id, hue, model, 16);
        let p = ui.painter();
        color_square(p, square, &colors, 16);
        p.rect_stroke(
            square,
            0.0,
            Stroke::new(1.0, Tokens::control_border()),
            egui::StrokeKind::Outside,
        );
        hue_strip(p, strip, model);
        p.rect_stroke(
            strip,
            0.0,
            Stroke::new(1.0, Tokens::control_border()),
            egui::StrokeKind::Outside,
        );
        // Markers: a ring in the square, a bar across the strip.
        let at = square.min + Vec2::new(square.width() * s, square.height() * (1.0 - b));
        let ring = if b > 0.55 && s < 0.45 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        p.circle_stroke(at, 4.5, Stroke::new(1.5, ring));
        let y = strip.top() + strip.height() * (hue.rem_euclid(360.0) / 360.0);
        p.rect_stroke(
            Rect::from_min_max(
                Pos2::new(strip.left() - 2.0, y - 2.0),
                Pos2::new(strip.right() + 2.0, y + 2.0),
            ),
            1.0,
            Stroke::new(1.5, Tokens::icon()),
            egui::StrokeKind::Middle,
        );
        if sq.dragged() || sq.clicked() {
            if let Some(pos) = sq.interact_pointer_pos() {
                let ns = ((pos.x - square.left()) / square.width()).clamp(0.0, 1.0);
                let nb = 1.0 - ((pos.y - square.top()) / square.height()).clamp(0.0, 1.0);
                out = Some((hue, ns, nb));
            }
        }
        if let Some((h, ns, nb)) = out {
            // The colour this point gives, as the caller makes it.
            let c = crate::ui::color_picker::from_viewer(h, ns, nb, model);
            ui.data_mut(|d| d.insert_temp(picked_id, (ns, nb, c)));
        }
        if st.dragged() || st.clicked() {
            if let Some(pos) = st.interact_pointer_pos() {
                let t = ((pos.y - strip.top()) / strip.height()).clamp(0.0, 1.0);
                // Saturation 0 has no hue: show it at full saturation.
                let (ns, nb) = if s < 1e-3 { (1.0, b.max(0.5)) } else { (s, b) };
                out = Some((t * 360.0, ns, nb));
            }
        }
    });
    out
}

/// The wheel viewer's triangle corners for `hue` round `c` at radius
/// `r`: the pure hue, white, black. Hue 0 points up, the hues going
/// clockwise.
fn wheel_corners(c: Pos2, r: f32, hue: f32) -> [Pos2; 3] {
    let at = |deg: f32| {
        let t = deg.to_radians();
        c + Vec2::new(t.sin(), -t.cos()) * r
    };
    [at(hue), at(hue + 120.0), at(hue + 240.0)]
}

/// The point of the triangle `t` (hue, white, black) that shows
/// saturation `s` and brightness `b`.
fn triangle_point(t: [Pos2; 3], s: f32, b: f32) -> Pos2 {
    let (wh, ww, wk) = (s * b, (1.0 - s) * b, 1.0 - b);
    Pos2::new(
        t[0].x * wh + t[1].x * ww + t[2].x * wk,
        t[0].y * wh + t[1].y * ww + t[2].y * wk,
    )
}

/// The saturation and brightness at `p` in the triangle `t`, a point
/// outside it taken to the nearest of the triangle.
fn triangle_sb(t: [Pos2; 3], p: Pos2) -> (f32, f32) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let det = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if det.abs() < 1e-6 {
        return (0.0, 0.0);
    }
    let wh = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / det;
    let ww = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / det;
    let wk = 1.0 - wh - ww;
    let (wh, ww, wk) = (wh.max(0.0), ww.max(0.0), wk.max(0.0));
    let sum = wh + ww + wk;
    let (wh, ww) = if sum > 1e-6 { (wh / sum, ww / sum) } else { (0.0, 0.0) };
    let bright = (wh + ww).clamp(0.0, 1.0);
    let sat = if bright > 1e-6 { (wh / bright).clamp(0.0, 1.0) } else { 0.0 };
    (sat, bright)
}

/// The screen look of hue `h`, saturation `s`, brightness `b` in
/// `model`: in CMYK the look of the inks the point gives, in RGB that of
/// the colour it gives, both as the swatches show it, so through the
/// colour profiles (#6064).
fn viewer_look(h: f32, s: f32, b: f32, model: &str) -> Color32 {
    viewer_look_through(h, s, b, model, rgb_through_profile(), Color::to_rgb_f32)
}

/// Options > Edit "RGB colour viewer through the colour profile"
/// (#6064), copied here each frame: off, RGB keeps the plain square.
static RGB_THROUGH_PROFILE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_rgb_through_profile(on: bool) {
    RGB_THROUGH_PROFILE.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn rgb_through_profile() -> bool {
    RGB_THROUGH_PROFILE.load(std::sync::atomic::Ordering::Relaxed)
}

/// [`viewer_look`] with the screen conversion `screen`.
fn viewer_look_through(
    h: f32,
    s: f32,
    b: f32,
    model: &str,
    rgb_profile: bool,
    screen: impl Fn(Color) -> [f32; 3],
) -> Color32 {
    to32(if model == "CMYK" || (rgb_profile && model == "RGB") {
        screen(crate::ui::color_picker::from_viewer(h, s, b, model))
    } else {
        tracedraw_core::color::hsb_to_rgb(h, s, b)
    })
}

/// The wheel viewer (gear menu > Color wheel, #5664): drag round the
/// ring for the hue, in the triangle for saturation and brightness.
/// Some((h, s, b)) when changed, as [`viewer`].
pub(crate) fn wheel_viewer(ui: &mut Ui, hue: f32, color: Color) -> Option<(f32, f32, f32)> {
    let side = (ui.available_width() - 8.0).clamp(80.0, 246.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let picked_id = resp.id.with("picked");
    let (s, b) = shown_point(ui.data(|d| d.get_temp(picked_id)), color);
    let model = crate::ui::color_picker::edit_model(color);
    let centre = rect.center();
    let outer = side / 2.0 - 1.0;
    let ring = (outer * 0.16).max(8.0);
    let inner = outer - ring;
    let tri = wheel_corners(centre, inner - 3.0, hue);
    let p = ui.painter();
    // The ring of hues.
    let mut mesh = Mesh::default();
    let n = 72u32;
    for k in 0..=n {
        let deg = k as f32 * 360.0 / n as f32;
        let t = deg.to_radians();
        let dir = Vec2::new(t.sin(), -t.cos());
        let c = viewer_look(deg, 1.0, 1.0, model);
        mesh.colored_vertex(centre + dir * inner, c);
        mesh.colored_vertex(centre + dir * outer, c);
    }
    for k in 0..n {
        let a = k * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    p.add(Shape::mesh(mesh));
    // The triangle, as a lattice of small triangles: row i has the
    // brightness i / rows, the points along it the saturations.
    let rows = 16u32;
    let mut mesh = Mesh::default();
    for i in 0..=rows {
        let bi = i as f32 / rows as f32;
        for j in 0..=i {
            let si = if i == 0 { 0.0 } else { j as f32 / i as f32 };
            mesh.colored_vertex(triangle_point(tri, si, bi), viewer_look(hue, si, bi, model));
        }
    }
    let idx = |i: u32, j: u32| i * (i + 1) / 2 + j;
    for i in 0..rows {
        for j in 0..=i {
            mesh.add_triangle(idx(i, j), idx(i + 1, j), idx(i + 1, j + 1));
            if j < i {
                mesh.add_triangle(idx(i, j), idx(i + 1, j + 1), idx(i, j + 1));
            }
        }
    }
    p.add(Shape::mesh(mesh));
    // Markers: a bar across the ring, a ring in the triangle.
    let t = hue.to_radians();
    let dir = Vec2::new(t.sin(), -t.cos());
    p.line_segment(
        [centre + dir * (inner - 1.0), centre + dir * (outer + 1.0)],
        Stroke::new(3.0, Tokens::icon()),
    );
    let at = triangle_point(tri, s, b);
    let mark = if b > 0.55 && s < 0.45 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    p.circle_stroke(at, 4.5, Stroke::new(1.5, mark));
    // Which part a drag began in holds for the whole drag.
    let part_id = resp.id.with("part");
    let pos = resp.interact_pointer_pos();
    let on_ring = |q: Pos2| (q - centre).length() >= inner - 1.0;
    let ring_part = if resp.drag_started() || resp.clicked() {
        let r = pos.is_some_and(on_ring);
        ui.data_mut(|d| d.insert_temp(part_id, r));
        r
    } else {
        ui.data(|d| d.get_temp::<bool>(part_id))
            .unwrap_or_else(|| pos.is_some_and(on_ring))
    };
    let mut out = None;
    if resp.dragged() || resp.clicked() {
        if let Some(q) = pos {
            if ring_part {
                let d = q - centre;
                let h = d.x.atan2(-d.y).to_degrees().rem_euclid(360.0);
                // Saturation 0 has no hue: show it at full saturation.
                let (ns, nb) = if s < 1e-3 { (1.0, b.max(0.5)) } else { (s, b) };
                out = Some((h, ns, nb));
            } else {
                let (ns, nb) = triangle_sb(tri, q);
                out = Some((hue, ns, nb));
                let c = crate::ui::color_picker::from_viewer(hue, ns, nb, model);
                ui.data_mut(|d| d.insert_temp(picked_id, (ns, nb, c)));
            }
        }
    }
    out
}

/// The harmonies row (gear menu > Color harmonies, #5664): the rule's
/// list, then the colours it makes from `c`, the first `c` itself; a
/// click on one makes it the new colour; "+" adds them all to the
/// document palette.
fn harmonies_row(app: &mut App, ui: &mut Ui, c: Color) -> Option<Color> {
    use crate::palette_gen::Rule;
    let mut out = None;
    let colors = crate::palette_gen::generate(c, app.color_docker.harmony_rule, 5);
    let model = crate::ui::color_picker::edit_model(c);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let rule = app.color_docker.harmony_rule;
        crate::ui::keynav::ComboBox::from_id_salt("col_harmony_rule")
            .selected_text(tr(rule.key()))
            .width(110.0)
            .show_ui(ui, |ui| {
                for r in Rule::ALL {
                    if ui.selectable_label(r == rule, tr(r.key())).clicked() {
                        app.color_docker.harmony_rule = r;
                    }
                }
            })
            .response
            .rich_tip(tr("docker.color_harmonies_desc"));
        for (i, hc) in colors.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            swatch(ui.painter(), r, Some(*hc), false);
            let resp = resp.rich_tip_with(|| hc.to_hex());
            if resp.clicked() && i > 0 {
                out = Some(hc.convert_to(model));
            }
        }
        if ui
            .small_button("+")
            .rich_tip(tr("docker.harmonies_to_palette"))
            .clicked()
        {
            for hc in &colors {
                app.add_to_document_palette(*hc);
            }
        }
    });
    out
}

/// The colour `c` with its component `i` (in the order the sliders show
/// them) set to `v`, in the component's own scale (0 to 1 for RGB, CMYK,
/// saturation, brightness, lightness, grey and YIQ; degrees for a hue;
/// Lab's own ranges).
fn with_channel(c: Color, i: usize, v: f32) -> Color {
    let mut c = c;
    match (&mut c, i) {
        (Color::Rgb { r, .. }, 0) => *r = v,
        (Color::Rgb { g, .. }, 1) => *g = v,
        (Color::Rgb { b, .. }, 2) => *b = v,
        (Color::Cmyk { c, .. }, 0) => *c = v,
        (Color::Cmyk { m, .. }, 1) => *m = v,
        (Color::Cmyk { y, .. }, 2) => *y = v,
        (Color::Cmyk { k, .. }, 3) => *k = v,
        (Color::Hsb { h, .. }, 0) => *h = v,
        (Color::Hsb { s, .. }, 1) => *s = v,
        (Color::Hsb { b, .. }, 2) => *b = v,
        (Color::Hsl { h, .. }, 0) => *h = v,
        (Color::Hsl { s, .. }, 1) => *s = v,
        (Color::Hsl { l, .. }, 2) => *l = v,
        (Color::Lab { l, .. }, 0) => *l = v,
        (Color::Lab { a, .. }, 1) => *a = v,
        (Color::Lab { b, .. }, 2) => *b = v,
        (Color::Gray { v: g }, 0) => *g = v,
        (Color::Yiq { y, .. }, 0) => *y = v,
        (Color::Yiq { i, .. }, 1) => *i = v,
        (Color::Yiq { q, .. }, 2) => *q = v,
        _ => {}
    }
    c
}

/// The components of `c` as bits, a key that tells colours apart.
fn color_bits(c: Color) -> (u8, [u32; 4]) {
    let b = |v: f32| v.to_bits();
    match c {
        Color::Rgb { r, g, b: bb } => (0, [b(r), b(g), b(bb), 0]),
        Color::Cmyk { c, m, y, k } => (1, [b(c), b(m), b(y), b(k)]),
        Color::Hsb { h, s, b: bb } => (2, [b(h), b(s), b(bb), 0]),
        Color::Hsl { h, s, l } => (3, [b(h), b(s), b(l), 0]),
        Color::Lab { l, a, b: bb } => (4, [b(l), b(a), b(bb), 0]),
        Color::Gray { v } => (5, [b(v), 0, 0, 0]),
        Color::Yiq { y, i, q } => (6, [b(y), b(i), b(q), 0]),
        Color::Spot { ink, tint, .. } => (7, [ink, b(tint), 0, 0]),
        Color::Registration => (8, [0; 4]),
    }
}

/// Steps of a slider's gradient rail.
const RAIL_STEPS: usize = 16;

/// The screen colours along the rail of component `i` of `base`, from
/// `lo` to `hi` in the component's scale: the colour each point of the
/// rail would give, kept between frames while the other components stay
/// the same (a CMYK look costs more than a frame should spend on it every
/// time) and the colour profiles are the same.
fn rail_colors(
    ui: &Ui,
    id: egui::Id,
    base: Color,
    i: usize,
    lo: f32,
    hi: f32,
) -> std::sync::Arc<Vec<Color32>> {
    use std::sync::Arc;
    // RGB, CMYK and Lab (and a spot colour, shown by its CMYK) reach the
    // screen through the profiles: their rails are kept for the engine
    // they were worked out with. The cache holds that engine, so a new
    // one can never get its address.
    let engine = if matches!(
        base,
        Color::Rgb { .. } | Color::Cmyk { .. } | Color::Lab { .. } | Color::Spot { .. }
    ) {
        tracedraw_core::color::engine::icc()
    } else {
        None
    };
    type Key = ((u8, [u32; 4]), usize, u32, u32);
    type Cached = (
        Key,
        Option<Arc<tracedraw_core::color::IccEngine>>,
        Arc<Vec<Color32>>,
    );
    let key: Key = (color_bits(base), i, lo.to_bits(), hi.to_bits());
    let id = id.with("rail");
    if let Some((k, e, c)) = ui.data(|d| d.get_temp::<Cached>(id)) {
        let same_engine = match (&e, &engine) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if k == key && same_engine {
            return c;
        }
    }
    let colors: Vec<Color32> = (0..=RAIL_STEPS)
        .map(|k| {
            let t = k as f32 / RAIL_STEPS as f32;
            to32(with_channel(base, i, lo + (hi - lo) * t).to_rgb_f32())
        })
        .collect();
    let c = Arc::new(colors);
    ui.data_mut(|d| d.insert_temp::<Cached>(id, (key, engine, c.clone())));
    c
}

/// The gradient rail of a slider: `colors` left to right across `r`,
/// with a thin border.
fn gradient_rail(r: Rect, colors: &[Color32]) -> Shape {
    let n = colors.len().saturating_sub(1).max(1) as u32;
    let mut mesh = Mesh::default();
    for (k, c) in colors.iter().enumerate() {
        let x = r.left() + r.width() * k as f32 / n as f32;
        mesh.colored_vertex(Pos2::new(x, r.top()), *c);
        mesh.colored_vertex(Pos2::new(x, r.bottom()), *c);
    }
    for k in 0..n {
        let a = k * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    Shape::Vec(vec![
        Shape::mesh(mesh),
        Shape::rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, Tokens::control_border()),
            egui::StrokeKind::Outside,
        ),
    ])
}

/// The height of a slider's gradient rail.
const RAIL_HEIGHT: f32 = 8.0;

/// A slider with its letter and its value box; `value` is component `i`
/// of `base`, scaled by `scale` to show. The rail is the gradient of
/// the colours the component gives (cyan for C, red for R, the spectrum
/// for a hue), with the other components as they are.
#[allow(clippy::too_many_arguments)]
fn slider(
    ui: &mut Ui,
    label: &str,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    scale: f32,
    base: Color,
    i: usize,
) -> bool {
    ui.horizontal(|ui| {
        ui.add_sized([14.0, 18.0], egui::Label::new(label));
        let mut x = *value * scale;
        let width = (ui.available_width() - 64.0).clamp(60.0, 220.0);
        // The rail goes under the slider: its shape is set once the
        // slider says where it is.
        let rail = ui.painter().add(Shape::Noop);
        let mut resp = ui
            .scope(|ui| {
                ui.spacing_mut().slider_width = width;
                ui.spacing_mut().slider_rail_height = RAIL_HEIGHT;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                ui.add(
                    egui::Slider::new(&mut x, range.clone())
                        .show_value(true)
                        .max_decimals(1),
                )
            })
            .inner;
        // The wheel on hover steps it by one, as the other sliders (#1335).
        crate::ui::slider::wheel_on_hover(ui, &mut resp, &mut x, range.clone(), 1.0);
        let resp = resp.rich_tip(crate::ui::tips::pair(name, "color.channel_desc"));
        let colors = rail_colors(
            ui,
            resp.id,
            base,
            i,
            *range.start() / scale,
            *range.end() / scale,
        );
        let r = Rect::from_min_size(
            Pos2::new(resp.rect.left(), resp.rect.center().y - RAIL_HEIGHT / 2.0),
            Vec2::new(width, RAIL_HEIGHT),
        );
        ui.painter().set(rail, gradient_rail(r, &colors));
        let changed = resp.changed();
        if changed {
            *value = x / scale;
        }
        changed
    })
    .inner
}

/// The sliders of the color's model. True when one moved.
pub(crate) fn sliders(ui: &mut Ui, c: &mut Color) -> bool {
    let mut changed = false;
    let base = *c;
    match c {
        Color::Rgb { r, g, b } => {
            changed |= slider(ui, "R", "color.channel_red", r, 0.0..=255.0, 255.0, base, 0);
            changed |= slider(
                ui,
                "G",
                "color.channel_green",
                g,
                0.0..=255.0,
                255.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "B",
                "color.channel_blue",
                b,
                0.0..=255.0,
                255.0,
                base,
                2,
            );
        }
        Color::Cmyk { c, m, y, k } => {
            changed |= slider(
                ui,
                "C",
                "color.channel_cyan",
                c,
                0.0..=100.0,
                100.0,
                base,
                0,
            );
            changed |= slider(
                ui,
                "M",
                "color.channel_magenta",
                m,
                0.0..=100.0,
                100.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "Y",
                "color.channel_yellow",
                y,
                0.0..=100.0,
                100.0,
                base,
                2,
            );
            changed |= slider(
                ui,
                "K",
                "color.channel_black",
                k,
                0.0..=100.0,
                100.0,
                base,
                3,
            );
        }
        // Hues are degrees already.
        Color::Hsb { h, s, b } => {
            changed |= slider(ui, "H", "color.channel_hue", h, 0.0..=360.0, 1.0, base, 0);
            changed |= slider(
                ui,
                "S",
                "color.channel_saturation",
                s,
                0.0..=100.0,
                100.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "B",
                "color.channel_brightness",
                b,
                0.0..=100.0,
                100.0,
                base,
                2,
            );
        }
        Color::Hsl { h, s, l } => {
            changed |= slider(ui, "H", "color.channel_hue", h, 0.0..=360.0, 1.0, base, 0);
            changed |= slider(
                ui,
                "S",
                "color.channel_saturation",
                s,
                0.0..=100.0,
                100.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "L",
                "color.channel_lightness",
                l,
                0.0..=100.0,
                100.0,
                base,
                2,
            );
        }
        Color::Lab { l, a, b } => {
            changed |= slider(
                ui,
                "L",
                "color.channel_lightness",
                l,
                0.0..=100.0,
                1.0,
                base,
                0,
            );
            changed |= slider(
                ui,
                "a",
                "color.channel_lab_a",
                a,
                -128.0..=127.0,
                1.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "b",
                "color.channel_lab_b",
                b,
                -128.0..=127.0,
                1.0,
                base,
                2,
            );
        }
        Color::Gray { v } => {
            changed |= slider(
                ui,
                "L",
                "color.channel_gray",
                v,
                0.0..=100.0,
                100.0,
                base,
                0,
            );
        }
        Color::Yiq { y, i, q } => {
            changed |= slider(
                ui,
                "Y",
                "color.channel_luma",
                y,
                0.0..=255.0,
                255.0,
                base,
                0,
            );
            changed |= slider(
                ui,
                "I",
                "color.channel_yiq_i",
                i,
                0.0..=255.0,
                255.0,
                base,
                1,
            );
            changed |= slider(
                ui,
                "Q",
                "color.channel_yiq_q",
                q,
                0.0..=255.0,
                255.0,
                base,
                2,
            );
        }
        // A spot ink's tint is set where the inks are listed.
        Color::Registration | Color::Spot { .. } => {}
    }
    changed
}

/// A swatch of `c` in `r`; a white square crossed by a red diagonal for
/// no colour. A spot colour carries its dot, and the ring when it
/// `overprint`s (#2455).
fn swatch(p: &Painter, r: Rect, c: Option<Color>, overprint: bool) {
    match c {
        Some(c) => {
            let [cr, cg, cb] = c.to_rgb8();
            p.rect_filled(r, 0.0, Color32::from_rgb(cr, cg, cb));
            crate::ui::palette::swatch_marks(p, r, c, overprint);
        }
        None => {
            p.rect_filled(r, 0.0, Color32::WHITE);
            p.line_segment(
                [r.left_bottom(), r.right_top()],
                Stroke::new(1.0, Color32::from_rgb(0xE0, 0x40, 0x40)),
            );
        }
    }
    p.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, Tokens::control_border()),
        egui::StrokeKind::Outside,
    );
}

/// The fill-over-outline swatch: the new colour as the fill in front of
/// the selection's outline colour behind it; `overprint` says whether the
/// selection's fill and its outline overprint.
fn fill_outline_swatch(
    ui: &mut Ui,
    fill: Color,
    outline: Option<Color>,
    overprint: (bool, bool),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(38.0, 34.0), Sense::hover());
    let side = 24.0;
    let p = ui.painter();
    swatch(
        p,
        Rect::from_min_size(rect.min + Vec2::new(12.0, 8.0), Vec2::splat(side)),
        outline,
        overprint.1,
    );
    swatch(
        p,
        Rect::from_min_size(rect.min + Vec2::new(1.0, 1.0), Vec2::splat(side)),
        Some(fill),
        overprint.0,
    );
    resp
}

/// The colour of the first selected object's outline, else the outline
/// colour new graphic objects get (none after No Outline asked for the
/// defaults). The selection is the shared one gathered once a frame, not
/// a copy of every selected object.
fn selected_outline(app: &App) -> Option<Color> {
    match app.selected_rc().first() {
        Some(s) => s.stroke.as_ref().map(|st| st.color),
        None => app
            .doc()
            .defaults
            .graphic
            .stroke
            .as_ref()
            .map(|st| st.color),
    }
}

/// The reset of the panel: views, model, tint and lock back to their
/// defaults.
pub(crate) fn reset(app: &mut App) {
    let d = ColorDockerState::default();
    app.color_docker.shown = d.shown;
    app.color_docker.tint = d.tint;
    app.color_docker.lock = d.lock;
    app.color_docker.live = d.live;
    app.color_docker.hue = d.hue;
    app.color_docker.hex = d.hex;
    app.color_docker.wheel = d.wheel;
    app.color_docker.harmonies = d.harmonies;
    app.color_docker.harmony_rule = d.harmony_rule;
    let model = MODELS.iter().position(|m| *m == "CMYK").unwrap_or(1);
    if app.color_model != model {
        app.color_model = model;
        app.mixer_color = app.mixer_color.convert_to("CMYK");
    }
}

/// The gear's menu: the views, the lock and the reset of the panel.
fn options_menu(app: &mut App, ui: &mut Ui) {
    for (i, key) in [
        (0, "docker.color_viewers"),
        (1, "docker.color_sliders"),
        (2, "docker.color_palettes"),
    ] {
        let mut on = app.color_docker.shown[i];
        if ui.checkbox(&mut on, tr(key)).changed() {
            app.color_docker.shown[i] = on;
        }
    }
    ui.separator();
    let mut lock = app.color_docker.lock;
    if ui.checkbox(&mut lock, tr("docker.lock_colors")).changed() {
        app.color_docker.lock = lock;
    }
    let mut live = app.color_docker.live;
    if ui
        .checkbox(&mut live, tr("docker.apply_while_choosing"))
        .rich_tip(tr("docker.apply_while_choosing_desc"))
        .changed()
    {
        app.color_docker.live = live;
    }
    // A wheel viewer and colour harmonies, off at first (#5664).
    let mut wheel = app.color_docker.wheel;
    if ui
        .checkbox(&mut wheel, tr("docker.color_wheel"))
        .rich_tip(tr("docker.color_wheel_desc"))
        .changed()
    {
        app.color_docker.wheel = wheel;
    }
    let mut harmonies = app.color_docker.harmonies;
    if ui
        .checkbox(&mut harmonies, tr("docker.color_harmonies"))
        .rich_tip(tr("docker.color_harmonies_desc"))
        .changed()
    {
        app.color_docker.harmonies = harmonies;
    }
    ui.separator();
    if ui.ibutton("docker.reset_panel").clicked() {
        reset(app);
        ui.close();
    }
}

/// The top row: the view buttons, the model list across the rest of the
/// width, the gear.
fn top_row(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, view, key) in [
            (0, View::Viewer, "docker.color_viewers"),
            (1, View::Sliders, "docker.color_sliders"),
            (2, View::Palette, "docker.color_palettes"),
        ] {
            let on = app.color_docker.shown[i];
            if view_button(ui, view, &tr(key), on).clicked() {
                app.color_docker.shown[i] = !on;
            }
        }
        ui.add_space(6.0);
        let gear = 28.0;
        let hex = hex_view(app);
        let model = if hex {
            crate::ui::color_picker::HEX
        } else {
            MODELS.get(app.color_model).copied().unwrap_or("CMYK")
        };
        let width = (ui.available_width() - gear - 10.0).clamp(80.0, 240.0);
        crate::ui::keynav::ComboBox::from_id_salt("col_model")
            .selected_text(model)
            .width(width)
            .show_ui(ui, |ui| {
                for (i, m) in MODELS.iter().enumerate() {
                    if ui
                        .selectable_label(!hex && app.color_model == i, *m)
                        .clicked()
                    {
                        app.color_model = i;
                        app.color_docker.hex = false;
                        app.mixer_color = app.mixer_color.convert_to(m);
                    }
                }
                // HEX: the colour in RGB, typed or read as its code
                // (#2606).
                if ui
                    .selectable_label(hex, crate::ui::color_picker::HEX)
                    .rich_tip(crate::ui::tips::keyed("docker.hex_color"))
                    .clicked()
                {
                    app.color_model = MODELS.iter().position(|m| *m == "RGB").unwrap_or(0);
                    app.color_docker.hex = true;
                    app.mixer_color = app.mixer_color.convert_to("RGB");
                }
            })
            .response
            .rich_tip(tr("docker.model"));
        ui.add_space(4.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(gear, 26.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
        }
        crate::ui::icons::draw_action(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
            crate::ui::icons::Action::Options,
            Tokens::icon(),
        );
        let resp = resp.rich_tip(crate::ui::tips::keyed("docker.panel_options"));
        egui::Popup::menu(&resp)
            .id(egui::Id::new("col_options_menu"))
            .show(|ui| options_menu(app, ui));
    });
}

/// The hex row: the new colour's code in the buffered field the colour
/// picker uses, so a code can be typed, erased, copied and pasted, and
/// the gamut warning.
fn hex_row(ui: &mut Ui, c: &mut Color) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(tr("docker.hex"));
        changed = crate::ui::color_picker::hex_field(ui, egui::Id::new("col_docker_hex"), c);
        if !c.in_cmyk_gamut(6.0) {
            gamut_warning(ui).rich_tip(tr("docker.gamut_warning"));
        }
    });
    changed
}

/// Draw the docker.
pub fn color(app: &mut App, ui: &mut Ui) {
    follow_selection(app);
    top_row(app, ui);
    ui.add_space(4.0);
    let mut c = app.mixer_color;
    let mut changed = false;
    if app.color_docker.shown[0] {
        let picked = if app.color_docker.wheel {
            wheel_viewer(ui, app.color_docker.hue, c)
        } else {
            viewer(ui, app.color_docker.hue, c)
        };
        if let Some((h, s, b)) = picked {
            app.color_docker.hue = h;
            c = crate::ui::color_picker::from_viewer(
                h,
                s,
                b,
                crate::ui::color_picker::edit_model(c),
            );
            changed = true;
        }
        ui.add_space(6.0);
    }
    // HEX shows the code alone, in the row under (#2606).
    if app.color_docker.shown[1] && !hex_view(app) {
        let mut m = c;
        if sliders(ui, &mut m) {
            c = m;
            changed = true;
        }
        ui.add_space(2.0);
    }
    if app.color_docker.harmonies {
        if let Some(hc) = harmonies_row(app, ui, c) {
            c = hc;
            changed = true;
        }
        ui.add_space(4.0);
    }
    changed |= hex_row(ui, &mut c);
    ui.add_space(4.0);
    let mut swatch = None;
    if app.color_docker.shown[2] {
        if let Some((pc, outline)) = palette_view(app, ui) {
            c = pc;
            changed = true;
            swatch = Some(outline);
        }
        ui.add_space(6.0);
    }
    if changed {
        c = take_pick(app, c, swatch);
    }
    if app.live_fill.is_some() && !ui.input(|i| i.pointer.any_down()) {
        app.end_live_fill();
    }
    actions(app, ui, c);
    ui.add_space(6.0);
    // One Tint control: under the palette's swatches when they show.
    let tint_shown = app.color_docker.shown[2] && !app.palettes.is_empty();
    spot_inks(app, ui, c, !tint_shown);
}

/// `c` picked in the panel becomes the new colour, and the colour of the
/// selection when it should (#4107): a swatch of the palette view
/// (`swatch`: whether it was a right click) colours it at once, as the
/// palette bar does, left the fill (both while the lock is on), right
/// the outline; with Apply while choosing on, any other pick goes to its
/// fill, a drag making one undo step. Returns the new colour.
fn take_pick(app: &mut App, c: Color, swatch: Option<bool>) -> Color {
    set_color(app, c);
    let has = !app.selection.is_empty();
    match swatch {
        Some(_) if has && app.color_docker.lock => app.apply_fill_and_outline(c),
        Some(true) if has => app.apply_outline_color(Some(c)),
        Some(false) if has => app.apply_fill(Fill::Solid(c)),
        None if has && app.color_docker.live => app.apply_fill_live(Fill::Solid(app.mixer_color)),
        _ => {}
    }
    app.mixer_color
}

/// The text of the button that drops the other actions.
pub(crate) const MORE_ACTIONS: &str = "...";

/// The strip's eyedropper button: the Color Eyedropper tool's own icon,
/// as in the toolbox (it showed the outline pen's picture, #1485),
/// pushed in while that tool is on.
fn eyedropper_button(app: &App, ui: &mut Ui) -> Response {
    crate::ui::propbar::tool_button(
        ui,
        crate::tools::Tool::ColorEyedropper,
        &tr("docker.eyedropper"),
        true,
        app.tool == crate::tools::Tool::ColorEyedropper,
    )
}

/// A small text button with a button's frame, so it reads as one and
/// not as a label (#1485); `enabled` or pale.
fn small_action(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).small()),
    )
}

/// The bottom strip: the lock, the fill-over-outline swatch, the
/// eyedropper and the button that drops the other actions (No Fill, No
/// Outline, Swap Colors, and adding the new colour `c` to the document
/// palette, the spot inks or the colour styles); under the swatch, Fill
/// and Outline apply `c` to the selection (both at once while the lock
/// is on).
fn actions(app: &mut App, ui: &mut Ui, c: Color) {
    let has = !app.selection.is_empty();
    let lock = app.color_docker.lock;
    let outline = selected_outline(app);
    let overprint = (
        app.selection_overprint(true) == Some(true),
        app.selection_overprint(false) == Some(true),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if crate::ui::propbar::pic_button(
            ui,
            crate::ui::propbar::Pic::Lock(lock),
            &crate::ui::tips::keyed("docker.lock_colors"),
            true,
            lock,
        )
        .clicked()
        {
            app.color_docker.lock = !lock;
        }
        fill_outline_swatch(ui, c, outline, overprint).rich_tip_with(|| {
            format!(
                "{}\n{}",
                trf("docker.swatch_fill", &[("c", &c.to_hex())]),
                trf(
                    "docker.swatch_outline",
                    &[(
                        "c",
                        &outline.map_or_else(|| tr("docker.fill_none"), |o| o.to_hex())
                    )],
                ),
            )
        });
        if eyedropper_button(app, ui).clicked() {
            app.docker_eyedropper();
        }
        ui.menu_button(MORE_ACTIONS, |ui| more_actions(app, ui, c, has))
            .response
            .rich_tip(crate::ui::tips::keyed("docker.more_actions"));
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.add_space(30.0);
        if small_action(ui, has, &tr("docker.fill"))
            .rich_tip(crate::ui::tips::pair(
                "docker.fill",
                "docker.color_fill_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "docker.fill",
                "docker.color_fill_desc",
            ))
            .clicked()
        {
            if lock {
                app.apply_fill_and_outline(c);
            } else {
                app.apply_fill(Fill::Solid(c));
            }
        }
        if small_action(ui, has, &tr("docker.outline"))
            .rich_tip(crate::ui::tips::pair(
                "docker.outline",
                "docker.color_outline_desc",
            ))
            .rich_disabled_tip(crate::ui::tips::pair(
                "docker.outline",
                "docker.color_outline_desc",
            ))
            .clicked()
        {
            if lock {
                app.apply_fill_and_outline(c);
            } else {
                app.apply_outline_color(Some(c));
            }
        }
    });
    if let Some(ec) = app.eyedropper_color {
        if ui
            .add(crate::ui::btn_icons::Ib::with_text("docker.use_sampled", trf("docker.use_sampled", &[("c", &ec.to_hex())])).small())
            .rich_tip(crate::ui::tips::keyed("docker.use_sampled_tip"))
            .clicked()
        {
            set_color(app, ec);
        }
    }
}

/// The items of the "..." menu; `has`: something is selected.
fn more_actions(app: &mut App, ui: &mut Ui, c: Color, has: bool) {
    if ui
        .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.no_fill"))
        .clicked()
    {
        app.apply_fill(Fill::None);
        ui.close();
    }
    if ui
        .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.no_outline_action"))
        .clicked()
    {
        app.apply_outline_color(None);
        ui.close();
    }
    if ui
        .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.swap_colors"))
        .clicked()
    {
        app.swap_colors();
        ui.close();
    }
    // Two objects exchange their fills; each outline takes its own
    // object's fill colour (#3770).
    if ui
        .add_enabled(app.selection.len() == 2, crate::ui::btn_icons::Ib::new("docker.swap_fills"))
        .rich_tip(crate::ui::tips::keyed("docker.swap_fills"))
        .clicked()
    {
        app.swap_fills();
        ui.close();
    }
    if ui
        .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.outline_from_fill"))
        .rich_tip(crate::ui::tips::keyed("docker.outline_from_fill"))
        .clicked()
    {
        app.outline_from_fill();
        ui.close();
    }
    ui.separator();
    if ui.ibutton("docker.add_to_document_palette").clicked() {
        app.add_to_document_palette(c);
        ui.close();
    }
    if ui.ibutton("docker.add_to_spot_colors").clicked() {
        let name = spot_ink_name(app, c);
        add_ink(app, name, c);
        app.color_docker.new_ink.clear();
        ui.close();
    }
    if ui.ibutton("docker.add_to_color_styles").clicked() {
        crate::ui::dockers2::add_color_style(app, c);
        ui.close();
    }
}

/// The name of a spot ink added from the "..." menu: the name typed in
/// Ink name, else the colour's hexadecimal code; either made unique
/// among the drawing's inks with a number.
fn spot_ink_name(app: &App, c: Color) -> String {
    let typed = app.color_docker.new_ink.trim();
    let base = if typed.is_empty() {
        c.to_hex()
    } else {
        typed.to_string()
    };
    let taken = |n: &str| app.doc().inks.iter().any(|i| i.name == n);
    if !taken(&base) {
        return base;
    }
    let numbered = (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n));
    numbered.unwrap_or(base)
}

/// The out-of-gamut sign: an orange triangle with an exclamation mark,
/// drawn rather than taken from a font (no bundled font has the warning
/// sign character, so it drew as an empty box, #949).
fn gamut_warning(ui: &mut Ui) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
    let orange = Color32::from_rgb(200, 120, 0);
    let p = ui.painter();
    let top = Pos2::new(r.center().x, r.top() + 1.5);
    let left = Pos2::new(r.left() + 1.0, r.bottom() - 1.5);
    let right = Pos2::new(r.right() - 1.0, r.bottom() - 1.5);
    p.add(Shape::convex_polygon(
        vec![top, right, left],
        orange,
        Stroke::NONE,
    ));
    let x = r.center().x;
    let white = Stroke::new(1.6, Color32::WHITE);
    p.line_segment(
        [Pos2::new(x, r.top() + 6.0), Pos2::new(x, r.bottom() - 6.0)],
        white,
    );
    p.circle_filled(Pos2::new(x, r.bottom() - 3.8), 0.9, Color32::WHITE);
    resp
}

/// The remove button of a spot ink: the multiplication sign, which the
/// bundled interface font has (a heavier cross drew as an empty box on
/// systems without a font for it, #949).
const REMOVE_INK: char = '\u{00D7}';

/// The drawing's spot inks: each applies as fill or outline at the tint;
/// a new one takes the new color's process values and the name typed.
/// `with_tint`: the Tint control shows here (not when the palette view
/// already shows it).
fn spot_inks(app: &mut App, ui: &mut Ui, current: Color, with_tint: bool) {
    crate::ui::chrome::section(ui, &tr("docker.spot_inks"));
    let has = !app.selection.is_empty();
    let tint = app.color_docker.tint.clamp(0.0, 100.0) / 100.0;
    let inks = app.doc().inks.clone();
    let mut remove = None;
    let mut rename = None;
    let mut recolor = None;
    for ink in &inks {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
            let [cr, cg, cb] = ink.color(tint).to_rgb8();
            ui.painter()
                .rect_filled(r, 0.0, Color32::from_rgb(cr, cg, cb));
            ui.painter().rect_stroke(
                r,
                0.0,
                Stroke::new(0.5, Tokens::icon()),
                egui::StrokeKind::Inside,
            );
            // The name, typed over in place and given on Enter or when
            // the field is left (#2187).
            let mut name = match &app.color_docker.ink_rename {
                Some((id, typed)) if *id == ink.id => typed.clone(),
                _ => ink.name.clone(),
            };
            let field = ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(110.0))
                .rich_tip(tr("docker.ink_name"));
            if field.changed() {
                app.color_docker.ink_rename = Some((ink.id, name));
            }
            if field.lost_focus() {
                if let Some((id, typed)) = app.color_docker.ink_rename.take() {
                    rename = Some((id, typed));
                }
            }
            if ui
                .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.fill").small())
                .rich_tip(crate::ui::tips::pair("docker.fill", "docker.ink_fill_desc"))
                .clicked()
            {
                app.apply_fill(Fill::Solid(ink.color(tint)));
            }
            if ui
                .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.outline").small())
                .rich_tip(crate::ui::tips::pair(
                    "docker.outline",
                    "docker.ink_outline_desc",
                ))
                .clicked()
            {
                app.apply_outline_color(Some(ink.color(tint)));
            }
            // Give the ink the docker's colour (#6498): every object and
            // swatch using it follows, each at its own tint.
            if ui
                .add_enabled(
                    !matches!(current, Color::Spot { ink: i, .. } if i == ink.id),
                    crate::ui::btn_icons::Ib::new("docker.ink_set_color").small(),
                )
                .rich_tip(crate::ui::tips::keyed("docker.ink_set_color"))
                .clicked()
            {
                recolor = Some(ink.id);
            }
            if ui
                .small_button(REMOVE_INK.to_string())
                .rich_tip(tr("docker.remove_ink"))
                .clicked()
            {
                remove = Some(ink.id);
            }
        });
    }
    if with_tint && !inks.is_empty() {
        tint_row(app, ui);
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.color_docker.new_ink)
                .hint_text(tr("docker.ink_name"))
                .desired_width(120.0),
        )
        .rich_tip(crate::ui::tips::pair(
            "docker.ink_name",
            "docker.ink_name_desc",
        ));
        let name = app.color_docker.new_ink.trim().to_string();
        let taken = inks.iter().any(|i| i.name == name);
        if ui
            .add_enabled(
                !name.is_empty() && !taken,
                crate::ui::btn_icons::Ib::new("docker.new_ink"),
            )
            .rich_tip(tr("docker.new_ink_tip"))
            .clicked()
        {
            add_ink(app, name, current);
            app.color_docker.new_ink.clear();
        }
    });
    if let Some((id, name)) = rename {
        rename_ink(app, id, &name);
    }
    if let Some(id) = recolor {
        set_ink_color(app, id, current);
    }
    if let Some(id) = remove {
        let inks: Vec<_> = app
            .doc()
            .inks
            .iter()
            .filter(|i| i.id != id)
            .cloned()
            .collect();
        app.run(Command::SetInks { inks });
    }
}

/// Give spot ink `id` the name `name` (#2187), as one undo step.
/// Objects and swatches refer to an ink by its number, so all of them
/// take the new name, as does the separation it prints on. Nothing
/// changes for an empty name, one another ink of the drawing has, or
/// the name it has already. Says whether it was renamed.
pub fn rename_ink(app: &mut App, id: u32, name: &str) -> bool {
    let name = name.trim();
    let inks = &app.doc().inks;
    let taken = inks.iter().any(|i| i.id != id && i.name == name);
    let same = inks.iter().any(|i| i.id == id && i.name == name);
    if name.is_empty() || taken || same || app.doc().ink(id).is_none() {
        return false;
    }
    let inks = inks
        .iter()
        .map(|i| {
            let mut i = i.clone();
            if i.id == id {
                i.name = name.to_string();
            }
            i
        })
        .collect();
    app.run(Command::SetInks { inks });
    true
}

/// Give spot ink `id` the process colour `c` stands for (#6498), as one
/// undo step: the ink keeps its name, number and plate, and every object
/// using it (fills, gradient stops, outlines, text, the objects inside
/// groups and symbols) and the document palette's swatches of it show
/// the new colour, each at its own tint. Says whether anything changed:
/// nothing does for an unknown ink, or a colour it stands for already.
pub fn set_ink_color(app: &mut App, id: u32, c: Color) -> bool {
    let Some(old) = app.doc().ink(id).cloned() else {
        return false;
    };
    let cmyk = match c.convert_to("CMYK") {
        Color::Cmyk { c, m, y, k } => [c, m, y, k],
        _ => return false,
    };
    if cmyk == old.cmyk {
        return false;
    }
    let new = tracedraw_core::document::Ink {
        cmyk,
        ..old.clone()
    };
    let retinted = |c: Color| match c {
        Color::Spot { ink, tint, .. } if ink == id => new.color(tint),
        c => c,
    };
    let doc = app.doc();
    let mut used = crate::color_styles::document_colors(doc);
    used.extend(crate::color_styles::shapes_colors(
        doc.symbols.iter().map(|s| &s.shape),
    ));
    let pairs: Vec<(Color, Color)> = used
        .into_iter()
        .map(|c| (c, retinted(c)))
        .filter(|(a, b)| a != b)
        .collect();
    let inks = doc
        .inks
        .iter()
        .map(|i| if i.id == id { new.clone() } else { i.clone() })
        .collect();
    let palette: Vec<Color> = doc.palette.iter().map(|c| retinted(*c)).collect();
    let mut cmds = vec![Command::SetInks { inks }];
    if palette != doc.palette {
        cmds.push(Command::SetDocumentPalette { colors: palette });
    }
    if !pairs.is_empty() {
        cmds.push(Command::ReplaceColors {
            pairs,
            shapes: Vec::new(),
            parts: Default::default(),
        });
    }
    if let Err(e) = app.engine.run_batch("Spot Inks", &cmds) {
        app.status = e.to_string();
        return false;
    }
    true
}

/// Add a spot ink named `name` standing for `c` in process inks.
pub fn add_ink(app: &mut App, name: String, c: Color) -> u32 {
    let id = app.doc().next_ink_id();
    let cmyk = match c.convert_to("CMYK") {
        Color::Cmyk { c, m, y, k } => [c, m, y, k],
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    let mut inks = app.doc().inks.clone();
    inks.push(tracedraw_core::document::Ink { id, name, cmyk });
    app.run(Command::SetInks { inks });
    id
}

/// A palette swatch clicked: a spot colour at the tint `t` (0 to 1) of
/// its ink, as the inks' Fill and Outline apply it; any other colour as
/// it is, so a tint chosen for an ink never lightens a plain swatch.
/// `t` 1 is the swatch itself.
pub(crate) fn at_tint(c: Color, t: f32) -> Color {
    match c {
        Color::Spot {
            ink, c, m, y, k, ..
        } if t < 1.0 => Color::Spot {
            ink,
            tint: t.max(0.0),
            c,
            m,
            y,
            k,
        },
        other => other,
    }
}

/// The palette view: the palette chosen in the list, as swatches, and
/// the tint under them; a click takes the swatch's color (a spot colour
/// at the tint).
/// The palette view; the swatch clicked, at the tint, and whether it was
/// a right click (the outline).
fn palette_view(app: &mut App, ui: &mut Ui) -> Option<(Color, bool)> {
    if app.palettes.is_empty() {
        return None;
    }
    let mut chosen = app.color_docker.palette.min(app.palettes.len() - 1);
    crate::ui::keynav::ComboBox::from_id_salt("col_palette")
        .selected_text(tr(app.palettes[chosen].name_key()))
        .width(crate::ui::docker_form::fit_w(ui, 240.0))
        .show_ui(ui, |ui| {
            for (i, pal) in app.palettes.iter().enumerate() {
                if ui
                    .selectable_label(chosen == i, tr(pal.name_key()))
                    .clicked()
                {
                    chosen = i;
                }
            }
        });
    app.color_docker.palette = chosen;
    let mut out = None;
    let cell = 16.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(2.0);
        for (name, c) in app.palettes[chosen].colors.iter().take(512) {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
            let [cr, cg, cb] = c.to_rgb8();
            ui.painter()
                .rect_filled(r, 0.0, Color32::from_rgb(cr, cg, cb));
            ui.painter().rect_stroke(
                r,
                0.0,
                Stroke::new(if resp.hovered() { 1.5 } else { 0.5 }, Tokens::icon()),
                egui::StrokeKind::Inside,
            );
            let resp = resp.rich_tip(name);
            if resp.clicked() {
                out = Some((*c, false));
            } else if resp.secondary_clicked() {
                out = Some((*c, true));
            }
        }
    });
    tint_row(app, ui);
    out.map(|(c, o)| (at_tint(c, app.color_docker.tint / 100.0), o))
}

/// The tint: a box and a slider, 0 to 100 %.
fn tint_row(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(tr("docker.tint"));
        ui.spacing_mut().slider_width = (ui.available_width() - 70.0).clamp(60.0, 140.0);
        // A rail in the slider colour: a plain slider's groove has the
        // white of fields and vanished on the panel (#949).
        let mut resp = ui.add(crate::ui::Rail(
            egui::Slider::new(&mut app.color_docker.tint, 0.0..=100.0)
                .suffix(" %")
                .max_decimals(0),
        ));
        crate::ui::slider::wheel_on_hover(
            ui,
            &mut resp,
            &mut app.color_docker.tint,
            0.0..=100.0,
            1.0,
        );
        resp.rich_tip(crate::ui::tips::pair("docker.tint", "docker.tint_desc"));
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tracedraw_core::ShapeKind;

    /// The wheel over a colour slider or the tint slider steps it by one
    /// on hover, as over the other sliders, with no click first (#1335).
    #[test]
    fn the_wheel_over_a_colour_slider_steps_it() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let mut c = Color::Rgb {
            r: 100.0 / 255.0,
            g: 0.5,
            b: 0.5,
        };
        let run = |ctx: &egui::Context, app: &mut App, c: &mut Color, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0))),
                events,
                ..Default::default()
            };
            let mut rows = Vec::new();
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let top = ui.cursor().top();
                    sliders(ui, c);
                    let mid = ui.cursor().top();
                    tint_row(app, ui);
                    rows.push((ui.min_rect().left(), top, mid, ui.cursor().top()));
                });
            });
            out.textures_delta.clear();
            rows
        };
        let notch = |up: bool| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, if up { 1.0 } else { -1.0 }),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        };
        run(&ctx, &mut app, &mut c, Vec::new());
        // Where the colour sliders start, end and the tint row ends.
        let (left, top, mid, bottom) = run(&ctx, &mut app, &mut c, Vec::new())[0];
        // The red slider: the first row, on its groove.
        let red = Pos2::new(left + 60.0, top + 9.0);
        run(&ctx, &mut app, &mut c, vec![egui::Event::PointerMoved(red)]);
        run(&ctx, &mut app, &mut c, vec![notch(true)]);
        let Color::Rgb { r, .. } = c else {
            panic!("still RGB")
        };
        assert!(
            (r * 255.0 - 101.0).abs() < 1e-3,
            "a notch up: {}",
            r * 255.0
        );
        assert!(crate::ui::field::wheel_taken(&ctx), "the panel stays");
        // The tint slider: the last row.
        app.color_docker.tint = 50.0;
        let tint = Pos2::new(left + 80.0, (mid + bottom) / 2.0);
        run(
            &ctx,
            &mut app,
            &mut c,
            vec![egui::Event::PointerMoved(tint)],
        );
        run(&ctx, &mut app, &mut c, vec![notch(false)]);
        assert_eq!(app.color_docker.tint, 49.0, "a notch down");
    }

    /// The other places that drew the same remove cross as a spot ink.
    const CROSS_SOURCES: [(&str, &str); 11] = [
        ("dockers.rs", include_str!("dockers.rs")),
        ("dockers2.rs", include_str!("dockers2.rs")),
        ("effect_dialog.rs", include_str!("effect_dialog.rs")),
        ("effects_docker.rs", include_str!("effects_docker.rs")),
        ("export_docker.rs", include_str!("export_docker.rs")),
        ("focus_bar.rs", include_str!("focus_bar.rs")),
        ("font_sampler.rs", include_str!("font_sampler.rs")),
        ("lab_dialog.rs", include_str!("lab_dialog.rs")),
        ("options.rs", include_str!("options.rs")),
        (
            "print_merge_docker.rs",
            include_str!("print_merge_docker.rs"),
        ),
        ("toolbar.rs", include_str!("toolbar.rs")),
    ];

    /// The characters `src` writes as `\u{...}` escapes or as non-ASCII
    /// characters outside comments: its text icons.
    pub(crate) fn source_glyphs(src: &str) -> Vec<char> {
        let mut out = Vec::new();
        for line in src.lines() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            out.extend(code.chars().filter(|c| !c.is_ascii()));
            for (at, _) in code.match_indices("\\u{") {
                let rest = &code[at + 3..];
                let Some(end) = rest.find('}') else { continue };
                if let Some(c) = u32::from_str_radix(&rest[..end], 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    out.push(c);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Every text icon of the panel is in the fonts the app bundles, so
    /// it never draws as an empty box where no system font has it: the
    /// remove button of a spot ink and the out-of-gamut sign did (#949).
    /// The other remove buttons use the same cross, which the bundled
    /// fonts have, instead of the heavy cross U+2715, which they lack.
    #[test]
    fn every_text_icon_is_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts_bundled(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(12.0);
        let has = |c: char| ctx.fonts_mut(|f| f.has_glyph(&font, c));
        let glyphs = source_glyphs(include_str!("color_docker.rs"));
        assert!(glyphs.contains(&REMOVE_INK), "{glyphs:?}");
        let missing: Vec<String> = glyphs
            .into_iter()
            .filter(|c| !has(*c))
            .map(|c| format!("U+{:04X}", c as u32))
            .collect();
        assert!(missing.is_empty(), "not in the bundled fonts: {missing:?}");
        let heavy = char::from_u32(0x2715).expect("a char");
        assert!(!has(heavy));
        for (name, src) in CROSS_SOURCES {
            let glyphs = source_glyphs(src);
            assert!(glyphs.contains(&REMOVE_INK), "{name}");
            assert!(!glyphs.contains(&heavy), "{name}");
        }
    }

    /// The spot ink tint slider shows its groove: a rail as wide as the
    /// slider, in the slider rail colour rather than the white of fields
    /// that the panel is drawn on (#949).
    #[test]
    fn the_tint_slider_shows_its_rail() {
        let mut app = App::headless();
        add_ink(
            &mut app,
            "Gold".into(),
            Color::cmyk_pct(0.0, 20.0, 80.0, 10.0),
        );
        let ctx = crate::theme::ui_context();
        ctx.set_visuals(crate::theme::visuals());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| spot_inks(&mut app, ui, Color::BLACK, true));
        out.textures_delta.clear();
        let rail = Tokens::slider_rail();
        assert_ne!(rail, Tokens::field());
        assert_ne!(rail, crate::theme::visuals().panel_fill);
        let widest = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == rail => Some(r.rect.width()),
                _ => None,
            })
            .fold(0.0f32, f32::max);
        assert!(widest >= 100.0, "no visible tint rail ({widest})");
    }

    /// The ring stays at the point picked while the colour is the one it
    /// gave (#761); another colour shows where it sits.
    #[test]
    fn the_ring_stays_where_a_dark_cmyk_colour_was_picked() {
        let picked = crate::ui::color_picker::from_viewer(0.0, 0.05, 0.02, "CMYK");
        assert_eq!(
            shown_point(Some((0.05, 0.02, picked)), picked),
            (0.05, 0.02)
        );
        let other = Color::cmyk_pct(0.0, 100.0, 100.0, 0.0);
        let (s, b) = shown_point(Some((0.05, 0.02, picked)), other);
        assert!(b > 0.5 && s > 0.5, "{s} {b}");
    }

    /// In CMYK the ring reaches every corner of the square, and the
    /// square's corners show the ink extremes, not screen colours the
    /// press cannot print (#907).
    #[test]
    fn a_cmyk_colour_reaches_the_corners_of_the_viewer() {
        for (c, at) in [
            (Color::cmyk_pct(0.0, 0.0, 0.0, 0.0), (0.0, 1.0)),
            (Color::cmyk_pct(0.0, 100.0, 100.0, 0.0), (1.0, 1.0)),
            (Color::cmyk_pct(0.0, 0.0, 0.0, 100.0), (0.0, 0.0)),
            (Color::cmyk_pct(0.0, 100.0, 100.0, 100.0), (1.0, 0.0)),
        ] {
            let (s, b) = shown_point(None, c);
            assert!(
                (s - at.0).abs() < 1e-4 && (b - at.1).abs() < 1e-4,
                "{c:?}: {s} {b}"
            );
        }
        let n = 4;
        let colors = square_colors(0.0, "CMYK", n);
        let corner = |i: usize, j: usize| colors[j * (n + 1) + i];
        let look = |c: Color| to32(c.to_rgb_f32());
        assert_eq!(corner(0, 0), look(Color::cmyk_pct(0.0, 0.0, 0.0, 0.0)));
        assert_eq!(corner(n, 0), look(Color::cmyk_pct(0.0, 100.0, 100.0, 0.0)));
        assert_eq!(corner(0, n), look(Color::cmyk_pct(0.0, 0.0, 0.0, 100.0)));
        assert_eq!(
            corner(n, n),
            look(Color::cmyk_pct(0.0, 100.0, 100.0, 100.0))
        );
        // RGB keeps the screen's own square, black at the bottom.
        let rgb = square_colors(0.0, "RGB", n);
        assert_eq!(rgb[n * (n + 1)], Color32::BLACK);
        assert_eq!(rgb[n], Color32::from_rgb(255, 0, 0));
    }

    /// #6064: the viewer paints an RGB or CMYK point as its colour shows
    /// on screen, so through the colour profile, as the swatches do.
    #[test]
    fn the_viewer_paints_rgb_through_the_screen_conversion() {
        // Stands for a profile: red and green change places.
        let screen = |c: Color| {
            let [r, g, b] = c.to_rgb_f32();
            [g, r, b]
        };
        let red = Color32::from_rgb(255, 0, 0);
        let green = Color32::from_rgb(0, 255, 0);
        assert_eq!(viewer_look_through(0.0, 1.0, 1.0, "RGB", true, screen), green);
        // With the option off, RGB keeps the plain square.
        assert_eq!(viewer_look_through(0.0, 1.0, 1.0, "RGB", false, screen), red);
        // HSB and the other models keep the plain square of the hue.
        assert_eq!(viewer_look_through(0.0, 1.0, 1.0, "HSB", true, screen), red);
        assert_eq!(viewer_look_through(0.0, 1.0, 1.0, "Gray", true, screen), red);
    }

    /// The docker's viewer makes a colour of the chosen model, and in
    /// CMYK its bottom right corner is the hue's inks over full black.
    #[test]
    fn the_docker_viewer_picks_in_the_model() {
        let c = crate::ui::color_picker::from_viewer(240.0, 1.0, 0.0, "CMYK");
        assert_eq!(c, Color::cmyk_pct(100.0, 100.0, 0.0, 100.0));
        let r = crate::ui::color_picker::from_viewer(0.0, 1.0, 0.0, "RGB");
        assert_eq!(
            r,
            Color::Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0
            }
        );
    }

    /// #6498: a spot ink given a new colour keeps its name and number,
    /// and every object using it shows the new colour at its own tint,
    /// the document palette's swatch too, in one undo step. Another ink
    /// and other colours stay; an unknown ink changes nothing.
    #[test]
    fn a_spot_ink_takes_a_new_colour_everywhere() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape")
        };
        let (a, b, c) = (rect(&mut app, 0.0), rect(&mut app, 20.0), rect(&mut app, 40.0));
        let spot = add_ink(&mut app, "Brand".into(), Color::cmyk_pct(0.0, 100.0, 0.0, 0.0));
        let gold = add_ink(&mut app, "Gold".into(), Color::cmyk_pct(0.0, 20.0, 80.0, 10.0));
        let ink = app.doc().ink(spot).expect("ink").clone();
        app.select(vec![a]);
        app.apply_fill(Fill::Solid(ink.color(1.0)));
        app.select(vec![b]);
        app.apply_fill(Fill::Solid(ink.color(0.4)));
        app.apply_outline_color(Some(ink.color(1.0)));
        app.select(vec![c]);
        let gold_c = app.doc().ink(gold).expect("gold").color(1.0);
        app.apply_fill(Fill::Solid(gold_c));
        app.run(Command::SetDocumentPalette {
            colors: vec![ink.color(1.0), Color::BLACK],
        });
        let before = app.engine.history_labels().0.len();
        let blue = Color::cmyk_pct(100.0, 60.0, 0.0, 0.0);
        assert!(set_ink_color(&mut app, spot, blue));
        assert_eq!(app.engine.history_labels().0.len(), before + 1);
        let now = app.doc().ink(spot).expect("ink").clone();
        assert_eq!(now.name, "Brand");
        assert_eq!(now.cmyk, [100.0 / 100.0, 60.0 / 100.0, 0.0, 0.0]);
        let fill = |app: &App, id| match &app.doc().find_shape(id).expect("shape").fill {
            Fill::Solid(c) => *c,
            f => panic!("{f:?}"),
        };
        assert_eq!(fill(&app, a), now.color(1.0));
        assert_eq!(fill(&app, b), now.color(0.4), "its own tint");
        let outline = app.doc().find_shape(b).and_then(|s| s.stroke.clone()).expect("outline");
        assert_eq!(outline.color, now.color(1.0));
        assert_eq!(fill(&app, c), gold_c, "another ink stays");
        assert_eq!(app.doc().palette, vec![now.color(1.0), Color::BLACK]);
        // The same colour again, or no such ink: nothing.
        assert!(!set_ink_color(&mut app, spot, blue));
        assert!(!set_ink_color(&mut app, 9999, blue));
        app.undo();
        assert_eq!(app.doc().ink(spot).expect("ink").cmyk, ink.cmyk);
        assert_eq!(fill(&app, b), ink.color(0.4));
    }

    /// #2187: a spot ink of the drawing is renamed in place, as one undo
    /// step; its swatch and its PDF separation take the new name. An
    /// empty name or one another ink has changes nothing.
    #[test]
    fn a_spot_ink_is_renamed() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let spot = add_ink(
            &mut app,
            "Spot 1".into(),
            Color::cmyk_pct(0.0, 100.0, 0.0, 0.0),
        );
        let other = add_ink(
            &mut app,
            "Gold".into(),
            Color::cmyk_pct(0.0, 20.0, 80.0, 10.0),
        );
        app.select(vec![id]);
        let c = app.doc().ink(spot).expect("ink").color(1.0);
        app.apply_outline_color(Some(c));
        let before = app.engine.history_labels().0.len();
        assert!(rename_ink(&mut app, spot, "  CutContour "));
        assert_eq!(app.engine.history_labels().0.len(), before + 1);
        assert_eq!(
            app.doc().ink(spot).map(|i| i.name.as_str()),
            Some("CutContour")
        );
        assert_eq!(app.doc().ink(other).map(|i| i.name.as_str()), Some("Gold"));
        assert_eq!(crate::ui::palette::name_of(&app, c), "CutContour");
        let pdf = tracedraw_io::pdf::document_to_pdf(app.doc());
        assert!(String::from_utf8_lossy(&pdf).contains("/Separation /CutContour"));
        // Refused: empty, taken, unchanged, no such ink.
        assert!(!rename_ink(&mut app, spot, " "));
        assert!(!rename_ink(&mut app, spot, "Gold"));
        assert!(!rename_ink(&mut app, spot, "CutContour"));
        assert!(!rename_ink(&mut app, 9999, "Other"));
        assert_eq!(app.engine.history_labels().0.len(), before + 1);
        app.undo();
        assert_eq!(app.doc().ink(spot).map(|i| i.name.as_str()), Some("Spot 1"));
        // The docker draws the names as fields.
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            spot_inks(&mut app, ui, Color::BLACK, true)
        });
        out.textures_delta.clear();
    }

    #[test]
    fn spot_inks_are_added_applied_and_removed() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let ink = add_ink(
            &mut app,
            "Gold".into(),
            Color::cmyk_pct(0.0, 20.0, 80.0, 10.0),
        );
        assert_eq!(app.doc().inks.len(), 1);
        app.select(vec![id]);
        let gold = app.doc().ink(ink).expect("ink").color(0.5);
        app.apply_fill(Fill::Solid(gold));
        let Fill::Solid(Color::Spot { ink: i, tint, .. }) =
            app.doc().find_shape(id).expect("shape").fill
        else {
            panic!("not a spot fill");
        };
        assert_eq!((i, tint), (ink, 0.5));
        // The docker draws with inks listed.
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            spot_inks(&mut app, ui, Color::BLACK, true)
        });
        out.textures_delta.clear();
        app.run(Command::SetInks { inks: Vec::new() });
        assert!(app.doc().inks.is_empty());
    }

    /// The shapes a frame of `ctx` paints when `add` runs in an area at
    /// a fixed place: the second frame, as an area's first frame only
    /// sizes it and paints placeholders.
    fn painted(ctx: &egui::Context, add: impl Fn(&mut Ui)) -> Vec<egui::epaint::Shape> {
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            ..Default::default()
        };
        // No fading in: the shapes come out at their full colour.
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        let run = || {
            ctx.run_ui(input(), |root| {
                egui::Area::new(egui::Id::new("probe"))
                    .fixed_pos(egui::pos2(20.0, 20.0))
                    .fade_in(false)
                    .show(root.ctx(), |ui| add(ui));
            })
        };
        let mut first = run();
        first.textures_delta.clear();
        let mut out = run();
        // The font texture's update is not applied anywhere here, and a
        // widget's placeholder shape says nothing about its look.
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .map(|c| c.shape)
            .filter(|s| !matches!(s, egui::epaint::Shape::Noop))
            .collect()
    }

    /// #1485: the eyedropper button paints the Color Eyedropper tool's
    /// own icon (the toolbox's), not the outline pen's picture it showed,
    /// and Fill and Outline are framed buttons, not bare words.
    #[test]
    fn the_eyedropper_button_shows_its_tool_and_fill_and_outline_are_buttons() {
        use crate::theme::Tokens;
        use crate::tools::Tool;
        let ctx = crate::theme::ui_context();
        let app = App::headless();
        let button = painted(&ctx, |ui| {
            eyedropper_button(&app, ui);
        });
        let icon = painted(&ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(
                egui::Vec2::splat(Tokens::prop_button()),
                egui::Sense::hover(),
            );
            crate::ui::icons::draw(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(Tokens::prop_icon())),
                Tool::ColorEyedropper,
                crate::ui::icons::tool_color(Tool::ColorEyedropper, Tokens::icon()),
            );
        });
        assert!(!icon.is_empty());
        assert_eq!(button, icon, "the tool's icon, nothing else");
        let pen = painted(&ctx, |ui| {
            crate::ui::propbar::pic_button(ui, crate::ui::propbar::Pic::Pen, "tip", true, false);
        });
        assert_ne!(button, pen);
        // Fill and Outline: a frame behind the word.
        for word in ["Fill", "Outline"] {
            let shapes = painted(&ctx, |ui| {
                small_action(ui, true, word);
            });
            assert!(
                shapes
                    .iter()
                    .any(|s| matches!(s, egui::epaint::Shape::Rect(_))),
                "{word}: {shapes:?}"
            );
            assert!(shapes
                .iter()
                .any(|s| matches!(s, egui::epaint::Shape::Text(_))));
        }
    }

    #[test]
    fn the_new_color_follows_the_selection() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let red = Color::rgb8(255, 0, 0);
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(red),
        });
        app.select(vec![id]);
        // RGB, so the red does not go through the CMYK gamut.
        app.color_model = 0;
        follow_selection(&mut app);
        assert_eq!(app.mixer_color.to_hex(), "#ff0000");
        // In the sliders' model, and the viewer took its hue.
        assert_eq!(app.mixer_color.model_name(), MODELS[app.color_model]);
        assert!(app.color_docker.hue.abs() < 1.0);
        // Changing it by hand is kept until the selection changes.
        app.mixer_color = Color::rgb8(0, 0, 255);
        follow_selection(&mut app);
        assert_eq!(app.mixer_color.to_hex(), "#0000ff");
    }

    /// A fill converted to another model under the same selection
    /// (Convert Colors to RGB) is taken again, and the sliders go to its
    /// model (#1254); a fill changed within its model is not.
    #[test]
    fn the_new_color_follows_a_converted_fill_into_its_model() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::cmyk_pct(0.0, 100.0, 100.0, 0.0)),
        });
        app.select(vec![id]);
        follow_selection(&mut app);
        assert_eq!(MODELS[app.color_model], "CMYK");
        assert_eq!(app.mixer_color.model_name(), "CMYK");
        assert!(
            app.convert_colors(&crate::ui::convert_colors::ConvertColorsState {
                to: tracedraw_core::color_convert::ColorTarget::Rgb,
                whole: false,
                spots: false,
            })
        );
        follow_selection(&mut app);
        assert_eq!(MODELS[app.color_model], "RGB");
        assert_eq!(app.mixer_color.model_name(), "RGB");
        // Another RGB colour given to it: the new colour stays.
        let mixed = app.mixer_color;
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        follow_selection(&mut app);
        assert_eq!(app.mixer_color, mixed);
    }

    #[test]
    fn hue_sliders_count_degrees() {
        let mut c = Color::Hsb {
            h: 120.0,
            s: 1.0,
            b: 1.0,
        };
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            sliders(ui, &mut c);
        });
        out.textures_delta.clear();
        // Drawing does not change it: 120 degrees stays 120.
        assert!(matches!(c, Color::Hsb { h, .. } if (h - 120.0).abs() < 1e-4));
    }

    /// A slider's rail is the gradient of its component: the cyan rail
    /// of a CMYK colour goes from no cyan to full cyan with the other inks
    /// as they are, the red rail of an RGB colour from no red to full red.
    #[test]
    fn slider_rails_run_through_their_component() {
        let c = Color::cmyk_pct(40.0, 10.0, 0.0, 0.0);
        assert_eq!(
            with_channel(c, 0, 0.0),
            Color::cmyk_pct(0.0, 10.0, 0.0, 0.0)
        );
        assert_eq!(
            with_channel(c, 0, 1.0),
            Color::cmyk_pct(100.0, 10.0, 0.0, 0.0)
        );
        assert_eq!(
            with_channel(c, 3, 0.5),
            Color::cmyk_pct(40.0, 10.0, 0.0, 50.0)
        );
        let rgb = Color::rgb8(10, 200, 30);
        assert_eq!(with_channel(rgb, 0, 1.0), Color::rgb8(255, 200, 30));
        assert_eq!(with_channel(rgb, 2, 0.0), Color::rgb8(10, 200, 0));
        // A hue rail runs through the spectrum.
        let h = Color::Hsb {
            h: 10.0,
            s: 1.0,
            b: 1.0,
        };
        assert!(
            matches!(with_channel(h, 0, 240.0), Color::Hsb { h, .. } if (h - 240.0).abs() < 1e-6)
        );
        // Drawn: the rail of a slider is a gradient mesh as wide as the
        // slider, not a plain groove.
        let ctx = crate::theme::ui_context();
        let mut m = rgb;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            sliders(ui, &mut m);
        });
        out.textures_delta.clear();
        fn meshes(s: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match s {
                egui::Shape::Mesh(m) => out.push(m.calc_bounds()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| meshes(s, out)),
                _ => {}
            }
        }
        let mut rails = Vec::new();
        out.shapes.iter().for_each(|c| meshes(&c.shape, &mut rails));
        let wide: Vec<_> = rails.iter().filter(|r| r.width() >= 60.0).collect();
        assert_eq!(wide.len(), 3, "{rails:?}");
    }

    /// A palette colour clicked: a spot colour at the tint of its ink, a
    /// process colour as it is whatever the tint (the tint set for an
    /// ink does not lighten plain swatches).
    #[test]
    fn a_palette_colour_is_taken_at_the_tint() {
        let c = Color::cmyk_pct(100.0, 0.0, 50.0, 20.0);
        assert_eq!(at_tint(c, 1.0), c);
        assert_eq!(at_tint(c, 0.5), c);
        let rgb = Color::rgb8(0, 0, 255);
        assert_eq!(at_tint(rgb, 0.3), rgb);
        let spot = Color::Spot {
            ink: 7,
            tint: 1.0,
            c: 0.0,
            m: 0.2,
            y: 0.8,
            k: 0.1,
        };
        assert!(
            matches!(at_tint(spot, 0.3), Color::Spot { ink: 7, tint, .. } if (tint - 0.3).abs() < 1e-6)
        );
    }

    /// #4107: a palette swatch clicked in the panel colours the selection
    /// at once (left the fill, right the outline); a colour picked in the
    /// viewer does too with Apply while choosing on, and only then.
    #[test]
    fn colours_picked_in_the_panel_reach_the_selection() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let fill_of = |app: &App| app.doc().find_shape(id).map(|s| s.fill.clone());
        let red = Color::rgb8(255, 0, 0);
        take_pick(&mut app, red, Some(false));
        assert_eq!(fill_of(&app), Some(Fill::Solid(red)));
        let blue = Color::rgb8(0, 0, 255);
        take_pick(&mut app, blue, Some(true));
        assert_eq!(
            app.doc().find_shape(id).and_then(|s| s.stroke.as_ref().map(|k| k.color)),
            Some(blue)
        );
        // The viewer: nothing with Apply while choosing turned off.
        let green = Color::rgb8(0, 255, 0);
        app.color_docker.live = false;
        take_pick(&mut app, green, None);
        assert_eq!(fill_of(&app), Some(Fill::Solid(red)));
        // Off as it starts; turned on (#5182), the colour goes to the fill.
        assert!(!ColorDockerState::default().live);
        app.color_docker.live = true;
        let undo_len = |app: &App| app.engine.history_labels().0.len();
        let undo_before = undo_len(&app);
        let got = take_pick(&mut app, green, None);
        let more = take_pick(&mut app, Color::rgb8(0, 200, 0), None);
        assert_ne!(got, more);
        assert_eq!(fill_of(&app), Some(Fill::Solid(more)));
        // A drag is one step.
        assert_eq!(undo_len(&app), undo_before + 1);
    }

    /// The gear's Reset panel: views, model, tint, lock and hue back to
    /// their defaults, the new colour converted to CMYK.
    #[test]
    fn reset_panel_puts_the_defaults_back() {
        let mut app = App::headless();
        app.color_docker.shown = [false, false, true];
        app.color_docker.tint = 30.0;
        app.color_docker.lock = true;
        app.color_model = 0;
        app.mixer_color = Color::rgb8(255, 0, 0);
        reset(&mut app);
        let d = ColorDockerState::default();
        assert_eq!(app.color_docker.shown, d.shown);
        assert_eq!(app.color_docker.tint, d.tint);
        assert!(!app.color_docker.lock);
        assert_eq!(MODELS[app.color_model], "CMYK");
        assert_eq!(app.mixer_color.model_name(), "CMYK");
    }

    #[test]
    fn the_docker_draws_every_view_and_model() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.color_docker.shown = [true, true, true];
        for (model, name) in MODELS.iter().enumerate() {
            app.color_model = model;
            app.mixer_color = app.mixer_color.convert_to(name);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| color(&mut app, ui));
            out.textures_delta.clear();
        }
    }

    /// The texts of one frame of the whole panel.
    fn panel_texts(app: &mut App) -> Vec<String> {
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 1400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| color(app, ui));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    /// #2606: HEX in the Model list keeps the new colour in RGB and shows
    /// it by its code, without the sliders; the choice is kept with the
    /// panel's other choices.
    #[test]
    fn hex_shows_the_code_without_sliders() {
        let mut app = App::headless();
        app.color_docker.shown = [false, true, false];
        app.color_model = MODELS.iter().position(|m| *m == "RGB").unwrap();
        app.mixer_color = Color::rgb8(0x36, 0x4c, 0x9f);
        let texts = panel_texts(&mut app);
        assert!(texts.iter().any(|t| t == "R"), "RGB sliders: {texts:?}");
        app.color_docker.hex = true;
        assert!(hex_view(&app));
        let texts = panel_texts(&mut app);
        assert!(texts.iter().any(|t| t == "HEX"), "{texts:?}");
        assert!(!texts.iter().any(|t| t == "R"), "no sliders: {texts:?}");
        assert!(
            texts.iter().any(|t| t.eq_ignore_ascii_case("#364c9f")),
            "{texts:?}"
        );
        // Kept with the panel's choices, and given back as HEX.
        let prefs = app.panel_prefs();
        assert_eq!(prefs.color_model, "HEX");
        let mut other = App::headless();
        other.apply_panel_prefs(&prefs);
        assert!(hex_view(&other));
        assert_eq!(MODELS[other.color_model], "RGB");
        assert_eq!(other.mixer_color.model_name(), "RGB");
        // Another model ends it.
        let mut cmyk = prefs.clone();
        cmyk.color_model = "CMYK".into();
        other.apply_panel_prefs(&cmyk);
        assert!(!hex_view(&other));
        // Reset panel too.
        reset(&mut app);
        assert!(!hex_view(&app));
    }

    /// One Tint control in the panel: under the palette's swatches while
    /// the palette view shows, else under the spot inks; never both.
    #[test]
    fn the_panel_shows_one_tint_control() {
        let mut app = App::headless();
        add_ink(
            &mut app,
            "Gold".into(),
            Color::cmyk_pct(0.0, 20.0, 80.0, 10.0),
        );
        let tint = tr("docker.tint");
        for shown in [[true, true, true], [true, true, false]] {
            app.color_docker.shown = shown;
            let n = panel_texts(&mut app).iter().filter(|t| **t == tint).count();
            assert_eq!(n, 1, "{shown:?}");
        }
    }

    /// With nothing selected the outline swatch shows the outline new
    /// objects get, and none once the defaults have no outline.
    #[test]
    fn the_outline_swatch_shows_the_default_outline() {
        let mut app = App::headless();
        app.select(Vec::new());
        app.current_colors.1 = Color::rgb8(1, 2, 3);
        let default = app.default_stroke().map(|s| s.color);
        assert!(default.is_some());
        assert_eq!(selected_outline(&app), default);
        let mut defaults = app.doc().defaults.clone();
        defaults.graphic.stroke = None;
        app.run(Command::SetObjectDefaults { defaults });
        assert_eq!(selected_outline(&app), None);
    }

    /// #5664: the wheel viewer's triangle gives back the saturation and
    /// brightness of a point drawn there, its corners the pure hue, white
    /// and black, and a point outside goes to the nearest edge.
    #[test]
    fn the_wheel_triangle_reads_back_what_it_shows() {
        let tri = wheel_corners(Pos2::new(100.0, 100.0), 80.0, 30.0);
        for (s, b) in [(1.0, 1.0), (0.0, 1.0), (0.3, 0.6), (0.8, 0.25), (0.5, 0.0)] {
            let (rs, rb) = triangle_sb(tri, triangle_point(tri, s, b));
            assert!((rb - b).abs() < 1e-4, "{s} {b}: {rs} {rb}");
            if b > 0.0 {
                assert!((rs - s).abs() < 1e-4, "{s} {b}: {rs} {rb}");
            }
        }
        // Hue 0 points up.
        let up = wheel_corners(Pos2::new(0.0, 0.0), 10.0, 0.0)[0];
        assert!(up.x.abs() < 1e-4 && (up.y + 10.0).abs() < 1e-4);
        let (s, b) = triangle_sb(tri, Pos2::new(1000.0, -1000.0));
        assert!((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&b));
    }

    /// #5664: the wheel and the harmonies are off at first, kept between
    /// sessions with their rule, and the panel's reset turns them off.
    #[test]
    fn the_wheel_and_harmonies_are_kept_and_reset() {
        let mut app = App::headless();
        assert!(!app.color_docker.wheel && !app.color_docker.harmonies);
        app.color_docker.wheel = true;
        app.color_docker.harmonies = true;
        app.color_docker.harmony_rule = crate::palette_gen::Rule::Triadic;
        let prefs = app.panel_prefs();
        let mut other = App::headless();
        other.apply_panel_prefs(&prefs);
        assert!(other.color_docker.wheel && other.color_docker.harmonies);
        assert_eq!(other.color_docker.harmony_rule, crate::palette_gen::Rule::Triadic);
        reset(&mut other);
        assert!(!other.color_docker.wheel && !other.color_docker.harmonies);
        // The docker draws with both on.
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(Default::default(), |ui| color(&mut app, ui));
        out.textures_delta.clear();
    }

}
