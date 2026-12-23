//! TraceDraw: a graphics card that is lost while the window is open (a
//! driver that restarted, a card taken away by the system) no longer
//! stops the program in the painter (#5610, see vendor/README.md).
//!
//! egui-wgpu panics when the card gives it no buffer to write a frame's
//! shapes to ("Failed to create staging buffer for index data"), which
//! is what a lost device answers. The application tells this module the
//! card is lost (from wgpu's device-lost callback); from then on no frame
//! is painted, and a panic of the painter raised by the loss itself is
//! taken as "not painted". The application then saves what it must and
//! starts again.

use std::sync::atomic::{AtomicBool, Ordering};

static LOST: AtomicBool = AtomicBool::new(false);

/// The card the window is drawn on is lost: paint no more frames.
pub fn note_card_lost() {
    LOST.store(true, Ordering::SeqCst);
}

/// Whether [`note_card_lost`] was called.
pub fn card_is_lost() -> bool {
    LOST.load(Ordering::SeqCst)
}

/// Runs `paint` while the card is there; `None` when the frame was not
/// painted: the card was lost before, or `paint` panicked and the card
/// is lost by then. Any other panic goes on.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn painted<R>(paint: impl FnOnce() -> R) -> Option<R> {
    painted_while(&LOST, paint)
}

fn painted_while<R>(lost: &AtomicBool, paint: impl FnOnce() -> R) -> Option<R> {
    if lost.load(Ordering::SeqCst) {
        return None;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(paint)) {
        Ok(r) => Some(r),
        Err(_) if lost.load(Ordering::SeqCst) => None,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_painted_while_the_card_is_there() {
        let lost = AtomicBool::new(false);
        assert_eq!(painted_while(&lost, || 7), Some(7));
    }

    #[test]
    fn no_frame_is_painted_once_the_card_is_lost() {
        let lost = AtomicBool::new(true);
        let mut ran = false;
        assert_eq!(painted_while(&lost, || ran = true), None);
        assert!(!ran);
    }

    /// The painter's own panic for a card lost during the frame is not
    /// the program's end.
    #[test]
    fn a_painter_stopped_by_the_loss_is_a_frame_not_painted() {
        let lost = AtomicBool::new(false);
        let got: Option<()> = painted_while(&lost, || {
            lost.store(true, Ordering::SeqCst);
            std::panic::resume_unwind(Box::new("Failed to create staging buffer"));
        });
        assert_eq!(got, None);
    }

    #[test]
    fn another_panic_of_the_painter_goes_on() {
        let lost = AtomicBool::new(false);
        let got = std::panic::catch_unwind(|| {
            painted_while(&lost, || -> () {
                std::panic::resume_unwind(Box::new("another error"));
            })
        });
        assert!(got.is_err());
    }
}
