//! The image editing mode's undo and redo steps (Bitmaps > Edit Inside).
//!
//! Each step is the whole picture (its layers, masks and selection) as it
//! was before a change. Only the step nearest the picture is kept whole:
//! the others keep just the squares of pixels that differ from the step
//! after them, so a brush stroke on a big photo with several layers costs
//! the few squares it touched instead of every layer again. Going back a
//! step puts the squares into a copy of the newer picture.
//!
//! Each step also keeps the name of the change it was taken before, for
//! the History panel.

use crate::pixel_edit::PixelImage;
use image::{GrayImage, RgbaImage};

/// The side of the squares compared, pixels.
const TILE: u32 = 64;

/// About this much memory for the steps: less on a phone or tablet and
/// in the browser, where 600 MB of steps left too little for Finish and
/// the program was closed (#4427).
const HISTORY_BYTES: usize = if cfg!(any(target_os = "android", target_os = "ios", target_arch = "wasm32")) {
    160 * 1024 * 1024
} else {
    600 * 1024 * 1024
};

/// The fewest steps kept, however big the picture: one on a phone or
/// tablet, three elsewhere.
const MIN_STEPS: usize = if cfg!(any(target_os = "android", target_os = "ios", target_arch = "wasm32")) {
    1
} else {
    3
};

/// The most steps kept.
const MAX_STEPS: usize = 200;

/// The pixels of one picture, mask or selection, taken out of a state.
#[derive(Debug, Clone, PartialEq)]
struct Raw {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

/// One buffer of an older state, told against the same buffer of the
/// state after it.
#[derive(Debug, Clone)]
enum Part {
    /// The older state had none.
    Absent,
    /// Just the same.
    Same,
    /// The same size: the squares that differ (their left, top, width,
    /// height and the older pixels, row after row).
    Tiles(Vec<(u32, u32, u32, u32, Vec<u8>)>),
    /// Another size, or most of it changed: all of it.
    Whole(Raw),
}

impl Part {
    fn bytes(&self) -> usize {
        match self {
            Part::Absent | Part::Same => 0,
            Part::Tiles(t) => t.iter().map(|t| t.4.len() + 16).sum(),
            Part::Whole(r) => r.data.len(),
        }
    }
}

/// A state kept as its differences from the state after it.
#[derive(Debug, Clone)]
struct Delta {
    /// Everything but the pixels (names, opacity, merge modes, styles,
    /// texts, the layer in use, the origin).
    meta: PixelImage,
    parts: Vec<Part>,
}

#[derive(Debug, Clone)]
enum Step {
    Full(PixelImage),
    Delta(Delta),
}

impl Step {
    fn bytes(&self) -> usize {
        match self {
            Step::Full(p) => p.bytes(),
            Step::Delta(d) => d.parts.iter().map(Part::bytes).sum::<usize>() + 256,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    step: Step,
    /// The change made after this state (undo) or the change that makes
    /// it again (redo).
    label: String,
}

/// The picture's undo and redo steps, kept within a memory budget.
#[derive(Default)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// Older steps went to keep within the budget.
    dropped: bool,
}

/// How many buffers a state has: the layer in use and the selection,
/// then each layer's pixels and mask.
fn take_bufs(pi: &mut PixelImage) -> Vec<Option<Raw>> {
    fn rgba(img: &mut RgbaImage) -> Option<Raw> {
        let (w, h) = img.dimensions();
        let data = std::mem::replace(img, RgbaImage::new(0, 0)).into_raw();
        Some(Raw { w, h, data })
    }
    fn gray(img: &mut Option<GrayImage>) -> Option<Raw> {
        img.take().map(|g| {
            let (w, h) = g.dimensions();
            Raw { w, h, data: g.into_raw() }
        })
    }
    let mut out = vec![rgba(&mut pi.img), gray(&mut pi.sel)];
    for l in &mut pi.layers {
        out.push(rgba(&mut l.img));
        out.push(gray(&mut l.mask));
    }
    out
}

fn put_bufs(pi: &mut PixelImage, bufs: Vec<Option<Raw>>) {
    let mut it = bufs.into_iter();
    let rgba = |r: Option<Raw>| {
        r.and_then(|r| RgbaImage::from_raw(r.w, r.h, r.data))
            .unwrap_or_else(|| RgbaImage::new(0, 0))
    };
    let gray = |r: Option<Raw>| r.and_then(|r| GrayImage::from_raw(r.w, r.h, r.data));
    pi.img = rgba(it.next().flatten());
    pi.sel = gray(it.next().flatten());
    for l in &mut pi.layers {
        l.img = rgba(it.next().flatten());
        l.mask = gray(it.next().flatten());
    }
}

/// The buffers of a state, borrowed, in the order of [`take_bufs`].
fn views(pi: &PixelImage) -> Vec<Option<View<'_>>> {
    fn rgba(i: &RgbaImage) -> Option<View<'_>> {
        Some(View { w: i.width(), h: i.height(), data: i.as_raw() })
    }
    let mut out = vec![
        rgba(&pi.img),
        pi.sel.as_ref().map(|g| View { w: g.width(), h: g.height(), data: g.as_raw() }),
    ];
    for l in &pi.layers {
        out.push(rgba(&l.img));
        out.push(l.mask.as_ref().map(|g| View { w: g.width(), h: g.height(), data: g.as_raw() }));
    }
    out
}

struct View<'a> {
    w: u32,
    h: u32,
    data: &'a [u8],
}

/// The bytes per pixel of buffer `i`.
fn bpp(i: usize) -> usize {
    if i % 2 == 0 {
        4
    } else {
        1
    }
}

/// `old` told against `new` (same size): the squares that differ, or all
/// of it when most did.
fn diff(old: Raw, new: &View, bpp: usize) -> Part {
    if old.data == new.data[..] {
        return Part::Same;
    }
    let row = old.w as usize * bpp;
    let mut tiles = Vec::new();
    let mut kept = 0usize;
    for ty in (0..old.h).step_by(TILE as usize) {
        let th = TILE.min(old.h - ty);
        for tx in (0..old.w).step_by(TILE as usize) {
            let tw = TILE.min(old.w - tx);
            let (a, b) = (tx as usize * bpp, (tx + tw) as usize * bpp);
            let differs = (ty..ty + th).any(|y| {
                let s = y as usize * row;
                old.data[s + a..s + b] != new.data[s + a..s + b]
            });
            if differs {
                let mut px = Vec::with_capacity((b - a) * th as usize);
                for y in ty..ty + th {
                    let s = y as usize * row;
                    px.extend_from_slice(&old.data[s + a..s + b]);
                }
                kept += px.len();
                tiles.push((tx, ty, tw, th, px));
            }
        }
    }
    if kept * 10 > old.data.len() * 7 {
        Part::Whole(old)
    } else {
        Part::Tiles(tiles)
    }
}

/// `old` kept as its differences from `new`; whole when the layers were
/// added or taken away.
fn delta(mut old: PixelImage, new: &PixelImage) -> Step {
    if old.layers.len() != new.layers.len() {
        return Step::Full(old);
    }
    let olds = take_bufs(&mut old);
    let news = views(new);
    let parts = olds
        .into_iter()
        .zip(news.iter())
        .enumerate()
        .map(|(i, (o, n))| match (o, n) {
            (None, _) => Part::Absent,
            (Some(o), Some(n)) if o.w == n.w && o.h == n.h => diff(o, n, bpp(i)),
            (Some(o), _) => Part::Whole(o),
        })
        .collect();
    Step::Delta(Delta { meta: old, parts })
}

/// The older state from its differences and the state after it.
fn rebuild(d: Delta, mut newer: PixelImage) -> PixelImage {
    let news = take_bufs(&mut newer);
    let mut meta = d.meta;
    let bufs = d
        .parts
        .into_iter()
        .zip(news)
        .enumerate()
        .map(|(i, (p, n))| match p {
            Part::Absent => None,
            Part::Same => n,
            Part::Whole(r) => Some(r),
            Part::Tiles(tiles) => n.map(|mut n| {
                let row = n.w as usize * bpp(i);
                for (tx, ty, tw, _th, px) in tiles {
                    let (a, len) = (tx as usize * bpp(i), tw as usize * bpp(i));
                    for (k, chunk) in px.chunks_exact(len).enumerate() {
                        let s = (ty as usize + k) * row + a;
                        n.data[s..s + len].copy_from_slice(chunk);
                    }
                }
                n
            }),
        })
        .collect();
    put_bufs(&mut meta, bufs);
    meta
}

/// Keep the top of a stack whole and the one under it as differences
/// from it.
fn push_on(stack: &mut Vec<Entry>, state: PixelImage, label: String) {
    if let Some(top) = stack.last_mut() {
        if let Step::Full(_) = top.step {
            let Step::Full(old) = std::mem::replace(&mut top.step, Step::Full(PixelImage::new(RgbaImage::new(0, 0)))) else {
                unreachable!()
            };
            top.step = delta(old, &state);
        }
    }
    stack.push(Entry {
        step: Step::Full(state),
        label,
    });
}

/// Take the top of a stack, whole, and make the next one whole.
fn pop_from(stack: &mut Vec<Entry>) -> Option<(PixelImage, String)> {
    let top = stack.pop()?;
    let Step::Full(state) = top.step else {
        unreachable!("the top step is kept whole")
    };
    if let Some(next) = stack.last_mut() {
        if let Step::Delta(_) = next.step {
            let Step::Delta(d) = std::mem::replace(&mut next.step, Step::Full(PixelImage::new(RgbaImage::new(0, 0)))) else {
                unreachable!()
            };
            next.step = Step::Full(rebuild(d, state.clone()));
        }
    }
    Some((state, top.label))
}

impl History {
    /// Remember `state` before it is changed.
    pub fn push(&mut self, state: &PixelImage) {
        self.push_named(state, String::new());
    }

    /// Remember `state` before the change named `label`.
    pub fn push_named(&mut self, state: &PixelImage, label: impl Into<String>) {
        push_on(&mut self.undo, state.clone(), label.into());
        self.redo.clear();
        self.trim();
    }

    /// The oldest steps go while the steps take more than the budget.
    fn trim(&mut self) {
        let mut total: usize = self.undo.iter().map(|e| e.step.bytes()).sum();
        while self.undo.len() > MAX_STEPS || (total > HISTORY_BYTES && self.undo.len() > MIN_STEPS) {
            total -= self.undo.remove(0).step.bytes();
            self.dropped = true;
        }
    }

    pub fn undo(&mut self, now: &mut PixelImage) -> bool {
        match pop_from(&mut self.undo) {
            Some((prev, label)) => {
                let cur = std::mem::replace(now, prev);
                push_on(&mut self.redo, cur, label);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self, now: &mut PixelImage) -> bool {
        match pop_from(&mut self.redo) {
            Some((next, label)) => {
                let cur = std::mem::replace(now, next);
                push_on(&mut self.undo, cur, label);
                self.trim();
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The names of the changes made (oldest first) and of those undone
    /// (the next to redo first), for the History panel.
    pub fn labels(&self) -> (Vec<&str>, Vec<&str>) {
        (
            self.undo.iter().map(|e| e.label.as_str()).collect(),
            self.redo.iter().rev().map(|e| e.label.as_str()).collect(),
        )
    }

    /// Whether older steps went to keep within the budget.
    pub fn dropped(&self) -> bool {
        self.dropped
    }

    /// The picture as it was before the last change, while it is kept
    /// whole (always, unless no change was made).
    pub fn top(&self) -> Option<&PixelImage> {
        match &self.undo.last()?.step {
            Step::Full(p) => Some(p),
            Step::Delta(_) => None,
        }
    }

    /// The memory the steps take, bytes.
    pub fn bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|e| e.step.bytes()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_edit::PixelLayer;
    use image::Rgba;

    fn picture(w: u32, h: u32, v: u8) -> PixelImage {
        PixelImage::new(RgbaImage::from_pixel(w, h, Rgba([v, v, v, 255])))
    }

    #[test]
    fn a_small_change_keeps_only_its_squares() {
        let mut h = History::default();
        let mut pi = picture(640, 480, 10);
        for k in 0..5u32 {
            h.push_named(&pi, format!("dab {k}"));
            pi.img.put_pixel(10 + k * 100, 10, Rgba([255, 0, 0, 255]));
        }
        // One whole picture and four steps of one square each.
        let whole = 640 * 480 * 4;
        assert!(h.bytes() < whole + 4 * (64 * 64 * 4 + 512), "{}", h.bytes());
        let (done, undone) = h.labels();
        assert_eq!(done, vec!["dab 0", "dab 1", "dab 2", "dab 3", "dab 4"]);
        assert!(undone.is_empty());
    }

    #[test]
    fn undo_and_redo_give_back_each_state_exactly() {
        let mut h = History::default();
        let mut pi = picture(130, 70, 0);
        let mut states = vec![pi.clone()];
        for k in 0..6u32 {
            h.push(&pi);
            match k {
                2 => {
                    // A layer added and a mask: other sizes of buffers.
                    pi.layers.push(PixelLayer::new("two"));
                    pi.layers[0].mask = Some(GrayImage::from_pixel(130, 70, image::Luma([200])));
                }
                3 => pi.sel = Some(GrayImage::from_pixel(130, 70, image::Luma([255]))),
                4 => pi.img = RgbaImage::from_pixel(60, 40, Rgba([9, 9, 9, 9])),
                _ => {
                    for x in 0..30 {
                        pi.img.put_pixel(x + k * 5, 5 + k, Rgba([k as u8 * 40, 1, 2, 255]));
                    }
                }
            }
            states.push(pi.clone());
        }
        for want in states.iter().rev().skip(1) {
            assert!(h.undo(&mut pi));
            assert_eq!(&pi, want);
        }
        assert!(!h.undo(&mut pi));
        for want in states.iter().skip(1) {
            assert!(h.redo(&mut pi));
            assert_eq!(&pi, want);
        }
        assert!(!h.redo(&mut pi));
        // Back half way, then a new change drops the redo steps.
        assert!(h.undo(&mut pi));
        assert!(h.undo(&mut pi));
        assert_eq!(pi, states[4]);
        h.push(&pi);
        assert!(!h.can_redo());
        assert!(h.undo(&mut pi));
        assert_eq!(pi, states[4]);
        assert!(h.undo(&mut pi));
        assert_eq!(pi, states[3]);
    }

    #[test]
    fn the_labels_follow_undo_and_redo() {
        let mut h = History::default();
        let mut pi = picture(8, 8, 0);
        for name in ["a", "b", "c"] {
            h.push_named(&pi, name);
            pi.img.put_pixel(1, 1, Rgba([name.as_bytes()[0], 0, 0, 255]));
        }
        h.undo(&mut pi);
        assert_eq!(h.labels(), (vec!["a", "b"], vec!["c"]));
        h.undo(&mut pi);
        assert_eq!(h.labels(), (vec!["a"], vec!["b", "c"]));
        h.redo(&mut pi);
        assert_eq!(h.labels(), (vec!["a", "b"], vec!["c"]));
    }
}
