//! A width shape for new lines (#5521, Options > Curves): the lines the
//! drawing tools make (Freehand, 2-Point Line, Bezier, Pen, B-Spline,
//! Curvature Pen, Polyline, 3-Point Curve) take a variable-width outline
//! that tapers in, out, or both, at the width the Scale gives. The
//! outline stays the usual variable-width one: the Variable Outline tool
//! edits it, the curve's nodes still move, and files and exports keep it.
//! Off at first ("None").

use crate::app::App;
use tracedraw_core::{style::WidthNode, Command, ShapeId, ShapeKind};

/// How a new line's width runs along it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineProfile {
    /// The usual even outline.
    #[default]
    None,
    /// Full width at the start, a point at the end.
    TriangleIn,
    /// A point at the start, full width at the end.
    TriangleOut,
    /// Full width in the middle, a point at both ends.
    Ellipse,
}

impl LineProfile {
    pub const ALL: [LineProfile; 4] = [
        LineProfile::None,
        LineProfile::TriangleIn,
        LineProfile::TriangleOut,
        LineProfile::Ellipse,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LineProfile::None => "line_profile.none",
            LineProfile::TriangleIn => "line_profile.triangle_in",
            LineProfile::TriangleOut => "line_profile.triangle_out",
            LineProfile::Ellipse => "line_profile.ellipse",
        }
    }

    /// The share of the full width at `t` (0 start, 1 end).
    pub fn at(self, t: f64) -> f64 {
        match self {
            LineProfile::None => 1.0,
            LineProfile::TriangleIn => 1.0 - t,
            LineProfile::TriangleOut => t,
            LineProfile::Ellipse => (t * std::f64::consts::PI).sin(),
        }
        .max(0.0)
    }

    /// The width nodes of the shape at full width `width` (mm).
    pub fn nodes(self, width: f64) -> Vec<WidthNode> {
        if self == LineProfile::None {
            return Vec::new();
        }
        const N: usize = 16;
        (0..=N)
            .map(|i| {
                let t = i as f64 / N as f64;
                WidthNode::symmetric(t, (width * self.at(t)).max(width * 0.01))
            })
            .collect()
    }
}

impl App {
    /// A line just drawn takes the width shape of Options > Curves, in the
    /// step that made it; nothing when the shape is None, the line is
    /// closed or its outline already has widths of its own (a pen's
    /// pressure, a brush stroke).
    pub(crate) fn apply_line_profile(&mut self, id: ShapeId) {
        let profile = self.settings.line_profile;
        if profile == LineProfile::None {
            return;
        }
        let Some(s) = self.doc().find_shape(id) else {
            return;
        };
        if !matches!(s.kind, ShapeKind::Path { closed: false, .. }) {
            return;
        }
        let Some(mut st) = s.stroke.clone() else {
            return;
        };
        if !st.widths.is_empty() || st.painterly.is_some() {
            return;
        }
        let scale = self.settings.line_profile_scale_mm.max(0.01);
        st.width = scale;
        st.widths = profile.nodes(scale);
        let _ = self.engine.amend(&Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::BezPath;

    /// #5521: with a width shape chosen, a new line tapers as asked at the
    /// Scale's width, in the step that drew it; None leaves it even.
    #[test]
    fn a_new_line_takes_the_width_shape() {
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((90.0, 10.0));
        let even = app.add_drawn_line(line.clone()).expect("line");
        app.apply_line_profile(even);
        let st = app.doc().find_shape(even).unwrap().stroke.clone().unwrap();
        assert!(st.widths.is_empty(), "off at first");
        app.settings.line_profile = LineProfile::TriangleIn;
        app.settings.line_profile_scale_mm = 4.0;
        let mut other = BezPath::new();
        other.move_to((10.0, 50.0));
        other.line_to((90.0, 50.0));
        app.selection.clear();
        let id = app.add_drawn_line(other).expect("line");
        app.apply_line_profile(id);
        let st = app.doc().find_shape(id).unwrap().stroke.clone().unwrap();
        assert_eq!(st.width, 4.0);
        let first = st.widths.first().unwrap();
        let last = st.widths.last().unwrap();
        assert!((first.left + first.right - 4.0).abs() < 1e-9);
        assert!(last.left + last.right < 0.1, "a point at the end");
        // One undo takes the line and its shape away together.
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        for p in LineProfile::ALL {
            assert!(p.at(0.5) > 0.4, "{p:?}");
        }
        assert_eq!(LineProfile::Ellipse.nodes(2.0).len(), 17);
    }
}
