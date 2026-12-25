//! Interactive Fill tool: the fountain's nodes on the canvas and the
//! property bar that edits the selected object's fill in place.
//!
//! Every fountain but a shaped one shows three nodes, placed freely as
//! the reference program places them (#330): the start (a square in the
//! first colour), the end (a square in the last colour, an arrow on the
//! line) and the skew handle (a round node on a thin line from the
//! start). Dragging the start moves it with the skew handle (the centre
//! of an elliptical, conical or square fill moves the whole fill); the end
//! turns and stretches the axis, the skew handle turning with it; the skew
//! handle tilts the bands (and gives an ellipse or a square its other
//! half axis). The nodes are kept relative to the object's box (see
//! `Fountain::handles`).
//!
//! Each stop is a colour node on the line from the start to the end: a
//! double click on the line adds one, on a node removes it, and a drag
//! moves it between its neighbours. A bar across the line between two
//! nodes is the midpoint slider of their blend. A click picks a node; the
//! node bar under it edits its colour and the object's transparency (see
//! `node_bar`).

use crate::app::App;
use tracedraw_core::{
    geometry::{Point, Rect, Vec2},
    style::{Fountain, FountainHandles, FountainKind},
    Command, Fill, ShapeId,
};

/// Which fountain node a drag holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FountainHandle {
    Start,
    End,
    Skew,
    /// A colour node between the start and the end (index into the
    /// stops, never the first or the last).
    Stop(usize),
    /// The midpoint slider between stop `i` and the next.
    Mid(usize),
}

/// The point at `t` (0 at the start, 1 at the end) on the fill's line.
pub fn on_line(s: Point, e: Point, t: f64) -> Point {
    s + (e - s) * t
}

/// Where `p` falls along the line from `s` to `e` (0 at the start, 1 at
/// the end; outside 0..1 beyond them).
pub fn line_param(s: Point, e: Point, p: Point) -> f64 {
    let d = e - s;
    let l2 = d.hypot2();
    if l2 < 1e-12 {
        0.0
    } else {
        (p - s).dot(d) / l2
    }
}

/// Where each midpoint slider sits on the line (as `t`), one per pair of
/// stops apart from each other.
pub fn midpoint_params(f: &Fountain) -> Vec<(usize, f64)> {
    f.stops
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[1].pos - w[0].pos > 1e-6)
        .map(|(i, w)| (i, w[0].pos + (w[1].pos - w[0].pos) * w[0].mid))
        .collect()
}

/// The nodes of a fountain on the object's page bounds: start, end and
/// skew handle; none for a shaped fountain (it follows the outline).
pub fn fountain_handles(f: &Fountain, b: Rect) -> Vec<(FountainHandle, Point)> {
    // Colour points have their own nodes (`crate::color_points`).
    if matches!(f.kind, FountainKind::Shaped | FountainKind::Points) {
        return Vec::new();
    }
    let h = f.handles.unwrap_or_else(|| f.default_handles(b));
    vec![
        (FountainHandle::Start, Fountain::rel_to_page(b, h.start)),
        (FountainHandle::End, Fountain::rel_to_page(b, h.end)),
        (FountainHandle::Skew, Fountain::rel_to_page(b, h.skew)),
    ]
}

/// The nodes `h` (page points `s`, `e`, `k`) after `handle` is dragged to
/// `p`: the start carries the skew handle (and, with a centre, the end
/// too); the end turns the skew handle by as much as the axis turned,
/// and with a centre (radial, conical, square) also sizes it as the axis
/// grew, so a circle stays a circle and an ellipse keeps its ratio; the
/// skew handle alone sets the ratio (#2373).
pub fn moved_nodes(
    kind: FountainKind,
    (s, e, k): (Point, Point, Point),
    handle: FountainHandle,
    p: Point,
) -> (Point, Point, Point) {
    match handle {
        FountainHandle::Start => {
            let d = p - s;
            if kind == FountainKind::Linear {
                (p, e, k + d)
            } else {
                (p, e + d, k + d)
            }
        }
        FountainHandle::End => {
            let (old, new) = (e - s, p - s);
            let turn = if old.hypot() > 1e-9 && new.hypot() > 1e-9 {
                new.y.atan2(new.x) - old.y.atan2(old.x)
            } else {
                0.0
            };
            let grow = if kind != FountainKind::Linear && old.hypot() > 1e-9 {
                new.hypot() / old.hypot()
            } else {
                1.0
            };
            let kv = (k - s) * grow;
            let (c, sn) = (turn.cos(), turn.sin());
            let kv = Vec2::new(kv.x * c - kv.y * sn, kv.x * sn + kv.y * c);
            (s, p, s + kv)
        }
        FountainHandle::Skew => (s, e, p),
        FountainHandle::Stop(_) | FountainHandle::Mid(_) => (s, e, k),
    }
}

impl App {
    /// The selected object's fountain, with its id and bounds (those the
    /// renderer places the fill on).
    pub fn selected_fountain(&self) -> Option<(ShapeId, Fountain, Rect)> {
        use tracedraw_core::geometry::Shape as _;
        let s = self.selected_shapes().into_iter().next()?;
        let b = s.page_path().bounding_box();
        if self.tool == crate::tools::Tool::Transparency {
            // The Transparency tool edits the gradient of the mask with the
            // same nodes: start, end, skew, the nodes between and the
            // midpoint sliders (#448).
            return s.effects.iter().find_map(|e| match e {
                tracedraw_core::live::Effect::Transparency {
                    mask: Fill::Fountain(f),
                    ..
                } => Some((s.id, f.clone(), b)),
                _ => None,
            });
        }
        if let Some(f) = self.outline_fountain_of(&s) {
            return Some((s.id, f, b));
        }
        match &s.fill {
            Fill::Fountain(f) => Some((s.id, f.clone(), b)),
            _ => None,
        }
    }

    /// The outline's gradient of `s`, when Interactive Fill works on it:
    /// the object's fill does not show (it has none, or it is an open
    /// curve while open curves are not filled) and its outline has a
    /// gradient. The tool edited the hidden fill instead, so its nodes
    /// changed nothing that showed (#6148).
    pub fn outline_fountain_of(&self, s: &tracedraw_core::Shape) -> Option<Fountain> {
        if self.tool == crate::tools::Tool::Transparency {
            return None;
        }
        let hidden = matches!(s.fill, Fill::None)
            || (s.kind.is_open_curve() && !self.doc().metadata.fill_open_curves);
        if !hidden {
            return None;
        }
        match s.stroke.as_ref()?.fill.as_deref()? {
            Fill::Fountain(f) => Some(f.clone()),
            _ => None,
        }
    }

    /// Put fountain `f` on the outline of object `id` (one undo step
    /// "Outline", which the next edits of the same drag join when
    /// `begun`). False when the tool does not work on its outline.
    fn set_outline_fountain(&mut self, id: ShapeId, f: Fountain, begun: bool) -> bool {
        let Some(s) = self.doc().find_shape(id) else {
            return false;
        };
        if self.outline_fountain_of(s).is_none() {
            return false;
        }
        let Some(mut stroke) = s.stroke.clone() else {
            return false;
        };
        stroke.fill = Some(Box::new(Fill::Fountain(f)));
        let cmd = Command::SetStroke {
            shapes: vec![id],
            stroke: Some(stroke),
        };
        if begun && self.engine.undo_label() == Some("Outline") {
            let _ = self.engine.amend(&cmd);
        } else {
            self.run(cmd);
        }
        true
    }

    /// The node under a page point, within the pick distance (Options >
    /// Nodes and Handles, 6 screen pixels at first): the start,
    /// the end and the skew handle first, then the colour nodes on the
    /// line, then the midpoint sliders.
    pub fn fountain_handle_at(&self, p: Point) -> Option<FountainHandle> {
        let (_, f, b) = self.selected_fountain()?;
        let tol = self.line_pick_tol();
        let hs = fountain_handles(&f, b);
        let nearest = |pts: Vec<(FountainHandle, Point)>| {
            pts.into_iter()
                .filter(|(_, hp)| (*hp - p).hypot() <= tol)
                .min_by(|a, b| (a.1 - p).hypot().total_cmp(&(b.1 - p).hypot()))
                .map(|(h, _)| h)
        };
        if let Some(h) = nearest(hs.clone()) {
            return Some(h);
        }
        let [(_, s), (_, e), _] = hs.as_slice() else {
            return None;
        };
        let n = f.stops.len();
        let stops = f
            .stops
            .iter()
            .enumerate()
            .skip(1)
            .take(n.saturating_sub(2))
            .map(|(i, st)| (FountainHandle::Stop(i), on_line(*s, *e, st.pos)))
            .collect();
        if let Some(h) = nearest(stops) {
            return Some(h);
        }
        nearest(
            midpoint_params(&f)
                .into_iter()
                .map(|(i, t)| (FountainHandle::Mid(i), on_line(*s, *e, t)))
                .collect(),
        )
    }

    /// Where a page point falls on the selected fill's line (0 at the
    /// start, 1 at the end), within the pick distance of it.
    pub fn fountain_line_at(&self, p: Point) -> Option<f64> {
        let (_, f, b) = self.selected_fountain()?;
        let hs = fountain_handles(&f, b);
        let [(_, s), (_, e), _] = hs.as_slice() else {
            return None;
        };
        let t = line_param(*s, *e, p);
        let tol = self.line_pick_tol();
        ((0.0..=1.0).contains(&t) && (on_line(*s, *e, t) - p).hypot() <= tol).then_some(t)
    }

    /// The stop a node stands for: the start the first, the end the last.
    pub fn fountain_stop_of(&self, h: FountainHandle) -> Option<usize> {
        let (_, f, _) = self.selected_fountain()?;
        match h {
            FountainHandle::Start => Some(0),
            FountainHandle::End => Some(f.stops.len().saturating_sub(1)),
            FountainHandle::Stop(i) => Some(i),
            _ => None,
        }
    }

    /// The selected colour node of the selected fill, when it has one.
    pub fn selected_fill_node(&self) -> Option<(Fountain, usize)> {
        let (_, f, _) = self.selected_fountain()?;
        let i = self.fill_node.filter(|i| *i < f.stops.len())?;
        Some((f, i))
    }

    /// Put the edited fountain on the selected object: one undo step
    /// "Fill", which the next edits of the same drag join (`begun`).
    fn set_selected_fountain(&mut self, id: ShapeId, f: Fountain, begun: bool) {
        if self.tool == crate::tools::Tool::Transparency {
            // The transparency mask: one step "Transparency".
            let Some(s) = self.doc().find_shape(id) else {
                return;
            };
            let effects: Vec<tracedraw_core::live::Effect> = s
                .effects
                .iter()
                .map(|e| match e {
                    tracedraw_core::live::Effect::Transparency { merge, target, .. } => {
                        tracedraw_core::live::Effect::Transparency {
                            mask: Fill::Fountain(f.clone()),
                            merge: *merge,
                            target: *target,
                        }
                    }
                    other => other.clone(),
                })
                .collect();
            let cmd = Command::SetEffects { shape: id, effects };
            let r = if begun && self.engine.undo_label() == Some("Transparency") {
                self.engine.amend(&cmd)
            } else {
                self.engine.run_with_label(&cmd, "Transparency")
            };
            if let Err(e) = r {
                self.status = e.to_string();
            }
            return;
        }
        if self.set_outline_fountain(id, f.clone(), begun) {
            return;
        }
        let cmd = Command::SetFill {
            shapes: vec![id],
            fill: Fill::Fountain(f),
        };
        if begun && self.engine.undo_label() == Some("Fill") {
            let _ = self.engine.amend(&cmd);
        } else {
            self.run(cmd);
        }
    }

    /// The Transparency tool in its Uniform way: the selection becomes
    /// evenly transparent by the amount on the bar, whatever transparency
    /// it had (a gradient, pattern or texture mask is replaced); merge
    /// mode and target come from the bar for an object that had none.
    pub fn tool_uniform_transparency(&mut self) {
        use crate::mixed::TransparencyField as F;
        let mut set = self.transparency_default.clone();
        set.set_kind(0);
        self.transparency_default = set.clone();
        self.patch_transparency(&set, &[F::Kind, F::Amount]);
    }

    /// A drag with the Transparency tool across `ids` (the selection, or
    /// the object the drag picked, #1661): a linear mask from opaque where
    /// the drag began to clear where it ended (a gradient mask there
    /// already keeps its nodes and gets the new line), its nodes then
    /// shown for editing (#448). Every object gets the same line on the
    /// page, placed on its own box, all in one undo step "Transparency";
    /// they stay selected.
    pub fn transparency_from_drag_on(&mut self, ids: &[ShapeId], from: Point, to: Point) {
        use tracedraw_core::geometry::Shape as _;
        let mut cmds = Vec::new();
        let mut done = Vec::new();
        let mut last = None;
        for &id in ids {
            let Some(s) = self.doc().shape_on_page(id) else {
                continue;
            };
            let b = s.page_path().bounding_box();
            let old = s.effects.iter().find_map(|e| match e {
                tracedraw_core::live::Effect::Transparency {
                    mask,
                    merge,
                    target,
                } => match mask {
                    Fill::Fountain(f) if f.kind != FountainKind::Shaped => {
                        Some((Some(f.clone()), *merge, *target))
                    }
                    // A detached shadow can carry a merge mode in a solid
                    // mask even before it takes its first gradient.
                    _ if s.bitmap_alpha_fill => Some((None, *merge, *target)),
                    _ => None,
                },
                _ => None,
            });
            let (existing, merge, target) = old.unwrap_or_else(|| {
                if s.bitmap_alpha_fill {
                    (None, tracedraw_core::live::MergeMode::Normal, 2)
                } else {
                    (
                        None,
                        self.transparency_default.merge,
                        self.transparency_default.target,
                    )
                }
            });
            let mut f = existing.unwrap_or_else(|| {
                Fountain::two(
                    FountainKind::Linear,
                    tracedraw_core::Color::WHITE,
                    tracedraw_core::Color::BLACK,
                    0.0,
                )
            });
            let d = to - from;
            let skew = from + Vec2::new(-d.y, d.x);
            let rel = |q: Point| Fountain::page_to_rel(b, q);
            f.set_handles(
                b,
                FountainHandles {
                    start: rel(from),
                    end: rel(to),
                    skew: rel(skew),
                },
            );
            let mut effects: Vec<tracedraw_core::live::Effect> = s
                .effects
                .iter()
                .filter(|e| !matches!(e, tracedraw_core::live::Effect::Transparency { .. }))
                .cloned()
                .collect();
            effects.push(tracedraw_core::live::Effect::Transparency {
                mask: Fill::Fountain(f.clone()),
                merge,
                target,
            });
            cmds.push(Command::SetEffects { shape: id, effects });
            done.push(id);
            last = Some(f);
        }
        let Some(f) = last else {
            return;
        };
        self.transparency_default.kind = 1;
        self.transparency_default.mask = Fill::Fountain(f);
        cmds.push(Command::SetOpacity {
            shapes: done.clone(),
            opacity: 1.0,
        });
        if let Err(e) = self.engine.run_batch("Transparency", &cmds) {
            self.status = e.to_string();
        }
        self.select(done);
    }

    /// Add a colour node at `t` on the line, in the colour and opacity
    /// the fill has there, and select it. Its index, or none when there
    /// is a node there already.
    pub fn add_fountain_stop(&mut self, t: f64) -> Option<usize> {
        let (id, mut f, _) = self.selected_fountain()?;
        let t = t.clamp(0.0, 1.0);
        let i = f.stops.iter().position(|s| s.pos > t)?;
        if i == 0 || (f.stops[i].pos - t) < 1e-4 || (t - f.stops[i - 1].pos) < 1e-4 {
            return None;
        }
        let blended = f.blended_stops();
        let at = tracedraw_core::style::sample_stop(&blended, t);
        f.stops.insert(
            i,
            tracedraw_core::Stop {
                opacity: at.opacity,
                ..tracedraw_core::Stop::new(t, at.color)
            },
        );
        self.set_selected_fountain(id, f, false);
        self.fill_node = Some(i);
        Some(i)
    }

    /// Copy colour node `i` (the start and the end too) to the same place
    /// as a node between the ends, and select the copy; its index.
    pub fn duplicate_fountain_stop(&mut self, i: usize) -> Option<usize> {
        let (id, mut f, _) = self.selected_fountain()?;
        let j = crate::ui::edit_fill::duplicate_node(&mut f, i)?;
        self.set_selected_fountain(id, f, false);
        self.fill_node = Some(j);
        Some(j)
    }

    /// Remove colour node `i` (not the start or the end).
    pub fn remove_fountain_stop(&mut self, i: usize) -> bool {
        let Some((id, mut f, _)) = self.selected_fountain() else {
            return false;
        };
        if i == 0 || i + 1 >= f.stops.len() {
            return false;
        }
        f.stops.remove(i);
        self.set_selected_fountain(id, f, false);
        self.fill_node = None;
        true
    }

    /// Change colour node `i`: its colour, opacity or position (kept
    /// between its neighbours; the start and the end stay at the ends).
    pub fn set_fountain_node(
        &mut self,
        i: usize,
        color: Option<tracedraw_core::Color>,
        opacity: Option<f32>,
        pos: Option<f64>,
        begun: bool,
    ) {
        let Some((id, mut f, _)) = self.selected_fountain() else {
            return;
        };
        let n = f.stops.len();
        if i >= n {
            return;
        }
        if let Some(c) = color {
            f.stops[i].color = c;
        }
        if let Some(o) = opacity {
            f.stops[i].opacity = o.clamp(0.0, 1.0);
        }
        if let Some(t) = pos.filter(|_| i > 0 && i + 1 < n) {
            let lo = f.stops[i - 1].pos + 1e-3;
            let hi = f.stops[i + 1].pos - 1e-3;
            if lo <= hi {
                f.stops[i].pos = t.clamp(lo, hi);
            }
        }
        self.set_selected_fountain(id, f, begun);
    }

    /// Move a fountain node to `p` (see [`moved_nodes`]). The first move
    /// of a drag is an undo step "Fill"; the next ones join it (`begun`).
    pub fn drag_fountain_handle(&mut self, handle: FountainHandle, p: Point, begun: bool) {
        let Some((id, mut f, b)) = self.selected_fountain() else {
            return;
        };
        let pts = fountain_handles(&f, b);
        let [(_, s), (_, e), (_, k)] = pts.as_slice() else {
            return;
        };
        match handle {
            FountainHandle::Stop(i) => {
                let t = line_param(*s, *e, p);
                self.set_fountain_node(i, None, None, Some(t), begun);
                return;
            }
            FountainHandle::Mid(i) => {
                let t = line_param(*s, *e, p);
                if let Some([a, z]) = f.stops.get(i..i + 2).map(|w| [w[0].pos, w[1].pos]) {
                    if z - a > 1e-9 {
                        f.stops[i].mid = ((t - a) / (z - a)).clamp(0.01, 0.99);
                        self.set_selected_fountain(id, f, begun);
                    }
                }
                return;
            }
            _ => {}
        }
        let (s, e, k) = moved_nodes(f.kind, (*s, *e, *k), handle, p);
        let rel = |q: Point| Fountain::page_to_rel(b, q);
        f.set_handles(
            b,
            FountainHandles {
                start: rel(s),
                end: rel(e),
                skew: rel(k),
            },
        );
        self.set_selected_fountain(id, f, begun);
    }

    /// A drag pressed at `press` (and noticed at `at`) with Interactive
    /// Fill or Transparency: on a node or a midpoint slider (they win), it
    /// takes it; elsewhere on the line from the start to the end, within
    /// the pick distance, it takes the whole fill, which the drag then
    /// moves by its line. False when it is on neither.
    pub fn begin_fountain_drag(&mut self, at: Point, press: Point) -> bool {
        self.begin_fountain_drag_with(at, press, false)
    }

    /// [`App::begin_fountain_drag`]; with `copy` (Alt held) a colour node
    /// pressed is copied first and the drag takes the copy, so the two
    /// can be pulled apart into a band of one colour, or one put against
    /// its neighbour for a hard edge. The copy and the drag make one
    /// undo step.
    pub fn begin_fountain_drag_with(&mut self, at: Point, press: Point, copy: bool) -> bool {
        // A node of a pattern fill's first tile (#3379).
        if let Some(handle) = self
            .pattern_handle_at(at)
            .or_else(|| self.pattern_handle_at(press))
        {
            self.drag = crate::app::Drag::PatternHandle {
                handle,
                begun: false,
            };
            return true;
        }
        let held = self
            .fountain_handle_at(at)
            .or_else(|| self.fountain_handle_at(press));
        if let Some(mut h) = held {
            let mut copied = false;
            if copy {
                if let Some(j) = self
                    .fountain_stop_of(h)
                    .and_then(|i| self.duplicate_fountain_stop(i))
                {
                    h = FountainHandle::Stop(j);
                    copied = true;
                }
            }
            if let Some(i) = self.fountain_stop_of(h) {
                self.fill_node = Some(i);
            }
            self.drag = crate::app::Drag::FountainHandle {
                handle: h,
                begun: copied,
            };
            return true;
        }
        if !self.fountain_on_line(press) {
            return false;
        }
        let Some((_, f, b)) = self.selected_fountain() else {
            return false;
        };
        let Some(&(_, origin)) = fountain_handles(&f, b).first() else {
            return false;
        };
        self.drag = crate::app::Drag::FountainLine {
            press,
            origin,
            begun: false,
        };
        true
    }

    /// The selected fill's line from the start to the end passes within
    /// the pick distance of `p`, away from its nodes and midpoint sliders:
    /// a drag from there moves the whole fill.
    pub fn fountain_on_line(&self, p: Point) -> bool {
        if self.fountain_handle_at(p).is_some() {
            return false;
        }
        let Some((_, f, b)) = self.selected_fountain() else {
            return false;
        };
        let hs = fountain_handles(&f, b);
        let [(_, s), (_, e), _] = hs.as_slice() else {
            return false;
        };
        crate::effect_line::near_segment(*s, *e, p, self.line_pick_tol())
    }

    /// The pointer of a drag [`App::begin_fountain_drag`] took is at `p`:
    /// the node it holds follows, or the whole fill moves by its line
    /// (kept straight with `ctrl`). With `ctrl` the end node, and a linear
    /// fill's start node, turn the line in steps of the constrain angle
    /// about its other end (#2373). False when the drag holds neither.
    pub fn fountain_drag_to(&mut self, p: Point, ctrl: bool) -> bool {
        use crate::app::Drag;
        match self.drag {
            Drag::PatternHandle { handle, begun } => {
                let p = self.snap_point(p);
                self.drag_pattern_handle(handle, p, begun);
                self.drag = Drag::PatternHandle {
                    handle,
                    begun: true,
                };
                true
            }
            Drag::FountainHandle { handle, begun } => {
                // A node snaps as the pointer does: onto the object's own
                // corners and centre, other objects, guidelines and the
                // grid (#2004); kept to the constrain angle, it does not.
                let about = if ctrl {
                    self.selected_fountain().and_then(|(_, f, b)| {
                        let hs = fountain_handles(&f, b);
                        let [(_, s), (_, e), _] = hs.as_slice() else {
                            return None;
                        };
                        match handle {
                            FountainHandle::End => Some(*s),
                            FountainHandle::Start if f.kind == FountainKind::Linear => Some(*e),
                            _ => None,
                        }
                    })
                } else {
                    None
                };
                let p = match about {
                    Some(o) => {
                        crate::interaction::constrain_from(o, p, self.settings.constrain_angle)
                    }
                    None => self.snap_point(p),
                };
                self.drag_fountain_handle(handle, p, begun);
                self.drag = Drag::FountainHandle {
                    handle,
                    begun: true,
                };
                true
            }
            Drag::FountainLine {
                press,
                origin,
                begun,
            } => {
                // The start node, carried by the pointer, snaps; kept
                // straight with Ctrl, it does not.
                let p = if ctrl {
                    p
                } else {
                    let to = origin + (p - press);
                    press + (self.snap_point(to) - origin)
                };
                self.drag_fountain_line(press, origin, p, ctrl, begun);
                self.drag = Drag::FountainLine {
                    press,
                    origin,
                    begun: true,
                };
                true
            }
            _ => false,
        }
    }

    /// Move the whole fill by its line: a drag pressed at `press`, when
    /// the start node was at `origin`, is at `p`. The start, the end and
    /// the skew handle all move by the pointer's way (kept horizontal or
    /// vertical with `ctrl`), so the line keeps its length and angle and
    /// the colour nodes and midpoints ride on it. The first move of a drag
    /// is an undo step, the next ones join it (`begun`).
    pub fn drag_fountain_line(
        &mut self,
        press: Point,
        origin: Point,
        p: Point,
        ctrl: bool,
        begun: bool,
    ) {
        let Some((id, mut f, b)) = self.selected_fountain() else {
            return;
        };
        let pts = fountain_handles(&f, b);
        let [(_, s), (_, e), (_, k)] = pts.as_slice() else {
            return;
        };
        let to = origin + crate::effect_line::constrain_move(p - press, ctrl);
        let d = to - *s;
        if !(d.x.is_finite() && d.y.is_finite()) {
            return;
        }
        let rel = |q: Point| Fountain::page_to_rel(b, q);
        f.set_handles(
            b,
            FountainHandles {
                start: rel(*s + d),
                end: rel(*e + d),
                skew: rel(*k + d),
            },
        );
        self.set_selected_fountain(id, f, begun);
    }

    /// A drag across the object with the Interactive Fill tool: the fill
    /// runs from where the drag began to where it ended (its kind and
    /// colours kept when it is a fountain already; else a linear one from
    /// the object's colour, or the default one when it has none, to
    /// white, #2498), the skew handle square to the axis.
    pub fn fill_from_drag(&mut self, id: ShapeId, from: Point, to: Point) {
        use tracedraw_core::geometry::Shape as _;
        // A pattern fill (a bitmap one too) keeps its tiles and lays
        // them along the drag, not a gradient in their place (#3379).
        if self.pattern_from_drag(id, from, to) {
            return;
        }
        let Some(s) = self.doc().shape_on_page(id) else {
            return;
        };
        let b = s.page_path().bounding_box();
        let outline = self.outline_fountain_of(&s);
        let current = match &outline {
            Some(f) => Fill::Fountain(f.clone()),
            None => s.fill.clone(),
        };
        let mut f = match &current {
            Fill::Fountain(f) if !matches!(f.kind, FountainKind::Shaped | FountainKind::Points) => {
                f.clone()
            }
            other => {
                let first = match (other, &self.default_fill()) {
                    (Fill::Solid(c), _) | (_, Fill::Solid(c)) => *c,
                    // Black in the drawing's colour mode (#3006).
                    _ => self.doc().metadata.primary_color_mode.black(),
                };
                Fountain::two(
                    FountainKind::Linear,
                    first,
                    tracedraw_core::Color::WHITE,
                    0.0,
                )
            }
        };
        let d = to - from;
        let skew = from + Vec2::new(-d.y, d.x);
        let rel = |q: Point| Fountain::page_to_rel(b, q);
        f.set_handles(
            b,
            FountainHandles {
                start: rel(from),
                end: rel(to),
                skew: rel(skew),
            },
        );
        // The end node is chosen, so a palette colour clicked next
        // colours that end and the gradient stays (#4465: it became a
        // flat fill).
        let last = f.stops.len().saturating_sub(1);
        if outline.is_some() {
            self.set_outline_fountain(id, f, false);
        } else {
            self.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Fountain(f),
            });
        }
        if self.selection.contains(&id) {
            self.fill_node = Some(last);
        }
    }

    /// With the Transparency tool: gradient node `i` of the selected
    /// object's mask takes a transparency of `pct` % (its grey), as the
    /// node bar and the property bar set it (#2737). A run of changes
    /// while the pointer stays down is one undo step (`begun`).
    pub fn set_mask_node_transparency(&mut self, i: usize, pct: f64, begun: bool) {
        if self.tool != crate::tools::Tool::Transparency {
            return;
        }
        let grey = crate::ui::transparency_docker::transparency_gray(pct.clamp(0.0, 100.0));
        self.set_fountain_node(i, Some(grey), None, None, begun);
    }

    /// The node bar's transparency: uniform transparency of `amount` %
    /// on the selection, as the Properties docker's Transparency amount
    /// sets it (a run of changes is one undo step, #2507).
    pub fn set_object_transparency(&mut self, amount: f64) {
        let settings = crate::effects_ui::TransparencySettings {
            amount: amount.clamp(0.0, 100.0),
            ..Default::default()
        };
        self.patch_transparency(&settings, &[crate::mixed::TransparencyField::Amount]);
    }

    /// A click on object `id` with the Interactive Fill tool: it is
    /// picked. An object with a fill keeps it, its nodes shown for a
    /// gradient, a solid colour kept for the gradient a drag makes
    /// (#2498); only an object without a fill takes the default one (a
    /// light grey when that is none too).
    pub fn fill_tool_click(&mut self, id: ShapeId) {
        // An outline with a gradient is what the tool works on (#6148).
        let filled = self
            .doc()
            .find_shape(id)
            .is_some_and(|s| !matches!(s.fill, Fill::None) || self.outline_fountain_of(s).is_some());
        self.select(vec![id]);
        if filled {
            return;
        }
        let fill = match self.default_fill() {
            Fill::None => Fill::Solid(self.doc().metadata.primary_color_mode.gray(20.0)),
            f => f,
        };
        self.run(Command::SetFill {
            shapes: vec![id],
            fill,
        });
    }

    /// A colour picked from a palette: with Interactive Fill and a colour
    /// node picked, that node takes it; with the Transparency tool and a
    /// node of the gradient transparency picked, that node takes the
    /// colour's grey, its own transparency, and the object's fill stays
    /// (#2827: the object took the colour as its fill); otherwise it
    /// fills the selection. A drop shadow edited with Drop Shadow or
    /// picked on its own takes the colour instead.
    /// A swatch clicked with the Area Fill tool chosen and Options >
    /// Color Palette > the swatches give Area Fill its colours on (#5881):
    /// the colour (`None` the No Color well) becomes the fill, or with
    /// `outline` the outline, of the areas the tool makes next, and the
    /// selection keeps its own. `false` when the click is not the tool's.
    pub fn area_fill_swatch(&mut self, c: Option<tracedraw_core::Color>, outline: bool) -> bool {
        if !self.settings.palette.area_fill_colors
            || self.tool != crate::tools::Tool::AreaFill
            || self.pixel_edit.is_some()
        {
            return false;
        }
        let (mode, color) = if outline {
            (&mut self.area_outline_mode, &mut self.area_outline_color)
        } else {
            (&mut self.area_fill_mode, &mut self.area_fill_color)
        };
        match c {
            Some(c) => {
                *color = c;
                *mode = 1;
            }
            None => *mode = 2,
        }
        true
    }

    pub fn palette_fill(&mut self, c: tracedraw_core::Color) {
        // The image editing mode: the colour the brush paints.
        if let Some(pe) = self.pixel_edit.as_mut() {
            let [r, g, b] = c.to_rgb8();
            pe.opts.color = [r, g, b, 255];
            return;
        }
        use crate::tools::Tool;
        let shadow = match self.tool {
            Tool::Pick => self.picked_shadow(),
            Tool::DropShadow => self.selected_shadow().map(|(id, ..)| id),
            _ => None,
        };
        if let Some(id) = shadow {
            self.set_shadow_color(id, c);
            return;
        }
        if self.tool == crate::tools::Tool::InteractiveFill {
            if let Some((_, i)) = self.selected_fill_node() {
                self.set_fountain_node(i, Some(c), None, None, false);
                return;
            }
        }
        if self.tool == crate::tools::Tool::Transparency {
            if let Some((_, i)) = self.selected_fill_node() {
                let pct = crate::ui::transparency_docker::gray_transparency(c);
                self.set_mask_node_transparency(i, pct, false);
                return;
            }
        }
        self.apply_fill(Fill::Solid(c));
    }

    /// A colour dropped at page point `p` with Interactive Fill: on a
    /// colour node it recolours it; on the fill's line it adds a node of
    /// that colour there. With the Transparency tool the node takes the
    /// colour's grey, its transparency, and the object's fill stays
    /// (#2827). False when it fell on neither.
    pub fn drop_on_fill_line(&mut self, c: tracedraw_core::Color, p: Point) -> bool {
        use crate::tools::Tool;
        let c = match self.tool {
            Tool::InteractiveFill => c,
            Tool::Transparency => crate::ui::transparency_docker::transparency_gray(
                crate::ui::transparency_docker::gray_transparency(c),
            ),
            _ => return false,
        };
        if let Some(i) = self
            .fountain_handle_at(p)
            .and_then(|h| self.fountain_stop_of(h))
        {
            self.set_fountain_node(i, Some(c), None, None, false);
            self.fill_node = Some(i);
            return true;
        }
        let Some(t) = self.fountain_line_at(p) else {
            return false;
        };
        let Some(i) = self.add_fountain_stop(t) else {
            return false;
        };
        self.set_fountain_node(i, Some(c), None, None, true);
        true
    }

    /// Apply a fill to the selection, or make it the default when nothing
    /// is selected.
    pub fn apply_fill_or_default(&mut self, fill: Fill) {
        if self.selection.is_empty() {
            self.request_default_change(crate::defaults::DefaultChange::Fill(fill));
        } else {
            self.apply_fill(fill);
        }
    }
}

/// Whether the node bar shows its own transparency slider: always with
/// the Transparency tool (its bar has no colour button); with a colour
/// node, unless Options asks for the transparency only in the colour
/// button's picker, which holds it too (D#5383).
pub(crate) fn node_bar_own_slider(app: &App, mask: bool) -> bool {
    mask || !app.settings.node_bar_one_transparency
}

/// The groove of the node bar's transparency slider, points.
pub(crate) const NODE_BAR_RAIL: f32 = 70.0;

/// The node bar: under the picked colour node of the selected fill, as
/// the reference program shows it, the node's colour (a swatch that opens
/// the colour picker) and the object's uniform transparency (0 % opaque,
/// 100 % clear; the same value as the Properties docker's, #2507), in a
/// compact bar. A node's own transparency is on the property bar. With
/// the Transparency tool the bar holds the picked mask node's own
/// transparency instead, and no colour (#2737). Hidden while a node is
/// dragged. An edit made while the pointer stays
/// down (a picker or slider drag) is one undo step. The dotted grip at its
/// left drags it off the object; it keeps that offset from its node.
pub fn node_bar(app: &mut App, ui: &mut egui::Ui) {
    use crate::tools::Tool;
    let mask = app.tool == Tool::Transparency;
    if !(app.tool == Tool::InteractiveFill || mask) || !matches!(app.drag, crate::app::Drag::None) {
        return;
    }
    let Some((_, f, b)) = app.selected_fountain() else {
        return;
    };
    let Some(i) = app.fill_node.filter(|i| *i < f.stops.len()) else {
        return;
    };
    let hs = fountain_handles(&f, b);
    let [(_, s), (_, e), _] = hs.as_slice() else {
        return;
    };
    let at = app.view.to_screen(on_line(*s, *e, f.stops[i].pos));
    let id = egui::Id::new("fill_node_bar");
    let down = ui.input(|inp| inp.pointer.any_down());
    let begun = down && ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let mut color = f.stops[i].color;
    // The selected node's own transparency: only that colour of the
    // fill fades, the other nodes and the object stay as they are
    // (#2827; the object's uniform transparency is in the Properties
    // docker and the Transparency tool).
    // With the Transparency tool the node's own transparency, its grey
    // in the mask (#2737: the gradient's nodes had no such bar there).
    let mut transparency = if mask {
        crate::ui::transparency_docker::gray_transparency(color).round()
    } else {
        ((1.0 - f64::from(f.stops[i].opacity)) * 100.0).round()
    };
    let mut changed_color = false;
    let mut changed_opacity = false;
    let own_slider = node_bar_own_slider(app, mask);
    let offset_id = id.with("offset");
    let mut offset = ui.data(|d| d.get_temp::<egui::Vec2>(offset_id).unwrap_or_default());
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(at + egui::vec2(-12.0, 10.0) + offset)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(4, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        offset += crate::ui::color_picker::drag_strip(ui, egui::vec2(8.0, 18.0));
                        // The picker holds the node's transparency too,
                        // under the colour (D#4098).
                        if !mask {
                            let (c, t) = crate::ui::color_picker::color_button_with_transparency(
                                ui,
                                &mut color,
                                &mut transparency,
                            );
                            changed_color = c;
                            changed_opacity |= t;
                        }
                        if !own_slider {
                            return;
                        }
                        ui.label(
                            egui::RichText::new(crate::i18n::tr("toolbar.node_transparency"))
                                .size(11.0),
                        );
                        changed_opacity |= ui
                            .add(
                                crate::ui::Slider::new(&mut transparency, 0.0..=100.0)
                                    .suffix(" %")
                                    .fixed_decimals(0)
                                    // Compact, as the other handles on
                                    // the drawing: in a floating area it
                                    // took the whole 600 points (#2507).
                                    .width(NODE_BAR_RAIL),
                            )
                            .changed();
                    });
                });
        });
    ui.data_mut(|d| d.insert_temp(offset_id, offset));
    if changed_color {
        app.set_fountain_node(i, Some(color), None, None, begun);
        ui.data_mut(|d| d.insert_temp(id, down));
    } else if changed_opacity && mask {
        app.set_mask_node_transparency(i, transparency, begun);
        ui.data_mut(|d| d.insert_temp(id, down));
    } else if changed_opacity {
        app.set_fountain_node(i, None, Some((1.0 - transparency / 100.0) as f32), None, begun);
        ui.data_mut(|d| d.insert_temp(id, down));
    } else if !down {
        ui.data_mut(|d| d.insert_temp(id, false));
    }
}

/// The on-page transparency slider's track, in screen points (#6412).
pub const SLIDER_WIDTH: f32 = 120.0;
/// How far under the selection's box the slider's track lies.
pub const SLIDER_GAP: f32 = 22.0;

impl App {
    /// Options > Display, on-page transparency slider (#6412): with the
    /// Transparency tool and a selection that has no transparency or an
    /// even one (no gradient, pattern or texture mask shown), the slider's
    /// track under the selection (left and right ends, on the screen) and
    /// the amount it shows in percent. None while the option is off.
    pub fn transparency_slider(&self) -> Option<(egui::Pos2, egui::Pos2, f64)> {
        if !self.settings.transparency_slider || self.tool != crate::tools::Tool::Transparency {
            return None;
        }
        if self.selected_fountain().is_some() {
            return None;
        }
        let ts = self.selection_transparency();
        if ts.is_empty() || ts.iter().any(|t| t.kind > 1) {
            return None;
        }
        let amount = ts.iter().find(|t| t.kind == 1).map_or(0.0, |t| t.amount);
        let b = self.selection_bounds()?;
        let bottom = self
            .view
            .to_screen(Point::new(b.x0, b.y0))
            .y
            .max(self.view.to_screen(Point::new(b.x1, b.y1)).y);
        let mid = self.view.to_screen(b.center()).x;
        let y = bottom + SLIDER_GAP;
        let half = SLIDER_WIDTH / 2.0;
        Some((egui::pos2(mid - half, y), egui::pos2(mid + half, y), amount))
    }

    /// The amount the slider gives at screen point `at`: along its track,
    /// 0 at the left end, 100 at the right; None when `at` is not on the
    /// track (within a few points of it) or there is no slider.
    pub fn transparency_slider_at(&self, at: egui::Pos2) -> Option<f64> {
        let (a, b, _) = self.transparency_slider()?;
        let on = at.y >= a.y - 8.0 && at.y <= a.y + 8.0 && at.x >= a.x - 8.0 && at.x <= b.x + 8.0;
        on.then(|| self.transparency_slider_amount(at))
    }

    /// The amount at screen point `at`, held to the track's ends, in
    /// whole percent.
    pub fn transparency_slider_amount(&self, at: egui::Pos2) -> f64 {
        let Some((a, b, _)) = self.transparency_slider() else {
            return 0.0;
        };
        let t = ((at.x - a.x) / (b.x - a.x)).clamp(0.0, 1.0) as f64;
        (t * 100.0).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{document::ShapeKind, Color};

    fn square(app: &mut App) -> ShapeId {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 40.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        id
    }

    fn near(a: Point, b: Point) -> bool {
        (a - b).hypot() < 1e-6
    }

    /// D#5383: the node bar's own transparency slider stays at first; with
    /// the option on it goes for colour nodes (the picker holds it), and
    /// the Transparency tool's bar keeps it.
    #[test]
    fn the_node_bars_own_transparency_slider_goes_only_when_asked() {
        let mut app = App::headless();
        assert!(!app.settings.node_bar_one_transparency, "off at first");
        assert!(node_bar_own_slider(&app, false));
        app.settings.node_bar_one_transparency = true;
        assert!(!node_bar_own_slider(&app, false));
        assert!(node_bar_own_slider(&app, true));
    }

    /// #5881: with the option on and Area Fill chosen, a swatch sets the
    /// tool's fill (a right click its outline, No Color none) and leaves
    /// the selection alone; off, or with another tool, it is not taken.
    #[test]
    fn swatches_give_area_fill_its_colours_when_asked() {
        let mut app = App::headless();
        let red = Color::rgb8(255, 0, 0);
        app.set_tool(crate::tools::Tool::AreaFill);
        assert!(!app.settings.palette.area_fill_colors, "off at first");
        assert!(!app.area_fill_swatch(Some(red), false));
        app.settings.palette.area_fill_colors = true;
        let id = square(&mut app);
        app.set_tool(crate::tools::Tool::AreaFill);
        let before = app.doc().find_shape(id).expect("shape").fill.clone();
        assert!(app.area_fill_swatch(Some(red), false));
        assert_eq!((app.area_fill_mode, app.area_fill_color), (1, red));
        assert!(app.area_fill_swatch(Some(Color::BLACK), true));
        assert_eq!((app.area_outline_mode, app.area_outline_color), (1, Color::BLACK));
        assert!(app.area_fill_swatch(None, false));
        assert_eq!(app.area_fill_mode, 2);
        assert_eq!(app.doc().find_shape(id).expect("shape").fill, before);
        app.set_tool(crate::tools::Tool::Pick);
        assert!(!app.area_fill_swatch(Some(red), false));
    }

    /// #4465: after a gradient is dragged out its end node is chosen, so a
    /// palette click colours that end and the gradient stays.
    #[test]
    fn a_palette_click_after_a_gradient_drag_colours_its_end() {
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::Solid(Color::BLACK));
        app.set_tool(crate::tools::Tool::InteractiveFill);
        app.fill_from_drag(id, Point::new(0.0, 10.0), Point::new(40.0, 10.0));
        app.palette_fill(Color::rgb8(255, 0, 0));
        let Fill::Fountain(f) = &app.doc().find_shape(id).expect("shape").fill else {
            panic!("still a fountain");
        };
        assert_eq!(f.stops.last().unwrap().color.to_rgb8(), [255, 0, 0]);
        assert_eq!(f.stops[0].color.to_rgb8(), [0, 0, 0]);
    }

    /// #3747: Ctrl+click on a palette colour with a fountain node picked
    /// mixes a tenth of the colour into that node; it did nothing.
    #[test]
    fn ctrl_click_on_a_palette_colour_mixes_into_the_picked_node() {
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::Fountain(tracedraw_core::Fountain::two(
            tracedraw_core::FountainKind::Linear,
            Color::WHITE,
            Color::BLACK,
            0.0,
        )));
        app.set_tool(crate::tools::Tool::InteractiveFill);
        app.fill_node = Some(0);
        app.mix_into_fill(Color::rgb8(255, 0, 0));
        let Fill::Fountain(f) = &app.doc().find_shape(id).expect("shape").fill else {
            panic!("still a fountain");
        };
        let want = crate::ui::palette::mix(Color::WHITE, Color::rgb8(255, 0, 0), 0.1);
        assert_eq!(f.stops[0].color.to_rgb8(), want.to_rgb8());
        assert_eq!(
            f.stops[1].color.to_rgb8(),
            [0, 0, 0],
            "the other node stays"
        );
    }

    /// #2827: with the Transparency tool and a node of the gradient
    /// transparency picked, a palette colour gives that node the colour's
    /// grey (white opaque, black clear); the other node and the object's
    /// fill stay. The whole object took the colour as its fill.
    #[test]
    fn a_palette_colour_on_a_mask_node_sets_that_node_only() {
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::Solid(Color::cmyk_pct(0.0, 100.0, 100.0, 0.0)));
        let settings = crate::effects_ui::TransparencySettings {
            kind: 1,
            mask: Fill::Fountain(tracedraw_core::Fountain::two(
                tracedraw_core::FountainKind::Linear,
                Color::WHITE,
                Color::WHITE,
                0.0,
            )),
            ..Default::default()
        };
        app.patch_transparency(&settings, &[crate::mixed::TransparencyField::Mask]);
        app.set_tool(crate::tools::Tool::Transparency);
        app.fill_node = Some(1);
        let fill = app.doc().find_shape(id).expect("shape").fill.clone();
        app.palette_fill(Color::BLACK);
        let (_, f, _) = app.selected_fountain().expect("the mask");
        let t = |i: usize| crate::ui::transparency_docker::gray_transparency(f.stops[i].color);
        assert!(
            (t(1) - 100.0).abs() < 0.5,
            "the picked node is clear: {}",
            t(1)
        );
        assert!(t(0).abs() < 0.5, "the other node stays opaque: {}", t(0));
        assert_eq!(app.doc().find_shape(id).expect("shape").fill, fill);
        // A colour dropped on the start node: that node takes its grey.
        let (_, f, b) = app.selected_fountain().expect("the mask");
        let start = fountain_handles(&f, b)[0].1;
        assert!(app.drop_on_fill_line(Color::cmyk_pct(0.0, 0.0, 0.0, 50.0), start));
        let (_, f, _) = app.selected_fountain().expect("the mask");
        let t0 = crate::ui::transparency_docker::gray_transparency(f.stops[0].color);
        assert!(t0 > 20.0 && t0 < 80.0, "{t0}");
        assert_eq!(app.doc().find_shape(id).expect("shape").fill, fill);
    }

    /// With the Transparency tool a gradient mask's picked node takes a
    /// transparency, its grey in the mask, in one undo step for a run of
    /// changes; the fill stays as it was (#2737).
    #[test]
    fn a_mask_node_takes_a_transparency() {
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::Solid(Color::BLACK));
        let settings = crate::effects_ui::TransparencySettings {
            kind: 1,
            mask: Fill::Fountain(tracedraw_core::Fountain::two(
                tracedraw_core::FountainKind::Radial,
                Color::WHITE,
                Color::BLACK,
                0.0,
            )),
            ..Default::default()
        };
        app.patch_transparency(&settings, &[crate::mixed::TransparencyField::Mask]);
        app.set_tool(crate::tools::Tool::Transparency);
        let depth = app.engine.history_labels().0.len();
        app.set_mask_node_transparency(0, 40.0, false);
        app.set_mask_node_transparency(0, 75.0, true);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let (_, f, _) = app.selected_fountain().expect("the mask");
        let t = crate::ui::transparency_docker::gray_transparency(f.stops[0].color);
        assert!((t - 75.0).abs() < 0.5, "{t}");
        let t = crate::ui::transparency_docker::gray_transparency(f.stops[1].color);
        assert!((t - 100.0).abs() < 0.5, "the other node stays: {t}");
        let s = app.doc().find_shape(id).expect("shape");
        assert_eq!(s.fill, Fill::Solid(Color::BLACK));
        // Other tools leave the mask alone.
        app.set_tool(crate::tools::Tool::Pick);
        app.set_mask_node_transparency(0, 10.0, false);
        app.set_tool(crate::tools::Tool::Transparency);
        let (_, f, _) = app.selected_fountain().expect("the mask");
        let t = crate::ui::transparency_docker::gray_transparency(f.stops[0].color);
        assert!((t - 75.0).abs() < 0.5, "{t}");
    }

    /// A linear fill shows its start, end and skew handle; the end turns
    /// the axis with the skew handle, the start carries the skew handle;
    /// a drag is one undo step (#330).
    #[test]
    fn linear_nodes_move_as_the_reference_moves_them() {
        let mut app = App::headless();
        square(&mut app);
        app.apply_fill(Fill::linear(Color::BLACK, Color::WHITE, 0.0));
        let (_, f, b) = app.selected_fountain().expect("fountain");
        let hs = fountain_handles(&f, b);
        assert_eq!(hs.len(), 3);
        assert!(near(hs[0].1, Point::new(0.0, 10.0)), "{hs:?}");
        assert!(near(hs[1].1, Point::new(40.0, 10.0)));
        // Drag the end node straight up (two steps of one drag).
        let depth = app.engine.history_labels().0.len();
        app.drag_fountain_handle(FountainHandle::End, Point::new(0.0, 20.0), false);
        app.drag_fountain_handle(FountainHandle::End, Point::new(0.0, 30.0), true);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let (_, f, b) = app.selected_fountain().expect("fountain");
        assert!((f.angle - 90.0).abs() < 1e-6, "{}", f.angle);
        let hs = fountain_handles(&f, b);
        assert!(near(hs[1].1, Point::new(0.0, 30.0)), "{hs:?}");
        // The skew handle turned with the axis: square to it still.
        let axis = hs[1].1 - hs[0].1;
        let skew = hs[2].1 - hs[0].1;
        assert!(axis.dot(skew).abs() < 1e-6, "{axis:?} {skew:?}");
        // The start moves on its own, carrying the skew handle.
        app.drag_fountain_handle(FountainHandle::Start, Point::new(10.0, 10.0), false);
        let (_, f, b) = app.selected_fountain().expect("fountain");
        let hs2 = fountain_handles(&f, b);
        assert!(near(hs2[0].1, Point::new(10.0, 10.0)));
        assert!(near(hs2[1].1, hs[1].1));
        assert!(((hs2[2].1 - hs2[0].1) - skew).hypot() < 1e-6, "{hs2:?}");
        assert_eq!(
            app.fountain_handle_at(Point::new(0.0, 30.0)),
            Some(FountainHandle::End)
        );
        assert_eq!(app.fountain_handle_at(Point::new(35.0, 2.0)), None);
    }

    /// The Transparency tool: a drag gives a linear mask from where it
    /// began to where it ended, and its nodes are edited as a fill's,
    /// the midpoint slider included; the fill is left alone (#448).
    #[test]
    fn the_transparency_mask_has_nodes_and_a_midpoint() {
        let mut app = App::headless();
        let id = square(&mut app);
        let fill = app.doc().find_shape(id).expect("square").fill.clone();
        app.tool = crate::tools::Tool::Transparency;
        let (from, to) = (Point::new(10.0, 20.0), Point::new(30.0, 20.0));
        app.transparency_from_drag_on(&[id], from, to);
        let (_, f, b) = app.selected_fountain().expect("a gradient mask");
        assert_eq!(f.kind, FountainKind::Linear);
        let hs = fountain_handles(&f, b);
        assert!(near(hs[0].1, from) && near(hs[1].1, to), "{hs:?}");
        assert_eq!(app.doc().find_shape(id).expect("square").opacity, 1.0);
        // The midpoint slider sits halfway; dragged to a quarter, the
        // blend's middle moves there.
        let mid = on_line(from, to, 0.5);
        assert_eq!(app.fountain_handle_at(mid), Some(FountainHandle::Mid(0)));
        app.drag_fountain_handle(FountainHandle::Mid(0), on_line(from, to, 0.25), false);
        app.drag_fountain_handle(FountainHandle::Mid(0), on_line(from, to, 0.3), true);
        let (_, f, _) = app.selected_fountain().expect("mask");
        assert!((f.stops[0].mid - 0.3).abs() < 1e-6, "{}", f.stops[0].mid);
        assert_eq!(app.engine.undo_label(), Some("Transparency"));
        // A node added on the line, then the fill untouched.
        assert!(app.add_fountain_stop(0.7).is_some());
        assert_eq!(app.selected_fountain().expect("mask").1.stops.len(), 3);
        assert_eq!(app.doc().find_shape(id).expect("square").fill, fill);
    }

    /// The Transparency tool's Uniform way: the selected object becomes
    /// evenly transparent by the bar's amount, a gradient mask it had is
    /// replaced, and its fill is left alone.
    #[test]
    fn the_uniform_way_makes_the_whole_object_evenly_transparent() {
        let mut app = App::headless();
        let id = square(&mut app);
        let fill = app.doc().find_shape(id).expect("square").fill.clone();
        app.tool = crate::tools::Tool::Transparency;
        app.transparency_from_drag_on(&[id], Point::new(10.0, 20.0), Point::new(30.0, 20.0));
        assert!(app.selected_fountain().is_some());
        app.transparency_uniform_mode = true;
        app.transparency_default.amount = 30.0;
        app.select(vec![id]);
        app.tool_uniform_transparency();
        let t = app.selection_transparency();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].kind, 1, "uniform");
        assert!(t[0].mask.is_none());
        assert!((t[0].amount - 30.0).abs() < 1e-9, "{}", t[0].amount);
        assert!(app.selected_fountain().is_none());
        assert_eq!(app.doc().find_shape(id).expect("square").fill, fill);
        // A new amount on the bar and another click: the new amount.
        app.transparency_default.amount = 70.0;
        app.tool_uniform_transparency();
        assert!((app.selection_transparency()[0].amount - 70.0).abs() < 1e-9);
    }

    /// The toolbox's Transparency flyout: Uniform Transparency is the
    /// Transparency tool in its Uniform way, and the button shows the way
    /// chosen, from the flyout or the bar.
    #[test]
    fn the_transparency_flyout_picks_the_tools_way() {
        use crate::tools::Tool;
        let mut app = App::headless();
        app.choose_tool(Tool::UniformTransparency);
        assert_eq!(app.tool, Tool::Transparency);
        assert!(app.transparency_uniform_mode);
        assert_eq!(app.toolbox_tool(), Tool::UniformTransparency);
        app.choose_tool(Tool::Transparency);
        assert!(!app.transparency_uniform_mode);
        assert_eq!(app.toolbox_tool(), Tool::Transparency);
        app.set_transparency_way(true);
        app.choose_tool(Tool::Pick);
        let gi = crate::tools::GROUPS
            .iter()
            .position(|g| g.tools.contains(&Tool::Transparency))
            .expect("group");
        assert_eq!(app.toolbox_last[gi], Tool::UniformTransparency);
    }

    /// A transparency made radial on the bar is clear at its centre and
    /// opaque at its edge, its centre node black (#2377); dragging its end
    /// node sizes it as a circle still (the skew node keeps the ratio);
    /// Ctrl or Shift on the end node turns the line in steps of the
    /// constrain angle (#2373).
    #[test]
    fn a_radial_transparency_is_clear_at_the_centre_and_its_end_node_constrains() {
        use crate::mixed::TransparencyField as F;
        let mut app = App::headless();
        let id = square(&mut app);
        app.tool = crate::tools::Tool::Transparency;
        app.transparency_from_drag_on(&[id], Point::new(10.0, 20.0), Point::new(30.0, 20.0));
        let kind_to = |app: &mut App, k: FountainKind| {
            let (mut set, ..) = crate::ui::toolbar::transparency_state(app);
            let Fill::Fountain(f) = &mut set.mask else {
                panic!("a gradient mask");
            };
            crate::mixed::set_mask_kind(f, k);
            app.transparency_default = set.clone();
            app.patch_transparency(&set, &[F::MaskKind]);
            app.selected_fountain().expect("mask").1
        };
        let f = kind_to(&mut app, FountainKind::Radial);
        assert_eq!(f.kind, FountainKind::Radial);
        // The first stop is the centre: black, all clear; the edge white.
        assert_eq!(
            (f.stops[0].color, f.stops[1].color),
            (Color::BLACK, Color::WHITE)
        );
        assert_eq!(
            crate::ui::transparency_docker::gray_transparency(f.stops[0].color),
            100.0
        );
        assert!(crate::ui::transparency_docker::gray_transparency(f.stops[1].color) < 1e-9);
        // Back to linear: opaque at the start again; stops set by hand
        // are kept.
        let f = kind_to(&mut app, FountainKind::Linear);
        assert_eq!(
            (f.stops[0].color, f.stops[1].color),
            (Color::WHITE, Color::BLACK)
        );
        let f = kind_to(&mut app, FountainKind::Radial);
        assert_eq!(f.stops[0].color, Color::BLACK);

        // The end node dragged out: a circle stays a circle.
        let ratio = |app: &App| {
            let (_, f, b) = app.selected_fountain().expect("mask");
            let hs = fountain_handles(&f, b);
            (hs[2].1 - hs[0].1).hypot() / (hs[1].1 - hs[0].1).hypot()
        };
        let before = ratio(&app);
        let (_, f, b) = app.selected_fountain().expect("mask");
        let hs = fountain_handles(&f, b);
        let (centre, end) = (hs[0].1, hs[1].1);
        app.drag_fountain_handle(FountainHandle::End, centre + (end - centre) * 1.5, false);
        assert!(
            (ratio(&app) - before).abs() < 1e-6,
            "{} {before}",
            ratio(&app)
        );

        // Held with the constrain key, 5 degrees off comes back level.
        let (_, f, b) = app.selected_fountain().expect("mask");
        let hs = fountain_handles(&f, b);
        let (centre, end) = (hs[0].1, hs[1].1);
        assert!(app.begin_fountain_drag(end, end));
        let r = (end - centre).hypot();
        let a = 5f64.to_radians();
        assert!(app.fountain_drag_to(centre + Vec2::new(a.cos(), a.sin()) * r, true));
        let (_, f, b) = app.selected_fountain().expect("mask");
        let hs = fountain_handles(&f, b);
        assert!((hs[1].1.y - centre.y).abs() < 1e-6, "{hs:?}");
        assert!(hs[1].1.x > centre.x);
        app.end_drag();
    }

    #[test]
    fn shaped_fountains_have_no_handles() {
        let f = Fountain::two(FountainKind::Shaped, Color::BLACK, Color::WHITE, 0.0);
        assert!(fountain_handles(&f, Rect::new(0.0, 0.0, 40.0, 20.0)).is_empty());
    }

    /// The centre of an elliptical fill moves the whole fill.
    #[test]
    fn the_centre_of_a_radial_fill_moves_it_whole() {
        let mut app = App::headless();
        square(&mut app);
        app.apply_fill(Fill::radial(Color::BLACK, Color::WHITE));
        let (_, f, b) = app.selected_fountain().expect("fountain");
        let before = fountain_handles(&f, b);
        app.drag_fountain_handle(FountainHandle::Start, Point::new(30.0, 15.0), false);
        let (_, f, b) = app.selected_fountain().expect("fountain");
        let after = fountain_handles(&f, b);
        let d = Point::new(30.0, 15.0) - before[0].1;
        for (a, z) in before.iter().zip(&after) {
            assert!(near(z.1, a.1 + d), "{a:?} {z:?}");
        }
        // The offset follows for the formats that know only that.
        assert!((f.offset.x - 0.5).abs() < 1e-9 && (f.offset.y - 0.5).abs() < 1e-9);
    }

    /// #6148: on a line whose outline has a gradient, Interactive Fill
    /// works on that gradient: its nodes are the outline's, a node added
    /// and coloured goes on the outline (it went on the line's hidden
    /// fill, so nothing changed), a drag moves the outline's gradient,
    /// and the fill is left alone. A filled object keeps the tool on its
    /// fill.
    #[test]
    fn a_lines_outline_gradient_takes_the_tools_nodes() {
        let mut app = App::headless();
        let mut path = tracedraw_core::BezPath::new();
        path.move_to((0.0, 0.0));
        path.curve_to((20.0, 0.0), (20.0, 40.0), (0.0, 40.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path,
                closed: false,
            })
            .expect("line");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::None,
        });
        let mut stroke = tracedraw_core::Stroke::new(Color::BLACK, 1.0);
        stroke.fill = Some(Box::new(Fill::Fountain(Fountain::two(
            FountainKind::Linear,
            Color::rgb8(120, 200, 80),
            Color::rgb8(200, 240, 0),
            0.0,
        ))));
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(stroke),
        });
        app.tool = crate::tools::Tool::InteractiveFill;
        app.fill_tool_click(id);
        let outline = |app: &App| match app
            .doc()
            .find_shape(id)
            .and_then(|s| s.stroke.as_ref()?.fill.as_deref().cloned())
        {
            Some(Fill::Fountain(f)) => f,
            other => panic!("an outline gradient: {other:?}"),
        };
        let fill = |app: &App| app.doc().find_shape(id).map(|s| s.fill.clone());
        assert_eq!(fill(&app), Some(Fill::None), "a click gives no fill");
        let (_, f, _) = app.selected_fountain().expect("the outline's gradient");
        assert_eq!(f, outline(&app));
        let dark = Color::rgb8(40, 60, 20);
        let i = app.add_fountain_stop(0.5).expect("a node");
        app.set_fountain_node(i, Some(dark), None, None, false);
        assert_eq!(outline(&app).stops.len(), 3);
        assert_eq!(outline(&app).stops[i].color, dark);
        assert_eq!(fill(&app), Some(Fill::None));
        // A drag lays the outline's gradient along it, its nodes kept.
        app.fill_from_drag(id, Point::new(0.0, 0.0), Point::new(0.0, 40.0));
        let f = outline(&app);
        assert_eq!((f.stops.len(), f.stops[i].color), (3, dark));
        assert_eq!(fill(&app), Some(Fill::None));
        assert_eq!(app.engine.undo_label(), Some("Outline"));
        // A filled square: the tool stays on its fill.
        let sq = square(&mut app);
        app.run(Command::SetFill {
            shapes: vec![sq],
            fill: Fill::radial(Color::rgb8(200, 0, 0), Color::WHITE),
        });
        let mut stroke = tracedraw_core::Stroke::new(Color::BLACK, 1.0);
        stroke.fill = Some(Box::new(Fill::radial(Color::BLACK, Color::WHITE)));
        app.run(Command::SetStroke {
            shapes: vec![sq],
            stroke: Some(stroke),
        });
        app.select(vec![sq]);
        let (_, f, _) = app.selected_fountain().expect("the fill");
        assert_eq!(f.first_color(), Color::rgb8(200, 0, 0));
    }

    /// A drag across the object puts the start and the end where the drag
    /// began and ended, keeping a fountain's kind and colours.
    #[test]
    fn a_drag_puts_the_nodes_where_it_began_and_ended() {
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::radial(Color::rgb8(200, 0, 0), Color::WHITE));
        app.fill_from_drag(id, Point::new(5.0, 5.0), Point::new(15.0, 5.0));
        let (_, f, b) = app.selected_fountain().expect("fountain");
        assert_eq!(f.kind, FountainKind::Radial);
        assert_eq!(f.first_color(), Color::rgb8(200, 0, 0));
        let hs = fountain_handles(&f, b);
        assert!(near(hs[0].1, Point::new(5.0, 5.0)) && near(hs[1].1, Point::new(15.0, 5.0)));
        assert!(near(hs[2].1, Point::new(5.0, 15.0)), "{hs:?}");
    }

    /// #2498: Interactive Fill on an object filled red keeps the red: a
    /// click leaves the fill as it is (it turned to the default black),
    /// and a drag starts the gradient at red, not at the default colour.
    #[test]
    fn interactive_fill_starts_from_the_objects_colour() {
        let red = Color::rgb8(255, 0, 0);
        let mut app = App::headless();
        let id = square(&mut app);
        app.apply_fill(Fill::Solid(red));
        app.fill_tool_click(id);
        let fill = |app: &App| app.doc().find_shape(id).map(|s| s.fill.clone());
        assert_eq!(fill(&app), Some(Fill::Solid(red)));
        app.fill_from_drag(id, Point::new(5.0, 5.0), Point::new(35.0, 5.0));
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.first_color(), red);
        // An object without a fill takes the default one on a click.
        app.apply_fill(Fill::None);
        app.fill_tool_click(id);
        assert!(!matches!(fill(&app), Some(Fill::None)));
    }

    /// In an RGB drawing a gradient dragged on an object without a fill
    /// starts at RGB black, and a click gives it an RGB grey; a CMYK
    /// drawing keeps 100 % K and K 20 (#3006).
    #[test]
    fn interactive_fill_colours_follow_the_drawing_colour_mode() {
        use tracedraw_core::document::PrimaryColorMode;
        for (mode, model) in [
            (PrimaryColorMode::Rgb, "RGB"),
            (PrimaryColorMode::Cmyk, "CMYK"),
        ] {
            let mut app = App::headless();
            let mut metadata = app.doc().metadata.clone();
            metadata.primary_color_mode = mode;
            app.run(Command::SetMetadata { metadata });
            let id = square(&mut app);
            app.apply_fill(Fill::None);
            app.fill_from_drag(id, Point::new(5.0, 5.0), Point::new(35.0, 5.0));
            let (_, f, _) = app.selected_fountain().expect("fountain");
            assert_eq!(f.first_color(), mode.black(), "{model}");
            assert_eq!(f.first_color().model_name(), model);
            app.apply_fill(Fill::None);
            app.fill_tool_click(id);
            let fill = app.doc().find_shape(id).map(|s| s.fill.clone());
            if let Some(Fill::Solid(c)) = fill {
                assert_eq!(c.model_name(), model, "{c:?}");
            }
        }
    }

    #[test]
    fn colour_nodes_are_added_moved_and_removed() {
        let mut app = App::headless();
        square(&mut app);
        app.apply_fill(Fill::linear(Color::BLACK, Color::WHITE, 0.0));
        // Double click half way along the line: a grey node, picked.
        assert_eq!(app.fountain_line_at(Point::new(20.0, 10.0)), Some(0.5));
        assert_eq!(app.add_fountain_stop(0.5), Some(1));
        assert_eq!(app.fill_node, Some(1));
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.stops.len(), 3);
        assert!((120..=135).contains(&f.stops[1].color.to_rgb8()[0]));
        assert_eq!(
            app.fountain_handle_at(Point::new(20.0, 10.0)),
            Some(FountainHandle::Stop(1))
        );
        // Not twice at one place.
        assert_eq!(app.add_fountain_stop(0.5), None);
        // Dragged along the line, kept between its neighbours.
        app.drag_fountain_handle(FountainHandle::Stop(1), Point::new(30.0, 12.0), false);
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert!((f.stops[1].pos - 0.75).abs() < 1e-9, "{:?}", f.stops);
        app.drag_fountain_handle(FountainHandle::Stop(1), Point::new(90.0, 10.0), true);
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert!(f.stops[1].pos < 1.0 && f.stops[1].pos > 0.99);
        // The midpoint slider of the first blend, at its middle.
        let mids = midpoint_params(&f);
        assert_eq!(mids.len(), 2);
        let m0 = on_line(Point::new(0.0, 10.0), Point::new(40.0, 10.0), mids[0].1);
        assert_eq!(app.fountain_handle_at(m0), Some(FountainHandle::Mid(0)));
        let a = f.stops[1].pos;
        app.drag_fountain_handle(FountainHandle::Mid(0), Point::new(10.0, 10.0), false);
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert!((f.stops[0].mid - 0.25 / a).abs() < 1e-9, "{:?}", f.stops[0]);
        // Removed with a double click; the ends stay.
        assert!(!app.remove_fountain_stop(0));
        assert!(app.remove_fountain_stop(1));
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.stops.len(), 2);
        assert_eq!(app.fill_node, None);
    }

    #[test]
    fn a_picked_node_takes_colours_and_transparency() {
        let mut app = App::headless();
        square(&mut app);
        app.tool = crate::tools::Tool::InteractiveFill;
        app.apply_fill(Fill::linear(Color::BLACK, Color::WHITE, 0.0));
        let red = Color::rgb8(255, 0, 0);
        // No node picked: a palette colour fills the object.
        app.palette_fill(red);
        assert!(app.selected_fountain().is_none());
        app.undo();
        // The end picked: a palette colour goes to it.
        app.fill_node = app.fountain_stop_of(FountainHandle::End);
        assert_eq!(app.fill_node, Some(1));
        app.palette_fill(red);
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.last_color(), red);
        assert_eq!(f.first_color(), Color::BLACK);
        app.set_fountain_node(1, None, Some(0.4), None, false);
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert!((f.stops[1].opacity - 0.4).abs() < 1e-6);
        // A colour dropped on the line adds a node of it, one undo step.
        let blue = Color::rgb8(0, 0, 255);
        assert!(app.drop_on_fill_line(blue, Point::new(10.0, 10.0)));
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.stops.len(), 3);
        assert_eq!(f.stops[1].color, blue);
        assert!((f.stops[1].pos - 0.25).abs() < 1e-9);
        app.undo();
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.stops.len(), 2);
        // Dropped on a node, it recolours it.
        assert!(app.drop_on_fill_line(blue, Point::new(0.0, 10.0)));
        let (_, f, _) = app.selected_fountain().expect("fountain");
        assert_eq!(f.first_color(), blue);
    }
}
