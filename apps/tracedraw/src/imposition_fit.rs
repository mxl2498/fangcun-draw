//! Preview-only rectangular imposition. The print grid has its own limits and
//! scaling policy. Here a part never shrinks and a sheet may hold zero parts.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Job {
    pub item: (f64, f64),
    pub sheet: (f64, f64),
    pub gap: f64,
    pub bleed: f64,
    pub copies: u32,
    pub allow_turn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitError {
    InvalidItemSize,
    InvalidSheetSize,
    InvalidGap,
    InvalidBleed,
    InvalidCopies,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitPlan {
    pub columns: u32,
    pub rows: u32,
    pub rotated: bool,
    pub copies_per_sheet: u64,
    pub sheets: u32,
    pub unplaced_copies: u32,
    pub unused_width_mm: f64,
    pub unused_height_mm: f64,
}

impl Job {
    pub fn plan(self) -> Result<FitPlan, FitError> {
        let valid = |v: f64| v.is_finite() && v > 0.0;
        if !valid(self.item.0) || !valid(self.item.1) {
            return Err(FitError::InvalidItemSize);
        }
        if !valid(self.sheet.0) || !valid(self.sheet.1) {
            return Err(FitError::InvalidSheetSize);
        }
        if !self.gap.is_finite() || self.gap < 0.0 {
            return Err(FitError::InvalidGap);
        }
        if !self.bleed.is_finite() || self.bleed < 0.0 {
            return Err(FitError::InvalidBleed);
        }
        if self.copies == 0 {
            return Err(FitError::InvalidCopies);
        }
        let straight = self.grid(false);
        if self.allow_turn {
            let turned = self.grid(true);
            if turned.copies_per_sheet > straight.copies_per_sheet {
                return Ok(turned);
            }
        }
        Ok(straight)
    }

    fn grid(self, rotated: bool) -> FitPlan {
        let (w, h) = if rotated {
            (self.item.1, self.item.0)
        } else {
            self.item
        };
        let axis = |available: f64, trim: f64| {
            let cell = trim + 2.0 * self.bleed;
            let ratio = (available + self.gap) / (cell + self.gap);
            // Keep decimal exact fits, e.g. 0.3 / 0.1, from losing a place.
            let count = (ratio + 4.0 * f64::EPSILON * ratio).floor() as u32;
            let used = f64::from(count) * cell + f64::from(count.saturating_sub(1)) * self.gap;
            (count, (available - used).max(0.0))
        };
        let (columns, x) = axis(self.sheet.0, w);
        let (rows, y) = axis(self.sheet.1, h);
        let capacity = u64::from(columns) * u64::from(rows);
        let fits = capacity > 0;
        FitPlan {
            columns: if fits { columns } else { 0 },
            rows: if fits { rows } else { 0 },
            rotated,
            copies_per_sheet: capacity,
            sheets: if fits {
                u64::from(self.copies).div_ceil(capacity) as u32
            } else {
                0
            },
            unplaced_copies: if fits { 0 } else { self.copies },
            unused_width_mm: if fits { x } else { self.sheet.0 },
            unused_height_mm: if fits { y } else { self.sheet.1 },
        }
    }
}

impl FitPlan {
    /// Occupied places on sheet number n (one based), including a partial last sheet.
    pub fn on_sheet(self, copies: u32, n: u32) -> u32 {
        if n == 0 || n > self.sheets {
            return 0;
        }
        let previous = u64::from(n - 1).saturating_mul(self.copies_per_sheet);
        u64::from(copies)
            .saturating_sub(previous)
            .min(self.copies_per_sheet) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::{FitError, FitPlan, Job};

    fn fit_plan(
        w: f64,
        h: f64,
        width: f64,
        height: f64,
        gap: f64,
        bleed: f64,
        copies: u32,
    ) -> Result<FitPlan, FitError> {
        Job {
            item: (w, h),
            sheet: (width, height),
            gap,
            bleed,
            copies,
            allow_turn: true,
        }
        .plan()
    }

    #[test]
    fn turning_can_be_disabled_and_the_last_sheet_is_not_filled_twice() {
        let job = Job {
            item: (60.0, 40.0),
            sheet: (100.0, 120.0),
            gap: 0.0,
            bleed: 0.0,
            copies: 7,
            allow_turn: false,
        };
        let plan = job.plan().unwrap();
        assert!(!plan.rotated);
        assert_eq!((plan.columns, plan.rows, plan.sheets), (1, 3, 3));
        assert_eq!(plan.on_sheet(7, 1), 3);
        assert_eq!(plan.on_sheet(7, 3), 1);
        assert_eq!(plan.on_sheet(7, 4), 0);
        assert_eq!(plan.on_sheet(6, 2), 3);
    }

    #[test]
    fn decimal_fits_are_stable_and_a_real_overhang_is_rejected() {
        assert_eq!(
            fit_plan(0.1, 0.1, 0.3, 0.3, 0.0, 0.0, 9)
                .unwrap()
                .copies_per_sheet,
            9
        );
        assert_eq!(
            fit_plan(0.1, 0.1, 0.29, 0.3, 0.0, 0.0, 9)
                .unwrap()
                .copies_per_sheet,
            6
        );
        assert_eq!(
            fit_plan(1.0, 1.0, 200.0, 200.0, 0.0, 0.0, 1)
                .unwrap()
                .copies_per_sheet,
            40000
        );
    }

    #[test]
    fn rotation_is_chosen_only_when_it_fits_more() {
        let plan = fit_plan(60.0, 40.0, 100.0, 120.0, 0.0, 0.0, 7).unwrap();
        assert!(plan.rotated);
        assert_eq!((plan.columns, plan.rows, plan.copies_per_sheet), (2, 2, 4));
        assert_eq!((plan.sheets, plan.unplaced_copies), (2, 0));
        assert_eq!((plan.unused_width_mm, plan.unused_height_mm), (20.0, 0.0));
    }

    #[test]
    fn exact_fit_includes_gap_and_bleed_once_per_edge() {
        let plan = fit_plan(40.0, 30.0, 86.0, 66.0, 2.0, 1.0, 4).unwrap();
        assert!(!plan.rotated);
        assert_eq!((plan.columns, plan.rows, plan.copies_per_sheet), (2, 2, 4));
        assert_eq!((plan.sheets, plan.unplaced_copies), (1, 0));
        assert_eq!((plan.unused_width_mm, plan.unused_height_mm), (0.0, 0.0));
    }

    #[test]
    fn an_item_that_fits_in_neither_orientation_has_zero_capacity() {
        let plan = fit_plan(110.0, 70.0, 100.0, 60.0, 3.0, 2.0, 5).unwrap();
        assert_eq!((plan.columns, plan.rows, plan.copies_per_sheet), (0, 0, 0));
        assert_eq!((plan.sheets, plan.unplaced_copies), (0, 5));
        assert_eq!((plan.unused_width_mm, plan.unused_height_mm), (100.0, 60.0));
    }

    #[test]
    fn invalid_dimensions_are_rejected_instead_of_counted() {
        assert_eq!(
            fit_plan(0.0, 20.0, 100.0, 100.0, 0.0, 0.0, 1),
            Err(FitError::InvalidItemSize)
        );
        assert_eq!(
            fit_plan(20.0, 20.0, f64::NAN, 100.0, 0.0, 0.0, 1),
            Err(FitError::InvalidSheetSize)
        );
    }

    #[test]
    fn ties_keep_the_original_orientation_and_copies_round_up_to_sheets() {
        let plan = fit_plan(50.0, 50.0, 100.0, 100.0, 0.0, 0.0, 5).unwrap();
        assert!(!plan.rotated);
        assert_eq!((plan.copies_per_sheet, plan.sheets), (4, 2));
    }

    #[test]
    fn rotated_a4_run_has_a_partial_second_sheet() {
        let plan = fit_plan(60.0, 30.0, 210.0, 297.0, 0.0, 0.0, 30).unwrap();
        assert!(plan.rotated);
        assert_eq!((plan.columns, plan.rows, plan.sheets), (7, 4, 2));
        assert_eq!((plan.on_sheet(30, 1), plan.on_sheet(30, 2)), (28, 2));
        assert_eq!((plan.unused_width_mm, plan.unused_height_mm), (0.0, 57.0));
    }

    #[test]
    fn invalid_allowances_and_copy_counts_have_no_layout() {
        assert_eq!(
            fit_plan(20., 10., 100., 100., -1., 0., 1),
            Err(FitError::InvalidGap)
        );
        assert_eq!(
            fit_plan(20., 10., 100., 100., 0., f64::INFINITY, 1),
            Err(FitError::InvalidBleed)
        );
        assert_eq!(
            fit_plan(20., 10., 100., 100., 0., 0., 0),
            Err(FitError::InvalidCopies)
        );
    }
}
