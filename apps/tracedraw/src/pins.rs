//! Bend with Pins: pins stuck in the selected objects, each dragged to a
//! new place, bend the objects around them as if they were a sheet of
//! rubber held at the pins. One pin moves the objects, two turn them,
//! more bend them; near a pin a part keeps its shape and only turns.
//!
//! Every point goes where the pins take it by a least-squares fit of a
//! turn and a move, weighted to the pins nearest that point (the moving
//! least squares method of Schaefer, McPhail and Warren, 2006). Curves
//! are cut into short pieces first, so a long straight side bends
//! smoothly.

use kurbo::{Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, Vec2};
use tracedraw_core::{Shape, ShapeKind};

/// A pin: where it was stuck, and where it is dragged to (both in page
/// space).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub from: Point,
    pub to: Point,
}

/// How the parts between the pins give (#4804): Rigid keeps every part's
/// shape and only turns it (the moving least squares of rigid moves),
/// Flexible lets parts grow and shrink as the pins spread (similarity),
/// Distort lets them shear and stretch too (affine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Stiffness {
    #[default]
    Rigid,
    Flexible,
    Distort,
}

impl Stiffness {
    pub const ALL: [Stiffness; 3] = [Stiffness::Rigid, Stiffness::Flexible, Stiffness::Distort];

    pub fn key(self) -> &'static str {
        match self {
            Stiffness::Rigid => "pins.rigid",
            Stiffness::Flexible => "pins.flexible",
            Stiffness::Distort => "pins.distort",
        }
    }
}

/// `pins` with each pin's turn (`turns`, radians, by index; missing ones
/// none) given as four more pins around it, `r` from it, turned with it:
/// the part at a turned pin turns about it (#5724).
pub fn with_turns(pins: &[Pin], turns: &[f64], r: f64) -> Vec<Pin> {
    let mut out = pins.to_vec();
    if !(r.is_finite() && r > 0.0) {
        return out;
    }
    for (p, t) in pins.iter().zip(turns) {
        if !t.is_finite() || t.abs() < 1e-9 {
            continue;
        }
        let (s, c) = t.sin_cos();
        for o in [Vec2::new(r, 0.0), Vec2::new(-r, 0.0), Vec2::new(0.0, r), Vec2::new(0.0, -r)] {
            let turned = Vec2::new(o.x * c - o.y * s, o.x * s + o.y * c);
            out.push(Pin {
                from: p.from + o,
                to: p.to + turned,
            });
        }
    }
    out
}

/// Where `v` goes under `pins` given way as `how` says (see
/// [`Stiffness`]).
pub fn bend_point_as(pins: &[Pin], v: Point, reach: f64, how: Stiffness) -> Point {
    if how == Stiffness::Rigid || pins.len() < 2 {
        return bend_point(pins, v, reach);
    }
    let alpha = reach.clamp(0.5, 4.0);
    let mut ws = Vec::with_capacity(pins.len());
    for p in pins {
        let d2 = (p.from - v).hypot2();
        if d2 < 1e-18 {
            return p.to;
        }
        ws.push(1.0 / d2.powf(alpha));
    }
    let sw: f64 = ws.iter().sum();
    let pc = pins.iter().zip(&ws).fold(Vec2::ZERO, |a, (p, w)| a + p.from.to_vec2() * *w) / sw;
    let qc = pins.iter().zip(&ws).fold(Vec2::ZERO, |a, (p, w)| a + p.to.to_vec2() * *w) / sw;
    let d = v.to_vec2() - pc;
    match how {
        Stiffness::Flexible => {
            // The best turn and scale: sum w · conj(p̂) · q̂ over sum w |p̂|².
            let (mut re, mut im, mut mu) = (0.0, 0.0, 0.0);
            for (p, w) in pins.iter().zip(&ws) {
                let a = p.from.to_vec2() - pc;
                let b = p.to.to_vec2() - qc;
                re += w * (a.x * b.x + a.y * b.y);
                im += w * (a.x * b.y - a.y * b.x);
                mu += w * a.hypot2();
            }
            if mu < 1e-18 {
                return (d + qc).to_point();
            }
            let (c, s) = (re / mu, im / mu);
            (Vec2::new(c * d.x - s * d.y, s * d.x + c * d.y) + qc).to_point()
        }
        _ => {
            // The best linear map: (sum w p̂ᵀp̂)⁻¹ · sum w p̂ᵀq̂.
            let (mut a11, mut a12, mut a22) = (0.0, 0.0, 0.0);
            let (mut b11, mut b12, mut b21, mut b22) = (0.0, 0.0, 0.0, 0.0);
            for (p, w) in pins.iter().zip(&ws) {
                let a = p.from.to_vec2() - pc;
                let b = p.to.to_vec2() - qc;
                a11 += w * a.x * a.x;
                a12 += w * a.x * a.y;
                a22 += w * a.y * a.y;
                b11 += w * a.x * b.x;
                b12 += w * a.x * b.y;
                b21 += w * a.y * b.x;
                b22 += w * a.y * b.y;
            }
            let det = a11 * a22 - a12 * a12;
            if det.abs() < 1e-18 {
                // Pins in a line: no shear to find; give as Flexible.
                return bend_point_as(pins, v, reach, Stiffness::Flexible);
            }
            let (i11, i12, i22) = (a22 / det, -a12 / det, a11 / det);
            // M = A⁻¹ B, row vector d times M.
            let m11 = i11 * b11 + i12 * b21;
            let m12 = i11 * b12 + i12 * b22;
            let m21 = i12 * b11 + i22 * b21;
            let m22 = i12 * b12 + i22 * b22;
            (Vec2::new(d.x * m11 + d.y * m21, d.x * m12 + d.y * m22) + qc).to_point()
        }
    }
}

/// The pieces each segment is cut into before it bends.
const PIECES: usize = 8;

/// Where `v` goes. `reach` (1 to 3) sets how fast a pin's hold fades with
/// distance: higher keeps each part closer to its nearest pin.
pub fn bend_point(pins: &[Pin], v: Point, reach: f64) -> Point {
    match pins {
        [] => return v,
        [p] => return v + (p.to - p.from),
        _ => {}
    }
    let alpha = reach.clamp(0.5, 4.0);
    let mut ws = Vec::with_capacity(pins.len());
    for p in pins {
        let d2 = (p.from - v).hypot2();
        if d2 < 1e-18 {
            return p.to;
        }
        ws.push(1.0 / d2.powf(alpha));
    }
    let sw: f64 = ws.iter().sum();
    let pc = pins
        .iter()
        .zip(&ws)
        .fold(Vec2::ZERO, |a, (p, w)| a + p.from.to_vec2() * *w)
        / sw;
    let qc = pins
        .iter()
        .zip(&ws)
        .fold(Vec2::ZERO, |a, (p, w)| a + p.to.to_vec2() * *w)
        / sw;
    // The best turn: the angle of the sum of w · conj(p̂) · q̂.
    let (mut re, mut im) = (0.0, 0.0);
    for (p, w) in pins.iter().zip(&ws) {
        let a = p.from.to_vec2() - pc;
        let b = p.to.to_vec2() - qc;
        re += w * (a.x * b.x + a.y * b.y);
        im += w * (a.x * b.y - a.y * b.x);
    }
    let len = (re * re + im * im).sqrt();
    let (c, s) = if len < 1e-18 {
        (1.0, 0.0)
    } else {
        (re / len, im / len)
    };
    let d = v.to_vec2() - pc;
    let r = Vec2::new(c * d.x - s * d.y, s * d.x + c * d.y);
    (r + qc).to_point()
}

/// The point that `pins` take to `at`: where a pin stuck at `at` in the
/// bent picture was on the objects as they are. Found by Newton steps
/// with the bend's slopes measured close by, for a bend that does not
/// fold.
#[cfg(test)]
pub fn unbend_point(pins: &[Pin], at: Point, reach: f64) -> Point {
    unbend_point_as(pins, at, reach, Stiffness::Rigid)
}

/// `unbend_point` for pins giving way as `how` says.
pub fn unbend_point_as(pins: &[Pin], at: Point, reach: f64, how: Stiffness) -> Point {
    let bend_point = |pins: &[Pin], v: Point, reach: f64| bend_point_as(pins, v, reach, how);
    let mut u = at;
    for _ in 0..40 {
        let f = bend_point(pins, u, reach);
        let miss = at - f;
        if miss.hypot() < 1e-9 {
            break;
        }
        let h = 1e-4 * (1.0 + u.to_vec2().hypot());
        let dx = (bend_point(pins, u + Vec2::new(h, 0.0), reach) - f) / h;
        let dy = (bend_point(pins, u + Vec2::new(0.0, h), reach) - f) / h;
        let det = dx.x * dy.y - dy.x * dx.y;
        if det.abs() < 1e-12 {
            break;
        }
        let step = Vec2::new(
            (dy.y * miss.x - dy.x * miss.y) / det,
            (-dx.y * miss.x + dx.x * miss.y) / det,
        );
        u += step;
    }
    u
}

/// `path`, drawn with `to_page`, bent by `pins`; the result is in the
/// path's own space again. Every segment becomes [`PIECES`] curves.
#[cfg(test)]
pub fn bend_path(path: &BezPath, to_page: Affine, pins: &[Pin], reach: f64) -> BezPath {
    bend_path_as(path, to_page, pins, reach, Stiffness::Rigid)
}

/// `bend_path` for pins giving way as `how` says.
pub fn bend_path_as(path: &BezPath, to_page: Affine, pins: &[Pin], reach: f64, how: Stiffness) -> BezPath {
    let back = to_page.inverse();
    let map = |p: Point| back * bend_point_as(pins, to_page * p, reach, how);
    let mut out = BezPath::new();
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    let piece = |out: &mut BezPath, c: CubicBez| {
        for i in 0..PIECES {
            let t0 = i as f64 / PIECES as f64;
            let t1 = (i + 1) as f64 / PIECES as f64;
            let s = c.subsegment(t0..t1);
            out.curve_to(map(s.p1), map(s.p2), map(s.p3));
        }
    };
    let line = |a: Point, b: Point| CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                out.move_to(map(p));
                start = p;
                last = p;
            }
            PathEl::LineTo(p) => {
                piece(&mut out, line(last, p));
                last = p;
            }
            PathEl::QuadTo(a, p) => {
                let q = kurbo::QuadBez::new(last, a, p).raise();
                piece(&mut out, q);
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                piece(&mut out, CubicBez::new(last, a, b, p));
                last = p;
            }
            PathEl::ClosePath => {
                if (last - start).hypot() > 1e-9 {
                    piece(&mut out, line(last, start));
                }
                out.close_path();
                last = start;
            }
        }
    }
    out
}

/// `shape` (already curves) bent by `pins`, its members too; `outer` is
/// what places it on the page (the groups it is in). Pictures bend too,
/// their pixels resampled (#4804); objects that are not curves stay as
/// they are. Whether anything bent.
#[cfg(test)]
pub fn bend_shape(shape: &mut Shape, outer: Affine, pins: &[Pin], reach: f64) -> bool {
    bend_shape_as(shape, outer, pins, reach, Stiffness::Rigid)
}

/// A number naming a bend, so a picture bent the same way again is kept.
fn bend_key(pins: &[Pin], reach: f64, how: Stiffness) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in pins {
        [p.from.x, p.from.y, p.to.x, p.to.y].map(f64::to_bits).hash(&mut h);
    }
    reach.to_bits().hash(&mut h);
    (how as u8).hash(&mut h);
    h.finish()
}

/// `bend_shape` for pins giving way as `how` says.
pub fn bend_shape_as(shape: &mut Shape, outer: Affine, pins: &[Pin], reach: f64, how: Stiffness) -> bool {
    let t = outer * shape.transform;
    match &mut shape.kind {
        ShapeKind::Path { path, .. } => {
            *path = bend_path_as(path, t, pins, reach, how);
            true
        }
        ShapeKind::Group { children } => {
            let mut any = false;
            for c in children {
                any |= bend_shape_as(c, t, pins, reach, how);
            }
            any
        }
        ShapeKind::ClipFrame { frame, contents } => {
            let mut any = bend_shape_as(frame, t, pins, reach, how);
            for c in contents {
                any |= bend_shape_as(c, t, pins, reach, how);
            }
            any
        }
        ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } => {
            if outer.determinant().abs() < 1e-12 {
                return false;
            }
            let pic = tracedraw_core::bitmap_warp::Picture {
                rect: *rect,
                width_px: *width_px,
                height_px: *height_px,
                png: png.clone(),
            };
            let key = bend_key(pins, reach, how);
            let map = |p: Point| bend_point_as(pins, p, reach, how);
            let Some(out) = tracedraw_core::bitmap_warp::bend(&pic, t, key, &map) else {
                return false;
            };
            *rect = out.rect;
            *width_px = out.width_px;
            *height_px = out.height_px;
            *png = out.png;
            // The bent picture lies on the page: its own transform takes
            // the groups' back.
            shape.transform = outer.inverse();
            true
        }
        _ => false,
    }
}

/// The outlines of `shape` on the page, its members' too, for a preview.
pub fn page_outlines(shape: &Shape, outer: Affine, out: &mut Vec<BezPath>) {
    let t = outer * shape.transform;
    match &shape.kind {
        ShapeKind::Path { path, .. } => out.push(t * path.clone()),
        ShapeKind::Group { children } => {
            for c in children {
                page_outlines(c, t, out);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            page_outlines(frame, t, out);
            for c in contents {
                page_outlines(c, t, out);
            }
        }
        // A picture shows as its frame (#4804).
        ShapeKind::Bitmap { rect, .. } => out.push(t * kurbo::Shape::to_path(rect, 0.1)),
        _ => out.push(t * shape.local_path()),
    }
}

/// A point of `path` at parameter `t` of its segment `i`, for tests.
#[cfg(test)]
fn segment_point(path: &BezPath, i: usize, t: f64) -> Point {
    path.segments().nth(i).unwrap().eval(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape as _;

    fn near(a: Point, b: Point) -> bool {
        (a - b).hypot() < 1e-6
    }

    #[test]
    fn a_turned_pin_turns_the_part_about_it() {
        let pin = Pin {
            from: Point::new(0.0, 0.0),
            to: Point::new(0.0, 0.0),
        };
        let quarter = std::f64::consts::FRAC_PI_2;
        let all = with_turns(&[pin], &[quarter], 1.0);
        assert_eq!(all.len(), 5);
        // A point beside the pin goes round it a quarter turn.
        let q = bend_point(&all, Point::new(0.5, 0.0), 2.0);
        assert!(near(q, Point::new(0.0, 0.5)), "{q:?}");
        // No turn: the pins as they were.
        assert_eq!(with_turns(&[pin], &[0.0], 1.0).len(), 1);
    }

    #[test]
    fn one_pin_moves_two_pins_turn() {
        let v = Point::new(3.0, 4.0);
        assert_eq!(bend_point(&[], v, 2.0), v);
        let one = [Pin {
            from: Point::new(0.0, 0.0),
            to: Point::new(10.0, 0.0),
        }];
        assert!(near(bend_point(&one, v, 2.0), Point::new(13.0, 4.0)));
        // Two pins turned a quarter about their middle: every point turns
        // with them.
        let two = [
            Pin {
                from: Point::new(-1.0, 0.0),
                to: Point::new(0.0, -1.0),
            },
            Pin {
                from: Point::new(1.0, 0.0),
                to: Point::new(0.0, 1.0),
            },
        ];
        let got = bend_point(&two, Point::new(0.0, 2.0), 2.0);
        assert!(near(got, Point::new(-2.0, 0.0)), "{got:?}");
        // A pin's own point goes exactly where the pin goes.
        assert!(near(
            bend_point(&two, Point::new(1.0, 0.0), 2.0),
            Point::new(0.0, 1.0)
        ));
        // And back.
        let u = unbend_point(&two, Point::new(-2.0, 0.0), 2.0);
        assert!(near(u, Point::new(0.0, 2.0)), "{u:?}");
    }

    /// The three ways the parts give (#4804): two pins pulled apart to
    /// twice their distance. Rigid keeps a point beside them at its own
    /// distance (parts only turn and move), Flexible takes it twice as far
    /// (parts grow with the pins), and Distort with three pins follows a
    /// stretch along one axis only, which neither of the others can.
    #[test]
    fn rigid_flexible_and_distort_give_differently() {
        let pins = [
            Pin {
                from: Point::new(-1.0, 0.0),
                to: Point::new(-2.0, 0.0),
            },
            Pin {
                from: Point::new(1.0, 0.0),
                to: Point::new(2.0, 0.0),
            },
        ];
        let v = Point::new(0.0, 1.0);
        let rigid = bend_point_as(&pins, v, 2.0, Stiffness::Rigid);
        let flexible = bend_point_as(&pins, v, 2.0, Stiffness::Flexible);
        assert!(near(rigid, Point::new(0.0, 1.0)), "{rigid:?}");
        assert!(near(flexible, Point::new(0.0, 2.0)), "{flexible:?}");
        // A stretch to twice the width, the height kept.
        let three = [
            Pin {
                from: Point::new(0.0, 0.0),
                to: Point::new(0.0, 0.0),
            },
            Pin {
                from: Point::new(10.0, 0.0),
                to: Point::new(20.0, 0.0),
            },
            Pin {
                from: Point::new(0.0, 10.0),
                to: Point::new(0.0, 10.0),
            },
        ];
        let got = bend_point_as(&three, Point::new(5.0, 5.0), 2.0, Stiffness::Distort);
        assert!(near(got, Point::new(10.0, 5.0)), "{got:?}");
        // A pin's own point goes where the pin goes in every mode, and
        // unbending takes it back.
        for how in Stiffness::ALL {
            assert!(near(bend_point_as(&pins, Point::new(1.0, 0.0), 2.0, how), Point::new(2.0, 0.0)));
            let back = unbend_point_as(&pins, flexible, 2.0, how);
            let there = bend_point_as(&pins, back, 2.0, how);
            assert!((there - flexible).hypot() < 1e-3, "{how:?}");
        }
    }

    #[test]
    fn pins_left_in_place_change_nothing() {
        let pins = [
            Pin {
                from: Point::new(0.0, 0.0),
                to: Point::new(0.0, 0.0),
            },
            Pin {
                from: Point::new(50.0, 10.0),
                to: Point::new(50.0, 10.0),
            },
            Pin {
                from: Point::new(20.0, 40.0),
                to: Point::new(20.0, 40.0),
            },
        ];
        for v in [Point::new(7.0, 3.0), Point::new(-20.0, 60.0)] {
            assert!(near(bend_point(&pins, v, 2.0), v));
        }
    }

    /// A long bar held at its left end, its right end dragged up: the
    /// left stays, the right rises, the middle bends between, and the
    /// straight sides become curves.
    #[test]
    fn a_bar_bends_between_its_pins() {
        let bar = kurbo::Rect::new(0.0, 0.0, 100.0, 10.0).to_path(0.1);
        let pins = [
            Pin {
                from: Point::new(5.0, 5.0),
                to: Point::new(5.0, 5.0),
            },
            Pin {
                from: Point::new(95.0, 5.0),
                to: Point::new(85.0, 45.0),
            },
        ];
        let page = Affine::translate((20.0, 30.0));
        let pins_page: Vec<Pin> = pins
            .iter()
            .map(|p| Pin {
                from: page * p.from,
                to: page * p.to,
            })
            .collect();
        let bent = bend_path(&bar, page, &pins_page, 2.0);
        assert_eq!(bent.segments().count(), 4 * PIECES);
        // The bottom side: its start held, its end raised, its middle in
        // between.
        let start = segment_point(&bent, 0, 0.0);
        let end = segment_point(&bent, PIECES - 1, 1.0);
        let mid = segment_point(&bent, PIECES / 2, 0.0);
        assert!((start.y - 0.0).abs() < 3.0, "{start:?}");
        assert!(end.y > 30.0, "{end:?}");
        assert!(mid.y > start.y + 2.0 && mid.y < end.y - 2.0, "{mid:?}");
        assert!(bent
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::ClosePath)));
    }

    #[test]
    fn a_group_bends_with_its_members() {
        let mut id = tracedraw_core::id::IdSource::default();
        let path = kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(0.1);
        let child = Shape::new(id.shape(), ShapeKind::Path { path, closed: true });
        let mut group = Shape::new(
            id.shape(),
            ShapeKind::Group {
                children: vec![child],
            },
        );
        let pins = [Pin {
            from: Point::new(0.0, 0.0),
            to: Point::new(5.0, 0.0),
        }];
        assert!(bend_shape(&mut group, Affine::IDENTITY, &pins, 2.0));
        let b = group.bounds();
        assert!(
            (b.x0 - 5.0).abs() < 1e-6 && (b.x1 - 15.0).abs() < 1e-6,
            "{b:?}"
        );
    }
}
