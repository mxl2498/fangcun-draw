//! Options > Tools > Zoom/Pan > Draw tiny text as lines (#4949): off at
//! first. On, plain text whose letters would be under 3 pixels tall on
//! screen is drawn as a faint strip per line instead of its glyphs, the
//! lines placed where the layout puts them. Exports, prints and text
//! of any other kind keep every glyph.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use tracedraw_core::document::{text_layout_shift, text_outline, ParagraphStyle, Shape, ShapeKind};
use tracedraw_core::geometry::{Affine, BezPath, Rect, Shape as _};
use tracedraw_core::document::LineStyle;
use tracedraw_core::{Color, Fill};

static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn the tiny text strips on or off.
pub fn set_tiny_text_strips(on: bool) {
    ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    /// On for renders on this thread only, whatever the option says.
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether tiny text is drawn as strips on screen.
pub fn tiny_text_strips() -> bool {
    ON.load(std::sync::atomic::Ordering::Relaxed) || HERE.with(|h| h.get())
}

/// `f` with the strips on for renders on this thread only (a render on
/// one thread, for the tests).
pub fn with_tiny_text_strips_here<T>(f: impl FnOnce() -> T) -> T {
    HERE.with(|h| h.set(true));
    let out = f();
    HERE.with(|h| h.set(false));
    out
}

/// Letters whose line is shorter than this on screen (pixels, ascent
/// plus descent) are drawn as strips.
pub(crate) const STRIP_BELOW_PX: f64 = 3.0;

/// How strong a strip is against the text's colour.
pub(crate) const STRIP_OPACITY: f32 = 0.45;

/// The strips kept, by text: the lines of each laid out once.
const KEPT: usize = 32_768;

/// A strip set: the strips in the text's local space and the height of
/// its tallest line.
#[derive(Debug)]
pub(crate) struct Strips {
    pub path: BezPath,
    pub line: f64,
}

static CACHE: Mutex<Option<HashMap<u64, Arc<Strips>>>> = Mutex::new(None);

/// Forget every kept text strip (when the last drawing closes, #5513).
pub(crate) fn clear() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The colour of `shape` when it is plain text the strips can stand for:
/// one solid fill, no outline, no effects of any kind, default paragraph
/// formatting and plain characters.
pub(crate) fn plain_text_color(shape: &Shape) -> Option<Color> {
    let ShapeKind::Text {
        spans,
        para,
        on_path: None,
        ..
    } = &shape.kind
    else {
        return None;
    };
    let Fill::Solid(c) = shape.fill else {
        return None;
    };
    let plain_shape = shape.stroke.is_none()
        && shape.effects.is_empty()
        && shape.extra_fills.is_empty()
        && shape.extra_strokes.is_empty()
        && shape.shadow.is_none()
        && shape.opacity >= 1.0
        && shape.opacity_mask.is_none()
        && shape.group_look.is_none()
        && shape.fill_looks.is_none()
        && shape.raster_fx.is_none()
        && *para == ParagraphStyle::default();
    let plain_spans = !spans.is_empty()
        && spans.iter().all(|s| {
            s.fill.is_none()
                && s.background.is_none()
                && s.outline.is_none()
                && s.underline == LineStyle::None
                && s.strikethrough == LineStyle::None
                && s.angle_deg == 0.0
                && s.baseline_shift_pt == 0.0
                && s.offset_x_pct == 0.0
        });
    (plain_shape && plain_spans).then_some(c)
}

/// What the strips of a text depend on.
fn key_of(kind: &ShapeKind) -> Option<u64> {
    let ShapeKind::Text {
        spans,
        origin,
        frame,
        align,
        ..
    } = kind
    else {
        return None;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    origin.x.to_bits().hash(&mut h);
    origin.y.to_bits().hash(&mut h);
    frame.map(|f| (f.width.to_bits(), f.height.to_bits())).hash(&mut h);
    std::mem::discriminant(align).hash(&mut h);
    format!("{align:?}").hash(&mut h);
    for s in spans {
        s.text.hash(&mut h);
        s.font_family.hash(&mut h);
        s.size_pt.to_bits().hash(&mut h);
        s.bold.hash(&mut h);
        s.italic.hash(&mut h);
        s.all_caps.hash(&mut h);
        s.tracking_pct.to_bits().hash(&mut h);
        s.width_pct.to_bits().hash(&mut h);
        format!("{:?}{:?}{:?}", s.position, s.features, s.variations).hash(&mut h);
    }
    Some(h.finish())
}

/// The strips of the plain text `kind`, one per stretch of each line
/// inside its frame, from the baseline to a little over half the
/// ascent (where lower case letters are), in the text's local space.
/// `None` without a text engine.
pub(crate) fn strips(kind: &ShapeKind) -> Option<Arc<Strips>> {
    let key = key_of(kind)?;
    if let Some(hit) = CACHE
        .lock()
        .ok()
        .and_then(|c| c.as_ref().and_then(|m| m.get(&key).cloned()))
    {
        return Some(hit);
    }
    let ShapeKind::Text {
        spans,
        origin,
        frame,
        align,
        para,
        ..
    } = kind
    else {
        return None;
    };
    let lines = text_outline::lines(&text_outline::TextRequest {
        spans,
        frame: *frame,
        align: *align,
        para,
        on_path: None,
    })?;
    let to_local = text_layout_shift(*origin, *frame, false, false);
    let mut path = BezPath::new();
    let mut tallest: f64 = 0.0;
    let mut stretches = Vec::new();
    let chars: Vec<char> = spans.iter().flat_map(|s| s.text.chars()).collect();
    for line in &lines {
        if let Some(f) = frame {
            // Lines past the frame (overflow) are not drawn.
            let past = if para.columns_left_to_right() {
                line.baseline + line.ascent - line.descent > f.height + 1e-6
            } else {
                line.baseline < -f.height - 1e-6
            };
            if past {
                break;
            }
        }
        tallest = tallest.max(line.ascent + line.descent.abs());
        // The characters drawn: trailing spaces and breaks left out.
        let mut end = line.end_char;
        while end > line.start_char && chars.get(end - 1).is_some_and(|c| c.is_whitespace()) {
            end -= 1;
        }
        if end <= line.start_char {
            continue;
        }
        line.stretches(line.start_char, end, &mut stretches);
        for &(x0, x1) in &stretches {
            let r = Rect::new(x0, line.baseline, x1, line.baseline + line.ascent * 0.55);
            path.extend((to_local * r.to_path(0.01)).elements().iter().copied());
        }
    }
    let made = Arc::new(Strips { path, line: tallest });
    if let Ok(mut c) = CACHE.lock() {
        let m = c.get_or_insert_with(HashMap::new);
        if m.len() >= KEPT {
            m.clear();
        }
        m.insert(key, made.clone());
    }
    Some(made)
}

/// How tall `local` lengths are on screen through `t`, when `t` keeps
/// lines level (no turn, no slant); `None` otherwise.
pub(crate) fn level_scale(t: Affine) -> Option<f64> {
    let [a, b, c, d, _, _] = t.as_coeffs();
    let level = b.abs() < 1e-9 * a.abs().max(1.0) && c.abs() < 1e-9 * d.abs().max(1.0);
    level.then_some(d.abs())
}
