//! Local rehearsal using the PNG example in the capability preview. Never
//! access provider settings, replace the drawing, or create a real job.
use super::{cost, BudgetPanel, BudgetPreview, Ib, Money, Reason, SendRegion, State, Uncertain};
use crate::app::App;
use crate::assistant::scale_recommendation::recommend;
use crate::i18n::{tr, trf};
use egui::{Id, Ui};
use std::sync::{Arc, Mutex};
use tracedraw_core::document::ShapeKind;

const EXAMPLE: &str = "mock/iris";
const PRICE: Money = Money {
    currency: *b"USD",
    minor_units: 100,
};
type Resolution = Result<([f64; 2], u64), &'static str>;
type Capabilities = (&'static str, u32, u32, u64);

#[derive(Default)]
struct Demo {
    limit: u64,
    source: Option<Id>,
    panel: Option<BudgetPanel>,
    notice: Option<&'static str>,
}

pub(crate) fn section(
    app: &App,
    ui: &mut Ui,
    resolution: impl FnOnce() -> Resolution,
    example: impl FnOnce(&str) -> Option<Capabilities>,
) {
    let id = ui.make_persistent_id("upscale_budget_demo");
    // egui clones handles, never an approval. Keep only this rehearsal
    // in temporary UI memory, without retaining PNG bytes.
    let shared = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Demo>>>(id).clone());
    let Ok(mut demo) = shared.lock() else { return };
    let response = egui::CollapsingHeader::new(tr("assistant.budget_demo"))
        .id_salt(id)
        .show(ui, |ui| {
            if let Err(key) = demo.draw(app, ui, resolution(), example(EXAMPLE)) {
                *demo = Demo::default();
                ui.label(tr(key));
            }
        });
    if response.body_returned.is_none() {
        demo.fold();
    }
}

fn reason_key(reason: Reason) -> &'static str {
    match reason {
        Reason::PixelLimit => "conn.scale_over",
        Reason::InsufficientScale => "conn.scale_short",
        Reason::MissingLimit => "conn.scale_limit_missing",
        Reason::MissingScales => "conn.scale_missing",
        Reason::InvalidResolution => "conn.scale_invalid",
    }
}

impl Demo {
    fn waiting(&self) -> bool {
        matches!(self.panel, Some(BudgetPanel(State::Unresolved(_), _)))
    }

    fn fold(&mut self) {
        // Hiding the section never settles an uncertain request.
        if !self.waiting() {
            *self = Self::default();
        }
    }

    fn draw(
        &mut self,
        app: &App,
        ui: &mut Ui,
        resolution: Resolution,
        service: Option<Capabilities>,
    ) -> Result<(), &'static str> {
        ui.strong(tr("assistant.budget_local"));
        let (ppi, pixels) = resolution?;
        let (formats, version, scale, max) = service.ok_or("conn.scale_missing")?;
        if !formats.split(',').any(|format| format.trim() == "PNG") {
            return Err("conn.cap_state_unsupported");
        }
        let id = app
            .selected_bitmap()
            .filter(|_| app.selection.len() == 1)
            .ok_or("conn.scale_select")?;
        let Some(ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        }) = app.doc().find_shape(id).map(|shape| &shape.kind)
        else {
            return Err("conn.scale_invalid");
        };
        let region = SendRegion {
            source_width: *width_px,
            source_height: *height_px,
            x: 0,
            y: 0,
            width: *width_px,
            height: *height_px,
        };
        if region.pixels() != pixels || png.is_empty() {
            return Err("conn.scale_invalid");
        }
        let target = app.settings.preflight.min_dpi;
        let instance = app.engine.instance();
        ui.label(format!("{EXAMPLE} · v{version}"));
        let [x, y] = ppi;
        ui.label(trf(
            "conn.scale_ppi",
            &[
                ("current", &x.min(y).to_string()),
                ("target", &target.to_string()),
            ],
        ));
        if recommend(ppi, target, pixels, &[scale], Some(max)).map_err(reason_key)? == 1 {
            return Err("conn.scale_met");
        }
        let stamp = Id::new((
            instance,
            app.page,
            app.engine.revision(),
            id,
            ppi.map(f64::to_bits),
            target.to_bits(),
            width_px,
            height_px,
            service,
        ));
        if self.source != Some(stamp) {
            *self = Self {
                source: Some(stamp),
                ..Self::default()
            };
        }
        let waiting = self.waiting();
        ui.push_id(stamp, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("assistant.budget_limit"));
                if ui
                    .add_enabled(
                        !waiting,
                        egui::DragValue::new(&mut self.limit).range(0..=10000),
                    )
                    .changed()
                {
                    self.panel = None;
                    self.notice = None;
                }
            })
        });
        let limit = Money {
            minor_units: self.limit,
            ..PRICE
        };
        if let Some(panel) = &mut self.panel {
            panel.show(
                ui,
                |_| Err(Uncertain::Timeout),
                |_| self.notice = Some("assistant.budget_checked"),
            );
            if panel.is_closed() {
                self.panel = None;
            }
        } else {
            cost(ui, PRICE, limit);
            if let Some(key) = self.notice {
                ui.label(tr(key));
            }
            if ui
                .push_id(stamp.with(self.limit), |ui| {
                    ui.add(Ib::new("assistant.preview_btn")).clicked()
                })
                .inner
            {
                let source = BudgetPreview {
                    document_id: &instance.to_string(),
                    model: EXAMPLE,
                    payload: png.as_slice(),
                    region,
                    ppi,
                    target,
                    scales: &[scale],
                    max_output_pixels: Some(max),
                };
                self.panel = BudgetPanel::recommended(source, limit, |_, _| Some(PRICE))
                    .map_err(reason_key)?;
                self.notice = None;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Pos2};
    use tracedraw_core::geometry::Rect;

    fn sample() -> (App, tracedraw_core::ShapeId) {
        let mut app = App::headless();
        app.settings.preflight.min_dpi = 300.;
        let pixels = image::RgbaImage::from_pixel(150, 150, image::Rgba([50, 80, 130, 255]));
        let bitmap = ShapeKind::Bitmap {
            rect: Rect::new(0., 0., 25.4, 25.4),
            width_px: 150,
            height_px: 150,
            png: crate::bitmap_fx::encode(&pixels).unwrap().into(),
            fx: None,
        };
        let first = app.new_shape(bitmap.clone()).unwrap();
        let second = app.new_shape(bitmap).unwrap();
        app.select(vec![first]);
        (app, second)
    }

    fn frame(
        ctx: &Context,
        app: &App,
        demo: &mut Demo,
        events: Vec<Event>,
        key: &str,
    ) -> Option<Pos2> {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            demo.draw(
                app,
                ui,
                Ok(([150.; 2], 22500)),
                Some(("PNG, JPEG", 1, 2, 4_000_000)),
            )
            .unwrap();
        });
        out.textures_delta.clear();
        let label = tr(key);
        out.shapes
            .iter()
            .find_map(|s| super::super::center(&s.shape, &label))
    }

    fn tap(ctx: &Context, app: &App, demo: &mut Demo, key: &str) {
        let pos = frame(ctx, app, demo, vec![], key).unwrap();
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(ctx, app, demo, vec![Event::PointerMoved(pos), click], key);
        }
    }

    #[test]
    fn demo_starts_at_zero_and_simulated_timeout_only_allows_a_lookup_or_cancel() {
        let (app, _) = sample();
        let original = app.doc().clone();
        let ctx = crate::theme::ui_context();
        let mut demo = Demo::default();
        tap(&ctx, &app, &mut demo, "assistant.preview_btn");
        assert!(matches!(
            demo.panel,
            Some(BudgetPanel(State::OverLimit(..), _))
        ));
        assert!(frame(&ctx, &app, &mut demo, vec![], "assistant.budget_approve").is_none());
        tap(&ctx, &app, &mut demo, "dialog.cancel");
        demo.limit = 100;
        tap(&ctx, &app, &mut demo, "assistant.preview_btn");
        tap(&ctx, &app, &mut demo, "assistant.budget_approve");
        demo.fold();
        assert!(matches!(
            demo.panel,
            Some(BudgetPanel(State::Unresolved(_), _))
        ));
        assert!(frame(&ctx, &app, &mut demo, vec![], "assistant.budget_approve").is_none());
        tap(&ctx, &app, &mut demo, "assistant.budget_lookup");
        assert!(demo.panel.is_none());
        assert_eq!(demo.notice, Some("assistant.budget_checked"));
        demo.fold();
        assert_eq!(demo.limit, 0);
        assert_eq!(app.doc(), &original);
    }

    #[test]
    fn changing_the_image_target_or_document_retires_the_review() {
        let (mut app, other) = sample();
        let ctx = crate::theme::ui_context();
        let mut demo = Demo::default();
        for change in 0..3 {
            frame(&ctx, &app, &mut demo, vec![], "assistant.preview_btn");
            demo.limit = 100;
            tap(&ctx, &app, &mut demo, "assistant.preview_btn");
            assert!(matches!(
                demo.panel,
                Some(BudgetPanel(State::Pending(_), _))
            ));
            match change {
                0 => app.select(vec![other]),
                1 => app.settings.preflight.min_dpi = 280.,
                _ => app = sample().0,
            }
            assert!(frame(&ctx, &app, &mut demo, vec![], "assistant.budget_approve").is_none());
            assert_eq!(demo.limit, 0);
            assert!(demo.panel.is_none());
        }
    }
}
