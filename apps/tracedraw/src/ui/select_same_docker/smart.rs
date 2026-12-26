//! Review one selection change before extending the current selection.
use super::{record, tr, trf, App, Ui};
use crate::assistant::smart_select::{preview::Preview, SmartSelectCondition as By};
use crate::ui::btn_icons::Ib;
use crate::ui::tips::RichTip;
use std::sync::Arc;

pub(super) fn toggle(ui: &mut Ui, id: egui::Id) -> egui::Response {
    let mut expanded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let toggle = ui
        .add(Ib::new("select.smart_select").small().selected(expanded))
        .rich_tip(tr("select.hint"));
    record(&toggle, "select.smart_select");
    if toggle.clicked() {
        expanded = !expanded;
        ui.data_mut(|d| {
            d.insert_temp(id, expanded);
            d.remove::<Arc<Preview>>(id.with("preview"));
        });
    }
    toggle
}

/// Show only one set of controls. The regular Select Same action replaces the
/// selection immediately, while this mode only adds objects after a preview.
pub(super) fn show(app: &mut App, ui: &mut Ui, id: egui::Id) -> bool {
    if !ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return false;
    }
    let pending = id.with("preview");
    let mut plan = ui
        .data(|d| d.get_temp::<Arc<Preview>>(pending))
        .filter(|p| p.current(app));
    ui.add_space(6.0);
    ui.label(tr("select.hint"));
    ui.add_space(4.0);
    let ready = app.has_document() && !app.selection.is_empty();
    let width = ui.available_width();
    let size = egui::vec2(
        if width >= 250.0 {
            (width - ui.spacing().item_spacing.x) * 0.5
        } else {
            width
        },
        32.0,
    );
    ui.horizontal_wrapped(|ui| {
        for (by, key) in [
            (By::FillColor, "select.color_preview"),
            (By::FontSize, "select.size_preview"),
            (By::Layer, "select.layer_preview"),
            (By::Kind, "select.kind_preview"),
        ] {
            let active = plan.as_ref().is_some_and(|p| p.by == by);
            let button = ui
                .add_enabled(ready, Ib::new(key).selected(active).min_size(size))
                .rich_tip_always(tr(key));
            record(&button, key);
            if button.clicked() {
                plan = Some(Arc::new(Preview::new(app, by)));
            }
        }
    });
    if let Some(p) = &plan {
        let n = p.additions.len();
        let label = match (n, p.all) {
            _ if !p.available => tr("select.unavailable"),
            (0, true) => tr("select.already_all"),
            (0, false) => tr("select.no_match"),
            _ => trf(
                if p.all {
                    "select.to_all"
                } else {
                    "select.to_add"
                },
                &[
                    ("n", &n.to_string()),
                    ("total", &(app.selection.len() + n).to_string()),
                ],
            ),
        };
        ui.add_space(8.0);
        ui.label(label);
        ui.add_space(4.0);
        let done = ui
            .push_id(
                (
                    app.engine.instance(),
                    app.engine.revision(),
                    app.page,
                    p.by as u8,
                ),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let apply = ui
                            .add_enabled(n > 0, Ib::new("select.expand_apply").min_size(size))
                            .rich_tip_always(tr("select.expand_apply"));
                        let cancel = ui
                            .add(Ib::new("select.expand_cancel").min_size(size))
                            .rich_tip_always(tr("select.expand_cancel"));
                        record(&apply, "select.expand_apply");
                        record(&cancel, "select.expand_cancel");
                        if apply.clicked() && !p.apply(app) {
                            app.status = tr("select.changed");
                        }
                        apply.clicked() || cancel.clicked()
                    })
                    .inner
                },
            )
            .inner;
        if done {
            plan = None;
        }
    }
    ui.data_mut(|d| match plan {
        Some(p) => {
            d.insert_temp(pending, p);
        }
        None => d.remove::<Arc<Preview>>(pending),
    });
    true
}
