//! Box Maker: the flat panels of a box with finger joints, for cutting
//! from sheet material with a laser or a CNC router.
//!
//! The box is `W` wide (x), `D` deep (y) and `H` high (z), outside
//! sizes; with inside sizes `W = width + 2t`, `D = depth + 2t` and
//! `H = height + 2t` (`+ t` with an open top), `t` the material's
//! thickness. The panels are the bottom and the top (`W x D`), the front
//! and the back (`W x H`) and the left and right sides (`D x H`); an
//! open box has no top.
//!
//! Every edge where two panels meet is a joint. Its length `L` less the
//! corners at its ends (`t` where a third panel meets it, 0 at an open
//! top) is split into `n` equal stretches, `n` odd and at least 3, as
//! many as fit the finger width (`floor((L - corners) / finger)`, one
//! less when even). One panel of the joint, the owner, keeps its
//! material to the edge on the even stretches and on the corners; the
//! other keeps it on the odd stretches and is cut back by `t` elsewhere,
//! so every finger of one panel fills a slot of the other. The front and
//! the back own their joints with the sides, and the four walls own
//! their joints with the bottom and the top, so each corner of the box
//! belongs to the front or the back.
//!
//! The panels are laid out from a corner with a gap between them: the
//! front, the back, the left and the right side in a row, the bottom and
//! the top in a row above, the dividers in a row above those.
//!
//! Fitting (#4758): Play makes every finger narrower by `play` (half on
//! each side), so each slot is that much wider than the finger it takes;
//! Burn grows every outline outward by `burn` (half the beam's or the
//! bit's kerf), so the parts come out at their size after the cut.
//! Inside corners can be relieved for a round router bit (#4757): a
//! dog-bone is a half circle of the bit's radius `r` centred `r` from
//! the corner along its bisector, out into the opening, so the circle
//! passes through the corner and meets both edges `r * sqrt(2)` from it;
//! a T-bone is a half circle centred `r` from the corner along the
//! joint's side wall, cutting `2 r` along that wall into the finger's
//! side, hidden in the mating panel's thickness.
//!
//! Dividers (#4758) stand inside the box on its bottom, as tall as the
//! inside: dividers across the width run front to back (the inside
//! depth less the play), dividers across the depth run side to side, at
//! equal spaces. Where they cross they are halved into each other: the
//! ones across the width slotted from the top, the others from the
//! bottom, half the height each, the slots a thickness plus the play
//! wide. With divider tabs on, each divider ends in a tab a thickness
//! long over the middle third of its height, and the walls it meets get
//! a hole for it, the tab's size plus the play (less twice the burn, as
//! every hole).

use crate::cut::{fin, polygon_path};
use tracedraw_core::geometry::{BezPath, Point};

/// Whether the sizes given are the box's outside or inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Sizes {
    #[default]
    Outside,
    Inside,
}

/// How the inside corners of the joints are relieved for a round bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Relief {
    /// Square inside corners (a laser, or a bit small enough).
    #[default]
    None,
    /// A half circle out along the corner's bisector.
    DogBone,
    /// A half circle along the joint's side wall.
    TBone,
}

/// Settings of [`panels`], lengths in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BoxSpec {
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    pub thickness: f64,
    /// The width of a finger the joints aim for.
    pub finger: f64,
    pub sizes: Sizes,
    pub open_top: bool,
    /// Between the panels laid out.
    pub gap: f64,
    /// Every outline grown outward by this much (half the kerf).
    pub burn: f64,
    /// Every finger this much narrower than its slot.
    pub play: f64,
    /// How the inside corners are relieved, and the bit's diameter.
    pub relief: Relief,
    pub tool: f64,
    /// Dividers across the width (running front to back) and across the
    /// depth (running side to side).
    pub dividers_x: u32,
    pub dividers_y: u32,
    /// The dividers end in tabs through holes in the walls, which hold
    /// them in place; off, they stand free between the walls.
    pub divider_tabs: bool,
}

impl Default for BoxSpec {
    fn default() -> Self {
        BoxSpec {
            width: 200.0,
            depth: 150.0,
            height: 100.0,
            thickness: 6.0,
            finger: 20.0,
            sizes: Sizes::Outside,
            open_top: false,
            gap: 5.0,
            burn: 0.0,
            play: 0.0,
            relief: Relief::None,
            tool: 3.175,
            dividers_x: 0,
            dividers_y: 0,
            divider_tabs: false,
        }
    }
}

pub const SIZE_RANGE: (f64, f64) = (1.0, 10_000.0);
pub const THICKNESS_RANGE: (f64, f64) = (0.1, 100.0);
pub const FINGER_RANGE: (f64, f64) = (0.5, 1000.0);
pub const GAP_RANGE: (f64, f64) = (0.0, 1000.0);
pub const BURN_RANGE: (f64, f64) = (0.0, 5.0);
pub const PLAY_RANGE: (f64, f64) = (0.0, 5.0);
pub const TOOL_RANGE: (f64, f64) = (0.1, 50.0);
/// The most dividers each way.
pub const MAX_DIVIDERS: u32 = 20;

/// The most stretches one joint is split into.
pub const MAX_FINGERS: usize = 999;

/// Why no box could be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxError {
    /// A side is shorter than four thicknesses.
    TooSmall,
}

/// The panels of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Front,
    Back,
    Left,
    Right,
    Bottom,
    Top,
    /// A divider across the width, running front to back.
    DividerX,
    /// A divider across the depth, running side to side.
    DividerY,
}

/// What one side of a panel is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    /// Straight, the material to the edge (an open top).
    Flat,
    Joint(Joint),
}

/// One side of a joint, along the side's own direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint {
    pub len: f64,
    /// The corners at the start and the end of the side.
    pub c0: f64,
    pub c1: f64,
    /// Stretches between the corners (odd).
    pub n: usize,
    /// This panel keeps the even stretches and the corners.
    pub owner: bool,
}

impl Joint {
    /// The stretches along the side: from, to, and whether the material
    /// reaches the edge there.
    pub fn profile(&self) -> Vec<(f64, f64, bool)> {
        let n = self.n.max(1);
        let s = (self.len - self.c0 - self.c1) / n as f64;
        (0..n)
            .map(|k| {
                let a = if k == 0 { 0.0 } else { self.c0 + k as f64 * s };
                let b = if k + 1 == n {
                    self.len
                } else {
                    self.c0 + (k + 1) as f64 * s
                };
                (a, b, (k % 2 == 0) == self.owner)
            })
            .collect()
    }
}

impl Edge {
    /// The stretches along a side `len` long: from, to and how far the
    /// edge is cut back.
    fn steps(&self, len: f64, t: f64) -> Vec<(f64, f64, f64)> {
        match self {
            Edge::Flat => vec![(0.0, len, 0.0)],
            Edge::Joint(j) => j
                .profile()
                .into_iter()
                .map(|(a, b, out)| (a, b, if out { 0.0 } else { t }))
                .collect(),
        }
    }
}

/// One panel: its kind, its size and its outline (counter-clockwise,
/// from its own bottom-left corner).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub kind: PanelKind,
    pub width: f64,
    pub height: f64,
    /// The bottom, right, top and left sides.
    pub edges: [Edge; 4],
    /// The outline as designed: the fingers at their size, square inside
    /// corners.
    pub outline: Vec<Point>,
    /// What is cut: the outline with the play, the burn and the corner
    /// relief, in the panel's own space, then the holes.
    pub path: BezPath,
    /// Holes for the dividers' tabs, as designed (play included).
    pub holes: Vec<[Point; 2]>,
}

impl BoxSpec {
    /// The settings with every value finite and in its range.
    pub fn clamped(&self) -> BoxSpec {
        let d = BoxSpec::default();
        let c = |v: f64, fallback: f64, r: (f64, f64)| fin(v, fallback).clamp(r.0, r.1);
        BoxSpec {
            width: c(self.width, d.width, SIZE_RANGE),
            depth: c(self.depth, d.depth, SIZE_RANGE),
            height: c(self.height, d.height, SIZE_RANGE),
            thickness: c(self.thickness, d.thickness, THICKNESS_RANGE),
            finger: c(self.finger, d.finger, FINGER_RANGE),
            gap: c(self.gap, d.gap, GAP_RANGE),
            burn: c(self.burn, d.burn, BURN_RANGE),
            play: c(self.play, d.play, PLAY_RANGE),
            tool: c(self.tool, d.tool, TOOL_RANGE),
            dividers_x: self.dividers_x.min(MAX_DIVIDERS),
            dividers_y: self.dividers_y.min(MAX_DIVIDERS),
            ..*self
        }
    }

    /// The outside width, depth and height.
    pub fn outside(&self) -> (f64, f64, f64) {
        let s = self.clamped();
        let t = s.thickness;
        match s.sizes {
            Sizes::Outside => (s.width, s.depth, s.height),
            Sizes::Inside => (
                s.width + 2.0 * t,
                s.depth + 2.0 * t,
                s.height + if s.open_top { t } else { 2.0 * t },
            ),
        }
    }
}

/// The number of stretches a joint of `inner` between its corners gets.
fn stretches(inner: f64, finger: f64) -> usize {
    let m = (inner / finger).floor();
    let m = if m.is_finite() && m > 0.0 {
        m.min(MAX_FINGERS as f64) as usize
    } else {
        0
    };
    let m = if m % 2 == 0 { m.saturating_sub(1) } else { m };
    m.max(3)
}

/// The point `along` a panel side and `depth` in from it, in the panel's
/// own space: sides 0 to 3 are the bottom (left to right), the right
/// (upwards), the top (right to left) and the left (downwards).
pub fn side_point(w: f64, h: f64, side: usize, along: f64, depth: f64) -> Point {
    match side % 4 {
        0 => Point::new(along, depth),
        1 => Point::new(w - depth, along),
        2 => Point::new(w - along, h - depth),
        _ => Point::new(depth, h - along),
    }
}

/// The stretches of a side with every finger `play` narrower: each
/// step between a finger (cut back 0) and a slot moves `play / 2` into
/// the finger, never past the stretches' ends.
fn with_play(steps: Vec<(f64, f64, f64)>, play: f64) -> Vec<(f64, f64, f64)> {
    if play <= 0.0 || steps.len() < 2 {
        return steps;
    }
    let mut out = steps.clone();
    for k in 0..steps.len() - 1 {
        let (a, b) = (steps[k], steps[k + 1]);
        if (a.2 - b.2).abs() < 1e-12 {
            continue;
        }
        let shift = if a.2 < b.2 { -play / 2.0 } else { play / 2.0 };
        let lo = a.0 + (a.1 - a.0) * 0.1;
        let hi = b.1 - (b.1 - b.0) * 0.1;
        let x = (a.1 + shift).clamp(lo.min(hi), hi.max(lo));
        out[k].1 = x;
        out[k + 1].0 = x;
    }
    out
}

/// The outline of a `w` x `h` panel with these sides.
fn outline(w: f64, h: f64, t: f64, edges: &[Edge; 4]) -> Vec<Point> {
    outline_with(w, h, t, edges, 0.0)
}

/// [`outline`] with every finger `play` narrower.
fn outline_with(w: f64, h: f64, t: f64, edges: &[Edge; 4], play: f64) -> Vec<Point> {
    let lens = [w, h, w, h];
    let steps: Vec<Vec<(f64, f64, f64)>> = edges
        .iter()
        .zip(lens)
        .map(|(e, l)| with_play(e.steps(l, t), play))
        .collect();
    let first = |k: usize| steps[k].first().map_or(0.0, |s| s.2);
    let last = |k: usize| steps[k].last().map_or(0.0, |s| s.2);
    let mut pts: Vec<Point> = Vec::new();
    for k in 0..4 {
        let (prev, next) = ((k + 3) % 4, (k + 1) % 4);
        let side = &steps[k];
        let mut add = |along: f64, depth: f64| {
            let p = side_point(w, h, k, along, depth);
            if pts.last().is_none_or(|q| (*q - p).hypot() > 1e-9) {
                pts.push(p);
            }
        };
        add(last(prev), first(k));
        for pair in side.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if (a.2 - b.2).abs() > 1e-12 {
                add(a.1, a.2);
                add(a.1, b.2);
            }
        }
        add(lens[k] - first(next), last(k));
    }
    if pts.len() > 1
        && pts
            .first()
            .zip(pts.last())
            .is_some_and(|(a, b)| (*a - *b).hypot() <= 1e-9)
    {
        pts.pop();
    }
    // Points on a straight line between their neighbours add nothing.
    let n = pts.len();
    let keep: Vec<Point> = (0..n)
        .filter(|&i| {
            let (a, p, b) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            ((p - a).cross(b - p)).abs() > 1e-9
        })
        .map(|i| pts[i])
        .collect();
    keep
}

/// The panels of the box `spec` describes.
pub fn panels(spec: &BoxSpec) -> Result<Vec<Panel>, BoxError> {
    let s = spec.clamped();
    let t = s.thickness;
    let (w, d, h) = s.outside();
    if w < 4.0 * t || d < 4.0 * t || h < 4.0 * t {
        return Err(BoxError::TooSmall);
    }
    let top_c = if s.open_top { 0.0 } else { t };
    let nx = stretches(w - 2.0 * t, s.finger);
    let ny = stretches(d - 2.0 * t, s.finger);
    let nz = stretches(h - t - top_c, s.finger);
    let joint = |len: f64, c0: f64, c1: f64, n: usize, owner: bool| {
        Edge::Joint(Joint {
            len,
            c0,
            c1,
            n,
            owner,
        })
    };
    // The front and the back (x by z): they own every joint.
    let front = [
        joint(w, t, t, nx, true),
        joint(h, t, top_c, nz, true),
        if s.open_top {
            Edge::Flat
        } else {
            joint(w, t, t, nx, true)
        },
        joint(h, top_c, t, nz, true),
    ];
    // The sides (y by z): they own their joints with the bottom and top.
    let side = [
        joint(d, t, t, ny, true),
        joint(h, t, top_c, nz, false),
        if s.open_top {
            Edge::Flat
        } else {
            joint(d, t, t, ny, true)
        },
        joint(h, top_c, t, nz, false),
    ];
    // The bottom and the top (x by y) own nothing.
    let base = [
        joint(w, t, t, nx, false),
        joint(d, t, t, ny, false),
        joint(w, t, t, nx, false),
        joint(d, t, t, ny, false),
    ];
    let mut kinds = vec![
        (PanelKind::Front, w, h, front),
        (PanelKind::Back, w, h, front),
        (PanelKind::Left, d, h, side),
        (PanelKind::Right, d, h, side),
        (PanelKind::Bottom, w, d, base),
    ];
    if !s.open_top {
        kinds.push((PanelKind::Top, w, d, base));
    }
    let mut out: Vec<Panel> = kinds
        .into_iter()
        .map(|(kind, pw, ph, edges)| {
            let designed = outline(pw, ph, t, &edges);
            let cut = outline_with(pw, ph, t, &edges, s.play);
            Panel {
                kind,
                width: pw,
                height: ph,
                path: cut_path(&cut, pw, ph, &s),
                outline: designed,
                edges,
                holes: Vec::new(),
            }
        })
        .collect();
    if s.divider_tabs {
        // The holes the dividers' tabs go through: in the front and the
        // back for those across the width, in the sides for the others.
        let ih = h - t - top_c;
        let (a, b) = (ih / 3.0 - s.play / 2.0, 2.0 * ih / 3.0 + s.play / 2.0);
        let slot = t + s.play;
        let at = |n: usize, span: f64| -> Vec<f64> {
            (1..=n).map(|k| t + span * k as f64 / (n + 1) as f64).collect()
        };
        let xs = at(s.dividers_x as usize, w - 2.0 * t);
        let ys = at(s.dividers_y as usize, d - 2.0 * t);
        for p in &mut out {
            let places = match p.kind {
                PanelKind::Front | PanelKind::Back => &xs,
                PanelKind::Left | PanelKind::Right => &ys,
                _ => continue,
            };
            for &c in places {
                let hole = [Point::new(c - slot / 2.0, t + a), Point::new(c + slot / 2.0, t + b)];
                let (x0, y0) = (hole[0].x + s.burn, hole[0].y + s.burn);
                let (x1, y1) = (hole[1].x - s.burn, hole[1].y - s.burn);
                if x1 > x0 && y1 > y0 {
                    // Clockwise, against the outline.
                    p.path.move_to(Point::new(x0, y0));
                    p.path.line_to(Point::new(x0, y1));
                    p.path.line_to(Point::new(x1, y1));
                    p.path.line_to(Point::new(x1, y0));
                    p.path.close_path();
                }
                p.holes.push(hole);
            }
        }
    }
    out.extend(dividers(&s, w, d, h, top_c));
    Ok(out)
}

/// The dividers of the box, halved into each other where they cross.
fn dividers(s: &BoxSpec, w: f64, d: f64, h: f64, top_c: f64) -> Vec<Panel> {
    let t = s.thickness;
    let (nx, ny) = (s.dividers_x as usize, s.dividers_y as usize);
    if nx == 0 && ny == 0 {
        return Vec::new();
    }
    // The inside, the play kept free at each end.
    let (iw, id) = (w - 2.0 * t, d - 2.0 * t);
    let ih = h - t - top_c;
    let slot = t + s.play;
    // Where the dividers of the other kind cross, along a divider `len`
    // long whose ends sit `inset` in from the walls.
    let crossings = |n: usize, span: f64| -> Vec<f64> {
        (1..=n).map(|k| span * k as f64 / (n + 1) as f64).collect()
    };
    let make = |kind: PanelKind, len: f64, cuts: &[f64], from_top: bool| {
        let len = (len - s.play).max(t);
        let inset = s.play / 2.0;
        let half = ih / 2.0;
        // A tab at each end through the wall: the body then starts a
        // thickness (and half the play) in.
        let tab = if s.divider_tabs { t + inset } else { 0.0 };
        let (ta, tb) = (ih / 3.0, 2.0 * ih / 3.0);
        let inset = inset - tab;
        let len = len + tab;
        let mut pts = vec![Point::new(tab, 0.0)];
        // The bottom edge, left to right, with the slots cut up into it.
        if !from_top {
            for &c in cuts {
                let (a, b) = (c - inset - slot / 2.0, c - inset + slot / 2.0);
                pts.push(Point::new(a, 0.0));
                pts.push(Point::new(a, half));
                pts.push(Point::new(b, half));
                pts.push(Point::new(b, 0.0));
            }
        }
        pts.push(Point::new(len, 0.0));
        if tab > 0.0 {
            pts.push(Point::new(len, ta));
            pts.push(Point::new(len + tab, ta));
            pts.push(Point::new(len + tab, tb));
            pts.push(Point::new(len, tb));
        }
        pts.push(Point::new(len, ih));
        // The top edge, right to left, with the slots cut down into it.
        if from_top {
            for &c in cuts.iter().rev() {
                let (a, b) = (c - inset - slot / 2.0, c - inset + slot / 2.0);
                pts.push(Point::new(b, ih));
                pts.push(Point::new(b, ih - half));
                pts.push(Point::new(a, ih - half));
                pts.push(Point::new(a, ih));
            }
        }
        pts.push(Point::new(tab, ih));
        if tab > 0.0 {
            pts.push(Point::new(tab, tb));
            pts.push(Point::new(0.0, tb));
            pts.push(Point::new(0.0, ta));
            pts.push(Point::new(tab, ta));
        }
        let width = len + tab;
        Panel {
            kind,
            width,
            height: ih,
            edges: [Edge::Flat; 4],
            path: cut_path(&pts, width, ih, s),
            outline: pts,
            holes: Vec::new(),
        }
    };
    let mut out = Vec::new();
    // Across the width: front to back, crossed by the ones across the
    // depth at their places along the depth.
    let along_d = crossings(ny, id);
    for _ in 0..nx {
        out.push(make(PanelKind::DividerX, id, &along_d, true));
    }
    let along_w = crossings(nx, iw);
    for _ in 0..ny {
        out.push(make(PanelKind::DividerY, iw, &along_w, false));
    }
    out
}

/// The unit direction from `a` to `b` (zero when they meet).
fn dir(a: Point, b: Point) -> tracedraw_core::geometry::Vec2 {
    let v = b - a;
    let l = v.hypot();
    if l > 1e-12 {
        v / l
    } else {
        tracedraw_core::geometry::Vec2::ZERO
    }
}

/// What is cut for the outline `pts` (counter-clockwise) of a `w` x `h`
/// panel: grown outward by the burn, its inside corners relieved.
fn cut_path(pts: &[Point], w: f64, h: f64, s: &BoxSpec) -> BezPath {
    use tracedraw_core::geometry::{Arc, Vec2};
    let n = pts.len();
    if n < 3 {
        return polygon_path(pts);
    }
    let normal = |v: Vec2| Vec2::new(v.y, -v.x);
    // The burn: each corner moved out along both its edges' normals
    // (the edges meet square, so this is the mitre).
    let grown: Vec<Point> = (0..n)
        .map(|i| {
            let (prev, p, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (a, b) = (dir(prev, p), dir(p, next));
            p + (normal(a) + normal(b)) * s.burn
        })
        .collect();
    if s.relief == Relief::None {
        return polygon_path(&grown);
    }
    let r = s.tool / 2.0;
    let concave = |i: usize| {
        let (prev, p, next) = (grown[(i + n - 1) % n], grown[i], grown[(i + 1) % n]);
        dir(prev, p).cross(dir(p, next)) < -1e-9
    };
    let mut path = BezPath::new();
    let mut started = false;
    let mut to = |path: &mut BezPath, q: Point| {
        if started {
            path.line_to(q);
        } else {
            path.move_to(q);
            started = true;
        }
    };
    for i in 0..n {
        let (prev, p, next) = (grown[(i + n - 1) % n], grown[i], grown[(i + 1) % n]);
        if !concave(i) {
            to(&mut path, p);
            continue;
        }
        let (a, b) = (dir(prev, p), dir(p, next));
        // Room on each edge: half of it when its other end is relieved
        // too.
        let room = |len: f64, shared: bool| if shared { len / 2.0 } else { len };
        let len_in = room((p - prev).hypot(), concave((i + n - 1) % n));
        let len_out = room((next - p).hypot(), concave((i + 1) % n));
        match s.relief {
            Relief::DogBone => {
                let r = r.min(len_in / 2f64.sqrt()).min(len_out / 2f64.sqrt());
                let u = dir(Point::ZERO, (a - b).to_point());
                let c = p - u * r;
                let start = p - a * (2f64.sqrt() * r);
                to(&mut path, start);
                let v = start - c;
                let arc = Arc::new(c, (r, r), v.y.atan2(v.x), -std::f64::consts::PI, 0.0);
                arc.to_cubic_beziers(0.01, |p1, p2, p3| path.curve_to(p1, p2, p3));
            }
            _ => {
                // The wall: the edge across the panel's nearest side.
                let side_horizontal = {
                    let d = [p.y, w - p.x, h - p.y, p.x];
                    let k = (0..4)
                        .min_by(|&x, &y| d[x].abs().total_cmp(&d[y].abs()))
                        .unwrap_or(0);
                    k % 2 == 0
                };
                let wall_in = (a.x.abs() < 0.5) == side_horizontal;
                if wall_in {
                    let r = r.min(len_in / 2.0);
                    let c = p - a * r;
                    let start = p - a * (2.0 * r);
                    to(&mut path, start);
                    let v = start - c;
                    let arc = Arc::new(c, (r, r), v.y.atan2(v.x), -std::f64::consts::PI, 0.0);
                    arc.to_cubic_beziers(0.01, |p1, p2, p3| path.curve_to(p1, p2, p3));
                } else {
                    let r = r.min(len_out / 2.0);
                    let c = p + b * r;
                    to(&mut path, p);
                    let v = p - c;
                    let arc = Arc::new(c, (r, r), v.y.atan2(v.x), -std::f64::consts::PI, 0.0);
                    arc.to_cubic_beziers(0.01, |p1, p2, p3| path.curve_to(p1, p2, p3));
                }
            }
        }
    }
    path.close_path();
    path
}

/// The panels laid out from `corner` (their bottom-left), `gap` apart:
/// the walls in a row, the bottom and the top in a row above them.
pub fn layout(panels: &[Panel], corner: Point, gap: f64) -> Vec<BezPath> {
    let gap = fin(gap, 0.0).clamp(GAP_RANGE.0, GAP_RANGE.1);
    let corner = if crate::cut::finite(corner) {
        corner
    } else {
        Point::ZERO
    };
    // The rows: the walls, the bottom and top, the dividers.
    let row_of = |k: &PanelKind| match k {
        PanelKind::Bottom | PanelKind::Top => 1,
        PanelKind::DividerX | PanelKind::DividerY => 2,
        _ => 0,
    };
    use tracedraw_core::geometry::Shape as _;
    // What is cut, burn and relief included, sets the room each panel
    // takes.
    let bounds = |p: &Panel| p.path.bounding_box();
    let height_of = |row: usize| {
        panels
            .iter()
            .filter(|p| row_of(&p.kind) == row)
            .map(|p| bounds(p).height())
            .fold(0.0, f64::max)
    };
    let mut out = Vec::new();
    let mut y = corner.y;
    for row in 0..3 {
        let mut x = corner.x;
        for p in panels.iter().filter(|p| row_of(&p.kind) == row) {
            let b = bounds(p);
            let mut moved = p.path.clone();
            moved.apply_affine(tracedraw_core::geometry::Affine::translate((
                x - b.x0,
                y - b.y0,
            )));
            out.push(moved);
            x += b.width() + gap;
        }
        let h = height_of(row);
        if h > 0.0 {
            y += h + gap;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut::{inside, poly_bounds};
    use tracedraw_core::geometry::Shape as _;

    fn find(ps: &[Panel], k: PanelKind) -> &Panel {
        ps.iter().find(|p| p.kind == k).expect("panel")
    }

    /// Whether `p` has material `along` its `side`, half a thickness in.
    fn material(p: &Panel, side: usize, along: f64, t: f64) -> bool {
        inside(
            side_point(p.width, p.height, side, along, t / 2.0),
            &p.outline,
        )
    }

    fn joint(p: &Panel, side: usize) -> Joint {
        match p.edges[side] {
            Edge::Joint(j) => j,
            Edge::Flat => panic!("{:?} side {side} is flat", p.kind),
        }
    }

    /// Along the joint between `a`'s side `sa` and `b`'s side `sb`
    /// (`reversed` when they run opposite ways), between its corners,
    /// exactly one of them has material; on the corners at most one.
    fn mates(a: &Panel, sa: usize, b: &Panel, sb: usize, reversed: bool, t: f64) {
        let ja = joint(a, sa);
        let jb = joint(b, sb);
        assert!((ja.len - jb.len).abs() < 1e-9);
        assert!(ja.owner != jb.owner);
        assert_eq!(ja.n % 2, 1);
        assert_eq!(ja.n, jb.n);
        let steps = 400;
        let mut fingers_a = 0;
        let mut last_a = None;
        for i in 0..steps {
            let at = ja.len * (i as f64 + 0.5) / steps as f64;
            let bt = if reversed { ja.len - at } else { at };
            let ma = material(a, sa, at, t);
            let mb = material(b, sb, bt, t);
            if at > ja.c0 && at < ja.len - ja.c1 {
                assert!(ma != mb, "{:?}/{:?} at {at}", a.kind, b.kind);
            } else {
                assert!(!(ma && mb), "{:?}/{:?} corner at {at}", a.kind, b.kind);
            }
            if last_a != Some(ma) && ma {
                fingers_a += 1;
            }
            last_a = Some(ma);
        }
        assert!(fingers_a >= 2, "{:?}", a.kind);
    }

    #[test]
    fn a_closed_box_has_six_panels_an_open_one_five() {
        let ps = panels(&BoxSpec::default()).expect("box");
        assert_eq!(ps.len(), 6);
        let open = panels(&BoxSpec {
            open_top: true,
            ..Default::default()
        })
        .expect("box");
        assert_eq!(open.len(), 5);
        assert!(!open.iter().any(|p| p.kind == PanelKind::Top));
    }

    #[test]
    fn panels_have_the_outside_sizes() {
        let spec = BoxSpec::default();
        let ps = panels(&spec).expect("box");
        for (k, w, h) in [
            (PanelKind::Front, 200.0, 100.0),
            (PanelKind::Back, 200.0, 100.0),
            (PanelKind::Left, 150.0, 100.0),
            (PanelKind::Right, 150.0, 100.0),
            (PanelKind::Bottom, 200.0, 150.0),
            (PanelKind::Top, 200.0, 150.0),
        ] {
            let b = poly_bounds(&find(&ps, k).outline).expect("box");
            assert!(
                (b.width() - w).abs() < 1e-9 && (b.height() - h).abs() < 1e-9,
                "{k:?} {b:?}"
            );
            assert!(b.x0.abs() < 1e-9 && b.y0.abs() < 1e-9);
        }
    }

    #[test]
    fn inside_sizes_add_the_material() {
        let t = 6.0;
        let spec = BoxSpec {
            sizes: Sizes::Inside,
            ..Default::default()
        };
        assert_eq!(spec.outside(), (212.0, 162.0, 112.0));
        let open = BoxSpec {
            open_top: true,
            ..spec
        };
        assert_eq!(open.outside(), (212.0, 162.0, 106.0));
        // The bottom fits between the walls: cut back by the thickness
        // where it meets them, it spans the inside width and depth.
        let ps = panels(&spec).expect("box");
        let bottom = find(&ps, PanelKind::Bottom);
        let has = |x: f64, y: f64| inside(Point::new(x, y), &bottom.outline);
        assert!(has(t + 0.01, t + 0.01) && has(206.0 - 0.01, 156.0 - 0.01));
        assert!(!has(t - 0.01, t + 0.01) && !has(206.0 + 0.01, 156.0 - 0.01));
        assert!(!material(bottom, 0, 3.0, t), "the corner belongs to a wall");
        // The front stands on its full height: open, its top is straight.
        let front = find(&panels(&open).expect("box"), PanelKind::Front).clone();
        assert_eq!(front.edges[2], Edge::Flat);
        assert!((poly_bounds(&front.outline).expect("box").height() - 106.0).abs() < 1e-9);
    }

    #[test]
    fn every_finger_fills_a_slot_of_its_mate() {
        let t = 6.0;
        for open_top in [false, true] {
            let spec = BoxSpec {
                open_top,
                width: 230.0,
                depth: 140.0,
                height: 95.0,
                ..Default::default()
            };
            let ps = panels(&spec).expect("box");
            let front = find(&ps, PanelKind::Front);
            let back = find(&ps, PanelKind::Back);
            let left = find(&ps, PanelKind::Left);
            let right = find(&ps, PanelKind::Right);
            let bottom = find(&ps, PanelKind::Bottom);
            // The walls on the bottom: the front and back along x, the
            // sides along y.
            mates(front, 0, bottom, 0, false, t);
            mates(back, 0, bottom, 2, true, t);
            mates(left, 0, bottom, 3, true, t);
            mates(right, 0, bottom, 1, false, t);
            // The upright corners: the front's right side and a side's
            // left one run opposite ways.
            mates(front, 1, right, 3, true, t);
            mates(front, 3, left, 1, true, t);
            mates(back, 1, left, 3, true, t);
            if !open_top {
                let top = find(&ps, PanelKind::Top);
                mates(front, 2, top, 0, true, t);
                mates(left, 2, top, 1, true, t);
            }
        }
    }

    #[test]
    fn each_corner_of_the_box_belongs_to_one_panel() {
        let t = 6.0;
        let ps = panels(&BoxSpec::default()).expect("box");
        let has = |k: PanelKind, x: f64, y: f64| inside(Point::new(x, y), &find(&ps, k).outline);
        // The bottom-left corner cube, seen from each panel.
        assert!(has(PanelKind::Front, t / 2.0, t / 2.0));
        assert!(!has(PanelKind::Left, t / 2.0, t / 2.0));
        assert!(!has(PanelKind::Left, 150.0 - t / 2.0, t / 2.0));
        assert!(!has(PanelKind::Bottom, t / 2.0, t / 2.0));
    }

    #[test]
    fn fingers_follow_the_finger_width() {
        assert_eq!(stretches(188.0, 20.0), 9);
        assert_eq!(stretches(200.0, 20.0), 9);
        assert_eq!(stretches(30.0, 20.0), 3);
        assert_eq!(stretches(f64::NAN, 20.0), 3);
        assert_eq!(stretches(1e12, 0.5), MAX_FINGERS);
        let ps = panels(&BoxSpec::default()).expect("box");
        assert_eq!(joint(find(&ps, PanelKind::Front), 0).n, 9);
    }

    #[test]
    fn too_small_and_damaged_settings() {
        assert_eq!(
            panels(&BoxSpec {
                height: 20.0,
                ..Default::default()
            }),
            Err(BoxError::TooSmall)
        );
        let odd = BoxSpec {
            width: f64::NAN,
            thickness: -3.0,
            finger: f64::INFINITY,
            ..Default::default()
        };
        let ps = panels(&odd).expect("defaults stand in");
        assert_eq!(ps.len(), 6);
    }

    #[test]
    fn the_layout_puts_the_panels_side_by_side() {
        let ps = panels(&BoxSpec::default()).expect("box");
        let laid = layout(&ps, Point::new(10.0, 20.0), 5.0);
        assert_eq!(laid.len(), 6);
        let boxes: Vec<_> = laid.iter().map(|p| p.bounding_box()).collect();
        // Front, back, left, right in a row, 5 apart.
        assert!((boxes[0].x0 - 10.0).abs() < 1e-9 && (boxes[0].y0 - 20.0).abs() < 1e-9);
        assert!((boxes[1].x0 - 215.0).abs() < 1e-9);
        assert!((boxes[2].x0 - 420.0).abs() < 1e-9);
        assert!((boxes[3].x0 - 575.0).abs() < 1e-9);
        // The bottom and the top above them.
        assert!((boxes[4].y0 - 125.0).abs() < 1e-9 && (boxes[4].x0 - 10.0).abs() < 1e-9);
        assert!((boxes[5].x0 - 215.0).abs() < 1e-9);
        for (i, a) in boxes.iter().enumerate() {
            for b in boxes.iter().skip(i + 1) {
                assert!(a.intersect(*b).area() <= 0.0, "{a:?} {b:?}");
            }
        }
    }
    /// The corners of `pts` (counter-clockwise) that turn right.
    fn inside_corners(pts: &[Point]) -> usize {
        let n = pts.len();
        (0..n)
            .filter(|&i| {
                let (a, p, b) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                (p - a).cross(b - p) < -1e-9
            })
            .count()
    }

    fn area(p: &BezPath) -> f64 {
        p.area().abs()
    }

    /// #4758: Play makes every finger narrower by the play, half on each
    /// side, so each slot is that much wider than its finger; the corners
    /// stay. Burn grows every outline outward by the burn.
    #[test]
    fn play_loosens_the_joints_and_burn_grows_the_outlines() {
        let steps = vec![(0.0, 26.0, 0.0), (26.0, 46.0, 6.0), (46.0, 66.0, 0.0), (66.0, 92.0, 6.0)];
        let loose = with_play(steps.clone(), 0.4);
        assert_eq!(
            loose,
            vec![(0.0, 25.8, 0.0), (25.8, 46.2, 6.0), (46.2, 65.8, 0.0), (65.8, 92.0, 6.0)]
        );
        assert_eq!(with_play(steps.clone(), 0.0), steps);
        // A finger never goes below a tenth of its width.
        let tight = with_play(vec![(0.0, 2.0, 0.0), (2.0, 4.0, 6.0)], 100.0);
        assert!(tight[0].1 > 0.0 && tight[0].1 < 2.0, "{tight:?}");
        // On a real box: the front's fingers are narrower, its size the
        // same.
        let t = 6.0;
        let spec = BoxSpec {
            play: 0.4,
            ..Default::default()
        };
        let ps = panels(&spec).expect("box");
        let front = find(&ps, PanelKind::Front);
        let j = joint(front, 0);
        let first_step = j.profile()[0].1;
        let has = |x: f64| front.path.winding(Point::new(x, t / 2.0)) != 0;
        assert!(has(first_step - 0.3) && !has(first_step - 0.1));
        assert!(inside(Point::new(first_step - 0.1, t / 2.0), &front.outline));
        // Burn: every panel's cut outline is 2 x burn larger each way.
        let burnt = panels(&BoxSpec {
            burn: 0.1,
            ..Default::default()
        })
        .expect("box");
        for p in &burnt {
            let b = p.path.bounding_box();
            assert!((b.width() - p.width - 0.2).abs() < 1e-9, "{:?} {b:?}", p.kind);
            assert!((b.height() - p.height - 0.2).abs() < 1e-9, "{:?} {b:?}", p.kind);
        }
        let plain = panels(&BoxSpec::default()).expect("box");
        assert!(area(&burnt[0].path) > area(&plain[0].path));
    }

    /// #4757: inside corners relieved for a round bit: a T-bone cuts a
    /// half circle of the bit's radius into each inside corner's side
    /// wall, a dog-bone a half circle along the corner's bisector less
    /// the triangle already open, (pi / 2 - 1) r^2 a corner.
    #[test]
    fn inside_corners_get_dog_bones_or_t_bones() {
        let r: f64 = 1.0;
        for kind in [PanelKind::Front, PanelKind::Left, PanelKind::Bottom] {
            let plain = panels(&BoxSpec::default()).expect("box");
            let p0 = find(&plain, kind);
            let k = inside_corners(&p0.outline) as f64;
            assert!(k > 4.0, "{kind:?}");
            assert!((area(&p0.path) - poly_area(&p0.outline)).abs() < 1e-6);
            for (relief, each) in [
                (Relief::TBone, std::f64::consts::FRAC_PI_2 * r * r),
                (Relief::DogBone, (std::f64::consts::FRAC_PI_2 - 1.0) * r * r),
            ] {
                let spec = BoxSpec {
                    relief,
                    tool: 2.0 * r,
                    ..Default::default()
                };
                let ps = panels(&spec).expect("box");
                let p = find(&ps, kind);
                let removed = area(&p0.path) - area(&p.path);
                assert!(
                    (removed - k * each).abs() < 0.01 * k,
                    "{kind:?} {relief:?}: {removed} vs {}",
                    k * each
                );
                // The outline as designed stays square.
                assert_eq!(p.outline, p0.outline);
            }
        }
        // A dog-bone opens the corner for a square finger: the material
        // along the edge just before an inside corner is cut away.
        let spec = BoxSpec {
            relief: Relief::DogBone,
            tool: 2.0,
            ..Default::default()
        };
        let ps = panels(&spec).expect("box");
        let front = find(&ps, PanelKind::Front);
        let n = front.outline.len();
        let i = (0..n)
            .find(|&i| {
                let o = &front.outline;
                let (a, p, b) = (o[(i + n - 1) % n], o[i], o[(i + 1) % n]);
                (p - a).cross(b - p) < -1e-9
            })
            .expect("an inside corner");
        let o = &front.outline;
        let (a, p) = (o[(i + n - 1) % n], o[i]);
        let d = (p - a).normalize();
        let beside = p - d * 0.7 + tracedraw_core::geometry::Vec2::new(-d.y, d.x) * 0.1;
        assert!(inside(beside, o), "material there as designed");
        assert_eq!(front.path.winding(beside), 0, "cut away by the dog-bone");
        // A bit too large for the joint is held to the room there is.
        let huge = panels(&BoxSpec {
            relief: Relief::TBone,
            tool: 50.0,
            ..Default::default()
        })
        .expect("box");
        for p in &huge {
            assert!(area(&p.path) > 0.5 * poly_area(&p.outline), "{:?}", p.kind);
        }
    }

    fn poly_area(pts: &[Point]) -> f64 {
        let n = pts.len();
        (0..n)
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            .abs()
            / 2.0
    }

    /// #4758: with divider tabs, each divider ends in a tab through a hole
    /// in the wall it meets, the hole the tab's size plus the play.
    #[test]
    fn divider_tabs_go_through_holes_in_the_walls() {
        let t = 6.0;
        let spec = BoxSpec {
            dividers_x: 1,
            dividers_y: 2,
            play: 0.2,
            divider_tabs: true,
            ..Default::default()
        };
        let ps = panels(&spec).expect("box");
        let ih = 100.0 - 2.0 * t;
        let kind = |k: PanelKind| ps.iter().filter(move |p| p.kind == k);
        // One hole in the front and the back, two in each side.
        for k in [PanelKind::Front, PanelKind::Back] {
            let p = kind(k).next().expect("wall");
            assert_eq!(p.holes.len(), 1);
            let [a, b] = p.holes[0];
            assert!(((a.x + b.x) / 2.0 - 100.0).abs() < 1e-9, "{a:?} {b:?}");
            assert!((b.x - a.x - (t + 0.2)).abs() < 1e-9);
            assert!((a.y - (t + ih / 3.0 - 0.1)).abs() < 1e-9);
            assert!((b.y - (t + 2.0 * ih / 3.0 + 0.1)).abs() < 1e-9);
            // The hole is cut: two closed rings.
            let rings = p.path.elements().iter().filter(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath)).count();
            assert_eq!(rings, 2);
        }
        for k in [PanelKind::Left, PanelKind::Right] {
            assert_eq!(kind(k).next().expect("side").holes.len(), 2);
        }
        assert!(kind(PanelKind::Bottom).next().expect("bottom").holes.is_empty());
        // The divider across the width reaches through both walls: the
        // inside depth less the play, plus a thickness and half the play
        // each end; its tab is the middle third of its height.
        let x = kind(PanelKind::DividerX).next().expect("divider");
        assert!((x.width - (150.0 - 2.0 * t - 0.2 + 2.0 * (t + 0.1))).abs() < 1e-9, "{}", x.width);
        assert!(inside(Point::new(1.0, ih / 2.0), &x.outline));
        assert!(!inside(Point::new(1.0, ih / 4.0), &x.outline));
        assert!(!inside(Point::new(x.width - 1.0, 3.0 * ih / 4.0), &x.outline));
        assert!(inside(Point::new(x.width - 1.0, ih / 2.0), &x.outline));
        // The halving slots stay where the crossing dividers stand.
        let y = kind(PanelKind::DividerY).next().expect("divider");
        let mid = t + 0.1 + (200.0 - 2.0 * t) / 2.0 - 0.1;
        assert!(!inside(Point::new(mid, 1.0), &y.outline));
        assert!(inside(Point::new(mid, ih - 1.0), &y.outline));
        // Off, nothing changes.
        let plain = panels(&BoxSpec { divider_tabs: false, ..spec }).expect("box");
        assert!(plain.iter().all(|p| p.holes.is_empty()));
    }

    /// #4758: dividers stand on the bottom as tall as the inside, the ones
    /// across the width front to back, the others side to side, halved
    /// into each other where they cross; laid out in a row of their own.
    #[test]
    fn dividers_are_halved_into_each_other() {
        let t = 6.0;
        let spec = BoxSpec {
            dividers_x: 2,
            dividers_y: 1,
            play: 0.2,
            ..Default::default()
        };
        let ps = panels(&spec).expect("box");
        assert_eq!(ps.len(), 9);
        let xs: Vec<&Panel> = ps.iter().filter(|p| p.kind == PanelKind::DividerX).collect();
        let ys: Vec<&Panel> = ps.iter().filter(|p| p.kind == PanelKind::DividerY).collect();
        assert_eq!((xs.len(), ys.len()), (2, 1));
        // Inside: 188 x 138 x 88; the play kept free at the ends.
        let ih = 100.0 - 2.0 * t;
        assert!((xs[0].height - ih).abs() < 1e-9);
        assert!((xs[0].width - (150.0 - 2.0 * t - 0.2)).abs() < 1e-9);
        assert!((ys[0].width - (200.0 - 2.0 * t - 0.2)).abs() < 1e-9);
        // The ones across the width are slotted from the top at the
        // middle of the depth, the slot a thickness and the play wide.
        let x = xs[0];
        let mid = (150.0 - 2.0 * t) / 2.0 - 0.1;
        assert!(!inside(Point::new(mid, ih - 1.0), &x.outline));
        assert!(!inside(Point::new(mid + 3.0, ih - 1.0), &x.outline));
        assert!(inside(Point::new(mid + 3.2, ih - 1.0), &x.outline));
        assert!(inside(Point::new(mid, ih / 2.0 - 1.0), &x.outline));
        assert!(inside(Point::new(mid, 1.0), &x.outline));
        // The other one from the bottom at a third and two thirds of the
        // width.
        let y = ys[0];
        for c in [188.0 / 3.0 - 0.1, 2.0 * 188.0 / 3.0 - 0.1] {
            assert!(!inside(Point::new(c, 1.0), &y.outline));
            assert!(inside(Point::new(c, ih - 1.0), &y.outline));
        }
        // A row above the bottom and the top.
        let laid = layout(&ps, Point::new(0.0, 0.0), 5.0);
        let b: Vec<_> = laid.iter().map(|p| p.bounding_box()).collect();
        assert!((b[6].y0 - (100.0 + 5.0 + 150.0 + 5.0)).abs() < 1e-9, "{:?}", b[6]);
        for (i, a) in b.iter().enumerate() {
            for c in b.iter().skip(i + 1) {
                assert!(a.intersect(*c).area() <= 0.0, "{a:?} {c:?}");
            }
        }
        // None by default, and at most twenty each way.
        assert_eq!(panels(&BoxSpec::default()).expect("box").len(), 6);
        let many = BoxSpec {
            dividers_x: 500,
            ..Default::default()
        };
        assert_eq!(many.clamped().dividers_x, MAX_DIVIDERS);
    }
}
