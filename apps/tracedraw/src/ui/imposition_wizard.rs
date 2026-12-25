//! A scratch calculator in Print > Layout. It deliberately has no apply
//! action: neither the artwork nor the active printer settings are edited.
use super::{dialogs::PrintState, field::NumField};
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::imposition_fit::{FitPlan, Job};
use crate::theme::Tokens;
use egui::{pos2, vec2, Rect, Stroke, StrokeKind, Ui};
use tracedraw_core::geometry::Size;

pub(super) fn show(app: &App, ui: &mut Ui, st: &PrintState) {
    ui.collapsing(tr("print.impose_preview"), |ui| fields(app, ui, st));
}

fn fields(app: &App, ui: &mut Ui, st: &PrintState) {
    let key = ui
        .id()
        .with(("impose_preview", app.engine.instance(), app.page));
    let (mut job, mut number) = ui
        .data(|d| d.get_temp::<(Job, u32)>(key))
        .unwrap_or_else(|| {
            let page = app
                .doc()
                .page(app.page)
                .map(|p| p.size)
                .unwrap_or(Size::new(210.0, 297.0));
            let paper = st.sheet_size_for(page).unwrap_or(page);
            (
                Job {
                    item: (page.width, page.height),
                    sheet: (paper.width, paper.height),
                    gap: st.gutter.max(0.0),
                    bleed: if st.bleed {
                        st.bleed_limit.max(0.0)
                    } else {
                        0.0
                    },
                    copies: st.copies.max(1),
                    allow_turn: true,
                },
                1,
            )
        });
    egui::Grid::new("fit_parameters")
        .num_columns(2)
        .spacing([8.0, 5.0])
        .show(ui, |ui| {
            for (label, size) in [
                ("print.impose_item", &mut job.item),
                ("print.sheet", &mut job.sheet),
            ] {
                ui.label(tr(label));
                ui.horizontal(|ui| {
                    millimetres(ui, &mut size.0, 0.01);
                    ui.label("x");
                    millimetres(ui, &mut size.1, 0.01);
                });
                ui.end_row();
            }
            for (label, value) in [
                ("grid_cut.gap", &mut job.gap),
                ("dialog.bleed", &mut job.bleed),
            ] {
                ui.label(tr(label));
                millimetres(ui, value, 0.0);
                ui.end_row();
            }
            ui.label(tr("print.copies"));
            ui.add(NumField::new(&mut job.copies).range(1..=1_000_000));
            ui.end_row();
        });
    ui.checkbox(&mut job.allow_turn, tr("tracecut.nest_turn"));
    if let Ok(plan) = job.plan() {
        if plan.unplaced_copies > 0 {
            number = 1;
            ui.strong(tr("print.impose_no_fit"));
        } else {
            number = number.clamp(1, plan.sheets);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("print.grid"));
                ui.strong(format!("{} x {}", plan.columns, plan.rows));
                ui.label(trf(
                    "print.up_n",
                    &[("n", &plan.copies_per_sheet.to_string())],
                ));
                ui.label(format!(
                    "{} {}°",
                    tr("print.rotation"),
                    if plan.rotated { 90 } else { 0 }
                ));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("print.impose_spare"));
                ui.label(format!(
                    "{:.2} x {:.2} mm",
                    plan.unused_width_mm, plan.unused_height_mm
                ));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(trf("print.sheets", &[("n", &plan.sheets.to_string())]));
                if plan.sheets > 1 {
                    ui.label(tr("print.sheet"));
                    ui.add(NumField::new(&mut number).range(1..=plan.sheets));
                }
                ui.label(format!(
                    "{} {}",
                    tr("print.copies"),
                    plan.on_sheet(job.copies, number)
                ));
            });
            sketch(ui, job, plan, number);
        }
    } else {
        ui.strong(tr("print.impose_no_fit"));
    }
    ui.data_mut(|d| d.insert_temp(key, (job, number)));
}

fn millimetres(ui: &mut Ui, value: &mut f64, low: f64) {
    ui.add(
        NumField::new(value)
            .range(low..=100_000.0)
            .max_decimals(2)
            .suffix(" mm")
            .width(82.0),
    );
}

fn sketch(ui: &mut Ui, job: Job, plan: FitPlan, number: u32) {
    let (area, _) = ui.allocate_exact_size(vec2(228.0, 148.0), egui::Sense::hover());
    let scale = (area.width() as f64 / job.sheet.0).min(area.height() as f64 / job.sheet.1);
    let pixels = |mm: f64| (mm * scale) as f32;
    let paper = Rect::from_center_size(
        area.center(),
        vec2(pixels(job.sheet.0), pixels(job.sheet.1)),
    );
    let p = ui.painter().with_clip_rect(paper);
    p.rect(
        paper,
        0.0,
        Tokens::field(),
        Stroke::new(1.0, Tokens::control_border()),
        StrokeKind::Inside,
    );
    let (w, h) = if plan.rotated {
        (job.item.1, job.item.0)
    } else {
        job.item
    };
    let step_x = w + 2.0 * job.bleed + job.gap;
    let step_y = h + 2.0 * job.bleed + job.gap;
    let count = plan.on_sheet(job.copies, number);
    // Merge subpixel rows and columns into occupied bands. Even a million
    // copies take at most two rectangles at this scale.
    let draw = |col: u32, row: u32, cols: u32, rows: u32| {
        let at = pos2(
            paper.left() + pixels(f64::from(col) * step_x),
            paper.top() + pixels(f64::from(row) * step_y),
        );
        let size = vec2(
            pixels(f64::from(cols) * step_x - job.gap),
            pixels(f64::from(rows) * step_y - job.gap),
        );
        let cell = Rect::from_min_size(at, size);
        p.rect_filled(cell, 0.0, Tokens::control_fill());
        p.rect_stroke(
            cell.shrink(pixels(job.bleed)),
            0.0,
            Stroke::new(1.0, Tokens::ACCENT),
            StrokeKind::Inside,
        );
    };
    if count > 2048 {
        let rows = count / plan.columns;
        if rows > 0 {
            draw(0, 0, plan.columns, rows);
        }
        let tail = count % plan.columns;
        if tail > 0 {
            draw(0, rows, tail, 1);
        }
    } else {
        for i in 0..count {
            draw(i % plan.columns, i / plan.columns, 1, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_leaves_the_drawing_and_print_job_alone() {
        let app = App::headless();
        let st = PrintState {
            copies: 12,
            ..PrintState::default()
        };
        let before = st.clone();
        let revision = app.engine.revision();
        let ctx = crate::theme::ui_context();
        for _ in 0..2 {
            let mut output = ctx.run_ui(Default::default(), |ui| fields(&app, ui, &st));
            output.textures_delta.clear();
            assert!(!output.shapes.is_empty());
        }
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(st, before);
    }
}
