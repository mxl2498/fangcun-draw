//! Convert a Linux pinch's scale since its start into winit's log deltas.

#[derive(Debug, Default)]
pub(crate) struct PinchScale(Option<f64>);

impl PinchScale {
    pub(crate) fn begin(&mut self) {
        self.0 = Some(1.0);
    }

    pub(crate) fn update(&mut self, scale: f64) -> Option<f64> {
        let previous = self.0?;
        if !scale.is_finite() || scale <= 0.0 || scale == previous {
            return None;
        }
        self.0 = Some(scale);
        Some(scale.ln() - previous.ln())
    }

    pub(crate) fn end(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::PinchScale;

    #[test]
    fn pinch_updates_multiply_to_the_scale_since_the_start() {
        let mut pinch = PinchScale::default();
        assert_eq!(pinch.update(1.5), None);
        pinch.begin();
        let first = pinch.update(1.2).unwrap();
        let second = pinch.update(1.5).unwrap();
        assert!(((first + second).exp() - 1.5).abs() < 1e-10);
        assert_eq!(pinch.update(1.5), None);
        assert!((pinch.update(1.0).unwrap().exp() - 1.0 / 1.5).abs() < 1e-10);
    }

    #[test]
    fn invalid_updates_and_a_cancelled_gesture_do_not_carry_over() {
        let mut pinch = PinchScale::default();
        pinch.begin();
        assert_eq!(pinch.update(f64::NAN), None);
        assert_eq!(pinch.update(0.0), None);
        assert!((pinch.update(2.0).unwrap().exp() - 2.0).abs() < 1e-10);
        pinch.end();
        assert_eq!(pinch.update(1.5), None);
        pinch.begin();
        assert!((pinch.update(0.5).unwrap().exp() - 0.5).abs() < 1e-10);
    }
}
