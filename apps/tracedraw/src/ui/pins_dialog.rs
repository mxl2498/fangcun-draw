//! Effects > Bend with Pins: the selection drawn in a preview, pins
//! stuck in it with a click and dragged, the bent outline shown as it
//! goes and the bent objects on the drawing once a pin is let go; OK
//! makes the selected objects curves and bends them, in one step to undo.
//! The preview zooms with the wheel and pans with the middle button
//! (#5152), and shows the objects themselves, pictures too (#5184).

use crate::app::App;
use crate::i18n::tr;
use crate::pins::{self, Pin};
use crate::ui::dialogs::{ok_cancel, window, Dialog};
use crate::ui::tips::RichTip;
use egui::{Color32, Context, Ui};
use tracedraw_core::geometry::{Affine, Point, Rect};
use tracedraw_core::{BezPath, Command};

/// The dialog's state: the pins, how far each reaches, the selection's
/// outlines on the page and the part of the page the preview shows.
#[derive(Debug, Clone, PartialEq)]
pub struct PinsState {
    pub pins: Vec<Pin>,
    pub reach: f64,
    pub outlines: Vec<BezPath>,
    pub view: Rect,
    pub drag: Option<usize>,
    /// How the parts between the pins give (#4804).
    pub how: pins::Stiffness,
    /// The mesh over the selection is drawn bent with it (#4804).
    pub mesh: bool,
    /// The part of the page the preview showed when it opened (Fit).
    pub home: Rect,
    /// The bend the drawing shows now (pins, reach, mode), while Preview
    /// is on (#5184).
    pub shown: Option<(Vec<Pin>, u64, pins::Stiffness)>,
    /// Each pin's turn, radians, by index (#5724): the part at the pin
    /// turns about it. Alt+drag on a pin turns it.
    pub turns: Vec<f64>,
    /// The pin picked last, whose turn the Turn field shows (#5724).
    pub picked: Option<usize>,
    /// Alt+drag: the pin turned, its turn and the pointer's angle when
    /// the drag began.
    pub turning: Option<(usize, f64, f64)>,
    /// The mesh: cells across its longer side, and how far it reaches
    /// past the objects (mm, #5724).
    pub mesh_cells: usize,
    pub mesh_expand: f64,
    /// The mesh follows the objects' shape (their outlines grown by
    /// `mesh_expand`), not their bounding box (#5724).
    pub mesh_fit: bool,
}

impl PinsState {
    /// How far from a turned pin its turn is held (page units): a small
    /// part of the objects' size.
    fn turn_radius(&self) -> f64 {
        let b = self.home;
        0.03 * b.width().hypot(b.height()).max(1e-6)
    }

    /// The pins that bend: those stuck, with their turns (#5724).
    pub fn bend_pins(&self) -> Vec<Pin> {
        pins::with_turns(&self.pins, &self.turns, self.turn_radius())
    }

    /// Take out pin `i` with its turn.
    fn remove_pin(&mut self, i: usize) {
        if i < self.pins.len() {
            self.pins.remove(i);
        }
        if i < self.turns.len() {
            self.turns.remove(i);
        }
        self.picked = None;
        self.drag = None;
        self.turning = None;
    }
}

impl Default for PinsState {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            reach: 2.0,
            outlines: Vec::new(),
            view: Rect::new(0.0, 0.0, 100.0, 100.0),
            drag: None,
            how: pins::Stiffness::Rigid,
            mesh: true,
            home: Rect::new(0.0, 0.0, 100.0, 100.0),
            shown: None,
            turns: Vec::new(),
            picked: None,
            turning: None,
            mesh_cells: MESH_CELLS,
            mesh_expand: 0.0,
            mesh_fit: true,
        }
    }
}

impl App {
    /// Open the dialog on the selection.
    pub fn open_pins_dialog(&mut self) {
        let mut outlines = Vec::new();
        for s in self.selected_shapes() {
            pins::page_outlines(&s, Affine::IDENTITY, &mut outlines);
        }
        let b = outlines
            .iter()
            .map(tracedraw_core::geometry::Shape::bounding_box)
            .reduce(|a, b| a.union(b));
        let Some(b) = b.filter(|b| b.is_finite()) else {
            return;
        };
        // Room around the objects to drag pins out into.
        let pad = 0.25 * b.width().max(b.height()).max(1.0);
        self.end_pins_preview();
        self.dialog = Dialog::Pins(PinsState {
            outlines,
            view: b.inflate(pad, pad),
            home: b.inflate(pad, pad),
            ..Default::default()
        });
    }

    /// Show `st`'s bend on the drawing (#5184): taken back and made anew
    /// only when the pins, the reach or the mode changed. Off with
    /// Preview cleared or without pins.
    pub fn preview_pins(&mut self, st: &mut PinsState) {
        let want = (self.dialog_preview && !st.pins.is_empty())
            .then(|| (st.bend_pins(), st.reach.to_bits(), st.how));
        if want == st.shown && self.pins_preview == want.is_some() {
            return;
        }
        self.end_pins_preview();
        if want.is_some() {
            self.engine.begin_preview();
            self.pins_preview = true;
            if !self.bend_selection(st) {
                self.end_pins_preview();
            }
        }
        st.shown = want;
    }

    /// Take back the bend Bend with Pins shows on the drawing.
    pub fn end_pins_preview(&mut self) {
        if std::mem::take(&mut self.pins_preview) {
            self.engine.withdraw_preview();
            self.raster.borrow_mut().invalidate();
        }
    }

    /// Bend the selected objects by `st`'s pins: each made curves (its
    /// envelope and other warps made part of it), then bent, in one step
    /// to undo. False when nothing bent.
    pub fn apply_pins(&mut self, st: &PinsState) -> bool {
        // What the drawing shows goes first: the bend starts from the
        // objects as they were.
        self.end_pins_preview();
        self.bend_selection(st)
    }

    fn bend_selection(&mut self, st: &PinsState) -> bool {
        if st.pins.is_empty() {
            return false;
        }
        let symbols = self.doc().symbols.clone();
        let bend = st.bend_pins();
        let mut cmds = Vec::new();
        for s in self.selected_shapes() {
            let engine = &mut self.engine;
            let mut next_id = || engine.new_shape_id();
            let mut c = s
                .converted_to_curves(&symbols, &mut next_id)
                .unwrap_or_else(|| s.clone());
            if !pins::bend_shape_as(&mut c, Affine::IDENTITY, &bend, st.reach, st.how) {
                continue;
            }
            cmds.push(Command::SetShapeKind {
                shape: s.id,
                kind: c.kind,
            });
            // A bent picture lies on the page now (#4804).
            if c.transform != s.transform && s.transform.determinant().abs() > 1e-12 {
                cmds.push(Command::TransformShapes {
                    shapes: vec![s.id],
                    transform: c.transform * s.transform.inverse(),
                });
            }
            if c.effects != s.effects || c.parked_effects != s.parked_effects {
                cmds.push(Command::SetEffectStack {
                    shape: s.id,
                    effects: c.effects,
                    parked: c.parked_effects,
                });
            }
        }
        if cmds.is_empty() {
            return false;
        }
        if let Err(e) = self.engine.run_batch("Bend with Pins", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.raster.borrow_mut().invalidate();
        true
    }
}

/// The cells on each side of the mesh drawn over the selection, at first
/// and at most.
const MESH_CELLS: usize = 12;
const MESH_MAX: usize = 60;

/// A pin's dot, and how far from it a press still catches it (interface
/// points): larger than the dot, so a pin is easy to take (#5724).
const PIN_R: f32 = 6.0;
const PIN_HIT: f32 = 14.0;

/// The parts of the mesh `lines` over `b` that lie on the objects
/// (`outlines`, closed ones by their inside, any by their line) or within
/// `grow` of them (#5724): the mesh takes the objects' shape.
fn fit_mesh(lines: &[BezPath], outlines: &[BezPath], grow: f64, b: Rect) -> Vec<BezPath> {
    use tracedraw_core::geometry::Shape as _;
    let tol = 0.002 * b.width().max(b.height()).max(1e-6);
    // The outlines as points, to measure how near a mesh point is.
    let mut pts: Vec<Point> = Vec::new();
    for o in outlines {
        kurbo::flatten(o, tol, |el| match el {
            kurbo::PathEl::MoveTo(q) | kurbo::PathEl::LineTo(q) => pts.push(q),
            _ => {}
        });
    }
    let reach = grow.max(tol * 4.0);
    let on = |q: Point| {
        outlines.iter().any(|o| o.winding(q) != 0)
            || pts.iter().any(|s| (*s - q).hypot2() <= reach * reach)
    };
    let step = (b.width().max(b.height()) / 200.0).max(1e-6);
    let mut out = Vec::new();
    for line in lines {
        let els = line.elements();
        let (Some(kurbo::PathEl::MoveTo(a)), Some(kurbo::PathEl::LineTo(z))) =
            (els.first().copied(), els.get(1).copied())
        else {
            continue;
        };
        let n = ((z - a).hypot() / step).ceil().max(1.0) as usize;
        let mut run: Option<Point> = None;
        let mut last = a;
        for k in 0..=n {
            let q = a.lerp(z, k as f64 / n as f64);
            if on(q) {
                if run.is_none() {
                    run = Some(q);
                }
                last = q;
            } else if let Some(s) = run.take() {
                if (last - s).hypot() > 1e-9 {
                    let mut p = BezPath::new();
                    p.move_to(s);
                    p.line_to(last);
                    out.push(p);
                }
            }
        }
        if let Some(s) = run {
            if (last - s).hypot() > 1e-9 {
                let mut p = BezPath::new();
                p.move_to(s);
                p.line_to(last);
                out.push(p);
            }
        }
    }
    out
}

/// The lines of a grid of `n` × `n` cells over `b`.
fn mesh_lines(b: Rect, n: usize) -> Vec<BezPath> {
    let mut out = Vec::with_capacity(2 * (n + 1));
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let x = b.x0 + f * b.width();
        let y = b.y0 + f * b.height();
        let mut v = BezPath::new();
        v.move_to((x, b.y0));
        v.line_to((x, b.y1));
        out.push(v);
        let mut h = BezPath::new();
        h.move_to((b.x0, y));
        h.line_to((b.x1, y));
        out.push(h);
    }
    out
}

/// The picture of the drawing the preview shows behind the outlines: the
/// part of the page `view` at `size` pixels, made at drawing revision
/// `rev` (#5184).
#[derive(Clone)]
struct PinsPicture {
    rev: u64,
    view: Rect,
    size: [usize; 2],
    texture: egui::TextureHandle,
}

/// How long the view must rest before the picture is made again for it
/// (seconds): while zooming or panning the last one is stretched.
const PICTURE_REST: f64 = 0.2;

/// The view `v` zoomed by `factor` about `at` (page space): `at` stays
/// under the pointer.
fn zoom_view(v: Rect, at: Point, factor: f64) -> Rect {
    let f = factor.clamp(0.05, 20.0);
    let w = (v.width() / f).clamp(1e-3, 1e7);
    let h = (v.height() / f).clamp(1e-3, 1e7);
    let tx = if v.width() > 0.0 { (at.x - v.x0) / v.width() } else { 0.5 };
    let ty = if v.height() > 0.0 { (at.y - v.y0) / v.height() } else { 0.5 };
    let x0 = at.x - tx * w;
    let y0 = at.y - ty * h;
    Rect::new(x0, y0, x0 + w, y0 + h)
}

/// The pin under the screen point `s`, if any: the nearest within reach
/// of a finger, so a pin is caught even when the press lands on its edge
/// (#5152).
fn pin_at(s: egui::Pos2, pins: &[Pin], to: impl Fn(Point) -> egui::Pos2) -> Option<usize> {
    pins.iter()
        .enumerate()
        .map(|(i, pin)| (i, to(pin.to).distance(s)))
        .filter(|(_, d)| *d <= PIN_HIT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The preview: the objects themselves (from the drawing, bent once the
/// pins rest), their outlines as they were (light) and bent (dark), the
/// pins as dots with a line from where each was stuck. A click on an
/// empty spot sticks a pin, a drag moves one (or sticks one and moves
/// it), a right click takes it out; the wheel zooms and the middle
/// button pans.
fn preview(app: &App, ui: &mut Ui, st: &mut PinsState, height: f32) {
    let w = ui.available_width().max(240.0);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(w, height.max(200.0)), egui::Sense::click_and_drag());
    // The wheel and the middle button work the view.
    if resp.hovered() {
        let (scroll, pinch, at) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y + i.smooth_scroll_delta.x,
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        let factor = f64::from(pinch) * (f64::from(scroll) * 0.002).exp();
        if (factor - 1.0).abs() > 1e-4 {
            if let Some(at) = at {
                let p = screen_to_page(rect, st.view, at);
                st.view = zoom_view(st.view, p, factor);
                moved_now(ui);
            }
            ui.input_mut(|i| {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            });
        }
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        let scale = view_scale(rect, st.view);
        let d = resp.drag_delta();
        let (dx, dy) = (-f64::from(d.x) / scale, f64::from(d.y) / scale);
        st.view = Rect::new(st.view.x0 + dx, st.view.y0 + dy, st.view.x1 + dx, st.view.y1 + dy);
        moved_now(ui);
    }
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, Color32::WHITE);
    let v = st.view;
    let to = |q: Point| page_to_screen(rect, v, q);
    let from = |s: egui::Pos2| screen_to_page(rect, v, s);
    let scale = view_scale(rect, v);
    // The objects as the drawing has them (#5184).
    picture(app, ui, &p, rect, v, st.drag.is_some());
    let draw = |path: &BezPath, color: Color32, width: f32| {
        let mut pts: Vec<egui::Pos2> = Vec::new();
        let flush = |pts: &mut Vec<egui::Pos2>| {
            if pts.len() > 1 {
                p.add(egui::Shape::line(
                    std::mem::take(pts),
                    egui::Stroke::new(width, color),
                ));
            }
            pts.clear();
        };
        let mut start = None;
        kurbo::flatten(path, 0.2 / scale.max(1e-6), |el| match el {
            kurbo::PathEl::MoveTo(q) => {
                flush(&mut pts);
                start = Some(to(q));
                pts.push(to(q));
            }
            kurbo::PathEl::LineTo(q) => pts.push(to(q)),
            kurbo::PathEl::ClosePath => {
                if let Some(s) = start {
                    pts.push(s);
                }
            }
            _ => {}
        });
        flush(&mut pts);
    };
    let bent = !st.pins.is_empty();
    let bend = st.bend_pins();
    // The mesh the pins pull: a grid over the selection (following its
    // shape, #5724), bent with it.
    if st.mesh {
        if let Some(b) = st
            .outlines
            .iter()
            .map(tracedraw_core::geometry::Shape::bounding_box)
            .reduce(|a, b| a.union(b))
        {
            let grow = st.mesh_expand.max(0.0);
            let b = b.inflate(grow, grow);
            let lines = mesh_lines(b, st.mesh_cells.clamp(2, MESH_MAX));
            let lines = if st.mesh_fit {
                fit_mesh(&lines, &st.outlines, grow, b)
            } else {
                lines
            };
            for line in lines {
                let line = if bent {
                    pins::bend_path_as(&line, Affine::IDENTITY, &bend, st.reach, st.how)
                } else {
                    line
                };
                draw(&line, Color32::from_rgba_unmultiplied(0x20, 0x90, 0xD0, 0x70), 0.8);
            }
        }
    }
    for o in &st.outlines {
        draw(o, Color32::from_rgba_unmultiplied(0x40, 0x40, 0x40, if bent { 0x50 } else { 0xA0 }), 1.0);
        if bent {
            let b = pins::bend_path_as(o, Affine::IDENTITY, &bend, st.reach, st.how);
            draw(&b, Color32::from_rgb(0x20, 0x50, 0xA0), 1.5);
        }
    }
    // A pin is caught where the button went down, not where the pointer
    // is once the drag begins (a few pixels on): a quick drag used to
    // miss the pin and leave it where it was (#5152).
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
        if let Some(o) = origin {
            st.drag = pin_at(o, &st.pins, to);
            st.picked = st.drag.or(st.picked);
            let alt = ui.input(|i| i.modifiers.alt);
            if let (true, Some(i)) = (alt, st.drag) {
                // Alt+drag on a pin turns it (#5724).
                st.turns.resize(st.pins.len(), 0.0);
                let c = to(st.pins[i].to);
                let a = f64::from((o.y - c.y).atan2(o.x - c.x));
                st.turning = Some((i, st.turns[i], a));
                st.drag = None;
            }
            if st.drag.is_none() && st.turning.is_none() && rect.contains(o) {
                // A drag from an empty spot sticks a pin there and moves it.
                let at = from(o);
                let bend = st.bend_pins();
                st.pins.push(Pin {
                    from: pins::unbend_point_as(&bend, at, st.reach, st.how),
                    to: at,
                });
                st.turns.resize(st.pins.len(), 0.0);
                st.drag = Some(st.pins.len() - 1);
                st.picked = st.drag;
            }
        }
    }
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some((i, t0, a0)) = st.turning {
                if let Some(pin) = st.pins.get(i) {
                    let c = to(pin.to);
                    let a = f64::from((pos.y - c.y).atan2(pos.x - c.x));
                    // The screen's y runs down, the page's up.
                    if let Some(t) = st.turns.get_mut(i) {
                        *t = t0 - (a - a0);
                    }
                }
            } else if let Some(pin) = st.drag.and_then(|i| st.pins.get_mut(i)) {
                pin.to = from(pos);
            }
        }
        if resp.clicked() {
            if let Some(i) = pin_at(pos, &st.pins, to) {
                st.picked = Some(i);
            } else {
                let at = from(pos);
                let reach = st.reach;
                let bend = st.bend_pins();
                st.pins.push(Pin {
                    from: pins::unbend_point_as(&bend, at, reach, st.how),
                    to: at,
                });
                st.turns.resize(st.pins.len(), 0.0);
                st.picked = Some(st.pins.len() - 1);
            }
        }
        if resp.secondary_clicked() {
            if let Some(i) = pin_at(pos, &st.pins, to) {
                st.remove_pin(i);
            }
        }
    }
    if resp.drag_stopped() {
        st.drag = None;
        st.turning = None;
    }
    for (i, pin) in st.pins.iter().enumerate() {
        let (a, b) = (to(pin.from), to(pin.to));
        if a.distance(b) > 1.0 {
            p.line_segment([a, b], egui::Stroke::new(1.0, Color32::from_gray(0x90)));
        }
        let turn = st.turns.get(i).copied().unwrap_or(0.0);
        if st.picked == Some(i) || turn.abs() > 1e-9 {
            // The pin's turn: a line from it the way it points (#5724).
            let r = PIN_R + 9.0;
            let (s, c) = (turn as f32).sin_cos();
            let tip = b + egui::vec2(c * r, -s * r);
            p.circle_stroke(b, r, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xD0, 0x30, 0x30, 0x60)));
            p.line_segment([b, tip], egui::Stroke::new(2.0, Color32::from_rgb(0xD0, 0x30, 0x30)));
        }
        p.circle_filled(b, PIN_R, Color32::from_rgb(0xD0, 0x30, 0x30));
        p.circle_stroke(
            b,
            PIN_R,
            egui::Stroke::new(if st.picked == Some(i) { 2.0 } else { 1.0 }, Color32::WHITE),
        );
    }
    p.rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, crate::theme::Tokens::control_border()),
        egui::StrokeKind::Inside,
    );
}

fn rest_id() -> egui::Id {
    egui::Id::new("pins_view_moved")
}

/// Note that the view moved now (the time read before the context's data
/// is locked: reading input inside `data_mut` would wait on itself).
fn moved_now(ui: &Ui) {
    let now = ui.input(|i| i.time);
    ui.ctx().data_mut(|d| d.insert_temp(rest_id(), now));
}

/// Pixels per millimetre with `v` fitted into `rect`.
fn view_scale(rect: egui::Rect, v: Rect) -> f64 {
    (f64::from(rect.width()) / v.width().max(1e-9)).min(f64::from(rect.height()) / v.height().max(1e-9))
}

/// Where `v` sits in `rect`: centred, its offset from the top left.
fn view_offset(rect: egui::Rect, v: Rect) -> egui::Vec2 {
    let scale = view_scale(rect, v);
    egui::vec2(
        (rect.width() - (v.width() * scale) as f32) / 2.0,
        (rect.height() - (v.height() * scale) as f32) / 2.0,
    )
}

fn page_to_screen(rect: egui::Rect, v: Rect, q: Point) -> egui::Pos2 {
    let scale = view_scale(rect, v);
    let off = view_offset(rect, v);
    egui::pos2(
        rect.left() + off.x + ((q.x - v.x0) * scale) as f32,
        rect.bottom() - off.y - ((q.y - v.y0) * scale) as f32,
    )
}

fn screen_to_page(rect: egui::Rect, v: Rect, s: egui::Pos2) -> Point {
    let scale = view_scale(rect, v);
    let off = view_offset(rect, v);
    Point::new(
        v.x0 + f64::from(s.x - rect.left() - off.x) / scale,
        v.y0 + f64::from(rect.bottom() - off.y - s.y) / scale,
    )
}

/// Draw the drawing's objects into the preview, the selection clear and
/// the rest faded: the picture is made again when the drawing changed
/// (the bend shown on it) or the view rested somewhere new; until then
/// the last one is drawn where its part of the page now lies, so zooming
/// and panning stay smooth.
fn picture(app: &App, ui: &Ui, p: &egui::Painter, rect: egui::Rect, v: Rect, dragging: bool) {
    let ctx = ui.ctx();
    let id = egui::Id::new("pins_picture");
    let size = [rect.width().round().max(1.0) as usize, rect.height().round().max(1.0) as usize];
    let rev = app.engine.revision();
    let old: Option<PinsPicture> = ctx.data(|d| d.get_temp(id));
    let now = ui.input(|i| i.time);
    let moved = ctx.data(|d| d.get_temp::<f64>(rest_id())).unwrap_or(f64::NEG_INFINITY);
    let resting = now - moved >= PICTURE_REST;
    let stale = match &old {
        Some(o) => o.rev != rev || o.size != size || o.view != v,
        None => true,
    };
    let mut shown = old;
    if stale && !dragging && (resting || shown.as_ref().is_none_or(|o| o.rev != rev)) {
        if let Some(t) = render_view(app, ctx, v, size) {
            let pic = PinsPicture {
                rev,
                view: v,
                size,
                texture: t,
            };
            ctx.data_mut(|d| d.insert_temp(id, pic.clone()));
            shown = Some(pic);
        }
    } else if stale && !resting {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(PICTURE_REST));
    }
    if let Some(pic) = shown {
        // The picture's own part of the page, placed by the view now.
        let (sw, sh) = (pic.size[0] as f32, pic.size[1] as f32);
        let r = egui::Rect::from_min_size(rect.min, egui::vec2(sw, sh));
        let a = screen_to_page(r, pic.view, r.left_top());
        let b = screen_to_page(r, pic.view, r.right_bottom());
        let screen = egui::Rect::from_two_pos(
            page_to_screen(rect, v, Point::new(a.x, a.y)),
            page_to_screen(rect, v, Point::new(b.x, b.y)),
        );
        p.image(
            pic.texture.id(),
            screen,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// The page's part `v` drawn at `size` pixels, the selection clear and the
/// other objects faded.
fn render_view(app: &App, ctx: &Context, v: Rect, size: [usize; 2]) -> Option<egui::TextureHandle> {
    let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
    let scale = view_scale(r, v);
    let o = page_to_screen(r, v, Point::ZERO);
    let opts = tracedraw_render::RenderOptions {
        width: size[0] as u32,
        height: size[1] as u32,
        view: tracedraw_render::ViewTransform {
            zoom: scale,
            origin_x: f64::from(o.x),
            origin_y: f64::from(o.y),
            stretch_y: 1.0,
        },
        draft: true,
        focus: Some((app.selection.clone(), 0.25)),
        ..Default::default()
    };
    let pm = tracedraw_render::render_page(app.doc(), app.page, &opts)?;
    let image = egui::ColorImage::from_rgba_premultiplied(
        [pm.width() as usize, pm.height() as usize],
        pm.data(),
    );
    Some(ctx.load_texture("pins_picture", image, egui::TextureOptions::LINEAR))
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut PinsState, close: &mut bool) {
    let mut preview_on = app.dialog_preview;
    window(ctx, tr("pins.title"))
        .resizable(egui::vec2(720.0, 640.0), egui::vec2(480.0, 440.0))
        .beside_drawing()
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(format!("{} {}", tr("pins.how"), tr("pins.zoom_hint")))
                    .small()
                    .color(crate::theme::Tokens::text_dim()),
            );
            // The preview takes the room the rows below leave.
            let rows = 4.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y) + 46.0;
            let h = (ui.available_height() - rows).max(260.0);
            preview(app, ui, st, h);
            ui.horizontal(|ui| {
                ui.label(tr("pins.mode"));
                crate::ui::keynav::ComboBox::from_id_salt("pins_mode")
                    .selected_text(tr(st.how.key()))
                    .width(110.0)
                    .show_ui(ui, |ui| {
                        for h in pins::Stiffness::ALL {
                            if ui.selectable_label(st.how == h, tr(h.key())).clicked() {
                                st.how = h;
                            }
                        }
                    })
                    .response
                    .rich_tip(crate::ui::tips::keyed("pins.mode"));
                ui.checkbox(&mut st.mesh, tr("pins.show_mesh"))
                    .rich_tip(crate::ui::tips::keyed("pins.show_mesh"));
                ui.checkbox(&mut preview_on, tr("dialog.preview"))
                    .rich_tip(crate::ui::tips::pair("dialog.preview", "dialog.live_preview_desc"));
            });
            // The mesh: following the objects, how fine, how far out, and
            // the picked pin's turn (#5724).
            ui.horizontal(|ui| {
                ui.add_enabled_ui(st.mesh, |ui| {
                    ui.checkbox(&mut st.mesh_fit, tr("pins.mesh_fit"))
                        .rich_tip(crate::ui::tips::keyed("pins.mesh_fit"));
                    ui.label(tr("pins.mesh_cells"));
                    ui.add(egui::DragValue::new(&mut st.mesh_cells).range(2..=MESH_MAX))
                        .rich_tip(crate::ui::tips::keyed("pins.mesh_cells"));
                    ui.label(tr("pins.mesh_expand"));
                    ui.add(
                        egui::DragValue::new(&mut st.mesh_expand)
                            .range(0.0..=1000.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    )
                    .rich_tip(crate::ui::tips::keyed("pins.mesh_expand"));
                });
                let picked = st.picked.filter(|i| *i < st.pins.len());
                ui.add_enabled_ui(picked.is_some(), |ui| {
                    ui.label(tr("pins.turn"));
                    let i = picked.unwrap_or(0);
                    st.turns.resize(st.pins.len(), 0.0);
                    let mut deg = st.turns.get(i).copied().unwrap_or(0.0).to_degrees();
                    let r = ui
                        .add(egui::DragValue::new(&mut deg).range(-360.0..=360.0).suffix("\u{b0}"))
                        .rich_tip(crate::ui::tips::keyed("pins.turn"));
                    if r.changed() && picked.is_some() {
                        if let Some(t) = st.turns.get_mut(i) {
                            *t = deg.to_radians();
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(tr("pins.reach"));
                ui.add(egui::Slider::new(&mut st.reach, 1.0..=3.0).step_by(0.1))
                    .rich_tip(crate::ui::tips::keyed("pins.reach"));
                if ui
                    .add_enabled(!st.pins.is_empty(), crate::ui::btn_icons::Ib::new("pins.clear"))
                    .rich_tip(crate::ui::tips::keyed("pins.clear"))
                    .clicked()
                {
                    st.pins.clear();
                    st.turns.clear();
                    st.picked = None;
                }
                if ui
                    .add_enabled(st.view != st.home, crate::ui::btn_icons::Ib::new("pins.fit"))
                    .rich_tip(crate::ui::tips::keyed("pins.fit"))
                    .clicked()
                {
                    st.view = st.home;
                }
            });
            ui.add_space(6.0);
            if ok_cancel(ui, close) {
                let st2 = st.clone();
                if st2.pins.is_empty() || app.apply_pins(&st2) {
                    st.shown = None;
                    *close = true;
                }
            }
        });
    app.dialog_preview = preview_on;
    // The drawing shows the bend once the pins rest (a picture bends at
    // every step of a drag otherwise).
    if !*close && !ctx.input(|i| i.pointer.any_down()) {
        app.preview_pins(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{Shape, ShapeKind};

    #[test]
    fn pins_bend_the_selection_in_one_step() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let id = app.engine.new_shape_id();
        let rect = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        app.run(Command::AddShape { layer, shape: rect });
        app.select(vec![id]);
        app.open_pins_dialog();
        let Dialog::Pins(mut st) = app.dialog.clone() else {
            panic!("{:?}", app.dialog);
        };
        assert_eq!(st.outlines.len(), 1);
        assert!(st.view.contains(Point::new(50.0, 5.0)));
        // No pins: OK changes nothing.
        assert!(!app.apply_pins(&st));
        st.pins = vec![
            Pin {
                from: Point::new(5.0, 5.0),
                to: Point::new(5.0, 5.0),
            },
            Pin {
                from: Point::new(95.0, 5.0),
                to: Point::new(85.0, 45.0),
            },
        ];
        assert!(app.apply_pins(&st));
        let s = app.doc().find_shape(id).unwrap().clone();
        let ShapeKind::Path { path, .. } = &s.kind else {
            panic!("{:?}", s.kind);
        };
        let b = tracedraw_core::geometry::Shape::bounding_box(path);
        assert!(b.y1 > 40.0 && b.x0.abs() < 3.0, "{b:?}");
        app.undo();
        let s = app.doc().find_shape(id).unwrap();
        assert!(matches!(s.kind, ShapeKind::Rect { .. }));
    }

    #[test]
    fn the_drawing_shows_the_bend_and_cancel_takes_it_back() {
        // #5184: the bend shows on the drawing while the dialog is open;
        // closing without OK leaves the drawing and its history as they
        // were, OK makes it one step.
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let id = app.engine.new_shape_id();
        let rect = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        app.run(Command::AddShape { layer, shape: rect });
        app.select(vec![id]);
        let undo_before = app.engine.history_labels().0.len();
        app.open_pins_dialog();
        let Dialog::Pins(mut st) = app.dialog.clone() else {
            panic!("{:?}", app.dialog);
        };
        st.pins = vec![
            Pin { from: Point::new(5.0, 5.0), to: Point::new(5.0, 5.0) },
            Pin { from: Point::new(95.0, 5.0), to: Point::new(85.0, 45.0) },
        ];
        app.preview_pins(&mut st);
        assert!(app.pins_preview);
        assert!(matches!(app.doc().find_shape(id).unwrap().kind, ShapeKind::Path { .. }));
        // The same pins: nothing made again.
        let rev = app.engine.revision();
        app.preview_pins(&mut st);
        assert_eq!(app.engine.revision(), rev);
        // Preview off takes it back.
        app.dialog_preview = false;
        app.preview_pins(&mut st);
        assert!(!app.pins_preview);
        assert!(matches!(app.doc().find_shape(id).unwrap().kind, ShapeKind::Rect { .. }));
        app.dialog_preview = true;
        app.preview_pins(&mut st);
        app.end_pins_preview();
        assert!(matches!(app.doc().find_shape(id).unwrap().kind, ShapeKind::Rect { .. }));
        assert_eq!(app.engine.history_labels().0.len(), undo_before);
        // Shown, then OK: one step, bent from the objects as they were.
        st.shown = None;
        app.preview_pins(&mut st);
        assert!(app.apply_pins(&st));
        assert!(!app.pins_preview);
        assert_eq!(app.engine.history_labels().0.len(), undo_before + 1);
        let s = app.doc().find_shape(id).unwrap().clone();
        let ShapeKind::Path { path, .. } = &s.kind else {
            panic!("{:?}", s.kind);
        };
        let b = tracedraw_core::geometry::Shape::bounding_box(path);
        assert!(b.y1 > 40.0 && b.y1 < 60.0, "bent once, not twice: {b:?}");
        app.undo();
        assert!(matches!(app.doc().find_shape(id).unwrap().kind, ShapeKind::Rect { .. }));
    }

    #[test]
    fn the_preview_zooms_about_the_pointer_and_catches_pins_by_their_edge() {
        let v = Rect::new(0.0, 0.0, 100.0, 50.0);
        let z = zoom_view(v, Point::new(25.0, 10.0), 2.0);
        assert!((z.width() - 50.0).abs() < 1e-9 && (z.height() - 25.0).abs() < 1e-9);
        // The point under the pointer stays where it was in the view.
        assert!(((25.0 - z.x0) / z.width() - 0.25).abs() < 1e-9);
        assert!(((10.0 - z.y0) / z.height() - 0.2).abs() < 1e-9);
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 200.0));
        let q = Point::new(30.0, 40.0);
        let s = page_to_screen(rect, v, q);
        let back = screen_to_page(rect, v, s);
        assert!((back.x - q.x).abs() < 1e-3 && (back.y - q.y).abs() < 1e-3);
        let pins = [Pin { from: q, to: q }];
        let to = |p: Point| page_to_screen(rect, v, p);
        assert_eq!(pin_at(s + egui::vec2(8.0, 0.0), &pins, to), Some(0));
        // Caught well outside the dot (#5724), but not far off.
        assert_eq!(pin_at(s + egui::vec2(13.0, 0.0), &pins, to), Some(0));
        assert_eq!(pin_at(s + egui::vec2(20.0, 0.0), &pins, to), None);
    }
}
