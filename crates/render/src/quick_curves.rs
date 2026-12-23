//! Options > Tools > Zoom/Pan > "Draw long curves simplified while the
//! view moves" (#4925): off at first. On, the quick pictures drawn while
//! the view pans or zooms draw each curve of many segments without
//! smoothing its edges (a fraction of the time on pages of hundreds of
//! long curves) and as short straight pieces a little coarser than the
//! full drawing would, its nodes, joins and ends kept where they are. Once the view rests the
//! page is drawn again at full quality; exports, prints and the rested
//! picture never use it.

use tracedraw_core::geometry::{Affine, BezPath, PathEl};

static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn the simplified long curves on or off.
pub fn set_quick_curves(on: bool) {
    ON.store(on, std::sync::atomic::Ordering::Relaxed);
    if !on {
        *SIMPLIFIED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

thread_local! {
    /// On for renders on this thread only, whatever the option says.
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether long curves are drawn simplified in the quick pictures.
pub fn quick_curves() -> bool {
    ON.load(std::sync::atomic::Ordering::Relaxed) || HERE.with(|h| h.get())
}

/// `f` with the simplified curves on for renders on this thread only
/// (the tests and the timing check).
pub fn with_quick_curves_here<T>(f: impl FnOnce() -> T) -> T {
    HERE.with(|h| h.set(true));
    let out = f();
    HERE.with(|h| h.set(false));
    out
}

/// A path with at least this many curved segments counts as long.
pub(crate) const LONG_CURVES: usize = 48;

/// How far a straight piece may stray from the curve, in screen pixels.
pub(crate) const TOLERANCE_PX: f64 = 0.75;

/// The number of curved segments of `path`.
pub(crate) fn curve_count(path: &BezPath) -> usize {
    path.elements()
        .iter()
        .filter(|e| matches!(e, PathEl::CurveTo(..) | PathEl::QuadTo(..)))
        .count()
}

/// Whether `path` is long enough to be simplified.
pub(crate) fn is_long(path: &BezPath) -> bool {
    curve_count(path) >= LONG_CURVES
}

/// `path` (in page units) as straight pieces within [`TOLERANCE_PX`] of
/// its curves once `screen` maps it on screen, when it is long; `None`
/// when it is short or `screen` gives no size. Every node, subpath start
/// and closing stays as it is, so joins, bends and the places a path
/// leaves the window draw the same as in the full picture.
///
/// The pieces are kept for the next quick pictures (#6464): a pan does
/// not change them (they are in page units), and zooms are taken in
/// steps of a quarter of a doubling, each worked out for the largest
/// scale of its step, so a zoom back to a scale seen before finds them.
/// They are kept by what the path holds, so an edited path is never
/// drawn from the pieces of its old shape.
pub(crate) fn simplified(path: &BezPath, screen: Affine) -> Option<std::sync::Arc<BezPath>> {
    if !is_long(path) {
        return None;
    }
    let [a, b, c, d, _, _] = screen.as_coeffs();
    let scale = (a * d - b * c).abs().sqrt();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let step = (scale.log2() * STEPS_PER_DOUBLING).ceil();
    if !step.is_finite() {
        return None;
    }
    let key = Key {
        content: content_hash(path),
        elements: path.elements().len(),
        step: step as i32,
    };
    if let Some(kept) = SIMPLIFIED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|k| k.pieces.get(&key).cloned())
    {
        return Some(kept);
    }
    let built = (step / STEPS_PER_DOUBLING).exp2().max(scale);
    let mut out = BezPath::new();
    tracedraw_core::geometry::flatten(path, TOLERANCE_PX / built, &mut |el| out.push(el));
    #[cfg(test)]
    FLATTENED.with(|n| n.set(n.get() + 1));
    let out = std::sync::Arc::new(out);
    let bytes = std::mem::size_of_val(out.elements());
    let mut kept = SIMPLIFIED.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(Kept::default);
    if kept.bytes + bytes > KEPT_BYTES {
        // Full: the pieces of the other zoom steps go first, so those of
        // the scale on screen stay whole; all of them if that is not
        // enough.
        kept.pieces.retain(|k, _| k.step == key.step);
        kept.bytes = kept
            .pieces
            .values()
            .map(|p| std::mem::size_of_val(p.elements()))
            .sum();
        if kept.bytes + bytes > KEPT_BYTES {
            kept.pieces.clear();
            kept.bytes = 0;
        }
    }
    if bytes <= KEPT_BYTES {
        kept.bytes += bytes;
        kept.pieces.insert(key, out.clone());
    }
    Some(out)
}

/// Zoom steps a doubling of the scale is split into, for the kept pieces.
const STEPS_PER_DOUBLING: f64 = 4.0;

/// How much the kept pieces may hold, in bytes; past it they are let go.
const KEPT_BYTES: usize = 64 << 20;

/// What a long path's simplified pieces are kept by.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    content: u64,
    elements: usize,
    step: i32,
}

/// The simplified pieces kept for the next quick pictures.
#[derive(Default)]
struct Kept {
    pieces: std::collections::HashMap<Key, std::sync::Arc<BezPath>>,
    bytes: usize,
}

static SIMPLIFIED: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);

#[cfg(test)]
thread_local! {
    /// Long paths flattened on this thread, for tests.
    static FLATTENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A hash of every element and point of `path`: quick, a few
/// multiplications a coordinate.
fn content_hash(path: &BezPath) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h = 0u64;
    let mut mix = |v: u64| h = (h.rotate_left(5) ^ v).wrapping_mul(K);
    for el in path.elements() {
        let (kind, points): (u64, &[tracedraw_core::geometry::Point]) = match el {
            PathEl::MoveTo(p) => (1, std::slice::from_ref(p)),
            PathEl::LineTo(p) => (2, std::slice::from_ref(p)),
            PathEl::QuadTo(a, b) => (3, &[*a, *b][..]),
            PathEl::CurveTo(a, b, c) => (4, &[*a, *b, *c][..]),
            PathEl::ClosePath => (5, &[][..]),
        };
        mix(kind);
        for p in points {
            mix(p.x.to_bits());
            mix(p.y.to_bits());
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{Point, Shape as _};

    /// A wavy open curve of `n` cubic segments across 100 mm.
    fn wave(n: usize) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        let step = 100.0 / n as f64;
        for i in 0..n {
            let x = i as f64 * step;
            let up = if i % 2 == 0 { 8.0 } else { -8.0 };
            p.curve_to((x + step / 3.0, up), (x + 2.0 * step / 3.0, up), (x + step, 0.0));
        }
        p
    }

    #[test]
    fn short_curves_stay_as_they_are() {
        assert!(simplified(&wave(LONG_CURVES - 1), Affine::scale(4.0)).is_none());
        assert!(simplified(&wave(LONG_CURVES), Affine::scale(4.0)).is_some());
    }

    #[test]
    fn a_long_curve_keeps_its_nodes_and_stays_within_the_tolerance() {
        let path = wave(64);
        let screen = Affine::scale(4.0);
        let quick = BezPath::clone(&simplified(&path, screen).expect("long"));
        assert!(quick.elements().iter().all(|e| matches!(e, PathEl::MoveTo(_) | PathEl::LineTo(_))));
        // Every node of the curve is a point of the simplified one.
        let points: Vec<Point> = quick.elements().iter().filter_map(|e| e.end_point()).collect();
        for el in path.elements() {
            let n = el.end_point().expect("node");
            assert!(points.iter().any(|q| (*q - n).hypot() < 1e-9), "{n:?} lost");
        }
        // The pieces stay within the tolerance of the curve, on screen.
        let full = screen * path.clone();
        for q in &points {
            let s = screen * *q;
            let near = full.segments().map(|seg| {
                use tracedraw_core::geometry::ParamCurveNearest;
                seg.nearest(s, 1e-6).distance_sq.sqrt()
            });
            assert!(near.fold(f64::MAX, f64::min) <= TOLERANCE_PX + 1e-6);
        }
        // The same box, give or take the tolerance.
        let (a, b) = (full.bounding_box(), (screen * quick.clone()).bounding_box());
        assert!((a.x0 - b.x0).abs() < 1.0 && (a.y0 - b.y0).abs() <= TOLERANCE_PX + 1e-6);
    }

    /// #6464: the pieces of a long curve are worked out once for the
    /// quick pictures: a pan and a zoom back to a scale seen before find
    /// them kept; a new zoom step or an edit of the curve works them out
    /// again.
    #[test]
    fn the_pieces_are_kept_across_pans_and_zooms_back() {
        let flattened = || FLATTENED.with(|n| n.get());
        let mut path = wave(97);
        path.apply_affine(Affine::translate((0.123, 4.56)));
        let at = |zoom: f64, x: f64| Affine::translate((x, 7.0)) * Affine::scale(zoom);
        let start = flattened();
        let first = simplified(&path, at(3.0, 0.0)).expect("long");
        assert_eq!(flattened(), start + 1);
        for x in [5.0, -40.0, 113.5] {
            let again = simplified(&path, at(3.0, x)).expect("long");
            assert!(std::sync::Arc::ptr_eq(&first, &again), "{x}");
        }
        assert_eq!(flattened(), start + 1);
        // A zoom to the next step, then back.
        simplified(&path, at(6.0, 0.0)).expect("long");
        assert_eq!(flattened(), start + 2);
        simplified(&path, at(3.0, 0.0)).expect("long");
        assert_eq!(flattened(), start + 2);
        // An edited curve is never drawn from its old pieces.
        let mut edited = path.clone();
        edited.apply_affine(Affine::translate((0.0, 0.5)));
        let moved = simplified(&edited, at(3.0, 0.0)).expect("long");
        assert_eq!(flattened(), start + 3);
        assert!(!std::sync::Arc::ptr_eq(&first, &moved));
    }

    #[test]
    fn the_option_is_off_at_first() {
        assert!(!quick_curves());
        assert!(with_quick_curves_here(quick_curves));
        assert!(!quick_curves());
    }
}
