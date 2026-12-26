//! A single, dismissible observation of a completed edit. Never runs on pointer motion.
use crate::app::{App, Drag};
use tracedraw_core::{
    document::ShapeKind,
    geometry::{Affine, Rect},
    PageId, ShapeId,
};

#[derive(Default, Debug, PartialEq, Eq)]
struct Risks {
    stretched: bool,
    low: bool,
    outside: bool,
}

pub struct Reminder {
    drawing: u64,
    page: PageId,
    revision: u64,
    selection: Vec<ShapeId>,
    risks: Risks,
}

fn stretched(t: Affine) -> bool {
    // Equal perpendicular columns describe a uniform scale, even after a
    // rotation or reflection. Length alone misses a stretch at 45 degrees.
    let [a, b, c, d, _, _] = t.as_coeffs();
    let x = a * a + b * b;
    let y = c * c + d * d;
    let tolerance = 1e-6 * x.max(y);
    (x - y).abs() > tolerance || (a * c + b * d).abs() > tolerance
}

fn outside(b: Rect, page: Rect) -> bool {
    const EPS: f64 = 1e-6;
    b.x0 < page.x0 - EPS || b.x1 > page.x1 + EPS || b.y0 < page.y0 - EPS || b.y1 > page.y1 + EPS
}

pub(crate) fn placed_ppi(t: Affine, rect: Rect, w: u32, h: u32) -> Option<[f64; 2]> {
    let [a, b, c, d, _, _] = t.as_coeffs();
    let across = rect.width().abs() * a.hypot(b) / 25.4;
    let down = rect.height().abs() * c.hypot(d) / 25.4;
    (across > 1e-9 && down > 1e-9).then(|| [f64::from(w) / across, f64::from(h) / down])
}

fn low(t: Affine, rect: Rect, w: u32, h: u32, minimum: f64) -> bool {
    placed_ppi(t, rect, w, h).is_some_and(|[x, y]| x.min(y) + 1e-8 < minimum)
}

fn low_in(shape: &tracedraw_core::Shape, parent: Affine, minimum: f64) -> bool {
    let t = parent * shape.transform;
    match &shape.kind {
        ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            ..
        } => low(t, *rect, *width_px, *height_px, minimum),
        ShapeKind::Group { children } => children.iter().any(|c| low_in(c, t, minimum)),
        ShapeKind::ClipFrame { frame, contents } => {
            low_in(frame, t, minimum) || contents.iter().any(|c| low_in(c, t, minimum))
        }
        _ => false,
    }
}

pub fn committed(app: &mut App, scale: Option<Affine>) {
    app.assistant_reminder = None;
    if !app.settings.assistant_panel || app.selection.is_empty() || !matches!(app.drag, Drag::None)
    {
        return;
    }
    let Some(slot) = app.docs.get(app.active_doc) else {
        return;
    };
    let page = app.page_rect();
    let mut risks = Risks::default();
    for &id in &app.selection {
        let (shape, parent) = if let Ok((_, shape)) = app.doc().shape(id) {
            (shape, Affine::IDENTITY)
        } else if let Some(shape) = app.doc().find_shape(id) {
            (
                shape,
                app.doc().parent_transform(id).unwrap_or(Affine::IDENTITY),
            )
        } else {
            continue;
        };
        risks.stretched |= scale.is_some_and(stretched);
        risks.outside |= outside(parent.transform_rect_bbox(shape.bounds()), page);
        risks.low |= low_in(shape, parent, app.settings.preflight.min_dpi);
        if risks.outside && risks.low {
            break;
        }
    }
    if risks != Risks::default() {
        app.assistant_reminder = Some(Reminder {
            drawing: slot.drawing,
            page: app.page,
            revision: app.engine.revision(),
            selection: app.selection.clone(),
            risks,
        });
    }
}

fn current(app: &App) -> Option<&Risks> {
    let notice = app.assistant_reminder.as_ref()?;
    (matches!(app.drag, Drag::None)
        && app.docs.get(app.active_doc)?.drawing == notice.drawing
        && app.page == notice.page
        && app.engine.revision() == notice.revision
        && app.selection == notice.selection)
        .then_some(&notice.risks)
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(risks) = current(app) else { return };
    if card(risks, ui) {
        app.assistant_reminder = None;
    }
}

fn card(risks: &Risks, ui: &mut egui::Ui) -> bool {
    use crate::i18n::tr;
    ui.separator();
    for (active, key) in [
        (risks.stretched, "shadow.stretch"),
        (risks.low, "preflight.check.low_res_bitmap"),
        (risks.outside, "preflight.check.off_page"),
    ] {
        if active {
            ui.colored_label(ui.visuals().warn_fg_color, tr(key));
        }
    }
    ui.add(crate::ui::btn_icons::Ib::with_text(
        "pixel.cancel",
        tr("macros.ignore"),
    ))
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_stretch_but_not_mirror_or_rotation() {
        let r = Affine::rotate(std::f64::consts::FRAC_PI_4);
        assert!(stretched(
            r * Affine::scale_non_uniform(2., 1.) * r.inverse()
        ));
        assert!(!stretched(r * Affine::scale_non_uniform(-2., 2.)));
        assert!(!stretched(r));
    }

    #[test]
    fn touching_edge_is_safe_but_partial_overflow_counts() {
        let page = Rect::new(0., 0., 100., 100.);
        assert!(!outside(page, page));
        assert!(outside(Rect::new(-0.1, 1., 10., 20.), page));
        assert!(outside(Rect::new(1., 1., 10., 100.1), page));
    }

    #[test]
    fn dpi_uses_both_placed_axes() {
        let rect = Rect::new(0., 0., 25.4, 25.4);
        let r = Affine::rotate(0.5);
        assert!(!low(r, rect, 200, 200, 200.));
        assert!(low(r, rect, 199, 200, 200.));
        assert!(low(
            r * Affine::scale_non_uniform(1., 2.),
            rect,
            200,
            200,
            200.
        ));
    }

    #[test]
    fn grouped_bitmap_uses_the_parent_scale() {
        use tracedraw_core::Shape;
        let bitmap = Shape::new(
            ShapeId(2),
            ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 25.4, 25.4),
                width_px: 300,
                height_px: 300,
                png: Vec::new().into(),
                fx: None,
            },
        );
        let mut group = Shape::new(
            ShapeId(1),
            ShapeKind::Group {
                children: vec![bitmap],
            },
        );
        assert!(!low_in(&group, Affine::IDENTITY, 200.0));
        group.transform = Affine::scale(2.0);
        assert!(low_in(&group, Affine::IDENTITY, 200.0));
    }

    #[test]
    fn repeated_moves_replace_the_notice_undo_and_ignore_are_scoped() {
        use tracedraw_core::geometry::Vec2;
        let mut app = App::headless();
        app.settings.assistant_panel = true;
        let add = |app: &mut App| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(10., 10., 30., 30.),
                    radius: 0.,
                    corners: None,
                })
                .expect("rectangle");
            app.select(vec![id]);
        };
        add(&mut app);
        app.nudge(Vec2::new(-11., 0.));
        assert!(current(&app).is_some_and(|r| r.outside));
        app.nudge(Vec2::new(-1., 0.));
        assert!(current(&app).is_some_and(|r| r.outside));
        app.undo();
        assert!(current(&app).is_none());
        app.nudge(Vec2::new(-12., 0.));
        assert!(current(&app).is_some());
        app.assistant_reminder = None;
        assert!(current(&app).is_none());
        app.new_document();
        add(&mut app);
        assert!(current(&app).is_none());
        app.nudge(Vec2::new(-11., 0.));
        assert!(current(&app).is_some_and(|r| r.outside));
        app.switch_document(0);
        assert!(current(&app).is_none());
    }
}
