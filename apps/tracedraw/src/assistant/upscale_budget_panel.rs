//! Offline review widget. Keep one instance across frames, with no stored callbacks.

#[path = "upscale_budget_demo.rs"]
mod demo;
pub(crate) use demo::section;

use super::{
    BudgetError, BudgetReview, Money, PendingBudget, SendRegion, Uncertain, UnresolvedBudget,
    UpscaleRequest,
};
use crate::assistant::scale_recommendation::{recommend, Reason};
use crate::i18n::{tr, trf};
use crate::ui::btn_icons::Ib;
use egui::Ui;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

/// The exact crop payload and the same scale policy used by the service preview.
/// Build a new review on a change of document, selection, service or limit.
pub(crate) struct BudgetPreview<'a> {
    pub document_id: &'a str,
    pub model: &'a str,
    pub payload: &'a [u8],
    pub region: SendRegion,
    pub ppi: [f64; 2],
    pub target: f64,
    pub scales: &'a [u32],
    pub max_output_pixels: Option<u64>,
}

pub struct BudgetPanel(State, u64);

enum State {
    Pending(PendingBudget),
    Unresolved(UnresolvedBudget),
    OverLimit(SendRegion, u32, Money, Money),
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
    // A press on a previous review must never approve a replacement at the same position.
    fn with_state(state: State) -> Self {
        static NEXT_REVIEW: AtomicU64 = AtomicU64::new(1);
        Self(state, NEXT_REVIEW.fetch_add(1, Ordering::Relaxed))
    }

    /// Quote locally only after R04 picks a supported enlargement. An image
    /// already at the target needs no review and cannot authorize a request.
    pub(crate) fn recommended(
        source: BudgetPreview<'_>,
        limit: Money,
        quote: impl FnOnce(&UpscaleRequest, SendRegion) -> Option<Money>,
    ) -> Result<Option<Self>, Reason> {
        let region = source.region;
        if !region.fits() {
            return Err(Reason::InvalidResolution);
        }
        let factor = recommend(
            source.ppi,
            source.target,
            region.pixels(),
            source.scales,
            source.max_output_pixels,
        )?;
        if factor == 1 {
            return Ok(None);
        }
        let mut request = UpscaleRequest {
            document_id: source.document_id.to_owned(),
            model: source.model.to_owned(),
            asset_sha256: format!("{:x}", Sha256::digest(source.payload)),
            factor,
        };
        if source.payload.is_empty() || request.validate().is_err() {
            return Ok(Some(Self::with_state(State::Invalid)));
        }
        // R03 validates the original fields, then trims both on the wire and in its job key.
        request.document_id = source.document_id.trim().to_owned();
        request.model = source.model.trim().to_owned();
        let Some(estimate) = quote(&request, region) else {
            return Ok(Some(Self::with_state(State::Invalid)));
        };
        Ok(Some(Self::new(request, region, estimate, limit)))
    }

    pub fn new(request: UpscaleRequest, region: SendRegion, estimate: Money, limit: Money) -> Self {
        let factor = request.factor;
        Self::with_state(
            match PendingBudget::prepare(request, region, estimate, limit) {
                Ok(pending) => State::Pending(pending),
                Err(BudgetError::OverLimit) => State::OverLimit(region, factor, estimate, limit),
                Err(_) => State::Invalid,
            },
        )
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
                details(
                    ui,
                    review.region,
                    review.request.factor,
                    review.estimate,
                    review.limit,
                );
                Some((
                    Action::Approve,
                    "assistant.budget_approve",
                    "assistant.preview_apply",
                ))
            }
            State::Unresolved(unresolved) => {
                let review = unresolved.review();
                details(
                    ui,
                    review.region,
                    review.request.factor,
                    review.estimate,
                    review.limit,
                );
                ui.strong(tr("assistant.budget_unknown"));
                Some((
                    Action::Lookup,
                    "assistant.budget_lookup",
                    "assistant.preview_btn",
                ))
            }
            State::OverLimit(region, factor, estimate, limit) => {
                details(ui, *region, *factor, *estimate, *limit);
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
            let choice = primary.and_then(|(action, key, icon)| {
                ui.push_id((self.1, key), |ui| {
                    ui.add(Ib::with_text(icon, tr(key))).clicked()
                })
                .inner
                .then_some(action)
            });
            if ui
                .push_id((self.1, "dialog.cancel"), |ui| {
                    ui.add(Ib::new("dialog.cancel")).clicked()
                })
                .inner
            {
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

fn details(ui: &mut Ui, region: SendRegion, factor: u32, estimate: Money, limit: Money) {
    ui.label(format!("{}: {factor}×", tr("toolbar.scale")));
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
    cost(ui, estimate, limit);
}

fn cost(ui: &mut Ui, estimate: Money, limit: Money) {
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
fn center(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == text => {
            Some(t.pos + t.galley.rect.center().to_vec2())
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| center(s, text)),
        _ => None,
    }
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

    fn source() -> BudgetPreview<'static> {
        BudgetPreview {
            document_id: " doc ",
            model: " mock/iris ",
            payload: b"selected area",
            region: SendRegion {
                source_width: 100,
                source_height: 80,
                x: 60,
                y: 50,
                width: 40,
                height: 30,
            },
            ppi: [320.0, 150.0],
            target: 300.0,
            scales: &[4, 2],
            max_output_pixels: Some(4_800),
        }
    }

    const CAP: Money = Money {
        currency: *b"USD",
        minor_units: 125,
    };

    #[test]
    fn quote_uses_the_actual_region_digest_and_smallest_supported_scale() {
        let mut review = BudgetPanel::recommended(source(), CAP, |request, region| {
            assert_eq!(request.document_id, "doc");
            assert_eq!(request.model, "mock/iris");
            assert_eq!(request.factor, 2);
            assert_eq!(
                request.asset_sha256,
                format!("{:x}", Sha256::digest(source().payload))
            );
            assert_eq!(region.pixels(), 1200);
            Some(CAP)
        })
        .unwrap()
        .unwrap();
        idle(&mut review);
        let mut sent = false;
        review.decide(
            Action::Approve,
            |approved| {
                assert_eq!(approved.estimate, CAP);
                assert_eq!(approved.limit, CAP);
                assert_eq!(approved.request.document_id, "doc");
                assert_eq!(approved.request.model, "mock/iris");
                assert_eq!(approved.request.factor, 2);
                sent = true;
                Ok(())
            },
            |_| panic!("queried"),
        );
        assert!(sent);
        no_dispatch(&mut review, Action::Approve);
    }

    #[test]
    fn no_work_or_unsupported_output_does_not_quote() {
        let skip = |_: &UpscaleRequest, _: SendRegion| -> Option<Money> { panic!("quoted") };
        let met = BudgetPreview {
            ppi: [300.0; 2],
            ..source()
        };
        assert!(matches!(BudgetPanel::recommended(met, CAP, skip), Ok(None)));
        let large = BudgetPreview {
            max_output_pixels: Some(4_799),
            ..source()
        };
        assert!(matches!(
            BudgetPanel::recommended(large, CAP, skip),
            Err(Reason::PixelLimit)
        ));
        let bad = BudgetPreview {
            model: "mock/iris\n",
            ..source()
        };
        assert!(matches!(
            BudgetPanel::recommended(bad, CAP, skip),
            Ok(Some(BudgetPanel(State::Invalid, _)))
        ));
        let empty = BudgetPreview {
            payload: &[],
            ..source()
        };
        assert!(matches!(
            BudgetPanel::recommended(empty, CAP, skip),
            Ok(Some(BudgetPanel(State::Invalid, _)))
        ));
    }

    #[test]
    fn refused_or_cancelled_recommendations_never_dispatch() {
        for price in [
            None,
            Some(Money {
                minor_units: 126,
                ..CAP
            }),
            Some(Money {
                currency: *b"EUR",
                ..CAP
            }),
            Some(CAP),
        ] {
            let mut panel = BudgetPanel::recommended(source(), CAP, |_, _| price)
                .unwrap()
                .unwrap();
            if price != Some(CAP) {
                no_dispatch(&mut panel, Action::Approve);
            }
            no_dispatch(&mut panel, Action::Cancel);
            assert!(panel.is_closed());
            no_dispatch(&mut panel, Action::Approve);
        }
    }

    #[test]
    fn a_press_on_an_old_quote_cannot_approve_a_new_one() {
        let ctx = crate::theme::ui_context();
        let mut approved = Vec::new();
        let mut render = |panel: &mut BudgetPanel, events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                panel.show(
                    ui,
                    |review| {
                        approved.push(review.estimate.minor_units);
                        Ok(())
                    },
                    |_| panic!("queried"),
                );
            });
            frame.textures_delta.clear();
            let label = tr("assistant.budget_approve");
            frame.shapes.iter().find_map(|s| center(&s.shape, &label))
        };
        let mut old = panel(100);
        let mut next = panel(125);
        let pos = render(&mut old, vec![]).unwrap();
        let click = |pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        render(&mut old, click(true));
        render(&mut next, vec![]);
        render(&mut next, click(false));
        assert!(!next.is_closed());
        render(&mut next, click(true));
        render(&mut next, click(false));
        assert_eq!(approved, [125]);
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
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 640.0),
            )),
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
        for value in [
            "100", "80", "60", "50", "40", "30", "1200", "109", "125", "USD",
        ] {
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
