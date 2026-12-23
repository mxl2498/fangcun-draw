//! More arrowheads for the arrowhead lists (#5444,
//! Options > Edit "More arrowheads"): heads drawn here once as outlines
//! and offered after the built-in ones, as heads of their own kind
//! (custom heads), so files keep them as any user-made head and every
//! export draws them. Off at first.

use crate::i18n::tr;
use tracedraw_core::geometry::BezPath;
use tracedraw_core::Arrowhead;

/// A closed outline through `points`, the tip on the right.
fn polygon(points: &[(f64, f64)]) -> BezPath {
    let mut p = BezPath::new();
    for (i, q) in points.iter().enumerate() {
        if i == 0 {
            p.move_to(*q);
        } else {
            p.line_to(*q);
        }
    }
    p.close_path();
    p
}

/// The heads, each with the key of its name.
pub fn heads() -> Vec<(&'static str, BezPath)> {
    let mut out = vec![
        ("arrowhead.slim", polygon(&[(0.0, 0.0), (-3.0, 0.5), (-3.0, -0.5)])),
        ("arrowhead.wide", polygon(&[(0.0, 0.0), (-0.8, 0.5), (-0.8, -0.5)])),
        (
            "arrowhead.barbed",
            polygon(&[(0.0, 0.0), (-1.4, 0.5), (-1.0, 0.0), (-1.4, -0.5)]),
        ),
        ("arrowhead.half", polygon(&[(0.0, 0.0), (-1.4, 0.5), (-1.4, 0.0)])),
        (
            "arrowhead.double",
            polygon(&[
                (0.0, 0.0),
                (-0.9, 0.5),
                (-0.9, 0.12),
                (-1.0, 0.5),
                (-1.9, 0.5),
                (-1.0, 0.0),
                (-1.9, -0.5),
                (-1.0, -0.5),
                (-0.9, -0.12),
                (-0.9, -0.5),
            ]),
        ),
        (
            "arrowhead.chevron",
            polygon(&[
                (0.0, 0.0),
                (-0.8, 0.5),
                (-1.1, 0.5),
                (-0.3, 0.0),
                (-1.1, -0.5),
                (-0.8, -0.5),
            ]),
        ),
        (
            "arrowhead.tail",
            polygon(&[
                (0.0, 0.5),
                (-0.6, 0.5),
                (-1.0, 0.0),
                (-0.6, -0.5),
                (0.0, -0.5),
                (-0.4, 0.0),
            ]),
        ),
        (
            "arrowhead.t_bar",
            polygon(&[
                (0.0, 0.5),
                (0.0, -0.5),
                (-0.15, -0.5),
                (-0.15, -0.06),
                (-1.0, -0.06),
                (-1.0, 0.06),
                (-0.15, 0.06),
                (-0.15, 0.5),
            ]),
        ),
        ("arrowhead.slash", polygon(&[(0.0, 0.5), (-0.15, 0.5), (-0.55, -0.5), (-0.4, -0.5)])),
        (
            "arrowhead.hexagon",
            polygon(&[
                (0.0, 0.0),
                (-0.29, 0.5),
                (-0.87, 0.5),
                (-1.15, 0.0),
                (-0.87, -0.5),
                (-0.29, -0.5),
            ]),
        ),
    ];
    // A star of five points, one pointing along the line.
    let mut star = Vec::new();
    for i in 0..10 {
        let a = std::f64::consts::PI * f64::from(i) / 5.0;
        let r = if i % 2 == 0 { 0.5 } else { 0.2 };
        star.push((r * a.cos() - 0.5, r * a.sin()));
    }
    out.push(("arrowhead.star", polygon(&star)));
    // A round-backed arrow: a point with an arc for its back.
    let mut round = BezPath::new();
    round.move_to((0.0, 0.0));
    round.line_to((-1.0, 0.5));
    round.quad_to((-0.6, 0.0), (-1.0, -0.5));
    round.close_path();
    out.push(("arrowhead.round_back", round));
    out
}

/// The heads as arrowheads, named in the interface language.
pub fn more_arrowheads() -> Vec<Arrowhead> {
    heads()
        .into_iter()
        .map(|(key, path)| Arrowhead::from_shape_path(&path, tr(key)))
        .filter(|a| a.is_custom())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5625: every head of the library has a picture for the lists that
    /// draw the heads: its outline inside the row, the line ending in it;
    /// a preset has none (it keeps its sign).
    #[test]
    fn the_library_heads_draw_in_a_list_row() {
        let row = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(120.0, 20.0));
        for h in more_arrowheads() {
            let (pieces, end) =
                crate::ui::dockers::drawn_head(&h, row).unwrap_or_else(|| panic!("{}", h.name()));
            assert!(!pieces.is_empty(), "{}", h.name());
            for q in pieces.iter().flatten() {
                assert!(row.expand(0.5).contains(*q), "{}: {q:?} outside the row", h.name());
            }
            assert!(row.contains(end) && end.x > row.left() + 7.0, "{}", h.name());
            let wide = pieces.iter().flatten().map(|q| q.x).fold(f32::MIN, f32::max)
                - pieces.iter().flatten().map(|q| q.x).fold(f32::MAX, f32::min);
            assert!(wide > 3.0, "{}: too small to see ({wide})", h.name());
        }
        assert!(crate::ui::dockers::drawn_head(&Arrowhead::Arrow, row).is_none());
    }

    /// #5444: every head of the library is a head with its own outline
    /// and name, one unit tall with its tip at the end point.
    #[test]
    fn the_library_heads_are_drawn_heads() {
        use tracedraw_core::geometry::Shape as _;
        let heads = more_arrowheads();
        assert_eq!(heads.len(), super::heads().len());
        for h in &heads {
            let Arrowhead::Custom { path, name } = h else {
                panic!("a drawn head");
            };
            assert!(!name.is_empty());
            let b = path.bounding_box();
            assert!((b.height() - 1.0).abs() < 1e-6, "{name}: {b:?}");
            assert!(b.x1.abs() < 1e-6, "{name}: tip at the end, {b:?}");
        }
        let mut names: Vec<&str> = heads.iter().map(|h| h.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), heads.len(), "each its own name");
    }
}
