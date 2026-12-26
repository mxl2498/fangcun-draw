#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    InvalidResolution,
    MissingScales,
    MissingLimit,
    InsufficientScale,
    PixelLimit,
}

pub(crate) fn recommend(
    ppi: [f64; 2],
    target: f64,
    pixels: u64,
    scales: &[u32],
    max_output_pixels: Option<u64>,
) -> Result<u32, Reason> {
    let [x, y] = ppi;
    if pixels == 0 || [x, y, target].iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(Reason::InvalidResolution);
    }
    let lower = x.min(y);
    // Allow rounding at the target without imposing an absolute PPI tolerance.
    let meets_target = |actual: f64| target - actual <= target * 1e-13;
    if meets_target(lower) {
        return Ok(1);
    }
    if !scales.iter().any(|&s| s > 0) {
        return Err(Reason::MissingScales);
    }
    let limit = max_output_pixels
        .filter(|&n| n > 0)
        .ok_or(Reason::MissingLimit)?;
    let scale = scales
        .iter()
        .copied()
        .filter(|&s| s > 1 && meets_target(lower * f64::from(s)))
        .min()
        .ok_or(Reason::InsufficientScale)?;
    if pixels > limit / u64::from(scale).pow(2) {
        return Err(Reason::PixelLimit);
    }
    Ok(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smallest_sufficient_scale_uses_the_lower_axis() {
        for (low, expected) in [
            (150.0, Ok(2)),
            (149.0, Ok(4)),
            (75.0, Ok(4)),
            (74.0, Err(Reason::InsufficientScale)),
        ] {
            for ppi in [[low, 320.0], [320.0, low]] {
                assert_eq!(
                    recommend(ppi, 300.0, 100, &[4, 0, 2, 4], Some(1600)),
                    expected
                );
            }
        }
    }

    #[test]
    fn no_service_needed_for_an_already_sufficient_image() {
        assert_eq!(recommend([300.0, 400.0], 300.0, 10, &[], None), Ok(1));
    }

    #[test]
    fn tiny_positive_ppi_still_requires_a_sufficient_scale() {
        let ppi = [1e-12; 2];
        assert_eq!(recommend(ppi, 4e-12, 1, &[2, 4], Some(16)), Ok(4));
        assert_eq!(
            recommend(ppi, 5e-12, 1, &[2, 4], Some(16)),
            Err(Reason::InsufficientScale)
        );
    }

    #[test]
    fn only_roundoff_is_tolerated_at_the_target() {
        let placed = 150.0 / ((1024.4 - 999.0) / 25.4);
        assert_eq!(recommend([placed; 2], 300.0, 1, &[2], Some(4)), Ok(2));
        let target = 0.1 + 0.2;
        assert_eq!(recommend([0.3; 2], target, 1, &[], None), Ok(1));
        assert_eq!(recommend([0.15; 2], target, 1, &[2], Some(4)), Ok(2));
        assert_eq!(
            recommend([0.15 - 1e-12; 2], target, 1, &[2], Some(4)),
            Err(Reason::InsufficientScale)
        );
    }

    #[test]
    fn recommendations_use_only_the_current_service_scales() {
        let check = |scales: &[u32]| recommend([100.0; 2], 300.0, 1, scales, Some(16));
        assert_eq!(check(&[3]), Ok(3));
        assert_eq!(check(&[2, 4]), Ok(4));
        assert_eq!(check(&[2]), Err(Reason::InsufficientScale));
    }

    #[test]
    fn unknown_capabilities_do_not_enable_upscaling() {
        let ppi = [150.0; 2];
        for scales in [&[][..], &[0][..]] {
            assert_eq!(
                recommend(ppi, 300.0, 1, scales, Some(4)),
                Err(Reason::MissingScales)
            );
        }
        for limit in [None, Some(0)] {
            assert_eq!(
                recommend(ppi, 300.0, 1, &[2], limit),
                Err(Reason::MissingLimit)
            );
        }
    }

    #[test]
    fn output_pixel_limit_is_inclusive_and_overflow_safe() {
        let check = |pixels, limit| recommend([150.0; 2], 300.0, pixels, &[2], Some(limit));
        assert_eq!(check(100, 400), Ok(2));
        assert_eq!(check(100, 399), Err(Reason::PixelLimit));
        assert_eq!(check(u64::MAX, u64::MAX), Err(Reason::PixelLimit));
    }

    #[test]
    fn invalid_inputs_are_not_treated_as_sufficient() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                recommend([bad, 300.0], 300.0, 1, &[], None),
                Err(Reason::InvalidResolution)
            );
            assert_eq!(
                recommend([300.0; 2], bad, 1, &[], None),
                Err(Reason::InvalidResolution)
            );
        }
        assert_eq!(
            recommend([300.0; 2], 300.0, 0, &[], None),
            Err(Reason::InvalidResolution)
        );
    }
}
