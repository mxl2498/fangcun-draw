//! The pixels beneath a moving selection, kept between the frames of a
//! live drag (#4482). Every frame of a drag drew the whole page again,
//! the large picture and the thousands of objects below the dragged one
//! as well, though none of them moves: what lies beneath the first moved
//! object is the same picture each frame. Each band (or the whole
//! picture) keeps it once, when it reaches that object, and the next
//! frames of the same drag start from it at that object (#4518).
//!
//! Only for a drag the caller names (`Preview::scene`: the same scene is
//! the same drawing), with the same selection, page, view and drawing
//! settings; anything else draws as before.

use std::sync::{Arc, Mutex};

use tiny_skia::Pixmap;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::{Document, PageId, ShapeId};

use crate::{PaintLayer, RenderOptions};

/// At most this many bytes of kept pixels, for all the bands together.
const KEPT_BYTES: usize = 32 << 20;

#[derive(PartialEq, Clone, Debug)]
struct Key {
    scene: u64,
    doc: usize,
    page: PageId,
    /// The moved objects, as a sum of their ids mixed (in any order).
    moved: (usize, u64),
    view: (u64, u64, u64),
    width: u32,
    flags: [bool; 5],
}

/// Rows of the picture a band covers: where the view starts it and how
/// many.
type BandKey = (u64, u32);

struct Kept {
    key: Key,
    /// The first object a moved one is in (or is): `(layer, index)`.
    cut: (usize, usize),
    bands: Vec<(BandKey, Arc<Pixmap>)>,
    bytes: usize,
    /// When a frame last asked for them.
    #[cfg(not(target_arch = "wasm32"))]
    used: std::time::Instant,
}

/// Kept pixels nobody asked for this long are let go at the next picture
/// drawn without a drag.
#[cfg(not(target_arch = "wasm32"))]
const IDLE: std::time::Duration = std::time::Duration::from_secs(2);

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

/// Forget the kept drag pixels and the prepared drag scene (when the last
/// drawing closes, #5513).
pub(crate) fn clear() {
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    #[cfg(not(target_arch = "wasm32"))]
    {
        *PREPARED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
thread_local! {
    // How many band pictures this thread started from kept pixels.
    pub(crate) static RESTORED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A band of a drag frame: where drawing may start, and the pixels kept
/// for that place by an earlier frame of the same drag.
pub(crate) struct Band {
    key: Key,
    band: BandKey,
    pub cut: (usize, usize),
    pub saved: Option<Arc<Pixmap>>,
}

fn mix(id: ShapeId) -> u64 {
    // splitmix64: ids next to each other spread over all the bits.
    let mut z = id.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The band `opts` draws of a drag frame, `None` when it is not one the
/// kept pixels can serve.
pub(crate) fn look(
    doc: &Document,
    page: PageId,
    opts: &RenderOptions,
    layers: &[PaintLayer<'_>],
) -> Option<Band> {
    let preview = opts.preview.as_ref()?;
    let scene = preview.scene?;
    if opts.focus.is_some() {
        return None;
    }
    let key = Key {
        scene,
        doc: doc as *const Document as usize,
        page,
        moved: (
            preview.shapes.len(),
            preview.shapes.iter().fold(0u64, |a, id| a.wrapping_add(mix(*id))),
        ),
        view: (
            opts.view.zoom.to_bits(),
            opts.view.origin_x.to_bits(),
            opts.view.stretch_y.to_bits(),
        ),
        width: opts.width,
        flags: [
            opts.wireframe,
            opts.simulate_overprints,
            opts.complex_effects,
            opts.anti_alias,
            opts.draft,
        ],
    };
    let band = (opts.view.origin_y.to_bits(), opts.height);
    if let Some(k) = KEPT.lock().ok()?.as_mut().filter(|k| k.key == key) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            k.used = std::time::Instant::now();
        }
        let saved = k.bands.iter().find(|(b, _)| *b == band).map(|(_, p)| p.clone());
        return Some(Band {
            key,
            band,
            cut: k.cut,
            saved,
        });
    }
    // A new drag: where its first moved object lies, found outside the
    // lock, then kept for the other bands and frames.
    let cut = first_moved(layers, &preview.shapes);
    let mut kept = KEPT.lock().ok()?;
    match kept.as_ref() {
        Some(k) if k.key == key => {}
        _ => {
            *kept = Some(Kept {
                key: key.clone(),
                cut,
                bands: Vec::new(),
                bytes: 0,
                #[cfg(not(target_arch = "wasm32"))]
                used: std::time::Instant::now(),
            })
        }
    }
    Some(Band {
        key,
        band,
        cut,
        saved: None,
    })
}

impl Band {
    /// Keeps `pixels`, the band drawn up to the cut, for the next frames
    /// of the same drag, while there is room.
    pub(crate) fn keep(&self, pixels: &Pixmap) {
        let Ok(mut kept) = KEPT.lock() else {
            return;
        };
        let Some(k) = kept.as_mut().filter(|k| k.key == self.key) else {
            return;
        };
        let size = pixels.data().len();
        if k.bands.iter().any(|(b, _)| *b == self.band) || k.bytes + size > KEPT_BYTES {
            return;
        }
        k.bytes += size;
        k.bands.push((self.band, Arc::new(pixels.clone())));
    }
}

/// The first object of `layers`, in paint order, that is moved or holds a
/// moved object: `(layer, index)`; past the last layer when none is.
/// Hidden layers are not drawn, so not looked in.
fn first_moved(
    layers: &[PaintLayer<'_>],
    moved: &std::collections::HashSet<ShapeId>,
) -> (usize, usize) {
    fn holds(s: &Shape, moved: &std::collections::HashSet<ShapeId>) -> bool {
        moved.contains(&s.id)
            || match &s.kind {
                ShapeKind::Group { children } => children.iter().any(|c| holds(c, moved)),
                ShapeKind::ClipFrame { frame, contents } => {
                    holds(frame, moved) || contents.iter().any(|c| holds(c, moved))
                }
                _ => false,
            }
    }
    for (li, l) in layers.iter().enumerate().filter(|(_, l)| l.visible) {
        if let Some(si) = l.shapes.iter().position(|s| holds(s, moved)) {
            return (li, si);
        }
    }
    (layers.len(), 0)
}

/// A picture drawn without a drag: kept pixels unused for a while (the
/// drag is over) are let go.
pub(crate) fn idle() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut k) = KEPT.lock() {
        if k.as_ref().is_some_and(|k| k.used.elapsed() >= IDLE) {
            *k = None;
        }
        // The drag is over: its reach and boxes go too.
        if k.is_none() {
            if let Ok(mut p) = PREPARED.try_lock() {
                *p = None;
            }
        }
    }
}

/// Lets go of the kept pixels (a test starting clean).
#[cfg(test)]
pub(crate) fn forget() {
    if let Ok(mut k) = KEPT.lock() {
        *k = None;
    }
}

/// What one scene's page reaches and its objects' boxes, worked out once
/// for all the frames of a drag on it instead of once a frame (#4518).
#[cfg(not(target_arch = "wasm32"))]
type Prepared = Arc<((bool, f64), crate::PageBounds)>;

/// A drag's scene, drawing and page.
#[cfg(not(target_arch = "wasm32"))]
type SceneKey = (u64, usize, PageId);

#[cfg(not(target_arch = "wasm32"))]
static PREPARED: Mutex<Option<(SceneKey, Prepared)>> = Mutex::new(None);

/// The page's reach and boxes for a drag frame on `scene`, made by
/// `make` for the first frame and shared by the next ones.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prepared(
    doc: &Document,
    page: PageId,
    scene: u64,
    make: impl FnOnce() -> ((bool, f64), crate::PageBounds),
) -> Prepared {
    let key = (scene, doc as *const Document as usize, page);
    if let Some((_, p)) = PREPARED.lock().ok().and_then(|g| g.clone()).filter(|(k, _)| *k == key) {
        return p;
    }
    let p: Prepared = Arc::new(make());
    if let Ok(mut g) = PREPARED.lock() {
        *g = Some((key, p.clone()));
    }
    p
}
