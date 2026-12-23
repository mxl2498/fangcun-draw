//! Admission for predictable main render surfaces, not for all render memory.

use std::sync::atomic::{AtomicUsize, Ordering};
use tiny_skia::Pixmap;

/// Ordinary small and interactive subregion draws don't query the OS.
#[cfg(not(target_arch = "wasm32"))]
const LARGE_SURFACE: usize = 32 << 20;
#[cfg(not(target_arch = "wasm32"))]
const MIN_HEADROOM: usize = 64 << 20;
#[cfg(not(target_arch = "wasm32"))]
const MAX_HEADROOM: usize = 512 << 20;

static RENDER_BYTES: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn surface_bytes(width: u32, height: u32) -> Option<usize> {
    rgba_bytes(width, u64::from(height))
}

fn rgba_bytes(width: u32, rows: u64) -> Option<usize> {
    // Match tiny-skia's signed row stride constraint before allocating.
    if width > i32::MAX as u32 / 4 {
        return None;
    }
    let bytes = u64::from(width).checked_mul(rows)?.checked_mul(4)?;
    usize::try_from(bytes).ok()
}

/// Main output plus the surface bytes that can coexist with it. The
/// ordinary bands retain every padded result until assembly. Progressive
/// bands only retain one padded and one cropped result per active worker.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn band_peak_bytes(
    width: u32,
    height: u32,
    bands: &[(u32, u32, u32, u32)],
    progressive_workers: Option<u32>,
) -> Option<usize> {
    let rows = match progressive_workers {
        Some(workers) => {
            let largest = bands
                .iter()
                .map(|&(y0, y1, ry0, ry1)| u64::from(ry1 - ry0) + u64::from(y1 - y0))
                .max()
                .unwrap_or(0);
            largest.checked_mul(u64::from(workers))?
        }
        None => bands.iter().try_fold(0_u64, |sum, &(_, _, ry0, ry1)| {
            sum.checked_add(u64::from(ry1 - ry0))
        })?,
    };
    rgba_bytes(width, u64::from(height).checked_add(rows)?)
}

/// Reserve the final output plus the largest batch of padded bands that
/// will coexist with it. Try smaller batches before falling back to a
/// whole render, and preserve the ordinary schedule if the OS memory
/// query is unavailable.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn reserve_ordinary_bands(
    width: u32,
    height: u32,
    bands: &[(u32, u32, u32, u32)],
) -> Option<(usize, Reservation<'static>)> {
    reserve_ordinary_bands_with(
        &RENDER_BYTES,
        width,
        height,
        bands,
        crate::image_cache::system_budget,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn reserve_ordinary_bands_with<'a>(
    counter: &'a AtomicUsize,
    width: u32,
    height: u32,
    bands: &[(u32, u32, u32, u32)],
    memory: impl FnOnce() -> Option<(usize, usize, usize)>,
) -> Option<(usize, Reservation<'a>)> {
    bands.first()?;
    let full = band_peak_bytes(width, height, bands, None)?;
    let Some((physical, commit, total)) = (full >= LARGE_SURFACE).then(memory).flatten() else {
        return Some((bands.len(), Reservation { counter, bytes: 0 }));
    };
    let spare = (total / 16).clamp(MIN_HEADROOM, MAX_HEADROOM);
    let headroom = physical.min(commit);
    for count in (1..=bands.len()).rev() {
        let peak = if count == bands.len() {
            full
        } else {
            bands.chunks(count).try_fold(0_usize, |largest, batch| {
                Some(largest.max(band_peak_bytes(width, height, batch, None)?))
            })?
        };
        if let Some(reservation) = reserve_with(counter, peak, headroom, spare) {
            return Some((count, reservation));
        }
    }
    None
}

pub(crate) struct Reservation<'a> {
    counter: &'a AtomicUsize,
    bytes: usize,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.bytes != 0 {
            self.counter.fetch_sub(self.bytes, Ordering::Relaxed);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn reserve_with(
    counter: &AtomicUsize,
    bytes: usize,
    headroom: usize,
    spare: usize,
) -> Option<Reservation<'_>> {
    let limit = headroom.saturating_sub(spare);
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
            held.checked_add(bytes).filter(|&next| next <= limit)
        })
        .ok()?;
    Some(Reservation { counter, bytes })
}

/// Leave room for other work, counting the concurrent render plans as
/// promised memory even if the OS already sees some of their allocations.
/// The deliberately conservative overlap avoids betting on their timing.
pub(crate) fn reserve(bytes: usize) -> Option<Reservation<'static>> {
    #[cfg(not(target_arch = "wasm32"))]
    let memory = (bytes >= LARGE_SURFACE)
        .then(crate::image_cache::system_budget)
        .flatten();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((physical, commit, total)) = memory {
        let spare = (total / 16).clamp(MIN_HEADROOM, MAX_HEADROOM);
        return reserve_with(&RENDER_BYTES, bytes, physical.min(commit), spare);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = bytes;
    Some(Reservation {
        counter: &RENDER_BYTES,
        bytes: 0,
    })
}

/// Cached OS headroom after allowing for any outstanding large render plans.
/// This is system/process memory, not the graphics card's texture budget.
pub(crate) fn headroom() -> Option<usize> {
    let (physical, commit, _) = crate::image_cache::system_budget_recent()?;
    Some(
        physical
            .min(commit)
            .saturating_sub(RENDER_BYTES.load(Ordering::Relaxed)),
    )
}

/// On the desktop, use a fallible allocation on these large-surface paths.
/// Filling the already allocated vector cannot ask the allocator to grow.
pub(crate) fn pixmap(width: u32, height: u32) -> Option<Pixmap> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let bytes = surface_bytes(width, height)?;
        if bytes >= LARGE_SURFACE {
            let size = tiny_skia::IntSize::from_wh(width, height)?;
            let mut pixels = Vec::new();
            pixels.try_reserve_exact(bytes).ok()?;
            pixels.resize(bytes, 0);
            return Pixmap::from_vec(pixels, size);
        }
    }
    Pixmap::new(width, height)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_plans_share_the_available_headroom() {
        let held = AtomicUsize::new(0);
        let mib = 1 << 20;
        let first = reserve_with(&held, 96 * mib, 256 * mib, 64 * mib).expect("first plan fits");
        assert!(reserve_with(&held, 128 * mib, 256 * mib, 64 * mib).is_none());
        assert_eq!(held.load(Ordering::Relaxed), 96 * mib);
        drop(first);
        let second = reserve_with(&held, 128 * mib, 256 * mib, 64 * mib).expect("space returned");
        assert_eq!(held.load(Ordering::Relaxed), 128 * mib);
        drop(second);
        assert_eq!(held.load(Ordering::Relaxed), 0);
        assert!(reserve_with(&held, 32 * mib, 64 * mib, 64 * mib).is_none());
    }

    #[test]
    fn ordinary_bands_adapt_to_memory_without_abandoning_bands() {
        let held = AtomicUsize::new(0);
        let mib = 1 << 20;
        let width = 1 << 18; // One MiB per row.
        let bands = [(0, 16, 0, 20), (16, 32, 12, 36), (32, 48, 28, 52), (48, 64, 44, 64)];
        let (workers, plan) =
            reserve_ordinary_bands_with(&held, width, 64, &bands, || Some((256 * mib, 256 * mib, 1024 * mib)))
                .expect("all bands fit");
        assert_eq!(workers, 4);
        assert_eq!(held.load(Ordering::Relaxed), 152 * mib);
        drop(plan);
        let (workers, plan) =
            reserve_ordinary_bands_with(&held, width, 64, &bands, || Some((256 * mib, 172 * mib, 1024 * mib)))
                .expect("two bands fit the commit limit");
        assert_eq!(workers, 2);
        assert_eq!(held.load(Ordering::Relaxed), 108 * mib);
        assert!(reserve_ordinary_bands_with(&held, width, 64, &bands, || Some((256 * mib, 256 * mib, 1024 * mib))).is_none());
        drop(plan);
        assert_eq!(held.load(Ordering::Relaxed), 0);
        assert!(reserve_ordinary_bands_with(&held, width, 64, &bands, || Some((151 * mib, 256 * mib, 1024 * mib))).is_none());
        let (workers, plan) =
            reserve_ordinary_bands_with(&held, width, 64, &bands, || None).expect("unavailable memory reading");
        assert_eq!(workers, 4);
        assert_eq!(held.load(Ordering::Relaxed), 0);
        drop(plan);
    }

    #[test]
    fn a_small_ordinary_render_does_not_query_system_memory() {
        let held = AtomicUsize::new(0);
        let bands = [(0, 16, 0, 20), (16, 32, 12, 32)];
        let (workers, _plan) =
            reserve_ordinary_bands_with(&held, 1600, 32, &bands, || panic!("unexpected memory query"))
                .expect("small render");
        assert_eq!(workers, 2);
    }

    #[test]
    fn assembly_cost_includes_margins_and_the_live_progressive_crops() {
        let bands = [(0, 40, 0, 48), (40, 80, 32, 88), (80, 120, 72, 120)];
        assert_eq!(
            band_peak_bytes(100, 120, &bands, None),
            Some(400 * (120 + 48 + 56 + 48))
        );
        assert_eq!(
            band_peak_bytes(100, 120, &bands, Some(2)),
            Some(400 * (120 + 2 * (56 + 40)))
        );
        assert!(surface_bytes(u32::MAX, u32::MAX).is_none());
    }
}
