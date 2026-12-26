//! Keeps the rasterized page as an egui texture, re-rendering only when the
//! document, view, canvas size or drag preview changed. While the view
//! moves (a pan, a scroll, a zoom) the last render is shown shifted or
//! scaled into place and the page is rendered anew once the view has
//! rested for a moment, so a page of thousands of objects pans smoothly.
//! A page that takes long to draw is drawn on a thread of its own: the
//! window keeps answering, showing the last picture moved into place,
//! until the new one is ready (#345).
//!
//! A zoom on the main canvas does not wait for the view to rest: the
//! last picture, scaled, looks blurry, so the page is rendered for the
//! new zoom on a thread at once. A zoom step that comes while that render
//! runs does not restart it: its picture is taken when ready (closer to
//! the zoom shown than the one before) and the next render starts at once
//! for the latest zoom, so a burst of wheel notches shows a sharper
//! picture every render and the last one about a render after the last
//! step.

#[cfg(not(target_arch = "wasm32"))]
mod pan_texture;

use crate::view::View;
use egui::{ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions};
use tracedraw_core::{geometry::Affine, Document, PageId, ShapeId};
use tracedraw_render::{render_page, Preview, RenderOptions, ViewTransform};
#[cfg(not(target_arch = "wasm32"))]
use tracedraw_render::{
    render_page_cancellable, render_page_on_one_thread_cancellable, render_page_progressive_visited,
};

/// How long the view must rest, seconds, before a moved view is
/// rendered anew instead of showing the last render moved into place.
pub const SETTLE_SECONDS: f64 = 0.12;

/// How long the drawing must rest at a revision, seconds, before a render
/// still running for an earlier one is asked to give up (#4233): a few
/// frames, enough to tell a drag that goes on from one that has stopped.
#[cfg(not(target_arch = "wasm32"))]
pub const REVISION_REST: f64 = 0.08;

/// The shortest wait, seconds, after the last step of a zoom before a
/// render still running for an earlier zoom is asked to give up: a few
/// frames, enough to tell a wheel that has stopped from one that goes on.
pub const ZOOM_SETTLE_MIN: f64 = 0.04;

/// How much longer than the gap between the last two steps of a zoom the
/// wait grows: notches a beat apart wait the shortest wait, slower turns
/// wait long enough that the render in flight still lands between the
/// notches.
pub const ZOOM_SETTLE_PACE: f64 = 1.5;

/// With Light zoom (Options > Tools > Zoom/Pan): how long the view rests
/// after a zoom before the drawing is drawn anew for it, seconds. Long
/// enough for the notches of one turn of the wheel to make one render.
pub const LIGHT_SETTLE_SECONDS: f64 = 0.3;

/// How long the view rests, seconds, on a quick picture of a page with
/// large procedural fills before it is drawn once more at full quality
/// (#4902).
#[cfg(not(target_arch = "wasm32"))]
const FINE_REST: f64 = 0.25;

/// A page turned to is drawn at once when the last picture took no
/// longer than this, seconds; else on its thread (#5113).
#[cfg(not(target_arch = "wasm32"))]
const PAGE_TURN_AT_ONCE: f64 = 0.05;

/// In tests, a render that took longer than this, seconds, makes the
/// next ones run on a thread of their own; the program draws every
/// picture after the first on its thread (#3440).
#[cfg(test)]
const SLOW_RENDER: f64 = 0.03;

/// How long the page's picture must have been the one asked for, seconds,
/// before the whole page is drawn small for the backdrop: while the
/// drawing or the view keeps changing no backdrop is drawn.
#[cfg(not(target_arch = "wasm32"))]
pub const BACKDROP_REST: f64 = 0.4;

/// How long until the backdrop is tried again when the pointer was
/// moving in the frame it came due, seconds.
#[cfg(not(target_arch = "wasm32"))]
const BACKDROP_IDLE: f64 = 0.1;

/// Largest side of the backdrop, pixels.
#[cfg(not(target_arch = "wasm32"))]
const BACKDROP_MAX: f64 = 2048.0;

/// What a backdrop shows: the drawing at a revision, drawn one way.
#[cfg(not(target_arch = "wasm32"))]
#[derive(PartialEq, Clone, Debug)]
struct BackKey {
    revision: u64,
    page: PageId,
    /// The part of the page it covers, thousandths of a millimetre.
    area: [i64; 4],
    size: (u32, u32),
    wireframe: bool,
    simulate_overprints: bool,
    complex_effects: bool,
    proof: bool,
}

/// The whole page drawn small (see [`Raster::backdrop`]).
#[cfg(not(target_arch = "wasm32"))]
struct Backdrop {
    texture: TextureHandle,
    key: BackKey,
    page_rect: tracedraw_core::geometry::Rect,
}

/// A backdrop being drawn on its thread.
#[cfg(not(target_arch = "wasm32"))]
struct BackJob {
    key: BackKey,
    page_rect: tracedraw_core::geometry::Rect,
    rx: std::sync::mpsc::Receiver<Option<ColorImage>>,
    /// Set to make the backdrop give up when it is no longer wanted
    /// (#4361).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// A render no longer waited for gives up (#4361): its picture could
/// never be taken, and on a large drawing it went on for seconds with
/// the drawing's copy, and the main render the render turn, so a drawing
/// closed in another tab kept the one left open slow.
#[cfg(not(target_arch = "wasm32"))]
impl Drop for BackJob {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Strips drawn ahead of a pan on a thread (#5459): beside the picture
/// of `key`, on the side the view moves towards, in that picture's pixels
/// (`origin` its view's origin). Kept in memory only, never sent to the
/// graphics card; a later pan at the same zoom of the same drawing takes
/// its edge from them instead of drawing it.
#[cfg(not(target_arch = "wasm32"))]
struct PanAhead {
    key: Key,
    origin: (f64, f64),
    /// The direction of the pan it was drawn for, as the drawing moved
    /// (right and down positive).
    dir: (i64, i64),
    /// The strips asked for: `(x, y, width, height)` in the picture's
    /// pixels, outside it.
    parts: Vec<(i64, i64, u32, u32)>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: Option<std::sync::mpsc::Receiver<Option<Vec<ColorImage>>>>,
    /// The strips once drawn, in the order of `parts`.
    images: Option<Vec<ColorImage>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PanAhead {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PanAhead {
    /// Takes the strips when the thread has finished them; never waits.
    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(images) => {
                    self.images = images;
                    self.rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.rx = None,
            }
        }
    }

    /// The pixels of the part `(x0, y0, w, h)` of a picture whose view's
    /// origin is `origin`, when one drawn strip holds all of it.
    fn part(&self, origin: (f64, f64), x0: u32, y0: u32, w: u32, h: u32) -> Option<ColorImage> {
        let images = self.images.as_ref()?;
        let (ox, oy) = (origin.0 - self.origin.0, origin.1 - self.origin.1);
        let (rx, ry) = (ox.round(), oy.round());
        if (ox - rx).abs() > 0.01 || (oy - ry).abs() > 0.01 {
            return None;
        }
        // A pixel at x in the new picture is at x - ox in the old one.
        let (px, py) = (i64::from(x0) - rx as i64, i64::from(y0) - ry as i64);
        for (&(sx, sy, sw, sh), img) in self.parts.iter().zip(images) {
            if px >= sx
                && py >= sy
                && px + i64::from(w) <= sx + i64::from(sw)
                && py + i64::from(h) <= sy + i64::from(sh)
                && img.size == [sw as usize, sh as usize]
            {
                let (cx, cy) = ((px - sx) as usize, (py - sy) as usize);
                let mut pixels = Vec::with_capacity(w as usize * h as usize);
                for row in 0..h as usize {
                    let from = (cy + row) * sw as usize + cx;
                    pixels.extend_from_slice(&img.pixels[from..from + w as usize]);
                }
                return Some(ColorImage::new([w as usize, h as usize], pixels));
            }
        }
        None
    }
}

/// The strips to draw ahead of a pan of `dx`, `dy` pixels (the drawing
/// moving right and down) beside a `w` by `h` picture (#5459): on each
/// side the view moves towards, a few times the step deep, at least 32
/// pixels and at most a quarter of the picture.
#[cfg(not(target_arch = "wasm32"))]
fn pan_ahead_parts(w: u32, h: u32, dx: i64, dy: i64) -> Vec<(i64, i64, u32, u32)> {
    let depth = |step: i64, side: u32| -> u32 {
        let most = (side / 4).max(1);
        ((step.unsigned_abs() * 3).max(32) as u32).min(most)
    };
    let mut out = Vec::new();
    if dx != 0 {
        let d = depth(dx, w);
        // The drawing moving right uncovers the left.
        let x = if dx > 0 { -i64::from(d) } else { i64::from(w) };
        out.push((x, 0, d, h));
    }
    if dy != 0 {
        let d = depth(dy, h);
        let y = if dy > 0 { -i64::from(d) } else { i64::from(h) };
        out.push((0, y, w, d));
    }
    out
}

/// A render running on its own thread: what it is for, and where its
/// picture will come from.
#[cfg(not(target_arch = "wasm32"))]
struct FinishedPicture {
    image: ColorImage,
    seconds: f64,
    from_bands: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct Job {
    key: Key,
    page_rect: Option<tracedraw_core::geometry::Rect>,
    rx: std::sync::mpsc::Receiver<Option<FinishedPicture>>,
    /// Set to make the render give up: the view zoomed on before it
    /// was ready (#2522).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The main canvas's picture a band of rows at a time as the bands
    /// come done (#2389): the first row of each and its pixels.
    bands: Option<std::sync::mpsc::Receiver<(u32, ColorImage)>>,
    /// The bands come so far, on a see-through texture the picture's
    /// size, shown over the last picture until the whole one is ready.
    incoming: Option<TextureHandle>,
    /// The rows of the picture the bands so far cover, first and past
    /// the last: the last picture is not shown under them (#3639).
    arrived: Vec<(u32, u32)>,
    /// The picture's size, pixels.
    size: (u32, u32),
    /// How the picture is laid on screen: document pixels (the Pixels
    /// view) as blocks.
    filter: TextureOptions,
    /// Drawn at full quality, every fill worked out pixel by pixel
    /// (#4902), not the quick picture shown at first.
    fine: bool,
}

/// Turns to render on a thread: one page job runs at a time in the whole
/// program (each holds a copy of the drawing and decodes on band threads
/// of its own; Multipage view used to start one per slow page at once,
/// and a job made stale kept running beside the next one). The page being
/// edited goes first: when it had to wait, the turn is kept for it for a
/// moment after the running job ends, and other pages wait.
#[cfg(not(target_arch = "wasm32"))]
struct Turns(std::sync::Mutex<TurnState>);

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct TurnState {
    busy: bool,
    /// The current page asked while a job ran.
    current_waits: bool,
    /// Until when a freed turn is kept for the current page.
    kept_until: Option<web_time::Instant>,
    /// Turns given to other pages, for tests.
    #[cfg(test)]
    to_others: usize,
}

/// How long a freed turn waits for the current page that asked for it.
#[cfg(not(target_arch = "wasm32"))]
const KEEP_FOR_CURRENT: std::time::Duration = std::time::Duration::from_secs(1);

#[cfg(not(target_arch = "wasm32"))]
impl Turns {
    const fn new() -> Self {
        Turns(std::sync::Mutex::new(TurnState {
            busy: false,
            current_waits: false,
            kept_until: None,
            #[cfg(test)]
            to_others: 0,
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, TurnState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The turn for the current page (`current`) or another one, unless a
    /// job holds it or it is kept for the current page.
    fn take(&'static self, current: bool) -> Option<Turn> {
        let mut st = self.state();
        if st.busy {
            st.current_waits |= current;
            return None;
        }
        if !current && st.kept_until.is_some_and(|t| web_time::Instant::now() < t) {
            return None;
        }
        st.busy = true;
        #[cfg(test)]
        if !current {
            st.to_others += 1;
        }
        if current {
            st.current_waits = false;
            st.kept_until = None;
        }
        Some(Turn(self))
    }

    /// How long until a refused page should ask again, or `None` when a
    /// job holds the turn (its end repaints the window). A turn that is
    /// only kept for the current page has no job to wake the window, so
    /// whoever was refused must ask for a repaint of its own (#1384).
    fn retry_after(&self) -> Option<std::time::Duration> {
        let st = self.state();
        if st.busy {
            return None;
        }
        Some(st.kept_until.map_or(std::time::Duration::ZERO, |t| {
            t.saturating_duration_since(web_time::Instant::now())
        }))
    }
}

/// A job's turn, given back when it is dropped.
#[cfg(not(target_arch = "wasm32"))]
struct Turn(&'static Turns);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Turn {
    fn drop(&mut self) {
        let mut st = self.0.state();
        st.busy = false;
        if std::mem::take(&mut st.current_waits) {
            st.kept_until = Some(web_time::Instant::now() + KEEP_FOR_CURRENT);
        }
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
static RENDER_TURNS: Turns = Turns::new();

/// The program's turns, which every page of its window shares. Under
/// test each test thread has turns of its own: the tests run at the same
/// time, each with a window of its own, and one test's job would hold
/// back another's page, whose picture then came at a moment the test
/// could not foresee (a render starting in the middle of a drag).
#[cfg(not(target_arch = "wasm32"))]
fn program_turns() -> &'static Turns {
    #[cfg(test)]
    {
        thread_local! {
            static TURNS: &'static Turns = Box::leak(Box::new(Turns::new()));
        }
        TURNS.with(|t| *t)
    }
    #[cfg(not(test))]
    {
        &RENDER_TURNS
    }
}

/// A picture kept of a zoom the view has left (#3894).
struct Level {
    key: Key,
    texture: TextureHandle,
    page_rect: tracedraw_core::geometry::Rect,
    bytes: usize,
    /// Drawn at full quality (#4902): the options of the quick pictures
    /// do not change its pixels (#5913).
    fine: bool,
    exact_tiles: bool,
}

impl Level {
    fn new(
        key: Key,
        texture: TextureHandle,
        page_rect: tracedraw_core::geometry::Rect,
        fine: bool,
    ) -> Self {
        let bytes = Self::texture_bytes(&texture);
        Self {
            key,
            texture,
            page_rect,
            bytes,
            fine,
            exact_tiles: false,
        }
    }

    fn texture_bytes(texture: &TextureHandle) -> usize {
        let [w, h] = texture.size();
        w.saturating_mul(h).saturating_mul(4)
    }
}
/// The longest a part of a live drag frame may be expected to take on
/// the window's thread (#4483).
#[cfg(not(target_arch = "wasm32"))]
const DRAG_PART_SECONDS: f64 = 0.008;

/// The most one kept zoom may take while the system is short of memory:
/// a 3840 x 2160 window's picture (33 177 600 RGBA bytes) and a little.
/// Dropping every kept zoom then made a return to the zoom just left
/// render and upload it all again, which needs more memory than keeping
/// it (#6015).
const CRITICAL_LEVEL_BYTES: usize = 36 << 20;

/// Estimated RGBA bytes of retained zooms, not a reading of free video
/// memory. Keep a separate hard texture cap even with plenty of RAM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum LevelCapacity {
    /// The system is short of memory: only the zoom shown last is kept,
    /// and only when it is no larger than a 4K window's picture (#6015).
    Critical,
    Reduced,
    #[default]
    Standard,
    Expanded,
}

impl LevelCapacity {
    fn limits(self) -> (usize, usize) {
        match self {
            Self::Critical => (1, CRITICAL_LEVEL_BYTES),
            Self::Reduced => (3, 48 << 20),
            Self::Standard => (6, 96 << 20),
            Self::Expanded => (12, 192 << 20),
        }
    }
}

#[derive(Default)]
struct LevelBudget {
    capacity: LevelCapacity,
    recovery: Option<(LevelCapacity, u8)>,
    last_sample: Option<web_time::Instant>,
}

impl LevelBudget {
    /// Lower the budget immediately when the system is short of memory.
    /// Increase it only after consecutive samples agree. Unknown memory
    /// never grants extra retention or reverses a recent reduction.
    fn sample(&mut self, headroom: Option<usize>, expand: bool) -> bool {
        use LevelCapacity::{Critical, Expanded, Reduced, Standard};
        let next = match headroom {
            None => self.capacity.min(Standard),
            Some(bytes) if bytes < 256 << 20 => Critical,
            Some(bytes) if bytes < 512 << 20 => self.capacity.min(Reduced),
            Some(bytes) if bytes < 1 << 30 => self.capacity.min(Standard),
            Some(bytes) if expand && (bytes >= 2 << 30 || self.capacity == Expanded) => Expanded,
            Some(_) => Standard,
        };
        let previous = self.capacity;
        if next <= previous {
            self.capacity = next;
            self.recovery = None;
        } else {
            let count = match self.recovery {
                Some((target, count)) if target == next => count + 1,
                _ => 1,
            };
            if count >= 3 {
                self.capacity = next;
                self.recovery = None;
            } else {
                self.recovery = Some((next, count));
            }
        }
        self.capacity != previous
    }
}

/// Which of the pictures (their zoom and the part of the page they show,
/// page mm) to show for a view at `zoom` showing `visible`: among those
/// that cover all of it, the nearest in zoom; `None` when none does
/// (#3894).
fn nearest_level(
    pictures: &[(f32, tracedraw_core::geometry::Rect)],
    zoom: f32,
    visible: tracedraw_core::geometry::Rect,
) -> Option<usize> {
    let covers = |r: &tracedraw_core::geometry::Rect| {
        let slack = 1e-6 * (visible.width() + visible.height()).max(1.0);
        r.x0 <= visible.x0 + slack
            && r.y0 <= visible.y0 + slack
            && r.x1 >= visible.x1 - slack
            && r.y1 >= visible.y1 - slack
    };
    pictures
        .iter()
        .enumerate()
        .filter(|(_, (z, r))| *z > 0.0 && zoom > 0.0 && covers(r))
        .min_by(|a, b| {
            let d = |z: f32| (z / zoom).ln().abs();
            d(a.1 .0).total_cmp(&d(b.1 .0))
        })
        .map(|(i, _)| i)
}

#[derive(Default)]
pub struct Raster {
    exact_front: bool,
    #[cfg(not(target_arch = "wasm32"))]
    resident_tiles: Vec<(TextureId, Rect, Rect)>,
    picture_page: Option<PageId>,
    // A page switch must not fall back to the synchronous first render.
    #[cfg(not(target_arch = "wasm32"))]
    awaiting_page: bool,
    #[cfg(not(target_arch = "wasm32"))]
    tiled_viewport: bool,
    texture: Option<TextureHandle>,
    key: Option<Key>,
    /// The part of the page the texture shows, page mm.
    page_rect: Option<tracedraw_core::geometry::Rect>,
    /// The pictures of the zooms the view showed last, of the drawing as
    /// it stands (#3894): a zoom shows the nearest of them while its own
    /// is drawn, sharper than the last picture scaled, and coming back to
    /// one of them shows it at once.
    levels: Vec<Level>,
    level_budget: LevelBudget,
    /// While the view moves: the view last asked for and when (egui
    /// time) it will be rendered if it stays.
    settle: Option<(Key, f64)>,
    /// When (egui time) the view last stepped to a new zoom while a
    /// render ran: the wait before a render in flight for an earlier
    /// zoom is asked to give up follows the pace of these steps.
    zoom_step: Option<f64>,
    /// The drawing's revision last asked for and when (egui time) it was
    /// first asked for: a render for an earlier revision gives up only
    /// once the drawing has rested at this one (#4233).
    #[cfg(not(target_arch = "wasm32"))]
    revision_since: Option<(u64, f64)>,
    /// Proofed colours on a grid of screen colours (View > Proof Colors),
    /// made when first needed and dropped with the texture (the colour
    /// settings changed).
    proof: Option<std::sync::Arc<ProofLut>>,
    /// How long the last render took, seconds.
    last_seconds: f64,
    /// The render running on its own thread, if any.
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<Job>,
    #[cfg(not(target_arch = "wasm32"))]
    worker_retry_until: Option<f64>,
    /// A picture whose canvas follows the zoom (a page beside the current
    /// one in the Multipage View): the last render stays moved and scaled
    /// into place while the view moves even though the canvas changed
    /// size, instead of rendering anew every frame, and once there is a
    /// picture the next ones are drawn on a thread of their own
    /// (#902, #903).
    pub follows_zoom: bool,
    /// No render this frame (the frame's time for them is spent): the
    /// last picture shows where its part of the page now is, and the
    /// render waits for a later frame (#903).
    pub defer: bool,
    /// Light zoom (Options > Tools > Zoom/Pan, for slow computers): a
    /// zoom shows the last picture scaled, like a pan, and the drawing
    /// is drawn anew once, when the view has rested
    /// [`LIGHT_SETTLE_SECONDS`], instead of at every step of the zoom.
    pub light_zoom: bool,
    /// Reuse pixels when panning (Options > Tools > Zoom/Pan, off at
    /// first, #5458): a pan that rests at the zoom of the picture shown
    /// keeps that picture's pixels still in view, moved by whole device
    /// pixels, and draws only the edge it uncovers.
    pub pan_reuse: bool,
    /// The picture shown as pixels, with its key, while [`Self::pan_reuse`]
    /// is on: what a pan at the same zoom takes its pixels from. Only a
    /// whole picture is kept; one changed in parts since has another key.
    #[cfg(not(target_arch = "wasm32"))]
    // Keep the large optional key off the stack when App moves by value.
    pan_pixels: Option<Box<(Key, std::sync::Arc<ColorImage>)>>,
    #[cfg(not(target_arch = "wasm32"))]
    pan_texture: pan_texture::PanTexture,
    /// Draw ahead of a pan (Options > Tools > Zoom/Pan, off at first,
    /// #5459): with [`Self::pan_reuse`], once a pan's visible edge is
    /// shown, a thin strip on the side the view moves towards is drawn on
    /// a thread, for the next step of the pan to take its edge from.
    pub pan_prefetch: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pan_ahead: Option<PanAhead>,
    /// Edges taken from strips drawn ahead, for tests.
    #[cfg(test)]
    pan_ahead_used: u64,
    /// Pictures made from kept pixels by a pan, for tests.
    #[cfg(test)]
    pan_reused: u64,
    /// The view the wheel's glide lands at, set by the canvas every
    /// frame while the glide goes: the picture is drawn for it while the
    /// view is still on its way, and the glide puts the view at it when
    /// it ends, so the picture fits the landing exactly.
    pub zoom_target: Option<View>,
    /// The drawing as given, shared, for a render on its own thread to
    /// take instead of a copy of its own (no threads in the browser).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub snapshot: Option<std::sync::Arc<Document>>,
    #[cfg(not(target_arch = "wasm32"))]
    progressive_page: Option<std::sync::Arc<tracedraw_render::ProgressivePage>>,
    #[cfg(not(target_arch = "wasm32"))]
    requested_picture: Option<Key>,
    /// The picture shown is drawn at full quality (#4902): large
    /// procedural fills (meshes, conical, square and point gradients,
    /// textures) worked out pixel by pixel, not on the coarser grid the
    /// pictures drawn while the view moves or the drawing changes use.
    shown_fine: bool,
    /// The picture of the ordinary view, kept while a group is in focus
    /// (#6215): leaving focus with the drawing and the view as they were
    /// shows it again at once instead of drawing the page anew.
    focus_stash: Option<Box<FocusStash>>,
    /// Whether the page, at the revision, has such a fill, so a quick
    /// picture of it is followed by a full-quality one once the view
    /// rests (#4902).
    draft_fills: Option<(u64, PageId, bool)>,
    /// What the page's objects cover (page mm), keyed by revision and
    /// page: navigating to another spread can reuse the current raster
    /// for a different page without changing the drawing.
    pub content: Option<(u64, PageId, Option<tracedraw_core::geometry::Rect>)>,
    /// The copy of the drawing the last render on a thread took, with
    /// its revision: the next renders of the same drawing (every step of
    /// a zoom) share it instead of copying the drawing again on the
    /// window's thread (a copy of a large drawing takes a frame's time).
    #[cfg(not(target_arch = "wasm32"))]
    kept: Option<(u64, std::sync::Arc<Document>)>,
    /// While a fill (or an outline colour) is dragged in a colour picker,
    /// the part of the page the drag can change (page mm: the selection's
    /// boxes, widened by its outlines and shadows; set by the canvas every
    /// frame, `None` otherwise): only it is rendered anew at every move of
    /// the pointer, into the picture already shown, instead of the whole
    /// page being drawn again for each move (#3559). The Pixels view, a
    /// drag preview, a focus and the pages beside the current one never
    /// take this path.
    pub live_region: Option<tracedraw_core::geometry::Rect>,
    /// A move of objects just let go with the Pick tool: the drawing's
    /// revision before and after it (set by the canvas, taken by the next
    /// picture asked for). When only the moved objects changed, only the
    /// part of the page they left and the part they reach now are drawn
    /// again, into the picture of the drawing before the move (#4556).
    pub move_commit: Option<(u64, u64)>,
    /// Device pixels the main canvas's picture reaches past the canvas on
    /// every side (0: none, the pages beside the current one and the
    /// Pixels view never), so the edge a short pan uncovers shows sharp
    /// pixels until the next picture comes, not the small backdrop
    /// (#4291).
    pub margin: u32,
    /// The drawing the picture shown was drawn from, with its revision,
    /// for [`Self::move_commit`] to compare the moved drawing with.
    #[cfg(not(target_arch = "wasm32"))]
    shown_doc: Option<(u64, std::sync::Arc<Document>)>,
    /// Whether a page (at a revision) draws the same in parts as whole
    /// ([`tracedraw_render::page_redraws_in_parts`]), asked once per
    /// revision for the frames of a drag.
    #[cfg(not(target_arch = "wasm32"))]
    parts_ok: Option<(u64, PageId, bool)>,
    /// Seconds per pixel the last part of a drag frame took to draw: a
    /// part estimated past [`DRAG_PART_SECONDS`] goes to a thread with the
    /// whole page instead of holding the window up.
    #[cfg(not(target_arch = "wasm32"))]
    part_rate: Option<f64>,
    /// Renders started so far, on this thread or another.
    renders: u64,
    /// Since when (egui time) the picture has been the one asked for,
    /// frame after frame: nothing moved and nothing changed.
    #[cfg(not(target_arch = "wasm32"))]
    rested: Option<f64>,
    /// The whole page drawn small, shown where the picture does not
    /// reach while the view moves (#2048).
    #[cfg(not(target_arch = "wasm32"))]
    backdrop: Option<Backdrop>,
    /// The backdrop being drawn on its thread, if any.
    #[cfg(not(target_arch = "wasm32"))]
    backdrop_job: Option<BackJob>,
    /// Backdrops started so far.
    #[cfg(not(target_arch = "wasm32"))]
    backdrops: u64,
    /// Turns other than the program's, for tests.
    #[cfg(not(target_arch = "wasm32"))]
    turns: Option<&'static Turns>,
    /// The page without the dragged objects and the dragged objects
    /// alone, for the frames of a move shown by laying one over the
    /// other (#5757).
    #[cfg(not(target_arch = "wasm32"))]
    move_layers: Option<Box<MoveLayers>>,
    /// The move being dragged (the objects and the move, page mm) while
    /// the drawing is given without it (objects shown as an outline while
    /// they move), set by the canvas every frame (#5757).
    pub move_hint: Option<(Vec<ShapeId>, Affine)>,
    /// Every render counts as slow, for tests.
    #[cfg(test)]
    always_slow: bool,
    /// Every picture after the first drawn on its thread, as the program
    /// does, for tests (#3440).
    #[cfg(test)]
    threaded: bool,
    /// A lock a render on its thread takes before drawing, for tests that
    /// hold a render while the view moves on.
    #[cfg(test)]
    hold: Option<std::sync::Arc<std::sync::Mutex<()>>>,
}

/// Screen colours as they would print, on a `N` x `N` x `N` grid of the
/// screen's red, green and blue; colours between are interpolated.
struct ProofLut {
    table: Vec<[f32; 3]>,
    /// The greys, one for each level of a byte: a grey goes to black ink
    /// alone with Map gray to CMYK black, so its proof is not the mix of
    /// its colour neighbours on the grid (#6865: bands on a grey ramp).
    greys: Vec<[f32; 3]>,
}

impl ProofLut {
    const N: usize = 17;

    fn new() -> Self {
        let n = Self::N;
        let step = 1.0 / (n - 1) as f32;
        let mut table = Vec::with_capacity(n * n * n);
        for r in 0..n {
            for g in 0..n {
                for b in 0..n {
                    table.push(tracedraw_core::color::proof_rgb([
                        r as f32 * step,
                        g as f32 * step,
                        b as f32 * step,
                    ]));
                }
            }
        }
        let greys = (0..=255)
            .map(|i| {
                let v = i as f32 / 255.0;
                tracedraw_core::color::proof_rgb([v, v, v])
            })
            .collect();
        ProofLut { table, greys }
    }

    /// The proofed colour of `rgb` (0 to 1), interpolated between the
    /// eight grid colours around it.
    fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        // A grey (as the colour conversion tells one): along the greys.
        let [r, g, b] = rgb;
        if (r - g).abs() < 1e-4 && (g - b).abs() < 1e-4 {
            let x = r.clamp(0.0, 1.0) * 255.0;
            let i = (x.floor() as usize).min(254);
            let t = x - i as f32;
            let (lo, hi) = (self.greys[i], self.greys[i + 1]);
            return [0, 1, 2].map(|k| lo[k] + (hi[k] - lo[k]) * t);
        }
        let n = Self::N;
        let scale = (n - 1) as f32;
        let mut i0 = [0usize; 3];
        let mut t = [0.0f32; 3];
        for k in 0..3 {
            let x = (rgb[k].clamp(0.0, 1.0)) * scale;
            let i = (x.floor() as usize).min(n - 2);
            i0[k] = i;
            t[k] = x - i as f32;
        }
        let at = |r: usize, g: usize, b: usize| self.table[(r * n + g) * n + b];
        let mut out = [0.0f32; 3];
        for (dr, wr) in [(0, 1.0 - t[0]), (1, t[0])] {
            for (dg, wg) in [(0, 1.0 - t[1]), (1, t[1])] {
                for (db, wb) in [(0, 1.0 - t[2]), (1, t[2])] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let c = at(i0[0] + dr, i0[1] + dg, i0[2] + db);
                    for k in 0..3 {
                        out[k] += c[k] * w;
                    }
                }
            }
        }
        out
    }

    /// A premultiplied pixel, proofed.
    fn pixel(&self, r: u8, g: u8, b: u8, a: u8) -> egui::Color32 {
        if a == 0 {
            return egui::Color32::TRANSPARENT;
        }
        let af = a as f32 / 255.0;
        let un = |v: u8| (v as f32 / 255.0 / af).min(1.0);
        let p = self.apply([un(r), un(g), un(b)]);
        let q = |v: f32| (v.clamp(0.0, 1.0) * af * 255.0).round() as u8;
        egui::Color32::from_rgba_premultiplied(q(p[0]), q(p[1]), q(p[2]), a)
    }
}

fn display_pixels(size: [usize; 2]) -> Option<Vec<egui::Color32>> {
    let len = size[0].checked_mul(size[1])?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    Some(pixels)
}

#[cfg(not(target_arch = "wasm32"))]
fn transparent_picture(size: [usize; 2]) -> Option<ColorImage> {
    let mut pixels = display_pixels(size)?;
    pixels.resize(size[0].checked_mul(size[1])?, egui::Color32::TRANSPARENT);
    Some(ColorImage {
        size,
        source_size: egui::vec2(size[0] as f32, size[1] as f32),
        pixels,
    })
}

/// A rendered pixmap as an egui image, proofed through `lut` when given.
fn try_to_image(pixmap: &tiny_skia::Pixmap, lut: Option<&ProofLut>) -> Option<ColorImage> {
    let (w, h) = (pixmap.width(), pixmap.height());
    let size = [w as usize, h as usize];
    let mut pixels = display_pixels(size)?;
    pixels.extend(pixmap.pixels().iter().map(|p| match lut {
        Some(lut) => lut.pixel(p.red(), p.green(), p.blue(), p.alpha()),
        None => egui::Color32::from_rgba_premultiplied(p.red(), p.green(), p.blue(), p.alpha()),
    }));
    Some(ColorImage {
        size,
        source_size: egui::vec2(w as f32, h as f32),
        pixels,
    })
}

#[cfg(test)]
fn to_image(pixmap: &tiny_skia::Pixmap, lut: Option<&ProofLut>) -> ColorImage {
    try_to_image(pixmap, lut).expect("display pixels")
}

#[cfg(not(target_arch = "wasm32"))]
const WORKER_RETRY: f64 = 0.25;

#[cfg(all(test, not(target_arch = "wasm32")))]
thread_local! {
    static FAIL_NEXT_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A failed start discards the closure and releases what it owns.
/// Never do the render on the window's thread as a fallback.
#[cfg(not(target_arch = "wasm32"))]
fn start_worker(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_NEXT_WORKER.with(|fail| fail.replace(false)) {
        return Err(std::io::Error::other("test worker unavailable"));
    }
    drop(std::thread::Builder::new().name(name.into()).spawn(work)?);
    Ok(())
}

/// The two pictures a move of plain objects is shown with (#5757): the
/// page drawn once without them and they drawn once alone, each frame of
/// the drag laying the second over the first moved by whole device
/// pixels, instead of drawing the page again at every frame. A move of
/// an object that fills much of the window (close up) drew the whole
/// window again at each frame, a few frames behind the pointer.
#[cfg(not(target_arch = "wasm32"))]
struct MoveLayers {
    /// The picture of the drawing as it stands they are for.
    key: Key,
    ids: std::collections::HashSet<ShapeId>,
    state: MoveLayersState,
    /// The last move shown or named, page mm.
    last_move: Option<(f64, f64)>,
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::large_enum_variant)]
enum MoveLayersState {
    /// The drag cannot be shown so: drawn as before.
    Refused,
    Drawing {
        rx: std::sync::mpsc::Receiver<Option<(ColorImage, ColorImage, [usize; 4])>>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    Ready {
        base: ColorImage,
        moved: ColorImage,
        /// Where the moved objects have pixels in `moved`: first column,
        /// first row, last column + 1, last row + 1.
        reach: [usize; 4],
        /// The picture shown when it is one of these frames: its key and
        /// the shift it was laid with, so the next frame only redraws
        /// where the objects were and where they go.
        shown: Option<(Key, i64, i64)>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for MoveLayers {
    fn drop(&mut self) {
        if let MoveLayersState::Drawing { cancel, .. } = &self.state {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// The part `area` (first column, first row, last column + 1, last
/// row + 1, inside the pictures) of `moved` laid over `base` (both
/// premultiplied, the same size) moved by `dx`, `dy` pixels, its pixels
/// only looked at inside `reach`.
#[cfg(not(target_arch = "wasm32"))]
fn laid_over(
    base: &ColorImage,
    moved: &ColorImage,
    reach: [usize; 4],
    dx: i64,
    dy: i64,
    area: [usize; 4],
) -> ColorImage {
    let w = base.size[0];
    let [ax0, ay0, ax1, ay1] = area;
    let (aw, ah) = (ax1 - ax0, ay1 - ay0);
    let mut pixels = Vec::with_capacity(aw * ah);
    for y in ay0..ay1 {
        pixels.extend_from_slice(&base.pixels[y * w + ax0..y * w + ax1]);
    }
    let [x0, y0, x1, y1] = reach.map(|v| v as i64);
    let (cx0, cx1) = ((x0 + dx).max(ax0 as i64), (x1 + dx).min(ax1 as i64));
    let (cy0, cy1) = ((y0 + dy).max(ay0 as i64), (y1 + dy).min(ay1 as i64));
    for y in cy0..cy1 {
        let row = (y as usize - ay0) * aw;
        let src_row = (y - dy) as usize * w;
        for x in cx0..cx1 {
            let s = moved.pixels[src_row + (x - dx) as usize];
            let a = s.a();
            if a == 0 {
                continue;
            }
            let d = &mut pixels[row + x as usize - ax0];
            if a == 255 {
                *d = s;
                continue;
            }
            let k = u16::from(255 - a);
            let mixed = |sc: u8, dc: u8| (u16::from(sc) + (u16::from(dc) * k + 127) / 255).min(255) as u8;
            *d = egui::Color32::from_rgba_premultiplied(
                mixed(s.r(), d.r()),
                mixed(s.g(), d.g()),
                mixed(s.b(), d.b()),
                mixed(a, d.a()),
            );
        }
    }
    ColorImage {
        size: [aw, ah],
        source_size: egui::vec2(aw as f32, ah as f32),
        pixels,
    }
}

/// A move of `tx`, `ty` page mm in whole device pixels of `vt` (Y down).
#[cfg(not(target_arch = "wasm32"))]
fn device_shift(vt: ViewTransform, tx: f64, ty: f64) -> (i64, i64) {
    ((tx * vt.zoom).round() as i64, (-ty * vt.zoom * vt.stretch_y).round() as i64)
}

/// `reach` moved by `dx`, `dy` and clipped to a `w` by `h` picture.
#[cfg(not(target_arch = "wasm32"))]
fn placed(reach: [usize; 4], dx: i64, dy: i64, w: usize, h: usize) -> [usize; 4] {
    let c = |v: usize, d: i64, max: usize| (v as i64 + d).clamp(0, max as i64) as usize;
    [c(reach[0], dx, w), c(reach[1], dy, h), c(reach[2], dx, w), c(reach[3], dy, h)]
}

/// Where `image` has pixels that are not clear: first column, first row,
/// last column + 1, last row + 1 (all zero when it has none).
#[cfg(not(target_arch = "wasm32"))]
fn painted_reach(image: &ColorImage) -> [usize; 4] {
    let (w, h) = (image.size[0], image.size[1]);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        let row = &image.pixels[y * w..(y + 1) * w];
        let Some(first) = row.iter().position(|p| p.a() != 0) else {
            continue;
        };
        let last = row.iter().rposition(|p| p.a() != 0).unwrap_or(first);
        x0 = x0.min(first);
        x1 = x1.max(last + 1);
        y0 = y0.min(y);
        y1 = y + 1;
    }
    if x1 <= x0 {
        [0; 4]
    } else {
        [x0, y0, x1, y1]
    }
}

/// A picture put together from its bands as they arrive, already
/// converted for display (#4597): the final picture of a progressive
/// render, when the bands covered every row of it.
struct Converted {
    size: (usize, usize),
    pixels: Vec<egui::Color32>,
    rows: usize,
}

impl Converted {
    fn new(w: u32, h: u32) -> Self {
        Self {
            size: (w as usize, h as usize),
            pixels: Vec::new(),
            rows: 0,
        }
    }

    /// Lays the band `part` in from row `y0`; one of another width, or
    /// reaching past the last row, makes the whole fall back to a fresh
    /// conversion.
    fn put(&mut self, y0: u32, part: &ColorImage) {
        let (w, h) = self.size;
        let (y0, [pw, ph]) = (y0 as usize, part.size);
        if self.rows == usize::MAX {
            return;
        }
        let Some(end) = y0.checked_add(ph).filter(|&end| end <= h) else {
            self.rows = usize::MAX;
            return;
        };
        if pw != w || w.checked_mul(ph) != Some(part.pixels.len()) {
            self.rows = usize::MAX;
            return;
        }
        if self.pixels.is_empty() {
            let Some(mut pixels) = display_pixels([w, h]) else {
                self.rows = usize::MAX;
                return;
            };
            // display_pixels checked the full image's product.
            pixels.resize(w * h, egui::Color32::TRANSPARENT);
            self.pixels = pixels;
        }
        self.pixels[y0 * w..end * w].copy_from_slice(&part.pixels);
        self.rows = self.rows.saturating_add(ph);
    }

    /// The whole picture when the bands covered exactly every row.
    fn finished(self) -> Option<ColorImage> {
        let (w, h) = self.size;
        (self.rows == h && !self.pixels.is_empty()).then(|| ColorImage {
            size: [w, h],
            source_size: egui::vec2(w as f32, h as f32),
            pixels: self.pixels,
        })
    }
}

/// [`Raster::writable_texture`] of these fields, so the rest of the
/// raster stays free to change meanwhile.
fn writable<'a>(
    texture: &'a mut Option<TextureHandle>,
    kept: &Option<Box<FocusStash>>,
) -> Option<&'a mut TextureHandle> {
    let kept = kept.as_ref().map(|k| k.texture.id());
    texture.as_mut().filter(|t| Some(t.id()) != kept)
}

/// What [`Raster::enter_focus`] keeps of the ordinary view's picture.
struct FocusStash {
    key: Key,
    texture: TextureHandle,
    page_rect: tracedraw_core::geometry::Rect,
    picture_page: Option<PageId>,
    exact_front: bool,
    shown_fine: bool,
}

#[derive(PartialEq, Clone, Debug)]
struct Key {
    viewport_grid: Option<u32>,
    revision: u64,
    page: PageId,
    zoom: f32,
    /// The page origin relative to the canvas: what the render uses. A
    /// canvas that moves (a bar docked elsewhere) without changing size
    /// still needs a new render when the view stays put.
    offset: egui::Vec2,
    size: (u32, u32),
    /// The dragged objects as a set: the order the selection was made in
    /// must not invalidate the picture, and the render asks membership.
    preview: Option<(std::collections::HashSet<ShapeId>, [f64; 6])>,
    wireframe: bool,
    simulate_overprints: bool,
    complex_effects: bool,
    proof: bool,
    focus: Option<(Vec<ShapeId>, u32)>,
    /// The Pixels view: the document pixels drawn (dpi, first column, top
    /// row).
    pixels: Option<(u64, i64, i64)>,
}

/// The document pixels that cover a screen rectangle: `w` by `h` pixels
/// whose top-left one is column `ix0`, row `iy1` (rows counted up from the
/// page's bottom edge, the row above `iy1` excluded), and where they land
/// on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelWindow {
    pub ix0: i64,
    pub iy1: i64,
    pub w: u32,
    pub h: u32,
    pub screen: Rect,
}

/// Largest side of the Pixels view texture.
const MAX_PIXELS: i64 = 8192;

/// The document pixels at `dpi` behind `rect`, when one of them spans at
/// least one physical screen pixel (`ppp` per point); below that the
/// normal render already shows them.
pub fn pixel_window(view: &View, rect: Rect, dpi: f64, ppp: f32) -> Option<PixelWindow> {
    if !dpi.is_finite() || dpi <= 0.0 || !view.zoom.is_finite() || view.zoom <= 0.0 {
        return None;
    }
    let k = dpi / 25.4;
    if (view.zoom * ppp) as f64 / k < 1.0 {
        return None;
    }
    let tl = view.to_page(rect.left_top());
    let br = view.to_page(rect.right_bottom());
    let ix0 = (tl.x * k).floor() as i64;
    let ix1 = (br.x * k).ceil() as i64;
    let iy0 = (br.y * k).floor() as i64;
    let iy1 = (tl.y * k).ceil() as i64;
    let (w, h) = (ix1 - ix0, iy1 - iy0);
    if w <= 0 || h <= 0 || w > MAX_PIXELS || h > MAX_PIXELS {
        return None;
    }
    let a = view.to_screen(tracedraw_core::geometry::Point::new(
        ix0 as f64 / k,
        iy1 as f64 / k,
    ));
    let b = view.to_screen(tracedraw_core::geometry::Point::new(
        ix1 as f64 / k,
        iy0 as f64 / k,
    ));
    Some(PixelWindow {
        ix0,
        iy1,
        w: w as u32,
        h: h as u32,
        screen: Rect::from_min_max(a, b),
    })
}

impl Raster {
    /// Redraw local changes into the picture shown. When two disjoint
    /// parts are needed, prepare both before publishing either to the texture.
    #[allow(clippy::too_many_arguments)]
    fn live_frame(
        &mut self,
        doc: &Document,
        page: PageId,
        regions: [Option<tracedraw_core::geometry::Rect>; 2],
        key: &Key,
        vt: ViewTransform,
        screen: Rect,
        mut preview: Option<Preview>,
    ) -> Option<(TextureId, Rect)> {
        let (w, h) = key.size;
        let views = regions.map(|region| sub_view(vt, w, h, region?));
        if views.iter().all(Option::is_none) {
            self.key = Some(key.clone());
            return Some((self.texture.as_ref()?.id(), screen));
        }
        let lut = key.proof.then(|| {
            self.proof
                .get_or_insert_with(|| std::sync::Arc::new(ProofLut::new()))
                .clone()
        });
        let t = web_time::Instant::now();
        let mut patches = [None, None];
        for (patch, (x0, y0, rw, rh, sub)) in patches.iter_mut().zip(views.into_iter().flatten()) {
            let opts = RenderOptions {
                width: rw,
                height: rh,
                view: sub,
                preview: preview.take(),
                wireframe: key.wireframe,
                simulate_overprints: key.simulate_overprints,
                complex_effects: key.complex_effects,
                anti_alias: true,
                draft: true,
                focus: None,
                paper: true,
                smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
            };
            let pixmap = render_page(doc, page, &opts)?;
            *patch = Some(([x0 as usize, y0 as usize], try_to_image(&pixmap, lut.as_deref())?));
        }
        self.last_seconds = t.elapsed().as_secs_f64();
        self.renders += 1;
        let texture = writable(&mut self.texture, &self.focus_stash)?;
        for (at, image) in patches.into_iter().flatten() {
            texture.set_partial(at, image, TextureOptions::LINEAR);
        }
        self.exact_front = false;
        self.key = Some(key.clone());
        self.shown_fine = false;
        self.settle = None;
        Some((texture.id(), screen))
    }

    /// The picture of `key` made from the picture shown when `key` only
    /// pans it by whole device pixels at the same zoom ([`Self::pan_reuse`]
    /// on, #5458): the pixels still in view are copied, moved, and only
    /// the rows and columns the pan uncovered are drawn, on the window's
    /// thread. `None` (the usual render follows) unless the picture shown
    /// was kept whole for it, the page draws the same in parts
    /// ([`tracedraw_render::page_redraws_in_parts`]) so the edge meets the
    /// kept pixels exactly, and the edge is at most a quarter of the
    /// picture.
    #[cfg(not(target_arch = "wasm32"))]
    fn pan_from_kept(
        &mut self,
        doc: &Document,
        page: PageId,
        key: &Key,
        vt: ViewTransform,
        ppp: f32,
        screen: Rect,
    ) -> Option<(TextureId, Rect)> {
        if !self.pan_reuse {
            self.pan_pixels = None;
            self.pan_ahead = None;
            return None;
        }
        if self.follows_zoom || key.preview.is_some() || key.focus.is_some() {
            return None;
        }
        if self.texture.as_ref()?.size() != [key.size.0 as usize, key.size.1 as usize] {
            return None;
        }
        let (kept_key, kept) = self.pan_pixels.as_deref()?;
        let shown = self.key.as_ref()?;
        if kept_key != shown || !shown.same_but_view(key, false) || shown.zoom != key.zoom {
            return None;
        }
        let (w, h) = key.size;
        let d = (key.offset - shown.offset) * ppp;
        let (dx, dy) = (d.x.round(), d.y.round());
        if (d.x - dx).abs() > 0.01 || (d.y - dy).abs() > 0.01 {
            return None;
        }
        let (dx, dy) = (dx as i64, dy as i64);
        if (dx == 0 && dy == 0) || dx.unsigned_abs() >= u64::from(w) || dy.unsigned_abs() >= u64::from(h) {
            return None;
        }
        let parts = pan_edges(w, h, dx, dy);
        let edge: u64 = parts.iter().map(|&(_, _, pw, ph)| u64::from(pw) * u64::from(ph)).sum();
        if edge * 4 > u64::from(w) * u64::from(h) {
            return None;
        }
        let ok = match self.parts_ok {
            Some((r, p, ok)) if r == key.revision && p == key.page => ok,
            _ => {
                let ok = tracedraw_render::page_redraws_in_parts(doc, key.page);
                self.parts_ok = Some((key.revision, key.page, ok));
                ok
            }
        };
        if !ok || kept.size != [w as usize, h as usize] {
            return None;
        }
        let lut = key.proof.then(|| {
            self.proof
                .get_or_insert_with(|| std::sync::Arc::new(ProofLut::new()))
                .clone()
        });
        // Strips drawn ahead of the pan (#5459) give the edge when one
        // holds it; one drawn for the other way, another zoom or another
        // revision of the drawing is let go (its thread stops).
        let mut ahead_ok = false;
        if let Some(a) = self.pan_ahead.as_mut() {
            a.poll();
            let back = |d: i64, was: i64| d != 0 && was != 0 && d.signum() != was.signum();
            let same = a.key.revision == key.revision
                && a.key.same_but_view(key, false)
                && a.key.zoom == key.zoom;
            if back(dx, a.dir.0) || back(dy, a.dir.1) || !same {
                self.pan_ahead = None;
            } else {
                ahead_ok = true;
            }
        }
        let origin = (vt.origin_x, vt.origin_y);
        let mut from_ahead: Vec<Option<ColorImage>> = parts
            .iter()
            .map(|&(x0, y0, pw, ph)| {
                ahead_ok
                    .then(|| self.pan_ahead.as_ref()?.part(origin, x0, y0, pw, ph))
                    .flatten()
            })
            .collect();
        let t = web_time::Instant::now();
        let mut image = shifted_image(kept, dx, dy);
        let views: Vec<RenderOptions> = parts
            .iter()
            .map(|&(x0, y0, pw, ph)| RenderOptions {
                width: pw,
                height: ph,
                view: ViewTransform {
                    zoom: vt.zoom,
                    origin_x: vt.origin_x - f64::from(x0),
                    origin_y: vt.origin_y - f64::from(y0),
                    stretch_y: vt.stretch_y,
                },
                preview: None,
                wireframe: key.wireframe,
                simulate_overprints: key.simulate_overprints,
                complex_effects: key.complex_effects,
                anti_alias: true,
                draft: true,
                focus: None,
                paper: true,
                smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
            })
            .collect();
        // The edge drawn as parts of the one view, the page's boxes shared,
        // so what cannot reach a strip, a shadowed polygon included, is
        // passed over (#5460); a strip as large as a picture drawn in bands
        // on all the cores is drawn so, the bands passing over it alike.
        let large = |o: &RenderOptions| u64::from(o.width) * u64::from(o.height) >= PAN_EDGE_IN_BANDS;
        let small: Vec<RenderOptions> = views
            .iter()
            .zip(&from_ahead)
            .filter(|(o, a)| a.is_none() && !large(o))
            .map(|(o, _)| o.clone())
            .collect();
        let mut small = if small.is_empty() {
            Vec::new().into_iter()
        } else {
            tracedraw_render::render_page_parts(doc, page, &small)?.into_iter()
        };
        for (i, (&(x0, y0, pw, ph), opts)) in parts.iter().zip(&views).enumerate() {
            let part = if let Some(part) = from_ahead[i].take() {
                #[cfg(test)]
                {
                    self.pan_ahead_used += 1;
                }
                part
            } else {
                let pixmap = if large(opts) {
                    render_page(doc, page, opts)?
                } else {
                    small.next()?
                };
                try_to_image(&pixmap, lut.as_deref())?
            };
            for row in 0..ph as usize {
                let to = (y0 as usize + row) * w as usize + x0 as usize;
                let from = row * pw as usize;
                image.pixels[to..to + pw as usize]
                    .copy_from_slice(&part.pixels[from..from + pw as usize]);
            }
        }
        self.last_seconds = t.elapsed().as_secs_f64();
        self.renders += 1;
        let picture_rect = tracedraw_core::geometry::Rect::new(
            -vt.origin_x / vt.zoom,
            (vt.origin_y - h as f64) / vt.zoom,
            (w as f64 - vt.origin_x) / vt.zoom,
            vt.origin_y / vt.zoom,
        );
        // Keep the whole CPU image for the next shift (#5915).
        let image = std::sync::Arc::new(image);
        let cached = self.pan_pixels.as_deref_mut()?;
        let texture = self.texture.as_mut()?;
        self.pan_texture.upload(texture, &image, dx, dy, &parts);
        let id = texture.id();
        *cached = (key.clone(), image);
        #[cfg(test)]
        {
            self.pan_reused += 1;
        }
        // The visible edge is shown: now, and only now, draw ahead.
        if self.pan_prefetch {
            self.start_pan_ahead(page, key, vt, (dx, dy), lut);
        } else {
            self.pan_ahead = None;
        }
        self.key = Some(key.clone());
        self.page_rect = Some(picture_rect);
        self.shown_fine = false;
        self.settle = None;
        self.zoom_step = None;
        if let Some(job) = self.job.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Some((id, screen))
    }

    /// Draws the strips ahead of a pan of `d` pixels beside the picture
    /// of `key` on a thread (#5459), from the drawing's copy kept for
    /// renders on threads: none is made here, on the window's thread, so
    /// nothing is drawn ahead without one. A strip set drawing ahead of
    /// an earlier step is let go.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_pan_ahead(
        &mut self,
        page: PageId,
        key: &Key,
        vt: ViewTransform,
        d: (i64, i64),
        lut: Option<std::sync::Arc<ProofLut>>,
    ) {
        self.pan_ahead = None;
        let doc = match &self.kept {
            Some((r, doc)) if *r == key.revision => doc.clone(),
            _ => return,
        };
        let (w, h) = key.size;
        let parts = pan_ahead_parts(w, h, d.0, d.1);
        if parts.is_empty() {
            return;
        }
        let views: Vec<RenderOptions> = parts
            .iter()
            .map(|&(x0, y0, pw, ph)| RenderOptions {
                width: pw,
                height: ph,
                view: ViewTransform {
                    zoom: vt.zoom,
                    origin_x: vt.origin_x - x0 as f64,
                    origin_y: vt.origin_y - y0 as f64,
                    stretch_y: vt.stretch_y,
                },
                preview: None,
                wireframe: key.wireframe,
                simulate_overprints: key.simulate_overprints,
                complex_effects: key.complex_effects,
                anti_alias: true,
                draft: true,
                focus: None,
                paper: true,
                smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
            })
            .collect();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("pan-ahead".into())
            .spawn(move || {
                let mut out = Vec::with_capacity(views.len());
                for o in &views {
                    // Let go between strips: a reversal, a newer step or
                    // an edit stops the work before the next one.
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = tx.send(None);
                        return;
                    }
                    let image = tracedraw_render::render_page_parts(&doc, page, std::slice::from_ref(o))
                        .and_then(|mut v| v.pop())
                        .and_then(|pixmap| try_to_image(&pixmap, lut.as_deref()));
                    match image {
                        Some(image) => out.push(image),
                        None => {
                            let _ = tx.send(None);
                            return;
                        }
                    }
                }
                let _ = tx.send(Some(out));
            });
        if spawned.is_err() {
            return;
        }
        self.pan_ahead = Some(PanAhead {
            key: key.clone(),
            origin: (vt.origin_x, vt.origin_y),
            dir: d,
            parts,
            cancel,
            rx: Some(rx),
            images: None,
        });
    }

    /// The part of the page (page mm, grown by two device pixels) to draw
    /// again into the picture shown for the move just let go, when the
    /// picture shown is the whole page of the drawing before the move
    /// (or a frame of its drag: outside the part redrawn, that is the
    /// same picture), shown the same way as asked now, and only the moved objects
    /// changed, each painting inside its box ([`tracedraw_render::redraw_regions`]).
    /// `None` otherwise, and when the patches cover over a quarter of the picture
    /// (drawn on the window's thread, it would hold the window up): the
    /// page is then drawn whole as usual (#4556).
    #[cfg(not(target_arch = "wasm32"))]
    fn moved_regions(
        &mut self,
        doc: &Document,
        key: &Key,
        no_window: bool,
        vt: ViewTransform,
    ) -> Option<[Option<tracedraw_core::geometry::Rect>; 2]> {
        let (from, to) = self.move_commit?;
        if key.revision != to {
            if key.revision != from {
                self.move_commit = None;
            }
            return None;
        }
        self.move_commit = None;
        let shown = self.key.as_ref()?;
        let unmoved = Key {
            preview: None,
            ..shown.clone()
        };
        if !no_window
            || key.preview.is_some()
            || key.focus.is_some()
            || self.follows_zoom
            || self.defer
            || self.texture.is_none()
            || shown.revision != from
            || !unmoved.same_but_revision(key)
        {
            return None;
        }
        let (r, before) = self.shown_doc.as_ref()?;
        if *r != from {
            return None;
        }
        let grow = 2.0 / vt.zoom.max(1e-9);
        let regions = tracedraw_render::redraw_regions(before, doc, key.page)?
            .map(|region| region.map(|r| r.inflate(grow, grow)));
        let (w, h) = key.size;
        let budget = u64::from(w) * u64::from(h) / 4;
        let patch_view = |region| sub_view(vt, w, h, region);
        let area = |(_, _, rw, rh, _)| u64::from(rw) * u64::from(rh);
        let merged = regions.into_iter().flatten().reduce(|a, b| a.union(b))?;
        // Keep the usual single render while the enclosing box fits.
        // Far-apart positions can fit as separate patches instead.
        if patch_view(merged).map_or(0, area) <= budget {
            return Some([Some(merged), None]);
        }
        let views = regions.map(|region| patch_view(region?));
        if let [Some((x, y, a, b, _)), Some((u, v, c, d, _))] = views {
            // Reject overlap after rounding to device pixels: each
            // affected pixel should be uploaded only once.
            if x < u + c && u < x + a && y < v + d && v < y + b {
                return None;
            }
        };
        let touched = views.into_iter().flatten().map(area).fold(0, u64::saturating_add);
        (touched <= budget).then_some(regions)
    }

    /// The part of the page (page mm, grown by two device pixels) a frame
    /// of a live drag changes from the picture shown, and the preview to
    /// draw it with, when the picture shown is of the same drawing shown
    /// the same way with the same objects moved by another transform (or
    /// not moved yet), each moved object paints inside its box, and the
    /// page draws the same in parts ([`tracedraw_render::moved_reach`],
    /// [`tracedraw_render::page_redraws_in_parts`]). `None` otherwise, and
    /// for a part over a sixteenth of the picture or estimated to take
    /// longer than [`DRAG_PART_SECONDS`]: the frame is then drawn whole on
    /// a thread as before (#4483).
    #[cfg(not(target_arch = "wasm32"))]
    fn drag_region(
        &mut self,
        doc: &Document,
        key: &Key,
        no_window: bool,
        vt: ViewTransform,
        preview: Option<&(Vec<ShapeId>, Affine)>,
    ) -> Option<(tracedraw_core::geometry::Rect, Preview)> {
        let (ids, to) = preview?;
        let (set, _) = key.preview.as_ref()?;
        let shown = self.key.as_ref()?;
        if !no_window
            || key.focus.is_some()
            || self.follows_zoom
            || self.defer
            || self.texture.is_none()
            || shown.revision != key.revision
        {
            return None;
        }
        let from = match &shown.preview {
            None => Affine::IDENTITY,
            Some((was, c)) if was == set => Affine::new(*c),
            Some(_) => return None,
        };
        let same_view = Key {
            preview: shown.preview.clone(),
            ..key.clone()
        };
        if same_view != *shown || from == *to {
            return None;
        }
        let ok = match self.parts_ok {
            Some((r, p, ok)) if r == key.revision && p == key.page => ok,
            _ => {
                let ok = tracedraw_render::page_redraws_in_parts(doc, key.page);
                self.parts_ok = Some((key.revision, key.page, ok));
                ok
            }
        };
        if !ok {
            return None;
        }
        let region = tracedraw_render::moved_reach(doc, ids, from, *to)?;
        let grow = 2.0 / vt.zoom.max(1e-9);
        let region = region.inflate(grow, grow);
        let (w, h) = key.size;
        if let Some((_, _, rw, rh, _)) = sub_view(vt, w, h, region) {
            let px = u64::from(rw) * u64::from(rh);
            if px * 16 > u64::from(w) * u64::from(h)
                || self.part_rate.is_some_and(|r| r * px as f64 > DRAG_PART_SECONDS)
            {
                return None;
            }
        }
        Some((
            region,
            Preview {
                shapes: set.clone(),
                transform: *to,
                // Nothing kept beneath: the part is drawn whole.
                scene: None,
            },
        ))
    }

    /// The [`MoveLayers`] of a move of `ids` (as the set `set`) over the
    /// picture of `key` without the move: started on a thread when new
    /// (or refused), taken from the thread when they are ready.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn ensure_move_layers(
        &mut self,
        ctx: &Context,
        doc: &Document,
        page: PageId,
        key: &Key,
        vt: ViewTransform,
        ids: &[ShapeId],
        set: std::collections::HashSet<ShapeId>,
    ) -> Option<&mut MoveLayers> {
        let base_key = Key {
            preview: None,
            ..key.clone()
        };
        let current = self
            .move_layers
            .as_ref()
            .is_some_and(|l| l.key == base_key && l.ids == set);
        if !current {
            self.move_layers = None;
            let (w, h) = key.size;
            let sy = vt.zoom * vt.stretch_y;
            let visible = tracedraw_core::geometry::Rect::new(
                -vt.origin_x / vt.zoom,
                (vt.origin_y - f64::from(h)) / sy,
                (f64::from(w) - vt.origin_x) / vt.zoom,
                vt.origin_y / sy,
            );
            // Whether the move may be shown so is asked on the thread
            // too: on a large drawing the question alone walked it for
            // seconds while the pointer waited (#5832).
            let state = self
                .start_move_layers(ctx, doc, page, key, vt, ids, visible)
                .unwrap_or(MoveLayersState::Refused);
            self.move_layers = Some(Box::new(MoveLayers {
                key: base_key,
                ids: set,
                state,
                last_move: None,
            }));
        }
        let layers = self.move_layers.as_mut()?;
        if let MoveLayersState::Drawing { rx, .. } = &layers.state {
            match rx.try_recv() {
                Ok(Some((base, moved, reach))) => {
                    layers.state = MoveLayersState::Ready {
                        base,
                        moved,
                        reach,
                        shown: None,
                    };
                }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    layers.state = MoveLayersState::Refused;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        Some(layers)
    }

    /// With the objects drawn only as an outline while they move (Show
    /// objects while transforming off), the [`MoveLayers`] of the move
    /// [`Self::move_hint`] names are drawn while it lasts, and the frame
    /// the move is let go shows them laid together where it put the
    /// objects at once, while the page is drawn anew as usual. A move
    /// close up left the objects where they were for as long as the whole
    /// window took to draw (#5757).
    #[cfg(not(target_arch = "wasm32"))]
    fn move_without_preview(&mut self, ctx: &Context, doc: &Document, page: PageId, key: &Key, no_window: bool, vt: ViewTransform) {
        if key.preview.is_some() {
            return;
        }
        let usable = no_window && key.focus.is_none() && !self.follows_zoom && !self.defer && self.texture.is_some();
        if let Some((ids, to)) = self.move_hint.clone() {
            let [a, b, c, d, tx, ty] = to.as_coeffs();
            let moves_only = (a - 1.0).abs() < 1e-12 && b.abs() < 1e-12 && c.abs() < 1e-12 && (d - 1.0).abs() < 1e-12;
            if !usable || !moves_only || ids.is_empty() {
                return;
            }
            let set = ids.iter().copied().collect();
            if let Some(layers) = self.ensure_move_layers(ctx, doc, page, key, vt, &ids, set) {
                layers.last_move = Some((tx, ty));
                if matches!(layers.state, MoveLayersState::Drawing { .. }) {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
            }
            return;
        }
        // The move let go: the drawing now is the one the move made.
        let Some(layers) = self.move_layers.take() else {
            return;
        };
        let Some((from, to)) = self.move_commit else {
            return;
        };
        let MoveLayersState::Ready { base, moved, reach, .. } = &layers.state else {
            return;
        };
        let Some((tx, ty)) = layers.last_move else {
            return;
        };
        let (w, h) = (key.size.0 as usize, key.size.1 as usize);
        if !usable || key.revision != to || layers.key.revision != from || !layers.key.same_but_revision(key) || base.size != [w, h] {
            return;
        }
        let (dx, dy) = device_shift(vt, tx, ty);
        let image = laid_over(base, moved, *reach, dx, dy, [0, 0, w, h]);
        // The picture shown keeps the key of the drawing before the
        // move: the page is still drawn anew for the drawing now, this
        // picture showing meanwhile.
        if let Some(texture) = self.writable_texture() {
            if texture.size() == [w, h] {
                texture.set(image, TextureOptions::LINEAR);
            }
        }
    }

    /// A frame of a live move shown from [`MoveLayers`] (#5757): when
    /// the drag only moves (no scale, turn or slant), the picture shown is
    /// of the same view, and [`tracedraw_render::moves_as_a_layer`] says
    /// the result is the same, the dragged objects drawn alone are laid
    /// over the page drawn without them, moved by whole device pixels
    /// (the picture drawn when the drag ends puts them at the exact
    /// spot). The two pictures are drawn on a thread at the first frame;
    /// until they are ready, and for any other drag, `None`: the frame is
    /// drawn as before.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn layered_move_frame(
        &mut self,
        ctx: &Context,
        doc: &Document,
        page: PageId,
        key: &Key,
        no_window: bool,
        vt: ViewTransform,
        screen: Rect,
        preview: Option<&(Vec<ShapeId>, Affine)>,
    ) -> Option<(TextureId, Rect)> {
        let (ids, to) = preview?;
        let (set, _) = key.preview.as_ref()?;
        let [a, b, c, d, tx, ty] = to.as_coeffs();
        let moves_only = (a - 1.0).abs() < 1e-12 && b.abs() < 1e-12 && c.abs() < 1e-12 && (d - 1.0).abs() < 1e-12;
        if !no_window || !moves_only || key.focus.is_some() || self.follows_zoom || self.defer || self.texture.is_none() {
            return None;
        }
        let set = set.clone();
        let shown_key = self.key.clone();
        let layers = self.ensure_move_layers(ctx, doc, page, key, vt, ids, set)?;
        layers.last_move = Some((tx, ty));
        let MoveLayersState::Ready { base, moved, reach, shown } = &mut layers.state else {
            return None;
        };
        let (w, h) = (key.size.0 as usize, key.size.1 as usize);
        if base.size != [w, h] {
            return None;
        }
        let (dx, dy) = device_shift(vt, tx, ty);
        let now = placed(*reach, dx, dy, w, h);
        // Over the last of these frames, still shown: only where the
        // objects were and where they are now.
        let area = match shown.as_ref() {
            Some((k, ox, oy)) if shown_key.as_ref() == Some(k) => {
                let was = placed(*reach, *ox, *oy, w, h);
                let empty = |r: &[usize; 4]| r[2] <= r[0] || r[3] <= r[1];
                match (empty(&was), empty(&now)) {
                    (true, true) => [0, 0, 0, 0],
                    (true, false) => now,
                    (false, true) => was,
                    (false, false) => [was[0].min(now[0]), was[1].min(now[1]), was[2].max(now[2]), was[3].max(now[3])],
                }
            }
            _ => [0, 0, w, h],
        };
        let image = (area[2] > area[0] && area[3] > area[1]).then(|| laid_over(base, moved, *reach, dx, dy, area));
        *shown = Some((key.clone(), dx, dy));
        if let Some(job) = self.job.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let texture = writable(&mut self.texture, &self.focus_stash)?;
        if let Some(image) = image {
            if area == [0, 0, w, h] {
                texture.set(image, TextureOptions::LINEAR);
            } else {
                texture.set_partial([area[0], area[1]], image, TextureOptions::LINEAR);
            }
        }
        self.key = Some(key.clone());
        self.shown_fine = false;
        self.settle = None;
        Some((texture.id(), screen))
    }

    /// Starts drawing the two pictures of [`MoveLayers`] on a thread:
    /// the page of `key` with `ids` left out, and `ids` alone on a clear
    /// picture, where they stand, with where the latter has pixels. The
    /// thread first asks [`tracedraw_render::moves_as_a_layer`] (the page
    /// part `visible` shows) and gives `None` when the move may not be
    /// shown so; asked here, on a drawing of many objects it held the
    /// frame for seconds before the drag could follow the pointer, and so
    /// did the scan of the pixels (#5832).
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn start_move_layers(
        &mut self,
        ctx: &Context,
        doc: &Document,
        page: PageId,
        key: &Key,
        vt: ViewTransform,
        ids: &[ShapeId],
        visible: tracedraw_core::geometry::Rect,
    ) -> Option<MoveLayersState> {
        // A copy no longer kept is freed on the thread too (#5832).
        let (shared, stale) = match self.snapshot.clone() {
            Some(shared) => (shared, None),
            None => self.copy_of(doc, key.revision),
        };
        let lut = key.proof.then(|| {
            self.proof
                .get_or_insert_with(|| std::sync::Arc::new(ProofLut::new()))
                .clone()
        });
        let (w, h) = key.size;
        let opts = RenderOptions {
            width: w,
            height: h,
            view: vt,
            preview: None,
            wireframe: key.wireframe,
            simulate_overprints: key.simulate_overprints,
            complex_effects: key.complex_effects,
            anti_alias: true,
            draft: true,
            focus: None,
            paper: true,
            smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
        };
        // The page without them: they are moved far out of every view.
        let without = RenderOptions {
            preview: Some(Preview {
                shapes: ids.iter().copied().collect(),
                transform: Affine::translate((1.0e7, 1.0e7)),
                scene: None,
            }),
            ..opts.clone()
        };
        // They alone, on a clear picture.
        let alone = RenderOptions {
            focus: Some((ids.to_vec(), 0.0)),
            paper: false,
            ..opts
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gives_up = cancel.clone();
        let wake = ctx.clone();
        let moved_ids = ids.to_vec();
        let started = start_worker("canvas-move-layers", move || {
            drop(stale);
            if !tracedraw_render::moves_as_a_layer(&shared, page, &moved_ids, visible) {
                let _ = tx.send(None);
                wake.request_repaint();
                return;
            }
            let draw = |o: &RenderOptions| {
                if gives_up.load(std::sync::atomic::Ordering::Relaxed) {
                    return None;
                }
                let pixmap = render_page(&shared, page, o)?;
                try_to_image(&pixmap, lut.as_deref())
            };
            let out = draw(&without).and_then(|base| {
                let moved = draw(&alone)?;
                let reach = painted_reach(&moved);
                Some((base, moved, reach))
            });
            let _ = tx.send(out);
            wake.request_repaint();
        });
        if started.is_err() {
            return None;
        }
        Some(MoveLayersState::Drawing { rx, cancel })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn worker_ready(&self, ctx: &Context) -> bool {
        let Some(until) = self.worker_retry_until else {
            return true;
        };
        let now = ctx.input(|i| i.time);
        if now >= until {
            return true;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn worker_failed(&mut self, ctx: &Context, error: std::io::Error) {
        log::warn!("Cannot start a canvas worker: {error}");
        self.worker_retry_until = Some(ctx.input(|i| i.time) + WORKER_RETRY);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(WORKER_RETRY));
    }

    /// The margin the picture is drawn with: [`Self::margin`] for the
    /// main canvas, none for the Pixels view (`window`) or a page beside
    /// the current one.
    fn margin_for(&self, window: bool) -> u32 {
        if window || self.follows_zoom {
            0
        } else {
            self.margin.min(256)
        }
    }

    /// The colour drag is over: forget the key of the picture shown, and
    /// keep the picture itself, so the next frame renders the whole page
    /// once. The live region covers only what the fast path can prove
    /// the colour changes; a corner of a mitered join, a faint shadow
    /// tail or anything rarer the bounds miss can reach a little past
    /// it, and this draws it as the page stands (#3559).
    pub fn end_live_colour_drag(&mut self) {
        self.key = None;
    }

    pub(crate) fn picture_uv(&self, _id: TextureId) -> Rect {
        #[cfg(not(target_arch = "wasm32"))]
        if self.pan_texture.matches(_id) {
            return self.pan_texture.uv();
        }
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.))
    }

    // Level caching and edits in place expect unshifted texture coordinates.
    #[cfg(not(target_arch = "wasm32"))]
    fn restore_pan_texture(&mut self) {
        if let (Some(texture), Some((_, image))) = (&mut self.texture, self.pan_pixels.as_deref()) {
            if self.pan_texture.matches(texture.id()) {
                texture.set(image.clone(), TextureOptions::LINEAR);
            }
        }
        self.pan_texture = Default::default();
    }

    /// A group goes into focus (#6215): the finished picture of the
    /// ordinary view is kept for [`Raster::leave_focus`], then the view is
    /// drawn anew for the focus. Nothing is kept while a render runs, a
    /// pan has the picture shifted, or the view is in focus already.
    pub fn enter_focus(&mut self) {
        if self.focus_stash.is_none() {
            #[cfg(not(target_arch = "wasm32"))]
            let busy = self.job.is_some()
                || self
                    .texture
                    .as_ref()
                    .is_some_and(|t| self.pan_texture.matches(t.id()));
            #[cfg(target_arch = "wasm32")]
            let busy = false;
            if let (false, Some(key), Some(texture), Some(page_rect)) = (
                busy,
                self.key.clone(),
                self.texture.clone(),
                self.page_rect,
            ) {
                if key.focus.is_none() {
                    self.focus_stash = Some(Box::new(FocusStash {
                        key,
                        texture,
                        page_rect,
                        picture_page: self.picture_page,
                        exact_front: self.exact_front,
                        shown_fine: self.shown_fine,
                    }));
                }
            }
        }
        self.clear_pictures();
    }

    /// Focus left (#6215): the view is drawn anew, but the picture kept by
    /// [`Raster::enter_focus`] comes back with its key, so when the
    /// drawing, the page and the view are what it showed it is shown at
    /// once; else it shows while the new picture is drawn.
    pub fn leave_focus(&mut self) {
        self.clear_pictures();
        if let Some(kept) = self.focus_stash.take() {
            let FocusStash {
                key,
                texture,
                page_rect,
                picture_page,
                exact_front,
                shown_fine,
            } = *kept;
            self.key = Some(key);
            self.texture = Some(texture);
            self.page_rect = Some(page_rect);
            self.picture_page = picture_page;
            self.exact_front = exact_front;
            self.shown_fine = shown_fine;
        }
    }

    /// The texture shown, to draw into in place: not while it is the
    /// picture kept for the end of focus, which must stay as it is
    /// (#6215); a new texture is made for the focused view instead.
    fn writable_texture(&mut self) -> Option<&mut TextureHandle> {
        writable(&mut self.texture, &self.focus_stash)
    }

    /// Focus left another way (another page shown): the kept picture is
    /// of a view that will not come back.
    pub fn drop_focus_stash(&mut self) {
        self.focus_stash = None;
    }

    /// Drop the cached texture so the next frame re-renders (and the
    /// proofed colours, which the colour settings decide). A picture kept
    /// for the end of focus goes too: what made the picture old (colour
    /// settings, a reload) is not all in its key.
    pub fn invalidate(&mut self) {
        self.focus_stash = None;
        self.clear_pictures();
    }

    /// The view moves into or out of a focus level: drawn anew, a picture
    /// kept for the end of focus staying (#6215).
    pub fn refocus(&mut self) {
        self.clear_pictures();
    }

    fn clear_pictures(&mut self) {
        self.key = None;
        self.exact_front = false;
        #[cfg(not(target_arch = "wasm32"))]
        self.resident_tiles.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.draft_fills = None;
        }
        self.levels.clear();
        self.proof = None;
        self.settle = None;
        self.zoom_step = None;
        // A render under way is for what no longer holds.
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.job = None;
            self.progressive_page = None;
            self.requested_picture = None;
            self.rested = None;
            self.backdrop = None;
            self.backdrop_job = None;
            self.shown_doc = None;
            // Freed on a thread of its own, as a render frees its copy.
            if let Some((_, d)) = self.kept.take() {
                if let Err(error) = start_worker("tracedraw-canvas-release", move || drop(d)) {
                    log::debug!("Cannot start a canvas release worker: {error}");
                }
            }
        }
    }

    /// An option of the quick pictures alone changed (sharpened reduced
    /// pictures, tiny text as strips, quick curves): the pictures drawn
    /// at full quality do not depend on it and are kept, the shown one
    /// and those of the zooms the view showed, so coming back to one of
    /// them shows it at once; quick pictures and a quick render under
    /// way are of what no longer holds and go (#5913).
    pub fn draft_options_changed(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.draft_fills = None;
            if self.job.as_ref().is_some_and(|j| !j.fine) {
                if let Some(job) = self.job.take() {
                    job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            self.backdrop = None;
            self.backdrop_job = None;
            self.pan_ahead = None;
        }
        self.levels.retain(|l| l.fine);
        if !self.shown_fine {
            self.key = None;
            self.settle = None;
            self.zoom_step = None;
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.rested = None;
                self.restore_pan_texture();
                self.pan_pixels = None;
                self.shown_doc = None;
            }
        }
    }

    /// True once a picture has been rendered.
    pub fn has_picture(&self) -> bool {
        self.texture.is_some()
    }

    /// How many renders this picture has started.
    /// The part of the page the picture shows, page mm.
    #[cfg(test)]
    pub fn shown_part(&self) -> Option<tracedraw_core::geometry::Rect> {
        self.page_rect
    }

    pub fn render_count(&self) -> u64 {
        self.renders
    }

    /// True while a picture is on its way: a render running on its
    /// thread, or a moved view waiting to rest before it is rendered.
    #[cfg(test)]
    pub fn drawing(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.job.is_some() {
            return true;
        }
        self.settle.is_some()
    }

    /// True when the picture shown was rendered at `zoom`: false while it
    /// is shown scaled after a zoom, until the new one comes (#5346).
    pub fn picture_at_zoom(&self, zoom: f32) -> bool {
        self.texture.is_some() && self.key.as_ref().is_some_and(|k| k.zoom == zoom)
    }

    /// The zoom the picture shown was rendered at, for tests.
    #[cfg(test)]
    pub fn picture_zoom(&self) -> Option<f32> {
        self.texture.as_ref()?;
        self.key.as_ref().map(|k| k.zoom)
    }

    /// Every picture after the first drawn on its thread, each waiting
    /// for `hold` before it draws, as a slow page would, for tests.
    #[cfg(test)]
    pub fn hold_renders(&mut self, hold: std::sync::Arc<std::sync::Mutex<()>>) {
        self.threaded = true;
        self.hold = Some(hold);
    }

    /// The drawing revision of the picture currently held in `texture`.
    pub fn shown_revision(&self) -> Option<u64> {
        self.texture.as_ref()?;
        self.key.as_ref().map(|k| k.revision)
    }

    /// True when `texture` already holds an up-to-date plain render of `page`
    /// at `revision` for `(view, rect, ppp, complex_effects)` with no job in
    /// flight, so [`Raster::texture`] will return it without reading `doc`.
    pub fn has_exact_plain_picture(
        &self,
        revision: u64,
        page: PageId,
        view: &View,
        rect: Rect,
        ppp: f32,
        complex_effects: bool,
    ) -> bool {
        if self.texture.is_none() {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.job.is_some() {
            return false;
        }
        let m = self.margin_for(false);
        let w = (rect.width() * ppp).round().max(1.0) as u32 + 2 * m;
        let h = (rect.height() * ppp).round().max(1.0) as u32 + 2 * m;
        let want = Key {
            revision,
            page,
            zoom: view.zoom,
            offset: view.origin - rect.min,
            size: (w, h),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects,
            proof: false,
            focus: None,
            viewport_grid: None,
            pixels: None,
        };
        self.key.as_ref() == Some(&want)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn texture(
        &mut self,
        ctx: &Context,
        doc: &Document,
        page: PageId,
        view: &View,
        rect: Rect,
        preview: Option<(Vec<ShapeId>, Affine)>,
        revision: u64,
        wireframe: bool,
        simulate_overprints: bool,
        complex_effects: bool,
        proof: bool,
        focus: Option<(Vec<ShapeId>, f32)>,
        pixel_dpi: Option<f64>,
    ) -> Option<(TextureId, Rect)> {
        // A previous picture can bridge an edit or view change, but not a
        // page change: its paper and objects would flash on the new page.
        // Leave only the canvas paper until the new page is ready.
        if self.picture_page != Some(page) {
            if self.picture_page.is_some() {
                // A page that drew quickly is drawn at once, in this
                // frame, so PgUp/PgDn between quick pages shows no frame
                // of bare paper either (#5113); a slow one is drawn on its
                // thread, the window answering meanwhile.
                #[cfg(not(target_arch = "wasm32"))]
                {
                    #[cfg(test)]
                    let slow = self.always_slow || self.last_seconds > PAGE_TURN_AT_ONCE;
                    #[cfg(not(test))]
                    let slow = self.last_seconds > PAGE_TURN_AT_ONCE;
                    self.awaiting_page = slow;
                }
                self.invalidate();
                self.texture = None;
                self.page_rect = None;
            }
            self.picture_page = Some(page);
        }
        let ppp = ctx.pixels_per_point();
        let rect = whole_device_pixels(rect, ppp);
        // The picture is drawn for the view the wheel's glide lands at,
        // not for the view on its way to it: one render a turn, not one
        // for a zoom the glide has already passed. The Pixels view is
        // drawn at one render pixel per document pixel, and where it is
        // drawn is the view; no aim there.
        let zoom_target = self.zoom_target.take();
        let key_view = if pixel_dpi.is_some() {
            *view
        } else {
            zoom_target.unwrap_or(*view)
        };
        let window = pixel_dpi.and_then(|dpi| pixel_window(&key_view, rect, dpi, ppp));
        // The picture reaches `margin` device pixels past the canvas on
        // every side, so a short pan shows sharp pixels instead of the
        // small backdrop at the edge it uncovers (#4291).
        #[cfg(not(target_arch = "wasm32"))]
        let tiled_viewport = !self.follows_zoom
            && self.snapshot.is_some()
            && window.is_none()
            && pixel_dpi.is_none()
            && preview.is_none()
            && focus.is_none()
            && doc.page(page).is_ok_and(|page| {
                page.layers.iter().fold(0usize, |count, layer| {
                    count.saturating_add(layer.shapes.len())
                }) >= 4096
            });
        #[cfg(target_arch = "wasm32")]
        let tiled_viewport = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tiled_viewport = tiled_viewport;
        }
        let m = if tiled_viewport { 0 } else { self.margin_for(window.is_some()) };
        let (w, h) = match window {
            Some(win) => (win.w, win.h),
            None => (
                (rect.width() * ppp).round().max(1.0) as u32 + 2 * m,
                (rect.height() * ppp).round().max(1.0) as u32 + 2 * m,
            ),
        };
        let screen = window.map_or(rect, |win| win.screen).expand(m as f32 / ppp);
        let key = Key {
            revision,
            page,
            zoom: key_view.zoom,
            offset: key_view.origin - rect.min,
            size: (w, h),
            preview: preview
                .as_ref()
                .map(|(s, t)| (s.iter().copied().collect(), t.as_coeffs())),
            wireframe,
            simulate_overprints,
            complex_effects,
            proof,
            focus: focus
                .as_ref()
                .map(|(ids, v)| (ids.clone(), (v * 1000.0) as u32)),
            viewport_grid: tiled_viewport.then_some(ppp.to_bits()),
            pixels: window
                .zip(pixel_dpi)
                .map(|(win, dpi)| ((dpi * 1000.0).round() as u64, win.ix0, win.iy1)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.pan_reuse || self.live_region.is_some()
                || !self.key.as_ref().is_some_and(|old|
                    old.zoom == key.zoom && old.same_but_view(&key, false))
            {
                self.restore_pan_texture();
            }
            self.requested_picture = Some(key.clone());
        }
        // The drawing of the picture shown, while it is the one asked for.
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(k), Some(snap)) = (self.key.as_ref(), self.snapshot.as_ref()) {
            if k.revision == revision
                && self
                    .shown_doc
                    .as_ref()
                    .is_none_or(|(r, d)| *r != revision || !std::sync::Arc::ptr_eq(d, snap))
            {
                self.shown_doc = Some((revision, snap.clone()));
            }
        }
        let device_origin = |offset: f32| {
            let pixel = f64::from(offset * ppp) + f64::from(m);
            if tiled_viewport { pixel.round() } else { pixel }
        };
        let vt = match (window, pixel_dpi) {
            // One render pixel per document pixel, the window's top-left
            // one at the corner.
            (Some(win), Some(dpi)) => ViewTransform {
                zoom: dpi / 25.4,
                origin_x: -(win.ix0 as f64),
                origin_y: win.iy1 as f64,
                stretch_y: 1.0,
            },
            _ => ViewTransform {
                zoom: (key_view.zoom * ppp) as f64,
                origin_x: device_origin(key_view.origin.x - rect.min.x),
                origin_y: device_origin(key_view.origin.y - rect.min.y),
                stretch_y: 1.0,
            },
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.resident_tiles.clear();
            if tiled_viewport
                && key_view.zoom == view.zoom
                && key_view.origin == view.origin
                && self.live_region.is_none()
            {
                if let Some(pieces) = self.cover_with_resident_tiles(&key, vt, screen, ppp) {
                    let (texture, at, _) = *pieces.first()?;
                    self.resident_tiles = pieces;
                    // The view rests on these tiles as on a picture: the
                    // backdrop is drawn once it has rested (#6523). Each
                    // frame set the rest back, so a large drawing, shown
                    // from its tiles at rest, never had a backdrop, and a
                    // zoom out or a long pan showed bare paper.
                    let same = self.requested_picture.as_ref() == Some(&key);
                    let now = ctx.input(|i| i.time);
                    self.rested = self.rested.filter(|_| same).or(Some(now));
                    self.requested_picture = Some(key);
                    if let Some(job) = self.job.take() {
                        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.settle = None;
                    self.zoom_step = None;
                    return Some((texture, at));
                }
            }
        }
        // A fill or an outline colour dragged in a colour picker changes
        // only the selection's look: the part of the page it covers is
        // rendered anew into the picture shown, the rest of which still
        // is the page as it stands (each move only takes the move before
        // back and colours the same objects again, #3559). Skipped while
        // the picture shown is of another view or drawing state: the
        // usual render brings it up to date first.
        // A frame of a live drag: only the part of the page the moved
        // objects covered in the frame shown and the part they cover now
        // are drawn again, into the picture shown, with everything above
        // and beneath them in paint order (#4483). A small object dragged
        // over a large page drew the whole page at every frame.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((region, pv)) = self.drag_region(doc, &key, window.is_none(), vt, preview.as_ref()) {
            if let Some(job) = self.job.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let px = sub_view(vt, w, h, region).map_or(0, |(_, _, rw, rh, _)| u64::from(rw) * u64::from(rh));
            if let Some(out) = self.live_frame(doc, page, [Some(region), None], &key, vt, screen, Some(pv)) {
                self.part_rate = (px > 0).then(|| self.last_seconds / px as f64);
                return Some(out);
            }
        }
        // A frame of a move of plain objects too large on screen for
        // that: the page without them with them laid over it where the
        // drag takes them, both drawn once for the whole drag (#5757).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(out) = self.layered_move_frame(ctx, doc, page, &key, window.is_none(), vt, screen, preview.as_ref()) {
            return Some(out);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.move_without_preview(ctx, doc, page, &key, window.is_none(), vt);
        // A move just let go: only the part of the page the moved
        // objects left and the part they reach now are drawn again, into
        // the picture of the drawing before the move, when nothing else
        // changed (#4556). A small object dropped on a large page had the
        // whole page drawn again.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(regions) = self.moved_regions(doc, &key, window.is_none(), vt) {
            if let Some(job) = self.job.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // Kept pictures of other zooms show the drawing before it.
            self.levels.clear();
            if let Some(out) = self.live_frame(doc, page, regions, &key, vt, screen, None) {
                return Some(out);
            }
        }
        let live = self.live_region.filter(|r| {
            window.is_none()
                && key.preview.is_none()
                && key.focus.is_none()
                && !self.follows_zoom
                && !self.defer
                && r.is_finite()
                && self.texture.is_some()
                && self
                    .key
                    .as_ref()
                    .is_some_and(|k| k.same_but_revision(&key))
        });
        if let Some(region) = live {
            // A render of the whole page still on its thread is of a
            // state the drag has left behind: its picture would paint
            // over the region rendered here.
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(job) = self.job.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(out) = self.live_frame(doc, page, [Some(region), None], &key, vt, screen, None) {
                return Some(out);
            }
        }
        // Rested only while the picture stays the one asked for.
        #[cfg(not(target_arch = "wasm32"))]
        let rested = self.rested.take();
        // A render on its thread: taken when ready; while it runs for the
        // view asked for (or the drawing changes faster than it draws), the
        // last picture shows, moved into place.
        // While there is nothing to show but the paper, do not adopt
        // even a completed picture if the requested view has changed.
        #[cfg(not(target_arch = "wasm32"))]
        if self.awaiting_page {
            if let Some(job) = self.job.as_ref().filter(|job| job.key != key) {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.poll_job(ctx) {
            // A full-quality picture of a view or drawing left behind:
            // nobody waits for it, and the quick one of the new state
            // comes next (#4902).
            if let Some(job) = self.job.as_ref().filter(|j| j.fine && j.key != key) {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let now = ctx.input(|i| i.time);
            // The view keeps zooming, a step every few frames: the running
            // render keeps its turn and is not given up, or every render
            // would give up before any of them is done, and the one for
            // the zoom the wheel stopped at would start over from nothing.
            // Each step re-arms the wait, so a wheel that goes on never
            // rests it. The size it was started for does not matter: a
            // canvas resized while the wheel turns leaves that render just
            // as unwanted, and it held the render turn to the end (#5467).
            let stale_zoom = self.job.as_ref().is_some_and(|job| {
                job.key != key
                    && job.key.same_but_view(&key, true)
                    && self.zooms_at_once(&job.key, &key)
            });
            // A render for an earlier revision of the main canvas is
            // obsolete too (#3903): letting it run to completion wastes
            // CPU while holding both the render turn and the old document
            // snapshot. But only once the drawing has rested at the latest
            // revision: while it changes every frame (a shadow, a fill or
            // a handle dragged over a picture or a heavy page), giving up
            // at each change meant no picture ever came until the drag
            // stopped (#4233). The running render ends, its picture shows,
            // and the next one starts at the latest revision.
            let since = match self.revision_since {
                Some((rev, t)) if rev == key.revision => t,
                _ => {
                    self.revision_since = Some((key.revision, now));
                    now
                }
            };
            if let Some(job) = &self.job {
                if !self.follows_zoom && job.key.revision != key.revision {
                    let due = since + REVISION_REST;
                    if now >= due {
                        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
                    }
                }
            }
            if stale_zoom {
                let due = match &self.settle {
                    Some((k, due)) if *k == key => *due,
                    _ => {
                        // The wait follows the wheel's own pace, the way
                        // the glide's length does: notches a beat apart
                        // wait a few frames, so a wheel that has stopped
                        // is told from one that goes on soon; slower
                        // turns wait longer, and the render in flight
                        // lands between the notches all the same.
                        let gap = self.zoom_step.take().map_or(0.0, |t| (now - t).max(0.0));
                        self.zoom_step = Some(now);
                        now + (gap * ZOOM_SETTLE_PACE).clamp(ZOOM_SETTLE_MIN, SETTLE_SECONDS)
                    }
                };
                if now < due {
                    self.settle = Some((key, due));
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
                } else {
                    // The view has settled: a render for a zoom it has
                    // already left. Nobody will see its picture, and the
                    // one for this zoom would wait for all of it, so a
                    // large drawing stayed blurry for two whole renders
                    // after each zoom step (#2522). It gives up at its
                    // next object; the scaled picture shows meanwhile, and
                    // the settled zoom's render starts when it has.
                    self.zoom_step = None;
                    if let Some(job) = &self.job {
                        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                return self.shown_meanwhile(view, screen);
            }
            let running_for_this = self.job.as_ref().is_some_and(|j| j.key == key);
            if running_for_this || window.is_none() {
                return self.shown_meanwhile(view, screen);
            }
        }
        // Back at a zoom the view showed: its kept picture at once, no
        // render (#3894).
        if window.is_none()
            && !tiled_viewport
            && !self.follows_zoom
            && self.key.as_ref() != Some(&key)
            && self.back_to_level(&key)
        {
            self.refresh_level_budget();
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(job) = self.job.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // The picture asked for is shown, drawn quickly (large procedural
        // fills on a coarser grid): once the view has rested a moment it
        // is drawn once more at full quality, on a thread, the quick one
        // showing until then (#4902). Pictures of a moving view, of a
        // drag and of the pages beside the current one stay quick.
        #[cfg(not(target_arch = "wasm32"))]
        let mut fine_pass = self.awaiting_page;
        #[cfg(not(target_arch = "wasm32"))]
        if self.key.as_ref() == Some(&key)
            && self.texture.is_some()
            && !self.shown_fine
            && self.job.is_none()
            && window.is_none()
            && !self.follows_zoom
            && !self.defer
            && key.preview.is_none()
            && key.focus.is_none()
            && zoom_target.is_none()
            && self.page_has_draft_fills(doc, page, revision)
        {
            let now = ctx.input(|i| i.time);
            let since = rested.unwrap_or(now);
            if now - since >= FINE_REST {
                fine_pass = true;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(FINE_REST - (now - since)));
            }
        }
        #[cfg(target_arch = "wasm32")]
        let fine_pass = false;
        if self.key.as_ref() == Some(&key) && !fine_pass {
            if let Some(t) = &self.texture {
                self.settle = None;
                self.zoom_step = None;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.rested = rested.or_else(|| Some(ctx.input(|i| i.time)));
                }
                // The picture of the view the glide lands at, shown while
                // the view is still on its way to it: placed by the view
                // the canvas shows, filling the window exactly once the
                // view has landed on it.
                let carried = zoom_target.is_some()
                    && (key_view.zoom != view.zoom || key_view.origin != view.origin);
                let at = if carried {
                    self.page_rect.map_or(screen, |r| view.rect_to_screen(r))
                } else {
                    screen
                };
                return Some((t.id(), at));
            }
        }
        // The view moved (pan, scroll, zoom) and nothing else changed:
        // show the last render moved into place until the view rests. A
        // pan shows the old picture as sharp as it was; a zoom scales it,
        // blurry, so the main canvas renders the new zoom at once on a
        // thread. One render at a time: one still running for an earlier
        // step of the zoom keeps its turn (waited for above); once the
        // turn is free, the zoom the view is at goes next, without
        // waiting for the wheel to rest (with the turn idle, the wait
        // would only keep the next picture from ever coming); and a
        // render running when the wheel has stopped, for a zoom the view
        // has left, is asked to give up (above), the settled zoom going
        // next.
        let mut zoom_now = false;
        if window.is_none() && !fine_pass {
            if let (Some(old), Some(t), Some(page_rect)) =
                (self.key.as_ref(), self.texture.as_ref(), self.page_rect)
            {
                let moved = old.same_but_view(&key, self.follows_zoom);
                zoom_now = moved && self.zooms_at_once(old, &key);
                if moved && !zoom_now {
                    let now = ctx.input(|i| i.time);
                    let due = match &self.settle {
                        Some((k, due)) if *k == key => *due,
                        _ => {
                            now + if self.light_zoom && old.zoom != key.zoom {
                                LIGHT_SETTLE_SECONDS
                            } else {
                                SETTLE_SECONDS
                            }
                        }
                    };
                    if now < due {
                        self.settle = Some((key, due));
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
                        return Some((t.id(), view.rect_to_screen(page_rect)));
                    }
                }
            }
        }
        // The browser draws on its one thread: never set there; the
        // program draws on a thread whatever the zoom (#3440).
        #[cfg(any(target_arch = "wasm32", not(test)))]
        let _ = zoom_now;
        // A pan rested at the zoom shown: the pixels still in view are
        // kept, moved by whole device pixels, and only the edge the pan
        // uncovered is drawn (#5458).
        #[cfg(not(target_arch = "wasm32"))]
        if window.is_none() && !fine_pass && !zoom_now && !self.defer && !tiled_viewport {
            if let Some(out) = self.pan_from_kept(doc, page, &key, vt, ppp, screen) {
                return Some(out);
            }
        }
        if self.defer {
            ctx.request_repaint();
            let t = self.texture.as_ref()?;
            let page_rect = self.page_rect?;
            return Some((t.id(), view.rect_to_screen(page_rect)));
        }
        if !self.levels.is_empty() {
            self.refresh_level_budget();
        }
        self.settle = None;
        self.zoom_step = None;
        let opts = RenderOptions {
            width: w,
            height: h,
            view: vt,
            preview: preview.map(|(shapes, transform)| Preview {
                shapes: shapes.into_iter().collect(),
                transform,
                // One revision of the drawing: the frames of a drag
                // keep what lies beneath the moved objects (#4482).
                scene: Some(revision),
            }),
            wireframe,
            simulate_overprints,
            complex_effects,
            anti_alias: true,
            draft: !fine_pass && !tiled_viewport,
            focus,
            paper: true,
            smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
        };
        let lut = proof.then(|| {
            self.proof
                .get_or_insert_with(|| std::sync::Arc::new(ProofLut::new()))
                .clone()
        });
        let picture_rect = tracedraw_core::geometry::Rect::new(
            -vt.origin_x / vt.zoom,
            (vt.origin_y - h as f64) / vt.zoom,
            (w as f64 - vt.origin_x) / vt.zoom,
            vt.origin_y / vt.zoom,
        );
        let page_rect = window.is_none().then_some(picture_rect);
        // Document pixels are blown up as blocks, the way they will look.
        let filter = if window.is_some() {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        // With a picture to show meanwhile, the page is drawn on a
        // thread of its own, the window answering all along: every
        // change and every step of the Pixels view too, not only a page
        // that drew slowly, which a quick page that a change made slow
        // (and every edit of a page just under that) held the frame for
        // (#3440). A page beside the current one always was: many of
        // them come due in the same moment, once a zoom rests (#903).
        #[cfg(test)]
        if self.always_slow {
            self.last_seconds = 1.0;
        }
        #[cfg(test)]
        let threaded = self.threaded
            || (window.is_none()
                && (self.last_seconds > SLOW_RENDER || self.follows_zoom || zoom_now));
        #[cfg(not(test))]
        let threaded = true;
        #[cfg(not(target_arch = "wasm32"))]
        if self.awaiting_page || tiled_viewport || (threaded && self.texture.is_some()) {
            if !self.worker_ready(ctx) {
                return self.shown_meanwhile(view, screen);
            }
            // The Pixels view's picture shows where its document pixels
            // now are while the next one is drawn.
            let page_rect = Some(picture_rect);
            // Another page's job (or a stale one) is running: the last
            // picture shows meanwhile, and the job holding the turn
            // repaints when it ends. A page beside the current one
            // yields to it.
            let turns = self.turns.unwrap_or_else(program_turns);
            let Some(turn) = turns.take(!self.follows_zoom) else {
                if let Some(wait) = turns.retry_after() {
                    ctx.request_repaint_after(wait);
                }
                return self.shown_meanwhile(view, screen);
            };
            let (doc, stale) = match self.snapshot.clone() {
                Some(shared) => (shared, None),
                None => self.copy_of(doc, key.revision),
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = ctx.clone();
            #[cfg(test)]
            let hold = self.hold.clone();
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let gives_up = cancel.clone();
            // The main canvas's picture comes a band at a time, the middle
            // of the window first, laid over the last one as it comes
            // (#2389); the pages beside it come whole. Only over a picture
            // of the same drawing (the view moved): over one from before a
            // change, the bands showed two drawings at once, cut along the
            // bands' edges, so a shadow being dragged flickered in pieces
            // as each step of the drag came (#3562).
            let same_drawing = self
                .key
                .as_ref()
                .is_some_and(|old| old.same_but_view(&key, true));
            // Tile rows use the exact physical grid even on the first view.
            let (bands_tx, mut bands) = if !tiled_viewport && (self.follows_zoom || !same_drawing || fine_pass) {
                (None, None)
            } else {
                let (t, r) = std::sync::mpsc::channel();
                (Some(t), Some(r))
            };
            // A large page is drawn in tiles, a row of them at a time, and
            // the rows still put the picture together; but over a picture
            // of the drawing before a change they are not shown as they
            // come, as for a smaller page (#3562): the page showed white
            // and dark strips and a new colour in bands for seconds after
            // a fill or a resize (#6623). The last picture stays until the
            // new one is whole. The first picture of a page, with nothing
            // under it, still comes a row at a time.
            if tiled_viewport && self.key.is_some() && !same_drawing {
                bands = None;
            }
            if self.progressive_page.as_ref().is_some_and(|p| !p.matches(&doc, page)) {
                self.progressive_page = None;
            }
            let prepared = (bands_tx.is_some() && opts.preview.is_none() && opts.focus.is_none())
                .then(|| self.progressive_page.get_or_insert_with(|| {
                    std::sync::Arc::new(tracedraw_render::ProgressivePage::new(doc.clone(), page))
                }).clone());
            let first = ctx.input(|i| i.pointer.hover_pos())
                .filter(|p| !self.follows_zoom && rect.contains(*p))
                .map_or(h / 2, |p| ((p.y - rect.top()) * ppp).clamp(0.0, h as f32) as u32);
            if let Err(error) = start_worker("tracedraw-canvas", move || {
                #[cfg(test)]
                let _held = hold.as_ref().map(|m| m.lock());
                let t = web_time::Instant::now();
                let image = match &bands_tx {
                    Some(bands_tx) => {
                        let band_wake = wake.clone();
                        let lut = lut.as_deref();
                        // Each band is converted once (proofed when asked)
                        // and its pixels kept for the final picture, not
                        // converted again from the whole page (#4597).
                        let whole = std::sync::Mutex::new(Converted::new(w, h));
                        let band = |y0: u32, rows: &tiny_skia::Pixmap| {
                            let Some(part) = try_to_image(rows, lut) else {
                                return;
                            };
                            if let Ok(mut whole) = whole.lock() {
                                whole.put(y0, &part);
                            }
                            if bands_tx.send((y0, part)).is_ok() {
                                band_wake.request_repaint();
                            }
                        };
                        // The picture is put together here from the bands,
                        // not also in a whole picture of the render's own
                        // (#5916).
                        let drawn = if tiled_viewport {
                            prepared.as_deref().and_then(|prepared| {
                                tracedraw_render::render_page_viewport_tiles(
                                    &doc, page, &opts, &gives_up, &band, prepared,
                                )
                            }).map(tracedraw_render::Progressive::Whole)
                        } else {
                            render_page_progressive_visited(
                                &doc, page, &opts, &gives_up, first, &band, prepared.as_deref(),
                            )
                        };
                        let whole = whole.into_inner().ok().and_then(Converted::finished);
                        let from_bands = whole.is_some() && drawn.is_some();
                        let image = match drawn {
                            Some(tracedraw_render::Progressive::Whole(pm)) => {
                                whole.or_else(|| try_to_image(&pm, lut))
                            }
                            // A band that could not be converted (too
                            // little memory): the picture drawn whole.
                            Some(tracedraw_render::Progressive::Bands) => whole.or_else(|| {
                                render_page_cancellable(&doc, page, &opts, &gives_up)
                                    .and_then(|pm| try_to_image(&pm, lut))
                            }),
                            None if tiled_viewport && !gives_up.load(std::sync::atomic::Ordering::Relaxed) => {
                                render_page_cancellable(&doc, page, &opts, &gives_up)
                                    .and_then(|pm| try_to_image(&pm, lut))
                            }
                            None => None,
                        };
                        image.map(|image| (image, from_bands))
                    }
                    None => render_page_cancellable(&doc, page, &opts, &gives_up)
                        .and_then(|pm| try_to_image(&pm, lut.as_deref()))
                        .map(|image| (image, false)),
                };
                let _ = tx.send(image.map(|(image, from_bands)| FinishedPicture {
                    image,
                    seconds: t.elapsed().as_secs_f64(),
                    from_bands,
                }));
                drop(doc);
                drop(stale);
                drop(turn);
                wake.request_repaint();
            }) {
                self.worker_failed(ctx, error);
                return self.shown_meanwhile(view, screen);
            }
            self.worker_retry_until = None;
            self.renders += 1;
            self.job = Some(Job {
                key,
                page_rect,
                rx,
                cancel,
                bands,
                incoming: None,
                arrived: Vec::new(),
                size: (w, h),
                filter,
                fine: fine_pass || tiled_viewport,
            });
            return self.shown_meanwhile(view, screen);
        }
        let t = web_time::Instant::now();
        self.renders += 1;
        let pixmap = render_page(doc, page, &opts)?;
        let image = try_to_image(&pixmap, lut.as_deref())?;
        self.last_seconds = t.elapsed().as_secs_f64();
        self.take_picture(ctx, image, filter, key, page_rect, None);
        self.shown_fine = fine_pass;
        self.texture.as_ref().map(|t| (t.id(), screen))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn waiting_for_cold_tiles(&self) -> bool {
        self.tiled_viewport && self.texture.is_none()
    }

    /// The whole page drawn small, for the parts of the canvas the page's
    /// picture does not reach while the view moves (#2048). The picture
    /// covers the canvas only, the part of the page on screen when it was
    /// rendered: zoomed out, or panned, it is shown scaled or shifted into
    /// place until the new one is ready, and the rest of the page showed
    /// as blank paper meanwhile, a white flash on a dark design at every
    /// zoom step. The backdrop is `area` (page mm: the page and what is drawn
    /// beside it, see `App::backdrop_area`) fitted into
    /// the canvas `rect`, at most [`BACKDROP_MAX`] pixels a side: one more
    /// texture no larger than the picture's own, whatever the zoom.
    ///
    /// It is drawn on one thread of its own (not in bands on every core
    /// as a picture somebody waits for is), once per change of the
    /// drawing, after the picture has been the one asked for during
    /// [`BACKDROP_REST`] seconds (so never while the drawing changes or
    /// the view moves) and once the pointer is still with no button or
    /// key held: the drawing is copied for the thread in that frame,
    /// which on a large drawing takes a frame's time nobody then sees.
    /// It takes no render turn: a zoom that starts meanwhile renders at
    /// once all the same. Returns the backdrop of
    /// the drawing as it is now and where it shows on screen, or `None`
    /// while there is none (a backdrop of an earlier state is never
    /// shown: it would bring back what was deleted).
    ///
    /// Call it after [`Raster::texture`], every frame.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    pub fn backdrop(
        &mut self,
        ctx: &Context,
        doc: &Document,
        page: PageId,
        area: tracedraw_core::geometry::Rect,
        view: &View,
        rect: Rect,
        revision: u64,
        wireframe: bool,
        simulate_overprints: bool,
        complex_effects: bool,
        proof: bool,
    ) -> Option<(TextureId, Rect)> {
        if self.waiting_for_cold_tiles() {
            return None;
        }
        // The one on its thread: taken when ready.
        if let Some(job) = &self.backdrop_job {
            match job.rx.try_recv() {
                Ok(image) => {
                    let job = self.backdrop_job.take()?;
                    if let Some(image) = image {
                        let texture = match self.backdrop.take() {
                            Some(mut b) => {
                                b.texture.set(image, TextureOptions::LINEAR);
                                b.texture
                            }
                            None => {
                                ctx.load_texture("page backdrop", image, TextureOptions::LINEAR)
                            }
                        };
                        self.backdrop = Some(Backdrop {
                            texture,
                            key: job.key.clone(),
                            page_rect: job.page_rect,
                        });
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.backdrop_job = None,
            }
        }
        let ppp = ctx.pixels_per_point();
        let (aw, ah) = (area.width(), area.height());
        if !(aw.is_finite() && ah.is_finite() && aw > 0.0 && ah > 0.0) {
            return None;
        }
        // The page fitted into the canvas, as Zoom To Page shows it.
        let scale = ((rect.width() * ppp) as f64 / aw)
            .min((rect.height() * ppp) as f64 / ah)
            .min(BACKDROP_MAX / aw.max(ah));
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let w = (aw * scale).ceil().max(1.0) as u32;
        let h = (ah * scale).ceil().max(1.0) as u32;
        let q = |v: f64| (v * 1000.0).round() as i64;
        let key = BackKey {
            revision,
            page,
            area: [q(area.x0), q(area.y0), q(area.x1), q(area.y1)],
            size: (w, h),
            wireframe,
            simulate_overprints,
            complex_effects,
            proof,
        };
        let have = self.backdrop.as_ref().is_some_and(|b| b.key == key);
        if !have && self.backdrop_job.is_none() && self.worker_ready(ctx) {
            let now = ctx.input(|i| i.time);
            // Not in a frame the hand is moving in: the copy of the
            // drawing made below may take that frame's time. (The
            // pointer's speed reads still for the first frames of a
            // move, so a move in this very frame counts too.)
            let idle = ctx.input(|i| {
                i.pointer.is_still()
                    && i.pointer.time_since_last_movement() > 0.0
                    && !i.pointer.any_down()
                    && i.keys_down.is_empty()
            });
            match self.rested {
                Some(since) if now - since >= BACKDROP_REST && !idle => {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(BACKDROP_IDLE));
                }
                Some(since) if now - since >= BACKDROP_REST => {
                    let opts = RenderOptions {
                        width: w,
                        height: h,
                        view: ViewTransform {
                            zoom: scale,
                            origin_x: -area.x0 * scale,
                            origin_y: area.y1 * scale,
                            stretch_y: 1.0,
                        },
                        preview: None,
                        wireframe,
                        simulate_overprints,
                        complex_effects,
                        anti_alias: true,
                        draft: true,
                        focus: None,
                        paper: true,
                        smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
                    };
                    let page_rect = tracedraw_core::geometry::Rect::new(
                        area.x0,
                        area.y1 - h as f64 / scale,
                        area.x0 + w as f64 / scale,
                        area.y1,
                    );
                    let lut = proof.then(|| {
                        self.proof
                            .get_or_insert_with(|| std::sync::Arc::new(ProofLut::new()))
                            .clone()
                    });
                    // The drawing shared by the caller, or the copy a
                    // zoom's renders share: made here, at rest, it is
                    // there for the first step of the next zoom.
                    let (doc, stale) = match self.snapshot.clone() {
                        Some(shared) => (shared, None),
                        None => self.copy_of(doc, revision),
                    };
                    let (tx, rx) = std::sync::mpsc::channel();
                    let wake = ctx.clone();
                    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let gives_up = cancel.clone();
                    if let Err(error) = start_worker("tracedraw-backdrop", move || {
                        let image = render_page_on_one_thread_cancellable(&doc, page, &opts, &gives_up)
                            .and_then(|pm| try_to_image(&pm, lut.as_deref()));
                        let _ = tx.send(image);
                        drop(doc);
                        drop(stale);
                        wake.request_repaint();
                    }) {
                        self.worker_failed(ctx, error);
                        return None;
                    }
                    self.worker_retry_until = None;
                    self.backdrops += 1;
                    self.backdrop_job = Some(BackJob {
                        key,
                        page_rect,
                        rx,
                        cancel,
                    });
                    return None;
                }
                Some(since) => {
                    let wait = (BACKDROP_REST - (now - since)).max(0.0);
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                }
                None => {}
            }
        }
        let b = self.backdrop.as_ref().filter(|b| b.key == key)?;
        Some((b.texture.id(), view.rect_to_screen(b.page_rect)))
    }

    /// True once the backdrop of the drawing at `revision` is there.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn has_backdrop(&self, revision: u64) -> bool {
        self.backdrop
            .as_ref()
            .is_some_and(|b| b.key.revision == revision)
    }

    /// True while a backdrop is being drawn on its thread, for tests.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn backdrop_drawing(&self) -> bool {
        self.backdrop_job.is_some()
    }

    /// The backdrop's texture, for tests.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn backdrop_texture(&self) -> Option<TextureId> {
        self.backdrop.as_ref().map(|b| b.texture.id())
    }

    /// The drawing at `revision` for a render on a thread: the copy kept
    /// from the last render on a thread when it is of the same revision,
    /// or a new copy, kept for the next renders of the same drawing (the
    /// steps of a zoom, every picture of a drag). Also the copy no longer
    /// kept, for the render's thread to free (freeing a large drawing
    /// takes time the window's thread does not have). A drag on a large
    /// drawing copied all of it again for every picture of the drag, on
    /// the window's thread, so the object stalled before it followed the
    /// pointer (#2522).
    #[cfg(not(target_arch = "wasm32"))]
    fn copy_of(
        &mut self,
        doc: &Document,
        revision: u64,
    ) -> (std::sync::Arc<Document>, Option<std::sync::Arc<Document>>) {
        match &self.kept {
            Some((r, d)) if *r == revision => (d.clone(), None),
            _ => {
                let d = std::sync::Arc::new(doc.clone());
                let keep = Some((revision, d.clone()));
                let stale = std::mem::replace(&mut self.kept, keep);
                (d, stale.map(|(_, d)| d))
            }
        }
    }

    /// The copy of the drawing kept for renders on a thread, with its
    /// revision, for other pictures of the same drawing to share.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn kept_copy(&self) -> Option<(u64, std::sync::Arc<Document>)> {
        self.kept.clone()
    }

    /// True when the view asked for (`new`) differs from the picture's
    /// (`old`) by its zoom and the picture is the main canvas's: rendered
    /// at once on a thread instead of shown scaled until the view rests.
    /// The pages beside the current one in the Multipage View keep waiting
    /// (many come due at once, #903), as does every zoom with Light zoom
    /// on, and the browser has no threads.
    fn zooms_at_once(&self, old: &Key, new: &Key) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && !self.follows_zoom
            && !self.light_zoom
            && old.zoom != new.zoom
    }

    /// The bands of the picture being drawn on its thread that are done,
    /// on a see-through texture, and where it shows on screen: drawn
    /// over the last picture (shown scaled or moved into place
    /// meanwhile), so the window sharpens a band at a time instead of
    /// all at once at the end (#2389). `None` while no band has come, or
    /// for a render that gave up. With it, the parts of the screen the
    /// bands cover: the last picture must not show under them, or a
    /// see-through object there is drawn twice, darker, until the whole
    /// picture comes (#3639).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn incoming(&self, view: &View, ppp: f32) -> Option<(TextureId, Rect, Vec<Rect>)> {
        let job = self.job.as_ref()?;
        let requested = self.requested_picture.as_ref()?;
        if job.cancel.load(std::sync::atomic::Ordering::Relaxed)
            || job.key.zoom != view.zoom || !job.key.same_but_view(requested, true)
        {
            return None;
        }
        let tex = job.incoming.as_ref()?.id();
        let page = job.page_rect?;
        let zoom = f64::from(view.zoom * ppp);
        if (page.width() * zoom - f64::from(job.size.0)).abs() >= 0.01
            || (page.height() * zoom - f64::from(job.size.1)).abs() >= 0.01
        {
            return None;
        }
        let at = view.rect_to_screen(page);
        let min = (at.min.to_vec2() * ppp).round() / ppp;
        let at = Rect::from_min_size(min.to_pos2(), egui::vec2(job.size.0 as f32 / ppp, job.size.1 as f32 / ppp));
        let covered = band_rects(at, job.size.1, &job.arrived);
        Some((tex, at, covered))
    }

    /// The last picture, where its part of the page now is on screen
    /// (while a new one is drawn on its thread).
    #[cfg(not(target_arch = "wasm32"))]
    fn shown_meanwhile(&self, view: &View, screen: Rect) -> Option<(TextureId, Rect)> {
        let t = self.texture.as_ref()?;
        // A kept picture of a zoom nearer the view's, covering what the
        // window shows, is sharper than the last one scaled (#3894).
        if let (Some(cur), Some(cur_rect)) = (self.key.as_ref(), self.page_rect) {
            if !self.levels.is_empty() && !self.follows_zoom {
                let a = view.to_page(screen.left_top());
                let b = view.to_page(screen.right_bottom());
                let visible = tracedraw_core::geometry::Rect::new(
                    a.x.min(b.x),
                    a.y.min(b.y),
                    a.x.max(b.x),
                    a.y.max(b.y),
                );
                let mut pictures = vec![(cur.zoom, cur_rect)];
                pictures.extend(self.levels.iter().map(|l| (l.key.zoom, l.page_rect)));
                if let Some(i) = nearest_level(&pictures, view.zoom, visible).filter(|i| *i > 0) {
                    let l = &self.levels[i - 1];
                    return Some((l.texture.id(), view.rect_to_screen(l.page_rect)));
                }
            }
        }
        Some((
            t.id(),
            self.page_rect.map_or(screen, |r| view.rect_to_screen(r)),
        ))
    }

    /// Check at cache changes or before a new render, never on an
    /// unchanged frame. The render crate also shares its short-lived
    /// system memory sample with the decoded picture cache.
    fn refresh_level_budget(&mut self) {
        if cfg!(any(test, target_arch = "wasm32")) {
            return;
        }
        let now = web_time::Instant::now();
        if self
            .level_budget
            .last_sample
            .is_some_and(|last| now.duration_since(last) < std::time::Duration::from_secs(1))
        {
            return;
        }
        self.level_budget.last_sample = Some(now);
        #[cfg(not(target_arch = "wasm32"))]
        let expand = cfg!(target_pointer_width = "64")
            && matches!(
                crate::gpu::mode_in_use(),
                Some(crate::gpu::Mode::Hardware | crate::gpu::Mode::Gl)
            )
            && !crate::gpu::software();
        #[cfg(target_arch = "wasm32")]
        let expand = false;
        if self.level_budget.sample(tracedraw_render::render_memory_headroom(), expand) {
            self.trim_levels();
        }
    }

    /// Delete only old, retained pictures. Keep the displayed texture
    /// and the next frame's render separate from this cache.
    fn trim_levels(&mut self) {
        let (count, budget) = self.level_budget.capacity.limits();
        let mut bytes = 0_usize;
        let retain = self
            .levels
            .iter()
            .rev()
            .take(count)
            .take_while(|level| {
                bytes = bytes.saturating_add(level.bytes);
                bytes <= budget
            })
            .count();
        if retain < self.levels.len() {
            drop(self.levels.drain(..self.levels.len() - retain));
        }
    }

    /// Take `image`, the picture of `key`: the picture it replaces is
    /// kept as a level when it is of another zoom of the drawing as it
    /// stands. Its backing size can differ, but a return still needs an
    /// exact match in `back_to_level` (#3894).
    fn take_picture(
        &mut self,
        ctx: &Context,
        image: ColorImage,
        filter: TextureOptions,
        key: Key,
        page_rect: Option<tracedraw_core::geometry::Rect>,
        incoming: Option<TextureHandle>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.awaiting_page = false;
        }
        let was_fine = std::mem::take(&mut self.shown_fine);
        let keep = cfg!(not(target_arch = "wasm32"))
            && !self.follows_zoom
            && page_rect.is_some()
            && self
                .key
                .as_ref()
                .is_some_and(|old| {
                    (old.zoom != key.zoom || self.exact_front && old != &key)
                        && old.same_but_view(&key, true)
                });
        if keep || !self.levels.is_empty() {
            self.refresh_level_budget();
        }
        // Shared with the texture upload below rather than copied (#5915).
        let image = std::sync::Arc::new(image);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pan_texture = Default::default();
            self.pan_pixels = (self.pan_reuse && page_rect.is_some() && !self.follows_zoom)
                .then(|| Box::new((key.clone(), image.clone())));
        }
        let (_, budget) = self.level_budget.capacity.limits();
        if keep
            && budget != 0
            && self.texture.as_ref().is_some_and(|t| Level::texture_bytes(t) <= budget)
        {
            if let (Some(k), Some(old), Some(r)) =
                (self.key.take(), self.texture.take(), self.page_rect)
            {
                let mut level = Level::new(k, old, r, was_fine);
                level.exact_tiles = self.exact_front;
                self.levels.push(level);
            }
            self.texture = Some(incoming.unwrap_or_else(|| ctx.load_texture("page", image, filter)));
        } else if let Some(incoming) = incoming {
            self.texture = Some(incoming);
        } else if let Some(t) = self.writable_texture() {
            t.set(image, filter);
        } else {
            self.texture = Some(ctx.load_texture("page", image, filter));
        }
        self.exact_front = false;
        self.levels.retain(|level| {
            (level.key.zoom != key.zoom || level.exact_tiles && level.key != key)
                && level.key.same_but_view(&key, true)
        });
        self.trim_levels();
        self.key = Some(key);
        self.page_rect = page_rect;
    }

    /// Whether the picture shown is a whole render of `page` at
    /// `revision` with exactly `ids` moved by `t`: the live drag preview
    /// has caught up with the drag (#4475). A render still on its way, a
    /// picture of an earlier position or one that failed is not.
    pub fn shows_preview(&self, page: PageId, revision: u64, ids: &[ShapeId], t: Affine) -> bool {
        self.texture.is_some()
            && self.key.as_ref().is_some_and(|k| {
                k.page == page
                    && k.revision == revision
                    && k.preview.as_ref().is_some_and(|(set, c)| {
                        *c == t.as_coeffs() && set.len() == ids.len() && ids.iter().all(|i| set.contains(i))
                    })
            })
    }

    /// Let go of the pictures kept of other zooms, as when the view has
    /// shown no other (tests of the wait for a new picture).
    #[cfg(test)]
    pub fn forget_kept_zooms(&mut self) {
        self.levels.clear();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn resident_tiles(&self) -> &[(TextureId, Rect, Rect)] {
        &self.resident_tiles
    }

    /// Compose only when immutable resident tiles cover the whole target.
    /// Work out coverage in physical pixels before returning egui clips.
    #[cfg(not(target_arch = "wasm32"))]
    fn cover_with_resident_tiles(
        &self,
        requested: &Key,
        vt: ViewTransform,
        screen: Rect,
        ppp: f32,
    ) -> Option<Vec<(TextureId, Rect, Rect)>> {
        if requested.viewport_grid != Some(ppp.to_bits()) {
            return None;
        }
        let full = Rect::from_min_size(
            egui::Pos2::ZERO, egui::vec2(requested.size.0 as f32, requested.size.1 as f32),
        );
        let mut remaining = vec![full];
        let mut parts = Vec::new();
        let to_screen = |r: Rect| Rect::from_min_max(
            screen.min + r.min.to_vec2() / ppp, screen.min + r.max.to_vec2() / ppp,
        );
        let mut offer = |key: &Key, texture: &TextureHandle, page: tracedraw_core::geometry::Rect| {
            if remaining.is_empty()
                || key.zoom != requested.zoom
                || !key.same_but_view(requested, true)
                || texture.size() != [key.size.0 as usize, key.size.1 as usize]
            {
                return;
            }
            let x = vt.zoom * page.x0 + vt.origin_x;
            let y = vt.origin_y - vt.zoom * page.y1;
            if [x, y].into_iter().any(|v| !v.is_finite() || (v - v.round()).abs() >= 0.01) {
                return;
            }
            let at = Rect::from_min_size(
                egui::pos2(x.round() as f32, y.round() as f32),
                egui::vec2(key.size.0 as f32, key.size.1 as f32),
            );
            let mut next = Vec::new();
            for gap in remaining.drain(..) {
                let clip = gap.intersect(at);
                if clip.is_positive() {
                    parts.push((texture.id(), to_screen(at), to_screen(clip)));
                }
                next.extend(crate::canvas::outside(gap, &[at]));
            }
            remaining = next;
        };
        if self.exact_front {
            if let (Some(key), Some(texture), Some(page)) = (&self.key, &self.texture, self.page_rect) {
                offer(key, texture, page);
            }
        }
        for level in self.levels.iter().rev().filter(|level| level.exact_tiles) {
            offer(&level.key, &level.texture, level.page_rect);
        }
        remaining.is_empty().then_some(parts)
    }

    /// A kept picture of exactly the view asked for (the view came back
    /// to a zoom it showed): made the picture shown, the one it replaces
    /// kept in its place (#3894). True when there was one.
    fn back_to_level(&mut self, key: &Key) -> bool {
        let same = |k: &Key| {
            k.same_but_view(key, false)
                && (k.zoom / key.zoom - 1.0).abs() < 1e-6
                && (k.offset - key.offset).length() < 0.01
        };
        let Some(i) = self.levels.iter().position(|l| same(&l.key)) else {
            return false;
        };
        let level = self.levels.remove(i);
        if let (Some(t), Some(k), Some(r)) = (self.texture.take(), self.key.take(), self.page_rect)
        {
            if k.same_but_view(key, true) {
                let (_, budget) = self.level_budget.capacity.limits();
                if budget != 0 && Level::texture_bytes(&t) <= budget {
                    let mut previous = Level::new(k, t, r, self.shown_fine);
                    previous.exact_tiles = self.exact_front;
                    self.levels.push(previous);
                }
            }
        }
        self.exact_front = level.exact_tiles;
        self.texture = Some(level.texture);
        self.page_rect = Some(level.page_rect);
        self.key = Some(key.clone());
        self.shown_fine = level.fine;
        self.trim_levels();
        true
    }

    /// Whether `page` at `revision` has a fill a quick picture works out
    /// on a coarser grid (#4902), looked at once for each revision.
    #[cfg(not(target_arch = "wasm32"))]
    fn page_has_draft_fills(&mut self, doc: &Document, page: PageId, revision: u64) -> bool {
        match self.draft_fills {
            Some((r, p, has)) if r == revision && p == page => has,
            _ => {
                let has = tracedraw_render::page_has_draft_fills(doc, page);
                self.draft_fills = Some((revision, page, has));
                has
            }
        }
    }

    /// A render on its thread: its picture taken when ready (`true` when
    /// it is still running).
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_job(&mut self, ctx: &Context) -> bool {
        let Some(job) = &mut self.job else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let mut job = self.job.take().expect("job");
                // A render told to give up after it had drawn everything
                // (the drawing changed, or the view zoomed on, between its
                // last object and this frame) is of a state nobody waits
                // for: its picture is dropped and the last one stays,
                // with its key, until a render still wanted is ready
                // (#4335).
                let given_up = job.cancel.load(std::sync::atomic::Ordering::Relaxed);
                if let (Some(picture), false) = (result, given_up) {
                    self.last_seconds = picture.seconds;
                    let incoming = picture.from_bands.then(|| job.finish_bands(&picture.image)).flatten();
                    self.take_picture(ctx, picture.image, job.filter, job.key.clone(), job.page_rect, incoming);
                    self.exact_front = picture.from_bands && job.key.viewport_grid.is_some();
                    self.shown_fine = job.fine;
                }
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if !job.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    job.take_bands(ctx);
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                false
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Job {
    /// Make the uploaded bands into the finished texture, filling the
    /// rows whose band messages the UI had not yet consumed.
    fn finish_bands(&mut self, image: &ColorImage) -> Option<TextureHandle> {
        let mut texture = self.incoming.take()?;
        let [w, h] = image.size;
        let height = self.size.1;
        if [self.size.0 as usize, height as usize] != image.size
            || texture.size() != image.size
            || w.checked_mul(h) != Some(image.pixels.len())
            || self.arrived.is_empty()
        {
            return None;
        }
        self.arrived.sort_unstable();
        let mut end = 0;
        for (start, stop) in self.arrived.iter().copied().chain([(height, height)]) {
            let (start, stop) = (start as usize, stop as usize);
            if start < end || stop < start || stop > h {
                return None;
            }
            if start > end {
                let size = [w, start - end];
                let mut pixels = display_pixels(size)?;
                pixels.extend_from_slice(image.pixels.get(end * w..start * w)?);
                texture.set_partial(
                    [0, end],
                    ColorImage::new(size, pixels),
                    self.filter,
                );
            }
            end = stop;
        }
        Some(texture)
    }

    /// The bands that came since the last frame, onto the texture of the
    /// bands so far.
    fn take_bands(&mut self, ctx: &Context) {
        let Some(rx) = &self.bands else {
            return;
        };
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        // A texture over the graphics card's largest side cannot be
        // made: such a picture comes all at once at the end, as before.
        let side = ctx.input(|i| i.max_texture_side);
        if w > side || h > side {
            self.bands = None;
            return;
        }
        while let Ok((y0, rows)) = rx.try_recv() {
            let y0 = y0 as usize;
            if rows.size[0] != w || y0 + rows.size[1] > h {
                continue;
            }
            let filter = self.filter;
            if self.incoming.is_none() {
                let Some(pixels) = transparent_picture([w, h]) else {
                    // Only the preview failed. The final picture still
                    // goes through its own channel.
                    self.bands = None;
                    return;
                };
                self.incoming = Some(ctx.load_texture("page-bands", pixels, filter));
            }
            let Some(t) = self.incoming.as_mut() else {
                return;
            };
            let y1 = y0 + rows.size[1];
            t.set_partial([0, y0], rows, filter);
            self.arrived.push((y0 as u32, y1 as u32));
        }
    }
}

/// Where rows of a picture `h` pixels tall, shown at `at`, fall on
/// screen: one rectangle the picture's width per run of rows (runs that
/// touch made one).
#[cfg(not(target_arch = "wasm32"))]
fn band_rects(at: Rect, h: u32, rows: &[(u32, u32)]) -> Vec<Rect> {
    if h == 0 {
        return Vec::new();
    }
    let mut runs: Vec<(u32, u32)> = rows.iter().copied().filter(|r| r.1 > r.0).collect();
    runs.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (a, b) in runs {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let y = |row: u32| at.top() + at.height() * (row.min(h) as f32 / h as f32);
    merged
        .into_iter()
        .map(|(a, b)| Rect::from_min_max(egui::pos2(at.left(), y(a)), egui::pos2(at.right(), y(b))))
        .collect()
}

/// `rect` grown outward to whole device pixels at `ppp` device pixels per
/// point: the picture still covers the whole canvas, and its size and
/// place stay on the pixel grid from one zoom step to the next.
fn whole_device_pixels(rect: Rect, ppp: f32) -> Rect {
    let ppp = if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    };
    let snap = |v: f32, up: bool| {
        let p = v * ppp;
        (if up { p.ceil() } else { p.floor() }) / ppp
    };
    Rect::from_min_max(
        egui::pos2(snap(rect.min.x, false), snap(rect.min.y, false)),
        egui::pos2(snap(rect.max.x, true), snap(rect.max.y, true)),
    )
}

/// An edge a pan uncovered this large (device pixels) is drawn as a
/// picture is, in bands on all the cores; a smaller one on the window's
/// thread with the other parts of the edge (#5460).
#[cfg(not(target_arch = "wasm32"))]
const PAN_EDGE_IN_BANDS: u64 = 250_000;

/// The parts of a `w` x `h` picture a pan by `dx`, `dy` device pixels
/// (the drawing moving right and down) uncovers, as `(x, y, width,
/// height)`: the rows above or below the pixels kept, the whole width,
/// then the columns beside them in the rows between (#5458).
#[cfg(not(target_arch = "wasm32"))]
fn pan_edges(w: u32, h: u32, dx: i64, dy: i64) -> Vec<(u32, u32, u32, u32)> {
    let (ax, ay) = (dx.unsigned_abs() as u32, dy.unsigned_abs() as u32);
    let mut out = Vec::new();
    if ay > 0 {
        let y = if dy > 0 { 0 } else { h - ay };
        out.push((0, y, w, ay));
    }
    if ax > 0 && ay < h {
        let (y, rows) = (if dy > 0 { ay } else { 0 }, h - ay);
        let x = if dx > 0 { 0 } else { w - ax };
        out.push((x, y, ax, rows));
    }
    out
}

/// `image` moved by `dx`, `dy` pixels (right and down), the parts it
/// leaves transparent (#5458).
#[cfg(not(target_arch = "wasm32"))]
fn shifted_image(image: &ColorImage, dx: i64, dy: i64) -> ColorImage {
    let [w, h] = image.size;
    let mut out = ColorImage::new([w, h], vec![egui::Color32::TRANSPARENT; w * h]);
    let (w, h) = (w as i64, h as i64);
    let (x0, x1) = (dx.max(0), (w + dx).min(w));
    if x1 <= x0 {
        return out;
    }
    for y in dy.max(0)..(h + dy).min(h) {
        let sy = y - dy;
        let to = (y * w + x0) as usize;
        let from = (sy * w + x0 - dx) as usize;
        let n = (x1 - x0) as usize;
        out.pixels[to..to + n].copy_from_slice(&image.pixels[from..from + n]);
    }
    out
}

/// The pixels of a `w` by `h` picture rendered with `vt` that the page
/// rectangle `region` (page mm) covers, widened to whole pixels: their
/// place in the picture, their size, and the view that renders exactly
/// them. `None` when the region lies off the picture.
fn sub_view(
    vt: ViewTransform,
    w: u32,
    h: u32,
    region: tracedraw_core::geometry::Rect,
) -> Option<(u32, u32, u32, u32, ViewTransform)> {
    // The picture's y runs down, the page's up.
    let (x0, x1) = (
        (vt.zoom * region.x0 + vt.origin_x).floor().clamp(0.0, w as f64),
        (vt.zoom * region.x1 + vt.origin_x).ceil().clamp(0.0, w as f64),
    );
    let (y0, y1) = (
        (vt.origin_y - vt.zoom * region.y1)
            .floor()
            .clamp(0.0, h as f64),
        (vt.origin_y - vt.zoom * region.y0)
            .ceil()
            .clamp(0.0, h as f64),
    );
    let (x0, x1, y0, y1) = (x0 as u32, x1 as u32, y0 as u32, y1 as u32);
    (x1 > x0 && y1 > y0).then(|| {
        (
            x0,
            y0,
            x1 - x0,
            y1 - y0,
            ViewTransform {
                zoom: vt.zoom,
                origin_x: vt.origin_x - x0 as f64,
                origin_y: vt.origin_y - y0 as f64,
                stretch_y: vt.stretch_y,
            },
        )
    })
}

impl Key {
    /// True when `other` asks for the same page shown the same way, only
    /// the drawing's revision moved on: the steps a colour dragged in a
    /// picker makes and takes back leave the picture's every pixel but
    /// the selection's part as it is (#3559).
    fn same_but_revision(&self, other: &Key) -> bool {
        self.page == other.page
            && self.zoom == other.zoom
            && self.offset == other.offset
            && self.size == other.size
            && self.preview == other.preview
            && self.wireframe == other.wireframe
            && self.simulate_overprints == other.simulate_overprints
            && self.complex_effects == other.complex_effects
            && self.proof == other.proof
            && self.focus == other.focus
            && self.pixels == other.pixels
    }
}

impl Key {
    /// True when `other` shows the same drawing the same way, only from
    /// another place or at another zoom (the canvas the same size, unless
    /// `any_size`).
    fn same_but_view(&self, other: &Key, any_size: bool) -> bool {
        self.revision == other.revision
            && self.viewport_grid == other.viewport_grid
            && self.page == other.page
            && (any_size || self.size == other.size)
            && self.preview == other.preview
            && self.wireframe == other.wireframe
            && self.simulate_overprints == other.simulate_overprints
            && self.complex_effects == other.complex_effects
            && self.proof == other.proof
            && self.focus == other.focus
            && self.pixels.is_none()
            && other.pixels.is_none()
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn opening_a_large_page_queues_the_exact_visible_surface() {
        use tracedraw_core::geometry::{Rect as PageRect, Size};
        use tracedraw_core::{Shape, ShapeKind};

        static TURNS: Turns = Turns::new();
        let mut doc = Document::new("cold viewport", Size::new(100.0, 80.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let shapes = &mut doc.layer_mut(layer).expect("layer").shapes;
        shapes.extend((1..=4096).map(|id| {
            Shape::new(ShapeId(id), ShapeKind::Rect {
                rect: PageRect::new(0.0, 0.0, 1.0, 1.0),
                radius: 0.0,
                corners: None,
            })
        }));
        let doc = std::sync::Arc::new(doc);
        let ctx = Context::default();
        ctx.set_pixels_per_point(1.25);
        let view = View { zoom: 1.0, origin: egui::pos2(0.0, 240.0) };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 240.0));
        let mut raster = Raster {
            snapshot: Some(doc.clone()),
            margin: 80,
            turns: Some(&TURNS),
            ..Default::default()
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            raster.texture(ui.ctx(), &doc, page, &view, rect, None, 1, false, false,
                true, false, None, None);
            assert!(raster.waiting_for_cold_tiles());
            assert!(raster.backdrop(ui.ctx(), &doc, page, PageRect::new(0.0, 0.0, 100.0, 80.0),
                &view, rect, 1, false, false, true, false).is_none());
        });
        output.textures_delta.clear();
        assert_eq!(raster.backdrops, 0);
        let job = raster.job.as_ref().expect("visible tile worker");
        assert_eq!(job.size, (400, 300));
        assert!(job.bands.is_some());
        assert!(job.fine);
    }

    /// #6623: on a large page drawn in tiles, the picture after a change
    /// of the drawing is not shown a row at a time over the picture from
    /// before it (white and dark strips, a new colour in bands): it comes
    /// whole. A view moved over the same drawing still comes in rows.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_change_to_a_large_page_comes_whole_over_the_last_picture() {
        use tracedraw_core::geometry::{Rect as PageRect, Size};
        use tracedraw_core::{Shape, ShapeKind};

        static TURNS: Turns = Turns::new();
        let mut doc = Document::new("large change", Size::new(100.0, 80.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        doc.layer_mut(layer).expect("layer").shapes.extend((1..=4096).map(|id| {
            Shape::new(ShapeId(id), ShapeKind::Rect {
                rect: PageRect::new(0.0, 0.0, 1.0, 1.0),
                radius: 0.0,
                corners: None,
            })
        }));
        let first = std::sync::Arc::new(doc.clone());
        doc.layer_mut(layer).expect("layer").shapes[0].fill =
            tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
        let changed = std::sync::Arc::new(doc);
        let ctx = Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 240.0));
        let mut raster = Raster {
            snapshot: Some(first.clone()),
            turns: Some(&TURNS),
            ..Default::default()
        };
        let pass = |raster: &mut Raster, doc: &std::sync::Arc<Document>, revision: u64, x: f32| {
            raster.snapshot = Some(doc.clone());
            let view = View { zoom: 1.0, origin: egui::pos2(x, 240.0) };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                raster.texture(ui.ctx(), doc, page, &view, rect, None, revision, false, false,
                    true, false, None, None);
            });
            out.textures_delta.clear();
        };
        let wait = |raster: &mut Raster, doc: &std::sync::Arc<Document>, revision: u64, x: f32| {
            for _ in 0..1000 {
                if raster.job.is_none() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                pass(raster, doc, revision, x);
            }
            panic!("the render ends");
        };
        pass(&mut raster, &first, 1, 0.0);
        assert!(raster.job.as_ref().expect("first picture").bands.is_some());
        wait(&mut raster, &first, 1, 0.0);
        assert!(raster.texture.is_some());
        pass(&mut raster, &changed, 2, 0.0);
        let job = raster.job.as_ref().expect("the change on its thread");
        assert!(job.bands.is_none(), "a change comes whole");
        wait(&mut raster, &changed, 2, 0.0);
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(2));
        pass(&mut raster, &changed, 2, -64.0);
        if let Some(job) = raster.job.as_ref() {
            assert!(job.bands.is_some(), "a moved view comes in rows");
        }
        wait(&mut raster, &changed, 2, -64.0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn return_to_a_covered_view_only_draws_already_resident_pixels() {
        use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
        use tracedraw_core::geometry::Size;
        use tracedraw_core::{Shape, ShapeKind};

        let ctx = Context::default();
        let ppp = 1.25_f32;
        ctx.set_pixels_per_point(ppp);
        let mut doc = Document::new("resident view", Size::new(100.0, 80.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        doc.layer_mut(layer).expect("layer").shapes.extend((1..=4096).map(|id| {
            Shape::new(ShapeId(id), ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 1.0, 1.0),
                radius: 0.0, corners: None,
            })
        }));
        let doc = Arc::new(doc);
        let view = View { zoom: 1.0, origin: egui::pos2(0.0, 40.0) };
        let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(64.0, 40.0));
        let key = Key {
            viewport_grid: Some(ppp.to_bits()), revision: 1, page, zoom: view.zoom,
            offset: view.origin.to_vec2(), size: (40, 50), preview: None, wireframe: false,
            simulate_overprints: false, complex_effects: true, proof: false, focus: None, pixels: None,
        };
        let make = |x: f32, color| {
            let area = Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(32.0, 40.0));
            let texture = ctx.load_texture("retained half", ColorImage::filled([40, 50], color),
                TextureOptions::NEAREST);
            let mut level = Level::new(key.clone(), texture, view.visible_page_rect(area), true);
            level.exact_tiles = true;
            level
        };
        let (_sender, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut raster = Raster {
            snapshot: Some(doc.clone()),
            levels: vec![make(0.0, egui::Color32::GREEN), make(32.0, egui::Color32::BLUE)],
            job: Some(Job {
                key: Key { zoom: 2.0, ..key }, page_rect: Some(view.visible_page_rect(window)),
                rx, cancel: cancel.clone(), bands: None, incoming: None, arrived: Vec::new(),
                size: (80, 50), filter: TextureOptions::NEAREST, fine: true,
            }),
            ..Default::default()
        };
        let mut setup = ctx.run_ui(egui::RawInput::default(), |_| {});
        setup.textures_delta.clear();
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(raster.texture(ui.ctx(), &doc, page, &view, window, None, 1,
                false, false, true, false, None, None).is_some());
        });
        let updates = frame.textures_delta.set.len();
        frame.textures_delta.clear();
        assert_eq!(updates, 0);
        assert_eq!(raster.render_count(), 0);
        assert!(cancel.load(Ordering::Relaxed));
        let clips = raster.resident_tiles().iter().map(|(_, _, clip)| *clip).collect::<Vec<_>>();
        assert_eq!(clips.len(), 2);
        assert!(crate::canvas::outside(window, &clips).is_empty());
        let requested = raster.requested_picture.clone().expect("request");
        let exact = ViewTransform { zoom: 1.25, origin_x: 0.0, origin_y: 50.0, stretch_y: 1.0 };
        for incompatible in [
            Key { revision: 2, ..requested.clone() },
            Key { proof: true, ..requested.clone() },
            Key { viewport_grid: Some(1.5_f32.to_bits()), ..requested.clone() },
        ] {
            assert!(raster.cover_with_resident_tiles(&incompatible, exact, window, ppp).is_none());
        }
        let shifted_grid = ViewTransform { origin_x: 0.25, ..exact };
        assert!(raster.cover_with_resident_tiles(&requested, shifted_grid, window, ppp).is_none());
    }


    /// #6523: a large drawing shown at rest from its resident tiles gets
    /// its backdrop once the view has rested, as a picture does: the
    /// tiles set the rest back every frame, so no backdrop was ever drawn
    /// and a zoom out or a long pan showed bare paper where the tiles did
    /// not reach.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_view_resting_on_resident_tiles_gets_its_backdrop() {
        use std::sync::Arc;
        use tracedraw_core::geometry::Size;
        use tracedraw_core::{Shape, ShapeKind};

        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let ppp = 1.25_f32;
        ctx.set_pixels_per_point(ppp);
        let mut doc = Document::new("resting tiles", Size::new(100.0, 80.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        doc.layer_mut(layer).expect("layer").shapes.extend((1..=4096).map(|id| {
            Shape::new(ShapeId(id), ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 1.0, 1.0),
                radius: 0.0, corners: None,
            })
        }));
        let doc = Arc::new(doc);
        let view = View { zoom: 1.0, origin: egui::pos2(0.0, 40.0) };
        let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(64.0, 40.0));
        let key = Key {
            viewport_grid: Some(ppp.to_bits()), revision: 1, page, zoom: view.zoom,
            offset: view.origin.to_vec2(), size: (40, 50), preview: None, wireframe: false,
            simulate_overprints: false, complex_effects: true, proof: false, focus: None, pixels: None,
        };
        let make = |x: f32, color| {
            let area = Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(32.0, 40.0));
            let texture = ctx.load_texture("retained half", ColorImage::filled([40, 50], color),
                TextureOptions::NEAREST);
            let mut level = Level::new(key.clone(), texture, view.visible_page_rect(area), true);
            level.exact_tiles = true;
            level
        };
        let mut raster = Raster {
            snapshot: Some(doc.clone()),
            levels: vec![make(0.0, egui::Color32::GREEN), make(32.0, egui::Color32::BLUE)],
            // The picture the tiles were kept from.
            texture: Some(ctx.load_texture("picture", ColorImage::filled([80, 50],
                egui::Color32::WHITE), TextureOptions::NEAREST)),
            turns: Some(&TURNS),
            ..Default::default()
        };
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 80.0);
        for (k, time) in [0.0, 0.2, 1.0, 1.2].into_iter().enumerate() {
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut frame = ctx.run_ui(input, |ui| {
                assert!(raster.texture(ui.ctx(), &doc, page, &view, window, None, 1,
                    false, false, true, false, None, None).is_some());
                assert!(!raster.resident_tiles().is_empty(), "frame {k}: shown from its tiles");
                let _ = raster.backdrop(ui.ctx(), &doc, page, area, &view, window, 1,
                    false, false, true, false);
            });
            frame.textures_delta.clear();
        }
        assert_eq!(raster.render_count(), 0, "the tiles are shown, nothing is rendered");
        assert!(
            raster.backdrop_drawing() || raster.has_backdrop(1),
            "the backdrop is drawn once the view has rested on its tiles"
        );
    }

    #[test]
    fn the_zoom_budget_waits_to_expand_and_gives_space_back_at_once() {
        let mut budget = LevelBudget::default();
        let plenty = Some(3 << 30);
        assert_eq!(budget.capacity.limits(), (6, 96 << 20));
        assert!(!budget.sample(plenty, true));
        assert!(!budget.sample(plenty, true));
        assert!(budget.sample(plenty, true));
        assert_eq!(budget.capacity.limits(), (12, 192 << 20));
        assert!(!budget.sample(Some(1536 << 20), true));

        assert!(budget.sample(Some(400 << 20), true));
        assert_eq!(budget.capacity.limits(), (3, 48 << 20));
        assert!(budget.sample(Some(100 << 20), true));
        assert_eq!(budget.capacity.limits(), (1, CRITICAL_LEVEL_BYTES));
        assert!(!budget.sample(plenty, true));
        assert!(!budget.sample(None, true));
        assert!(!budget.sample(plenty, true));
        assert!(!budget.sample(plenty, true));
        assert!(budget.sample(plenty, true));
    }

    #[test]
    fn an_unknown_or_software_renderer_never_expands_the_zoom_budget() {
        let mut budget = LevelBudget::default();
        for _ in 0..4 {
            assert!(!budget.sample(None, true));
            assert!(!budget.sample(Some(3 << 30), false));
        }
        assert_eq!(budget.capacity, LevelCapacity::Standard);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn shrinking_the_zoom_cache_keeps_the_newest_levels_and_the_active_picture() {
        let ctx = Context::default();
        let doc = Document::new("zoom", tracedraw_core::geometry::Size::new(10.0, 10.0));
        let key = Key {
            page: doc.pages[0].id,
            revision: 1,
            zoom: 1.0,
            offset: egui::Vec2::ZERO,
            size: (16, 16),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            proof: false,
            focus: None,
            viewport_grid: None,
            pixels: None,
        };
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 16.0, 16.0);
        let mut raster = Raster::default();
        for zoom in 1..=7 {
            raster.take_picture(
                &ctx,
                ColorImage::filled([16, 16], egui::Color32::WHITE),
                TextureOptions::LINEAR,
                Key { zoom: zoom as f32, ..key.clone() },
                Some(area),
                None,
            );
        }
        assert_eq!(raster.levels.len(), 6);
        let current = raster.texture.as_ref().map(TextureHandle::id);
        assert!(current.is_some());

        assert!(raster.level_budget.sample(Some(400 << 20), true));
        raster.trim_levels();
        let zooms: Vec<_> = raster.levels.iter().map(|level| level.key.zoom).collect();
        assert_eq!(zooms, [4.0, 5.0, 6.0]);

        // Short of memory: the zoom shown last stays (#6015).
        assert!(raster.level_budget.sample(Some(100 << 20), true));
        raster.trim_levels();
        let zooms: Vec<_> = raster.levels.iter().map(|level| level.key.zoom).collect();
        assert_eq!(zooms, [6.0]);
        assert_eq!(raster.texture.as_ref().map(TextureHandle::id), current);
    }

    /// #6215: leaving focus with nothing changed brings the ordinary
    /// view's picture back with its key, so it shows with nothing drawn
    /// again; a level inside focus keeps it; a page change or another
    /// invalidation lets it go.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn leaving_focus_unchanged_brings_the_ordinary_picture_back() {
        let ctx = Context::default();
        let doc = Document::new("focus", tracedraw_core::geometry::Size::new(10.0, 10.0));
        let key = Key {
            viewport_grid: None,
            page: doc.pages[0].id,
            revision: 1,
            zoom: 1.0,
            offset: egui::Vec2::ZERO,
            size: (16, 16),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            proof: false,
            focus: None,
            pixels: None,
        };
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 16.0, 16.0);
        let mut raster = Raster::default();
        raster.take_picture(
            &ctx,
            ColorImage::filled([16, 16], egui::Color32::WHITE),
            TextureOptions::LINEAR,
            key.clone(),
            Some(area),
            None,
        );
        let ordinary = raster.texture.as_ref().map(TextureHandle::id);
        assert!(ordinary.is_some());

        raster.enter_focus();
        assert!(raster.key.is_none(), "the focus is drawn anew");
        let focused = Key {
            focus: Some((Vec::new(), 0)),
            ..key.clone()
        };
        raster.take_picture(
            &ctx,
            ColorImage::filled([16, 16], egui::Color32::GRAY),
            TextureOptions::LINEAR,
            focused,
            Some(area),
            None,
        );
        // The focused picture is a texture of its own: the kept one is
        // not drawn over.
        assert_ne!(raster.texture.as_ref().map(TextureHandle::id), ordinary);
        raster.refocus();
        raster.leave_focus();
        assert_eq!(raster.key.as_ref(), Some(&key));
        assert_eq!(raster.texture.as_ref().map(TextureHandle::id), ordinary);
        assert!(raster.job.is_none());

        // Another invalidation while in focus: nothing comes back.
        raster.enter_focus();
        raster.invalidate();
        raster.leave_focus();
        assert!(raster.key.is_none());
        // Nor after another page was shown.
        raster.key = Some(key.clone());
        raster.enter_focus();
        raster.drop_focus_stash();
        raster.leave_focus();
        assert!(raster.key.is_none());
    }

    /// #6015: short of memory, the zoom just left is still kept, so going
    /// back to it shows its picture again with nothing drawn or uploaded.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn short_of_memory_the_zoom_just_left_comes_back_at_once() {
        let ctx = Context::default();
        let doc = Document::new("zoom", tracedraw_core::geometry::Size::new(10.0, 10.0));
        let key = |zoom: f32, side: usize| Key {
            viewport_grid: None,
            page: doc.pages[0].id,
            revision: 1,
            zoom,
            offset: egui::Vec2::ZERO,
            size: (side as u32, side as u32),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            proof: false,
            focus: None,
            pixels: None,
        };
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 16.0, 16.0);
        let back_and_forth = |side: usize| {
            let mut raster = Raster::default();
            raster.level_budget.sample(Some(100 << 20), true);
            assert_eq!(raster.level_budget.capacity, LevelCapacity::Critical);
            let picture = || ColorImage::filled([side, side], egui::Color32::WHITE);
            raster.take_picture(&ctx, picture(), TextureOptions::LINEAR, key(1.0, side), Some(area), None);
            let a = raster.texture.as_ref().map(TextureHandle::id);
            raster.take_picture(&ctx, picture(), TextureOptions::LINEAR, key(2.0, side), Some(area), None);
            let back = raster.back_to_level(&key(1.0, side));
            (back, back && raster.texture.as_ref().map(TextureHandle::id) == a, raster.levels.len())
        };
        assert_eq!(back_and_forth(64), (true, true, 1), "kept, and the zoom left kept in turn");
        assert_eq!(back_and_forth(2048), (true, true, 1), "a 16 MB picture too");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_zoom_level_survives_a_different_backing_size() {
        let ctx = Context::default();
        let doc = Document::new("zoom", tracedraw_core::geometry::Size::new(32.0, 24.0));
        let wide = Key {
            page: doc.pages[0].id,
            revision: 1,
            zoom: 2.0,
            offset: egui::Vec2::ZERO,
            size: (32, 24),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            proof: false,
            focus: None,
            viewport_grid: None,
            pixels: None,
        };
        let compact = Key {
            zoom: 1.0,
            offset: egui::vec2(4.0, 0.0),
            size: (16, 12),
            ..wide.clone()
        };
        let resized = Key { size: (24, 16), ..compact.clone() };
        let wide_area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 16.0, 12.0);
        let compact_area = tracedraw_core::geometry::Rect::new(-4.0, 0.0, 12.0, 12.0);
        let resized_area = tracedraw_core::geometry::Rect::new(-4.0, 0.0, 20.0, 16.0);
        let draw = |raster: &mut Raster, key: &Key, area| {
            raster.take_picture(
                &ctx,
                ColorImage::filled([key.size.0 as usize, key.size.1 as usize], egui::Color32::WHITE),
                TextureOptions::LINEAR,
                key.clone(),
                Some(area),
                None,
            );
            raster.texture.as_ref().map(TextureHandle::id)
        };
        let mut raster = Raster::default();
        let wide_texture = draw(&mut raster, &wide, wide_area);
        assert!(wide_texture.is_some());
        let _ = draw(&mut raster, &compact, compact_area);
        let resized_texture = draw(&mut raster, &resized, resized_area);
        assert_ne!(wide_texture, resized_texture);

        assert!(!raster.back_to_level(&Key { size: resized.size, ..wide.clone() }));
        assert!(!raster.back_to_level(&Key { revision: 2, ..wide.clone() }));
        assert!(raster.back_to_level(&wide));
        assert_eq!(raster.texture.as_ref().map(TextureHandle::id), wide_texture);
        assert_eq!(raster.page_rect, Some(wide_area));
        assert!(raster.back_to_level(&resized));
        assert_eq!(raster.texture.as_ref().map(TextureHandle::id), resized_texture);
        assert_eq!(raster.page_rect, Some(resized_area));
    }

    /// The bands so far cover the rows they hold on screen, runs that
    /// touch as one, so the last picture is left out just there (#3639).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_bands_so_far_cover_their_rows_on_screen() {
        let at = Rect::from_min_max(egui::pos2(10.0, 100.0), egui::pos2(210.0, 300.0));
        // A 100-row picture shown 200 points tall: rows 0-25 and 25-50
        // touch; 75-100 stands apart; an empty band covers nothing.
        let r = band_rects(at, 100, &[(75, 100), (0, 25), (25, 50), (60, 60)]);
        assert_eq!(r.len(), 2);
        assert_eq!(
            r[0],
            Rect::from_min_max(egui::pos2(10.0, 100.0), egui::pos2(210.0, 200.0))
        );
        assert_eq!(
            r[1],
            Rect::from_min_max(egui::pos2(10.0, 250.0), egui::pos2(210.0, 300.0))
        );
        assert!(band_rects(at, 0, &[(0, 10)]).is_empty());
        // What is left of the last picture is what no band covers yet.
        let left = crate::canvas::outside(at, &r);
        assert_eq!(
            left,
            vec![Rect::from_min_max(
                egui::pos2(10.0, 200.0),
                egui::pos2(210.0, 250.0)
            )]
        );
    }

    /// A page with a large conical gradient: the quick picture shows at
    /// once, and once the view has rested a moment it is drawn once more
    /// at full quality, on its thread; nothing more after that. A page
    /// of plain fills is drawn once (#4902).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_rested_view_gets_a_full_quality_picture_of_procedural_fills() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 700.0));
        let view = View::default();
        for conical in [true, false] {
            let mut doc = Document::new("t", Size::new(300.0, 250.0));
            let page = doc.pages[0].id;
            let layer = doc.pages[0].layers[0].id;
            let mut s = tracedraw_core::Shape::new(
                ShapeId(1),
                tracedraw_core::document::ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 300.0, 250.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = if conical {
                let mut f = tracedraw_core::Fountain::default();
                f.kind = tracedraw_core::FountainKind::Conical;
                tracedraw_core::Fill::Fountain(f)
            } else {
                tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(20, 90, 200))
            };
            doc.layer_mut(layer).expect("layer").shapes.push(s);
            let mut r = Raster {
                turns: Some(&TURNS),
                ..Default::default()
            };
            let mut draw = |r: &mut Raster, time: f64| {
                let input = egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                };
                let mut full = ctx.run_ui(input, |ui| {
                    r.texture(
                        ui.ctx(), &doc, page, &view, rect, None, 1, false, false, false, false, None, None,
                    );
                });
                full.textures_delta.clear();
            };
            draw(&mut r, 0.0);
            assert_eq!(r.renders, 1);
            assert!(!r.shown_fine, "the first picture is the quick one");
            draw(&mut r, 0.1);
            draw(&mut r, 0.2);
            assert_eq!(r.renders, 1, "no second picture before the view rests");
            let mut time = 0.6;
            for _ in 0..2000 {
                draw(&mut r, time);
                if r.job.is_none() && (r.shown_fine || !conical) && time > 1.0 {
                    break;
                }
                time += 0.01;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            if conical {
                assert!(r.shown_fine, "the full-quality picture came");
                assert_eq!(r.renders, 2);
            } else {
                assert!(!r.shown_fine);
                assert_eq!(r.renders, 1, "plain fills are drawn once");
            }
            draw(&mut r, time + 2.0);
            assert_eq!(r.renders, if conical { 2 } else { 1 }, "nothing more once it came");
        }
    }

    /// One page job at a time, and the current page first: another page
    /// that asks first every frame waits while the turn is kept for the
    /// current page.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn one_render_job_runs_at_a_time_and_the_current_page_goes_first() {
        static TURNS: Turns = Turns::new();
        let job = TURNS.take(false).expect("free");
        assert!(TURNS.take(false).is_none());
        // The current page asks while the job runs, and so waits.
        assert!(TURNS.take(true).is_none());
        std::thread::spawn(move || drop(job)).join().unwrap();
        // Freed: another page asking first does not get it.
        assert!(TURNS.take(false).is_none());
        let current = TURNS.take(true).expect("kept for the current page");
        drop(current);
        // Nobody waits: whoever asks.
        assert!(TURNS.take(false).is_some());
    }

    /// Tests running at the same time do not share the program's turns:
    /// a job of another test holding its turn leaves this test's pages
    /// free to start theirs, while the pages of one test (one window)
    /// still take turns.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn failed_worker_start_keeps_the_picture_and_gives_the_turn_back() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 200.0));
        let mut view = View::default();
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Raster::default()
        };
        let (first, _) = pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        view.zoom_at(rect.center(), 1.15);
        FAIL_NEXT_WORKER.with(|fail| fail.set(true));
        let (shown, _) = pass(&ctx, &mut raster, &doc, &view, rect, 0.5);
        assert!(!FAIL_NEXT_WORKER.with(std::cell::Cell::get));
        assert_eq!(shown, first);
        assert_eq!(raster.render_count(), renders);
        assert!(raster.job.is_none());
        assert!(TURNS.take(true).is_some(), "failed worker kept the render turn");

        pass(&ctx, &mut raster, &doc, &view, rect, 0.6);
        assert_eq!(raster.render_count(), renders, "retry is delayed");
        pass(&ctx, &mut raster, &doc, &view, rect, 0.8);
        assert!(raster.job.is_some(), "the next request can start after backoff");
    }

    #[test]
    fn display_buffers_refuse_unrepresentable_sizes_and_incomplete_data() {
        assert!(display_pixels([usize::MAX, 2]).is_none());
        assert!(display_pixels([usize::MAX, 1]).is_none());
        let mut assembled = Converted::new(4, 4);
        let mut incomplete = ColorImage::filled([4, 4], egui::Color32::WHITE);
        assert!(incomplete.pixels.pop().is_some());
        assembled.put(0, &incomplete);
        assembled.put(0, &ColorImage::filled([4, 4], egui::Color32::BLACK));
        assert!(assembled.finished().is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_test_has_render_turns_of_its_own() {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let turn = program_turns().take(true).expect("free");
            held_tx.send(()).expect("sent");
            let _ = done_rx.recv();
            drop(turn);
        });
        held_rx.recv().expect("held");
        let mine = program_turns()
            .take(true)
            .expect("not held by the other test");
        assert!(
            program_turns().take(false).is_none(),
            "one job at a time in this test"
        );
        drop(mine);
        done_tx.send(()).expect("sent");
        other.join().expect("joined");
    }

    /// Two slow pages drawn every frame, the other page asked first and
    /// the drawing changing each frame: the current page's render starts
    /// within one release of the turn.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_current_page_gets_the_next_turn() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View::default();
        let mut current = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let mut other = Raster {
            turns: Some(&TURNS),
            follows_zoom: true,
            ..Default::default()
        };
        let draw = |r: &mut Raster, revision: u64| {
            let page = doc.pages[0].id;
            let input = egui::RawInput {
                time: Some(revision as f64),
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                r.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
        };
        draw(&mut other, 0);
        draw(&mut current, 0);
        other.always_slow = true;
        current.always_slow = true;
        // The other page takes the turn first.
        draw(&mut other, 1);
        assert!(other.job.is_some());
        // From the first time the current page waits, no other page may
        // take a turn before it.
        let mut given = None;
        for revision in 2..2000 {
            draw(&mut other, revision);
            draw(&mut current, revision);
            if current.job.is_some() {
                break;
            }
            let st = TURNS.state();
            if st.current_waits && given.is_none() {
                given = Some(st.to_others);
            }
            if let Some(n) = given {
                assert_eq!(st.to_others, n, "another page went first");
            }
            drop(st);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(given.is_some(), "the current page had to wait");
        assert!(current.job.is_some(), "the current page got a turn");
    }
    use tracedraw_core::geometry::Size;

    /// A page beside the current one that is refused its turn only because
    /// the turn is kept for the current page, with no job running to wake
    /// the window when it ends: a repaint is asked for when the turn is
    /// free again, or the page keeps its old, blurry picture until the next
    /// pointer move or key press (#1384).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_page_refused_a_kept_turn_asks_for_a_repaint() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View::default();
        let mut other = Raster {
            turns: Some(&TURNS),
            follows_zoom: true,
            ..Default::default()
        };
        // One frame at egui time `time`; how long egui may wait before the
        // next one.
        let draw = |r: &mut Raster, revision: u64, time: f64| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                r.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
            full.viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(std::time::Duration::MAX, |v| v.repaint_delay)
        };
        draw(&mut other, 0, 0.0);
        assert!(other.has_picture());
        // The frame after a texture is loaded repaints once on its own;
        // measure from the next one.
        draw(&mut other, 0, 0.5);
        // A job holds the turn and the current page asks for it meanwhile;
        // when the job ends the turn is kept for the current page.
        let job = TURNS.take(false).expect("free");
        assert!(TURNS.take(true).is_none());
        drop(job);
        // The drawing changed: the page wants a new render and is refused.
        let delay = draw(&mut other, 1, 1.0);
        assert!(other.job.is_none(), "the turn is kept for the current page");
        assert_eq!(other.render_count(), 1);
        assert!(
            delay <= KEEP_FOR_CURRENT,
            "no repaint asked for: waits {delay:?}"
        );
    }

    /// The region a colour drag renders: exactly the pixels of the whole
    /// page's picture the region covers, whole pixels at its edge
    /// (#3559).
    #[test]
    fn a_live_region_render_matches_the_full_pages_pixels() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::{Color, Fill, Shape};
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let mut a = Shape::new(
            ShapeId(1),
            ShapeKind::Path {
                path: tracedraw_core::geometry::rect_path(
                    tracedraw_core::geometry::Rect::new(5.0, 3.0, 40.0, 30.0),
                    0.0,
                ),
                closed: true,
            },
        );
        a.fill = Fill::Solid(Color::rgb8(200, 30, 30));
        a.stroke = None;
        let mut b = Shape::new(
            ShapeId(2),
            ShapeKind::Path {
                path: tracedraw_core::geometry::rect_path(
                    tracedraw_core::geometry::Rect::new(30.0, 20.0, 60.0, 45.0),
                    0.0,
                ),
                closed: true,
            },
        );
        b.fill = Fill::Solid(Color::rgb8(30, 30, 200));
        b.stroke = None;
        doc.layer_mut(layer).unwrap().shapes.extend([a, b]);
        let vt = ViewTransform {
            zoom: 3.7,
            origin_x: 11.0,
            origin_y: 190.0,
            stretch_y: 1.0,
        };
        let opts = |width, height, view| RenderOptions {
            width,
            height,
            view,
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            anti_alias: true,
            draft: true,
            focus: None,
            paper: false,
            smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
        };
        let full = render_page(&doc, page, &opts(320, 200, vt)).expect("rendered");
        // A region part of it covered by a shape, part of it bare page.
        let region = tracedraw_core::geometry::Rect::new(5.2, 3.1, 45.7, 33.9);
        let (x0, y0, w, h, sub) = sub_view(vt, 320, 200, region).expect("on the page");
        let part = render_page(&doc, page, &opts(w, h, sub)).expect("rendered");
        assert_eq!(part.width(), w);
        assert_eq!(part.height(), h);
        for y in 0..h {
            for x in 0..w {
                let want = full.pixels()[(y0 + y) as usize * 320 + (x0 + x) as usize];
                let got = part.pixels()[(y * w + x) as usize];
                assert_eq!(got, want, "pixel ({x}, {y})");
            }
        }
        // Off the picture: nothing to render.
        let off = tracedraw_core::geometry::Rect::new(1000.0, 1000.0, 1010.0, 1010.0);
        assert!(sub_view(vt, 320, 200, off).is_none());
    }

    /// #5458: with Reuse pixels when panning on, a pan that rests at the
    /// same zoom keeps the pixels still in view and draws only the edge
    /// it uncovered, in one render on the window's thread; the picture
    /// is the one a whole render of the new view gives, pixel for pixel.
    /// Off, no pixels are kept.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_pan_at_one_zoom_draws_only_the_uncovered_edge() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::{Color, Fill, Shape};
        static TURNS: Turns = Turns::new();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        for (i, (r, c)) in [
            (tracedraw_core::geometry::Rect::new(5.0, 3.0, 40.0, 30.0), Color::rgb8(200, 30, 30)),
            (tracedraw_core::geometry::Rect::new(30.0, 20.0, 60.0, 45.0), Color::rgb8(30, 30, 200)),
            (tracedraw_core::geometry::Rect::new(62.0, 4.0, 95.0, 41.0), Color::rgb8(30, 160, 60)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut sh = Shape::new(
                ShapeId(i as u64 + 1),
                ShapeKind::Path {
                    path: tracedraw_core::geometry::rect_path(r, 0.0),
                    closed: true,
                },
            );
            sh.fill = Fill::Solid(c);
            sh.stroke = None;
            doc.layer_mut(layer).unwrap().shapes.push(sh);
        }
        let ctx = Context::default();
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            pan_reuse: true,
            ..Default::default()
        };
        let mut view = View::default();
        view.zoom = 3.0;
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        assert!(raster.pan_pixels.is_some(), "the whole picture kept");
        let slot = raster.pan_pixels.as_deref().map(std::ptr::from_ref);
        let renders = raster.render_count();
        // A pan of whole pixels, left and down, then rested.
        view.origin += egui::vec2(-23.0, 9.0);
        pass(&ctx, &mut raster, &doc, &view, rect, 1.0);
        assert_eq!(raster.render_count(), renders, "moved meanwhile");
        let (_, screen) = pass(&ctx, &mut raster, &doc, &view, rect, 1.0 + SETTLE_SECONDS + 0.01);
        assert_eq!(screen, rect);
        assert_eq!(raster.render_count(), renders + 1, "one render, of the edge");
        assert_eq!(raster.pan_reused, 1, "made from the kept pixels");
        assert!(raster.job.is_none(), "on the window's thread");
        let id = raster.texture.as_ref().expect("page").id();
        assert!(raster.pan_texture.matches(id));
        assert_eq!(slot, raster.pan_pixels.as_deref().map(std::ptr::from_ref));
        assert_ne!(raster.picture_uv(id).min, egui::Pos2::ZERO);
        let (key, kept) = raster.pan_pixels.as_deref().cloned().expect("kept");
        assert_eq!(raster.key.as_ref(), Some(&key));
        // The same as a whole render of the new view.
        let vt = ViewTransform {
            zoom: view.zoom as f64,
            origin_x: (view.origin.x - rect.min.x) as f64,
            origin_y: (view.origin.y - rect.min.y) as f64,
            stretch_y: 1.0,
        };
        let opts = RenderOptions {
            width: 320,
            height: 200,
            view: vt,
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            anti_alias: true,
            draft: true,
            focus: None,
            paper: true,
            smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
        };
        let whole = to_image(&render_page(&doc, page, &opts).expect("rendered"), None);
        assert_eq!(kept.size, whole.size);
        let differ = kept.pixels.iter().zip(&whole.pixels).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "pixels that differ from a whole render");
        // Off: nothing kept, the usual render.
        raster.pan_reuse = false;
        view.origin += egui::vec2(5.0, 0.0);
        pass(&ctx, &mut raster, &doc, &view, rect, 3.0);
        pass(&ctx, &mut raster, &doc, &view, rect, 3.0 + SETTLE_SECONDS + 0.01);
        assert!(!raster.pan_texture.matches(id));
        assert!(raster.pan_pixels.is_none());
        assert_eq!(raster.pan_reused, 1);
    }

    /// #5459: with Draw ahead when panning on, once a pan's edge is shown
    /// a strip on the side the view moves towards is drawn on a thread;
    /// the next step the same way takes its edge from it (no render on
    /// the window's thread for it) and the picture is still the one a
    /// whole render gives, pixel for pixel. A step back lets it go.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_pan_draws_ahead_and_the_next_step_takes_its_edge_from_it() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::{Color, Fill, Shape};
        static TURNS: Turns = Turns::new();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        for (i, (r, c)) in [
            (tracedraw_core::geometry::Rect::new(5.0, 3.0, 40.0, 30.0), Color::rgb8(200, 30, 30)),
            (tracedraw_core::geometry::Rect::new(30.0, 20.0, 60.0, 45.0), Color::rgb8(30, 30, 200)),
            (tracedraw_core::geometry::Rect::new(62.0, 4.0, 95.0, 41.0), Color::rgb8(30, 160, 60)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut sh = Shape::new(
                ShapeId(i as u64 + 1),
                ShapeKind::Path {
                    path: tracedraw_core::geometry::rect_path(r, 0.0),
                    closed: true,
                },
            );
            sh.fill = Fill::Solid(c);
            sh.stroke = None;
            doc.layer_mut(layer).unwrap().shapes.push(sh);
        }
        let ctx = Context::default();
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            pan_reuse: true,
            pan_prefetch: true,
            ..Default::default()
        };
        let mut view = View::default();
        view.zoom = 3.0;
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        // The drawing's copy a render on a thread leaves (revision 1, as
        // `pass` draws it); without one nothing is drawn ahead.
        assert!(raster.kept.is_none());
        view.origin += egui::vec2(-3.0, 0.0);
        pass(&ctx, &mut raster, &doc, &view, rect, 0.5);
        pass(&ctx, &mut raster, &doc, &view, rect, 0.5 + SETTLE_SECONDS + 0.01);
        assert!(raster.pan_ahead.is_none(), "no copy, nothing ahead");
        raster.kept = Some((1, std::sync::Arc::new(doc.clone())));
        let reused = raster.pan_reused;
        let whole = |view: &View| {
            let vt = ViewTransform {
                zoom: view.zoom as f64,
                origin_x: (view.origin.x - rect.min.x) as f64,
                origin_y: (view.origin.y - rect.min.y) as f64,
                stretch_y: 1.0,
            };
            let opts = RenderOptions {
                width: 320,
                height: 200,
                view: vt,
                preview: None,
                wireframe: false,
                simulate_overprints: false,
                complex_effects: false,
                anti_alias: true,
                draft: true,
                focus: None,
                paper: true,
                smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
            };
            to_image(&render_page(&doc, page, &opts).expect("rendered"), None)
        };
        let same_as_whole = |raster: &Raster, view: &View| {
            let (_, kept) = raster.pan_pixels.as_deref().cloned().expect("kept");
            let w = whole(view);
            kept.pixels.iter().zip(&w.pixels).filter(|(a, b)| a != b).count()
        };
        // A first step left: its edge drawn here, then the strip ahead
        // on a thread (the view moves right).
        let mut time = 1.0;
        view.origin += egui::vec2(-23.0, 0.0);
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        time += SETTLE_SECONDS + 0.01;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        assert_eq!(raster.pan_reused, reused + 1);
        assert_eq!(raster.pan_ahead_used, 0);
        {
            let a = raster.pan_ahead.as_mut().expect("drawing ahead");
            assert_eq!(a.parts, vec![(320, 0, 69, 200)]);
            let start = std::time::Instant::now();
            while a.images.is_none() && start.elapsed().as_secs() < 30 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                a.poll();
            }
            assert!(a.images.is_some(), "the strip finished");
        }
        // The next step the same way: its edge comes from the strip.
        let renders = raster.render_count();
        view.origin += egui::vec2(-20.0, 0.0);
        time += 1.0;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        time += SETTLE_SECONDS + 0.01;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        assert_eq!(raster.pan_reused, reused + 2);
        assert_eq!(raster.pan_ahead_used, 1, "the edge taken from the strip");
        assert_eq!(raster.render_count(), renders + 1);
        assert_eq!(same_as_whole(&raster, &view), 0, "pixels that differ from a whole render");
        // A step back: the strip drawn the other way is let go, the edge
        // drawn as usual, still exact.
        view.origin += egui::vec2(15.0, 0.0);
        time += 1.0;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        time += SETTLE_SECONDS + 0.01;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        assert_eq!(raster.pan_reused, reused + 3);
        assert_eq!(raster.pan_ahead_used, 1);
        assert_eq!(same_as_whole(&raster, &view), 0);
        assert_eq!(raster.pan_ahead.as_ref().map(|a| a.dir), Some((15, 0)), "now ahead the new way");
        // Off: nothing is drawn ahead.
        raster.pan_prefetch = false;
        view.origin += egui::vec2(10.0, 0.0);
        time += 1.0;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        time += SETTLE_SECONDS + 0.01;
        pass(&ctx, &mut raster, &doc, &view, rect, time);
        assert!(raster.pan_ahead.is_none());
    }

    /// The strips drawn ahead of a pan (#5459).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_strips_ahead_lie_on_the_sides_the_view_moves_towards() {
        assert_eq!(pan_ahead_parts(320, 200, -23, 0), vec![(320, 0, 69, 200)]);
        assert_eq!(pan_ahead_parts(320, 200, 5, 0), vec![(-32, 0, 32, 200)]);
        assert_eq!(pan_ahead_parts(320, 200, 0, 40), vec![(0, -50, 320, 50)]);
        assert_eq!(
            pan_ahead_parts(320, 200, 300, -9),
            vec![(-80, 0, 80, 200), (0, 200, 320, 32)]
        );
    }

    /// The parts a pan uncovers, and the picture moved (#5458).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_pan_uncovers_rows_then_columns() {
        assert_eq!(pan_edges(10, 8, 3, 2), vec![(0, 0, 10, 2), (0, 2, 3, 6)]);
        assert_eq!(pan_edges(10, 8, -3, -2), vec![(0, 6, 10, 2), (7, 0, 3, 6)]);
        assert_eq!(pan_edges(10, 8, 0, -2), vec![(0, 6, 10, 2)]);
        assert_eq!(pan_edges(10, 8, 4, 0), vec![(0, 0, 4, 8)]);
        let px = |i: usize| egui::Color32::from_gray(i as u8);
        let img = ColorImage::new([3, 2], (0..6).map(px).collect());
        let moved = shifted_image(&img, 1, 1);
        let t = egui::Color32::TRANSPARENT;
        assert_eq!(moved.pixels, vec![t, t, t, t, px(0), px(1)]);
        let moved = shifted_image(&img, -2, 0);
        assert_eq!(moved.pixels, vec![px(2), t, t, px(5), t, t]);
    }

    /// A colour dragged in a picker: every move renders only the
    /// selection's part of the page, into the picture shown, on the
    /// window's thread, without waiting for the view to rest or a render
    /// on a thread of its own (#3559).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_colour_dragged_in_a_picker_renders_only_the_selections_part() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::{Color, Fill, Shape};
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let mut a = Shape::new(
            ShapeId(1),
            ShapeKind::Path {
                path: tracedraw_core::geometry::rect_path(
                    tracedraw_core::geometry::Rect::new(10.0, 10.0, 40.0, 30.0),
                    0.0,
                ),
                closed: true,
            },
        );
        a.fill = Fill::Solid(Color::rgb8(200, 30, 30));
        a.stroke = None;
        doc.layer_mut(layer).unwrap().shapes.push(a);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(10.0, 190.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let pass = |raster: &mut Raster, doc: &Document, revision: u64| {
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(
                    ui.ctx(),
                    doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
            out.expect("texture")
        };
        let (first, _) = pass(&mut raster, &doc, 1);
        assert_eq!(raster.render_count(), 1);
        // The drag's moves: each colours the shape again and renders only
        // the shape's part of the page.
        raster.live_region = Some(tracedraw_core::geometry::Rect::new(5.0, 5.0, 45.0, 35.0));
        for (revision, c) in [(2, (30, 200, 30)), (3, (30, 30, 200))] {
            doc.layer_mut(layer).unwrap().shapes[0].fill =
                Fill::Solid(Color::rgb8(c.0, c.1, c.2));
            let (tex, at) = pass(&mut raster, &doc, revision);
            assert_eq!(tex, first, "the picture shown, rendered into");
            assert_eq!(at, rect);
            assert!(raster.job.is_none(), "no render on a thread of its own");
            assert!(raster.settle.is_none(), "no waiting for the view to rest");
            assert_eq!(
                raster.key.as_ref().map(|k| k.revision),
                Some(revision),
                "the picture is of the drawing as it stands"
            );
        }
        assert_eq!(raster.render_count(), 3, "one render a move");
        // A move whose objects lie off the canvas renders nothing.
        raster.live_region =
            Some(tracedraw_core::geometry::Rect::new(1000.0, 1000.0, 1010.0, 1010.0));
        pass(&mut raster, &doc, 4);
        assert_eq!(raster.render_count(), 3);
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(4));
        // The drag over: the raster alone takes the picture as it is;
        // the canvas then calls end_live_colour_drag, and the next frame
        // renders the whole page once, so nothing the fast path could
        // have missed (a corner of a mitered join, a faint shadow tail)
        // stays stale (#3559).
        raster.live_region = None;
        let (tex, _) = pass(&mut raster, &doc, 4);
        assert_eq!(tex, first);
        assert_eq!(raster.render_count(), 4 - 1);
        raster.end_live_colour_drag();
        let (_, _) = pass(&mut raster, &doc, 4);
        assert_eq!(raster.render_count(), 4, "one whole-page render at the end");
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(4));
    }

    /// #6865: greys of a picture, which go to black ink alone with Map
    /// gray to CMYK black, are proofed along the greys themselves: taken
    /// between the grid's colours they mixed the grey's black-only proof
    /// with its colour neighbours', and a smooth grey ramp showed bands.
    #[test]
    fn proofed_greys_follow_the_greys() {
        use tracedraw_core::color::engine;
        let was = engine::map_gray_to_black();
        engine::set_map_gray_to_black(true);
        let lut = ProofLut::new();
        let mut worst = 0.0f32;
        for i in 0..=255u8 {
            let v = i as f32 / 255.0;
            let (got, want) = (lut.apply([v, v, v]), tracedraw_core::color::proof_rgb([v, v, v]));
            for (a, b) in got.iter().zip(want) {
                worst = worst.max((a - b).abs());
            }
        }
        engine::set_map_gray_to_black(was);
        assert!(worst < 0.004, "a grey proofed {worst} away from its own proof");
    }

    #[test]
    fn proofed_pixels_follow_the_grid_of_proofed_colours() {
        let lut = ProofLut::new();
        // On the grid, the proofed colour itself.
        let blue = lut.apply([0.0, 0.0, 1.0]);
        let want = tracedraw_core::color::proof_rgb([0.0, 0.0, 1.0]);
        for (a, b) in blue.iter().zip(want) {
            assert!((a - b).abs() < 1e-5);
        }
        // Between, close to the colour proofed directly.
        let c = [0.31, 0.62, 0.18];
        let (got, want) = (lut.apply(c), tracedraw_core::color::proof_rgb(c));
        for (a, b) in got.iter().zip(want) {
            assert!((a - b).abs() < 0.03, "{got:?} {want:?}");
        }
        // Transparent stays transparent; half-covered pixels keep their
        // coverage.
        assert_eq!(lut.pixel(0, 0, 0, 0), egui::Color32::TRANSPARENT);
        let half = lut.pixel(0, 0, 128, 128);
        assert_eq!(half.a(), 128);
        assert!(half.b() <= 128);
    }

    /// One frame at egui time `time`: the page texture for `view` on the
    /// canvas `rect`.
    fn pass(
        ctx: &Context,
        raster: &mut Raster,
        doc: &Document,
        view: &View,
        rect: Rect,
        time: f64,
    ) -> (TextureId, Rect) {
        let page = doc.pages[0].id;
        let mut out = None;
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| {
            out = raster.texture(
                ui.ctx(),
                doc,
                page,
                view,
                rect,
                None,
                1,
                false,
                false,
                false,
                false,
                None,
                None,
            );
        });
        full.textures_delta.clear();
        out.expect("texture")
    }

    /// The picture's edges sit on whole device pixels, also when the canvas
    /// does not: the page does not move by a pixel while zooming.
    #[test]
    fn the_picture_sits_on_whole_device_pixels() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_max(egui::pos2(10.4, 20.6), egui::pos2(330.3, 220.7));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let (_, screen) = pass(&ctx, &mut raster, &doc, &View::default(), rect, 0.0);
        let ppp = ctx.pixels_per_point();
        for v in [screen.min.x, screen.min.y, screen.max.x, screen.max.y] {
            assert!((v * ppp - (v * ppp).round()).abs() < 1e-3, "{screen:?}");
        }
    }

    /// A pan shows the last render moved into place at once, and renders
    /// the page anew once the view has rested; a zoom renders at once (on
    /// its thread), the old picture scaled into place meanwhile.
    #[test]
    fn a_moving_view_shows_the_last_render_until_it_rests() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let view = View::default();
        let (first, screen) = pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        assert_eq!(screen, rect);
        let key = raster.key.clone();
        // Panned 10 points right: the same texture, 10 points to the right,
        // nothing rendered.
        let mut moved = view;
        moved.pan(egui::vec2(10.0, 0.0));
        let (tex, screen) = pass(&ctx, &mut raster, &doc, &moved, rect, 0.01);
        assert_eq!(tex, first);
        assert_eq!(raster.key, key, "no new render yet");
        assert!((screen.min.x - 10.0).abs() < 1e-3, "{screen:?}");
        assert!(raster.settle.is_some());
        // The view rests: rendered anew for where it is now.
        let (_, screen) = pass(
            &ctx,
            &mut raster,
            &doc,
            &moved,
            rect,
            0.01 + SETTLE_SECONDS + 0.01,
        );
        assert_ne!(raster.key, key);
        assert_eq!(screen, rect);
        assert!(raster.settle.is_none());
        // Moving on at once re-arms the wait from the latest move.
        let mut again = moved;
        again.pan(egui::vec2(0.0, 5.0));
        let before = raster.key.clone();
        pass(&ctx, &mut raster, &doc, &again, rect, 1.0);
        pass(
            &ctx,
            &mut raster,
            &doc,
            &again,
            rect,
            1.0 + SETTLE_SECONDS / 2.0,
        );
        assert_eq!(raster.key, before);
        pass(
            &ctx,
            &mut raster,
            &doc,
            &again,
            rect,
            1.0 + SETTLE_SECONDS + 0.01,
        );
        assert_ne!(raster.key, before);
        // Zoomed: no wait for the view to rest. The render starts in the
        // same frame, on its thread, the old texture scaled about the page
        // meanwhile.
        let shown = raster.texture.as_ref().map(|t| t.id());
        let renders = raster.render_count();
        let mut zoomed = again;
        zoomed.zoom *= 2.0;
        let (tex, screen) = pass(&ctx, &mut raster, &doc, &zoomed, rect, 2.0);
        assert_eq!(Some(tex), shown);
        assert!((screen.width() - 640.0).abs() < 1e-3, "{screen:?}");
        assert_eq!(raster.render_count(), renders + 1, "rendered at once");
        assert!(raster.settle.is_none(), "no wait for the view to rest");
        assert!(raster.job.is_some(), "on its thread");
        let mut done = false;
        for i in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let (_, screen) = pass(
                &ctx,
                &mut raster,
                &doc,
                &zoomed,
                rect,
                2.0 + 0.001 * i as f64,
            );
            if raster.picture_zoom() == Some(zoomed.zoom) {
                assert_eq!(screen, rect);
                done = true;
                break;
            }
        }
        assert!(done, "the zoomed picture came well before the view rested");
        assert_eq!(raster.render_count(), renders + 1);
    }

    /// Light zoom: a zoom shows the last picture scaled, renders nothing
    /// while the zoom goes on, and renders once when the view rests.
    #[test]
    fn light_zoom_renders_once_when_the_zoom_stops() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            light_zoom: true,
            ..Default::default()
        };
        let mut view = View::default();
        let (first, _) = pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        // Ten steps of a zoom, a frame apart: the old picture, scaled.
        let mut t = 1.0;
        for _ in 0..10 {
            view.zoom *= 1.05;
            t += 1.0 / 60.0;
            let (tex, screen) = pass(&ctx, &mut raster, &doc, &view, rect, t);
            assert_eq!(tex, first);
            assert!(screen.width() > rect.width());
        }
        assert_eq!(raster.render_count(), renders, "nothing drawn meanwhile");
        assert!(raster.job.is_none());
        // Still within the wait after the last step.
        pass(
            &ctx,
            &mut raster,
            &doc,
            &view,
            rect,
            t + LIGHT_SETTLE_SECONDS / 2.0,
        );
        assert_eq!(raster.render_count(), renders);
        // Rested: one render for the zoom it stopped at.
        let (_, screen) = pass(
            &ctx,
            &mut raster,
            &doc,
            &view,
            rect,
            t + LIGHT_SETTLE_SECONDS + 0.01,
        );
        assert_eq!(raster.render_count(), renders + 1);
        assert_eq!(raster.picture_zoom(), Some(view.zoom));
        assert_eq!(screen, rect);
    }

    /// PgUp/PgDn between quick pages of different sizes: the new page's
    /// picture comes in the same frame, with no frame of the last page
    /// moved into place nor of bare paper (#5113).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_quick_page_turned_to_is_drawn_in_the_same_frame() {
        let ctx = Context::default();
        let mut app = crate::app::App::headless();
        app.add_page();
        app.settings.page_size_all = false;
        let size = app.page_size();
        crate::ui::propbar::turn_pages(&mut app, size);
        app.canvas_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 200.0));
        static TURNS: Turns = Turns::new();
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let draw = |app: &crate::app::App, raster: &mut Raster| {
            let mut picture = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                picture = raster.texture(
                    ui.ctx(),
                    app.doc(),
                    app.page,
                    &app.view,
                    app.canvas_rect,
                    None,
                    app.engine.revision(),
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
            picture.map(|(texture, _)| texture)
        };
        app.goto_page(0);
        assert!(draw(&app, &mut raster).is_some());
        for page_index in [1, 0, 1] {
            raster.last_seconds = 0.0;
            app.goto_page(page_index);
            assert!(draw(&app, &mut raster).is_some(), "page {page_index} at once");
            assert_eq!(raster.key.as_ref().map(|key| key.page), Some(app.page));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_page_switch_leaves_the_canvas_free_while_the_new_page_renders() {
        let ctx = Context::default();
        let mut app = crate::app::App::headless();
        app.add_page();
        app.settings.page_size_all = false;
        let size = app.page_size();
        crate::ui::propbar::turn_pages(&mut app, size);
        assert_ne!(app.doc().pages[0].size, app.doc().pages[1].size);
        app.canvas_rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 200.0));

        static TURNS: Turns = Turns::new();
        let mut raster = Raster {
            turns: Some(&TURNS),
            always_slow: true,
            ..Default::default()
        };
        let draw = |app: &crate::app::App, raster: &mut Raster| {
            let mut picture = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                picture = raster.texture(
                    ui.ctx(),
                    app.doc(),
                    app.page,
                    &app.view,
                    app.canvas_rect,
                    None,
                    app.engine.revision(),
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
            picture.map(|(texture, _)| texture)
        };
        app.goto_page(0);
        let mut previous = draw(&app, &mut raster).expect("initial page picture");
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        raster.hold_renders(hold.clone());

        for page_index in [1, 0] {
            let held = hold.lock().expect("render lock");
            app.goto_page(page_index);
            for _ in 0..2 {
                assert_eq!(draw(&app, &mut raster), None, "paper only while waiting");
            }
            let job = raster.job.as_ref().expect("background render");
            assert_eq!(job.key.page, app.page);
            assert!(job.fine);
            assert!(job.bands.is_none());
            drop(held);

            let deadline = web_time::Instant::now() + std::time::Duration::from_secs(5);
            let current = loop {
                if let Some(texture) = draw(&app, &mut raster) {
                    break texture;
                }
                assert!(web_time::Instant::now() < deadline, "render did not finish");
                std::thread::sleep(std::time::Duration::from_millis(1));
            };
            assert_ne!(previous, current);
            assert_eq!(raster.key.as_ref().map(|key| key.page), Some(app.page));
            previous = current;
        }
    }

    /// A slow page is drawn on a thread of its own: the frame that asks
    /// for it returns at once with the last picture moved into place, and
    /// the new picture is taken once it is ready (#345).
    #[test]
    fn a_slow_page_is_drawn_on_its_own_thread() {
        // Turns of its own: the program's are shared with the other tests
        // running at the same time, whose jobs could keep it waiting.
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let view = View::default();
        let (first, _) = pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let key = raster.key.clone();
        // Taken for slow: the next render runs on a thread. Panned, so the
        // render waits for the view to rest first (a zoom would not).
        raster.last_seconds = 1.0;
        let mut zoomed = view;
        zoomed.pan(egui::vec2(40.0, 0.0));
        let t = SETTLE_SECONDS + 0.01;
        pass(&ctx, &mut raster, &doc, &zoomed, rect, 0.0);
        let (mut tex, mut screen) = pass(&ctx, &mut raster, &doc, &zoomed, rect, t);
        for _ in 0..500 {
            if raster.job.is_some() {
                break;
            }
            assert_eq!(tex, first, "the old picture shows while waiting");
            std::thread::sleep(std::time::Duration::from_millis(10));
            (tex, screen) = pass(&ctx, &mut raster, &doc, &zoomed, rect, t);
        }
        assert_eq!(tex, first);
        assert!(raster.job.is_some(), "drawn on its thread");
        assert_eq!(raster.key, key, "the old picture shows meanwhile");
        assert!((screen.min.x - 40.0).abs() < 1e-3, "{screen:?}");
        // Ready a moment later: taken, for the view asked for.
        let mut done = false;
        for i in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let (_, screen) = pass(&ctx, &mut raster, &doc, &zoomed, rect, t + 0.01 * i as f64);
            if raster.job.is_none() && raster.key != key {
                assert_eq!(screen, rect);
                done = true;
                break;
            }
        }
        assert!(done, "the picture from the thread was taken");
        assert!(raster.last_seconds < 1.0, "its time measured");
    }

    /// #3562: a change to the drawing is not laid over the last picture
    /// a band at a time: the bands showed the drawing before and after
    /// the change at once, cut along their edges (a shadow being dragged
    /// flickered in pieces). A view that moved still comes in bands.
    #[test]
    fn a_change_comes_whole_and_a_moved_view_in_bands() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        let mut pass = |raster: &mut Raster, revision: u64, zoom: f32, time: f64| {
            let view = View {
                zoom,
                origin: egui::pos2(0.0, 400.0),
            };
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
        };
        let wait = |raster: &mut Raster, pass: &mut dyn FnMut(&mut Raster)| {
            for _ in 0..500 {
                if raster.job.is_none() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                pass(raster);
            }
            panic!("the render ends");
        };
        pass(&mut raster, 1, 40.0, 0.0);
        pass(&mut raster, 2, 40.0, 0.1);
        let job = raster.job.as_ref().expect("on its thread");
        assert!(job.bands.is_none(), "a change comes whole");
        wait(&mut raster, &mut |r| pass(r, 2, 40.0, 0.2));
        // The same drawing at another zoom, once the view rests.
        let mut t = 1.0;
        while raster.job.is_none() && t < 100.0 {
            pass(&mut raster, 2, 60.0, t);
            t += 1.0;
        }
        let job = raster.job.as_ref().expect("the new zoom on its thread");
        assert!(job.bands.is_some(), "a moved view comes in bands");
        wait(&mut raster, &mut |r| pass(r, 2, 60.0, 200.0));
    }

    /// #3440: every picture after the first is drawn on its thread, as
    /// the program does: a change shows the last picture meanwhile, and
    /// once the changes stop the picture is of the latest one, never of
    /// one before it. The Pixels view goes the same way.
    #[test]
    fn every_change_draws_on_a_thread_and_ends_on_the_latest() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View {
            zoom: 40.0,
            origin: egui::pos2(0.0, 400.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        let pass_at = |raster: &mut Raster, revision: u64, dpi: Option<f64>| {
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    dpi,
                );
            });
            full.textures_delta.clear();
            out.expect("texture")
        };
        pass_at(&mut raster, 1, None);
        assert!(raster.job.is_none(), "the first picture is drawn at once");
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(1));
        // Hold the first worker through the burst. Otherwise a frame can
        // receive its picture before the worker has returned its turn.
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        raster.hold_renders(hold.clone());
        let held = hold.lock().expect("render lock");
        // Changes one after another: each frame answers with the last
        // picture while the next is drawn on its thread.
        for revision in 2..=6 {
            let (_, at) = pass_at(&mut raster, revision, None);
            assert_eq!(at, rect);
            assert!(raster.job.is_some(), "revision {revision}: on its thread");
            assert_eq!(raster.shown_revision(), Some(1));
            assert_ne!(raster.key.as_ref().map(|k| k.revision), Some(revision));
        }
        drop(held);
        let mut settled = false;
        for _ in 0..500 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            pass_at(&mut raster, 6, None);
            if raster.job.is_none()
                && raster.key.as_ref().map(|k| k.revision) == Some(6)
                && !TURNS.state().busy
            {
                settled = true;
                break;
            }
        }
        assert!(settled, "the picture of the latest change comes");
        // The Pixels view: drawn on its thread too, as blocks once there.
        let win = pixel_window(&view, rect, 96.0, 1.0).expect("window");
        pass_at(&mut raster, 6, Some(96.0));
        assert!(raster.job.is_some(), "the Pixels view on its thread");
        let mut there = None;
        for _ in 0..500 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let (_, at) = pass_at(&mut raster, 6, Some(96.0));
            if raster.job.is_none() && raster.key.as_ref().is_some_and(|k| k.pixels.is_some()) {
                there = Some(at);
                break;
            }
        }
        let at = there.expect("the Pixels view's picture comes");
        assert!((at.min - win.screen.min).length() < 1e-3, "{at:?} {:?}", win.screen);
        assert!((at.max - win.screen.max).length() < 1e-3, "{at:?} {:?}", win.screen);
        assert_eq!(
            raster.texture.as_ref().map(|t| t.size()),
            Some([win.w as usize, win.h as usize])
        );
    }

    /// The whole page is drawn small once the picture has rested, on a
    /// thread and without counting as a render of the picture; it shows
    /// where the page is on screen at any zoom, only for the drawing as
    /// it is now, and is not drawn while the view keeps moving (#2048).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_whole_page_is_drawn_small_once_the_picture_rests() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 50.0);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        // Where the pointer moves to in the next frame, if it does.
        let pointer = std::cell::Cell::new(None::<egui::Pos2>);
        // One frame: the picture, then the backdrop.
        let frame = |raster: &mut Raster, view: &View, revision: u64, time: f64| {
            let mut out = (None, None);
            let input = egui::RawInput {
                time: Some(time),
                events: pointer
                    .take()
                    .map(egui::Event::PointerMoved)
                    .into_iter()
                    .collect(),
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                let main = raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
                let back = raster.backdrop(
                    ui.ctx(),
                    &doc,
                    page,
                    area,
                    view,
                    rect,
                    revision,
                    false,
                    false,
                    false,
                    false,
                );
                out = (main, back);
            });
            full.textures_delta.clear();
            out
        };
        // Frames at rest until the backdrop of `revision` is there.
        let wait = |raster: &mut Raster, view: &View, revision: u64, from: f64| {
            for i in 0..400 {
                let (_, back) = frame(raster, view, revision, from + 0.001 * i as f64);
                if let Some(b) = back {
                    return b;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the backdrop never came");
        };
        // Zoomed in on the middle of the page.
        let mut view = View::default();
        view.zoom = 16.0;
        // Moving every frame, for longer than the rest: no backdrop.
        let mut t = 0.0;
        for _ in 0..20 {
            view.pan(egui::vec2(1.0, 0.0));
            let (main, back) = frame(&mut raster, &view, 1, t);
            assert!(main.is_some());
            assert!(back.is_none());
            t += BACKDROP_REST / 10.0;
        }
        assert_eq!(raster.backdrops, 0, "none while the view moves");
        // At rest: not before the rest is over, then once.
        frame(&mut raster, &view, 1, 10.0);
        frame(&mut raster, &view, 1, 10.0 + SETTLE_SECONDS + 0.01);
        let rested = 10.0 + SETTLE_SECONDS + 0.02;
        frame(&mut raster, &view, 1, rested);
        frame(&mut raster, &view, 1, rested + BACKDROP_REST / 2.0);
        assert_eq!(raster.backdrops, 0, "not before the picture has rested");
        // Rested, but the pointer is moving over the page: not in such a
        // frame (the drawing is copied for the thread when it starts).
        for i in 0..10 {
            pointer.set(Some(egui::pos2(20.0 + 9.0 * i as f32, 30.0)));
            let t = rested + BACKDROP_REST + 0.01 + 0.016 * i as f64;
            frame(&mut raster, &view, 1, t);
        }
        assert_eq!(raster.backdrops, 0, "not while the pointer moves");
        let rested = rested + 1.0;
        let renders = raster.render_count();
        let (_, back) = frame(&mut raster, &view, 1, rested + BACKDROP_REST + 0.01);
        assert!(back.is_none(), "on its thread");
        assert_eq!(raster.backdrops, 1);
        let (tex, at) = wait(&mut raster, &view, 1, rested + BACKDROP_REST + 0.02);
        assert_eq!(raster.backdrops, 1);
        assert_eq!(raster.render_count(), renders, "no render of the picture");
        // The page, where it is on screen.
        let page_at = view.rect_to_screen(area);
        assert!((at.min - page_at.min).length() < 1e-2, "{at:?} {page_at:?}");
        assert!((at.max - page_at.max).length() < 1e-2, "{at:?} {page_at:?}");
        // Zoomed far out: the picture, scaled into place, covers a small
        // part of the page; the backdrop covers the page.
        let mut out = view;
        out.zoom_at(rect.center(), 1.0 / 16.0);
        let (main, back) = frame(&mut raster, &out, 1, 20.0);
        let (_, main_at) = main.expect("the last picture");
        let (back_tex, back_at) = back.expect("the backdrop");
        assert_eq!(back_tex, tex);
        let page_at = out.rect_to_screen(area);
        assert!(main_at.width() < page_at.width() / 4.0, "{main_at:?}");
        assert!((back_at.min - page_at.min).length() < 1e-2, "{back_at:?}");
        assert!((back_at.max - page_at.max).length() < 1e-2, "{back_at:?}");
        // The drawing changed: the old backdrop is not shown, and the new
        // one waits for the picture to rest again.
        let (_, back) = frame(&mut raster, &out, 2, 30.0);
        assert!(back.is_none(), "never the backdrop of an earlier state");
        assert_eq!(raster.backdrops, 1);
        for i in 0..400 {
            frame(&mut raster, &out, 2, 30.0 + 0.001 * i as f64);
            if !raster.drawing() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        frame(&mut raster, &out, 2, 31.0);
        frame(&mut raster, &out, 2, 31.0 + BACKDROP_REST + 0.01);
        wait(&mut raster, &out, 2, 31.0 + BACKDROP_REST + 0.02);
        assert_eq!(raster.backdrops, 2);
        assert!(raster.has_backdrop(2));
        // Dropped with the picture.
        raster.invalidate();
        assert!(!raster.has_backdrop(2));
    }

    /// The picture to show for a zoom (#3894): among the kept ones that
    /// cover what the window shows, the nearest in zoom.
    #[test]
    fn the_nearest_covering_level_is_shown() {
        use tracedraw_core::geometry::Rect as R;
        let visible = R::new(10.0, 10.0, 50.0, 40.0);
        let pictures = [
            (1.0, R::new(0.0, 0.0, 100.0, 100.0)),
            (2.0, R::new(5.0, 5.0, 60.0, 45.0)),
            (3.9, R::new(20.0, 20.0, 30.0, 30.0)),
        ];
        // 3.9 is nearest to 4 but shows too little; 2 covers it all.
        assert_eq!(nearest_level(&pictures, 4.0, visible), Some(1));
        assert_eq!(nearest_level(&pictures, 1.2, visible), Some(0));
        assert_eq!(nearest_level(&pictures[2..], 4.0, visible), None);
    }

    /// Zoomed out and back (#3894): the picture of the first zoom is kept
    /// while the second is drawn, and coming back shows it at once, with
    /// no render; a change of the drawing drops what was kept.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn coming_back_to_a_zoom_shows_its_kept_picture_at_once() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let mut view = View::default();
        let mut t = 0.0;
        let mut until = |raster: &mut Raster, view: &View, zoom: f32| {
            for _ in 0..400 {
                t += 0.05;
                pass(&ctx, raster, &doc, view, rect, t);
                if raster.picture_zoom() == Some(zoom) && raster.job.is_none() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("no picture at zoom {zoom}");
        };
        let first = view.zoom;
        until(&mut raster, &view, first);
        let at = egui::pos2(160.0, 100.0);
        view.zoom_at(at, 0.5);
        let out = view.zoom;
        until(&mut raster, &view, out);
        assert_eq!(raster.levels.len(), 1, "the first zoom's picture is kept");
        let renders = raster.render_count();
        view.zoom_at(at, 2.0);
        let (tex, _) = pass(&ctx, &mut raster, &doc, &view, rect, 100.0);
        assert_eq!(raster.render_count(), renders, "no render to come back");
        assert_eq!(raster.picture_zoom(), Some(first));
        assert_eq!(Some(tex), raster.texture.as_ref().map(|t| t.id()));
        assert_eq!(raster.levels.len(), 1, "the zoomed-out picture kept in turn");
        raster.invalidate();
        assert!(raster.levels.is_empty());
    }

    /// #5913: an option of the quick pictures alone (sharpened reduced
    /// pictures, tiny text as strips, quick curves) keeps the pictures
    /// drawn at full quality, the shown one and the kept zoom's: coming
    /// back to that zoom shows it at once, still full quality, and the
    /// shown one is not drawn again; a quick picture is drawn anew.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_quick_picture_option_keeps_the_full_quality_pictures() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let layer = doc.pages[0].layers[0].id;
        let mut s = tracedraw_core::Shape::new(
            ShapeId(1),
            tracedraw_core::document::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 50.0),
                radius: 0.0,
                corners: None,
            },
        );
        let mut f = tracedraw_core::Fountain::default();
        f.kind = tracedraw_core::FountainKind::Conical;
        s.fill = tracedraw_core::Fill::Fountain(f);
        doc.layer_mut(layer).expect("layer").shapes.push(s);
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let mut view = View::default();
        let mut t = 0.0;
        let mut fine = |raster: &mut Raster, view: &View, zoom: f32, t: &mut f64| {
            for _ in 0..2000 {
                *t += 0.05;
                pass(&ctx, raster, &doc, view, rect, *t);
                if raster.picture_zoom() == Some(zoom) && raster.job.is_none() && raster.shown_fine {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("no full-quality picture at zoom {zoom}");
        };
        let first = view.zoom;
        fine(&mut raster, &view, first, &mut t);
        let at = egui::pos2(160.0, 100.0);
        view.zoom_at(at, 0.5);
        let out = view.zoom;
        fine(&mut raster, &view, out, &mut t);
        assert_eq!(raster.levels.len(), 1, "the first zoom's picture is kept");
        assert!(raster.levels[0].fine);
        let renders = raster.render_count();
        raster.draft_options_changed();
        for _ in 0..20 {
            t += 0.05;
            pass(&ctx, &mut raster, &doc, &view, rect, t);
        }
        assert_eq!(raster.render_count(), renders, "the full-quality picture shown stays");
        assert_eq!(raster.levels.len(), 1, "and the kept one");
        view.zoom_at(at, 2.0);
        t += 0.05;
        pass(&ctx, &mut raster, &doc, &view, rect, t);
        assert_eq!(raster.render_count(), renders, "no render to come back");
        assert_eq!(raster.picture_zoom(), Some(first));
        assert!(raster.shown_fine, "the picture come back is the full-quality one");
        // A quick picture (a plain page has no full-quality pass) is
        // drawn anew for the option.
        let plain = Document::new("t", Size::new(100.0, 50.0));
        let mut quick = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        for _ in 0..400 {
            t += 0.05;
            pass(&ctx, &mut quick, &plain, &view, rect, t);
            if quick.has_picture() && quick.job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let renders = quick.render_count();
        quick.draft_options_changed();
        t += 0.05;
        pass(&ctx, &mut quick, &plain, &view, rect, t);
        assert_eq!(quick.render_count(), renders + 1, "the quick picture is drawn anew");
    }

    /// #5467: a zoom step while a render runs, and the canvas resized
    /// before the wheel settles: the render, for a zoom the view has
    /// left, still gives up once the view has settled; the size it was
    /// started for does not keep it alive.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_left_zoom_gives_up_also_when_the_canvas_was_resized() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        let mut raster = Raster {
            turns: Some(&TURNS),
            hold: Some(hold.clone()),
            ..Default::default()
        };
        let mut view = View::default();
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        let held = hold.lock().expect("lock");
        let at = egui::pos2(160.0, 100.0);
        view.zoom_at(at, 1.15);
        let first_step = view.zoom;
        pass(&ctx, &mut raster, &doc, &view, rect, 0.01);
        assert_eq!(raster.render_count(), renders + 1);
        // Another step, and the canvas grows (a panel closed).
        view.zoom_at(at, 1.15);
        let wider = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 200.0));
        pass(&ctx, &mut raster, &doc, &view, wider, 0.03);
        let mut told = false;
        for i in 0..400 {
            pass(&ctx, &mut raster, &doc, &view, wider, 0.4 + 0.001 * i as f64);
            told = raster.job.as_ref().is_some_and(|j| {
                j.key.zoom == first_step && j.cancel.load(std::sync::atomic::Ordering::Relaxed)
            });
            if told {
                break;
            }
        }
        drop(held);
        assert!(told, "the render for the left zoom was never told to give up");
    }

    /// A burst of zoom steps while a render runs: no render is started
    /// for a step, and the running one is not given up while the wheel
    /// goes on: it keeps its turn, the last picture shows scaled, and the
    /// steps wait for the view to settle. Once it has, the render, for a
    /// zoom the view has left, gives up (its picture would only be shown
    /// scaled again, and the latest zoom's render waited for all of it,
    /// #2522), and the next render starts as soon as it has, for the
    /// latest zoom only, covering only the canvas, the part of the page
    /// on screen.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_latest_zoom_wins_without_restarting_renders() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        let mut raster = Raster {
            turns: Some(&TURNS),
            hold: Some(hold.clone()),
            ..Default::default()
        };
        let mut view = View::default();
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        // The first step starts a render, held on its thread.
        let held = hold.lock().expect("lock");
        let at = egui::pos2(160.0, 100.0);
        view.zoom_at(at, 1.15);
        let first_step = view.zoom;
        pass(&ctx, &mut raster, &doc, &view, rect, 0.01);
        assert_eq!(raster.render_count(), renders + 1);
        let copy = raster.kept_copy().expect("the drawing copied").1;
        // Nineteen more steps while it runs: nothing restarted, nothing
        // started beside it.
        for i in 0..19 {
            view.zoom_at(at, 1.15f32.powf(0.25));
            pass(
                &ctx,
                &mut raster,
                &doc,
                &view,
                rect,
                0.02 + 0.016 * i as f64,
            );
            assert_eq!(raster.render_count(), renders + 1, "restarted");
            assert_eq!(raster.job.as_ref().map(|j| j.key.zoom), Some(first_step));
            assert!(
                !raster
                    .job
                    .as_ref()
                    .is_some_and(|j| j.cancel.load(std::sync::atomic::Ordering::Relaxed)),
                "the running render is not given up while the wheel goes on"
            );
            assert!(raster.settle.is_some(), "the steps wait to settle");
        }
        // The wheel stops: once the view has settled, the render, for a
        // zoom the view has left, is told to give up.
        let mut told = false;
        for i in 0..400 {
            pass(&ctx, &mut raster, &doc, &view, rect, 0.4 + 0.001 * i as f64);
            told = raster
                .job
                .as_ref()
                .is_some_and(|j| j.cancel.load(std::sync::atomic::Ordering::Relaxed));
            if told {
                break;
            }
        }
        assert!(told, "never told to give up");
        assert_eq!(raster.render_count(), renders + 1);
        let before = raster.picture_zoom();
        drop(held);
        // It gave up, and the latest zoom's render started at once.
        let mut next = None;
        for i in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            pass(&ctx, &mut raster, &doc, &view, rect, 1.0 + 0.001 * i as f64);
            if raster.render_count() > renders + 1 {
                next = Some(i);
                break;
            }
        }
        assert!(next.is_some(), "the latest zoom was never rendered");
        assert_eq!(
            raster.picture_zoom(),
            before,
            "no picture of the first step"
        );
        assert_eq!(raster.job.as_ref().map(|j| j.key.zoom), Some(view.zoom));
        assert_eq!(raster.render_count(), renders + 2);
        // The second render shares the first one's copy of the drawing.
        let again = raster.kept_copy().expect("kept").1;
        assert!(std::sync::Arc::ptr_eq(&copy, &again), "copied again");
        for i in 0..400 {
            if raster.picture_zoom() == Some(view.zoom) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            pass(&ctx, &mut raster, &doc, &view, rect, 2.0 + 0.001 * i as f64);
        }
        assert_eq!(raster.picture_zoom(), Some(view.zoom));
        assert_eq!(
            raster.render_count(),
            renders + 2,
            "two renders for twenty steps"
        );
        // The picture is the canvas's size and shows only the part of the
        // page on screen.
        assert_eq!(raster.texture.as_ref().map(|t| t.size()), Some([320, 200]));
        let shown = raster.page_rect.expect("page rect");
        let want = view.visible_page_rect(rect);
        for (a, b) in [
            (shown.x0, want.x0),
            (shown.y0, want.y0),
            (shown.x1, want.x1),
            (shown.y1, want.y1),
        ] {
            assert!((a - b).abs() < 1e-3, "{shown:?} {want:?}");
        }
    }

    /// A render slower than the wheel: while the wheel goes on, the steps
    /// are skipped (the last picture shows scaled) and the running render
    /// is not given up; when it is done, for a zoom the view has already
    /// left, its picture shows scaled and the next render starts at once,
    /// for the zoom the view is at, the turn not left idle; and when the
    /// wheel has stopped, one render draws the zoom it stopped at.
    #[test]
    fn a_zoom_burst_skips_steps_until_the_view_settles() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        let mut raster = Raster {
            turns: Some(&TURNS),
            hold: Some(hold.clone()),
            ..Default::default()
        };
        let mut view = View::default();
        let at = egui::pos2(160.0, 100.0);
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        // The first step starts a render, held on its thread.
        let held = hold.lock().expect("lock");
        view.zoom_at(at, 1.15);
        let first_step = view.zoom;
        let (first_tex, _) = pass(&ctx, &mut raster, &doc, &view, rect, 0.01);
        assert_eq!(raster.render_count(), renders + 1);
        // The next step: skipped, the running render keeps its turn.
        view.zoom_at(at, 1.15);
        let (tex, screen) = pass(&ctx, &mut raster, &doc, &view, rect, 0.03);
        assert_eq!(tex, first_tex, "the last picture, scaled");
        assert!(screen.width() > rect.width());
        assert_eq!(raster.render_count(), renders + 1, "no render for the step");
        assert_eq!(raster.job.as_ref().map(|j| j.key.zoom), Some(first_step));
        assert!(
            !raster
                .job
                .as_ref()
                .is_some_and(|j| j.cancel.load(std::sync::atomic::Ordering::Relaxed)),
            "not given up while the wheel goes on"
        );
        assert!(raster.settle.is_some(), "the steps wait to settle");
        // It is done, for a zoom the view has already left: its picture
        // shows scaled, and the next render starts at once, for the zoom
        // the view is at, the turn not left idle till the wheel rests.
        drop(held);
        let mut shown = None;
        let mut relayed = false;
        for i in 0..25 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            pass(&ctx, &mut raster, &doc, &view, rect, 0.04 + 0.001 * i as f64);
            shown = raster.picture_zoom();
            if raster.render_count() > renders + 1 {
                relayed = true;
                break;
            }
        }
        assert!(relayed, "the free turn was left idle");
        assert_eq!(shown, Some(first_step), "the done render never showed");
        assert_eq!(
            raster.job.as_ref().map(|j| j.key.zoom),
            Some(view.zoom),
            "the zoom the view is at goes next"
        );
        assert_eq!(raster.settle, None, "no wait once the turn is free");
        // The wheel has stopped: that render draws the zoom it stopped at.
        for i in 0..400 {
            if raster.picture_zoom() == Some(view.zoom) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            pass(&ctx, &mut raster, &doc, &view, rect, 0.2 + 0.001 * i as f64);
        }
        assert_eq!(raster.picture_zoom(), Some(view.zoom));
        assert_eq!(
            raster.render_count(),
            renders + 2,
            "two renders for the two steps"
        );
    }

    /// While the wheel's glide is on its way, the canvas asks for the
    /// picture of the view the glide lands at (Raster::zoom_target): the
    /// picture is that zoom, drawn at once, and while it draws (and
    /// after) it is placed by the view the canvas shows, the one still on
    /// its way; when the view lands on the aim, the picture fits it
    /// exactly and nothing is rendered for the bits the frames'
    /// multiplying was off by.
    #[test]
    fn the_picture_of_a_glide_is_drawn_for_the_view_it_lands_at() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let mut raster = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let view = View::default();
        pass(&ctx, &mut raster, &doc, &view, rect, 0.0);
        let renders = raster.render_count();
        let at = egui::pos2(160.0, 100.0);
        // The glide's aim, a zoom 1.15 ahead about the canvas middle, and
        // the view a step into the glide.
        let mut aim = view;
        aim.zoom_at(at, 1.15);
        let mut on_the_way = view;
        on_the_way.zoom_at(at, 1.04);
        raster.zoom_target = Some(aim);
        pass(&ctx, &mut raster, &doc, &on_the_way, rect, 0.01);
        assert_eq!(raster.render_count(), renders + 1, "rendered at once");
        assert_eq!(
            raster.job.as_ref().map(|j| j.key.zoom),
            Some(aim.zoom),
            "the render on its way is for the aim"
        );
        // It comes a picture of the aim, placed by the view on its way:
        // the aim zooms in, so the part of the page it covers takes less
        // than the canvas so far.
        let mut landed = false;
        for i in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            raster.zoom_target = Some(aim);
            let (_, screen) = pass(
                &ctx,
                &mut raster,
                &doc,
                &on_the_way,
                rect,
                0.02 + 0.001 * i as f64,
            );
            if raster.picture_zoom() == Some(aim.zoom) {
                assert!(
                    screen.width() < rect.width(),
                    "placed by the view on its way: {screen:?}"
                );
                landed = true;
                break;
            }
        }
        assert!(landed, "the aim was never rendered");
        // The view lands on the aim, the aim dropped: the picture fits it
        // exactly, and no render is started for the difference.
        let rendered = raster.render_count();
        raster.zoom_target = None;
        for i in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let (_, screen) =
                pass(&ctx, &mut raster, &doc, &aim, rect, 0.3 + 0.001 * i as f64);
            if raster.job.is_none() {
                assert_eq!(screen, rect, "the picture of the landed view");
                break;
            }
        }
        assert_eq!(raster.picture_zoom(), Some(aim.zoom));
        assert_eq!(raster.render_count(), rendered, "a render for the bits");
    }

    /// A page beside the current one in the Multipage View is rendered
    /// on a canvas the size of its paper, which changes with the zoom:
    /// while the view moves, the last picture is scaled into place, the
    /// page's corner and size following the zoom, and nothing is rendered
    /// until the view rests (#902, #903).
    #[test]
    fn a_picture_that_follows_the_zoom_keeps_its_place_while_resized() {
        // Turns of its own, as above: a turn kept for another test's
        // current page would defer this page's render.
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let mut raster = Raster {
            follows_zoom: true,
            turns: Some(&TURNS),
            ..Default::default()
        };
        let view = View {
            zoom: 2.0,
            origin: egui::pos2(10.0, 110.0),
        };
        let paper =
            |v: &View| v.rect_to_screen(tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 50.0));
        let (first, at) = pass(&ctx, &mut raster, &doc, &view, paper(&view), 0.0);
        assert_eq!(at, paper(&view));
        let renders = raster.render_count();
        // Zoomed out about a point: the paper is smaller, the canvas with
        // it. The same picture, exactly on the paper.
        let mut zoomed = view;
        zoomed.zoom_at(egui::pos2(300.0, 300.0), 0.8);
        let (tex, at) = pass(&ctx, &mut raster, &doc, &zoomed, paper(&zoomed), 0.02);
        assert_eq!(tex, first);
        assert_eq!(raster.render_count(), renders, "nothing rendered");
        let want = paper(&zoomed);
        assert!((at.min - want.min).length() < 1e-3, "{at:?} {want:?}");
        assert!((at.max - want.max).length() < 1e-3, "{at:?} {want:?}");
        // At rest: rendered for the new size.
        pass(
            &ctx,
            &mut raster,
            &doc,
            &zoomed,
            paper(&zoomed),
            0.02 + SETTLE_SECONDS + 0.01,
        );
        assert_eq!(raster.render_count(), renders + 1);
        // The main canvas keeps rendering when its size changes.
        let mut main = Raster {
            turns: Some(&TURNS),
            ..Default::default()
        };
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        pass(&ctx, &mut main, &doc, &view, rect, 0.0);
        let wider = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(330.0, 200.0));
        pass(&ctx, &mut main, &doc, &view, wider, 0.01);
        assert_eq!(main.render_count(), 2);
    }

    /// A deferred render shows the last picture where its part of the
    /// page now is and renders nothing; the next frame without the
    /// deferral renders.
    #[test]
    fn a_deferred_render_waits_for_a_later_frame() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View::default();
        let mut raster = Raster {
            defer: true,
            ..Default::default()
        };
        let at_revision = |raster: &mut Raster, revision: u64| {
            raster.texture(
                &ctx, &doc, page, &view, rect, None, revision, false, false, false, false, None,
                None,
            )
        };
        // Nothing to show yet: nothing shown, nothing rendered.
        assert!(at_revision(&mut raster, 1).is_none());
        assert_eq!(raster.render_count(), 0);
        raster.defer = false;
        let (first, _) = at_revision(&mut raster, 1).expect("rendered");
        // The drawing changed: deferred, the old picture stays.
        raster.defer = true;
        let (tex, at) = at_revision(&mut raster, 2).expect("old picture");
        assert_eq!(tex, first);
        assert_eq!(at, rect);
        assert_eq!(raster.render_count(), 1);
        raster.defer = false;
        at_revision(&mut raster, 2).expect("rendered");
        assert_eq!(raster.render_count(), 2);
    }

    /// #4361: a render or a backdrop no longer waited for (its drawing's
    /// tab closed, the picture asked for changed) is told to give up, so
    /// it does not keep the drawing's copy and the render turn for
    /// nothing.
    #[test]
    fn renders_nobody_waits_for_give_up() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let view = View::default();
        let mut raster = Raster::default();
        let at = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        pass(&ctx, &mut raster, &doc, &view, at, 0.0);
        let render = raster.job.as_ref().map(|j| j.cancel.clone());
        let (_tx, rx) = std::sync::mpsc::channel();
        let back = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        raster.backdrop_job = Some(BackJob {
            key: BackKey {
                revision: 0,
                page: doc.pages[0].id,
                area: [0; 4],
                size: (1, 1),
                wireframe: false,
                simulate_overprints: false,
                complex_effects: false,
                proof: false,
            },
            page_rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 1.0, 1.0),
            rx,
            cancel: back.clone(),
        });
        raster.invalidate();
        assert!(back.load(std::sync::atomic::Ordering::Relaxed), "the backdrop");
        if let Some(c) = render {
            assert!(c.load(std::sync::atomic::Ordering::Relaxed), "the render");
        }
        // A render under way when the tab closes.
        pass(&ctx, &mut raster, &doc, &view, at, 1.0);
        let render = raster.job.as_ref().map(|j| j.cancel.clone());
        drop(raster);
        if let Some(c) = render {
            assert!(c.load(std::sync::atomic::Ordering::Relaxed), "the render of a closed tab");
        }
    }

    #[test]
    fn a_canvas_that_moves_renders_again() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let view = View::default();
        let mut raster = Raster::default();
        let at = |x: f32, y: f32| Rect::from_min_size(egui::pos2(x, y), egui::vec2(320.0, 200.0));
        pass(&ctx, &mut raster, &doc, &view, at(40.0, 160.0), 0.0);
        let first = raster.key.clone();
        // Same canvas, same view: the cached texture.
        pass(&ctx, &mut raster, &doc, &view, at(40.0, 160.0), 0.01);
        assert_eq!(raster.key, first);
        // The canvas moves up by a bar's height and keeps its size: the
        // page sits elsewhere inside it. The last render is shown where
        // the page now is, and the page is rendered anew once the view
        // rests, with the new offset.
        let (_, screen) = pass(&ctx, &mut raster, &doc, &view, at(40.0, 107.0), 0.02);
        assert_eq!(
            screen,
            view.rect_to_screen(raster.page_rect.expect("page rect"))
        );
        pass(
            &ctx,
            &mut raster,
            &doc,
            &view,
            at(40.0, 107.0),
            0.02 + SETTLE_SECONDS + 0.01,
        );
        assert_ne!(raster.key, first);
        assert_eq!(
            raster.key.as_ref().map(|k| k.offset),
            Some(view.origin - egui::pos2(40.0, 107.0))
        );
    }

    #[test]
    fn the_pixels_view_draws_whole_document_pixels_as_blocks() {
        // 72 dpi: a document pixel is 0.3528 mm; at 10 screen pixels per
        // mm it covers 3.5 screen pixels.
        let view = View {
            zoom: 10.0,
            origin: egui::pos2(0.0, 500.0),
        };
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 500.0));
        let win = pixel_window(&view, rect, 72.0, 1.0).expect("window");
        assert_eq!(win.ix0, 0);
        // 50 mm of page height: 141.7 pixels, rounded up to whole ones.
        assert_eq!(win.iy1, 142);
        assert_eq!(win.w, 114);
        assert_eq!(win.h, 142);
        // Whole pixels: the blocks start on the page corner and may run
        // past the canvas a little.
        assert!(win.screen.min.x <= rect.min.x && win.screen.max.x >= rect.max.x);
        assert!(win.screen.min.y <= rect.min.y);
        assert!((win.screen.max.y - 500.0).abs() < 1e-3);
        // Zoomed out below one screen pixel per document pixel: the normal
        // render.
        let far = View { zoom: 1.0, ..view };
        assert_eq!(pixel_window(&far, rect, 72.0, 1.0), None);
        assert_eq!(pixel_window(&view, rect, 0.0, 1.0), None);
        assert_eq!(pixel_window(&view, rect, f64::NAN, 1.0), None);
        // A huge window (very high resolution) falls back too.
        assert_eq!(pixel_window(&view, rect, 1.0e6, 1.0), None);
    }

    #[test]
    fn the_pixels_view_texture_is_one_texel_per_document_pixel() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let view = View {
            zoom: 40.0,
            origin: egui::pos2(0.0, 400.0),
        };
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let mut raster = Raster::default();
        let (_, at) = raster
            .texture(
                &ctx,
                &doc,
                page,
                &view,
                rect,
                None,
                1,
                false,
                false,
                false,
                false,
                None,
                Some(96.0),
            )
            .expect("texture");
        let size = raster.texture.as_ref().map(|t| t.size());
        let win = pixel_window(&view, rect, 96.0, 1.0).expect("window");
        assert_eq!(size, Some([win.w as usize, win.h as usize]));
        assert_eq!(at, win.screen);
        // Without the Pixels view: screen-sized, painted on the canvas.
        let (_, at) = raster
            .texture(
                &ctx, &doc, page, &view, rect, None, 1, false, false, false, false, None, None,
            )
            .expect("texture");
        assert_eq!(at, rect);
        assert_eq!(raster.texture.as_ref().map(|t| t.size()), Some([400, 400]));
    }

    /// #4554: a move released before its drag picture was ready (a quick
    /// drag, or one in outline view) keeps showing the sharp picture from
    /// before the move, not a blank canvas, until the moved drawing's
    /// picture is ready.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_released_move_keeps_the_last_picture_until_its_own_is_ready() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let mut sq = tracedraw_core::Shape::new(
            ShapeId(7),
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 30.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        );
        sq.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(200, 20, 20));
        doc.pages[0].layers[0].shapes.push(sq);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        for wireframe in [false, true] {
            let mut raster = Raster {
                turns: Some(&TURNS),
                threaded: true,
                ..Default::default()
            };
            let mut pass = |raster: &mut Raster,
                            doc: &Document,
                            preview: Option<(Vec<ShapeId>, Affine)>,
                            revision: u64| {
                let mut out = None;
                let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                    out = raster.texture(
                        ui.ctx(),
                        doc,
                        page,
                        &view,
                        rect,
                        preview.clone(),
                        revision,
                        wireframe,
                        false,
                        false,
                        false,
                        None,
                        None,
                    );
                });
                full.textures_delta.clear();
                out
            };
            let (sharp, at) = pass(&mut raster, &doc, None, 1).expect("first picture");
            assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(1));
            // One frame of a quick drag, then the release commits the move.
            let moved = Some((vec![ShapeId(7)], Affine::translate((5.0, 0.0))));
            let _ = pass(&mut raster, &doc, moved, 1);
            let mut after = doc.clone();
            after.pages[0].layers[0].shapes[0].transform = Affine::translate((5.0, 0.0));
            let shown = pass(&mut raster, &after, None, 2);
            assert_eq!(
                shown,
                Some((sharp, at)),
                "wireframe {wireframe}: the picture from before the move"
            );
            let mut ready = false;
            for _ in 0..500 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                let shown = pass(&mut raster, &after, None, 2);
                assert!(shown.is_some(), "wireframe {wireframe}: never blank");
                if raster.job.is_none() && raster.key.as_ref().map(|k| k.revision) == Some(2) {
                    ready = true;
                    break;
                }
            }
            assert!(ready, "wireframe {wireframe}: the moved drawing's picture comes");
        }
    }

    /// #4556: a small object let go after a move draws again only the
    /// part of the page it left and the part it covers now, at once on
    /// the window's thread into the picture shown, instead of the whole
    /// page on a thread; a move that changes more than a quarter of the
    /// picture, or a picture not of the drawing before the move, draws
    /// the page whole as before.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_let_go_move_draws_only_what_it_changed() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let square = |id: u64, x: f64, side: f64| {
            let mut sq = tracedraw_core::Shape::new(
                ShapeId(id),
                tracedraw_core::ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + side, 10.0 + side),
                    radius: 0.0,
                    corners: None,
                },
            );
            sq.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(200, 20, 20));
            sq.stroke = None;
            sq
        };
        doc.pages[0].layers[0].shapes = vec![square(7, 10.0, 4.0), square(8, 40.0, 30.0)];
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        let pass = |raster: &mut Raster, doc: &std::sync::Arc<Document>, revision: u64| {
            raster.snapshot = Some(doc.clone());
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(
                    ui.ctx(),
                    doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            raster.snapshot = None;
            let updates = std::mem::take(&mut full.textures_delta.set);
            full.textures_delta.clear();
            (out, updates)
        };
        let one = std::sync::Arc::new(doc.clone());
        let (tex, at) = pass(&mut raster, &one, 1).0.expect("first picture");
        pass(&mut raster, &one, 1).0.expect("the same picture");
        let renders = raster.render_count();
        // The small square moved.
        let mut moved = doc.clone();
        moved.pages[0].layers[0].shapes[0].transform = Affine::translate((6.0, 3.0));
        let two = std::sync::Arc::new(moved.clone());
        raster.move_commit = Some((1, 2));
        let (shown, _) = pass(&mut raster, &two, 2);
        assert_eq!(shown, Some((tex, at)), "the same picture, patched");
        assert_eq!(raster.render_count(), renders + 1, "one render of the part");
        assert!(raster.job.is_none(), "nothing on a thread");
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(2));
        assert_eq!(raster.move_commit, None, "taken");
        pass(&mut raster, &two, 2).0.expect("the picture before the next move");
        // The small square moves far enough that its enclosing box
        // exceeds the budget. Its endpoints still fit in two small parts.
        let mut far = moved.clone();
        far.pages[0].layers[0].shapes[0].transform = Affine::translate((75.0, 30.0));
        let three = std::sync::Arc::new(far.clone());
        raster.move_commit = Some((2, 3));
        let (shown, updates) = pass(&mut raster, &three, 3);
        assert_eq!(shown, Some((tex, at)));
        let parts = updates.get(&tex).expect("the displayed picture was patched");
        let uploaded = parts
            .iter()
            .map(|part| (part.pos, part.image.size()))
            .collect::<Vec<_>>();
        assert_eq!(uploaded, [(Some([58, 226]), [28, 28]), (Some([334, 118]), [28, 28])]);
        assert!(raster.job.is_none());
        assert_eq!(raster.key.as_ref().map(|k| k.revision), Some(3));

        // The large square moved: over a quarter of the picture, drawn
        // whole on a thread.
        pass(&mut raster, &three, 3).0.expect("still shown");
        far.pages[0].layers[0].shapes[1].transform = Affine::translate((-35.0, 5.0));
        let four = std::sync::Arc::new(far);
        raster.move_commit = Some((3, 4));
        pass(&mut raster, &four, 4).0.expect("the last picture meanwhile");
        assert!(raster.job.is_some(), "the whole page on its thread");
        assert_ne!(raster.key.as_ref().map(|k| k.revision), Some(4));
    }

    /// #4483: each frame of a live drag of a small object draws only the
    /// part it covered in the frame shown and the part it covers now, at
    /// once into the picture shown, which then counts as that frame's
    /// preview; a large object dragged draws its frames whole on a thread.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn drag_frames_of_a_small_object_draw_only_its_parts() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let square = |id: u64, x: f64, side: f64| {
            let mut sq = tracedraw_core::Shape::new(
                ShapeId(id),
                tracedraw_core::ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + side, 10.0 + side),
                    radius: 0.0,
                    corners: None,
                },
            );
            sq.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(20, 20, 200));
            sq.stroke = None;
            sq
        };
        doc.pages[0].layers[0].shapes = vec![square(7, 10.0, 4.0), square(8, 40.0, 30.0)];
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        let mut pass = |raster: &mut Raster, preview: Option<(Vec<ShapeId>, Affine)>| {
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    preview.clone(),
                    1,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
            out
        };
        let (tex, at) = pass(&mut raster, None).expect("first picture");
        let small = vec![ShapeId(7)];
        for (i, dx) in [1.5, 3.0, 4.25].into_iter().enumerate() {
            let renders = raster.render_count();
            let t = Affine::translate((dx, 0.5 * i as f64));
            let shown = pass(&mut raster, Some((small.clone(), t)));
            assert_eq!(shown, Some((tex, at)), "frame {i}: the same picture, patched");
            assert_eq!(raster.render_count(), renders + 1, "frame {i}: one part drawn");
            assert!(raster.job.is_none(), "frame {i}: nothing on a thread");
            assert!(raster.shows_preview(page, 1, &small, t), "frame {i}: shown as the drag");
        }
        // The large square: its frames are drawn whole on a thread.
        let big = vec![ShapeId(8)];
        pass(&mut raster, None);
        let mut whole = false;
        for _ in 0..500 {
            pass(&mut raster, None);
            if raster.job.is_none() && raster.key.as_ref().is_some_and(|k| k.preview.is_none()) {
                whole = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(whole, "back to the drawing as it stands");
        pass(&mut raster, Some((big, Affine::translate((-20.0, 5.0)))));
        assert!(raster.job.is_some(), "a large part goes to a thread");
    }

    /// #5757: the page drawn without the moved objects with them drawn
    /// alone laid over it, moved by whole pixels, is the page drawn with
    /// them moved there (but for a few edge pixels covered a hair
    /// differently).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn moved_objects_laid_over_the_page_match_the_page_drawn_so() {
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let square = |id: u64, x: f64, side: f64, c: [u8; 3], alpha: f64| {
            let mut sq = tracedraw_core::Shape::new(
                ShapeId(id),
                tracedraw_core::ShapeKind::Ellipse {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + side, 10.0 + side),
                    arc: None,
                },
            );
            sq.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(c[0], c[1], c[2]));
            sq.stroke = Some(tracedraw_core::Stroke::new(tracedraw_core::Color::BLACK, 0.7));
            sq.opacity = alpha;
            sq
        };
        doc.pages[0].layers[0].shapes = vec![
            square(7, 10.0, 30.0, [20, 180, 20], 1.0),
            square(8, 30.0, 25.0, [200, 20, 20], 0.6),
        ];
        let (w, h) = (420u32, 220u32);
        let vt = ViewTransform {
            zoom: 4.0,
            origin_x: 10.0,
            origin_y: 210.0,
            stretch_y: 1.0,
        };
        let ids = [ShapeId(8)];
        let visible = tracedraw_core::geometry::Rect::new(-10.0, -2.5, 102.5, 52.5);
        assert!(tracedraw_render::moves_as_a_layer(&doc, page, &ids, visible));
        let opts = RenderOptions {
            width: w,
            height: h,
            view: vt,
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: false,
            anti_alias: true,
            draft: true,
            focus: None,
            paper: true,
            smooth_bitmaps: true,
        };
        let draw = |o: &RenderOptions| to_image(&render_page(&doc, page, o).expect("drawn"), None);
        let base = draw(&RenderOptions {
            preview: Some(Preview {
                shapes: ids.iter().copied().collect(),
                transform: Affine::translate((1.0e7, 1.0e7)),
                scene: None,
            }),
            ..opts.clone()
        });
        let moved = draw(&RenderOptions {
            focus: Some((ids.to_vec(), 0.0)),
            paper: false,
            ..opts.clone()
        });
        let reach = painted_reach(&moved);
        assert!(reach[2] > reach[0] && reach[3] > reach[1], "{reach:?}");
        for (tx, ty) in [(5.0, 0.0), (-7.25, 3.5), (12.5, -4.0)] {
            let (dx, dy) = device_shift(vt, tx, ty);
            let laid = laid_over(&base, &moved, reach, dx, dy, [0, 0, w as usize, h as usize]);
            let whole = draw(&RenderOptions {
                preview: Some(Preview {
                    shapes: ids.iter().copied().collect(),
                    transform: Affine::translate((tx, ty)),
                    scene: None,
                }),
                ..opts.clone()
            });
            let worst = laid
                .pixels
                .iter()
                .zip(&whole.pixels)
                .map(|(a, b)| a.to_array().iter().zip(b.to_array()).map(|(p, q)| (i32::from(*p) - i32::from(q)).abs()).max().unwrap_or(0))
                .max()
                .unwrap_or(0);
            let bad: Vec<(usize, [u8; 4], [u8; 4])> = laid.pixels.iter().zip(&whole.pixels).enumerate().filter(|(_, (a, b))| a.to_array().iter().zip(b.to_array()).any(|(p, q)| (i32::from(*p) - i32::from(q)).abs() > 3)).map(|(i, (a, b))| (i, a.to_array(), b.to_array())).collect();
            // A few edge pixels may cover a hair differently.
            assert!(worst <= 24 && bad.len() <= 20, "({tx}, {ty}): {worst} n={} {:?}", bad.len(), &bad[..bad.len().min(6)]);
            // Only part of the picture, the same pixels.
            let area = [100, 40, 300, 200];
            let part = laid_over(&base, &moved, reach, dx, dy, area);
            for y in 40..200 {
                for x in 100..300 {
                    assert_eq!(part.pixels[(y - 40) * 200 + x - 100], laid.pixels[y * w as usize + x]);
                }
            }
        }
        // Something drawn over them in view: not shown so.
        doc.pages[0].layers[0].shapes.swap(0, 1);
        assert!(!tracedraw_render::moves_as_a_layer(&doc, page, &ids, visible));
        // Nor with an effect of its own.
        doc.pages[0].layers[0].shapes.swap(0, 1);
        doc.pages[0].layers[0].shapes[1].shadow = Some(tracedraw_core::Shadow::default());
        assert!(!tracedraw_render::moves_as_a_layer(&doc, page, &ids, visible));
    }

    /// #5757: the frames of a move of a large plain object on top, after
    /// the first ones, are the two pictures drawn once laid one over the
    /// other: nothing is drawn for them, nothing waits on a thread, and
    /// each shows as that frame of the drag.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn frames_of_a_large_move_draw_nothing_once_the_layers_are_in() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let mut big = tracedraw_core::Shape::new(
            ShapeId(8),
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(20.0, 5.0, 80.0, 45.0),
                radius: 0.0,
                corners: None,
            },
        );
        big.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(20, 20, 200));
        doc.pages[0].layers[0].shapes = vec![big];
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        let pass = |raster: &mut Raster, preview: Option<(Vec<ShapeId>, Affine)>| {
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(ui.ctx(), &doc, page, &view, rect, preview.clone(), 1, false, false, false, false, None, None);
            });
            full.textures_delta.clear();
            out
        };
        pass(&mut raster, None).expect("first picture");
        let ids = vec![ShapeId(8)];
        let mut ready = false;
        for i in 0..500 {
            pass(&mut raster, Some((ids.clone(), Affine::translate((0.25 * (i % 2) as f64, 0.0)))));
            if matches!(raster.move_layers.as_ref().map(|l| &l.state), Some(MoveLayersState::Ready { .. })) {
                ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(ready, "the two pictures came in");
        for (i, dx) in [1.5, -3.0, 4.25, 10.0].into_iter().enumerate() {
            let renders = raster.render_count();
            let t = Affine::translate((dx, 0.5 * i as f64));
            assert!(pass(&mut raster, Some((ids.clone(), t))).is_some());
            assert_eq!(raster.render_count(), renders, "frame {i}: nothing drawn");
            assert!(raster.job.is_none(), "frame {i}: nothing on a thread");
            assert!(raster.shows_preview(page, 1, &ids, t), "frame {i}: shown as the drag");
        }
        // A turn is not a move: drawn as before.
        let turn = Affine::rotate(0.3);
        pass(&mut raster, Some((ids.clone(), turn)));
        assert!(!raster.shows_preview(page, 1, &ids, turn) || raster.job.is_none());
        // The drag over: the pictures go.
        pass(&mut raster, None);
        assert!(raster.move_layers.is_none());
    }

    /// #5757: with the objects shown as an outline while they move, the
    /// pictures of the move are drawn while it lasts, and the frame it is
    /// let go shows the objects at their new place at once, in the picture
    /// shown while the page is drawn anew (it showed them where they were
    /// until then).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_move_let_go_shows_the_objects_at_their_new_place_at_once() {
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let mut big = tracedraw_core::Shape::new(
            ShapeId(8),
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 5.0, 50.0, 45.0),
                radius: 0.0,
                corners: None,
            },
        );
        big.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(20, 20, 200));
        big.stroke = None;
        doc.pages[0].layers[0].shapes = vec![big];
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 200.0));
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 200.0),
        };
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            ..Default::default()
        };
        // The colour at page point (x, y) of every whole picture set.
        let pass = |raster: &mut Raster, doc: &Document, revision: u64| {
            let mut sets = Vec::new();
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                raster.texture(ui.ctx(), doc, page, &view, rect, None, revision, false, false, false, false, None, None);
            });
            for ds in full.textures_delta.set.values() {
                for d in ds.iter().filter(|d| d.pos.is_none()) {
                    let egui::ImageData::Color(c) = &d.image;
                    sets.push(c.clone());
                }
            }
            full.textures_delta.clear();
            sets
        };
        pass(&mut raster, &doc, 1);
        for _ in 0..500 {
            pass(&mut raster, &doc, 1);
            if raster.job.is_none() && raster.key.as_ref().is_some_and(|k| k.revision == 1) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let ids = vec![ShapeId(8)];
        let shift = Affine::translate((40.0, 0.0));
        let mut ready = false;
        for _ in 0..500 {
            raster.move_hint = Some((ids.clone(), shift));
            pass(&mut raster, &doc, 1);
            if matches!(raster.move_layers.as_ref().map(|l| &l.state), Some(MoveLayersState::Ready { .. })) {
                ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(ready, "the pictures of the move came in");
        // Let go: the drawing as the move left it.
        let mut moved = doc.clone();
        moved.pages[0].layers[0].shapes[0].transform = shift;
        raster.move_hint = None;
        raster.move_commit = Some((1, 2));
        let sets = pass(&mut raster, &moved, 2);
        let picture = sets.first().expect("the picture laid together, set at once");
        let key = raster.key.clone().expect("a picture");
        let colour = |x: f64, y: f64| {
            // The page's origin is at `offset` from the canvas's corner.
            let px = (f64::from(key.offset.x) + x * 4.0) as usize;
            let row = (f64::from(key.offset.y) - y * 4.0) as usize;
            picture.pixels[row * picture.size[0] + px]
        };
        // Where the square went: blue; where it was: the white page.
        let at_new = colour(70.0, 25.0);
        let at_old = colour(20.0, 25.0);
        assert!(at_new.b() > 150 && at_new.r() < 60, "{at_new:?}");
        assert!(at_old.r() > 200 && at_old.b() > 200, "{at_old:?}");
        assert!(raster.move_layers.is_none(), "let go of");
    }

    /// #4291: with a margin the picture reaches past the canvas on every
    /// side, so after a short pan the picture shown still covers the whole
    /// canvas, sharp, until the next one comes; the Pixels view has none.
    #[test]
    fn a_short_pan_stays_inside_the_pictures_margin() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let mut raster = Raster {
            margin: 24,
            ..Default::default()
        };
        let mut pass = |raster: &mut Raster, view: &View, dpi: Option<f64>| {
            let mut out = None;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    view,
                    rect,
                    None,
                    1,
                    false,
                    false,
                    false,
                    false,
                    None,
                    dpi,
                );
            });
            full.textures_delta.clear();
            out
        };
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        let (_, at) = pass(&mut raster, &view, None).expect("picture");
        assert_eq!(at, rect.expand(24.0), "the picture reaches past the canvas");
        assert_eq!(raster.texture.as_ref().map(|t| t.size()), Some([448, 348]));
        let shown = raster.page_rect.expect("page rect");
        let visible = view.visible_page_rect(rect);
        assert!(shown.x0 < visible.x0 && shown.y0 < visible.y0 && shown.x1 > visible.x1 && shown.y1 > visible.y1);
        // Panned 20 points: the last picture, moved, still covers the canvas.
        let panned = View {
            origin: view.origin + egui::vec2(20.0, -15.0),
            ..view
        };
        let (_, at) = pass(&mut raster, &panned, None).expect("the last picture meanwhile");
        assert!(at.contains_rect(rect), "{at:?} covers {rect:?}");
        // The Pixels view: no margin.
        let mut raster = Raster {
            margin: 24,
            ..Default::default()
        };
        pass(&mut raster, &view, Some(96.0)).expect("pixels view");
        let win = pixel_window(&view, rect, 96.0, 1.0).expect("window");
        assert_eq!(
            raster.texture.as_ref().map(|t| t.size()),
            Some([win.w as usize, win.h as usize])
        );
    }

    /// #4475: the picture counts as the live drag preview only when it
    /// was drawn for the drag as it stands: same objects, same move,
    /// same drawing state.
    #[test]
    fn a_picture_shows_the_preview_only_for_its_own_drag() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let view = View {
            zoom: 4.0,
            origin: egui::pos2(0.0, 300.0),
        };
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let mut raster = Raster::default();
        let ids = vec![ShapeId(7)];
        let t = Affine::translate((5.0, 0.0));
        assert!(!raster.shows_preview(page, 1, &ids, t), "nothing drawn yet");
        let mut drawn = false;
        for _ in 0..400 {
            let _ = raster.texture(
                &ctx,
                &doc,
                page,
                &view,
                rect,
                Some((ids.clone(), t)),
                1,
                false,
                false,
                false,
                false,
                None,
                None,
            );
            if raster.shows_preview(page, 1, &ids, t) {
                drawn = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(drawn, "the render of this drag is shown");
        assert!(!raster.shows_preview(page, 1, &ids, Affine::translate((6.0, 0.0))));
        assert!(!raster.shows_preview(page, 2, &ids, t));
        assert!(!raster.shows_preview(page, 1, &[ShapeId(8)], t));
    }

    /// The browser has no clock behind std::time: asking it the time
    /// panics, and the page froze on the first drawing it showed. Code
    /// outside tests asks web_time instead (mcp_link is not in the web
    /// build).
    #[test]
    fn the_web_build_never_asks_std_for_the_time() {
        fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).expect("src").flatten() {
                let p = e.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if p.is_dir() {
                    scan(&p, found);
                    continue;
                }
                if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "mcp_link.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&p).expect("source");
                for (i, line) in text.lines().enumerate() {
                    if line.trim_start().starts_with("#[cfg(test)]") {
                        break;
                    }
                    if line.contains(concat!("std::time::", "Instant::now"))
                        || line.contains(concat!("std::time::", "SystemTime::now"))
                    {
                        found.push(format!("{}:{}", p.display(), i + 1));
                    }
                }
            }
        }
        let mut found = Vec::new();
        scan(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert!(found.is_empty(), "use web_time: {found:?}");
    }

    /// #3903: when the drawing's revision moves on while a render job for an
    /// earlier revision is still running on its thread, the obsolete job is
    /// told to give up once the drawing rests at the new revision, instead
    /// of running to completion and uploading an outdated picture, and the
    /// latest revision renders right after.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_newer_revision_cancels_a_stale_render_in_flight() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::{Color, Fill, Shape};
        static TURNS: Turns = Turns::new();
        let ctx = Context::default();
        let mut doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let mut box_shape = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        );
        box_shape.fill = Fill::Solid(Color::rgb8(200, 40, 40));
        doc.layer_mut(layer).unwrap().shapes.push(box_shape);
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View::default();
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        let mut raster = Raster {
            turns: Some(&TURNS),
            threaded: true,
            hold: Some(hold.clone()),
            ..Default::default()
        };
        let mut frame = |raster: &mut Raster, revision: u64| {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
        };
        frame(&mut raster, 1);
        assert_eq!(raster.shown_revision(), Some(1));
        let renders = raster.render_count();

        let held = hold.lock().expect("lock");
        frame(&mut raster, 2);
        assert_eq!(raster.render_count(), renders + 1);
        assert!(!raster
            .job
            .as_ref()
            .expect("job 2")
            .cancel
            .load(std::sync::atomic::Ordering::Relaxed));
        // While the drawing changes every frame (a drag), job 2 goes on:
        // giving up at each change would never let a picture come
        // (#4233).
        for rev in 3..=5 {
            frame(&mut raster, rev);
            assert_eq!(raster.render_count(), renders + 1);
            assert!(
                !raster
                    .job
                    .as_ref()
                    .expect("still job 2")
                    .cancel
                    .load(std::sync::atomic::Ordering::Relaxed),
                "revision {rev}: the drag goes on, job 2 keeps drawing"
            );
        }
        // Once the drawing rests at revision 5, the stale job gives up.
        let mut given_up = false;
        for _ in 0..30 {
            frame(&mut raster, 5);
            assert_eq!(raster.render_count(), renders + 1);
            if raster
                .job
                .as_ref()
                .expect("still job 2")
                .cancel
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                given_up = true;
                break;
            }
        }
        assert!(given_up, "revision 5 rested: stale job 2 should give up");
        drop(held);
        let mut settled = false;
        for _ in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            frame(&mut raster, 5);
            assert_ne!(
                raster.shown_revision(),
                Some(2),
                "cancelled revision 2 must not overwrite the shown picture"
            );
            if raster.shown_revision() == Some(5) && raster.job.is_none() {
                settled = true;
                break;
            }
        }
        assert!(settled, "revision 5 rendered once job 2 aborted");
        assert_eq!(raster.render_count(), renders + 2);
    }

    /// #4597: the bands of a progressive render, converted once as they
    /// arrive (in any order), make the same final picture as converting
    /// the whole page again; bands that miss a row, or of another width,
    /// leave the final picture to a fresh conversion.
    #[test]
    fn converted_bands_make_the_final_picture() {
        let mut pm = tiny_skia::Pixmap::new(5, 6).unwrap();
        for (i, p) in pm.pixels_mut().iter_mut().enumerate() {
            let v = (i * 7 % 256) as u8;
            *p = tiny_skia::PremultipliedColorU8::from_rgba(v / 2, v / 3, v / 4, v).unwrap();
        }
        let rows = |y0: u32, y1: u32| {
            let mut part = tiny_skia::Pixmap::new(5, y1 - y0).unwrap();
            let row = 5 * 4;
            part.data_mut()
                .copy_from_slice(&pm.data()[y0 as usize * row..y1 as usize * row]);
            to_image(&part, None)
        };
        let mut whole = Converted::new(5, 6);
        for (y0, y1) in [(4, 6), (0, 2), (2, 4)] {
            whole.put(y0, &rows(y0, y1));
        }
        let made = whole.finished().expect("every row came");
        assert_eq!(made.pixels, to_image(&pm, None).pixels);
        assert_eq!(made.size, [5, 6]);
        let mut short = Converted::new(5, 6);
        short.put(0, &rows(0, 4));
        assert!(short.finished().is_none(), "two rows missing");
        let mut odd = Converted::new(4, 6);
        odd.put(0, &rows(0, 6));
        assert!(odd.finished().is_none(), "another width");
    }

    #[test]
    fn finished_progressive_picture_reuses_uploaded_rows_and_keeps_the_previous_zoom() {
        let size = [3, 4];
        let ctx = Context::default();
        let doc = Document::new("bands", Size::new(10.0, 10.0));
        let area = tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0);
        let key = Key {
            revision: 1,
            page: doc.pages[0].id,
            zoom: 1.0,
            offset: egui::Vec2::ZERO,
            size: (size[0] as u32, size[1] as u32),
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: true,
            proof: false,
            focus: None,
            viewport_grid: None,
            pixels: None,
        };
        let filter = TextureOptions::LINEAR;
        let mut raster = Raster::default();
        raster.take_picture(
            &ctx,
            ColorImage::filled(size, egui::Color32::WHITE),
            filter,
            key.clone(),
            Some(area),
            None,
        );
        let old = raster.texture.as_ref().expect("old zoom").id();
        let image = ColorImage::new(size, (0..12).map(|i| {
            egui::Color32::from_rgba_premultiplied(i, i + 2, i * 2, 100)
        }).collect());
        let band = |a: usize, b: usize| {
            ColorImage::new([size[0], b - a], image.pixels[a * size[0]..b * size[0]].to_vec())
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let (band_tx, bands) = std::sync::mpsc::channel();
        band_tx.send((3, band(3, 4))).expect("last row");
        band_tx.send((0, band(0, 1))).expect("first row");
        raster.job = Some(Job {
            key: Key { zoom: 2.0, ..key },
            page_rect: Some(area),
            rx,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            bands: Some(bands),
            incoming: None,
            arrived: Vec::new(),
            size: (size[0] as u32, size[1] as u32),
            filter,
            fine: false,
        });
        let mut first = ctx.run_ui(egui::RawInput::default(), |_| assert!(raster.poll_job(&ctx)));
        let first_rows = std::mem::take(&mut first.textures_delta.set);
        first.textures_delta.clear();
        let incoming = raster.job.as_ref().and_then(|job| job.incoming.as_ref()).expect("preview").id();
        tx.send(Some(FinishedPicture { image: image.clone(), seconds: 0.1, from_bands: true }))
            .expect("finished whole picture");
        let mut last = ctx.run_ui(egui::RawInput::default(), |_| assert!(!raster.poll_job(&ctx)));
        let last_rows = std::mem::take(&mut last.textures_delta.set);
        last.textures_delta.clear();
        assert_eq!(raster.texture.as_ref().expect("finished").id(), incoming);
        assert!(raster.levels.iter().any(|level| level.texture.id() == old));
        assert_eq!(last_rows.len(), 1);
        let updates = last_rows.get(&incoming).expect("the preview was patched");
        assert_eq!(updates.len(), 1);
        let update = &updates[0];
        assert_eq!(update.pos, Some([0, 1]));
        assert_eq!(update.image.size(), [size[0], 2]);
        // Replay the uploads to the adopted texture, including the transparent
        // allocation and the two out-of-order bands from the first frame.
        let mut result = ColorImage::filled(size, egui::Color32::TRANSPARENT);
        let uploads = [&first_rows, &last_rows]
            .into_iter()
            .filter_map(|rows| rows.get(&incoming))
            .flatten();
        for delta in uploads {
            let egui::ImageData::Color(pixels) = &delta.image;
            if let Some([x, y]) = delta.pos {
                assert_eq!(x, 0);
                assert_eq!(pixels.size[0], size[0]);
                let first = y * size[0];
                result.pixels[first..first + pixels.pixels.len()].copy_from_slice(&pixels.pixels);
            } else {
                result = pixels.as_ref().clone();
            }
        }
        assert_eq!(result.pixels, image.pixels);
    }

    /// #4335: a render that had finished drawing when it was told to give
    /// up, its picture already waiting, does not replace the picture shown
    /// nor its revision.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_finished_render_told_to_give_up_is_not_shown() {
        let ctx = Context::default();
        let doc = Document::new("t", Size::new(100.0, 50.0));
        let page = doc.pages[0].id;
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 200.0));
        let view = View::default();
        let mut raster = Raster::default();
        let mut frame = |raster: &mut Raster, revision: u64| {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                raster.texture(
                    ui.ctx(),
                    &doc,
                    page,
                    &view,
                    rect,
                    None,
                    revision,
                    false,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            });
            full.textures_delta.clear();
        };
        frame(&mut raster, 1);
        assert_eq!(raster.shown_revision(), Some(1));
        let mut key = raster.key.clone().expect("a key");
        key.revision = 2;
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Some(FinishedPicture {
            image: ColorImage::filled([4, 4], egui::Color32::RED),
            seconds: 0.1,
            from_bands: false,
        }))
        .expect("sent");
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        raster.job = Some(Job {
            key,
            page_rect: None,
            rx,
            cancel,
            bands: None,
            incoming: None,
            arrived: Vec::new(),
            size: (4, 4),
            filter: TextureOptions::LINEAR,
            fine: false,
        });
        raster.threaded = true;
        frame(&mut raster, 3);
        assert_ne!(raster.shown_revision(), Some(2), "the given-up picture was shown");
    }
}
