//! Object > Insert > Impact Lines (#4850): the burst of lines that marks a
//! blow, a shout or speed, made as one filled curve of many rays. Radial
//! rays point at an empty middle; parallel lines run side by side, as
//! speed lines. The rays can taper to a point or keep their width, and
//! their length and width can vary at random. The result is an ordinary
//! curve, so it can be recoloured, reshaped or cut like any other.

use crate::app::App;
use crate::i18n::tr;
use crate::ui::dialogs::{ok_cancel, window};
use crate::ui::btn_icons::IconUi;
use crate::ui::field::NumField;
use crate::ui::tips::RichTip;
use egui::Context;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::{BezPath, Point, Vec2};
use tracedraw_core::style::Fill;
use tracedraw_core::{Color, Command, ShapeId};

/// The dialog's settings, kept for the next impact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    /// Parallel lines (speed lines) instead of rays round a middle.
    pub parallel: bool,
    /// Number of rays or lines.
    pub rays: u32,
    /// Outer diameter (radial) or length and height (parallel), mm.
    pub size: f64,
    /// Diameter of the empty middle (radial), mm.
    pub hole: f64,
    /// Width of a ray at its widest, mm.
    pub width: f64,
    /// How much the lengths vary at random, 0 to 100 %.
    pub length_var: f64,
    /// How much the widths vary at random, 0 to 100 %.
    pub width_var: f64,
    /// Rays narrow to a point at their inner end; otherwise they keep
    /// their width.
    pub taper: bool,
    /// Rotation, degrees counterclockwise.
    pub angle: f64,
    pub color: Color,
    /// Picks another random spread of lengths and widths.
    pub seed: u32,
}

impl Default for Impact {
    fn default() -> Self {
        Impact {
            parallel: false,
            rays: 48,
            size: 150.0,
            hole: 60.0,
            width: 3.0,
            length_var: 40.0,
            width_var: 50.0,
            taper: true,
            angle: 0.0,
            color: Color::BLACK,
            seed: 1,
        }
    }
}

/// A number from 0 to 1, the next of the sequence kept in `s`.
fn next(s: &mut u64) -> f64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    (*s >> 11) as f64 / (1u64 << 53) as f64
}

impl Impact {
    /// The rays as one path with one closed part a ray, around `c`.
    pub fn path(&self, c: Point) -> BezPath {
        let n = self.rays.clamp(1, 1000) as usize;
        let size = self.size.max(1.0);
        let lv = (self.length_var / 100.0).clamp(0.0, 1.0);
        let wv = (self.width_var / 100.0).clamp(0.0, 1.0);
        let width = self.width.max(0.01);
        let mut seed = 0x9E37_79B9_7F4A_7C15 ^ u64::from(self.seed).wrapping_mul(0x2545_F491_4F6C_DD1D);
        let rot = self.angle.to_radians();
        let turn = |p: Vec2| c + Vec2::new(p.x * rot.cos() - p.y * rot.sin(), p.x * rot.sin() + p.y * rot.cos());
        let mut out = BezPath::new();
        for i in 0..n {
            let w = width * (1.0 - wv * next(&mut seed));
            let shorten = lv * next(&mut seed);
            // In the ray's own frame: x from the inner end `a` to the
            // outer end `b`, the width across y.
            let (dir, side, a, b) = if self.parallel {
                // Lines side by side across the height, each its own
                // length, the right ends lined up.
                let y = if n == 1 {
                    0.0
                } else {
                    -size / 2.0 + size * i as f64 / (n - 1) as f64
                };
                let jitter = (size / n as f64) * 0.3 * (next(&mut seed) - 0.5);
                let start = -size / 2.0 + size * shorten;
                (
                    Vec2::new(1.0, 0.0),
                    Vec2::new(0.0, y + jitter),
                    start,
                    size / 2.0,
                )
            } else {
                let step = std::f64::consts::TAU / n as f64;
                let t = i as f64 * step + 0.4 * step * (next(&mut seed) - 0.5);
                let outer = size / 2.0;
                let inner = (self.hole / 2.0).clamp(0.0, outer * 0.98);
                // A shorter ray stops further from the middle.
                let a = inner + (outer - inner) * shorten * 0.8;
                (Vec2::new(t.cos(), t.sin()), Vec2::ZERO, a, outer)
            };
            let across = Vec2::new(-dir.y, dir.x) * (w / 2.0);
            let at = |x: f64| side + dir * x;
            let (p0, p1) = (at(a), at(b));
            out.move_to(turn(p1 + across));
            out.line_to(turn(p1 - across));
            if self.taper {
                out.line_to(turn(p0));
            } else {
                out.line_to(turn(p0 - across));
                out.line_to(turn(p0 + across));
            }
            out.close_path();
        }
        out
    }
}

impl App {
    pub fn open_impact_dialog(&mut self) {
        self.dialog = crate::ui::dialogs::Dialog::Impact(self.last_impact);
    }

    /// Insert impact lines made with `st` in the middle of the page as
    /// one filled curve, selected. One undo step.
    pub fn insert_impact(&mut self, st: &Impact) -> Option<ShapeId> {
        let layer = self.active_layer()?;
        self.last_impact = *st;
        let c = self.page_rect().center();
        let id = self.engine.new_shape_id();
        let mut s = Shape::new(
            id,
            ShapeKind::Path {
                path: st.path(c),
                closed: true,
            },
        );
        s.fill = Fill::Solid(st.color);
        s.stroke = None;
        s.name = Some(tr("impact.object_name"));
        self.run(Command::AddShape { layer, shape: s });
        self.select(vec![id]);
        Some(id)
    }
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut Impact, close: &mut bool) {
    let units = app.units;
    window(ctx, tr("impact.title")).show(ctx, |ui| {
        ui.set_width(300.0);
        let length = |ui: &mut egui::Ui, v: &mut f64, key: &str| {
            let mut u = units.from_mm(*v);
            if ui
                .add(
                    NumField::new(&mut u)
                        .range(0.0..=10000.0)
                        .speed(0.2)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::keyed(key))
                .changed()
            {
                *v = units.to_mm(u);
            }
        };
        let percent = |ui: &mut egui::Ui, v: &mut f64, key: &str| {
            ui.add(NumField::new(v).range(0.0..=100.0).speed(0.5).suffix(" %"))
                .rich_tip(crate::ui::tips::keyed(key));
        };
        egui::Grid::new("impact").num_columns(2).show(ui, |ui| {
            ui.label(tr("impact.kind"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.parallel, false, tr("impact.radial"))
                    .rich_tip(crate::ui::tips::keyed("impact.radial"));
                ui.radio_value(&mut st.parallel, true, tr("impact.parallel"))
                    .rich_tip(crate::ui::tips::keyed("impact.parallel"));
            });
            ui.end_row();
            ui.label(tr("impact.rays"));
            let mut n = f64::from(st.rays);
            if ui
                .add(NumField::new(&mut n).range(1.0..=1000.0).speed(0.5).max_decimals(0))
                .rich_tip(crate::ui::tips::keyed("impact.rays"))
                .changed()
            {
                st.rays = n.round().clamp(1.0, 1000.0) as u32;
            }
            ui.end_row();
            ui.label(tr("impact.size"));
            length(ui, &mut st.size, "impact.size");
            ui.end_row();
            if !st.parallel {
                ui.label(tr("impact.hole"));
                length(ui, &mut st.hole, "impact.hole");
                ui.end_row();
            }
            ui.label(tr("impact.width"));
            length(ui, &mut st.width, "impact.width");
            ui.end_row();
            ui.label(tr("impact.length_var"));
            percent(ui, &mut st.length_var, "impact.length_var");
            ui.end_row();
            ui.label(tr("impact.width_var"));
            percent(ui, &mut st.width_var, "impact.width_var");
            ui.end_row();
            ui.label(tr("impact.angle"));
            ui.add(
                NumField::new(&mut st.angle)
                    .range(-360.0..=360.0)
                    .speed(1.0)
                    .suffix("°"),
            )
            .rich_tip(crate::ui::tips::keyed("impact.angle"));
            ui.end_row();
            ui.label(tr("impact.color"));
            crate::ui::color_picker::color_button(ui, &mut st.color);
            ui.end_row();
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.taper, tr("impact.taper"))
                .rich_tip(crate::ui::tips::keyed("impact.taper"));
            if ui
                .ibutton("impact.shuffle")
                .rich_tip(crate::ui::tips::keyed("impact.shuffle"))
                .clicked()
            {
                st.seed = st.seed.wrapping_add(1);
            }
        });
        ui.add_space(6.0);
        if ok_cancel(ui, close) {
            let st = *st;
            app.insert_impact(&st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{PathEl, Shape as _};

    fn parts(p: &BezPath) -> usize {
        p.elements().iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count()
    }

    #[test]
    fn impact_lines_are_one_filled_curve_in_one_step() {
        let mut app = App::headless();
        let st = Impact::default();
        let id = app.insert_impact(&st).expect("impact");
        assert_eq!(app.selection, vec![id]);
        let s = app.doc().find_shape(id).expect("shape").clone();
        let ShapeKind::Path { path, closed } = &s.kind else {
            panic!("{:?}", s.kind);
        };
        assert!(*closed);
        assert_eq!(parts(path), 48, "one part a ray");
        assert_eq!(s.fill, Fill::Solid(Color::BLACK));
        // Centred on the page, as wide as the size at most.
        let b = path.bounding_box();
        let pc = app.page_rect().center();
        assert!((b.center() - pc).hypot() < 10.0, "{b:?}");
        assert!(b.width() <= st.size + st.width + 1e-6, "{b:?}");
        assert_eq!(app.last_impact, st);
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
    }

    #[test]
    fn the_middle_stays_empty_and_shuffle_changes_the_spread() {
        let st = Impact {
            hole: 80.0,
            ..Default::default()
        };
        let p = st.path(Point::ZERO);
        // Every point lies outside the empty middle (less the half width).
        for el in p.elements() {
            if let PathEl::MoveTo(q) | PathEl::LineTo(q) = el {
                assert!(q.to_vec2().hypot() >= 40.0 - st.width, "{q:?}");
            }
        }
        let other = Impact { seed: 2, ..st }.path(Point::ZERO);
        assert_ne!(p, other);
        // The same settings give the same lines.
        assert_eq!(p, st.path(Point::ZERO));
    }

    #[test]
    fn parallel_lines_line_up_on_the_right_and_can_keep_their_width() {
        let st = Impact {
            parallel: true,
            rays: 10,
            size: 100.0,
            taper: false,
            width_var: 0.0,
            ..Default::default()
        };
        let p = st.path(Point::ZERO);
        assert_eq!(parts(&p), 10);
        let b = p.bounding_box();
        assert!((b.x1 - 50.0).abs() < 1e-6, "{b:?}");
        // Four corners a line when it keeps its width.
        let lines = p.elements().iter().filter(|e| matches!(e, PathEl::LineTo(_))).count();
        assert_eq!(lines, 30);
    }
}
