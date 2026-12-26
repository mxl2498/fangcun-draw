//! Offline review widget. Keep one instance across frames, with no stored callbacks.

use super::{
    BudgetError, BudgetReview, Money, PendingBudget, SendRegion, Uncertain, UnresolvedBudget,
    UpscaleRequest,
};
use crate::i18n::{tr, trf};
use crate::ui::btn_icons::Ib;
use egui::Ui;

pub struct BudgetPanel(State);

enum State {
    Pending(PendingBudget),
    Unresolved(UnresolvedBudget),
    OverLimit(SendRegion, Money, Money),
    Invalid,
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Approve,
    Lookup,
    Cancel,
}

impl BudgetPanel {
    pub fn new(request: UpscaleRequest, region: SendRegion, estimate: Money, limit: Money) -> Self {
        Self(match PendingBudget::prepare(request, region, estimate, limit) {
            Ok(pending) => State::Pending(pending),
            Err(BudgetError::OverLimit) => State::OverLimit(region, estimate, limit),
            Err(_) => State::Invalid,
        })
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.0, State::Closed)
    }

    /// Both hooks are local simulations, invoked only on explicit button clicks.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        simulate: impl FnOnce(&BudgetReview) -> Result<(), Uncertain>,
        lookup: impl FnOnce(&UpscaleRequest),
    ) {
        let primary = match &self.0 {
            State::Pending(pending) => {
                let review = pending.review();
                details(ui, review.region, review.estimate, review.limit);
                Some((Action::Approve, "assistant.budget_approve"))
            }
            State::Unresolved(unresolved) => {
                let review = unresolved.review();
                details(ui, review.region, review.estimate, review.limit);
                ui.strong(tr("assistant.budget_unknown"));
                Some((Action::Lookup, "assistant.budget_lookup"))
            }
            State::OverLimit(region, estimate, limit) => {
                details(ui, *region, *estimate, *limit);
                ui.strong(tr("assistant.budget_over_limit"));
                None
            }
            State::Invalid => {
                ui.strong(tr("assistant.budget_invalid"));
                None
            }
            State::Closed => return,
        };
        let clicked = ui.horizontal_wrapped(|ui| {
            let choice = primary.and_then(|(action, key)| {
                ui.push_id(key, |ui| ui.add(Ib::new(key)).clicked())
                    .inner
                    .then_some(action)
            });
            if ui.add(Ib::new("dialog.cancel")).clicked() {
                Some(Action::Cancel)
            } else {
                choice
            }
        });
        if let Some(action) = clicked.inner {
            self.decide(action, simulate, lookup);
        }
    }

    fn decide(
        &mut self,
        action: Action,
        simulate: impl FnOnce(&BudgetReview) -> Result<(), Uncertain>,
        lookup: impl FnOnce(&UpscaleRequest),
    ) {
        let state = std::mem::replace(&mut self.0, State::Closed);
        match (state, action) {
            (State::Pending(pending), Action::Cancel) => pending.cancel(),
            (_, Action::Cancel) => {}
            (State::Pending(pending), Action::Approve) => {
                if let Err(unresolved) = pending.confirm(simulate) {
                    self.0 = State::Unresolved(unresolved);
                }
            }
            (State::Unresolved(unresolved), Action::Lookup) => unresolved.confirm_lookup(lookup),
            (unchanged, _) => self.0 = unchanged,
        }
    }
}

fn details(ui: &mut Ui, region: SendRegion, estimate: Money, limit: Money) {
    ui.label(trf(
        "assistant.budget_source",
        &[
            ("w", &region.source_width.to_string()),
            ("h", &region.source_height.to_string()),
        ],
    ));
    ui.label(trf(
        "assistant.budget_region",
        &[
            ("x", &region.x.to_string()),
            ("y", &region.y.to_string()),
            ("w", &region.width.to_string()),
            ("h", &region.height.to_string()),
            ("pixels", &region.pixels().to_string()),
        ],
    ));
    // The API supplies no currency exponent. Never assume two decimal places.
    ui.label(trf(
        "assistant.budget_cost",
        &[
            ("currency", &String::from_utf8_lossy(&estimate.currency)),
            ("estimate", &estimate.minor_units.to_string()),
            ("limit", &limit.minor_units.to_string()),
        ],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(estimate: u64) -> BudgetPanel {
        let request = UpscaleRequest {
            document_id: "doc".into(),
            asset_sha256: "ab".repeat(32),
            factor: 2,
            model: "detail".into(),
        };
        let region = SendRegion {
            source_width: 100,
            source_height: 80,
            x: 60,
            y: 50,
            width: 40,
            height: 30,
        };
        let limit = Money {
            currency: *b"USD",
            minor_units: 125,
        };
        let price = Money {
            minor_units: estimate,
            ..limit
        };
        BudgetPanel::new(request, region, price, limit)
    }

    fn idle(panel: &mut BudgetPanel) {
        let mut out = crate::theme::ui_context().run_ui(egui::RawInput::default(), |ui| {
            panel.show(ui, |_| panic!("sent"), |_| panic!("queried"));
        });
        out.textures_delta.clear();
    }

    fn no_dispatch(panel: &mut BudgetPanel, action: Action) {
        panel.decide(action, |_| panic!("sent"), |_| panic!("queried"));
    }

    #[test]
    fn narrow_review_draws_region_pixel_count_and_both_amounts() {
        fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, labels)),
                _ => {}
            }
        }
        let ctx = crate::theme::ui_context();
        let mut review = panel(109);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 640.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            review.show(ui, |_| panic!("sent"), |_| panic!("queried"));
        });
        out.textures_delta.clear();
        let mut labels = Vec::new();
        for shape in out.shapes {
            collect(&shape.shape, &mut labels);
        }
        let shown = labels.join(" ");
        for value in ["100", "80", "60", "50", "40", "30", "1200", "109", "125", "USD"] {
            assert!(shown.contains(value), "{value} missing from {shown}");
        }
        assert!(!review.is_closed());
    }

    #[test]
    fn cancel_and_over_limit_never_dispatch() {
        for estimate in [125, 126] {
            let mut panel = panel(estimate);
            idle(&mut panel);
            if estimate > 125 {
                assert!(matches!(panel.0, State::OverLimit(..)));
                no_dispatch(&mut panel, Action::Approve);
            }
            no_dispatch(&mut panel, Action::Lookup);
            no_dispatch(&mut panel, Action::Cancel);
            assert!(panel.is_closed());
            no_dispatch(&mut panel, Action::Approve);
        }
    }

    #[test]
    fn exact_limit_approval_is_consumed_once() {
        let mut panel = panel(125);
        let mut sends = 0;
        for _ in 0..2 {
            panel.decide(
                Action::Approve,
                |review| {
                    assert_eq!(review.region.pixels(), 1200);
                    assert_eq!(review.estimate, review.limit);
                    sends += 1;
                    Ok(())
                },
                |_| panic!("queried"),
            );
        }
        assert_eq!(sends, 1);
        assert!(panel.is_closed());
    }

    #[test]
    fn uncertainty_allows_only_a_separate_lookup_or_cancel() {
        for reason in [Uncertain::Timeout, Uncertain::Unknown] {
            for choice in [Action::Lookup, Action::Cancel] {
                let mut panel = panel(100);
                let mut original = None;
                panel.decide(
                    Action::Approve,
                    |review| {
                        original = Some(review.request.clone());
                        Err(reason)
                    },
                    |_| panic!("queried"),
                );
                assert!(original.is_some());
                idle(&mut panel);
                no_dispatch(&mut panel, Action::Approve);
                let mut queries = 0;
                panel.decide(
                    choice,
                    |_| panic!("resent"),
                    |request| {
                        assert_eq!(Some(request), original.as_ref());
                        queries += 1;
                    },
                );
                assert_eq!(queries, i32::from(choice == Action::Lookup));
                assert!(panel.is_closed());
                no_dispatch(&mut panel, Action::Lookup);
                no_dispatch(&mut panel, Action::Approve);
            }
        }
    }
}
