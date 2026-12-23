//! Decoded pictures, kept between draws: decoding a large PNG takes far
//! longer than drawing it, and a page draws its pictures again on every
//! change of the view. Pictures are found by a fingerprint of their PNG
//! bytes; past a memory budget the least recently drawn go first, and
//! the budget floats with the machine: what its free memory and page
//! file afford, capped at a share of its memory, read again at every
//! decode.
//!
//! One cache serves every thread: the canvas draws in bands on threads
//! of their own, and a cache per thread made every band decode every
//! picture it crosses again, on every render. A picture being decoded
//! is decoded once; other threads that need it wait for that result.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::Pixmap;

/// Bytes of decoded pixels kept for the whole program where the free
/// memory of the machine cannot be read (the browser, Android, other
/// systems).
#[cfg(target_arch = "wasm32")]
const BUDGET: usize = 256 << 20;
#[cfg(not(target_arch = "wasm32"))]
const BUDGET: usize = 512 << 20;

/// The floating budget never falls below this, so a nearly full
/// machine still keeps a working set of pictures.
const MIN_BUDGET: usize = 64 << 20;

/// The ceiling for one budget: a quarter of the memory of the machine,
/// but never past a quarter of the address space (a 32-bit process
/// cannot use the rest), and never below the least a working cache
/// needs. `MIN_BUDGET` is far below a quarter of even a 32-bit address
/// space, so the clamp cannot see its ends cross.
fn max_budget(total_physical: usize) -> usize {
    (total_physical / 4).clamp(MIN_BUDGET, usize::MAX / 4)
}

/// The cache budget from the free memory of the machine: half of the
/// scarcer of the two free amounts, counting back `held`, clamped to
/// sane limits. Half, because the other half belongs to the document
/// and everything else that runs; `held` counts back what the cache
/// already holds, whose bytes were free before they were decoded, so
/// a full cache does not shrink its own budget and the budget does
/// not chase its own tail. The cap comes from [`max_budget`], which
/// never goes below `MIN_BUDGET`.
fn budget_from(free_physical: usize, free_commit: usize, held: usize, cap: usize) -> usize {
    let afford = (free_physical.saturating_add(held) / 2).min(free_commit.saturating_add(held) / 2);
    afford.clamp(MIN_BUDGET, cap)
}

/// The budget right now: what the machine affords, or the fixed
/// default where free memory cannot be read. Read per decode, never
/// while the cache lock is held: reading the memory of the machine
/// can block, and the lock is there to be held briefly.
fn budget() -> usize {
    match system_budget_recent() {
        Some((phys, commit, total)) => budget_from(phys, commit, cache().bytes, max_budget(total)),
        None => BUDGET,
    }
}

/// [`system_budget`], read at most once a second: every draw of every
/// picture asks for the budget, cache hits included, and reading the
/// memory of the machine (a file read on Linux) for each of them cost
/// more than the draw of a picture already decoded.
#[cfg(target_arch = "wasm32")]
pub(crate) fn system_budget_recent() -> Option<(usize, usize, usize)> {
    // No clock in the browser, and nothing to read there anyway.
    system_budget()
}

/// See the browser's twin above.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn system_budget_recent() -> Option<(usize, usize, usize)> {
    type Read = Option<(std::time::Instant, Option<(usize, usize, usize)>)>;
    static LAST: Mutex<Read> = Mutex::new(None);
    let now = std::time::Instant::now();
    if let Ok(last) = LAST.lock() {
        if let Some((at, read)) = *last {
            if now.duration_since(at) < std::time::Duration::from_secs(1) {
                return read;
            }
        }
    }
    // Read outside the lock: it can block.
    let read = system_budget();
    if let Ok(mut last) = LAST.lock() {
        *last = Some((now, read));
    }
    read
}

/// The memory of the machine the cache may take, in bytes: the free
/// physical memory, what the commit limit still has room for (physical
/// plus what the page file may still take), and the memory of the
/// whole machine. `None` where it cannot be read.
#[cfg(target_os = "windows")]
pub(crate) fn system_budget() -> Option<(usize, usize, usize)> {
    use std::mem::size_of;

    /// The `MEMORYSTATUSEX` record of the Windows API.
    #[repr(C)]
    struct Status {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page: u64,
        avail_page: u64,
        total_virt: u64,
        avail_virt: u64,
        avail_ext: u64,
    }

    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "kernel32",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }

    let mut st = Status {
        length: size_of::<Status>() as u32,
        load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page: 0,
        avail_page: 0,
        total_virt: 0,
        avail_virt: 0,
        avail_ext: 0,
    };
    // SAFETY: `st` is a `Status` of the length its first field
    // declares, and nothing else touches it during the call.
    if unsafe { GlobalMemoryStatusEx(&mut st) } == 0 {
        return None;
    }
    Some(windows_amounts(
        st.avail_phys,
        st.avail_page,
        st.total_phys,
        st.avail_virt,
        st.total_virt,
    ))
}

/// The three amounts of [`system_budget`] from Windows's memory status,
/// each capped by the address space of this process: a 32-bit program
/// has at most 4 GB of it however much memory the machine has, and a
/// cache sized by the machine's memory (up to 1 GB of pictures there)
/// left too little room for the drawing, so a large one with big
/// pictures closed the program (#4524). For a 64-bit program the
/// address space is far larger than any memory and changes nothing.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_amounts(
    avail_phys: u64,
    avail_page: u64,
    total_phys: u64,
    avail_virt: u64,
    total_virt: u64,
) -> (usize, usize, usize) {
    let bytes = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    (
        bytes(avail_phys.min(avail_virt)),
        bytes(avail_page.min(avail_virt)),
        bytes(total_phys.min(total_virt)),
    )
}

/// The free memory of Linux from `/proc/meminfo`: `MemAvailable` (what
/// can be taken without swapping) stands for the free physical
/// memory, that plus the free swap for what the commit limit still
/// has room for, and `MemTotal` for the memory of the whole machine.
#[cfg(target_os = "linux")]
pub(crate) fn system_budget() -> Option<(usize, usize, usize)> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kilobytes = |name: &str| -> Option<usize> {
        info.lines().find_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            rest.trim().strip_suffix(" kB")?.parse::<usize>().ok()
        })
    };
    let total = kilobytes("MemTotal")?;
    let phys = kilobytes("MemAvailable")?;
    let swap = kilobytes("SwapFree").unwrap_or(0);
    let phys = phys.saturating_mul(1024);
    Some((
        phys,
        phys.saturating_add(swap.saturating_mul(1024)),
        total.saturating_mul(1024),
    ))
}

/// Free memory is not read on macOS, Android and other systems: they
/// get the fixed default.
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub(crate) fn system_budget() -> Option<(usize, usize, usize)> {
    None
}

/// A picture, or why there is none, once decoded.
type Slot = Arc<OnceLock<Option<Arc<Pixmap>>>>;

struct Entry {
    slot: Slot,
    /// Decoded bytes counted in the budget; 0 while being decoded.
    size: usize,
    last_use: u64,
}

#[derive(Default)]
struct Cache {
    map: HashMap<u64, Entry>,
    /// Finished failures do not count toward the decoded-pixel budget.
    failed: HashMap<u64, Entry>,
    bytes: usize,
    tick: u64,
    /// One picture larger than the whole budget, kept a moment after its
    /// last use while the machine has the memory for it (#4447): the
    /// bands of a render, and the next render a pan or zoom makes soon
    /// after, take it instead of decoding all of it again, which on a
    /// picture of 20,000 pixels square took seconds each time.
    #[cfg(not(target_arch = "wasm32"))]
    oversized: Option<(u64, Slot, std::time::Instant)>,
}

/// Keep recent failures so they are not decoded again on every frame.
const FAILED_DECODES_KEPT: usize = 256;

/// How long the picture larger than the budget is kept after its last
/// use ([`Cache::oversized`]).
#[cfg(not(target_arch = "wasm32"))]
const OVERSIZED_KEPT: std::time::Duration = std::time::Duration::from_millis(1500);

impl Cache {
    /// The slot of `key`, a new empty one when it has none.
    fn slot(&mut self, key: u64) -> Slot {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((k, slot, at)) = &mut self.oversized {
            let now = std::time::Instant::now();
            if now.duration_since(*at) >= OVERSIZED_KEPT {
                self.oversized = None;
            } else if *k == key {
                *at = now;
                return slot.clone();
            }
        }
        self.tick += 1;
        let tick = self.tick;
        match self.map.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                entry.get_mut().last_use = tick;
                entry.get().slot.clone()
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                if let Some(failed) = self.failed.get_mut(&key) {
                    failed.last_use = tick;
                    return failed.slot.clone();
                }
                entry
                    .insert(Entry {
                        slot: Slot::default(),
                        size: 0,
                        last_use: tick,
                    })
                    .slot
                    .clone()
            }
        }
    }

    /// Retain a completed failure without touching live decodes or pixels.
    fn remember_failure(&mut self, key: u64) {
        if let Some(mut entry) = self.map.remove(&key) {
            self.tick += 1;
            entry.last_use = self.tick;
            self.failed.insert(key, entry);
            if self.failed.len() > FAILED_DECODES_KEPT {
                let oldest = self.failed.iter().min_by_key(|(_, e)| e.last_use).map(|(&k, _)| k);
                if let Some(oldest) = oldest {
                    self.failed.remove(&oldest);
                }
            }
        }
    }

    /// Counts the pictures of `keys` that the cache holds as used now,
    /// in that order; keys it does not hold are left alone.
    fn touch(&mut self, keys: &[u64]) {
        for k in keys {
            if let Some(e) = self.map.get_mut(k) {
                self.tick += 1;
                e.last_use = self.tick;
            }
        }
    }

    /// Count the decoded picture of `slot` under `key`, dropping the least
    /// recently used pictures until the cache fits `budget`; a picture
    /// larger than the whole budget is not kept.
    #[cfg(test)]
    fn decoded(&mut self, key: u64, slot: &Slot, budget: usize) {
        self.decoded_with(key, slot, budget, None);
    }

    /// [`Self::decoded`]; a picture larger than the budget is kept a
    /// moment as [`Cache::oversized`] when `headroom` (the free physical
    /// and commit memory, read before the lock) has twice its size.
    fn decoded_with(
        &mut self,
        key: u64,
        slot: &Slot,
        budget: usize,
        headroom: Option<(usize, usize)>,
    ) -> bool {
        let Some(e) = self.map.get_mut(&key) else {
            return false;
        };
        if !Arc::ptr_eq(&e.slot, slot) || e.size != 0 {
            return false;
        }
        let size = match slot.get() {
            Some(Some(img)) => img.data().len(),
            Some(None) => {
                self.remember_failure(key);
                return false;
            }
            None => return false,
        };
        if size > budget {
            self.map.remove(&key);
            #[cfg(not(target_arch = "wasm32"))]
            if let Some((phys, commit)) = headroom {
                if size <= phys / 2 && size <= commit / 2 {
                    self.oversized = Some((key, slot.clone(), std::time::Instant::now()));
                    return true;
                }
            }
            #[cfg(target_arch = "wasm32")]
            let _ = headroom;
            return false;
        }
        e.size = size;
        // Just made, so the newest: it was asked for before the finer
        // levels it is made from, and counted as older than them it
        // was the first to go.
        self.tick += 1;
        e.last_use = self.tick;
        self.bytes += size;
        while self.bytes > budget {
            let oldest = self
                .map
                .iter()
                .filter(|(_, e)| e.size > 0)
                .min_by_key(|(_, e)| e.last_use)
                .map(|(&k, _)| k);
            let Some(gone) = oldest.and_then(|k| self.map.remove(&k)) else {
                break;
            };
            self.bytes -= gone.size;
        }
        false
    }
}

/// Lets go of [`Cache::oversized`] once it has gone unused for
/// [`OVERSIZED_KEPT`], also when nothing asks the cache for a picture
/// meanwhile.
#[cfg(not(target_arch = "wasm32"))]
fn forget_oversized_later() {
    let _ = std::thread::Builder::new()
        .name("picture-keep".into())
        .spawn(|| loop {
            std::thread::sleep(OVERSIZED_KEPT);
            let mut c = cache();
            match &c.oversized {
                Some((_, _, at)) if at.elapsed() < OVERSIZED_KEPT => continue,
                Some(_) => {
                    c.oversized = None;
                    return;
                }
                None => return,
            }
        });
}

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE
        .get_or_init(|| Mutex::new(Cache::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Forget every decoded picture (when the last drawing closes, so the
/// memory goes back, #5513). A picture still being drawn keeps its own
/// copy until it is done.
pub(crate) fn clear() {
    *cache() = Cache::default();
}

/// A fingerprint of `png`: its length and bytes taken from its start, its
/// end and evenly in between, and, for a PNG, the checksum of every one
/// of its chunks. Two pictures whose bytes differ only between the
/// samples (one edited in place, the same size, with chunks after the
/// pixels) differ in the checksum of the chunks holding the pixels, so
/// neither is drawn as the other (#5004). The checksums are read by
/// stepping from chunk to chunk, a few hundred at most: no hashing of
/// the whole picture on every frame.
pub(crate) fn fingerprint(png: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let n = png.len();
    n.hash(&mut h);
    let mut take = |at: usize, len: usize| {
        png.get(at.min(n)..at.saturating_add(len).min(n))
            .hash(&mut h);
    };
    take(0, 64);
    take(n.saturating_sub(64), 64);
    for i in 1..32 {
        take(n / 32 * i, 32);
    }
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if png.starts_with(&SIGNATURE) {
        let mut at = SIGNATURE.len();
        while let Some(len) = png.get(at..at + 4) {
            let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]) as usize;
            let crc = at.saturating_add(8).saturating_add(len);
            match png.get(crc..crc.saturating_add(4)) {
                Some(c) => c.hash(&mut h),
                None => break,
            }
            at = crc + 4;
        }
    }
    h.finish()
}

/// The picture of `png`, decoded once and then kept.
pub(crate) fn decode(png: &[u8]) -> Option<Arc<Pixmap>> {
    decode_in(png, budget())
}

fn decode_in(png: &[u8], budget: usize) -> Option<Arc<Pixmap>> {
    let key = fingerprint(png);
    made_once(key, budget, || {
        #[cfg(test)]
        count_decode(key);
        if let Some(img) = handed_over(png) {
            return Some(Arc::new(img));
        }
        decode_png_for_cache(png).map(Arc::new)
    })
}

/// Expand an ordinary RGB or gray PNG a row at a time. Decoding the
/// entire source frame first would hold both it and the RGBA picture.
fn decode_png_for_cache(bytes: &[u8]) -> Option<Pixmap> {
    // Leave formats not eligible for this path with the original
    // decoder. Confirm the header hint against the actual reader below.
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.get(24) != Some(&8)
        || !matches!(bytes.get(25).copied(), Some(0 | 2 | 4))
        || bytes.get(28) != Some(&0)
    {
        return Pixmap::decode_png(bytes).ok();
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (color, depth) = reader.output_color_type();
    let info = reader.info();
    if info.interlaced
        || info.animation_control.is_some()
        || info.frame_control.is_some()
        || depth != png::BitDepth::Eight
        || !matches!(
            color,
            png::ColorType::Rgb | png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
        )
    {
        drop(reader);
        return Pixmap::decode_png(bytes).ok();
    }

    let (w, h) = info.size();
    let stride = (w as usize).checked_mul(4)?;
    let samples = color.samples();
    let row_bytes = (w as usize).checked_mul(samples)?;
    // Use the decoded type, since normalization can expand RGB with
    // a transparency key to RGBA.
    let opaque_rgb = color == png::ColorType::Rgb;
    let mut image = Pixmap::new(w, h)?;
    for dst in image.data_mut().chunks_exact_mut(stride) {
        let row = reader.next_row().ok()??;
        let src = row.data();
        if src.len() != row_bytes {
            return None;
        }
        if opaque_rgb {
            let (src, _) = src.as_chunks::<3>();
            let (dst, _) = dst.as_chunks_mut::<4>();
            for (&[r, g, b], pixel) in src.iter().zip(dst) {
                *pixel = [r, g, b, 255];
            }
            continue;
        }
        for (src, dst) in src.chunks_exact(samples).zip(dst.chunks_exact_mut(4)) {
            let (r, g, b, a) = match *src {
                [gray, alpha] => (gray, gray, gray, alpha),
                [gray] => (gray, gray, gray, 255),
                _ => return None,
            };
            let pixel = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
            dst.copy_from_slice(&[pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]);
        }
    }
    // Like next_frame, finish the current IDAT sequence and check its
    // remaining data, without requiring a full-size source frame.
    if reader.next_row().ok()?.is_some() {
        return None;
    }
    Some(image)
}

/// The picture of `png` from the pixels its importer offered (#4292),
/// premultiplied as [`Pixmap::decode_png`] does, so it is the same
/// picture without inflating the PNG again.
fn handed_over(png: &[u8]) -> Option<Pixmap> {
    let (w, h, mut rgba) = tracedraw_core::bytes::take_pixels(png)?;
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a != 255 {
            for c in &mut px[..3] {
                let prod = u16::from(*c) * u16::from(a) + 128;
                *c = ((prod + (prod >> 8)) >> 8) as u8;
            }
        }
    }
    Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h)?)
}

/// The picture under `key`, made by `make` once and then kept (other
/// threads asking meanwhile wait for that result).
fn made_once(
    key: u64,
    budget: usize,
    make: impl FnOnce() -> Option<Arc<Pixmap>>,
) -> Option<Arc<Pixmap>> {
    let slot = cache().slot(key);
    if let Some(done) = slot.get() {
        return done.clone();
    }
    // Made outside the lock; a thread that asks meanwhile waits here.
    let img = slot.get_or_init(make).clone();
    // The machine's free memory, read before the lock (it can block).
    let headroom = match &img {
        Some(i) if i.data().len() > budget => system_budget_recent().map(|(p, c, _)| (p, c)),
        _ => None,
    };
    if cache().decoded_with(key, &slot, budget, headroom) {
        #[cfg(not(target_arch = "wasm32"))]
        forget_oversized_later();
    }
    img
}

/// Deepest reduced level kept: 1/4096 of the picture's sides.
pub(crate) const MAX_LEVEL: u32 = 12;

/// The picture of `png` reduced `level` times to half its width and
/// height (each pixel the average of the four beneath it; level 0 is the
/// picture itself), made once and kept in the same budget as the
/// decoded pictures. A picture drawn much smaller than its pixels is
/// drawn from the level nearest its size: sampling the full picture
/// there picks a few scattered pixels, so it looked noisy and broken
/// up, and it reads far more memory per drawn pixel (#853). Levels a
/// view no longer uses go first when memory runs short, the full
/// picture too.
pub(crate) fn decode_level(png: &[u8], level: u32) -> Option<Arc<Pixmap>> {
    decode_level_in(png, level, budget())
}

/// How many finer reduced levels stay in use while a level is drawn
/// ([`nearby_finer`]).
const NEARBY_LEVELS: u32 = 2;

/// The cache key of `level` of the picture whose fingerprint is `fp`.
fn level_key(fp: u64, level: u32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (fp, level).hash(&mut h);
    h.finish()
}

/// The keys of the reduced levels just finer than `level` (never the
/// full picture), coarsest last. Each draw of a level counts them as
/// used too, a little before the level itself, so the levels a zoom in
/// goes to next stay while their memory is not needed: before, the
/// finer levels made on the way down were never drawn, went first, and
/// zooming in from level 4 to level 2 decoded the whole PNG again,
/// two seconds on a picture of 17,000 by 12,000 pixels (#5129). They
/// still go first when the budget needs their room. The two finer
/// levels hold 20 times the pixels of the drawn one, a small part of
/// the full picture, which is never kept this way.
fn nearby_finer(fp: u64, level: u32) -> Vec<u64> {
    (level.saturating_sub(NEARBY_LEVELS).max(1)..level)
        .map(|l| level_key(fp, l))
        .collect()
}

/// `decode_level` with the budget read once for the whole chain of
/// levels, so one picture reads the machine one time, not one time
/// per level.
fn decode_level_in(png: &[u8], level: u32, budget: usize) -> Option<Arc<Pixmap>> {
    let level = level.min(MAX_LEVEL);
    if level == 0 {
        return decode_in(png, budget);
    }
    let fp = fingerprint(png);
    cache().touch(&nearby_finer(fp, level));
    made_once(level_key(fp, level), budget, || {
        let above = decode_level_in(png, level - 1, budget)?;
        if above.width() <= 1 && above.height() <= 1 {
            return Some(above);
        }
        halve(&above).map(Arc::new)
    })
}

/// Options > Display > Sharpen pictures shown smaller (#4923): off at
/// first. On, a picture drawn from a reduced level on screen is lightly
/// sharpened, so small print and fine lines in it stay legible.
static SHARPEN_REDUCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn the light sharpening of reduced pictures on screen on or off.
pub fn set_sharpen_reduced(on: bool) {
    SHARPEN_REDUCED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether reduced pictures are sharpened on screen.
pub fn sharpen_reduced() -> bool {
    SHARPEN_REDUCED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Options > Display > Smooth pictures (#4989): on at first. Off, a
/// picture drawn larger than its pixels on screen shows each pixel as a
/// hard-edged square (no blending between neighbours), so the edges of
/// low-resolution artwork can be traced exactly. Exports keep smoothing.
static SMOOTH_BITMAPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Turn the smoothing of enlarged pictures on screen on or off.
pub fn set_smooth_bitmaps(on: bool) {
    SMOOTH_BITMAPS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether pictures drawn larger than their pixels are smoothed on screen.
pub fn smooth_bitmaps() -> bool {
    SMOOTH_BITMAPS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Options > Display > Fine picture resampling (#5924): off at first.
/// On, exports and other final renders (not the drawing window) draw a
/// picture shown smaller than its pixels from a copy resampled to the
/// size drawn with a Lanczos-3 filter, and an enlarged one with bicubic
/// smoothing, instead of the bilinear smoothing of the nearest reduced
/// level. Slower, sharper, with less shimmer in fine detail.
static FINE_RESAMPLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn the fine resampling of pictures in final renders on or off.
pub fn set_fine_resampling(on: bool) {
    FINE_RESAMPLING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether final renders resample pictures finely ([`set_fine_resampling`]).
pub fn fine_resampling() -> bool {
    FINE_RESAMPLING.load(std::sync::atomic::Ordering::Relaxed)
}

/// The largest side [`decode_resampled`] makes: a picture drawn larger
/// than this keeps the usual way.
const RESAMPLED_MAX_SIDE: u32 = 16384;

/// `level` of the picture `png` resampled to `w` x `h` pixels with
/// [`lanczos`], kept in the cache like the levels. `None` for a size of
/// nothing or past [`RESAMPLED_MAX_SIDE`], or a picture that does not
/// decode.
pub(crate) fn decode_resampled(png: &[u8], level: u32, w: u32, h: u32) -> Option<Arc<Pixmap>> {
    if w == 0 || h == 0 || w > RESAMPLED_MAX_SIDE || h > RESAMPLED_MAX_SIDE {
        return None;
    }
    let budget = budget();
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    (fingerprint(png), level.min(MAX_LEVEL), w, h, "lanczos").hash(&mut hs);
    made_once(hs.finish(), budget, || {
        let src = decode_level_in(png, level.min(MAX_LEVEL), budget)?;
        lanczos(&src, w, h).map(Arc::new)
    })
}

/// The Lanczos-3 kernel at `x`.
fn lanczos3(x: f64) -> f64 {
    let x = x.abs();
    if x < 1e-9 {
        1.0
    } else if x >= 3.0 {
        0.0
    } else {
        let px = std::f64::consts::PI * x;
        3.0 * px.sin() * (px / 3.0).sin() / (px * px)
    }
}

/// For each of `to` output samples along a side of `from` input
/// samples: the first input sample it reads and the weights of the
/// samples from there, which sum to one. Reducing, the kernel widens by
/// the ratio, so every input sample counts.
fn lanczos_taps(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = to as f64 / from as f64;
    let stretch = if scale < 1.0 { 1.0 / scale } else { 1.0 };
    let reach = 3.0 * stretch;
    (0..to)
        .map(|i| {
            let centre = (i as f64 + 0.5) / scale - 0.5;
            let first = (centre - reach).ceil().max(0.0) as usize;
            let last = ((centre + reach).floor() as isize).clamp(0, from as isize - 1) as usize;
            let first = first.min(last);
            let mut ws: Vec<f64> = (first..=last)
                .map(|j| lanczos3((j as f64 - centre) / stretch))
                .collect();
            let sum: f64 = ws.iter().sum();
            if sum.abs() > 1e-12 {
                ws.iter_mut().for_each(|w| *w /= sum);
            } else {
                ws.iter_mut().for_each(|w| *w = 0.0);
                let n = ws.len();
                ws[((centre.round().max(0.0) as usize).min(last) - first).min(n - 1)] = 1.0;
            }
            (first, ws.into_iter().map(|w| w as f32).collect())
        })
        .collect()
}

/// `src` resampled to `w` x `h` with a separable Lanczos-3 filter, on its
/// premultiplied pixels; the ringing the filter makes is clamped, each
/// colour kept within its alpha. `None` for a size of nothing.
pub(crate) fn lanczos(src: &Pixmap, w: u32, h: u32) -> Option<Pixmap> {
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || sw == 0 || sh == 0 {
        return None;
    }
    let from = src.data();
    // Across: sh rows of w samples.
    let across = lanczos_taps(sw, w);
    let mut mid = vec![0f32; w * sh * 4];
    for y in 0..sh {
        let row = &from[y * sw * 4..(y + 1) * sw * 4];
        for (x, (first, ws)) in across.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let at = (first + k) * 4;
                for c in 0..4 {
                    acc[c] += row[at + c] as f32 * wt;
                }
            }
            mid[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&acc);
        }
    }
    // Down: h rows of w samples.
    let down = lanczos_taps(sh, h);
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let to = out.data_mut();
    for (y, (first, ws)) in down.iter().enumerate() {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let at = ((first + k) * w + x) * 4;
                for c in 0..4 {
                    acc[c] += mid[at + c] * wt;
                }
            }
            let a = acc[3].round().clamp(0.0, 255.0);
            let px = &mut to[(y * w + x) * 4..(y * w + x) * 4 + 4];
            for c in 0..3 {
                px[c] = acc[c].round().clamp(0.0, a) as u8;
            }
            px[3] = a as u8;
        }
    }
    Some(out)
}

/// [`decode_level`] for the screen: a reduced level lightly sharpened
/// while [`sharpen_reduced`] is on (kept apart from the plain levels,
/// which the next levels are made from and exports draw).
pub(crate) fn decode_level_shown(png: &[u8], level: u32, screen: bool) -> Option<Arc<Pixmap>> {
    decode_level_sharpened(png, level, screen && sharpen_reduced())
}

/// [`decode_level_shown`] with the choice made.
fn decode_level_sharpened(png: &[u8], level: u32, sharpened: bool) -> Option<Arc<Pixmap>> {
    let level = level.min(MAX_LEVEL);
    if level == 0 || !sharpened {
        return decode_level(png, level);
    }
    let budget = budget();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (fingerprint(png), level, "sharpened").hash(&mut h);
    made_once(h.finish(), budget, || {
        let plain = decode_level_in(png, level, budget)?;
        Some(Arc::new(sharpen(&plain)))
    })
}

/// How much [`sharpen`] adds of a pixel's difference from its
/// neighbours.
const SHARPEN_AMOUNT: i32 = 3; // of 8

/// `src` lightly sharpened: each colour moved away from the mean of its
/// four neighbours by 3/8 of the difference (edge pixels use the
/// neighbours they have), colours kept within their alpha so the
/// premultiplied picture stays valid and no halo shows on a clear ground.
pub(crate) fn sharpen(src: &Pixmap) -> Pixmap {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let mut out = src.clone();
    let from = src.data();
    let to = out.data_mut();
    let at = |x: usize, y: usize, c: usize| from[(y * w + x) * 4 + c] as i32;
    for y in 0..h {
        for x in 0..w {
            let mut near = [(x, y); 4];
            let mut n = 0;
            if x > 0 {
                near[n] = (x - 1, y);
                n += 1;
            }
            if x + 1 < w {
                near[n] = (x + 1, y);
                n += 1;
            }
            if y > 0 {
                near[n] = (x, y - 1);
                n += 1;
            }
            if y + 1 < h {
                near[n] = (x, y + 1);
                n += 1;
            }
            if n == 0 {
                continue;
            }
            let o = (y * w + x) * 4;
            let mut px = [0i32; 4];
            for c in [3, 0, 1, 2] {
                let own = at(x, y, c);
                let sum: i32 = near[..n].iter().map(|&(a, b)| at(a, b, c)).sum();
                let d = own * n as i32 - sum;
                let v = own + (d * SHARPEN_AMOUNT) / (8 * n as i32);
                let top = if c == 3 { 255 } else { px[3] };
                px[c] = v.clamp(0, top);
            }
            for c in 0..4 {
                to[o + c] = px[c] as u8;
            }
        }
    }
    out
}

/// `src` at half its width and height (rounded up), each pixel the
/// average of the (up to) four beneath it. Premultiplied colours average
/// to premultiplied colours.
pub(crate) fn halve(src: &Pixmap) -> Option<Pixmap> {
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let (w, h) = (sw.div_ceil(2).max(1), sh.div_ceil(2).max(1));
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let from = src.data();
    let to = out.data_mut();
    for y in 0..h {
        let ys = [2 * y, (2 * y + 1).min(sh - 1)];
        for x in 0..w {
            let xs = [2 * x, (2 * x + 1).min(sw - 1)];
            let mut sum = [0u32; 4];
            for yy in ys {
                for xx in xs {
                    let i = (yy * sw + xx) * 4;
                    if let Some(px) = from.get(i..i + 4) {
                        for (s, v) in sum.iter_mut().zip(px) {
                            *s += *v as u32;
                        }
                    }
                }
            }
            let o = (y * w + x) * 4;
            if let Some(px) = to.get_mut(o..o + 4) {
                for (d, s) in px.iter_mut().zip(sum) {
                    *d = ((s + 2) / 4) as u8;
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
static DECODES: Mutex<Option<HashMap<u64, usize>>> = Mutex::new(None);

#[cfg(test)]
fn count_decode(key: u64) {
    if let Ok(mut d) = DECODES.lock() {
        *d.get_or_insert_with(HashMap::new).entry(key).or_default() += 1;
    }
}

/// How often the picture of `png` was decoded, for tests.
#[cfg(test)]
pub(crate) fn decodes_of(png: &[u8]) -> usize {
    DECODES
        .lock()
        .ok()
        .and_then(|d| d.as_ref()?.get(&fingerprint(png)).copied())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Lanczos copy of fine resampling (#5924): a flat colour stays
    /// that colour, and one-pixel stripes reduced to a third come out an
    /// even grey instead of the bands a sampled reduction leaves.
    #[test]
    fn lanczos_keeps_flat_colours_and_averages_fine_stripes() {
        let mut flat = Pixmap::new(30, 20).expect("pixmap");
        flat.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 255));
        let small = lanczos(&flat, 7, 5).expect("resampled");
        assert_eq!((small.width(), small.height()), (7, 5));
        for px in small.data().chunks(4) {
            assert_eq!(px, [200, 100, 50, 255]);
        }
        let mut stripes = Pixmap::new(90, 9).expect("pixmap");
        for (i, px) in stripes.data_mut().chunks_mut(4).enumerate() {
            let v = if (i % 90) % 2 == 0 { 255 } else { 0 };
            px.copy_from_slice(&[v, v, v, 255]);
        }
        let small = lanczos(&stripes, 30, 3).expect("resampled");
        // Away from the sides, every pixel is near the middle grey.
        for y in 0..3 {
            for x in 3..27 {
                let v = small.data()[(y * 30 + x) * 4];
                assert!((110..=145).contains(&v), "{x},{y}: {v}");
            }
        }
        // Enlarging keeps the colour within its alpha.
        let mut dot = Pixmap::new(3, 3).expect("pixmap");
        dot.data_mut()[16..20].copy_from_slice(&[128, 0, 0, 128]);
        let big = lanczos(&dot, 12, 12).expect("resampled");
        for px in big.data().chunks(4) {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3], "{px:?}");
        }
        assert!(lanczos(&dot, 0, 4).is_none());
    }

    fn rows_png(width: u32, height: u32, color: png::ColorType, animated: bool) -> Vec<u8> {
        let samples = (width * height) as usize * color.samples();
        let data: Vec<u8> = (0..samples).map(|i| (i * 47 + 11) as u8).collect();
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(color);
            if animated {
                encoder.set_animated(2, 0).expect("enable animation");
            }
            let mut writer = encoder.write_header().expect("PNG header");
            writer.write_image_data(&data).expect("PNG pixels");
            if animated {
                writer.write_image_data(&data).expect("second animation frame");
            }
        }
        bytes
    }

    #[test]
    fn row_decoding_matches_the_regular_png_decoder() {
        use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};

        for (width, height) in [(1, 5), (5, 1), (5, 7), (257, 3)] {
            for color in [Rgb, Grayscale, GrayscaleAlpha, Rgba] {
                let source = rows_png(width, height, color, false);
                let expected = Pixmap::decode_png(&source).expect("regular decode");
                let image = decode_png_for_cache(&source).expect("cache decode");
                assert_eq!(image.width(), expected.width());
                assert_eq!(image.height(), expected.height());
                assert_eq!(image.data(), expected.data(), "{color:?}, {width}x{height}");
            }
        }
    }

    #[test]
    fn rgb_png_transparency_keys_are_preserved() {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 3, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_trns(vec![0, 255, 0, 0, 0, 128]);
            let mut writer = encoder.write_header().expect("PNG header");
            writer
                .write_image_data(&[255, 0, 128, 255, 0, 127, 0, 255, 0])
                .expect("PNG pixels");
        }
        let image = decode_png_for_cache(&bytes).expect("cache decode");
        assert_eq!(
            image.data(),
            &[0, 0, 0, 0, 255, 0, 127, 255, 0, 255, 0, 255]
        );
        let expected = Pixmap::decode_png(&bytes).expect("regular decode");
        assert_eq!(image.data(), expected.data());
    }

    #[test]
    fn rgb_row_decoding_rejects_an_invalid_idat_checksum() {
        let mut source = rows_png(5, 7, png::ColorType::Rgb, false);
        let idat = source
            .windows(4)
            .position(|chunk| chunk == b"IDAT")
            .expect("IDAT");
        let len = u32::from_be_bytes(source[idat - 4..idat].try_into().expect("chunk length"));
        source[idat + 4 + len as usize] ^= 1;
        assert!(decode_png_for_cache(&source).is_none());
    }

    #[test]
    fn animated_pngs_keep_the_regular_path_and_truncated_rows_fail() {
        let source = rows_png(5, 7, png::ColorType::Rgb, true);
        let expected = Pixmap::decode_png(&source).expect("regular animation decode");
        let image = decode_png_for_cache(&source).expect("animation cache decode");
        assert_eq!(image.data(), expected.data());

        let mut truncated = rows_png(5, 7, png::ColorType::Rgb, false);
        let idat = truncated.windows(4).position(|chunk| chunk == b"IDAT").expect("IDAT");
        truncated.truncate(idat + 8);
        assert!(decode_png_for_cache(&truncated).is_none());
    }

    /// Held by tests that count decodes, taken whole by the one that
    /// empties the cache, so it never empties it under them.
    static CLEARING: std::sync::RwLock<()> = std::sync::RwLock::new(());

    /// #5513: the memory of the decoded pictures stayed taken after the
    /// last drawing closed; emptied, the cache holds none of them and the
    /// picture is decoded again when drawn next.
    #[test]
    fn emptied_the_cache_holds_no_picture() {
        let _all = CLEARING.write().unwrap_or_else(|e| e.into_inner());
        let a = png(24, 20, 211);
        let shown = decode(&a).expect("decoded");
        assert!(cache().map.contains_key(&fingerprint(&a)));
        clear();
        assert!(!cache().map.contains_key(&fingerprint(&a)));
        assert_eq!(cache().bytes, 0);
        // A picture still drawn keeps its own copy.
        assert_eq!(shown.width(), 24);
        let before = decodes_of(&a);
        decode(&a).expect("decoded again");
        assert_eq!(decodes_of(&a), before + 1);
    }

    fn png(w: u32, h: u32, shade: u8) -> Vec<u8> {
        let mut p = Pixmap::new(w, h).expect("pixmap");
        p.fill(tiny_skia::Color::from_rgba8(shade, 0, 0, 255));
        p.encode_png().expect("png")
    }

    /// #4524: a 32-bit program on a machine with plenty of memory
    /// sized its picture cache by the machine, not by its 4 GB of
    /// address space, and ran out of room; the address space caps every
    /// amount, and a 64-bit one changes nothing.
    #[test]
    fn the_budget_fits_the_address_space_of_the_program() {
        const GB: u64 = 1 << 30;
        // 32-bit on 32 GB of memory: 1.5 GB of address space left of 4.
        let (phys, commit, total) =
            windows_amounts(20 * GB, 40 * GB, 32 * GB, 3 * GB / 2, 4 * GB - 1);
        assert_eq!(phys as u64, 3 * GB / 2);
        assert_eq!(commit as u64, 3 * GB / 2);
        assert_eq!(total as u64, (4 * GB - 1).min(usize::MAX as u64));
        let cap = max_budget(total);
        assert!(budget_from(phys, commit, 0, cap) as u64 <= GB);
        // 64-bit: the machine's own amounts.
        let big = 128 << 40;
        let (phys, commit, total) = windows_amounts(20 * GB, 40 * GB, 32 * GB, big, big);
        assert_eq!(
            (phys as u64, commit as u64, total as u64),
            (
                (20 * GB).min(usize::MAX as u64),
                (40 * GB).min(usize::MAX as u64),
                (32 * GB).min(usize::MAX as u64)
            )
        );
    }

    /// #4292: pixels an importer offers with the PNG it wrote are the
    /// first decode, the very picture inflating the PNG gives.
    #[test]
    fn offered_pixels_are_the_decoded_picture() {
        let (w, h) = (7u32, 5u32);
        let mut p = Pixmap::new(w, h).expect("pixmap");
        for (i, px) in p.data_mut().chunks_exact_mut(4).enumerate() {
            let a = [0u8, 1, 37, 128, 200, 254, 255][i % 7];
            let c = |k: usize| ((i * 53 + k * 91) % 256) as u8;
            px.copy_from_slice(&[c(0).min(a), c(1).min(a), c(2).min(a), a]);
        }
        let png = tracedraw_core::SharedBytes::from(p.encode_png().expect("png"));
        let straight: Vec<u8> = p
            .pixels()
            .iter()
            .flat_map(|c| {
                let c = c.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        tracedraw_core::bytes::offer_pixels(&png, w, h, straight);
        let img = decode(&png).expect("decoded");
        assert_eq!(tracedraw_core::bytes::take_pixels(&png), None, "taken");
        let inflated = Pixmap::decode_png(&png).expect("png");
        assert_eq!(img.data(), inflated.data());
    }

    #[test]
    fn a_picture_is_decoded_once() {
        let a = png(4, 4, 10);
        let b = png(4, 4, 200);
        let first = decode(&a).expect("decoded");
        let again = decode(&a).expect("decoded");
        assert!(Arc::ptr_eq(&first, &again));
        let other = decode(&b).expect("decoded");
        assert!(!Arc::ptr_eq(&first, &other));
        assert_eq!(other.pixel(0, 0).map(|p| p.red()), Some(200));
        assert!(decode(b"not a png").is_none());
        assert!(decode(b"not a png").is_none());
        assert_ne!(fingerprint(&a), fingerprint(&b));
        assert_ne!(fingerprint(&[]), fingerprint(&[0]));
    }

    #[test]
    fn failed_decodes_have_their_own_bounded_cache() {
        let mut cache = Cache::default();
        let live = cache.slot(u64::MAX);
        let picture = cache.slot(u64::MAX - 1);
        assert!(picture.set(Pixmap::new(2, 2).map(Arc::new)).is_ok());
        cache.decoded(u64::MAX, &live, 64);
        cache.decoded(u64::MAX - 1, &picture, 64);

        let keep = cache.slot(0);
        assert!(keep.set(None).is_ok());
        cache.decoded(0, &keep, 64);
        for key in 1..FAILED_DECODES_KEPT as u64 {
            let slot = cache.slot(key);
            assert!(slot.set(None).is_ok());
            cache.decoded(key, &slot, 64);
        }
        assert!(Arc::ptr_eq(&keep, &cache.slot(0)));

        let key = FAILED_DECODES_KEPT as u64;
        let slot = cache.slot(key);
        assert!(slot.set(None).is_ok());
        cache.decoded(key, &slot, 64);

        assert_eq!(cache.failed.len(), FAILED_DECODES_KEPT);
        assert_eq!(cache.map.len(), 2);
        assert_eq!(cache.bytes, 16);
        assert!(Arc::ptr_eq(&keep, &cache.slot(0)));
        assert!(Arc::ptr_eq(&live, &cache.slot(u64::MAX)));
        assert!(Arc::ptr_eq(&picture, &cache.slot(u64::MAX - 1)));
        assert!(
            cache.slot(1).get().is_none(),
            "the least recent failure can retry"
        );
    }

    /// Two PNGs of one length whose bytes differ only between the
    /// sampled places (a pixel chunk edited in place, the chunks after
    /// it unchanged) have different fingerprints, at every level, and
    /// so are never drawn as each other (#5004).
    #[test]
    fn pngs_alike_where_sampled_have_different_keys() {
        const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let n = 32_000usize;
        let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8], crc: u32| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&crc.to_be_bytes());
        };
        let make = |byte: u8, crc: u32| {
            let mut png = SIGNATURE.to_vec();
            let mut first = vec![7u8; 584];
            first[484] = byte;
            chunk(&mut png, b"IDAT", &first, crc);
            let rest = vec![9u8; n - png.len() - 12];
            chunk(&mut png, b"tEXt", &rest, 0x1234_5678);
            assert_eq!(png.len(), n);
            png
        };
        let (a, b) = (make(1, 0xaaaa_aaaa), make(2, 0xbbbb_bbbb));
        assert_ne!(fingerprint(&a), fingerprint(&b));
        let key = |png: &[u8], level: u32| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (fingerprint(png), level).hash(&mut h);
            h.finish()
        };
        for level in 1..=MAX_LEVEL {
            assert_ne!(key(&a, level), key(&b, level));
        }
        // A broken chunk length ends the walk without reading past the end.
        let mut cut = a.clone();
        cut[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        let _ = fingerprint(&cut);
    }

    /// #5129: the finer levels a zoom in goes to stay while a coarser
    /// level is drawn, and other pictures made meanwhile go first; the
    /// full picture is never held this way.
    #[test]
    fn finer_levels_stay_while_a_coarser_one_is_drawn() {
        let mut c = Cache::default();
        let budget = 12_000;
        let put = |c: &mut Cache, key: u64, side: u32| {
            let slot = c.slot(key);
            let _ = slot.set(Pixmap::new(side, side).map(Arc::new));
            c.decoded(key, &slot, budget);
        };
        let fp = 0x5129;
        assert!(nearby_finer(fp, 1).is_empty(), "never the full picture");
        assert_eq!(nearby_finer(fp, 4), vec![level_key(fp, 2), level_key(fp, 3)]);
        // Made on the way down to level 4: level 1 is larger than the budget.
        for (level, side) in [(1, 64), (2, 32), (3, 16), (4, 8)] {
            put(&mut c, level_key(fp, level), side);
        }
        assert!(!c.map.contains_key(&level_key(fp, 1)));
        assert!(c.map.contains_key(&level_key(fp, 4)), "the drawn level stays");
        put(&mut c, 1, 32);
        for _ in 0..3 {
            c.touch(&nearby_finer(fp, 4));
            let _ = c.slot(level_key(fp, 4));
        }
        put(&mut c, 2, 32);
        assert!(c.bytes <= budget);
        assert!(!c.map.contains_key(&1), "the other picture went first");
        for level in 2..=4 {
            assert!(c.map.contains_key(&level_key(fp, level)), "level {level}");
        }
    }

    /// Threads asking for one picture at once share a single decode.
    #[test]
    fn threads_share_one_decode() {
        let _kept = CLEARING.read().unwrap_or_else(|e| e.into_inner());
        let a = png(64, 64, 77);
        let all: Vec<Arc<Pixmap>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..8).map(|_| sc.spawn(|| decode(&a))).collect();
            hs.into_iter()
                .filter_map(|h| h.join().ok().flatten())
                .collect()
        });
        assert_eq!(all.len(), 8);
        assert_eq!(decodes_of(&a), 1);
        assert!(all.iter().all(|p| Arc::ptr_eq(p, &all[0])));
    }

    /// #4923: sharpening is off at first and on screen only; on, a
    /// reduced picture's edges get steeper, flat areas and the colours'
    /// alpha stay valid.
    #[test]
    fn reduced_pictures_sharpen_only_when_asked() {
        // A grey bar on white, 64 wide, made of a 1-pixel stripe pattern
        // that reduces to an edge.
        let mut pm = Pixmap::new(16, 4).expect("pixmap");
        for (i, px) in pm.data_mut().chunks_mut(4).enumerate() {
            let x = i % 16;
            let v = if x < 8 { 255 } else { 60 };
            px.copy_from_slice(&[v, v, v, 255]);
        }
        let sharp = sharpen(&pm);
        let row = |p: &Pixmap, x: usize| p.data()[(16 + x) * 4];
        assert_eq!(row(&sharp, 2), 255, "flat stays");
        assert_eq!(row(&sharp, 12), 60, "flat stays");
        assert!(row(&sharp, 8) < 60 && row(&sharp, 7) == 255, "the edge steeper");
        // Premultiplied: no colour above its alpha.
        let mut half = Pixmap::new(4, 4).expect("pixmap");
        for (i, px) in half.data_mut().chunks_mut(4).enumerate() {
            let a = if i % 4 < 2 { 128 } else { 0 };
            px.copy_from_slice(&[a, a, a, a]);
        }
        for px in sharpen(&half).data().chunks(4) {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3], "{px:?}");
        }
        let png = png(64, 64, 200);
        assert!(!sharpen_reduced(), "off at first");
        let plain = decode_level_sharpened(&png, 1, false).expect("level");
        assert!(Arc::ptr_eq(&plain, &decode_level(&png, 1).expect("level")));
        let shown = decode_level_sharpened(&png, 1, true).expect("level");
        assert!(!Arc::ptr_eq(&shown, &plain), "sharpened apart");
        assert!(Arc::ptr_eq(&shown, &decode_level_sharpened(&png, 1, true).expect("level")), "kept");
        assert!(Arc::ptr_eq(&decode_level_shown(&png, 1, false).expect("level"), &plain), "exports draw the plain level");
    }

    /// Each level halves the sides (rounded up) and averages the pixels:
    /// a one-pixel checkerboard turns an even grey.
    #[test]
    fn reduced_levels_average_the_pixels() {
        let mut p = Pixmap::new(9, 4).expect("pixmap");
        for (i, px) in p.data_mut().chunks_mut(4).enumerate() {
            let (x, y) = (i % 9, i / 9);
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            px.copy_from_slice(&[v, v, v, 255]);
        }
        let png = p.encode_png().expect("png");
        let one = decode_level(&png, 1).expect("level 1");
        assert_eq!((one.width(), one.height()), (5, 2));
        let c = one.pixel(1, 1).expect("pixel");
        assert!((126..=129).contains(&c.red()), "{c:?}");
        assert_eq!(c.alpha(), 255);
        let deep = decode_level(&png, 40).expect("deepest");
        assert_eq!((deep.width(), deep.height()), (1, 1));
        assert!(Arc::ptr_eq(&one, &decode_level(&png, 1).expect("kept")));
        assert!(Arc::ptr_eq(
            &decode(&png).expect("decoded"),
            &decode_level(&png, 0).expect("level 0")
        ));
    }

    #[test]
    fn the_oldest_pictures_go_past_the_budget() {
        let mut c = Cache::default();
        let put = |c: &mut Cache, key, shade| {
            let slot = c.slot(key);
            let img = Pixmap::decode_png(&png(8, 8, shade)).expect("png");
            let _ = slot.set(Some(Arc::new(img)));
            c.decoded(key, &slot, 600);
        };
        let has = |c: &mut Cache, key| c.map.get(&key).is_some_and(|e| e.size > 0);
        // 256 bytes each, a budget of 600: two fit.
        put(&mut c, 1, 1);
        put(&mut c, 2, 2);
        c.slot(1); // 1 is now newer than 2
        put(&mut c, 3, 3);
        assert!(!has(&mut c, 2));
        assert!(has(&mut c, 1) && has(&mut c, 3));
        assert_eq!(c.bytes, 512);
        // Counted once however often it is reported.
        let slot = c.slot(3);
        c.decoded(3, &slot, 600);
        assert_eq!(c.bytes, 512);
        // Too large for the budget: not kept.
        let slot = c.slot(4);
        let _ = slot.set(Some(Arc::new(
            Pixmap::decode_png(&png(16, 16, 4)).expect("png"),
        )));
        c.decoded(4, &slot, 600);
        assert!(!c.map.contains_key(&4));
        assert_eq!(c.bytes, 512);
    }

    /// Half of the scarcer of the two free amounts, with the bytes the
    /// cache holds counted back in, clamped at both ends.
    #[test]
    fn the_budget_holds_half_the_free_memory() {
        let cap = max_budget(1 << 30); // 256 MiB on a 1 GiB machine
        assert_eq!(budget_from(200 << 20, 1000 << 20, 0, cap), 100 << 20);
        assert_eq!(budget_from(1000 << 20, 200 << 20, 0, cap), 100 << 20);
        // Bytes the cache holds already were free before they were
        // decoded: they are not punished.
        assert_eq!(budget_from(200 << 20, 200 << 20, 200 << 20, cap), 200 << 20);
        // Clamped at both ends.
        assert_eq!(budget_from(0, 0, 0, cap), MIN_BUDGET);
        // A nearly empty machine keeps the minimum: half of almost
        // nothing falls below it.
        assert_eq!(budget_from(2 << 20, 10 << 20, 0, cap), MIN_BUDGET);
        // The ceiling binds: free memory past a quarter of the machine
        // is left alone.
        assert_eq!(budget_from(usize::MAX, usize::MAX, 0, cap), cap);
    }

    /// The ceiling: a quarter of the memory of the machine, capped by
    /// the address space on a 32-bit process, never below the least a
    /// working cache needs.
    #[test]
    fn the_ceiling_is_a_quarter_of_the_machine() {
        assert_eq!(max_budget(1 << 30), 256 << 20);
        assert_eq!(max_budget(512 << 20), 128 << 20);
        // A small machine keeps the minimum a working cache needs.
        assert_eq!(max_budget(64 << 20), MIN_BUDGET);
        assert_eq!(max_budget(0), MIN_BUDGET);
        // The address space caps a 32-bit process as much as its
        // memory does.
        assert_eq!(max_budget(usize::MAX), usize::MAX / 4);
    }

    /// On this machine the budget stays sane: never below the minimum
    /// (the fixed default where free memory is not read is above it
    /// too).
    #[test]
    fn the_floating_budget_stays_sane() {
        let b = budget();
        assert!(b >= MIN_BUDGET, "{b}");
    }

    /// A picture that fits the whole budget is kept, even when it takes
    /// most of it: it used to be dropped at half the budget and decoded
    /// again on every draw, so a large picture on a small machine never
    /// stayed decoded. The oldest still go to make room.
    #[test]
    fn a_picture_up_to_the_budget_is_kept() {
        let mut c = Cache::default();
        let put = |c: &mut Cache, key, size: (u32, u32), shade| {
            let slot = c.slot(key);
            let img = Pixmap::decode_png(&png(size.0, size.1, shade)).expect("png");
            let _ = slot.set(Some(Arc::new(img)));
            c.decoded(key, &slot, 600);
        };
        let has = |c: &mut Cache, key| c.map.get(&key).is_some_and(|e| e.size > 0);
        // 256 bytes each, a budget of 600: both fit.
        put(&mut c, 1, (8, 8), 1);
        put(&mut c, 2, (8, 8), 2);
        assert_eq!(c.bytes, 512);
        // A 512-byte picture takes most of the budget: it is kept, and
        // the two older ones go to make room.
        put(&mut c, 3, (16, 8), 3);
        assert!(has(&mut c, 3));
        assert!(!has(&mut c, 1) && !has(&mut c, 2));
        assert_eq!(c.bytes, 512);
    }

    /// #4447: a picture larger than the whole budget is kept a moment
    /// after its use, so the next band or render takes it without
    /// decoding it again; unused for longer, it is let go.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_picture_past_the_budget_is_kept_a_moment() {
        if system_budget_recent().is_none() {
            return; // the free memory cannot be read here
        }
        let _kept = CLEARING.read().unwrap_or_else(|e| e.into_inner());
        let a = png(48, 40, 123);
        let first = decode_in(&a, 16).expect("decoded");
        let again = decode_in(&a, 16).expect("decoded");
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(decodes_of(&a), 1);
        std::thread::sleep(OVERSIZED_KEPT + std::time::Duration::from_millis(300));
        let later = decode_in(&a, 16).expect("decoded");
        assert_eq!(decodes_of(&a), 2, "let go after a moment unused");
        drop(later);
    }
}
