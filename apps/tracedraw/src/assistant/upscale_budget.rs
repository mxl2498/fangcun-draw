//! Offline budget review only. Consent never replaces R03 idempotency.
//! A future submitter must use JobStore::submit with the same service and
//! request, including after an uncertain result. Never mint a retry key.

#[path = "upscale_budget_panel.rs"]
pub mod panel;

use super::upscale_job::UpscaleRequest;

/// Source coordinates in pixels. Width and height are the actual send size,
/// before enlargement. A full image starts at (0, 0) and spans the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendRegion {
    pub source_width: u32,
    pub source_height: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl SendRegion {
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    fn fits(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|end| end <= self.source_width)
            && self.y.checked_add(self.height).is_some_and(|end| end <= self.source_height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Money {
    pub currency: [u8; 3],
    pub minor_units: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BudgetError {
    InvalidRequest,
    InvalidRegion,
    InvalidCurrency,
    CurrencyMismatch,
    OverLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uncertain {
    Timeout,
    Unknown,
}

/// Only shared references to the pending snapshot leave the gate.
#[derive(Debug, PartialEq, Eq)]
pub struct BudgetReview {
    pub request: UpscaleRequest,
    pub region: SendRegion,
    pub estimate: Money,
    pub limit: Money,
}

#[derive(Debug)]
pub struct UnresolvedBudget {
    pub reason: Uncertain,
    review: Box<BudgetReview>,
}

impl UnresolvedBudget {
    pub fn review(&self) -> &BudgetReview {
        &self.review
    }

    /// A second confirmation permits a status lookup, never another submission.
    pub fn confirm_lookup<T>(self, lookup: impl FnOnce(&UpscaleRequest) -> T) -> T {
        lookup(&self.review.request)
    }
}

/// Not Clone: each decision consumes the pending review.
#[derive(Debug)]
pub struct PendingBudget(Box<BudgetReview>);

impl PendingBudget {
    /// The asset digest must identify the actual payload, not a parent image
    /// shared by different crops. R03 does not include coordinates in its key.
    pub fn prepare(
        request: UpscaleRequest,
        region: SendRegion,
        estimate: Money,
        limit: Money,
    ) -> Result<Self, BudgetError> {
        request.validate().map_err(|_| BudgetError::InvalidRequest)?;
        if !region.fits() {
            return Err(BudgetError::InvalidRegion);
        }
        for code in [estimate.currency, limit.currency] {
            if !code.iter().all(u8::is_ascii_uppercase) {
                return Err(BudgetError::InvalidCurrency);
            }
        }
        if estimate.currency != limit.currency {
            return Err(BudgetError::CurrencyMismatch);
        }
        if estimate.minor_units > limit.minor_units {
            return Err(BudgetError::OverLimit);
        }
        Ok(Self(Box::new(BudgetReview {
            request,
            region,
            estimate,
            limit,
        })))
    }

    pub fn review(&self) -> &BudgetReview {
        &self.0
    }

    pub fn cancel(self) {}

    /// Call only on explicit approval. An uncertain attempt returns the same
    /// snapshot for a new decision, never an authorization or a saved callback.
    pub fn confirm(
        self,
        simulate: impl FnOnce(&BudgetReview) -> Result<(), Uncertain>,
    ) -> Result<(), UnresolvedBudget> {
        simulate(self.review()).map_err(|reason| UnresolvedBudget {
            reason,
            review: self.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGION: SendRegion = SendRegion {
        source_width: 100,
        source_height: 80,
        x: 60,
        y: 50,
        width: 40,
        height: 30,
    };
    const PRICE: Money = Money {
        currency: *b"USD",
        minor_units: 125,
    };

    fn request() -> UpscaleRequest {
        UpscaleRequest {
            document_id: "doc".into(),
            asset_sha256: "ab".repeat(32),
            factor: 2,
            model: "detail".into(),
        }
    }

    #[test]
    fn exact_limit_allows_one_call_with_the_reviewed_snapshot() {
        let mut original = request();
        let pending = PendingBudget::prepare(original.clone(), REGION, PRICE, PRICE).unwrap();
        original.factor = 4;
        let review = pending.review();
        assert_eq!(review.request, request());
        assert_eq!(review.region, REGION);
        assert_eq!(review.region.pixels(), 1200);
        assert_eq!((review.estimate, review.limit), (PRICE, PRICE));
        let mut calls = Vec::new();
        pending
            .confirm(|sent| {
                calls.push((sent.request.clone(), sent.region, sent.estimate, sent.limit));
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, vec![(request(), REGION, PRICE, PRICE)]);
    }

    #[test]
    fn cancellation_consumes_review_without_dispatch() {
        let mut calls = 0;
        for approved in [false, true] {
            let pending = PendingBudget::prepare(request(), REGION, PRICE, PRICE).unwrap();
            if approved {
                pending.confirm(|_| {
                    calls += 1;
                    Ok(())
                }).unwrap();
            } else {
                pending.cancel();
            }
            assert_eq!(calls, u32::from(approved));
        }
    }

    #[test]
    fn uncertainty_requires_a_new_decision_on_the_same_request() {
        for reason in [Uncertain::Timeout, Uncertain::Unknown] {
            let pending = PendingBudget::prepare(request(), REGION, PRICE, PRICE).unwrap();
            let mut calls = 0;
            let unresolved = pending
                .confirm(|_| {
                    calls += 1;
                    Err(reason)
                })
                .unwrap_err();
            assert_eq!(unresolved.reason, reason);
            assert_eq!(calls, 1);
            assert_eq!(unresolved.review().request, request());
            assert_eq!(unresolved.review().region, REGION);
            let mut lookups = 0;
            unresolved.confirm_lookup(|original| {
                assert_eq!(original, &request());
                lookups += 1;
            });
            assert_eq!((calls, lookups), (1, 1));
        }
    }

    #[test]
    fn rejects_empty_outside_and_wrapping_regions() {
        for region in [
            SendRegion { width: 0, ..REGION },
            SendRegion { height: 0, ..REGION },
            SendRegion { source_width: 0, ..REGION },
            SendRegion { source_height: 0, ..REGION },
            SendRegion { x: 61, ..REGION },
            SendRegion { y: 51, ..REGION },
            SendRegion { x: u32::MAX, ..REGION },
            SendRegion { y: u32::MAX, ..REGION },
        ] {
            assert_eq!(
                PendingBudget::prepare(request(), region, PRICE, PRICE).unwrap_err(),
                BudgetError::InvalidRegion
            );
        }
    }

    #[test]
    fn full_image_pixel_count_is_wider_than_u32() {
        let full = SendRegion {
            source_width: 100_000,
            source_height: 100_000,
            x: 0,
            y: 0,
            width: 100_000,
            height: 100_000,
        };
        let pending = PendingBudget::prepare(request(), full, PRICE, PRICE).unwrap();
        assert_eq!(pending.review().region.pixels(), 10_000_000_000);
    }

    #[test]
    fn rejects_invalid_or_incomparable_prices_and_one_unit_over() {
        let check = |estimate, limit| {
            PendingBudget::prepare(request(), REGION, estimate, limit).unwrap_err()
        };
        let invalid = Money { currency: *b"U D", ..PRICE };
        let other = Money { currency: *b"EUR", ..PRICE };
        let lower = Money { minor_units: 124, ..PRICE };
        assert_eq!(check(invalid, PRICE), BudgetError::InvalidCurrency);
        assert_eq!(check(PRICE, invalid), BudgetError::InvalidCurrency);
        assert_eq!(check(PRICE, other), BudgetError::CurrencyMismatch);
        assert_eq!(check(PRICE, lower), BudgetError::OverLimit);
    }

    #[test]
    fn invalid_requests_cannot_reach_confirmation() {
        for bad in [
            UpscaleRequest { factor: 0, ..request() },
            UpscaleRequest { factor: 17, ..request() },
            UpscaleRequest { document_id: " ".into(), ..request() },
            UpscaleRequest { model: "bad\nmodel".into(), ..request() },
            UpscaleRequest { asset_sha256: "z".repeat(64), ..request() },
        ] {
            assert_eq!(
                PendingBudget::prepare(bad, REGION, PRICE, PRICE).unwrap_err(),
                BudgetError::InvalidRequest
            );
        }
    }
}
