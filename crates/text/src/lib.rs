//! Text engine: finds system fonts, shapes runs with rustybuzz (OpenType
//! features, kerning) and lays paragraphs out with wrapping, alignment,
//! justification, leading, indents, tabs, bullets, drop caps, columns,
//! hyphenation and text on a path. The result is a path in millimetres,
//! so text is plain vectors for the renderer and for "convert to curves".
//!
//! Coordinates: baseline of the first line at y = 0 for artistic text; the
//! top of the frame at y = 0 for paragraph text. Y is up, as everywhere.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, RwLockReadGuard};
use tracedraw_core::{
    document::{
        text_outline::TextRequest, DocumentFont, LineStyle, ParagraphStyle, PathTextOrientation,
        PathTextVertical, TabKind, TabStop, TextAlign, TextOnPath, TextSpan, VerticalAlign,
        DEFAULT_TAB_STEP,
    },
    geometry::{Affine, BezPath, Point, Rect, Shape as _, Size},
    text_flow::{free_segments, WrapRegion},
};

pub mod catalog;
pub mod hyphen;
mod embolden;
#[cfg(any(windows, all(test, not(target_arch = "wasm32"))))]
mod installed;
mod kashida;
mod legacy_cmap;
mod system_drawn;
pub mod traits;
pub mod type1;

/// Points to millimetres.
pub const PT_MM: f64 = 25.4 / 72.0;

/// An OpenType tag's four bytes, padded with spaces ("sups", "ss1 ").
fn tag_bytes(tag: &str) -> [u8; 4] {
    let mut out = *b"    ";
    for (o, b) in out.iter_mut().zip(tag.bytes()) {
        *o = b;
    }
    out
}

use tracedraw_core::document::text_outline::{GlyphLayout, PlacedGlyph};

/// A face's font file as it is read, and the face's index in it.
type FaceData = (Arc<Vec<u8>>, u32);

pub struct FontSystem {
    /// Installed fonts, then the fonts documents brought (see
    /// [`FontSystem::add_document_fonts`]).
    db: RwLock<fontdb::Database>,
    faces: Mutex<HashMap<fontdb::ID, FaceData>>,
    families: RwLock<Vec<String>>,
    /// Families that came with documents, sorted.
    document_families: RwLock<Vec<String>>,
    /// The fonts documents brought that were loaded, with the families
    /// each added.
    carried: RwLock<Vec<(Vec<String>, DocumentFont)>>,
    /// The outlines kept, in shards by key so that render threads
    /// reading them do not wait on one another (#4943).
    cache: [RwLock<OutlineShard>; OUTLINE_SHARDS],
    /// The outline points held in all of `cache`.
    cached_points: AtomicUsize,
    /// The texts laid out last, by [`FontSystem::cache_key`], newest
    /// last: the caret, the marks of non-printing characters and the
    /// outline of a text being typed share one layout (#4172). Each
    /// entry is filled once: a second thread asking for the same text
    /// while the first lays it out waits for that layout instead of
    /// making its own (#6082).
    laid: Mutex<std::collections::VecDeque<(TextKey, LaidCell)>>,
    /// Texts shaped lately, by [`FontSystem::shaping_key`].
    shaped: Mutex<ShapedCache>,
    /// Glyph outlines as the font gives them, in font units (#4946).
    raw_glyphs: [Mutex<RawGlyphShard>; GLYPH_SHARDS],
    /// Families the application can fetch when text asks for them (the
    /// browser build's font folder), sorted; see
    /// [`FontSystem::offer_families`].
    offered: RwLock<Vec<String>>,
    /// Offered families text asked for and the application has not taken
    /// yet, then every family ever asked for (each is asked for once).
    requests: Mutex<(Vec<String>, Vec<String>)>,
    /// The face drawing a letter the span's own face lacks, by letter and
    /// style (`None`: no face has it).
    fallbacks: Mutex<HashMap<(char, bool, bool), Option<fontdb::ID>>>,
    /// The general stand-in for a missing family by style (see
    /// [`FontSystem::text_face`]).
    text_faces: Mutex<HashMap<(bool, bool), Option<fontdb::ID>>>,
    /// Counts the times fonts were added, so views drawn with stand-ins
    /// know to draw again.
    generation: AtomicU64,
    /// Family names fonts give as their legacy family (name ID 1, "Arial
    /// Narrow", "Arial Black", "Segoe UI Semibold") where fontdb lists the
    /// typographic family ("Arial"), with their faces: drawings name fonts
    /// that way.
    legacy: RwLock<HashMap<String, Vec<fontdb::ID>>>,
    /// Stand-ins chosen by the user for families that are not installed
    /// (the Missing Fonts dialog, this session only, #936): tried before
    /// [`substitutes`].
    chosen: RwLock<HashMap<String, String>>,
    /// The folders the user added to the font libraries (the Font
    /// Manager): a font file under one of them counts as in that folder,
    /// not in the subfolder it lies in (#867). See [`FontSystem::folder_of`].
    roots: RwLock<Vec<std::path::PathBuf>>,
    /// Faces loaded from memory under a name the application keeps them
    /// by (the fonts a browser stores for TraceDraw, #1400), which the
    /// catalog lists as their path and [`FontSystem::uninstall_path`]
    /// takes out. See [`FontSystem::install_named`].
    named: RwLock<Vec<(fontdb::ID, std::path::PathBuf)>>,
}

/// Register this engine as the core's text outliner (call once at startup).
pub fn install() {
    tracedraw_core::document::text_outline::set_shared(|req| fonts().outline_cached(req));
    tracedraw_core::document::text_outline::set_bounds(|req| fonts().bounds_cached(req));
    tracedraw_core::document::text_outline::set_prepared(
        |req, tab_step| FontSystem::key_of(req, true, tab_step),
        |req, key| fonts().cached_keyed(req, key).0.as_ref().clone(),
        |req, key| fonts().measured_keyed(req, key).0,
    );
    tracedraw_core::document::text_outline::set_glyphs(|req| fonts().glyph_layout(req));
    tracedraw_core::document::text_outline::set_glyph_indices(|req| {
        fonts().resolve_glyph_indices(req)
    });
    tracedraw_core::document::text_outline::set_lines(|req| {
        // The layout the caret and the outline share (#4172), not one
        // made anew for every line asked for (#6065).
        let layout = fonts().layout_shared(req);
        // Lines past what fits the frame flow on (to a linked frame);
        // only those inside it are reported.
        layout
            .lines
            .iter()
            .filter(|l| l.start_char < layout.fitted_chars || layout.fitted_chars == 0)
            .map(|l| tracedraw_core::document::text_outline::Line {
                start_char: l.start_char,
                end_char: l.end_char,
                // The left end, the end of right-to-left text too.
                x: l.x_range().0,
                baseline: l.baseline,
                ascent: l.ascent,
                descent: l.descent,
                edges: l.edges.clone(),
                starts: l.starts.clone(),
                ends: l.ends.clone(),
                col_x: l.col_x,
            })
            .collect()
    });
}

/// One text's shared layout, made once (see `FontSystem::laid`).
type LaidCell = Arc<std::sync::OnceLock<Arc<TextLayout>>>;

/// A cached text outline, its box (`None` for an empty outline) and
/// whether the text overflows its frame.
type CachedOutline = (Arc<BezPath>, Option<Rect>, bool);

/// What a text's box and overflow come to without its outline (#4944).
type Measure = (Option<Rect>, bool);

/// The key of a text in the caches: a hash of everything its layout
/// depends on (see [`FontSystem::cache_key`]), two 64-bit hashes side by
/// side.
type TextKey = u128;

/// How many shards the outline cache has.
const OUTLINE_SHARDS: usize = 16;

/// One shard of the outline cache: outlines kept for drawing, and the
/// boxes and overflow of texts only measured (#4944).
#[derive(Default)]
struct OutlineShard {
    outlines: HashMap<TextKey, CachedOutline>,
    measures: HashMap<TextKey, Measure>,
}

/// How many texts' boxes and overflow [`FontSystem::measured`] keeps
/// beside the outlines (a box and a flag each).
const MEASURES_KEPT: usize = 200_000;

/// The shaped texts kept, evicted in the order they came, by the bytes
/// their glyphs take (#4944).
#[derive(Default)]
struct ShapedCache {
    map: HashMap<TextKey, (Arc<Shaped>, usize)>,
    order: std::collections::VecDeque<TextKey>,
    bytes: usize,
}

impl ShapedCache {
    fn get(&self, key: &TextKey) -> Option<&Arc<Shaped>> {
        self.map.get(key).map(|(s, _)| s)
    }

    fn contains_key(&self, key: &TextKey) -> bool {
        self.map.contains_key(key)
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.bytes = 0;
    }

    /// Keep `shaped` (taking `bytes`), letting the oldest go until it
    /// fits [`SHAPED_BYTES`]; a text larger than that is not kept.
    fn insert(&mut self, key: TextKey, shaped: Arc<Shaped>, bytes: usize) {
        if bytes > SHAPED_BYTES || self.map.contains_key(&key) {
            return;
        }
        while self.bytes + bytes > SHAPED_BYTES {
            let Some(old) = self.order.pop_front() else { break };
            if let Some((_, b)) = self.map.remove(&old) {
                self.bytes -= b;
            }
        }
        self.bytes += bytes;
        self.order.push_back(key);
        self.map.insert(key, (shaped, bytes));
    }
}

/// How many shards the glyph outline cache has.
const GLYPH_SHARDS: usize = 16;

/// How many glyph outlines each shard of the glyph cache keeps.
const GLYPHS_KEPT_PER_SHARD: usize = 8_192;

/// One step of a glyph outline as the font gives it, in font units.
#[derive(Clone, Copy)]
enum RawEl {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Curve(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A glyph outline in font units, recorded from the font.
#[derive(Default)]
struct RawGlyph(Vec<RawEl>);

impl ttf_parser::OutlineBuilder for RawGlyph {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(RawEl::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(RawEl::Line(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push(RawEl::Quad(x1, y1, x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push(RawEl::Curve(x1, y1, x2, y2, x, y));
    }
    fn close(&mut self) {
        self.0.push(RawEl::Close);
    }
}

impl RawGlyph {
    /// Give the recorded steps to `to`, as the font gave them.
    fn replay(&self, to: &mut impl ttf_parser::OutlineBuilder) {
        for el in &self.0 {
            match *el {
                RawEl::Move(x, y) => to.move_to(x, y),
                RawEl::Line(x, y) => to.line_to(x, y),
                RawEl::Quad(a, b, x, y) => to.quad_to(a, b, x, y),
                RawEl::Curve(a, b, c, d, x, y) => to.curve_to(a, b, c, d, x, y),
                RawEl::Close => to.close(),
            }
        }
    }
}

/// The key of a glyph outline: the face, the axis values it is drawn at
/// and the glyph.
type GlyphKey = (fontdb::ID, u64, u16);

/// One shard of the glyph outline cache, evicted in the order glyphs
/// came.
#[derive(Default)]
struct RawGlyphShard {
    map: HashMap<GlyphKey, Arc<RawGlyph>>,
    order: std::collections::VecDeque<GlyphKey>,
}

/// Streams what a key is made of into two hashers, so that a key costs
/// no string (#4943). The pieces formatting writes are small, so they are
/// gathered in a block first and the hashers take whole blocks.
struct KeyWriter {
    a: std::collections::hash_map::DefaultHasher,
    b: std::collections::hash_map::DefaultHasher,
    buf: [u8; 512],
    len: usize,
}

impl KeyWriter {
    fn new() -> Self {
        use std::hash::Hasher;
        let mut b = std::collections::hash_map::DefaultHasher::new();
        b.write_u64(0x9e37_79b9_7f4a_7c15);
        KeyWriter {
            a: std::collections::hash_map::DefaultHasher::new(),
            b,
            buf: [0; 512],
            len: 0,
        }
    }

    fn flush(&mut self) {
        use std::hash::Hasher;
        self.a.write(&self.buf[..self.len]);
        self.b.write(&self.buf[..self.len]);
        self.len = 0;
    }

    /// Raw bytes, gathered like formatted text.
    fn bytes(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.len == self.buf.len() {
                self.flush();
            }
            let n = bytes.len().min(self.buf.len() - self.len);
            self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
            self.len += n;
            bytes = &bytes[n..];
        }
    }

    /// A number as its eight bytes: no formatting, and every value,
    /// fractions and the sign of zero included, keeps its own key (#6083).
    fn num(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn real(&mut self, v: f64) {
        self.num(v.to_bits());
    }

    fn flag(&mut self, v: bool) {
        self.bytes(&[u8::from(v)]);
    }

    /// A string led by its length, so no two runs of strings share a key.
    fn text(&mut self, s: &str) {
        self.num(s.len() as u64);
        self.bytes(s.as_bytes());
    }

    fn finish(&mut self) -> TextKey {
        use std::hash::Hasher;
        self.flush();
        (u128::from(self.a.finish()) << 64) | u128::from(self.b.finish())
    }
}

impl std::fmt::Write for KeyWriter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

static SYSTEM: OnceLock<FontSystem> = OnceLock::new();

/// Font files registered before the font system starts (the browser build
/// has no system fonts and registers bundled ones here).
static EXTRA_FONTS: Mutex<Vec<Arc<Vec<u8>>>> = Mutex::new(Vec::new());

/// Register a font file (TTF, OTF or a collection). Takes effect when the
/// font system starts, so call it before the first `fonts()`; returns
/// false when the system has already started and the data was ignored.
pub fn add_font_data(data: Vec<u8>) -> bool {
    if SYSTEM.get().is_some() {
        return false;
    }
    match EXTRA_FONTS.lock() {
        Ok(mut v) => {
            v.push(Arc::new(data));
            true
        }
        Err(_) => false,
    }
}

/// The process-wide font system; loads system fonts on first use.
pub fn fonts() -> &'static FontSystem {
    SYSTEM.get_or_init(FontSystem::load)
}

/// Whether the font system has started: [`fonts`] then answers at once.
/// Reading the system fonts can take minutes (thousands of font files,
/// a slow or cold disk), so a window asks this before it calls [`fonts`]
/// and keeps drawing meanwhile.
pub fn fonts_loaded() -> bool {
    SYSTEM.get().is_some()
}

/// Start reading the system fonts on a worker thread (once; later calls
/// do nothing). True when the fonts are read or being read, so that
/// [`fonts_loaded`] turns true without anyone calling [`fonts`]; false
/// when no thread could be made (the browser has none).
pub fn load_in_background() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if fonts_loaded() || STARTED.load(Ordering::SeqCst) {
        return true;
    }
    if cfg!(target_arch = "wasm32") {
        return false;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return true;
    }
    match std::thread::Builder::new()
        .name("tracedraw-font-scan".into())
        .spawn(|| {
            let started = std::time::Instant::now();
            fonts();
            log::info!(
                "system fonts read in {:.0} ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }) {
        Ok(_) => true,
        Err(e) => {
            log::warn!("font scan thread: {e}");
            STARTED.store(false, Ordering::SeqCst);
            false
        }
    }
}

/// Families that stand in for `family` when it is not installed, best
/// first: fonts drawn to the same widths (so text keeps its line breaks:
/// Liberation, Arimo, Tinos and Cousine for the common office faces,
/// Carlito, Caladea, Gelasio, Selawik, the TeX Gyre and URW families for
/// the classic PostScript faces), then fonts of the same style (serif,
/// monospaced, casual or sans-serif, judged by the name).
pub fn substitutes(family: &str) -> Vec<&'static str> {
    const SANS: &[&str] = &[
        "Liberation Sans",
        "Arimo",
        "Nimbus Sans",
        "Nimbus Sans L",
        "TeX Gyre Heros",
        "FreeSans",
    ];
    const SERIF: &[&str] = &[
        "Liberation Serif",
        "Tinos",
        "Nimbus Roman",
        "Nimbus Roman No9 L",
        "TeX Gyre Termes",
        "FreeSerif",
    ];
    const MONO: &[&str] = &[
        "Liberation Mono",
        "Cousine",
        "Nimbus Mono PS",
        "Nimbus Mono L",
        "TeX Gyre Cursor",
        "FreeMono",
    ];
    // Lower case letters and digits only, without the style and the
    // endings foundries add to names ("Arial MT", "TimesNewRomanPS",
    // "Arial-BoldMT").
    let mut key: String = family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    const ENDINGS: [&str; 13] = [
        "regular",
        "bolditalic",
        "boldoblique",
        "italic",
        "oblique",
        "bold",
        "psmt",
        "mt",
        "ps",
        "ms",
        "std",
        "pro",
        "lt",
    ];
    loop {
        let before = key.len();
        for end in ENDINGS {
            if key.len() > end.len() + 3 {
                if let Some(k) = key.strip_suffix(end) {
                    key = k.to_string();
                }
            }
        }
        if key.len() == before {
            break;
        }
    }
    let same: &[&'static str] = match key.as_str() {
        "arial" | "helvetica" | "helveticaneue" | "arialunicode" | "arimo" | "nimbussans"
        | "liberationsans" => SANS,
        "arialnarrow" | "helveticanarrow" | "helveticacondensed" | "liberationsansnarrow" => &[
            "Liberation Sans Narrow",
            "Nimbus Sans Narrow",
            "Arial Narrow",
        ],
        "timesnewroman" | "times" | "timesroman" | "tmsrmn" | "tinos" | "nimbusroman"
        | "liberationserif" => SERIF,
        "couriernew" | "courier" | "cousine" | "liberationmono" => MONO,
        "calibri" => &["Carlito"],
        "cambria" => &["Caladea"],
        "georgia" => &["Gelasio"],
        "segoeui" => &["Selawik"],
        "verdana" | "tahoma" => &["DejaVu Sans", "Bitstream Vera Sans"],
        "palatino" | "palatinolinotype" | "bookantiqua" => {
            &["TeX Gyre Pagella", "P052", "URW Palladio L"]
        }
        "bookman" | "bookmanoldstyle" | "itcbookman" => {
            &["TeX Gyre Bonum", "URW Bookman", "URW Bookman L"]
        }
        "centuryschoolbook" | "newcenturyschoolbook" => {
            &["TeX Gyre Schola", "C059", "Century Schoolbook L"]
        }
        "centurygothic" | "avantgarde" | "avantgardegothic" | "itcavantgardegothic" => {
            &["TeX Gyre Adventor", "URW Gothic", "URW Gothic L"]
        }
        "zapfchancery" | "itczapfchancery" | "monotypecorsiva" => {
            &["TeX Gyre Chorus", "Z003", "URW Chancery L"]
        }
        "comicsans" => &["Comic Neue", "Comic Relief"],
        "garamond" | "ebgaramond" | "garamondpremier" | "itcgaramond" => {
            &["EB Garamond", "Cormorant Garamond"]
        }
        "consolas" | "lucidaconsole" | "menlo" | "monaco" => &["DejaVu Sans Mono"],
        _ => &[],
    };
    let has = |words: &[&str]| words.iter().any(|w| key.contains(w));
    let style: &[&'static str] = if has(&[
        "mono",
        "courier",
        "consol",
        "code",
        "typewriter",
        "menlo",
        "monaco",
    ]) {
        MONO
    } else if !key.contains("sans")
        && has(&[
            "serif",
            "times",
            "roman",
            "garamond",
            "georgia",
            "bookman",
            "bodoni",
            "baskerville",
            "caslon",
            "minion",
            "cambria",
            "antiqua",
            "schoolbook",
            "palatino",
            "goudy",
            "didot",
            "plantin",
            "century",
        ])
        && !key.contains("gothic")
    {
        SERIF
    } else if has(&["comic", "marker", "handwrit", "casual"]) {
        &["Comic Neue", "Comic Relief", "Liberation Sans", "Arimo"]
    } else {
        SANS
    };
    let mut out: Vec<&'static str> = same.to_vec();
    for f in style {
        if !out.contains(f) {
            out.push(f);
        }
    }
    out
}

/// Weight names a family name can end in, with their weights: drawings
/// name a face of a family that way ("Titillium Web SemiBold").
const WEIGHT_NAMES: [(&str, u16); 12] = [
    ("thin", 100),
    ("hairline", 100),
    ("extralight", 200),
    ("ultralight", 200),
    ("light", 300),
    ("medium", 500),
    ("semibold", 600),
    ("demibold", 600),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];

/// A family name ending in a weight name, split into the family and the
/// weight: "Titillium Web SemiBold" is ("Titillium Web", 600), and so is
/// "Titillium Web Semi Bold". `None` for other names.
pub fn split_weight(family: &str) -> Option<(&str, u16)> {
    // Compared letter by letter, without building a string: the font
    // lists ask this for every family a frame shows.
    let weight_of = |words: &[&str]| {
        WEIGHT_NAMES
            .iter()
            .find(|(n, _)| {
                let mut key = words
                    .iter()
                    .flat_map(|w| w.chars())
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_lowercase());
                n.chars().all(|c| key.next() == Some(c)) && key.next().is_none()
            })
            .map(|(_, w)| *w)
    };
    // The weight is the last word, or the last two run together.
    let (head, last) = family.trim_end().rsplit_once(' ')?;
    let head = head.trim_end();
    if let Some(w) = weight_of(&[last]).filter(|_| !head.is_empty()) {
        return Some((head, w));
    }
    let (head2, prev) = head.rsplit_once(' ')?;
    let head2 = head2.trim_end();
    weight_of(&[prev, last])
        .filter(|_| !head2.is_empty())
        .map(|w| (head2, w))
}

/// The family a name stands for when it is a family with its weight
/// ("Titillium Web SemiBold") or with "Regular" ("Genora Sans Regular",
/// how a `.cdr` file names a family's regular face): `None` for other
/// names. "Regular" stays apart from [`split_weight`], which also names
/// the faces of a family in the font bars.
fn weight_base(family: &str) -> Option<&str> {
    if let Some((base, _)) = split_weight(family) {
        return Some(base);
    }
    let (head, last) = family.trim_end().rsplit_once(' ')?;
    let head = head.trim_end();
    (last.eq_ignore_ascii_case("regular") && !head.is_empty()).then_some(head)
}

/// The weight a face's PostScript name gives after its hyphen
/// ("WeissenhofGrotesk-Bold" 700, "-Regular" 400, "-MediumItalic" 500);
/// `None` when the name has no hyphen or no weight word there.
fn postscript_weight(name: &str) -> Option<u16> {
    let (_, tail) = name.rsplit_once('-')?;
    let mut tail = tail.to_ascii_lowercase();
    for slant in ["italic", "oblique", "it"] {
        if let Some(t) = tail.strip_suffix(slant) {
            tail = t.to_string();
            break;
        }
    }
    match tail.as_str() {
        "" | "regular" | "normal" | "book" | "roman" | "plain" => Some(400),
        "bold" => Some(700),
        t => WEIGHT_NAMES.iter().find(|(n, _)| *n == t).map(|(_, w)| *w),
    }
}

fn named_weight(face: &fontdb::FaceInfo) -> u16 {
    postscript_weight(&face.post_script_name).unwrap_or(face.weight.0)
}

/// Among the faces of `family` that `found` ties with (the same style,
/// stretch and weight), the one whose name says the weight nearest
/// `target`. Some families mark their bold face with the regular weight
/// in its OS/2 table and name it Bold only in its style name, so the
/// regular face and the bold one both claimed 400 and regular text could
/// be drawn with the bold face (#6225). `found` when it ties with none.
fn own_weight_face(
    db: &fontdb::Database,
    family: &str,
    found: fontdb::ID,
    target: u16,
) -> fontdb::ID {
    let Some(face) = db.face(found) else {
        return found;
    };
    let off = |f: &fontdb::FaceInfo| named_weight(f).abs_diff(target);
    let mut best = (off(face), found);
    for f in db.faces() {
        let alike = f.id != found
            && f.style == face.style
            && f.weight == face.weight
            && f.stretch == face.stretch
            && f.families
                .iter()
                .any(|(n, _)| n.trim().eq_ignore_ascii_case(family.trim()));
        if alike && off(f) < best.0 {
            best = (off(f), f.id);
        }
    }
    best.1
}

/// How text names a face picked from a family's styles: the family, and
/// whether it is bold and italic. A face of a weight other than regular
/// and bold is named by the family with the weight ("Titillium Web" and
/// its SemiBold face are "Titillium Web SemiBold", not bold), as drawings
/// name it, so the bars show the face's own weight and not Bold (#892).
/// The weight's name is the style's own when it is one ("SemiBold
/// Italic" gives "SemiBold"), else the usual name of the weight. Regular
/// and bold faces, and a family already named with its weight, keep the
/// family, bold from 700 (600 for an unnamed weight between).
pub fn face_family(family: &str, face: &FaceStyle) -> (String, bool, bool) {
    let italic = face.italic;
    if let Some((_, named)) = split_weight(family) {
        return (
            family.to_string(),
            face.weight >= 700 && named < 700,
            italic,
        );
    }
    let weight_words: Vec<&str> = face
        .name
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("italic") && !w.eq_ignore_ascii_case("oblique"))
        .collect();
    let own = weight_words.join(" ");
    if !own.is_empty() {
        let full = format!("{} {own}", family.trim_end());
        if split_weight(&full).is_some() {
            return (full, false, italic);
        }
    }
    let rounded = (face.weight.saturating_add(50) / 100 * 100).clamp(100, 900);
    let canonical = match rounded {
        100 => Some("Thin"),
        200 => Some("ExtraLight"),
        300 => Some("Light"),
        500 => Some("Medium"),
        600 => Some("SemiBold"),
        800 => Some("ExtraBold"),
        900 => Some("Black"),
        _ => None,
    };
    // A style named "Bold" or "Regular" is that, whatever its weight.
    let plain = own.is_empty()
        || ["regular", "normal", "book", "roman", "bold"]
            .iter()
            .any(|n| own.eq_ignore_ascii_case(n));
    match canonical.filter(|_| !plain) {
        Some(name) => (format!("{} {name}", family.trim_end()), false, italic),
        None => (family.to_string(), face.weight >= 600, italic),
    }
}

/// The weight part of a family named with its weight: "SemiBold" for
/// "Titillium Web SemiBold", "Semi Bold" for "Lato Semi Bold". `None`
/// for other names.
pub fn weight_suffix(family: &str) -> Option<&str> {
    let (base, _) = split_weight(family)?;
    family.get(base.len()..).map(str::trim)
}

/// The weight text in `family` is drawn at: the weight the family's
/// name ends in ("Lato Black" 900), else 400; bold text at least 700.
pub fn target_weight(family: &str, bold: bool) -> u16 {
    let named = split_weight(family).map_or(400, |(_, w)| w);
    if bold {
        named.max(700)
    } else {
        named
    }
}

/// A name record kept in a Chinese, Japanese or Korean code page (the
/// Windows encodings 2 to 5 and the matching Macintosh scripts of the
/// OpenType `name` table), decoded: older Chinese fonts name their family
/// in GBK only ("方正黑体_GBK"). Windows records keep each character in
/// 16 bits, a one-byte one with a zero high byte; the zeros are dropped
/// (no code of these code pages holds a zero byte). `None` for other
/// encodings and for bytes that do not decode.
fn code_page_name(name: &ttf_parser::name::Name) -> Option<String> {
    let enc = legacy_cmap::code_page(name.platform_id, name.encoding_id)?;
    let bytes: Vec<u8> = name.name.iter().copied().filter(|b| *b != 0).collect();
    let (text, bad) = enc.decode_without_bom_handling(&bytes);
    (!bad && !text.trim().is_empty()).then(|| text.into_owned())
}

/// The English name among a face's family `names` (US English first)
/// when `family` is one of its names in another language, or a legacy
/// name in another script (#1249); none when `family` is the English
/// name, or a Latin legacy name ("Arial Narrow" of a face named "Arial"),
/// or the face has no English name.
pub fn english_name(family: &str, names: &[(String, fontdb::Language)]) -> Option<String> {
    let english = |l: &fontdb::Language| format!("{l:?}").starts_with("English");
    match names.iter().find(|(n, _)| n == family) {
        Some((_, l)) if english(l) => return None,
        None if family.is_ascii() => return None,
        _ => {}
    }
    names
        .iter()
        .find(|(_, l)| *l == fontdb::Language::English_UnitedStates)
        .or_else(|| names.iter().find(|(_, l)| english(l)))
        .map(|(n, _)| n.clone())
        .filter(|n| n != family && !n.trim().is_empty())
}

/// The legacy family names (name ID 1) a face's name table gives that
/// differ from the families fontdb lists for it (the typographic family,
/// name ID 16): "Arial Narrow" for a face fontdb files under "Arial".
/// Family names (IDs 1 and 16) kept only in a CJK code page count too
/// (see [`code_page_name`]).
fn legacy_families(db: &fontdb::Database, id: fontdb::ID) -> Vec<String> {
    let Some(face) = db.face(id) else {
        return Vec::new();
    };
    let known: Vec<&str> = face.families.iter().map(|(n, _)| n.as_str()).collect();
    db.with_face_data(id, |data, index| {
        let Ok(f) = ttf_parser::Face::parse(data, index) else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for name in f.names() {
            let family = name.name_id == ttf_parser::name_id::FAMILY;
            let typographic = name.name_id == ttf_parser::name_id::TYPOGRAPHIC_FAMILY;
            // Unicode legacy names, and the family names a font keeps in a
            // Chinese, Japanese or Korean code page only (#860), which the
            // font database does not read.
            let text = if name.is_unicode() {
                if !family {
                    continue;
                }
                name.to_string()
            } else if family || typographic {
                code_page_name(&name)
            } else {
                continue;
            };
            let Some(text) = text else {
                continue;
            };
            let text = text.trim().to_string();
            if !text.is_empty() && !known.contains(&text.as_str()) && !out.contains(&text) {
                out.push(text);
            }
        }
        out
    })
    .unwrap_or_default()
}

/// The faces of a font file the font database leaves out because it reads
/// no family name in them: older Chinese, Japanese and Korean fonts
/// ("方正黑体_GBK") give every name only in their code page (Windows
/// encodings 2 to 5, see [`code_page_name`]), with no Unicode or
/// Macintosh English record, and the database drops such a face as
/// unnamed, so the font was reported missing although installed
/// (#1238). Each face that names a family that way (the typographic
/// family, else the family) is described here as the database would
/// describe it; faces with no such name are left out.
fn code_page_face_infos(data: &[u8], source: &fontdb::Source) -> Vec<fontdb::FaceInfo> {
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    let mut out = Vec::new();
    for index in 0..count {
        let Ok(face) = ttf_parser::Face::parse(data, index) else {
            continue;
        };
        let named = |id: u16| -> Vec<(String, fontdb::Language)> {
            let mut names: Vec<(String, fontdb::Language)> = Vec::new();
            for name in face.names() {
                if name.name_id != id {
                    continue;
                }
                let text = if name.is_unicode() {
                    name.to_string()
                } else {
                    code_page_name(&name)
                };
                if let Some(text) = text.map(|t| t.trim().to_string()) {
                    if !text.is_empty() && !names.iter().any(|(n, _)| *n == text) {
                        // The language stays unknown: fontdb's own table
                        // is not public, and nothing here reads it.
                        names.push((text, fontdb::Language::Unknown));
                    }
                }
            }
            names
        };
        let mut families = named(ttf_parser::name_id::TYPOGRAPHIC_FAMILY);
        if families.is_empty() {
            families = named(ttf_parser::name_id::FAMILY);
        }
        let Some((first, _)) = families.first().cloned() else {
            continue;
        };
        let post_script_name = named(ttf_parser::name_id::POST_SCRIPT_NAME)
            .into_iter()
            .next()
            .map_or(first, |(n, _)| n);
        let style = if face.is_italic() {
            fontdb::Style::Italic
        } else if face.is_oblique() {
            fontdb::Style::Oblique
        } else {
            fontdb::Style::Normal
        };
        out.push(fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: source.clone(),
            index,
            families,
            post_script_name,
            style,
            weight: fontdb::Weight(face.weight().to_number()),
            stretch: match face.width().to_number() {
                1 => fontdb::Stretch::UltraCondensed,
                2 => fontdb::Stretch::ExtraCondensed,
                3 => fontdb::Stretch::Condensed,
                4 => fontdb::Stretch::SemiCondensed,
                6 => fontdb::Stretch::SemiExpanded,
                7 => fontdb::Stretch::Expanded,
                8 => fontdb::Stretch::ExtraExpanded,
                9 => fontdb::Stretch::UltraExpanded,
                _ => fontdb::Stretch::Normal,
            },
            monospaced: face.is_monospaced(),
        });
    }
    out
}

/// The file a face was read from, if it came from a file.
#[cfg(not(target_arch = "wasm32"))]
fn face_file(f: &fontdb::FaceInfo) -> Option<std::path::PathBuf> {
    match &f.source {
        fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some(p.clone()),
        fontdb::Source::Binary(_) => None,
    }
}

/// What changed in the system's fonts (#5550): the files of `fresh` (the
/// folders read again) not among the files of `known` (each once, in
/// order), and the faces of `known` whose files are no longer there.
/// Only a missing file drops a face: fonts read from other folders (the
/// Font Manager's) are not in `fresh` and stay.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn font_file_changes(
    known: &[(fontdb::ID, std::path::PathBuf)],
    fresh: &[std::path::PathBuf],
    exists: impl Fn(&std::path::Path) -> bool,
) -> (Vec<std::path::PathBuf>, Vec<fontdb::ID>) {
    let have: std::collections::HashSet<&std::path::PathBuf> = known.iter().map(|(_, p)| p).collect();
    let mut seen = std::collections::HashSet::new();
    let new_files = fresh
        .iter()
        .filter(|p| !have.contains(p) && seen.insert((*p).clone()))
        .cloned()
        .collect();
    let gone = known
        .iter()
        .filter(|(_, p)| !exists(p))
        .map(|(id, _)| *id)
        .collect();
    (new_files, gone)
}

/// Load a font into `db`: as the font database loads it, else, when it
/// takes no face from it, the faces named only in a code page (see
/// [`code_page_face_infos`]). The faces added.
fn load_source(db: &mut fontdb::Database, source: fontdb::Source) -> Vec<fontdb::ID> {
    let ids: Vec<fontdb::ID> = db.load_font_source(source.clone()).into_iter().collect();
    if !ids.is_empty() {
        return ids;
    }
    let infos = match &source {
        fontdb::Source::Binary(data) => code_page_face_infos((**data).as_ref(), &source),
        #[cfg(not(target_arch = "wasm32"))]
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => std::fs::read(path)
            .map(|data| code_page_face_infos(&data, &source))
            .unwrap_or_default(),
    };
    infos
        .into_iter()
        .map(|info| db.push_face_info(info))
        .collect()
}

/// Add the font files under `roots` (and their subfolders) that the font
/// database read no face from and whose faces name their family only in
/// a code page (see [`code_page_face_infos`]). Only files no loaded face
/// comes from are opened, so the fonts the database took cost nothing.
#[cfg(not(target_arch = "wasm32"))]
fn load_code_page_named_in(db: &mut fontdb::Database, roots: &[std::path::PathBuf]) {
    use std::path::PathBuf;
    // By file name, any case: the same folder can be spelt two ways
    // (C:\WINDOWS\Fonts and C:\Windows\Fonts, a link's target), and opening every font
    // again at startup would be slow.
    let key = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let loaded: std::collections::HashSet<String> = db
        .faces()
        .filter_map(|f| match &f.source {
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => key(p),
            fontdb::Source::Binary(_) => None,
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut seen_files = std::collections::HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut added = 0;
    while let Some((dir, depth)) = stack.pop() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < 8 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let font = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["ttf", "ttc", "otf", "otc"]
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(x))
            });
            if !font {
                continue;
            }
            // The database keeps a link's target ("fonts-japanese-gothic.ttf"
            // is a link to a font it already read).
            let path = if kind.is_symlink() {
                std::fs::canonicalize(&path).unwrap_or(path)
            } else {
                path
            };
            let Some(name) = key(&path) else {
                continue;
            };
            if loaded.contains(&name) || !seen_files.insert(path.clone()) {
                continue;
            }
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            // A file the database names was left out for its own reasons
            // (a duplicate, say): not ours to add.
            let mut probe = fontdb::Database::new();
            probe.load_font_data(data.clone());
            if !probe.is_empty() {
                continue;
            }
            for info in code_page_face_infos(&data, &fontdb::Source::File(path.clone())) {
                db.push_face_info(info);
                added += 1;
            }
        }
    }
    if added > 0 {
        log::info!("{added} font faces named only in a code page added");
    }
}

/// Add the Type 1 fonts under `roots` (see [`type1::fonts_under`]),
/// each turned into a font the engine reads. A face whose family and
/// style a loaded font already has is left out: the font installed the
/// usual way stays the one used.
fn load_type1_in(db: &mut fontdb::Database, roots: &[std::path::PathBuf]) -> usize {
    let key = |f: &fontdb::FaceInfo| {
        f.families.first().map(|(n, _)| {
            (
                n.to_lowercase(),
                f.weight.0,
                f.style == fontdb::Style::Normal,
            )
        })
    };
    let have: std::collections::HashSet<_> = db.faces().filter_map(key).collect();
    let mut added = 0;
    for data in type1::fonts_under(roots) {
        let mut probe = fontdb::Database::new();
        probe.load_font_data(data.clone());
        if probe.faces().filter_map(key).any(|k| have.contains(&k)) {
            continue;
        }
        added += load_source(db, fontdb::Source::Binary(Arc::new(data))).len();
    }
    if added > 0 {
        log::info!("{added} Type 1 font faces added");
    }
    added
}

/// How a family's fonts are built, for the icons of font lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum FontKind {
    /// TrueType outlines.
    #[default]
    TrueType,
    /// OpenType with PostScript (CFF) outlines.
    OpenType,
    /// A variable font: weights or widths along axes.
    Variable,
    /// Not installed: the application fetches it when asked (the browser
    /// build's font folder and catalog).
    Offered,
}

/// One face of a family, for a font list's styles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceStyle {
    /// The style name the font gives ("Bold Italic", "Light"), else one
    /// made from the weight and slant.
    pub name: String,
    pub weight: u16,
    pub italic: bool,
}

/// What a font list shows about a family (see
/// [`FontSystem::family_info`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FamilyInfo {
    pub kind: FontKind,
    /// Its faces, upright first, by weight; empty for an offered family.
    pub faces: Vec<FaceStyle>,
    /// The family came with a document: it is not installed.
    pub embedded: bool,
    /// A symbol font (its character map is the symbol encoding): its
    /// letters are pictures, so its name reads in another font.
    pub symbol: bool,
    /// The kind of letters (the first face that says, else the name).
    pub class: traits::FontClass,
    /// Every letter one width (a face's `post` table or PANOSE, else
    /// the name).
    pub monospace: bool,
    /// A face has OpenType layout features beyond kerning.
    pub features: bool,
    /// How its faces are built: [`traits::Technology::bit`]s (#867).
    pub kinds: u8,
    /// The weights its faces (or `wght` axis) reach:
    /// [`traits::WeightClass::bit`]s.
    pub weights: u8,
    /// The widths its faces (or `wdth` axis) reach:
    /// [`traits::WidthClass::bit`]s.
    pub widths: u8,
    /// The most restrictive embedding rights of its faces (OS/2 `fsType`).
    pub embedding: Option<catalog::Embedding>,
    /// The writing systems its faces cover: [`traits::script_bit`]s.
    pub scripts: u16,
    /// The OpenType feature tags of its faces (GSUB, GPOS, and `kern`
    /// for a `kern` table), sorted, each once.
    pub feature_tags: Vec<[u8; 4]>,
    /// The folders its font files are in, sorted.
    pub folders: Vec<std::path::PathBuf>,
    /// What the Font Manager's Favorites and collections remember its
    /// faces by: each face's PostScript name (see
    /// `catalog::FaceRecord::key`, #867) and its family and style as
    /// `family|style`, as a collection file names it (#5479), sorted.
    pub face_keys: Vec<String>,
    /// A face of it is a font of the operating system's own folders,
    /// which the Font Manager never uninstalls (#867).
    pub system: bool,
    /// The family's English name when the listed one is in another
    /// language (a Hindi or Japanese name of the font), for the font
    /// lists to show beside it (#1249).
    pub english: Option<String>,
}

/// What a font list's filter reads of one face (#867).
struct FilterFacts {
    weights: u8,
    widths: u8,
    scripts: u16,
    embedding: catalog::Embedding,
    tags: Vec<[u8; 4]>,
}

/// The weights, widths, scripts, embedding rights and feature tags of
/// face `f` (`weight` its OS/2 weight class), from its OS/2 table, its
/// variation axes, its character map and its GSUB and GPOS tables.
fn filter_facts(f: &ttf_parser::Face, symbol: bool, weight: u16) -> FilterFacts {
    let raw = f.raw_face();
    let os2 = raw
        .table(ttf_parser::Tag::from_bytes(b"OS/2"))
        .unwrap_or(&[]);
    let be16 = |at: usize| {
        os2.get(at..at + 2)
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
    };
    let mut weights = traits::WeightClass::bits_of(weight as f32, weight as f32);
    let mut widths = traits::WidthClass::of_class(be16(6)).bit();
    for axis in f.variation_axes() {
        if axis.tag == ttf_parser::Tag::from_bytes(b"wght") {
            weights |= traits::WeightClass::bits_of(axis.min_value, axis.max_value);
        } else if axis.tag == ttf_parser::Tag::from_bytes(b"wdth") {
            widths |= traits::WidthClass::bits_of_axis(axis.min_value, axis.max_value);
        }
    }
    let scripts = catalog::face_scripts(f, os2, symbol)
        .into_iter()
        .fold(0u16, |b, s| b | traits::script_bit(s));
    let mut tags = Vec::new();
    for t in [b"GSUB", b"GPOS"] {
        if let Some(table) = raw.table(ttf_parser::Tag::from_bytes(t)) {
            tags.extend(catalog::feature_tags(table));
        }
    }
    if f.tables().kern.is_some() {
        tags.push(*b"kern");
    }
    FilterFacts {
        weights,
        widths,
        scripts,
        embedding: catalog::Embedding::from_fs_type(be16(8)),
        tags,
    }
}

/// A face's style name: the typographic subfamily (name ID 17), else the
/// subfamily (name ID 2), in English where the font has it.
fn face_style_name(f: &ttf_parser::Face) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for name in f.names() {
        let rank = match name.name_id {
            ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY => 0,
            ttf_parser::name_id::SUBFAMILY => 2,
            _ => continue,
        };
        let english =
            name.language_id == 0x409 || name.platform_id == ttf_parser::PlatformId::Macintosh;
        let rank = rank + u8::from(!english);
        let Some(text) = name.to_string() else {
            continue;
        };
        let text = text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, t)| t)
}

/// `data` is a font file (or collection) whose every face reads and
/// allows use in documents: its licence (the OS/2 embedding bits) is not
/// "restricted" and allows outlines, not just bitmaps.
pub fn usable_in_documents(data: &[u8]) -> bool {
    let n = ttf_parser::fonts_in_collection(data).unwrap_or(1).min(64);
    let faces: Vec<ttf_parser::Face> = (0..n)
        .filter_map(|i| ttf_parser::Face::parse(data, i).ok())
        .collect();
    !faces.is_empty() && faces.len() == n as usize && faces.iter().all(embedding_allowed)
}

/// The OS/2 embedding bits (`fsType`) read as the specification has them:
/// restricted only when the restricted bit (0x0002) is set and no more
/// permissive one (preview and print 0x0004, editable 0x0008) is, so a
/// font that sets several takes the most permissive; the bitmap-only bit
/// (0x0200) counts from table version 2, where it was introduced; the
/// reserved bits are ignored (old fonts set bit 0, which means nothing).
/// A font without the table may be used (#313).
fn embedding_allowed(face: &ttf_parser::Face) -> bool {
    let Some(os2) = face.raw_face().table(ttf_parser::Tag::from_bytes(b"OS/2")) else {
        return true;
    };
    let u16_at = |i: usize| match os2.get(i..i + 2) {
        Some(&[hi, lo]) => u16::from_be_bytes([hi, lo]),
        _ => 0,
    };
    let (version, fs_type) = (u16_at(0), u16_at(8));
    let restricted = fs_type & 0x0002 != 0 && fs_type & 0x000c == 0;
    let bitmap_only = version >= 2 && fs_type & 0x0200 != 0;
    !restricted && !bitmap_only
}

/// The instance of a variable font a text is drawn at (see [`set_axes`]).
struct Instance {
    /// The weight drawn, which decides synthetic bold.
    weight: u16,
    /// The letters slant, which decides synthetic italic.
    slanted: bool,
    /// The axis values set (empty for a static font).
    coords: Vec<([u8; 4], f32)>,
    /// The text sets the weight axis itself: no synthetic bold.
    own_weight: bool,
    /// The text sets the italic or slant axis itself: no synthetic italic.
    own_slant: bool,
}

/// Choose the instance of a variable font: the text's weight (see
/// [`target_weight`]: 700 for bold text, 400 for regular, the weight a
/// family name ends in; within the font's range), and its italic or slant axis
/// for italic text when the face is upright. An axis the text sets a value
/// for (`own`, #870) takes that value, clamped to the font's range, over
/// the one its weight and slant give; values for axes the font lacks are
/// left out.
fn set_axes(
    face: &mut ttf_parser::Face,
    hb: &mut rustybuzz::Face,
    target: u16,
    italic: bool,
    own: &[tracedraw_core::FontVariation],
    size_pt: Option<f64>,
) -> Instance {
    let upright_face = !(face.is_italic() || face.is_oblique());
    let mut weight = face.weight().to_number();
    let mut slanted = !upright_face;
    let mut own_weight = false;
    let mut own_slant = false;
    if !face.is_variable() {
        return Instance {
            weight,
            slanted,
            coords: Vec::new(),
            own_weight,
            own_slant,
        };
    }
    let mut set: Vec<rustybuzz::Variation> = Vec::new();
    for axis in face.variation_axes() {
        let lo = axis.min_value.min(axis.max_value);
        let hi = axis.max_value.max(axis.min_value);
        let tag = axis.tag.to_bytes();
        let given = own
            .iter()
            .find(|v| v.tag.as_bytes() == tag)
            .map(|v| v.value as f32)
            .filter(|v| v.is_finite());
        if let Some(v) = given {
            let v = v.clamp(lo, hi);
            set.push(rustybuzz::Variation {
                tag: axis.tag,
                value: v,
            });
            match &tag {
                b"wght" => {
                    weight = v.round().clamp(1.0, 1000.0) as u16;
                    own_weight = true;
                }
                b"ital" | b"slnt" => own_slant = true,
                _ => {}
            }
            continue;
        }
        match &tag {
            b"wght" => {
                let v = f32::from(target).clamp(lo, hi);
                set.push(rustybuzz::Variation {
                    tag: axis.tag,
                    value: v,
                });
                weight = v.round() as u16;
            }
            b"ital" if italic && !slanted && hi >= 1.0 => {
                set.push(rustybuzz::Variation {
                    tag: axis.tag,
                    value: 1.0,
                });
                slanted = true;
            }
            b"slnt" if italic && !slanted && lo < 0.0 => {
                set.push(rustybuzz::Variation {
                    tag: axis.tag,
                    value: lo.max(-12.0),
                });
                slanted = true;
            }
            // Optical size follows the text's size in points, kept within
            // the axis (#5858): left at the font's default, small text
            // was drawn with the letters made for its default size, and a
            // line at 9 pt of a font whose default is 12 came out 7 %
            // narrower than it was laid out elsewhere.
            b"opsz" => {
                if let Some(pt) = size_pt.filter(|v| v.is_finite() && *v > 0.0) {
                    set.push(rustybuzz::Variation {
                        tag: axis.tag,
                        value: (pt as f32).clamp(lo, hi),
                    });
                }
            }
            _ => {}
        }
    }
    // A slant the text sets decides whether the letters slant.
    if own_slant {
        slanted = !upright_face
            || set.iter().any(|v| match &v.tag.to_bytes() {
                b"ital" => v.value >= 0.5,
                b"slnt" => v.value < 0.0,
                _ => false,
            });
    }
    for v in &set {
        face.set_variation(v.tag, v.value);
    }
    hb.set_variations(&set);
    let coords = set.iter().map(|v| (v.tag.to_bytes(), v.value)).collect();
    Instance {
        weight,
        slanted,
        coords,
        own_weight,
        own_slant,
    }
}

/// One axis of a variable font, for the controls that set it (#870).
#[derive(Debug, Clone, PartialEq)]
pub struct VariationAxis {
    /// The OpenType tag ("wght", "wdth", "slnt", "opsz", or the font's own).
    pub tag: String,
    /// The name the font gives it (English where it has one), else the tag.
    pub name: String,
    pub min: f64,
    pub default: f64,
    pub max: f64,
    /// The value the text has when it sets none: from its weight and
    /// slant on those axes, else the font's default.
    pub auto: f64,
    /// The font asks for the axis not to be shown (fvar flag 0x0001).
    pub hidden: bool,
}

/// Letters 0x20 to 0xFF of the symbol encoding of the Symbol family as
/// Unicode, from the public table that maps that encoding to Unicode
/// (0 where it has no character). Glyphs that are parts of larger signs
/// (brace and bracket pieces) take their Unicode piece characters.
const SYMBOL_ENCODING: [u16; 224] = [
    // 0x20
    0x0020, 0x0021, 0x2200, 0x0023, 0x2203, 0x0025, 0x0026, 0x220B, 0x0028, 0x0029, 0x2217, 0x002B,
    0x002C, 0x2212, 0x002E, 0x002F, // 0x30
    0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, 0x0038, 0x0039, 0x003A, 0x003B,
    0x003C, 0x003D, 0x003E, 0x003F, // 0x40
    0x2245, 0x0391, 0x0392, 0x03A7, 0x0394, 0x0395, 0x03A6, 0x0393, 0x0397, 0x0399, 0x03D1, 0x039A,
    0x039B, 0x039C, 0x039D, 0x039F, // 0x50
    0x03A0, 0x0398, 0x03A1, 0x03A3, 0x03A4, 0x03A5, 0x03C2, 0x03A9, 0x039E, 0x03A8, 0x0396, 0x005B,
    0x2234, 0x005D, 0x22A5, 0x005F, // 0x60
    0x203E, 0x03B1, 0x03B2, 0x03C7, 0x03B4, 0x03B5, 0x03C6, 0x03B3, 0x03B7, 0x03B9, 0x03D5, 0x03BA,
    0x03BB, 0x03BC, 0x03BD, 0x03BF, // 0x70
    0x03C0, 0x03B8, 0x03C1, 0x03C3, 0x03C4, 0x03C5, 0x03D6, 0x03C9, 0x03BE, 0x03C8, 0x03B6, 0x007B,
    0x007C, 0x007D, 0x223C, 0, // 0x80 to 0x9F: none
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // 0xA0
    0x20AC, 0x03D2, 0x2032, 0x2264, 0x2044, 0x221E, 0x0192, 0x2663, 0x2666, 0x2665, 0x2660, 0x2194,
    0x2190, 0x2191, 0x2192, 0x2193, // 0xB0
    0x00B0, 0x00B1, 0x2033, 0x2265, 0x00D7, 0x221D, 0x2202, 0x2022, 0x00F7, 0x2260, 0x2261, 0x2248,
    0x2026, 0x23D0, 0x23AF, 0x21B5, // 0xC0
    0x2135, 0x2111, 0x211C, 0x2118, 0x2297, 0x2295, 0x2205, 0x2229, 0x222A, 0x2283, 0x2287, 0x2284,
    0x2282, 0x2286, 0x2208, 0x2209, // 0xD0
    0x2220, 0x2207, 0x00AE, 0x00A9, 0x2122, 0x220F, 0x221A, 0x22C5, 0x00AC, 0x2227, 0x2228, 0x21D4,
    0x21D0, 0x21D1, 0x21D2, 0x21D3, // 0xE0
    0x25CA, 0x27E8, 0x00AE, 0x00A9, 0x2122, 0x2211, 0x239B, 0x239C, 0x239D, 0x23A1, 0x23A2, 0x23A3,
    0x23A7, 0x23A8, 0x23A9, 0x23AA, // 0xF0
    0, 0x27E9, 0x222B, 0x2320, 0x23AE, 0x2321, 0x239E, 0x239F, 0x23A0, 0x23A4, 0x23A5, 0x23A6,
    0x23AB, 0x23AC, 0x23AD, 0,
];

/// The family sets its letters in the symbol encoding (its text holds the
/// codes 0x20 to 0xFF, or the same in the private area at 0xF020, rather
/// than the characters they draw).
fn symbol_encoded(family: &str) -> bool {
    let key: String = family
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(key.as_str(), "symbol" | "symbolmt")
}

/// The Unicode blocks of scripts that older fonts set at the places of
/// Latin letters (see [`FontSystem::latin_places_hold_another_script`]):
/// the scripts of India and Sri Lanka, of South-East Asia, Tibetan,
/// Arabic, Hebrew, Armenian, Georgian, Ethiopic, Greek and Cyrillic.
pub const SCRIPT_BLOCKS: [(char, char); 22] = [
    ('\u{0900}', '\u{097F}'),
    ('\u{0980}', '\u{09FF}'),
    ('\u{0A00}', '\u{0A7F}'),
    ('\u{0A80}', '\u{0AFF}'),
    ('\u{0B00}', '\u{0B7F}'),
    ('\u{0B80}', '\u{0BFF}'),
    ('\u{0C00}', '\u{0C7F}'),
    ('\u{0C80}', '\u{0CFF}'),
    ('\u{0D00}', '\u{0D7F}'),
    ('\u{0D80}', '\u{0DFF}'),
    ('\u{0E00}', '\u{0E7F}'),
    ('\u{0E80}', '\u{0EFF}'),
    ('\u{0F00}', '\u{0FFF}'),
    ('\u{1000}', '\u{109F}'),
    ('\u{1780}', '\u{17FF}'),
    ('\u{0600}', '\u{06FF}'),
    ('\u{0590}', '\u{05FF}'),
    ('\u{0530}', '\u{058F}'),
    ('\u{10A0}', '\u{10FF}'),
    ('\u{1200}', '\u{137F}'),
    ('\u{0370}', '\u{03FF}'),
    ('\u{0400}', '\u{04FF}'),
];

/// The characters of Windows code page 1252 at 0x80 to 0x9F; the five
/// places the page leaves empty read as the control characters of the
/// same number, as the system's conversion of the page reads them (its
/// published best-fit table).
pub const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// The other name of a character code page 1252 has at 0x80 to 0x9F:
/// the control character of that number for the character the page has
/// there ("‚" and U+0082), and back. Fonts that set the letters of a
/// script at the page's places (older Tamil fonts) map one or the
/// other, and text typed for them may hold either (#1358).
pub fn cp1252_twin(c: char) -> Option<char> {
    let cp = c as u32;
    // Most letters are none of these: a quick look first (text is laid
    // out at every frame while it is edited).
    if !matches!(cp, 0x80..=0x9F | 0x152..=0x192 | 0x2C6 | 0x2DC | 0x2013..=0x2122) {
        return None;
    }
    if (0x80..=0x9F).contains(&cp) {
        return CP1252_HIGH
            .get(cp as usize - 0x80)
            .copied()
            .filter(|t| *t != c);
    }
    CP1252_HIGH
        .iter()
        .position(|t| *t == c)
        .and_then(|i| char::from_u32(0x80 + i as u32))
}

/// `text` with the characters `face` lacks under one name of code page
/// 1252's places 0x80 to 0x9F but has under the other written with that
/// other ([`cp1252_twin`]), one for one; `None` when nothing changes.
fn cp1252_remapped(face: &ttf_parser::Face, text: &str) -> Option<String> {
    let twin_drawn = |c: char| {
        cp1252_twin(c).filter(|t| face.glyph_index(c).is_none() && face.glyph_index(*t).is_some())
    };
    if !text.chars().any(|c| twin_drawn(c).is_some()) {
        return None;
    }
    Some(text.chars().map(|c| twin_drawn(c).unwrap_or(c)).collect())
}

/// The glyph `face` draws for `c`: through its Unicode character map
/// (under the other name of a character of code page 1252's places 0x80
/// to 0x9F when it has that one, [`cp1252_twin`]), or for a font made for
/// the symbol encoding (a Windows symbol map only) the glyph of the code
/// 0x20 to 0xFF typed, found at U+F020 to U+F0FF as the system finds it
/// (#469). A code of 0x80 to 0x9F typed on Windows comes in as the
/// character code page 1252 has there ("„" for 0x84), so that name finds
/// the code's glyph in a symbol map too (older Tamil fonts set letters
/// such as ஷ there, #1937), and so does U+F020 to U+F0FF, where text
/// from other programs keeps a symbol font's codes.
/// A glyph's advance (font units) as the shaper or the `hmtx` table gives
/// it, read as the signed number it was meant to be when it is far past
/// any real width: some older fonts store a small negative advance for a
/// mark drawn to the left of its origin (-5 stored as 65531), which
/// pushed every letter after it far away (#5240). An advance cannot be
/// four em wide.
pub(crate) fn signed_advance(face: &ttf_parser::Face, raw: i32) -> i32 {
    let em = i32::from(face.units_per_em()).max(16);
    if raw >= 0x8000 && raw > 4 * em {
        raw - 0x1_0000
    } else {
        raw
    }
}

pub(crate) fn face_glyph(face: &ttf_parser::Face, c: char) -> Option<ttf_parser::GlyphId> {
    if !has_outlines(face) {
        return None;
    }
    let symbol = |c: char| {
        // The code typed, or the place the symbol map keeps it at, as
        // text from other programs holds it (U+F084 for 0x84).
        let cp = match c as u32 {
            cp @ 0x20..=0xFF => cp,
            cp @ 0xF020..=0xF0FF => cp - 0xF000,
            _ => return None,
        };
        face.tables()
            .cmap?
            .subtables
            .into_iter()
            .filter(|s| s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0)
            .find_map(|s| s.glyph_index(0xF000 + cp).or_else(|| s.glyph_index(cp)))
            .filter(|g| g.0 != 0)
    };
    face.glyph_index(c)
        .or_else(|| cp1252_twin(c).and_then(|t| face.glyph_index(t)))
        .or_else(|| symbol(c))
        .or_else(|| cp1252_twin(c).and_then(symbol))
        .filter(|g| !picture_only(face, *g))
}

/// The glyph is only a picture (a colour font's bitmap with an empty
/// outline, as in sbix fonts that carry a glyf table of blanks).
fn picture_only(face: &ttf_parser::Face, g: ttf_parser::GlyphId) -> bool {
    struct Any(bool);
    impl ttf_parser::OutlineBuilder for Any {
        fn move_to(&mut self, _: f32, _: f32) {
            self.0 = true;
        }
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
    let t = face.tables();
    if t.cbdt.is_none() && t.sbix.is_none() {
        return false;
    }
    let mut any = Any(false);
    face.outline_glyph(g, &mut any);
    !any.0 && face.glyph_raster_image(g, u16::MAX).is_some()
}

/// The face draws its letters as outlines. A colour font made only of
/// pictures (Noto Color Emoji: CBDT, no glyf or CFF table) has none: text
/// in it was drawn as nothing, on screen, in print and in PDF files, so
/// its letters are taken from a font that draws them.
pub(crate) fn has_outlines(face: &ttf_parser::Face) -> bool {
    let t = face.tables();
    t.glyf.is_some() || t.cff.is_some() || t.cff2.is_some()
}

/// Sans-serif families found on many computers, tried in turn for text
/// in a family that is missing with none of its stand-ins installed.
const TEXT_FACES: &[&str] = &[
    "Noto Sans",
    "Open Sans",
    "Roboto",
    "Ubuntu",
    "Cantarell",
    "Droid Sans",
    "Verdana",
    "Segoe UI",
    "Helvetica",
    "Helvetica Neue",
    "FreeSans",
    "Bitstream Vera Sans",
];

/// The face draws the basic Latin letters as outlines.
fn draws_latin(db: &fontdb::Database, id: fontdb::ID) -> bool {
    db.with_face_data(id, |d, i| {
        ttf_parser::Face::parse(d, i)
            .ok()
            .filter(has_outlines)
            .is_some_and(|f| "AZaz09".chars().all(|c| face_glyph(&f, c).is_some()))
    })
    .unwrap_or(false)
}

/// See [`FontSystem::text_face`]: the first of [`TEXT_FACES`] installed
/// that draws Latin letters, else the system's sans-serif face, else the
/// first face that draws them, upright (or italic, as asked) of the
/// weight asked for when there is one; `None` when no face does.
fn find_text_face(db: &fontdb::Database, bold: bool, italic: bool) -> Option<fontdb::ID> {
    let weight = if bold {
        fontdb::Weight::BOLD
    } else {
        fontdb::Weight::NORMAL
    };
    let style = if italic {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    };
    let query = |family: fontdb::Family| {
        db.query(&fontdb::Query {
            families: &[family],
            weight,
            stretch: fontdb::Stretch::Normal,
            style,
        })
    };
    let named = TEXT_FACES
        .iter()
        .map(|n| fontdb::Family::Name(n))
        .chain([fontdb::Family::SansSerif]);
    for family in named {
        if let Some(id) = query(family).filter(|id| draws_latin(db, *id)) {
            return Some(id);
        }
    }
    // Lower is better: a sans-serif of the style asked for, then any
    // face of that style, then any face.
    let rank = |f: &fontdb::FaceInfo| {
        let fits = (f.style == fontdb::Style::Normal) != italic && (f.weight.0 >= 600) == bold;
        let sans = f.families.iter().any(|(n, _)| {
            let n = n.to_lowercase();
            n.contains("sans") && !n.contains("mono")
        });
        match (fits, sans) {
            (true, true) => 0,
            (true, false) => 1,
            _ => 2,
        }
    };
    let mut best: Option<(u8, fontdb::ID)> = None;
    for f in db.faces() {
        let r = rank(f);
        if best.is_none_or(|(b, _)| r < b) && draws_latin(db, f.id) {
            if r == 0 {
                return Some(f.id);
            }
            best = Some((r, f.id));
        }
    }
    best.map(|(_, id)| id)
}

/// A letter of a symbol-encoded family as the character it draws; others
/// unchanged.
pub fn symbol_to_unicode(c: char) -> char {
    let code = match c as u32 {
        n @ 0x20..=0xFF => n,
        n @ 0xF020..=0xF0FF => n - 0xF000,
        _ => return c,
    };
    match SYMBOL_ENCODING.get(code as usize - 0x20) {
        Some(&u) if u != 0 => char::from_u32(u as u32).unwrap_or(c),
        _ => c,
    }
}

/// The script a letter is written in, for cutting text into runs one
/// shaper takes: `None` for what every script shares (spaces, digits,
/// punctuation, marks), which stays with the letters around it. Only the
/// scripts whose shaping depends on it are told apart.
fn script_of(c: char) -> Option<u8> {
    Some(match c as u32 {
        0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF => 1,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => 2,
        0x0400..=0x052F => 3,
        0x0900..=0x0963 | 0x0966..=0x097F | 0xA8E0..=0xA8FF => 10,
        0x0980..=0x09FF => 11,
        0x0A00..=0x0A7F => 12,
        0x0A80..=0x0AFF => 13,
        0x0B00..=0x0B7F => 14,
        0x0B80..=0x0BFF => 15,
        0x0C00..=0x0C7F => 16,
        0x0C80..=0x0CFF => 17,
        0x0D00..=0x0D7F => 18,
        0x0D80..=0x0DFF => 19,
        0x0E00..=0x0E7F => 20,
        0x0E80..=0x0EFF => 21,
        0x0F00..=0x0FFF => 22,
        0x1000..=0x109F => 23,
        0x1780..=0x17FF => 24,
        _ => return None,
    })
}

/// A letter of a right-to-left script (Hebrew, Arabic and their forms,
/// Syriac, Thaana, N'Ko, and the historic and newer ones in the planes
/// above: Adlam, Hanifi Rohingya and others).
pub fn right_to_left(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
    )
}

/// `text` cut into runs of one direction, in the order they are seen,
/// each with its bidirectional level: the Unicode bidirectional
/// algorithm, the text's first strong letter setting its direction, or
/// right to left for a paragraph set to run right to left (`rtl`). Text
/// without right-to-left letters in a left-to-right paragraph is one
/// left-to-right run (`None`).
fn bidi_runs(text: &str, rtl: bool) -> Option<Vec<(Range<usize>, u8)>> {
    if !rtl && !text.chars().any(right_to_left) {
        return None;
    }
    let base = rtl.then_some(unicode_bidi::Level::rtl());
    let info = unicode_bidi::BidiInfo::new(text, base);
    let mut out: Vec<(Range<usize>, u8)> = Vec::new();
    for (i, c) in text.char_indices() {
        let level = info.levels.get(i).map_or(0, |l| l.number());
        let end = i + c.len_utf8();
        match out.last_mut() {
            Some((r, l)) if *l == level => r.end = end,
            _ => out.push((i..end, level)),
        }
    }
    Some(out)
}

/// The bidirectional level of every character of `spans`' text taken
/// together (counted as [`FontSystem::shape_paragraphs`] counts them,
/// newlines included), each paragraph on its own with its direction
/// (`rtl_of`), or `None` when no paragraph has right-to-left letters or
/// runs right to left. A paragraph with neither gets [`NO_LEVEL`]. The
/// levels come from the whole paragraph, not one span at a time: a
/// bracket, quote mark or number in its own span (another font or
/// colour) between Persian or Arabic words took the direction of its
/// span alone and was put on the wrong side (#5249).
fn paragraph_levels(spans: &[TextSpan], rtl_of: &dyn Fn(usize) -> bool) -> Option<Vec<u8>> {
    let all: String = spans.iter().map(|s| s.text.as_str()).collect();
    let pieces: Vec<&str> = all.split('\n').collect();
    if !pieces
        .iter()
        .enumerate()
        .any(|(i, p)| rtl_of(i) || p.chars().any(right_to_left))
    {
        return None;
    }
    let mut out: Vec<u8> = Vec::with_capacity(all.len());
    for (i, piece) in pieces.iter().enumerate() {
        if i > 0 {
            out.push(NO_LEVEL);
        }
        match bidi_runs(piece, rtl_of(i)) {
            Some(runs) => {
                for (r, l) in runs {
                    out.extend(std::iter::repeat_n(l, piece[r].chars().count()));
                }
            }
            None => out.extend(std::iter::repeat_n(NO_LEVEL, piece.chars().count())),
        }
    }
    Some(out)
}

/// See [`paragraph_levels`]: a character of a paragraph with no
/// right-to-left letter, whose direction the shaper takes from its
/// script.
const NO_LEVEL: u8 = u8::MAX;

/// The order glyphs on a line are seen in, from their bidirectional
/// levels (in text order): from the highest level down to the lowest odd
/// one, every stretch at that level or above turns round. Spaces at the
/// line's end take the line's lowest level, as the paragraph's direction
/// does there. `None` when the line holds no right-to-left glyph (the
/// order is the text's).
fn display_order(glyphs: &[Glyph]) -> Option<Vec<usize>> {
    if glyphs.iter().all(|g| g.level == 0) {
        return None;
    }
    let base = glyphs.iter().map(|g| g.level).min().unwrap_or(0);
    let mut levels: Vec<u8> = glyphs.iter().map(|g| g.level).collect();
    for (l, g) in levels.iter_mut().zip(glyphs).rev() {
        if !g.ch.is_whitespace() {
            break;
        }
        *l = base;
    }
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    let top = levels.iter().copied().max().unwrap_or(0);
    let lowest_odd = levels
        .iter()
        .copied()
        .filter(|l| l % 2 == 1)
        .min()
        .unwrap_or(top + 1);
    let mut level = top;
    while level >= lowest_odd && level > 0 {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]] >= level {
                let start = i;
                while i < order.len() && levels[order[i]] >= level {
                    i += 1;
                }
                order[start..i].reverse();
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    Some(order)
}

/// One line of `text` as it is seen, its characters from left to right:
/// the Unicode bidirectional algorithm, the first strong letter setting
/// the direction, so the words of a Hebrew or Arabic name run from right
/// to left and brackets inside them turn round. For a user interface
/// whose text fields lay characters out in typed order (d#2122). `None`
/// when the text holds no right-to-left letter.
pub fn seen_order(text: &str) -> Option<String> {
    seen_units(text, false)
}

/// A displayed character and the location and direction of its source
/// character. The index counts characters in the original string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenChar {
    pub ch: char,
    pub index: usize,
    pub rtl: bool,
}

/// Like [`seen_order`], keeping each character's original index so an editor
/// can use the display order for its caret and the original order for edits.
pub fn seen_chars(text: &str) -> Option<Vec<SeenChar>> {
    if !text.chars().any(right_to_left) {
        return None;
    }
    use unicode_bidi::{BidiInfo, Level};
    let info = BidiInfo::new(text, None);
    let chars: Vec<_> = text.char_indices().collect();
    let mut levels: Vec<_> = chars
        .iter()
        .map(|(byte, _)| info.levels.get(*byte).copied().unwrap_or_else(Level::ltr))
        .collect();
    let base = if begins_right_to_left(text) {
        Level::rtl()
    } else {
        Level::ltr()
    };
    // Trailing spaces belong to the line's base direction, as in seen_order.
    for ((_, ch), level) in chars.iter().zip(levels.iter_mut()).rev() {
        if !ch.is_whitespace() {
            break;
        }
        *level = base;
    }
    Some(
        BidiInfo::reorder_visual(&levels)
            .into_iter()
            .filter_map(|index| {
                let ch = chars.get(index)?.1;
                let rtl = levels.get(index)?.is_rtl();
                Some(SeenChar {
                    ch: if rtl { mirror_bracket(ch) } else { ch },
                    index,
                    rtl,
                })
            })
            .collect(),
    )
}

/// Whether the first strong letter sets a right-to-left base direction.
pub fn begins_right_to_left(text: &str) -> bool {
    text.chars().find_map(strong_direction) == Some(true)
}

/// One line of `text` as it is seen, for a toolkit that shapes each run
/// of right-to-left letters itself (from right to left) but places the
/// runs from left to right (#5151): the words run from right to left as
/// in [`seen_order`], while the letters of each word stay in typed order
/// for the shaper to turn. Interface texts in Arabic showed their words
/// left to right. `None` when the text holds no right-to-left letter.
pub fn seen_word_order(text: &str) -> Option<String> {
    seen_units(text, true)
}

/// [`seen_order`] and [`seen_word_order`]: the text's pieces in the order
/// they are seen; a piece is one character, or with `keep_words` a whole
/// run of right-to-left letters, left in typed order.
fn seen_units(text: &str, keep_words: bool) -> Option<String> {
    let runs = bidi_runs(text, false)?;
    // Each piece: its text, its level, whether it is a run of
    // right-to-left letters kept whole.
    let mut units: Vec<(String, u8, bool)> = Vec::new();
    for (range, level) in runs {
        for c in text[range].chars() {
            let word = keep_words && right_to_left(c);
            match units.last_mut() {
                Some((t, l, true)) if word && *l == level => t.push(c),
                _ => units.push((c.to_string(), level, word)),
            }
        }
    }
    let base = if text.chars().find_map(strong_direction) == Some(true) {
        1
    } else {
        0
    };
    // Spaces at the end take the paragraph's level, as on a line.
    for (t, l, _) in units.iter_mut().rev() {
        if !t.chars().all(char::is_whitespace) {
            break;
        }
        *l = base;
    }
    let top = units.iter().map(|u| u.1).max().unwrap_or(0);
    let lowest_odd = units
        .iter()
        .map(|u| u.1)
        .filter(|l| l % 2 == 1)
        .min()
        .unwrap_or(top + 1);
    let mut level = top;
    while level >= lowest_odd && level > 0 {
        let mut i = 0;
        while i < units.len() {
            if units[i].1 >= level {
                let start = i;
                while i < units.len() && units[i].1 >= level {
                    i += 1;
                }
                units[start..i].reverse();
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    Some(
        units
            .into_iter()
            .map(|(t, l, word)| {
                if l % 2 == 1 && !word {
                    t.chars().map(mirror_bracket).collect()
                } else {
                    t
                }
            })
            .collect(),
    )
}

/// Whether `c` is a strong right-to-left letter (`Some(true)`), a strong
/// left-to-right one (`Some(false)`) or neither.
fn strong_direction(c: char) -> Option<bool> {
    if right_to_left(c) && c.is_alphabetic() {
        Some(true)
    } else if c.is_alphabetic() {
        Some(false)
    } else {
        None
    }
}

/// The bracket that faces the other way, for text seen right to left.
fn mirror_bracket(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '\u{AB}' => '\u{BB}',
        '\u{BB}' => '\u{AB}',
        other => other,
    }
}

/// `text` cut where its script changes (see [`script_of`]); what the
/// scripts share goes with the run before it, or the first one at the
/// start. Text with right-to-left letters stays whole: it is shaped as
/// one run as before.
fn script_runs(text: &str) -> Vec<Range<usize>> {
    let whole = || std::iter::once(0..text.len()).collect::<Vec<_>>();
    if text.is_ascii() || text.chars().any(right_to_left) {
        return whole();
    }
    let mut runs: Vec<(Range<usize>, Option<u8>)> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let sc = script_of(c);
        match runs.last_mut() {
            Some(last) if sc.is_none() || last.1.is_none() || last.1 == sc => {
                last.0.end = end;
                if last.1.is_none() {
                    last.1 = sc;
                }
            }
            _ => runs.push((i..end, sc)),
        }
    }
    if runs.len() < 2 {
        return whole();
    }
    runs.into_iter().map(|r| r.0).collect()
}

/// A conjunct linker: the virama of the scripts whose consonants it
/// joins into conjuncts and half forms (Devanagari, Bengali, Gujarati,
/// Oriya, Telugu, Malayalam: the Unicode property Indic_Conjunct_Break
/// = Linker).
fn linker(c: char) -> bool {
    matches!(
        c,
        '\u{094D}' | '\u{09CD}' | '\u{0ACD}' | '\u{0B4D}' | '\u{0C4D}' | '\u{0D4D}'
    )
}

/// A letter of the Indian scripts' blocks (U+0900 to U+0DFF).
fn indic_letter(c: char) -> bool {
    matches!(c as u32, 0x0900..=0x0DFF) && c.is_alphabetic()
}

/// `c` after `prev` belongs to the syllable `prev` is in: a combining
/// mark (vowel sign, virama, nukta, anusvara, accent), a joiner, a
/// consonant of the same script after a linker, or a letter of the
/// Indian scripts after a zero width joiner. Text is never cut for
/// shaping, and lines never break, before such a character: a syllable
/// shaped in pieces loses its half forms and conjuncts and shows its
/// virama (#599). Plain ASCII text has none (see [`complex_text`]).
fn continues_syllable(prev: char, c: char) -> bool {
    use unicode_general_category::{get_general_category, GeneralCategory as G};
    if c.is_ascii() {
        return false;
    }
    matches!(
        get_general_category(c),
        G::NonspacingMark | G::SpacingMark | G::EnclosingMark
    ) || matches!(c, '\u{200C}' | '\u{200D}')
        || (linker(prev) && indic_letter(c) && (prev as u32 >> 7) == (c as u32 >> 7))
        || (prev == '\u{200D}' && indic_letter(c))
}

/// Two spans whose letters shape the same way: only their colours,
/// outlines, backgrounds, lines, paragraph or tracking differ, so they
/// can be shaped as one run (#911). The tracking only widens each
/// letter's advance, set per letter after shaping, so a letter given its
/// own spacing keeps the kerning with the letter before it (#2171).
fn shapes_alike(a: &TextSpan, b: &TextSpan) -> bool {
    a.font_family == b.font_family
        && a.size_pt == b.size_pt
        && a.bold == b.bold
        && a.italic == b.italic
        && a.baseline_shift_pt == b.baseline_shift_pt
        && a.offset_x_pct == b.offset_x_pct
        && a.width_pct == b.width_pct
        && a.angle_deg == b.angle_deg
        && a.features == b.features
        && a.position == b.position
        && a.all_caps == b.all_caps
        && a.enclosed == b.enclosed
        && a.variations == b.variations
}

/// The font draws a letter at U+00AD, the soft hyphen: a glyph of its own
/// (not the hyphen's) shaped like a letter, as older fonts made over the
/// Latin codes keep a letter of their script there (#5202). The glyph may
/// sit in the Unicode map or, for a font with a symbol map beside it, at
/// the symbol code. A soft hyphen proper is a dash, much wider than tall,
/// and stays out of sight. Older Tamil faces draw their letters small in
/// the em (Senthamil's ஷ is well under a third of it), so the test is the
/// glyph's shape, not its size.
fn soft_hyphen_is_letter(face: &ttf_parser::Face) -> bool {
    let symbol = || {
        face.tables().cmap.and_then(|c| {
            c.subtables
                .into_iter()
                .filter(|s| s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0)
                .find_map(|s| s.glyph_index(0xF0AD).or_else(|| s.glyph_index(0xAD)))
        })
    };
    let Some(g) = face.glyph_index('\u{AD}').or_else(symbol) else {
        return false;
    };
    if g.0 == 0 || face.glyph_index('-') == Some(g) {
        return false;
    }
    let Some(b) = face.glyph_bounding_box(g) else {
        return false;
    };
    let tall = f64::from(b.y_max) - f64::from(b.y_min);
    let wide = f64::from(b.x_max) - f64::from(b.x_min);
    tall > f64::from(face.units_per_em()) / 8.0 && tall > wide * 0.45
}

/// Text in which a character may continue the syllable before it: any
/// text but plain ASCII, the only text the syllable checks are skipped
/// for (every frame of editing lays text out, #599).
fn complex_text(text: &str) -> bool {
    !text.is_ascii()
}

/// Characters drawn with the face of the letter before them: spaces,
/// controls, joiners, variation selectors and combining marks.
fn inherits_face(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c,
            '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200B}'..='\u{200F}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}')
}

/// Families made for the script of `c`, best first, tried before any
/// other face when a span's font lacks the letter. Missing ones are
/// skipped (or asked for, when the application offers them).
fn script_fonts(c: char) -> &'static [&'static str] {
    match c as u32 {
        // Kana, then the CJK ideographs, punctuation and full-width forms.
        0x3040..=0x30FF | 0x31F0..=0x31FF => &[
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "Source Han Sans JP",
            "IPAGothic",
            "IPAPGothic",
            "Yu Gothic",
            "Meiryo",
            "Hiragino Sans",
            "Noto Sans CJK SC",
            "Noto Sans SC",
        ],
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => &[
            "Noto Sans CJK KR",
            "Noto Sans KR",
            "Source Han Sans KR",
            "Malgun Gothic",
            "NanumGothic",
            "Gulim",
            "Apple SD Gothic Neo",
            "UnDotum",
        ],
        0x2E80..=0x2FFF
        | 0x3000..=0x303F
        | 0x3100..=0x312F
        | 0x3190..=0x31EF
        | 0x3200..=0x9FFF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF
        | 0x20000..=0x3FFFF => &[
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "WenQuanYi Zen Hei",
            "WenQuanYi Micro Hei",
            "Droid Sans Fallback",
            "SimSun",
            "SimHei",
            "PingFang SC",
            "Hiragino Sans GB",
            "Noto Sans CJK TC",
            "Noto Sans TC",
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "IPAGothic",
        ],
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            &[
                "Noto Sans Arabic",
                "Noto Naskh Arabic",
                "DejaVu Sans",
                "Arial",
                "Tahoma",
                "Geeza Pro",
            ]
        }
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => &[
            "Noto Sans Hebrew",
            "DejaVu Sans",
            "Arial",
            "Arial Hebrew",
            "Tahoma",
        ],
        0x0E00..=0x0E7F => &[
            "Noto Sans Thai",
            "Noto Sans Thai UI",
            "Tahoma",
            "Leelawadee UI",
            "Thonburi",
            "Garuda",
            "Loma",
        ],
        0x0900..=0x097F | 0xA8E0..=0xA8FF => &[
            "Noto Sans Devanagari",
            "Nirmala UI",
            "Mangal",
            "Lohit Devanagari",
        ],
        0x0980..=0x09FF => &["Noto Sans Bengali", "Nirmala UI", "Vrinda", "Lohit Bengali"],
        0x0A00..=0x0D7F => &[
            "Nirmala UI",
            "Noto Sans Tamil",
            "Noto Sans Telugu",
            "Noto Sans Kannada",
            "Noto Sans Malayalam",
            "Noto Sans Gujarati",
            "Noto Sans Gurmukhi",
            "Latha",
            "Gautami",
            "Tunga",
            "Kartika",
            "Shruti",
            "Raavi",
        ],
        // Cyrillic and Cyrillic Extended (Russian, Ukrainian, Belarusian,
        // Serbian, Bulgarian, Kazakh, Kyrgyz, Mongolian).
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => &[
            "Arial",
            "Segoe UI",
            "Calibri",
            "Tahoma",
            "Liberation Sans",
            "DejaVu Sans",
            "Noto Sans",
            "FreeSans",
        ],
        // Greek and Greek Extended.
        0x0370..=0x03FF | 0x1F00..=0x1FFF => &[
            "Arial",
            "Segoe UI",
            "Calibri",
            "Tahoma",
            "Liberation Sans",
            "DejaVu Sans",
            "Noto Sans",
        ],
        // Armenian and Georgian.
        0x0530..=0x058F | 0x10A0..=0x10FF | 0x1C90..=0x1CBF | 0x2D00..=0x2D2F => &[
            "Sylfaen",
            "Segoe UI",
            "DejaVu Sans",
            "Noto Sans Armenian",
            "Noto Sans Georgian",
            "Arial",
        ],
        // Latin Extended (Central European, Turkish, Vietnamese, Baltic).
        0x0100..=0x024F | 0x1E00..=0x1EFF => &[
            "Arial",
            "Segoe UI",
            "Calibri",
            "Tahoma",
            "Liberation Sans",
            "DejaVu Sans",
            "Noto Sans",
        ],
        _ => &[
            "DejaVu Sans",
            "Noto Sans",
            "Liberation Sans",
            "FreeSans",
            "Noto Sans Symbols",
            "Noto Sans Symbols 2",
            "DejaVu Sans Mono",
        ],
    }
}

/// How many texts' outlines [`FontSystem::cached`] keeps: enough for a
/// map or a schematic with tens of thousands of labels (#4192).
const OUTLINES_KEPT: usize = 60_000;

/// How many outline points (path elements) [`FontSystem::cached`] keeps in
/// all, about 170 MB: the texts of a drawing of short labels all fit,
/// while one of long texts keeps as many as this holds.
const OUTLINE_POINTS_KEPT: usize = 3_000_000;

/// How many bytes of shaped glyphs [`FontSystem::shaped`] keeps in all
/// (each glyph holds its outline): a larger text is not kept (#4944).
const SHAPED_BYTES: usize = 64 << 20;

/// A text shaped: its glyphs in paragraphs (split at newlines), where
/// each paragraph starts in the concatenated span text, the number of
/// characters, and each span's metrics. Everything but the line breaking,
/// which the frame decides.
struct Shaped {
    paragraphs: Vec<Vec<Glyph>>,
    para_starts: Vec<usize>,
    /// The span of each paragraph's end mark (its newline; the last
    /// paragraph's is the span it starts in): an empty paragraph takes
    /// that span's size, as the line it is typed on (#4907).
    para_spans: Vec<usize>,
    total_chars: usize,
    metrics: Vec<Metrics>,
}

impl Shaped {
    #[cfg(test)]
    fn glyphs(&self) -> usize {
        self.paragraphs.iter().map(Vec::len).sum()
    }

    /// About how many bytes the shaped text takes: its glyphs with their
    /// outlines, an outline shared by several glyphs counted for each.
    fn bytes(&self) -> usize {
        let glyphs: usize = self
            .paragraphs
            .iter()
            .flatten()
            .map(|g| {
                std::mem::size_of::<Glyph>()
                    + std::mem::size_of_val(g.path.elements())
            })
            .sum();
        glyphs + self.metrics.len() * std::mem::size_of::<Metrics>() + 256
    }
}

/// One shaped glyph, positioned relative to the pen of its line.
#[derive(Clone)]
struct Glyph {
    /// Outline at the pen origin (x = 0, baseline y = 0), mm.
    path: Arc<BezPath>,
    advance: f64,
    x_offset: f64,
    y_offset: f64,
    /// How far the character is moved sideways from its place (its
    /// horizontal offset, mm), already in `path`: text fitted to a path
    /// moves it along the path instead (#3252).
    shift_x: f64,
    /// The character this glyph (cluster) starts; used for spaces and tabs.
    ch: char,
    /// Index of that character in the concatenated span text.
    char_idx: usize,
    /// One past the last character of its cluster.
    char_end: usize,
    /// Shaped right to left: its cluster's first character is at its
    /// right end.
    rtl: bool,
    /// Its bidirectional level (0 for left-to-right text, odd for right
    /// to left): lines hold glyphs in text order and are put in the order
    /// they are seen when placed (#628).
    level: u8,
    span: usize,
    /// No line breaks before this glyph: it is a further glyph of the
    /// cluster before it or continues its syllable (see
    /// [`continues_syllable`]).
    joins: bool,
    /// Width of a trailing hyphen if the line breaks after this glyph.
    hyphen_after: Option<Arc<HyphenGlyph>>,
    /// The font glyph behind the outline, for writers that keep text as
    /// text; `None` for markers without an outline.
    src: Option<Arc<GlyphSource>>,
    /// The paragraph's character spacing in `advance` (mm): the room it
    /// puts before the next letter, left out at the end of a line when
    /// the line is centred or set right (#2586).
    spacing: f64,
    /// On a cluster's first glyph, the rank of stretching the join after
    /// the cluster with a kashida (1 the best place, see
    /// [`kashida::rank`]); 0 when its letter does not join the next.
    kashida: u8,
    /// A kashida drawn before this cluster that lengthens its word
    /// whatever the line (Medium and High, #5210), in `advance` (mm).
    grow: f64,
}

/// Where a shaped glyph's outline comes from.
struct GlyphSource {
    font: tracedraw_core::document::text_outline::GlyphFont,
    gid: u16,
    /// From the glyph's space in ems to the outline at the pen origin
    /// (mm): size, baseline shift, slant and character angle.
    local: Affine,
    /// The characters of its cluster (empty for its further glyphs).
    text: String,
    /// The outline is the font's own glyph (not made bold by doubling).
    exact: bool,
}

#[derive(Clone)]
struct HyphenGlyph {
    path: BezPath,
    advance: f64,
}

/// Vertical metrics of a span's face at its size, mm.
#[derive(Debug, Clone, Copy, Default)]
struct Metrics {
    /// The font size, mm.
    size: f64,
    ascent: f64,
    /// The face's Windows ascent (`ascent` where it gives none): where
    /// the first line of a frame laid out that way hangs (#5143).
    win_ascent: f64,
    descent: f64,
    line_height: f64,
    /// The face's Windows ascent plus descent (ascent plus descent
    /// without its line gap when it has none): the character height of
    /// a text read from a .cdr file (#6689, #6845).
    char_height: f64,
    underline_pos: f64,
    strike_pos: f64,
}

impl Metrics {
    /// The height that a paragraph's spacing in percent of the
    /// character height is taken of: the face's line height, or, for a
    /// paragraph that says so, its ascent and descent alone (#6689).
    fn char_height_for(&self, ps: &ParagraphStyle) -> f64 {
        if ps.leading_without_gap {
            self.char_height
        } else {
            self.line_height
        }
    }
}

struct Line {
    glyphs: Vec<Glyph>,
    /// Trailing hyphen to draw when the line was broken inside a word.
    hyphen: Option<Arc<HyphenGlyph>>,
    metrics: Metrics,
    /// Last line of its paragraph (not justified).
    last_in_para: bool,
    para: usize,
    /// Index in the concatenated span text of the line's first character
    /// (the paragraph start for an empty line).
    start_char: usize,
    /// Where the line goes: its baseline, the pen x before alignment and
    /// the width it is aligned in (layout space, mm).
    y: f64,
    x0: f64,
    avail: f64,
    /// The left edge of its column (tab stops count from it).
    col_x: f64,
    /// Where the paragraph's drop cap and bullet go, on its first line.
    cap_x: Option<f64>,
    bullet_x: Option<f64>,
    /// The spaces that ended the line, left out of its width and its
    /// alignment; the caret still steps over them (#4014).
    trailing: Vec<Glyph>,
}

pub struct TextLayout {
    pub path: BezPath,
    /// Logical bounds, mm.
    pub bounds: Rect,
    pub glyphs: usize,
    /// True when paragraph text did not fit its frame.
    pub overflow: bool,
    /// Number of characters of the concatenated span text (in order, line
    /// breaks and tabs included) placed inside the frame before it
    /// overflowed. Equals the total character count for artistic text and
    /// for frames that hold all their text, so
    /// `tracedraw_core::split_spans_at(spans, fitted_chars)` gives the
    /// spans that stay in this frame and the spans that flow to the next.
    pub fitted_chars: usize,
    /// One entry per laid-out line: (x of the line start, baseline y), mm,
    /// in layout space (frame top or first baseline at y = 0, Y up).
    pub baselines: Vec<(f64, f64)>,
    /// One entry per laid-out line, in order: the character range it holds
    /// and the pen position before each of its characters (for carets).
    pub lines: Vec<LineBox>,
    /// The glyphs as fonts draw them and the other marks, filled in by
    /// [`FontSystem::glyph_layout`] only.
    glyph_layout: GlyphLayout,
    /// Vertical text: `path`, `bounds` and the glyphs are laid out in
    /// columns (down from the top right, columns going left), while
    /// `lines` and `baselines` describe the written lines as if
    /// horizontal; [`TextLayout::line_frame`] maps those into the columns.
    pub vertical: bool,
    /// Vertical text whose columns go left to right (#1986): each written
    /// line is placed mirrored across its own band, so its baseline goes
    /// up (`baselines` and `lines` grow from 0) and the columns run right
    /// from the frame's left edge, the letters keeping their orientation.
    pub columns_left_to_right: bool,
    /// Text on a path: how the straight line of `lines` is laid along the
    /// path, so carets, selections and clicks follow the letters (#2423).
    pub on_path: Option<PathPlacement>,
}

/// How the one line of a text on a path is laid along its baseline: a
/// point of the straight line (x along it, y up from its baseline) goes
/// where [`place_on_path`] puts the letters standing there.
#[derive(Debug, Clone)]
pub struct PathPlacement {
    baseline: tracedraw_core::document::Baseline,
    /// Arc length where the line's left end lands.
    start: f64,
    /// The line's left end, x, and its baseline, y, in the straight layout.
    line_x0: f64,
    line_y: f64,
    /// The line's length along the path.
    width: f64,
    lift: f64,
    flip: bool,
    orientation: PathTextOrientation,
    /// The middle of the path's box, which radial letters line up with.
    centre: Point,
}

impl PathPlacement {
    /// The point of the straight layout `p` as placed along the path.
    pub fn place(&self, p: Point) -> Option<Point> {
        let (at, dir) = self.baseline.at(self.start + p.x - self.line_x0)?;
        let flip = if self.flip { -1.0 } else { 1.0 };
        let local = Point::new(0.0, flip * (p.y - self.line_y + self.lift));
        Some(
            Affine::translate(at.to_vec2())
                * path_letter_frame(self.orientation, dir, at, self.centre)
                * local,
        )
    }

    /// The point of the straight layout placed nearest the point `p`
    /// beside the path: along it for x, away from it for y.
    pub fn unplace(&self, p: Point) -> Option<Point> {
        let (s, d) = self.baseline.nearest(p)?;
        let d = if self.flip { -d } else { d };
        // Round a closed path the letters go on past its end from its
        // start: a point there is that far along the line, not a whole
        // round back (#2714: the letters past the path's start could not
        // be clicked or selected). Measured from the line's middle, a
        // point is placed on the nearer side of the gap.
        let mut along = s - self.start;
        let total = self.baseline.length();
        if self.baseline.is_closed() && total > 0.0 {
            let middle = self.width / 2.0;
            along = (along - middle + total / 2.0).rem_euclid(total) - total / 2.0 + middle;
        }
        Some(Point::new(
            self.line_x0 + along,
            self.line_y + d - self.lift,
        ))
    }
}

impl TextLayout {
    /// A point of the space of `lines` and `baselines` where it is drawn:
    /// along the path for text on a path, else where it is.
    pub fn placed(&self, p: Point) -> Point {
        self.on_path
            .as_ref()
            .and_then(|pp| pp.place(p))
            .unwrap_or(p)
    }

    /// From the space of `lines` and `baselines` to the space of `path`:
    /// the identity, or the quarter turn of vertical text.
    pub fn line_frame(&self) -> Affine {
        if self.vertical {
            tracedraw_core::document::vertical_line_frame()
        } else {
            Affine::IDENTITY
        }
    }
}

/// Caret geometry of one laid-out line, mm, in layout space (Y up).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineBox {
    /// Index of the line's first character in the concatenated span text.
    pub start_char: usize,
    /// One past the line's last character (the newline that ends a
    /// paragraph is not part of the line).
    pub end_char: usize,
    pub baseline: f64,
    pub ascent: f64,
    pub descent: f64,
    /// Pen x before each character from `start_char` to `end_char`, then
    /// after the last one: `end_char - start_char + 1` entries. The caret
    /// sits there; before a right-to-left character it is the right end.
    pub edges: Vec<f64>,
    /// The left x of each character's own glyph (a share of it for a
    /// cluster), `end_char - start_char` entries. Unlike `edges` it holds
    /// in right-to-left text too, where the glyphs run the other way and
    /// one character's end is not the next one's start (#474).
    pub starts: Vec<f64>,
    /// The right x of each character's own glyph, `end_char - start_char`
    /// entries: with `starts`, the stretch a selection highlights.
    pub ends: Vec<f64>,
    /// The paragraph's drop cap, on its first line: the right x of the
    /// letter, the y of its baseline, lines below, and how many
    /// characters it holds (a letter and its marks). They are the line's
    /// first characters, clicked anywhere on the letter (#2576).
    pub cap: Option<(f64, f64, usize)>,
    /// The left edge of the line's column, where its tab stops count
    /// from (#5347).
    pub col_x: f64,
}

impl LineBox {
    /// The left and right ends of the line's carets: right-to-left text
    /// runs its edges the other way.
    pub fn x_range(&self) -> (f64, f64) {
        let a = self.edges.iter().copied().reduce(f64::min).unwrap_or(0.0);
        let b = self.edges.iter().copied().reduce(f64::max).unwrap_or(a);
        (a, b)
    }
}

impl TextLayout {
    /// Caret position for the character index `idx`: (x, baseline, ascent,
    /// descent) in layout space. Past the end of the text the caret sits
    /// after the last character.
    pub fn caret(&self, idx: usize) -> Option<(f64, f64, f64, f64)> {
        let line = self
            .lines
            .iter()
            .find(|l| idx >= l.start_char && idx < l.end_char)
            .or_else(|| self.lines.iter().rev().find(|l| idx >= l.start_char))
            .or_else(|| self.lines.first())?;
        let i = idx
            .saturating_sub(line.start_char)
            .min(line.edges.len().saturating_sub(1));
        let x = line.edges.get(i).copied()?;
        Some((x, line.baseline, line.ascent, line.descent))
    }

    /// Character index nearest to the layout-space point `p`: the line
    /// whose vertical band holds `p.y` (the nearest one outside all bands;
    /// of the parts of a line split around a wrap object, the one nearest
    /// `p.x`) and the nearest character edge on that line.
    pub fn hit_char(&self, p: Point) -> Option<usize> {
        let x_gap = |l: &LineBox| {
            let (a, b) = l.x_range();
            if p.x < a {
                a - p.x
            } else if p.x > b {
                p.x - b
            } else {
                0.0
            }
        };
        // On a drop cap, below its first line too: its character.
        let on_cap = self.lines.iter().find_map(|l| {
            let (right, base, chars) = l.cap?;
            let left = l.starts.first().copied().unwrap_or(right);
            (p.x >= left && p.x <= right && p.y <= l.baseline + l.ascent && p.y >= base)
                .then_some((l, left, right, chars))
        });
        if let Some((l, left, right, chars)) = on_cap {
            // The caret goes before or after it, by the nearer half.
            let after = p.x > (left + right) / 2.0;
            return Some(l.start_char + if after { chars } else { 0 });
        }
        let in_band = self
            .lines
            .iter()
            .filter(|l| p.y <= l.baseline + l.ascent && p.y >= l.baseline - l.descent)
            .min_by(|a, b| x_gap(a).total_cmp(&x_gap(b)));
        let line = in_band.or_else(|| {
            self.lines.iter().min_by(|a, b| {
                let da = (a.baseline - p.y).abs();
                let db = (b.baseline - p.y).abs();
                da.total_cmp(&db)
                    .then_with(|| x_gap(a).total_cmp(&x_gap(b)))
            })
        })?;
        let (i, _) = line.edges.iter().enumerate().min_by(|(_, a), (_, b)| {
            let da = (*a - p.x).abs();
            let db = (*b - p.x).abs();
            da.total_cmp(&db)
        })?;
        Some(line.start_char + i)
    }

    /// Index of the line holding the character index `idx`.
    pub fn line_of(&self, idx: usize) -> Option<usize> {
        self.lines
            .iter()
            .position(|l| idx >= l.start_char && idx < l.end_char)
            .or_else(|| self.lines.iter().rposition(|l| idx >= l.start_char))
    }
}

/// The folders of the system fonts on Android: the system's own, then
/// the ones a device maker or a product adds.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const ANDROID_FONT_DIRS: [&str; 3] = ["/system/fonts", "/product/fonts", "/vendor/fonts"];

/// The folders the operating system keeps its fonts in (and the user's
/// own font folders): the folders the font database reads at startup,
/// each once. A font under one of them counts as in it for the font
/// list's filter, whatever subfolder it lies in (#867).
///
/// Read once and kept: on Linux the list comes from the fontconfig
/// configuration, which is parsed in full (some milliseconds), and the
/// font list asked for it with every family it looked at.
pub fn system_font_roots() -> Vec<std::path::PathBuf> {
    static ROOTS: OnceLock<Vec<std::path::PathBuf>> = OnceLock::new();
    ROOTS.get_or_init(read_system_font_roots).clone()
}

/// The folders of `found` that are not the system's font folders (or
/// inside them), except those added to the font libraries (`library`):
/// the filter's Folders offer the Font Manager's folders, Installed fonts
/// already standing for the system's (#867).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn without_system_folders(
    mut found: Vec<std::path::PathBuf>,
    library: &[std::path::PathBuf],
    system: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    found.retain(|p| library.contains(p) || !system.iter().any(|s| p.starts_with(s)));
    found
}

/// [`system_font_roots`] read from the system now.
fn read_system_font_roots() -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    #[cfg(windows)]
    out.extend(windows_font_roots(&|name| std::env::var(name).ok()));
    #[cfg(target_os = "macos")]
    {
        out.push("/Library/Fonts".into());
        out.push("/System/Library/Fonts".into());
        out.extend(asset_font_roots(std::path::Path::new(
            "/System/Library/AssetsV2",
        )));
        out.push("/Network/Library/Fonts".into());
        if let Ok(home) = std::env::var("HOME") {
            out.push(std::path::PathBuf::from(home).join("Library").join("Fonts"));
        }
    }
    #[cfg(target_os = "android")]
    for dir in ANDROID_FONT_DIRS {
        out.push(dir.into());
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    out.extend(fontconfig_font_roots(&|name| std::env::var(name).ok()));
    // Adobe Fonts activated in Creative Cloud count as installed (#2741).
    #[cfg(any(windows, target_os = "macos"))]
    out.extend(adobe_font_dirs(&|name| std::env::var(name).ok()));
    let mut seen = std::collections::HashSet::new();
    out.retain(|dir| seen.insert(dir.clone()));
    out
}

/// The folders Windows keeps fonts in, the ones the font database reads:
/// the system's (`Fonts` under `SYSTEMROOT`, else `WINDIR`, else
/// `C:\Windows`) and the user's, local and roaming, under the profile's
/// `AppData` (and as `LOCALAPPDATA` and `APPDATA` name them). `var`
/// reads an environment variable (#867).
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_font_roots(var: &dyn Fn(&str) -> Option<String>) -> Vec<std::path::PathBuf> {
    let system = var("SYSTEMROOT").or_else(|| var("WINDIR")).map_or_else(
        || std::path::PathBuf::from("C:\\Windows"),
        std::path::PathBuf::from,
    );
    let mut out = vec![system.join("Fonts")];
    if let Some(profile) = var("USERPROFILE") {
        let app_data = std::path::PathBuf::from(profile).join("AppData");
        for kind in ["Local", "Roaming"] {
            out.push(
                app_data
                    .join(kind)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    for name in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(dir) = var(name) {
            out.push(
                std::path::PathBuf::from(dir)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    out
}

/// The folders of the fonts macOS downloads on demand, the ones the font
/// database reads: each `com_apple_MobileAsset_Font*` folder under
/// `assets` (`/System/Library/AssetsV2`), sorted. Each holds a subfolder
/// per font, so the fonts count as in the asset folder, not one folder
/// each (#867). None when `assets` cannot be read.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn asset_font_roots(assets: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(dir) = std::fs::read_dir(assets) else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = dir
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("com_apple_MobileAsset_Font")
        })
        .map(|entry| entry.path())
        .collect();
    out.sort();
    out
}

/// The folders fontconfig lists for fonts, read the way the font database
/// reads them: the file `FONTCONFIG_FILE` names alone, else the user's
/// `fontconfig/fonts.conf` under `XDG_CONFIG_HOME` (`~/.config`) or,
/// without one, `/etc/fonts/local.conf`, and `/etc/fonts/fonts.conf`
/// after either; the usual folders when the configuration lists none.
/// `var` reads an environment variable (#867).
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn fontconfig_font_roots(var: &dyn Fn(&str) -> Option<String>) -> Vec<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let home = var("HOME").map(PathBuf::from);
    let mut config = fontconfig_parser::FontConfig::default();
    if let Some(file) = var("FONTCONFIG_FILE") {
        let _ = config.merge_config(Path::new(&file));
    } else {
        let user = var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        let read_global = match user {
            Some(dir) => config
                .merge_config(&dir.join("fontconfig").join("fonts.conf"))
                .is_err(),
            None => true,
        };
        if read_global {
            let _ = config.merge_config(Path::new("/etc/fonts/local.conf"));
        }
        let _ = config.merge_config(Path::new("/etc/fonts/fonts.conf"));
    }
    let mut out: Vec<PathBuf> = config
        .dirs
        .into_iter()
        .filter_map(|dir| match dir.path.strip_prefix("~") {
            Ok(rest) => home.as_ref().map(|h| h.join(rest)),
            Err(_) => Some(dir.path),
        })
        .collect();
    if out.is_empty() {
        out.push("/usr/share/fonts".into());
        out.push("/usr/local/share/fonts".into());
        if let Some(home) = home {
            out.push(home.join(".fonts"));
            out.push(home.join(".local").join("share").join("fonts"));
        }
    }
    out
}

/// The folders Creative Cloud keeps the Adobe Fonts it activates in
/// (#2741): `Adobe\CoreSync\plugins\livetype` under the roaming
/// `APPDATA` on Windows, under `~/Library/Application Support` on macOS,
/// in its hidden `.r` folder (`r` in older versions). Windows' font
/// registry does not list them and their files have no extension, so
/// neither the font database nor the installed fonts' list finds them.
/// `var` reads an environment variable.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn adobe_font_dirs(var: &dyn Fn(&str) -> Option<String>) -> Vec<std::path::PathBuf> {
    let mut bases = Vec::new();
    if let Some(app_data) = var("APPDATA") {
        bases.push(std::path::PathBuf::from(app_data));
    }
    if let Some(home) = var("HOME") {
        bases.push(
            std::path::PathBuf::from(home)
                .join("Library")
                .join("Application Support"),
        );
    }
    let mut out = Vec::new();
    for base in bases {
        let livetype = base
            .join("Adobe")
            .join("CoreSync")
            .join("plugins")
            .join("livetype");
        for name in [".r", "r"] {
            out.push(livetype.join(name));
        }
    }
    out
}

/// Whether `head`, a file's first bytes, starts a font: OpenType with
/// outlines or curves, TrueType or a collection.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn starts_a_font(head: &[u8]) -> bool {
    matches!(
        head.get(..4),
        Some(b"OTTO") | Some(b"true") | Some(b"ttcf") | Some([0, 1, 0, 0])
    )
}

/// Add the font files right in `dirs` whatever their names, as Adobe's
/// have no extension (#2741), when no loaded face comes from them yet.
/// Files that do not start as a font (its lists and settings) are left.
/// Gives the number of faces added.
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn load_font_files_in(db: &mut fontdb::Database, dirs: &[std::path::PathBuf]) -> usize {
    use std::io::Read;
    let loaded: std::collections::HashSet<std::path::PathBuf> = db
        .faces()
        .filter_map(|f| match &f.source {
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some(p.clone()),
            fontdb::Source::Binary(_) => None,
        })
        .collect();
    let mut added = 0;
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|k| k.is_file()) || loaded.contains(&path) {
                continue;
            }
            let mut head = [0u8; 4];
            let is_font = std::fs::File::open(&path)
                .and_then(|mut f| f.read_exact(&mut head))
                .is_ok()
                && starts_a_font(&head);
            if is_font {
                added += load_source(db, fontdb::Source::File(path)).len();
            }
        }
    }
    added
}

/// The folder `file` counts as in: the deepest of `roots` it lies
/// under, else the folder it is in (#867).
fn folder_under(
    file: &std::path::Path,
    roots: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    let parent = file.parent()?;
    let best = roots
        .iter()
        .filter(|r| parent.starts_with(r))
        .max_by_key(|r| r.components().count());
    Some(best.map_or_else(|| parent.to_path_buf(), Clone::clone))
}

impl FontSystem {
    fn load() -> Self {
        let mut db = fontdb::Database::new();
        #[cfg(not(target_arch = "wasm32"))]
        db.load_system_fonts();
        // The font database looks in no folder on Android: the system's
        // fonts (Roboto, Noto and the rest) are in these.
        #[cfg(target_os = "android")]
        for dir in ANDROID_FONT_DIRS {
            db.load_fonts_dir(dir);
        }
        // Fonts the database leaves out as unnamed (#1238).
        #[cfg(not(target_arch = "wasm32"))]
        load_code_page_named_in(&mut db, &system_font_roots());
        #[cfg(windows)]
        installed::match_registry(&mut db);
        // Type 1 fonts (.pfb with its .pfm) in the system's font folders,
        // as older Windows systems installed many (#193).
        #[cfg(not(target_arch = "wasm32"))]
        load_type1_in(&mut db, &system_font_roots());
        // Adobe Fonts activated in Creative Cloud (#2741), after the
        // registry's list, which does not name them.
        #[cfg(any(windows, target_os = "macos"))]
        {
            let added =
                load_font_files_in(&mut db, &adobe_font_dirs(&|name| std::env::var(name).ok()));
            if added > 0 {
                log::info!("{added} Adobe font faces added");
            }
        }
        // Faces the system draws whose files are no fonts the database
        // reads (#6638), after every file.
        #[cfg(windows)]
        system_drawn::load_missing(&mut db);
        if let Ok(extra) = EXTRA_FONTS.lock() {
            for data in extra.iter() {
                let source: Arc<dyn AsRef<[u8]> + Sync + Send> = data.clone();
                load_source(&mut db, fontdb::Source::Binary(source));
            }
        }
        Self::from_db(db)
    }

    /// A font system with no fonts, for tests that install their own.
    pub fn empty() -> Self {
        Self::from_db(fontdb::Database::new())
    }

    /// A font system over `db` (tests start from an empty one).
    fn from_db(db: fontdb::Database) -> Self {
        let mut families: Vec<String> = db
            .faces()
            .flat_map(|f| f.families.iter().map(|(n, _)| n.clone()))
            .collect();
        let mut legacy: HashMap<String, Vec<fontdb::ID>> = HashMap::new();
        let ids: Vec<fontdb::ID> = db.faces().map(|f| f.id).collect();
        for id in ids {
            for name in legacy_families(&db, id) {
                legacy.entry(name).or_default().push(id);
            }
        }
        families.extend(legacy.keys().cloned());
        families.sort();
        families.dedup();
        log::info!(
            "loaded {} font faces, {} families",
            db.len(),
            families.len()
        );
        FontSystem {
            db: RwLock::new(db),
            faces: Mutex::new(HashMap::new()),
            families: RwLock::new(families),
            document_families: RwLock::new(Vec::new()),
            carried: RwLock::new(Vec::new()),
            cache: std::array::from_fn(|_| RwLock::new(OutlineShard::default())),
            cached_points: AtomicUsize::new(0),
            laid: Mutex::new(std::collections::VecDeque::new()),
            shaped: Mutex::new(ShapedCache::default()),
            raw_glyphs: std::array::from_fn(|_| Mutex::new(RawGlyphShard::default())),
            offered: RwLock::new(Vec::new()),
            requests: Mutex::new((Vec::new(), Vec::new())),
            fallbacks: Mutex::new(HashMap::new()),
            text_faces: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
            legacy: RwLock::new(legacy),
            chosen: RwLock::new(HashMap::new()),
            roots: RwLock::new(Vec::new()),
            named: RwLock::new(Vec::new()),
        }
    }

    /// Draw text set in `family`, while it is not installed, with
    /// `with` (an installed family) for the rest of the session; `None`
    /// goes back to the automatic choice (#936). Views redraw.
    pub fn set_substitute(&self, family: &str, with: Option<&str>) {
        {
            let mut chosen = self.chosen.write().unwrap_or_else(|e| e.into_inner());
            match with {
                Some(w) if !w.is_empty() && w != family => {
                    chosen.insert(family.to_string(), w.to_string());
                }
                _ => {
                    chosen.remove(family);
                }
            }
        }
        self.fonts_changed();
    }

    /// The stand-in chosen for `family` with [`FontSystem::set_substitute`].
    pub fn chosen_substitute(&self, family: &str) -> Option<String> {
        self.chosen
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(family)
            .cloned()
    }

    /// Note the legacy family names of faces just loaded (see
    /// [`FontSystem::legacy`]); returns them.
    fn register_legacy(&self, ids: &[fontdb::ID]) -> Vec<String> {
        let mut names = Vec::new();
        {
            let db = self.db();
            let mut legacy = self.legacy.write().unwrap_or_else(|e| e.into_inner());
            for id in ids {
                for name in legacy_families(&db, *id) {
                    let faces = legacy.entry(name.clone()).or_default();
                    if !faces.contains(id) {
                        faces.push(*id);
                    }
                    names.push(name);
                }
            }
        }
        names.sort();
        names.dedup();
        if !names.is_empty() {
            let mut families = self.families.write().unwrap_or_else(|e| e.into_inner());
            families.extend(names.iter().cloned());
            families.sort();
            families.dedup();
        }
        names
    }

    /// The face of a legacy family name nearest the weight and style.
    fn legacy_face(
        &self,
        db: &fontdb::Database,
        family: &str,
        weight: fontdb::Weight,
        style: fontdb::Style,
    ) -> Option<fontdb::ID> {
        let legacy = self.legacy.read().unwrap_or_else(|e| e.into_inner());
        // Names differ in case between drawings and fonts ("SemiBold" and
        // "Semibold").
        let faces = legacy.get(family).or_else(|| {
            legacy
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(family))
                .map(|(_, v)| v)
        })?;
        faces
            .iter()
            .filter_map(|id| db.face(*id).map(|f| (*id, f)))
            .min_by_key(|(_, f)| {
                let off = (i32::from(f.weight.0) - i32::from(weight.0)).abs();
                off + if f.style == style { 0 } else { 1000 }
            })
            .map(|(id, _)| id)
    }

    /// Fonts were added: drop what was laid out or chosen without them.
    fn fonts_changed(&self) {
        for shard in &self.cache {
            if let Ok(mut c) = shard.write() {
                let removed: usize = c.outlines.values().map(|(p, _, _)| p.elements().len().max(1)).sum();
                c.outlines.clear();
                // A shard already cleared can be filled again while another
                // is locked. Subtract only the outlines removed here.
                if removed != 0 {
                    self.cached_points.fetch_sub(removed, Ordering::Relaxed);
                }
                c.measures.clear();
            }
        }
        for shard in &self.raw_glyphs {
            if let Ok(mut c) = shard.lock() {
                c.map.clear();
                c.order.clear();
            }
        }
        if let Ok(mut c) = self.laid.lock() {
            c.clear();
        }
        if let Ok(mut c) = self.shaped.lock() {
            c.clear();
        }
        if let Ok(mut f) = self.fallbacks.lock() {
            f.clear();
        }
        if let Ok(mut f) = self.text_faces.lock() {
            f.clear();
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Changes each time fonts are added or offered: a view drawn before
    /// may now draw its text with other faces.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Families the application can fetch on request (the browser build's
    /// font folder); installed ones are left out. Text set in one of them,
    /// in a family one of them stands in for, or holding letters only one
    /// of them has, asks for it while it draws with what is installed:
    /// [`FontSystem::take_font_requests`] hands the requests over and
    /// [`FontSystem::add_fonts`] brings the files in.
    pub fn offer_families(&self, families: &[String]) {
        let installed = self.families();
        let mut offered: Vec<String> = families
            .iter()
            .filter(|f| !f.is_empty() && !installed.contains(f))
            .cloned()
            .collect();
        offered.sort();
        offered.dedup();
        *self.offered.write().unwrap_or_else(|e| e.into_inner()) = offered;
        self.fonts_changed();
    }

    /// The families installed and the families offered, sorted: what a
    /// font list shows.
    pub fn available_families(&self) -> Vec<String> {
        let mut all = self.families();
        all.extend(
            self.offered
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .cloned(),
        );
        all.sort();
        all.dedup();
        all
    }

    /// The offered families text asked for since the last call, each once
    /// in the session.
    pub fn take_font_requests(&self) -> Vec<String> {
        let mut r = self.requests.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut r.0)
    }

    /// Ask for `family` when it is offered (once); true when it is offered.
    fn request_offered(&self, family: &str) -> bool {
        let offered = self
            .offered
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .binary_search_by(|f| f.as_str().cmp(family))
            .is_ok();
        if offered {
            let mut r = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            if !r.1.iter().any(|f| f == family) {
                r.1.push(family.to_string());
                r.0.push(family.to_string());
            }
        }
        offered
    }

    /// Text set in `family` asks for the family, or for the first of its
    /// stand-ins, when that is offered and nothing before it is installed.
    fn ask_for(&self, family: &str) {
        if self
            .offered
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            return;
        }
        // A family named with its weight ("Titillium Web SemiBold") is
        // fetched as its family, and stands in as that family would.
        // The name itself first: "Archivo Black" is a family of its own
        // that "Archivo" does not stand for.
        if self.has_exact_family(family) || self.request_offered(family) {
            return;
        }
        let base = weight_base(family);
        for name in base.into_iter().chain(substitutes(base.unwrap_or(family))) {
            if self.has_exact_family(name) || self.request_offered(name) {
                return;
            }
        }
    }

    /// The loaded family whose name is `family` with other spaces,
    /// hyphens or case: "DejaVuSans" or "dejavu-sans" for DejaVu Sans.
    fn family_spelt_otherwise(&self, family: &str) -> Option<String> {
        fn key(s: &str) -> impl Iterator<Item = char> + '_ {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
        }
        key(family).next()?;
        self.families
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|f| f.as_str() != family && key(f).eq(key(family)))
            .cloned()
    }

    /// Whether a family of exactly this name (or legacy name) is loaded.
    fn has_exact_family(&self, family: &str) -> bool {
        self.families
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|f| f == family)
    }

    /// Load font files the application supplies (fetched after
    /// [`FontSystem::take_font_requests`]) for the rest of the session;
    /// files that do not read as fonts are skipped. Returns the families
    /// they added.
    pub fn add_fonts(&self, files: Vec<Vec<u8>>) -> Vec<String> {
        let mut added = Vec::new();
        let mut loaded = Vec::new();
        let mut db = self.db.write().unwrap_or_else(|e| e.into_inner());
        for data in files {
            let source = fontdb::Source::Binary(Arc::new(data));
            let ids = load_source(&mut db, source);
            for id in ids {
                if let Some(face) = db.face(id) {
                    added.extend(face.families.iter().map(|(n, _)| n.clone()));
                    loaded.push(id);
                }
            }
        }
        drop(db);
        added.extend(self.register_legacy(&loaded));
        added.sort();
        added.dedup();
        if added.is_empty() {
            return added;
        }
        let mut families = self.families.write().unwrap_or_else(|e| e.into_inner());
        families.extend(added.iter().cloned());
        families.sort();
        families.dedup();
        drop(families);
        self.offered
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|f| !added.contains(f));
        self.fonts_changed();
        log::info!("fonts added: {}", added.join(", "));
        added
    }

    /// Read the system's font folders again and take in the font files
    /// installed since the fonts were read, and drop the faces whose
    /// files were removed (#5550: a font installed with the program open
    /// was missing from the font lists until a restart). Returns the
    /// families added and the families gone. Reading the folders takes
    /// a while: call it off the interface's thread.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn refresh_system_fonts(&self) -> (Vec<String>, Vec<String>) {
        let mut fresh = fontdb::Database::new();
        fresh.load_system_fonts();
        #[cfg(target_os = "android")]
        for dir in ANDROID_FONT_DIRS {
            fresh.load_fonts_dir(dir);
        }
        #[cfg(windows)]
        installed::match_registry(&mut fresh);
        let fresh_files: Vec<std::path::PathBuf> = fresh.faces().filter_map(face_file).collect();
        let (new_files, gone) = {
            let db = self.db();
            let known: Vec<(fontdb::ID, std::path::PathBuf)> = db
                .faces()
                .filter_map(|f| face_file(f).map(|p| (f.id, p)))
                .collect();
            font_file_changes(&known, &fresh_files, |p| p.exists())
        };
        // Faces the system has come to draw from fonts no file holds
        // (#6638), such as a font program started since.
        #[cfg(windows)]
        let lent = {
            // Read with the fonts free to draw; only the adding waits.
            let known = system_drawn::Known::of(&self.db());
            let missing = system_drawn::read_missing(&known);
            let mut db = self.db.write().unwrap_or_else(|e| e.into_inner());
            system_drawn::add(&mut db, missing)
        };
        #[cfg(not(windows))]
        let lent: Vec<fontdb::ID> = Vec::new();
        if new_files.is_empty() && gone.is_empty() && lent.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let before = self.families();
        let mut loaded = lent;
        {
            let mut db = self.db.write().unwrap_or_else(|e| e.into_inner());
            for id in &gone {
                db.remove_face(*id);
            }
            for path in new_files {
                loaded.extend(load_source(&mut db, fontdb::Source::File(path)));
            }
        }
        if let Ok(mut faces) = self.faces.lock() {
            faces.retain(|id, _| !gone.contains(id));
        }
        {
            let mut legacy = self.legacy.write().unwrap_or_else(|e| e.into_inner());
            for ids in legacy.values_mut() {
                ids.retain(|id| !gone.contains(id));
            }
            legacy.retain(|_, ids| !ids.is_empty());
        }
        self.register_legacy(&loaded);
        // The list again from the faces there are now, with the legacy
        // names.
        let mut families: Vec<String> = {
            let db = self.db();
            db.faces()
                .flat_map(|f| f.families.iter().map(|(n, _)| n.clone()))
                .collect()
        };
        families.extend(
            self.legacy
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .cloned(),
        );
        families.sort();
        families.dedup();
        let added: Vec<String> = families
            .iter()
            .filter(|f| before.binary_search(f).is_err())
            .cloned()
            .collect();
        let removed: Vec<String> = before
            .iter()
            .filter(|f| families.binary_search(f).is_err())
            .cloned()
            .collect();
        *self.families.write().unwrap_or_else(|e| e.into_inner()) = families;
        self.offered
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|f| !added.contains(f));
        self.fonts_changed();
        if !added.is_empty() || !removed.is_empty() {
            log::info!(
                "system fonts read again: {} families added, {} gone",
                added.len(),
                removed.len()
            );
        }
        (added, removed)
    }

    /// The font database to read (a lock poisoned by a panic elsewhere
    /// still holds usable data).
    fn db(&self) -> RwLockReadGuard<'_, fontdb::Database> {
        self.db.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Load the fonts a document carries (fonts embedded in the file it
    /// came from) for the rest of the session, so its text keeps its
    /// letters. A font is used when its licence allows use in documents
    /// (not "restricted", outlines allowed) and it brings a family that
    /// is not installed: an installed font wins over an embedded copy,
    /// which may hold only the letters the document needed. Returns the
    /// families added.
    pub fn add_document_fonts(&self, fonts: &[DocumentFont]) -> Vec<String> {
        let mut added = Vec::new();
        for f in fonts {
            added.extend(self.add_document_font(f));
        }
        if !added.is_empty() {
            // Outlines laid out with a substitute for these families.
            self.fonts_changed();
            log::info!("document fonts loaded: {}", added.join(", "));
        }
        added
    }

    fn add_document_font(&self, font: &DocumentFont) -> Vec<String> {
        if !usable_in_documents(&font.data) {
            log::warn!(
                "font {:?} carried by the document is not usable (damaged, or its licence does not allow it)",
                font.family
            );
            return Vec::new();
        }
        let source = fontdb::Source::Binary(font.data.clone());
        let mut probe = fontdb::Database::new();
        probe.load_font_source(source.clone());
        // Checked and loaded under one lock, so two documents bringing the
        // same font load it once. Check the named weight too, since an
        // embedded bold face can declare the same weight as regular (#6225).
        let mut db = self.db.write().unwrap_or_else(|e| e.into_inner());
        let mut new: Vec<String> = probe
            .faces()
            .filter(|face| {
                let named = named_weight(face);
                !db.faces().any(|loaded| {
                    loaded.weight == face.weight
                        && loaded.style == face.style
                        && loaded
                            .families
                            .iter()
                            .any(|(name, _)| face.families.iter().any(|(other, _)| name == other))
                        && named_weight(loaded) == named
                })
            })
            .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
            .collect();
        new.sort();
        new.dedup();
        if new.is_empty() {
            return Vec::new();
        }
        let loaded = db.load_font_source(source);
        if loaded.is_empty() {
            return Vec::new();
        }
        drop(db);
        let before = self.families();
        let legacy_names = self.register_legacy(&loaded);
        new.extend(legacy_names);
        new.sort();
        new.dedup();
        let mut families = self.families.write().unwrap_or_else(|e| e.into_inner());
        // Families nothing installed or brought before: the drawing's own.
        let own: Vec<String> = new
            .iter()
            .filter(|n| !before.contains(n))
            .cloned()
            .collect();
        families.extend(new.iter().cloned());
        families.sort();
        families.dedup();
        drop(families);
        let mut doc = self
            .document_families
            .write()
            .unwrap_or_else(|e| e.into_inner());
        doc.extend(own);
        doc.sort();
        doc.dedup();
        drop(doc);
        self.carried
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push((new.clone(), font.clone()));
        new
    }

    /// `doc` carrying, besides its own fonts, the fonts other documents
    /// brought for the families its text uses (text imported or pasted
    /// from them), so the saved file keeps its letters where those fonts
    /// are not installed.
    pub fn with_carried_fonts<'d>(
        &self,
        doc: &'d tracedraw_core::Document,
    ) -> std::borrow::Cow<'d, tracedraw_core::Document> {
        let carried = self.carried.read().unwrap_or_else(|e| e.into_inner());
        if carried.is_empty() {
            return std::borrow::Cow::Borrowed(doc);
        }
        let mut add: Vec<DocumentFont> = Vec::new();
        for family in doc.font_families_used() {
            let Some((_, font)) = carried.iter().find(|(f, _)| f.contains(&family)) else {
                continue;
            };
            let has = |f: &DocumentFont| Arc::ptr_eq(&f.data, &font.data) || f.data == font.data;
            if !doc.fonts.iter().any(has) && !add.iter().any(has) {
                add.push(font.clone());
            }
        }
        if add.is_empty() {
            return std::borrow::Cow::Borrowed(doc);
        }
        let mut out = doc.clone();
        out.fonts.extend(add);
        std::borrow::Cow::Owned(out)
    }

    /// The installed fonts the drawing's text uses, as fonts for it to
    /// carry (Save As's Embed fonts): one file per face the text uses
    /// (the family's regular face standing in for a bold or italic one it
    /// lacks), only where the face's licence allows use in documents
    /// (`usable_in_documents`), leaving out faces in collection files,
    /// families that came with a document (`with_carried_fonts` keeps
    /// those) and files the drawing already carries.
    pub fn fonts_to_embed(&self, doc: &tracedraw_core::Document) -> Vec<DocumentFont> {
        let mut out: Vec<DocumentFont> = Vec::new();
        for (family, bold, italic) in doc.font_faces_used() {
            if self.is_document_family(&family) {
                continue;
            }
            let Some(data) = self.face_file(&family, bold, italic) else {
                continue;
            };
            let same = |f: &DocumentFont| Arc::ptr_eq(&f.data, &data) || f.data == data;
            if doc.fonts.iter().any(same) || out.iter().any(same) {
                continue;
            }
            if !usable_in_documents(&data) {
                continue;
            }
            out.push(DocumentFont {
                family: family.clone(),
                data,
            });
        }
        out
    }

    /// `doc` carrying, besides its own fonts, the installed fonts its
    /// text uses that may be embedded (`fonts_to_embed`), so the saved
    /// file keeps its letters on machines without them.
    pub fn with_embedded_fonts<'d>(
        &self,
        doc: &'d tracedraw_core::Document,
    ) -> std::borrow::Cow<'d, tracedraw_core::Document> {
        let add = self.fonts_to_embed(doc);
        if add.is_empty() {
            return std::borrow::Cow::Borrowed(doc);
        }
        let mut out = doc.clone();
        out.fonts.extend(add);
        std::borrow::Cow::Owned(out)
    }

    /// The installed font file of the face that draws text set in
    /// `family` in that weight and slant, found as [`FontSystem::face_file`]
    /// finds it (any file, collections too): for copying the drawing's
    /// fonts into a package (#852). `None` when only a stand-in draws the
    /// text or the face did not come from a file.
    pub fn face_path(&self, family: &str, bold: bool, italic: bool) -> Option<std::path::PathBuf> {
        let db = self.db();
        let (id, _) = self.own_face(&db, family, bold, italic)?;
        match &db.face(id)?.source {
            #[cfg(not(target_arch = "wasm32"))]
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some(p.clone()),
            _ => None,
        }
    }

    /// The family came with a document (it is not installed).
    pub fn is_document_family(&self, family: &str) -> bool {
        self.document_families
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|f| f == family)
    }

    /// The embedding bits (OS/2 `fsType`) of the face that draws `family`
    /// in this style (a stand-in when the family is not installed);
    /// `None` without such a face or without the bits.
    pub fn embedding_bits(&self, family: &str, bold: bool, italic: bool) -> Option<u16> {
        let id = self.face_for(family, bold, italic)?;
        let (data, index) = self.face_data(id)?;
        let face = ttf_parser::RawFace::parse(&data, index).ok()?;
        match face
            .table(ttf_parser::Tag::from_bytes(b"OS/2"))?
            .get(8..10)?
        {
            &[hi, lo] => Some(u16::from_be_bytes([hi, lo])),
            _ => None,
        }
    }

    /// The font file of the face that draws text set in `family` in that
    /// weight and slant, for embedding in a saved drawing: the family's
    /// own face found as the text finds it (by its name, its legacy name,
    /// or the family a name with a weight belongs to, the nearest weight
    /// and slant; the regular face for bold or italic it lacks, a variable
    /// font for any weight). `None` when only a stand-in draws the text or
    /// the face sits in a collection file. Before #1009 only a face of
    /// exactly that name, weight and slant counted, so the fonts of most
    /// text ("Montserrat SemiBold", bold in a family without a bold face,
    /// a variable font at 700) were never embedded.
    pub fn face_file(&self, family: &str, bold: bool, italic: bool) -> Option<Arc<Vec<u8>>> {
        let db = self.db();
        let (id, _) = self.own_face(&db, family, bold, italic)?;
        db.with_face_data(id, |d, i| {
            // A face the system lends (#6638) is drawn, never copied out.
            (i == 0 && ttf_parser::fonts_in_collection(d).is_none() && !system_drawn::is_lent(d))
                .then(|| Arc::new(d.to_vec()))
        })
        .flatten()
    }

    /// Calls `f` with the family name, weight, file data and face index
    /// of every upright face loaded (installed or brought by documents),
    /// for the trace's comparison of small print with fonts.
    pub fn each_upright_face(&self, mut f: impl FnMut(&str, u16, &[u8], u32)) {
        let db = self.db();
        let faces: Vec<(fontdb::ID, String, u16)> = db
            .faces()
            .filter(|face| face.style == fontdb::Style::Normal)
            .filter_map(|face| {
                let name = face.families.first()?.0.clone();
                Some((face.id, name, face.weight.0))
            })
            .collect();
        for (id, name, weight) in faces {
            db.with_face_data(id, |d, i| f(&name, weight, d, i));
        }
    }

    /// Raw file data and face index of the first installed family in
    /// `candidates`, for registering UI fallback fonts (scripts the bundled
    /// UI font lacks: CJK, Arabic, Devanagari, Bengali...).
    pub fn first_face_data(&self, candidates: &[&str]) -> Option<(String, Arc<Vec<u8>>, u32)> {
        let db = self.db();
        for name in candidates {
            let Some(id) = db.query(&fontdb::Query {
                families: &[fontdb::Family::Name(name)],
                weight: fontdb::Weight::NORMAL,
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            }) else {
                continue;
            };
            let got = db.with_face_data(id, |d, i| (Arc::new(d.to_vec()), i));
            if let Some((data, index)) = got {
                return Some((name.to_string(), data, index));
            }
        }
        None
    }

    /// Whether `family` sets the letters of another script at the places
    /// of Latin ones, as fonts made before Unicode had the script do
    /// (older Tamil fonts among them): it has a symbol character map, or
    /// it says it draws a script of [`SCRIPT_BLOCKS`] and maps none of
    /// that script's characters. Its letters are typed with the Latin
    /// keys of their places, so nothing may change the letters typed
    /// (Autocorrect's capitals and quotes, #1358).
    pub fn latin_places_hold_another_script(&self, family: &str) -> bool {
        if symbol_encoded(family) {
            return true;
        }
        let Some(id) = self.face_for(family, false, false) else {
            return false;
        };
        let Some((data, index)) = self.face_data(id) else {
            return false;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            return false;
        };
        let symbol_map = face.tables().cmap.is_some_and(|c| {
            c.subtables
                .into_iter()
                .any(|s| s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0)
        });
        if symbol_map {
            return true;
        }
        let Some(os2) = face.tables().os2 else {
            return false;
        };
        let ranges = os2.unicode_ranges();
        SCRIPT_BLOCKS.iter().any(|(first, last)| {
            ranges.contains_char(*first) && !(*first..=*last).any(|c| face.glyph_index(c).is_some())
        })
    }

    /// The characters `family`'s regular face draws, in code point order
    /// (empty when the family is unknown). For the Glyphs docker.
    pub fn char_coverage(&self, family: &str) -> Vec<char> {
        let Some(id) = self.face_for(family, false, false) else {
            return Vec::new();
        };
        let Some((data, index)) = self.face_data(id) else {
            return Vec::new();
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            return Vec::new();
        };
        let mut out: Vec<char> = Vec::new();
        if let Some(cmap) = face.tables().cmap {
            for sub in cmap.subtables {
                // A symbol map lists its codes as the letters typed for
                // them (U+F041 is "A", Alt+0065).
                let symbol =
                    sub.platform_id == ttf_parser::PlatformId::Windows && sub.encoding_id == 0;
                if !sub.is_unicode() && !symbol {
                    continue;
                }
                sub.codepoints(|cp| {
                    let typed = match cp {
                        _ if !symbol => cp,
                        0xF020..=0xF0FF => cp - 0xF000,
                        0x20..=0xFF => cp,
                        _ => return,
                    };
                    if let Some(c) = char::from_u32(typed) {
                        // 0x80 to 0x9F: letters in fonts that set a
                        // script at the places of code page 1252 (#1358).
                        let drawn = !c.is_control() || ('\u{80}'..='\u{9f}').contains(&c);
                        if drawn && sub.glyph_index(cp).is_some_and(|g| g.0 != 0) {
                            out.push(c);
                        }
                    }
                });
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The OpenType features among `candidates` that draw `ch` with
    /// another glyph in `family` (its alternates, for the Glyphs docker).
    pub fn glyph_variants(&self, family: &str, ch: char, candidates: &[&str]) -> Vec<String> {
        let Some(id) = self.face_for(family, false, false) else {
            return Vec::new();
        };
        let Some((data, index)) = self.face_data(id) else {
            return Vec::new();
        };
        let Some(hb) = rustybuzz::Face::from_slice(&data, index) else {
            return Vec::new();
        };
        let shape = |features: &[rustybuzz::Feature]| -> Vec<u32> {
            let mut buffer = rustybuzz::UnicodeBuffer::new();
            buffer.push_str(&ch.to_string());
            buffer.guess_segment_properties();
            rustybuzz::shape(&hb, features, buffer)
                .glyph_infos()
                .iter()
                .map(|g| g.glyph_id)
                .collect()
        };
        let plain = shape(&[]);
        candidates
            .iter()
            .filter(|tag| {
                let t = rustybuzz::ttf_parser::Tag::from_bytes_lossy(tag.as_bytes());
                shape(&[rustybuzz::Feature::new(t, 1, ..)]) != plain
            })
            .map(|t| t.to_string())
            .collect()
    }

    /// Sorted list of the family names available: those installed on
    /// this machine and those documents brought.
    pub fn families(&self) -> Vec<String> {
        self.families
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What a font list shows about `family`: how its fonts are built,
    /// its faces with their style names, whether it came with a document
    /// and whether it is a symbol font. `None` when it is neither installed
    /// nor offered.
    pub fn family_info(&self, family: &str) -> Option<FamilyInfo> {
        let ids: Vec<fontdb::ID> = {
            let db = self.db();
            let mut ids: Vec<fontdb::ID> = db
                .faces()
                .filter(|f| f.families.iter().any(|(n, _)| n == family))
                .map(|f| f.id)
                .collect();
            if ids.is_empty() {
                let legacy = self.legacy.read().unwrap_or_else(|e| e.into_inner());
                ids = legacy.get(family).cloned().unwrap_or_default();
            }
            ids
        };
        self.info_of(family, ids, &self.folder_roots())
    }

    /// [`FontSystem::family_info`] of each of `families`, reading the
    /// font database's list of faces once rather than once a family (a
    /// font list's filter reads every family, #867).
    pub fn family_infos(&self, families: &[String]) -> Vec<Option<FamilyInfo>> {
        let mut by_family: HashMap<&str, Vec<fontdb::ID>> = HashMap::new();
        for f in families {
            by_family.entry(f.as_str()).or_default();
        }
        {
            let db = self.db();
            for face in db.faces() {
                for (n, _) in &face.families {
                    if let Some(ids) = by_family.get_mut(n.as_str()) {
                        if !ids.contains(&face.id) {
                            ids.push(face.id);
                        }
                    }
                }
            }
        }
        let roots = self.folder_roots();
        families
            .iter()
            .map(|family| {
                let mut ids = by_family.get(family.as_str()).cloned().unwrap_or_default();
                if ids.is_empty() {
                    let legacy = self.legacy.read().unwrap_or_else(|e| e.into_inner());
                    ids = legacy.get(family).cloned().unwrap_or_default();
                }
                self.info_of(family, ids, &roots)
            })
            .collect()
    }

    /// What a font list shows about `family`, whose faces are `ids`.
    /// `roots` are [`FontSystem::folder_roots`], for the filter's folders.
    fn info_of(
        &self,
        family: &str,
        ids: Vec<fontdb::ID>,
        roots: &[std::path::PathBuf],
    ) -> Option<FamilyInfo> {
        #[cfg(target_arch = "wasm32")]
        let _ = roots;
        if ids.is_empty() {
            let offered = self
                .offered
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .binary_search_by(|f| f.as_str().cmp(family))
                .is_ok();
            return offered.then(|| FamilyInfo {
                kind: FontKind::Offered,
                ..Default::default()
            });
        }
        let db = self.db();
        let mut kind = FontKind::TrueType;
        let mut symbol = false;
        let mut class = traits::FontClass::Unknown;
        let mut monospace = false;
        let mut features = false;
        let mut faces: Vec<FaceStyle> = Vec::new();
        // What the filter reads (#867).
        let (mut kinds, mut weights, mut widths, mut scripts) = (0u8, 0u8, 0u8, 0u16);
        let mut embedding: Option<catalog::Embedding> = None;
        let mut feature_tags: Vec<[u8; 4]> = Vec::new();
        let mut folders: Vec<std::path::PathBuf> = Vec::new();
        let mut face_keys: Vec<String> = Vec::new();
        let mut system = false;
        #[cfg(not(target_arch = "wasm32"))]
        let system_roots = system_font_roots();
        let mut english: Option<String> = None;
        for id in ids {
            let Some(info) = db.face(id) else {
                continue;
            };
            if english.is_none() {
                english = english_name(family, &info.families);
            }
            let read = db.with_face_data(id, |data, index| {
                let f = ttf_parser::Face::parse(data, index).ok()?;
                let tables = f.tables();
                let face_kind = if tables.fvar.is_some() {
                    FontKind::Variable
                } else if tables.cff.is_some() || tables.cff2.is_some() {
                    FontKind::OpenType
                } else {
                    FontKind::TrueType
                };
                let symbol = tables.cmap.is_some_and(|c| {
                    c.subtables.into_iter().any(|s| {
                        s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0
                    })
                });
                let style = face_style_name(&f);
                Some((
                    face_kind,
                    symbol,
                    style,
                    traits::face_traits(&f),
                    filter_facts(&f, symbol, info.weight.0),
                ))
            });
            let Some(Some((face_kind, face_symbol, style, face_traits, facts))) = read else {
                continue;
            };
            if let Some(t) = traits::Technology::of(face_kind) {
                kinds |= t.bit();
            }
            weights |= facts.weights;
            widths |= facts.widths;
            scripts |= facts.scripts;
            embedding = embedding.max(Some(facts.embedding));
            feature_tags.extend(facts.tags);
            #[cfg(not(target_arch = "wasm32"))]
            if let fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) = &info.source {
                if let Some(dir) = folder_under(p, roots) {
                    folders.push(dir);
                }
                system |= system_roots.iter().any(|r| p.starts_with(r));
            }
            if class == traits::FontClass::Unknown {
                class = face_traits.class;
            }
            monospace |= face_traits.monospace;
            features |= face_traits.features;
            // A family is as its most capable face shows it.
            kind = match (kind, face_kind) {
                (FontKind::Variable, _) | (_, FontKind::Variable) => FontKind::Variable,
                (FontKind::OpenType, _) | (_, FontKind::OpenType) => FontKind::OpenType,
                _ => FontKind::TrueType,
            };
            symbol |= face_symbol;
            let italic = info.style != fontdb::Style::Normal;
            let name = style.unwrap_or_else(|| {
                match (info.weight.0 >= 600, italic) {
                    (false, false) => "Regular",
                    (false, true) => "Italic",
                    (true, false) => "Bold",
                    (true, true) => "Bold Italic",
                }
                .to_string()
            });
            // Collections read from a collection file name a face by its
            // family and style, not its PostScript name, so a face is
            // known by both: the filter showed none of such a
            // collection's fonts (#5479).
            if !info.post_script_name.is_empty() {
                face_keys.push(info.post_script_name.clone());
            }
            face_keys.push(format!("{family}|{name}"));
            if !faces.iter().any(|f| f.name == name) {
                faces.push(FaceStyle {
                    name,
                    weight: info.weight.0,
                    italic,
                });
            }
        }
        faces.sort_by_key(|f| (f.italic, f.weight));
        if class == traits::FontClass::Unknown {
            class = traits::name_class(family);
        }
        Some(FamilyInfo {
            kind,
            faces,
            embedded: self.is_document_family(family),
            symbol,
            class,
            monospace: monospace || traits::name_monospace(family),
            features,
            kinds,
            weights,
            widths,
            embedding,
            scripts,
            feature_tags: {
                feature_tags.sort();
                feature_tags.dedup();
                feature_tags
            },
            folders: {
                folders.sort();
                folders.dedup();
                folders
            },
            face_keys: {
                face_keys.sort();
                face_keys.dedup();
                face_keys
            },
            system,
            english,
        })
    }

    /// The folders the installed font files are in, sorted, each once
    /// (a font list's filter offers them, #867): the font libraries'
    /// folders, not every subfolder (see [`FontSystem::folder_of`]), and
    /// not the system's, which Installed fonts already shows.
    pub fn font_folders(&self) -> Vec<std::path::PathBuf> {
        #[cfg(not(target_arch = "wasm32"))]
        let roots = self.folder_roots();
        let db = self.db();
        let mut out: Vec<std::path::PathBuf> = db
            .faces()
            .filter_map(|face| match &face.source {
                #[cfg(not(target_arch = "wasm32"))]
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => {
                    folder_under(p, &roots)
                }
                _ => None,
            })
            .collect();
        out.sort();
        out.dedup();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let library = self.roots.read().map(|r| r.clone()).unwrap_or_default();
            out = without_system_folders(out, &library, &system_font_roots());
        }
        out
    }

    /// The folders added to the font libraries (the Font Manager's
    /// folders): fonts under them count as in them (#867). A change
    /// moves the [`FontSystem::generation`] on, so cached font lists and
    /// their filter folders are read again.
    pub fn set_font_roots(&self, roots: &[std::path::PathBuf]) {
        if let Ok(mut r) = self.roots.write() {
            if r.as_slice() != roots {
                *r = roots.to_vec();
                self.generation.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// The folder a font file counts as in, for the filter: the deepest
    /// of the library folders ([`FontSystem::set_font_roots`]) and the
    /// system's font folders it lies under, else the folder it is in.
    /// A folder chosen in the Font Manager is listed once, whatever
    /// subfolders its fonts are in (#867).
    pub fn folder_of(&self, file: &std::path::Path) -> Option<std::path::PathBuf> {
        folder_under(file, &self.folder_roots())
    }

    /// The library folders and the system's font folders, for
    /// [`folder_under`]: gathered once per listing, not once per face.
    fn folder_roots(&self) -> Vec<std::path::PathBuf> {
        let mut out = self.roots.read().map(|r| r.clone()).unwrap_or_default();
        out.extend(system_font_roots());
        out
    }

    /// The axes of the variable font text in `family` (bold and italic as
    /// given) is drawn with, in the font's order, with the value each has
    /// when the text sets none (#870). Empty for a static font or a family
    /// that is not here.
    pub fn variation_axes(&self, family: &str, bold: bool, italic: bool) -> Vec<VariationAxis> {
        // Not the axes of a stand-in for a family that is not here.
        if !self.has_family(family) {
            return Vec::new();
        }
        let Some((id, target)) = self.face_and_weight(family, bold, italic) else {
            return Vec::new();
        };
        let Some((data, index)) = self.face_data(id) else {
            return Vec::new();
        };
        let Ok(mut face) = ttf_parser::Face::parse(&data, index) else {
            return Vec::new();
        };
        let Some(mut hb) = rustybuzz::Face::from_slice(&data, index) else {
            return Vec::new();
        };
        let axes: Vec<ttf_parser::VariationAxis> = face.variation_axes().into_iter().collect();
        let names: Vec<String> = axes
            .iter()
            .map(|a| {
                let tag = String::from_utf8_lossy(&a.tag.to_bytes()).to_string();
                catalog::name(&face, a.name_id).unwrap_or(tag)
            })
            .collect();
        let auto = set_axes(&mut face, &mut hb, target, italic, &[], None).coords;
        axes.iter()
            .zip(names)
            .map(|(a, name)| {
                let tag = a.tag.to_bytes();
                let lo = a.min_value.min(a.max_value);
                let hi = a.max_value.max(a.min_value);
                let default = a.def_value.clamp(lo, hi);
                VariationAxis {
                    tag: String::from_utf8_lossy(&tag).to_string(),
                    name,
                    min: f64::from(lo),
                    default: f64::from(default),
                    max: f64::from(hi),
                    auto: f64::from(
                        auto.iter()
                            .find(|(t, _)| *t == tag)
                            .map_or(default, |(_, v)| *v),
                    ),
                    hidden: a.hidden,
                }
            })
            .collect()
    }

    /// The OpenType layout features (GSUB and GPOS tags, sorted) of the
    /// face text in `family` (bold and italic as given) is drawn with:
    /// the stand-in's when the family is not here, since that is the face
    /// the shaper applies them to (#1201). Empty when nothing can draw it.
    pub fn face_features(&self, family: &str, bold: bool, italic: bool) -> Vec<String> {
        let Some(id) = self.face_for(family, bold, italic) else {
            return Vec::new();
        };
        let Some((data, index)) = self.face_data(id) else {
            return Vec::new();
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            return Vec::new();
        };
        let raw = face.raw_face();
        let mut tags: Vec<String> = [b"GSUB", b"GPOS"]
            .iter()
            .filter_map(|t| raw.table(ttf_parser::Tag::from_bytes(t)))
            .flat_map(catalog::feature_tags)
            .map(|t| String::from_utf8_lossy(&t).to_string())
            .collect();
        tags.sort_unstable();
        tags.dedup();
        tags
    }

    /// Ask for an offered family now (a font list showing it), as text set
    /// in it would; true when it is offered. The application fetches it
    /// after [`FontSystem::take_font_requests`].
    pub fn request_family(&self, family: &str) -> bool {
        self.request_offered(family)
    }

    /// Whether a family exists (missing fonts are substituted and reported).
    pub fn has_family(&self, family: &str) -> bool {
        let families = self.families.read().unwrap_or_else(|e| e.into_inner());
        families.iter().any(|f| f == family)
            // A face named by its family and weight ("Titillium Web
            // SemiBold") is drawn by the family.
            || weight_base(family).is_some_and(|base| families.iter().any(|f| f == base))
    }

    /// Pick a face for a span: the family itself, else a stand-in (see
    /// [`substitutes`]), else a sans-serif, else anything.
    fn face_for(&self, family: &str, bold: bool, italic: bool) -> Option<fontdb::ID> {
        self.face_and_weight(family, bold, italic).map(|(id, _)| id)
    }

    /// Resolve a metafile `ETO_GLYPH_INDEX` run against the installed face
    /// of `req.family`: back to Unicode text when every glyph has a Unicode
    /// `cmap` entry, else to exact vector outlines placed with
    /// `req.advances_mm`.
    pub fn resolve_glyph_indices(
        &self,
        req: &tracedraw_core::document::text_outline::GlyphRunRequest<'_>,
    ) -> Option<tracedraw_core::document::text_outline::ResolvedGlyphRun> {
        use tracedraw_core::document::text_outline::ResolvedGlyphRun;
        if req.gids.is_empty() {
            return None;
        }
        self.ask_for(req.family);
        let db = self.db();
        let (id, _) = self.own_face(&db, req.family, req.bold, req.italic)?;
        db.with_face_data(id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let mut chars: HashMap<u16, char> = HashMap::new();
            if let Some(cmap) = face.tables().cmap {
                for st in cmap.subtables {
                    if !st.is_unicode() {
                        continue;
                    }
                    st.codepoints(|cp| {
                        if let (Some(c), Some(g)) = (
                            char::from_u32(cp).filter(|c| !c.is_control()),
                            st.glyph_index(cp).filter(|g| g.0 != 0),
                        ) {
                            chars.entry(g.0).or_insert(c);
                        }
                    });
                }
            }
            if req.gids.iter().all(|g| chars.contains_key(g)) {
                let s: String = req
                    .gids
                    .iter()
                    .filter_map(|g| chars.get(g).copied())
                    .collect();
                if !s.is_empty() {
                    return Some(ResolvedGlyphRun::Text(s));
                }
            }
            let upm = f64::from(face.units_per_em().max(1));
            let scale = req.em_mm / upm;
            if !scale.is_finite() || scale <= 0.0 {
                return None;
            }
            let mut sink = OutlineSink {
                path: BezPath::new(),
                scale,
                x: 0.0,
                y: 0.0,
            };
            let mut pen_x = 0.0;
            for (i, &gid) in req.gids.iter().enumerate() {
                sink.x = pen_x;
                let _ = face.outline_glyph(ttf_parser::GlyphId(gid), &mut sink);
                let adv = req
                    .advances_mm
                    .get(i)
                    .copied()
                    .filter(|v| v.is_finite())
                    .unwrap_or_else(|| {
                        f64::from(signed_advance(
                            &face,
                            i32::from(
                                face.glyph_hor_advance(ttf_parser::GlyphId(gid))
                                    .unwrap_or(0),
                            ),
                        )) * scale
                    });
                pen_x += adv;
            }
            (!sink.path.elements().is_empty()).then_some(ResolvedGlyphRun::Path(sink.path))
        })
        .flatten()
    }

    /// [`FontSystem::face_for`] with the weight the text is to be drawn
    /// at: 400 or 700 when a face lists `family` itself ("Archivo Black"
    /// is a regular face of its own family), else the weight the name ends
    /// in (see [`target_weight`]), for the family without it or a
    /// stand-in.
    fn face_and_weight(&self, family: &str, bold: bool, italic: bool) -> Option<(fontdb::ID, u16)> {
        self.face_and_weight_from(family, bold, italic, true)
    }

    /// [`Self::face_and_weight`], the stand-in chosen for the session
    /// (#936) taken first or (`chosen` false) left out.
    fn face_and_weight_from(
        &self,
        family: &str,
        bold: bool,
        italic: bool,
        chosen: bool,
    ) -> Option<(fontdb::ID, u16)> {
        self.ask_for(family);
        let db = self.db();
        if let Some(found) = self.own_face(&db, family, bold, italic) {
            return Some(found);
        }
        let style = if italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        };
        let target = target_weight(family, bold);
        let weight = fontdb::Weight(target);
        let base = weight_base(family);
        // The stand-in the user chose comes first (#936).
        let chosen = chosen.then(|| self.chosen_substitute(family)).flatten();
        let mut fams: Vec<fontdb::Family> = chosen
            .as_deref()
            .map(fontdb::Family::Name)
            .into_iter()
            .collect();
        fams.extend(
            substitutes(base.unwrap_or(family))
                .into_iter()
                .map(fontdb::Family::Name),
        );
        fams.extend([
            fontdb::Family::Name("DejaVu Sans"),
            fontdb::Family::Name("Arial"),
        ]);
        let q = fontdb::Query {
            families: &fams,
            weight,
            stretch: fontdb::Stretch::Normal,
            style,
        };
        db.query(&q)
            .or_else(|| self.text_face(&db, bold, italic))
            // No face draws letters: anything rather than nothing.
            .or_else(|| db.faces().next().map(|f| f.id))
            .map(|id| (id, target))
    }

    /// The face that draws text in a family neither installed nor stood
    /// in for by one of [`substitutes`]: a sans-serif face that draws
    /// letters as outlines, worked out once (until fonts change). It was
    /// the database's default sans-serif name, which is Arial and so not
    /// there either, and then the first face loaded, whichever that was:
    /// on a computer with thousands of fonts that could be a colour emoji
    /// or symbol font, so that every letter of the text was looked for in
    /// the other fonts and the drawing named it as Arial's stand-in
    /// (#4636).
    fn text_face(&self, db: &fontdb::Database, bold: bool, italic: bool) -> Option<fontdb::ID> {
        let key = (bold, italic);
        if let Some(hit) = self
            .text_faces
            .lock()
            .ok()
            .and_then(|m| m.get(&key).copied())
        {
            return hit;
        }
        let found = find_text_face(db, bold, italic);
        if let Ok(mut m) = self.text_faces.lock() {
            m.insert(key, found);
        }
        found
    }

    /// The face of `family` itself that draws its text, with the weight
    /// to draw at (see [`FontSystem::face_and_weight`]): a face listing
    /// the name or legacy name, else a face of the family a name with a
    /// weight belongs to; `None` when only a stand-in would draw it.
    fn own_face(
        &self,
        db: &fontdb::Database,
        family: &str,
        bold: bool,
        italic: bool,
    ) -> Option<(fontdb::ID, u16)> {
        let plain = if bold { 700 } else { 400 };
        let weight = fontdb::Weight(plain);
        let style = if italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        };
        let exact = fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight,
            stretch: fontdb::Stretch::Normal,
            style,
        };
        if let Some(id) = db.query(&exact) {
            return Some((own_weight_face(db, family, id, plain), plain));
        }
        if let Some(id) = self.legacy_face(db, family, weight, style) {
            let id = if bold {
                self.bold_face_of_family(db, family, id, style)
                    .unwrap_or(id)
            } else {
                id
            };
            return Some((id, plain));
        }
        // The family under its name spelt without its spaces, as a PDF
        // names it ("DejaVuSans" for DejaVu Sans, #2323).
        if let Some(name) = self.family_spelt_otherwise(family) {
            let q = fontdb::Query {
                families: &[fontdb::Family::Name(&name)],
                weight,
                stretch: fontdb::Stretch::Normal,
                style,
            };
            if let Some(id) = db.query(&q) {
                return Some((id, plain));
            }
        }
        let target = target_weight(family, bold);
        let weight = fontdb::Weight(target);
        // A family named with its weight ("Titillium Web SemiBold") whose
        // faces are not listed under that name: the face of the family
        // nearest that weight (bold text at least bold).
        let base = weight_base(family)?;
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(base)],
            weight,
            stretch: fontdb::Stretch::Normal,
            style,
        };
        db.query(&q)
            .or_else(|| self.legacy_face(db, base, weight, style))
            .map(|id| (id, target))
    }

    /// Bold text in a face listed only under a name with a lighter weight
    /// ("Khand Light", a static face whose typographic family is "Khand"):
    /// the bold face of that family (Khand Bold), when it has one heavier
    /// than `light` and of 600 or more, instead of the light face
    /// thickened. The program that reads `.cdr` files draws such text
    /// with the family's bold face; drawn light and written so, the text
    /// lost its bold there (#1455).
    fn bold_face_of_family(
        &self,
        db: &fontdb::Database,
        family: &str,
        light: fontdb::ID,
        style: fontdb::Style,
    ) -> Option<fontdb::ID> {
        let (base, _) = split_weight(family)?;
        let face = db.face(light)?;
        let of_base = |f: &fontdb::FaceInfo| {
            f.families
                .iter()
                .any(|(n, _)| n.trim().eq_ignore_ascii_case(base.trim()))
        };
        if !of_base(face) {
            return None;
        }
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(base)],
            weight: fontdb::Weight(target_weight(family, true)),
            stretch: fontdb::Stretch::Normal,
            style,
        };
        let id = db.query(&q)?;
        let bold = db.face(id)?;
        (id != light && of_base(bold) && bold.weight.0 >= 600 && bold.weight.0 > face.weight.0)
            .then_some(id)
    }

    /// The installed family that draws text set in `family` when that is
    /// not installed: the first of [`substitutes`] that is, else the
    /// general fallback. `None` when `family` is installed (or no font is).
    pub fn substitute(&self, family: &str) -> Option<String> {
        if self.has_family(family) {
            return None;
        }
        let id = self.face_for(family, false, false)?;
        let db = self.db();
        let face = db.face(id)?;
        face.families.first().map(|(name, _)| name.clone())
    }

    /// The family [`Self::substitute`] gives without the stand-in chosen
    /// for the session: what draws `family` when none is chosen (#6441).
    pub fn automatic_substitute(&self, family: &str) -> Option<String> {
        if self.has_family(family) {
            return None;
        }
        let (id, _) = self.face_and_weight_from(family, false, false, false)?;
        let db = self.db();
        let face = db.face(id)?;
        face.families.first().map(|(name, _)| name.clone())
    }

    fn face_data(&self, id: fontdb::ID) -> Option<(Arc<Vec<u8>>, u32)> {
        let mut cache = self.faces.lock().ok()?;
        let db = self.db();
        if let Some((d, idx)) = cache.get(&id) {
            return Some((d.clone(), *idx));
        }
        // A font mapping its letters only by a Chinese, Japanese or
        // Korean code page is read through a Unicode map of the same
        // glyphs (#6747).
        let (data, idx) = db.with_face_data(id, |d, i| match legacy_cmap::with_unicode_map(d, i) {
            Some(own) => (Arc::new(own), 0),
            None => (Arc::new(d.to_vec()), i),
        })?;
        cache.insert(id, (data.clone(), idx));
        Some((data, idx))
    }

    /// The key of a text object's outline in the cache: everything its
    /// layout depends on. The parts are written, in the order and with
    /// the separators of the text key used before, straight into the
    /// hashers (#4943: every lookup built that text, with a string for
    /// each span, on every frame).
    fn cache_key(req: &TextRequest) -> TextKey {
        Self::key_of(req, true, tracedraw_core::default_tab_step().to_bits())
    }

    /// [`FontSystem::cache_key`]; with `paint` false the spans' "only laid
    /// out" mark is left out, as it changes what is drawn, not where the
    /// letters go (#4953).
    fn key_of(req: &TextRequest, paint: bool, tab_step: u64) -> TextKey {
        use std::fmt::Write as _;
        let mut w = KeyWriter::new();
        match req.frame {
            Some(f) => {
                w.flag(true);
                w.real(f.width);
                w.real(f.height);
            }
            None => w.flag(false),
        }
        let _ = write!(w, "{:?}|{:?}|", req.align, req.para);
        // The default tab spacing (Options) moves text after tabs.
        w.num(tab_step);
        if let Some(p) = req.on_path {
            // The whole path, not just its size: two ellipses have the
            // same number of elements.
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for el in p.path.elements() {
                if let Some(pt) = el.end_point() {
                    pt.x.to_bits().hash(&mut h);
                    pt.y.to_bits().hash(&mut h);
                }
                match el {
                    tracedraw_core::geometry::PathEl::QuadTo(a, _) => {
                        a.x.to_bits().hash(&mut h);
                        a.y.to_bits().hash(&mut h);
                    }
                    tracedraw_core::geometry::PathEl::CurveTo(a, b, _) => {
                        for q in [a, b] {
                            q.x.to_bits().hash(&mut h);
                            q.y.to_bits().hash(&mut h);
                        }
                    }
                    _ => {}
                }
                std::mem::discriminant(el).hash(&mut h);
            }
            let _ = write!(
                w,
                "{:x}|{}|{}|{}|{}|{}|{:?}|{:?}",
                h.finish(),
                p.offset,
                p.distance,
                p.mirror,
                p.mirror_h,
                p.mirror_v,
                p.orientation,
                p.vertical
            );
        }
        let _ = w.write_str("|");
        w.num(req.spans.len() as u64);
        for s in req.spans {
            w.flag(s.layout_only && paint);
            w.text(&s.font_family);
            for v in [
                s.size_pt,
                s.tracking_pct,
                s.baseline_shift_pt,
                s.offset_x_pct,
                s.width_pct,
                s.angle_deg,
            ] {
                w.real(v);
            }
            w.flag(s.bold);
            w.flag(s.italic);
            w.flag(s.all_caps);
            w.flag(s.enclosed);
            let _ = write!(w, "{:?}|{:?}|{:?}|", s.underline, s.strikethrough, s.position);
            w.num(s.features.len() as u64);
            for f in &s.features {
                w.text(f);
            }
            w.num(s.variations.len() as u64);
            for v in &s.variations {
                w.text(&v.tag);
                w.real(v.value);
            }
            match &s.paragraph {
                Some(p) => {
                    let _ = write!(w, "+{p:?}|");
                }
                None => w.flag(false),
            }
            w.text(&s.text);
        }
        w.finish()
    }

    /// The shard of the outline cache holding `key`.
    fn shard(&self, key: TextKey) -> &RwLock<OutlineShard> {
        &self.cache[((key >> 64) as usize) % OUTLINE_SHARDS]
    }

    /// Keep `entry` for drawing under `key` in `shard`, letting entries
    /// go down to the shard's share of [`OUTLINES_KEPT`] and the
    /// points down to [`OUTLINE_POINTS_KEPT`] in all. With `evict` false
    /// it is kept only when it fits without letting anything go; the
    /// answer says whether it was kept.
    fn admit(&self, shard: &mut OutlineShard, key: TextKey, entry: CachedOutline, evict: bool) -> bool {
        // Another thread may have filled this key while it was laid out.
        if shard.outlines.contains_key(&key) {
            return true;
        }
        let size = entry.0.elements().len().max(1);
        if size > OUTLINE_POINTS_KEPT {
            return false;
        }
        let per_shard = OUTLINES_KEPT / OUTLINE_SHARDS;
        // Evict down to the limit one entry at a time: clearing the
        // whole cache made every text re-shape after any overflow, which
        // on a drawing with many texts cost a full re-shape per
        // keystroke. The limit counts outline points as well as texts:
        // 2000 texts left drawings with thousands of labels shaping again
        // every frame (#4192), and the points keep a drawing of long
        // texts from holding all of its outlines.
        loop {
            // Reserve the space with a single atomic update. Other shards
            // can change the total before any separate check and addition.
            if shard.outlines.len() < per_shard
                && self
                    .cached_points
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                        held.checked_add(size).filter(|&total| total <= OUTLINE_POINTS_KEPT)
                    })
                    .is_ok()
            {
                break;
            }
            if !evict {
                return false;
            }
            let Some(k) = shard.outlines.keys().next().copied() else {
                // The other shards leave no room. Draw without keeping it.
                return false;
            };
            if let Some((gone, _, _)) = shard.outlines.remove(&k) {
                self.cached_points
                    .fetch_sub(gone.elements().len().max(1), Ordering::Relaxed);
            }
        }
        shard.measures.remove(&key);
        shard.outlines.insert(key, entry);
        true
    }

    /// The box and overflow of `req`: from its kept outline, else from
    /// what was measured, else laid out, keeping the outline only when
    /// there is room for it without letting other outlines go (#4944: a
    /// pass measuring every text of a page let go the outlines the next
    /// render needed).
    fn measured(&self, req: &TextRequest) -> Measure {
        self.measured_keyed(req, Self::cache_key(req))
    }

    fn measured_keyed(&self, req: &TextRequest, key: TextKey) -> Measure {
        let shard = self.shard(key);
        if let Ok(c) = shard.read() {
            if let Some((_, b, o)) = c.outlines.get(&key) {
                return (*b, *o);
            }
            if let Some(m) = c.measures.get(&key) {
                return *m;
            }
        }
        let laid = self.layout_keyed(req, key);
        let b = (!laid.path.elements().is_empty()).then(|| laid.path.bounding_box());
        let m = (b, laid.overflow);
        if let Ok(mut c) = shard.write() {
            let entry = (Arc::new(laid.path.clone()), b, laid.overflow);
            if !self.admit(&mut c, key, entry, false) {
                let per_shard = MEASURES_KEPT / OUTLINE_SHARDS;
                while c.measures.len() >= per_shard {
                    let Some(k) = c.measures.keys().next().copied() else { break };
                    c.measures.remove(&k);
                }
                c.measures.insert(key, m);
            }
        }
        m
    }

    /// Cached outline and its box; shaping is expensive and the same text
    /// is asked for every frame. Hits only read their shard (#4943).
    fn cached(&self, req: &TextRequest) -> CachedOutline {
        self.cached_keyed(req, Self::cache_key(req))
    }

    fn cached_keyed(&self, req: &TextRequest, key: TextKey) -> CachedOutline {
        let shard = self.shard(key);
        if let Ok(c) = shard.read() {
            if let Some(hit) = c.outlines.get(&key) {
                return hit.clone();
            }
        }
        let laid = self.layout_keyed(req, key);
        let p = Arc::new(laid.path.clone());
        let b = (!p.elements().is_empty()).then(|| p.bounding_box());
        let entry = (p, b, laid.overflow);
        if let Ok(mut c) = shard.write() {
            self.admit(&mut c, key, entry.clone(), true);
        }
        entry
    }

    /// Cached outline; shaping is expensive and the same text is asked for
    /// every frame.
    pub fn outline_cached(&self, req: &TextRequest) -> Arc<BezPath> {
        self.cached(req).0
    }

    /// The box of the cached outline, without copying the outline (#802);
    /// `None` for an empty one.
    pub fn bounds_cached(&self, req: &TextRequest) -> Option<Rect> {
        self.measured(req).0
    }

    /// Whether the text of `req` overflows its frame, from the outline
    /// or measure kept (#4941): the frames shown with Show Text Frames
    /// ask for every text, and a miss laid each one out again.
    pub fn overflow_cached(&self, req: &TextRequest) -> bool {
        self.measured(req).1
    }

    /// Simple entry point: artistic text, left aligned.
    pub fn outline(&self, spans: &[TextSpan]) -> TextLayout {
        let para = ParagraphStyle::default();
        self.layout(&TextRequest {
            spans,
            frame: None,
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        })
    }

    /// Measure the advance width of a string in a span's style, mm.
    pub fn measure(&self, style: &TextSpan, text: &str) -> f64 {
        if text.is_empty() {
            return 0.0;
        }
        let span = TextSpan {
            text: text.to_string(),
            ..style.clone()
        };
        self.outline(&[span]).bounds.width()
    }

    // ----- shaping -----------------------------------------------------------

    fn metrics(&self, span: &TextSpan) -> Metrics {
        let Some(id) = self.face_for(&span.font_family, span.bold, span.italic) else {
            let s = span.size_pt * PT_MM;
            return Metrics {
                size: s,
                ascent: s * 0.8,
                win_ascent: s * 0.8,
                descent: s * 0.2,
                line_height: s * 1.2,
                char_height: s,
                underline_pos: -s * 0.1,
                strike_pos: s * 0.3,
            };
        };
        let Some((data, index)) = self.face_data(id) else {
            return Metrics::default();
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            return Metrics::default();
        };
        let scale = span.size_pt * PT_MM / face.units_per_em() as f64;
        let (asc, desc, gap) = face_line_metrics(&face);
        let (asc, desc, gap) = (asc * scale, desc * scale, gap * scale);
        let win = face
            .tables()
            .os2
            .map(|t| f64::from(t.windows_ascender()) * scale)
            .filter(|w| *w > 0.0)
            .unwrap_or(asc);
        let ul = face.underline_metrics();
        let st = face.strikeout_metrics();
        Metrics {
            size: span.size_pt * PT_MM,
            ascent: asc,
            win_ascent: win,
            descent: desc,
            line_height: asc + desc + gap,
            char_height: char_height(&face).map_or(asc + desc, |h| h * scale),
            underline_pos: ul.map(|u| u.position as f64 * scale).unwrap_or(-desc * 0.5),
            strike_pos: st.map(|s| s.position as f64 * scale).unwrap_or(asc * 0.35),
        }
    }

    /// Shape one run of text in one span's style into glyphs, with the
    /// paragraph's character and word spacing. Letters the span's face
    /// lacks are drawn with a face that has them. `breaks` are the
    /// characters (counted like `char_base`) where another span shaped
    /// with this one starts: no ligature joins letters across them.
    #[allow(clippy::too_many_arguments)]
    fn shape_run(
        &self,
        span: &TextSpan,
        span_idx: usize,
        text: &str,
        size_scale: f64,
        char_base: usize,
        para: &ParagraphStyle,
        breaks: &[usize],
        levels: Option<&[u8]>,
    ) -> Vec<Glyph> {
        let mut out = Vec::new();
        if text.is_empty() {
            return out;
        }
        let Some(id) = self.face_for(&span.font_family, span.bold, span.italic) else {
            return out;
        };
        // Text in the symbol encoding drawn without that font: the
        // characters its codes stand for, one for one.
        let mapped: String;
        let text = if symbol_encoded(&span.font_family) && !self.has_symbol_cmap(id) {
            mapped = text.chars().map(symbol_to_unicode).collect();
            mapped.as_str()
        } else {
            text
        };
        // All caps (#1209): the shaper sees capitals, the text stays as
        // typed.
        let caps: String;
        let text = if span.all_caps {
            caps = capitals(text);
            caps.as_str()
        } else {
            text
        };
        // Digits drawn as the paragraph asks (#5249): the shaper sees
        // the Persian or Arabic-Indic digits, one character for each one
        // typed, the text stays as typed.
        let digits = para.digits.shown_text(text);
        let text = digits.as_deref().unwrap_or(text);
        // A font with a script at the places of code page 1252 draws the
        // characters of 0x80 to 0x9F under the name it maps them by.
        let twins: Option<String> = text
            .chars()
            .any(|c| cp1252_twin(c).is_some())
            .then(|| {
                let (data, index) = self.face_data(id)?;
                let face = ttf_parser::Face::parse(&data, index).ok()?;
                cp1252_remapped(&face, text)
            })
            .flatten();
        let text = twins.as_deref().unwrap_or(text);
        // The runs of each direction, in text order, each with its level
        // (#628); text with no right-to-left letter is one run whose
        // direction harfbuzz takes from its script.
        // The levels of the whole paragraph where they were worked out
        // (#5249), one per character of this run.
        let given = levels
            .and_then(|l| l.get(char_base..char_base + text.chars().count()))
            .map(|l| {
                let mut runs: Vec<(Range<usize>, Option<u8>)> = Vec::new();
                for ((i, c), &lv) in text.char_indices().zip(l) {
                    let lv = (lv != NO_LEVEL).then_some(lv);
                    let end = i + c.len_utf8();
                    match runs.last_mut() {
                        Some((r, l)) if *l == lv => r.end = end,
                        _ => runs.push((i..end, lv)),
                    }
                }
                runs
            });
        let runs: Vec<(Range<usize>, Option<u8>)> = match given {
            Some(r) => r,
            None => match bidi_runs(text, para.direction.is_right_to_left()) {
                Some(r) => r.into_iter().map(|(r, l)| (r, Some(l))).collect(),
                None => vec![(0..text.len(), None)],
            },
        };
        for (run, level) in runs {
            let rtl = level.is_some_and(|l| l % 2 == 1);
            for (range, face) in self.coverage_runs(id, &text[run.clone()], span.bold, span.italic)
            {
                let range = run.start + range.start..run.start + range.end;
                // Each script on its own: one buffer takes the script of
                // its first letter, so Hindi after a Latin word lost its
                // half forms and conjuncts (#599).
                let parts: Vec<Range<usize>> = if rtl {
                    std::iter::once(0..range.len()).collect()
                } else {
                    script_runs(&text[range.clone()])
                };
                for part in parts {
                    let part = range.start + part.start..range.start + part.end;
                    let before = text[..part.start].chars().count();
                    out.extend(self.shape_with(
                        face,
                        span,
                        span_idx,
                        &text[part],
                        size_scale,
                        char_base + before,
                        para,
                        level,
                        breaks,
                    ));
                }
            }
        }
        out
    }

    /// The face maps codes through a symbol character map (Windows
    /// platform, encoding 0), as fonts made for the symbol encoding do.
    fn has_symbol_cmap(&self, id: fontdb::ID) -> bool {
        let Some((data, index)) = self.face_data(id) else {
            return false;
        };
        ttf_parser::Face::parse(&data, index).is_ok_and(|f| {
            f.tables().cmap.is_some_and(|c| {
                c.subtables
                    .into_iter()
                    .any(|s| s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0)
            })
        })
    }

    /// `text` cut into runs that one face draws: `primary` where it has
    /// the letters, else the face [`FontSystem::fallback_face`] finds.
    /// Spaces, controls and combining marks stay with the run before them.
    fn coverage_runs(
        &self,
        primary: fontdb::ID,
        text: &str,
        bold: bool,
        italic: bool,
    ) -> Vec<(Range<usize>, fontdb::ID)> {
        let whole = vec![(0..text.len(), primary)];
        let Some((data, index)) = self.face_data(primary) else {
            return whole;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, index) else {
            return whole;
        };
        if text
            .chars()
            .all(|c| inherits_face(c) || face_glyph(&face, c).is_some())
        {
            return whole;
        }
        // Every letter the face lacks looked for in the other fonts at
        // once (#4636).
        let mut lacking: Vec<char> = text
            .chars()
            .filter(|&c| !inherits_face(c) && face_glyph(&face, c).is_none())
            .collect();
        lacking.sort_unstable();
        lacking.dedup();
        self.prefetch_fallbacks(&lacking, bold, italic);
        // One face for each syllable: the span's when it has all of its
        // letters, else the face that has the first one it lacks (#599).
        let mut runs: Vec<(Range<usize>, fontdb::ID)> = Vec::new();
        let mut chars = text.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let mut end = i + c.len_utf8();
            let mut lacks = (!inherits_face(c) && face_glyph(&face, c).is_none()).then_some(c);
            let mut last = c;
            while let Some(&(j, n)) = chars.peek() {
                if !continues_syllable(last, n) {
                    break;
                }
                if lacks.is_none() && !inherits_face(n) && face_glyph(&face, n).is_none() {
                    lacks = Some(n);
                }
                end = j + n.len_utf8();
                last = n;
                chars.next();
            }
            let id = match lacks {
                Some(l) => self.fallback_face(l, bold, italic).unwrap_or(primary),
                None if inherits_face(c) => runs.last().map(|r| r.1).unwrap_or(primary),
                None => primary,
            };
            match runs.last_mut() {
                Some(last) if last.1 == id => last.0.end = end,
                _ => runs.push((i..end, id)),
            }
        }
        runs
    }

    /// The face that draws `c` when the span's face lacks it: the fonts
    /// made for its script (see [`script_fonts`]) first, then any face
    /// that has it, upright faces of the span's weight first. Offered
    /// families made for the script are asked for. Remembered per letter
    /// until fonts are added.
    fn fallback_face(&self, c: char, bold: bool, italic: bool) -> Option<fontdb::ID> {
        let key = (c, bold, italic);
        if let Some(hit) = self
            .fallbacks
            .lock()
            .ok()
            .and_then(|m| m.get(&key).copied())
        {
            return hit;
        }
        let found = self.find_fallback(c, bold, italic);
        if let Ok(mut m) = self.fallbacks.lock() {
            if m.len() > 20000 {
                m.clear();
            }
            m.insert(key, found);
        }
        found
    }

    fn find_fallback(&self, c: char, bold: bool, italic: bool) -> Option<fontdb::ID> {
        if let Some(id) = self.script_fallback(c, bold, italic) {
            return Some(id);
        }
        if !searched_in_every_face(c) {
            return None;
        }
        self.scan_faces(&[c], bold)[0]
    }

    /// The face of the fonts made for `c`'s script (see [`script_fonts`])
    /// that has it, asking for offered families that are not installed.
    fn script_fallback(&self, c: char, bold: bool, italic: bool) -> Option<fontdb::ID> {
        let weight = if bold {
            fontdb::Weight::BOLD
        } else {
            fontdb::Weight::NORMAL
        };
        let style = if italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        };
        for name in script_fonts(c) {
            if !self.has_family(name) {
                self.request_offered(name);
                continue;
            }
            let db = self.db();
            let q = fontdb::Query {
                families: &[fontdb::Family::Name(name)],
                weight,
                stretch: fontdb::Stretch::Normal,
                style,
            };
            if let Some(id) = db.query(&q) {
                let covers = db
                    .with_face_data(id, |d, i| {
                        ttf_parser::Face::parse(d, i)
                            .ok()
                            .filter(has_outlines)
                            .and_then(|f| f.glyph_index(c).filter(|g| !picture_only(&f, *g)))
                            .is_some()
                    })
                    .unwrap_or(false);
                if covers {
                    return Some(id);
                }
            }
        }
        None
    }

    /// For each of `chars`, a face of any font that has it: upright
    /// faces of the weight asked for first. All of them in one pass over
    /// the installed faces, each face read once: a pass for each letter
    /// read every font on the computer again for each emoji or letter of
    /// another script no font had, so pasting a chat message with a few
    /// of them held the window for many seconds on a computer with many
    /// fonts (#4636).
    fn scan_faces(&self, chars: &[char], bold: bool) -> Vec<Option<fontdb::ID>> {
        let mut best: Vec<Option<fontdb::ID>> = vec![None; chars.len()];
        let mut any: Vec<Option<fontdb::ID>> = vec![None; chars.len()];
        let db = self.db();
        for f in db.faces() {
            if best.iter().all(Option::is_some) {
                break;
            }
            let preferred = f.style == fontdb::Style::Normal && (f.weight.0 >= 600) == bold;
            db.with_face_data(f.id, |d, i| {
                let Some(face) = ttf_parser::Face::parse(d, i).ok().filter(has_outlines) else {
                    return;
                };
                for (k, &c) in chars.iter().enumerate() {
                    if best[k].is_some() || (!preferred && any[k].is_some()) {
                        continue;
                    }
                    if face.glyph_index(c).is_some_and(|g| !picture_only(&face, g)) {
                        if preferred {
                            best[k] = Some(f.id);
                        }
                        any[k].get_or_insert(f.id);
                    }
                }
            });
        }
        best.into_iter().zip(any).map(|(b, a)| b.or(a)).collect()
    }

    /// The fallback faces of all of `chars` worked out at once and
    /// remembered (see [`FontSystem::scan_faces`]), before the letters of
    /// a text are looked up one by one (#4636).
    fn prefetch_fallbacks(&self, chars: &[char], bold: bool, italic: bool) {
        let mut need: Vec<char> = Vec::new();
        for &c in chars {
            let key = (c, bold, italic);
            let known = self
                .fallbacks
                .lock()
                .ok()
                .is_some_and(|m| m.contains_key(&key));
            if known || need.contains(&c) {
                continue;
            }
            let found = self.script_fallback(c, bold, italic);
            if found.is_some() || !searched_in_every_face(c) {
                if let Ok(mut m) = self.fallbacks.lock() {
                    m.insert(key, found);
                }
                continue;
            }
            need.push(c);
        }
        if need.len() < 2 {
            return;
        }
        let found = self.scan_faces(&need, bold);
        if let Ok(mut m) = self.fallbacks.lock() {
            if m.len() + need.len() > 20000 {
                m.clear();
            }
            for (c, id) in need.into_iter().zip(found) {
                m.insert((c, bold, italic), id);
            }
        }
    }

    /// Draw glyph `key.2` of `face` into `sink`: the font's outline is
    /// read once per face, axis values and glyph and kept in font units,
    /// so a letter repeated over many texts is not decoded again (#4946).
    /// The sink scales and places it as when it reads the font itself.
    fn glyph_outline(
        &self,
        face: &ttf_parser::Face,
        key: GlyphKey,
        sink: &mut impl ttf_parser::OutlineBuilder,
    ) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut h);
        let shard = &self.raw_glyphs[(h.finish() as usize) % GLYPH_SHARDS];
        let kept = shard.lock().ok().and_then(|c| c.map.get(&key).cloned());
        let raw = match kept {
            Some(raw) => raw,
            None => {
                let mut raw = RawGlyph::default();
                face.outline_glyph(ttf_parser::GlyphId(key.2), &mut raw);
                let raw = Arc::new(raw);
                if let Ok(mut c) = shard.lock() {
                    while c.map.len() >= GLYPHS_KEPT_PER_SHARD {
                        let Some(old) = c.order.pop_front() else { break };
                        c.map.remove(&old);
                    }
                    if c.map.insert(key, raw.clone()).is_none() {
                        c.order.push_back(key);
                    }
                }
                raw
            }
        };
        raw.replay(sink);
    }

    /// Shape `text` with the face `id` (see [`FontSystem::shape_run`]).
    #[allow(clippy::too_many_arguments)]
    fn shape_with(
        &self,
        id: fontdb::ID,
        span: &TextSpan,
        span_idx: usize,
        text: &str,
        size_scale: f64,
        char_base: usize,
        para: &ParagraphStyle,
        level: Option<u8>,
        breaks: &[usize],
    ) -> Vec<Glyph> {
        let mut out = Vec::new();
        let Some((data, index)) = self.face_data(id) else {
            return out;
        };
        let Ok(mut face) = ttf_parser::Face::parse(&data, index) else {
            return out;
        };
        // The shaper's face from the face already parsed, not parsed a
        // second time (#4946).
        let mut hb = rustybuzz::Face::from_face(face.clone());
        let target = self
            .face_and_weight(&span.font_family, span.bold, span.italic)
            .map_or(if span.bold { 700 } else { 400 }, |(_, w)| w);
        let Instance {
            weight,
            slanted,
            coords,
            own_weight,
            own_slant,
        } = set_axes(
            &mut face,
            &mut hb,
            target,
            span.italic,
            &span.variations,
            Some(span.size_pt * size_scale),
        );
        // The axis values the glyphs are drawn at, for the glyph cache.
        let axes = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (tag, v) in &coords {
                tag.hash(&mut h);
                v.to_bits().hash(&mut h);
            }
            h.finish()
        };
        let font = tracedraw_core::document::text_outline::GlyphFont {
            data: data.clone(),
            index,
            coords,
        };
        // Superscript and subscript (#1201): the font's own forms when it
        // has the feature, else the characters drawn smaller and shifted
        // off the baseline (`TextPosition::SYNTHETIC_SCALE`,
        // `TextPosition::synthetic_shift`). The tracking, the baseline
        // shift set by hand and the pen stay with the full size.
        let position_feature = span.position.feature().filter(|tag| {
            hb.raw_face()
                .table(ttf_parser::Tag::from_bytes(b"GSUB"))
                .is_some_and(|gsub| catalog::feature_tags(gsub).contains(&tag_bytes(tag)))
        });
        let synthetic = span.position.feature().is_some() && position_feature.is_none();
        let full_size_pt = span.size_pt * size_scale;
        let size_pt = if synthetic {
            full_size_pt * tracedraw_core::TextPosition::SYNTHETIC_SCALE
        } else {
            full_size_pt
        };
        let upem = face.units_per_em() as f64;
        let scale = size_pt * PT_MM / upem;
        // A heavy weight the face lacks is drawn thicker.
        // Not when the text sets the weight or slant axis itself (#870).
        let synth_bold = target >= 600 && weight < 600 && !own_weight;
        let synth_italic = span.italic && !slanted && !own_slant;
        let tracking = span.tracking_pct / 100.0 * full_size_pt * PT_MM;
        // Character width (#2190): each glyph and its advance narrowed or
        // widened about its origin; the tracking stays with the size.
        let width = if span.width_pct.is_finite() {
            (span.width_pct / 100.0).clamp(0.01, 100.0)
        } else {
            1.0
        };
        let widen = (width != 1.0).then(|| Affine::scale_non_uniform(width, 1.0));
        let mut baseline = span.baseline_shift_pt * PT_MM;
        if synthetic {
            baseline += span.position.synthetic_shift() * full_size_pt * PT_MM;
        }
        // Character spacing counts in widths of a space; word spacing
        // scales the spaces themselves.
        let space_adv = face
            .glyph_index(' ')
            .and_then(|g| face.glyph_hor_advance(g))
            .map(|a| a as f64 * scale)
            .unwrap_or(size_pt * PT_MM * 0.25);
        let char_spacing = para.char_spacing_pct.clamp(-100.0, 2000.0) / 100.0 * space_adv;
        let word_scale = para.word_spacing_pct.clamp(0.0, 2000.0) / 100.0;
        // Shifted and rotated characters: about the glyph's origin on its
        // shifted baseline; the pen does not move with them.
        let shift_x = span.offset_x_pct / 100.0 * full_size_pt * PT_MM;
        let place = if span.angle_deg.abs() > 1e-9 || shift_x.abs() > 1e-12 {
            Some(
                Affine::translate((shift_x, 0.0))
                    * Affine::rotate_about(span.angle_deg.to_radians(), Point::new(0.0, baseline)),
            )
        } else {
            None
        };

        // Each feature on or off as the span says ("smcp" on, "-liga"
        // off, see `TextSpan::set_feature`); an entry that is no feature
        // is skipped.
        let mut features: Vec<rustybuzz::Feature> = span
            .features
            .iter()
            .filter_map(|f| tracedraw_core::document::parse_feature(f))
            .map(|(tag, on)| {
                let tag = rustybuzz::ttf_parser::Tag::from_bytes_lossy(tag.as_bytes());
                rustybuzz::Feature::new(tag, u32::from(on), ..)
            })
            .collect();
        if let Some(tag) = position_feature {
            features.push(rustybuzz::Feature::new(
                rustybuzz::ttf_parser::Tag::from_bytes_lossy(tag.as_bytes()),
                1,
                ..,
            ));
        }
        // Letters of two spans shaped together keep their own colours: no
        // ligature forms over the two letters either side of the change
        // (a font may form one from a lookahead past its first letter);
        // kerning and the other features still see across it.
        for b in breaks {
            let Some(k) = b.checked_sub(char_base).filter(|k| *k > 0) else {
                continue;
            };
            let Some((at, c)) = text.char_indices().nth(k) else {
                continue;
            };
            let from = text[..at].char_indices().next_back().map_or(at, |(i, _)| i);
            for tag in [b"liga", b"clig", b"dlig"] {
                features.push(rustybuzz::Feature::new(
                    rustybuzz::ttf_parser::Tag::from_bytes(tag),
                    0,
                    from..at + c.len_utf8(),
                ));
            }
        }
        // Vertical text takes the font's vertical forms (brackets and
        // punctuation turned or moved for columns) for its upright
        // letters.
        if para.vertical && text.chars().any(upright) {
            features.push(rustybuzz::Feature::new(
                rustybuzz::ttf_parser::Tag::from_bytes(b"vert"),
                1,
                ..,
            ));
        }
        // Enclosed characters (#1209): the font's enclosed forms where it
        // has them, else a ring drawn round each glyph below.
        let nalt = span.enclosed
            && face.tables().gsub.is_some_and(|g| {
                g.features
                    .index(ttf_parser::Tag::from_bytes(b"nalt"))
                    .is_some()
            });
        if nalt {
            features.push(rustybuzz::Feature::new(
                rustybuzz::ttf_parser::Tag::from_bytes(b"nalt"),
                1,
                ..,
            ));
        }
        let ring = span.enclosed && !nalt;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        // A font made for the symbol encoding (a Windows symbol character
        // map and no Unicode one) has a letter of its own at every code
        // 0x20 to 0xFF. Older Tamil fonts set ஷ at 0xAD, and their
        // keyboard layout sends that code for its key: it comes in as
        // U+00AD, the soft hyphen, which the shaper leaves out of every
        // font as a character nobody sees. In such a font it is drawn
        // like the other codes (#1937). So is it in a font whose Unicode
        // map puts a letter there (older Tamil fonts made over the Latin
        // codes, Senthamil among them, #5202): its glyph is shaped like a
        // letter, where a soft hyphen is a short, wide dash.
        let symbol_only = text.contains('\u{AD}')
            && (soft_hyphen_is_letter(&face)
                || face.tables().cmap.is_some_and(|c| {
                let mut symbol = false;
                for s in c.subtables {
                    if s.is_unicode() {
                        return false;
                    }
                    symbol |=
                        s.platform_id == ttf_parser::PlatformId::Windows && s.encoding_id == 0;
                }
                symbol
            }));
        if symbol_only {
            buffer.set_flags(rustybuzz::BufferFlags::PRESERVE_DEFAULT_IGNORABLES);
        }
        // The direction the bidirectional runs gave, whatever the script
        // (digits and spaces inside right-to-left text included).
        if let Some(l) = level {
            buffer.set_direction(if l % 2 == 1 {
                rustybuzz::Direction::RightToLeft
            } else {
                rustybuzz::Direction::LeftToRight
            });
        }
        let rtl = buffer.direction() == rustybuzz::Direction::RightToLeft;
        let level = level.unwrap_or(u8::from(rtl));
        let glyphs = rustybuzz::shape(&hb, &features, buffer);
        let infos = glyphs.glyph_infos();
        let positions = glyphs.glyph_positions();
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let complex = complex_text(text);
        // The characters each glyph stands for: from its cluster to the
        // next cluster (in text order); the first glyph of a cluster
        // carries them.
        let mut starts: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        // (Looked up by halves and in a set: a search from the start for
        // each glyph made a long text take seconds to lay out.)
        let mut claimed: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let size_mm = size_pt * PT_MM;
        let hyphen_glyph = {
            let gid = face.glyph_index('-');
            gid.map(|g| {
                let mut sink = OutlineSink {
                    path: BezPath::new(),
                    scale,
                    x: 0.0,
                    y: baseline,
                };
                self.glyph_outline(&face, (id, axes, g.0), &mut sink);
                Arc::new(HyphenGlyph {
                    path: widen.map_or_else(|| sink.path.clone(), |w| w * sink.path.clone()),
                    advance: face.glyph_hor_advance(g).unwrap_or(0) as f64 * scale * width,
                })
            })
        };
        for (info, pos) in infos.iter().zip(positions) {
            // A letter the shaper's character map lacks while another map
            // of the font has it (a symbol map beside a Unicode one, the
            // places of code page 1252 under their other name, as older
            // fonts with a script at the places of Latin letters have):
            // the glyph the font has for it, never the empty notdef
            // (#1358). The run went to this face because it has the
            // letter ([`FontSystem::coverage_runs`]).
            let stand_in = (info.glyph_id == 0)
                .then(|| text.get(info.cluster as usize..)?.chars().next())
                .flatten()
                .and_then(|c| face_glyph(&face, c))
                .filter(|g| g.0 != 0);
            let gid = stand_in.unwrap_or(ttf_parser::GlyphId(info.glyph_id as u16));
            let mut sink = OutlineSink {
                path: BezPath::new(),
                scale,
                x: 0.0,
                y: baseline,
            };
            self.glyph_outline(&face, (id, axes, gid.0), &mut sink);
            let mut gp = sink.path;
            if synth_italic {
                gp = Affine::new([1.0, 0.0, 0.2, 1.0, 0.0, 0.0]) * gp;
            }
            if synth_bold {
                // Heavier by moving the outline outward, as wide as the
                // copy shifted right that it replaces (#5326): the left
                // edge stays, strokes thicken across and a little up and
                // down.
                let off = size_pt * PT_MM * 0.02;
                gp = Affine::translate((off * 0.5, 0.0)) * embolden::embolden(&gp, off, off * 0.5);
            }
            if let Some(w) = widen {
                gp = w * gp;
            }
            let cluster = chars
                .binary_search_by_key(&(info.cluster as usize), |(i, _)| *i)
                .ok();
            let ch = cluster
                .and_then(|k| chars.get(k))
                .map(|(_, c)| *c)
                .unwrap_or(' ');
            let mut adv = match stand_in {
                Some(g) => {
                    signed_advance(&face, i32::from(face.glyph_hor_advance(g).unwrap_or(0))) as f64
                        * scale
                }
                None => signed_advance(&face, pos.x_advance) as f64 * scale,
            };
            adv *= width;
            if ch == ' ' {
                adv *= word_scale;
            }
            // The ring round an enclosed glyph (#1209), centred on its
            // advance, which grows to the ring's room when it is narrower;
            // the glyph moves to the middle of that room.
            let mut ring_shift = 0.0;
            if ring && !ch.is_whitespace() {
                let room = ENCLOSURE_ADVANCE * size_mm;
                if adv < room {
                    ring_shift = (room - adv) / 2.0;
                    adv = room;
                    gp = Affine::translate((ring_shift, 0.0)) * gp;
                }
                let ring_path = enclosure_ring(adv, baseline + size_mm * 0.35, size_mm, gp.area());
                gp.extend(ring_path.elements().iter().copied());
            }
            if let Some(a) = place {
                gp = a * gp;
            }
            let start = info.cluster as usize;
            let cluster_end = starts
                .get(starts.partition_point(|c| *c <= start))
                .copied()
                .unwrap_or(text.len());
            let further = claimed.contains(&start);
            let joins = further
                || complex
                    && text
                        .get(..start)
                        .and_then(|t| t.chars().next_back())
                        .is_some_and(|p| {
                            text.get(start..)
                                .and_then(|t| t.chars().next())
                                .is_some_and(|c| continues_syllable(p, c))
                        });
            // The join after the cluster, on its first glyph (#3827).
            let kashida = if further || !rtl {
                0
            } else {
                kashida::rank_after_cluster(text, start, cluster_end).unwrap_or(0)
            };
            let cluster_text = if further {
                String::new()
            } else {
                claimed.insert(start);
                text.get(start..cluster_end).unwrap_or("").to_string()
            };
            // As the outline above: slanted, widened, then moved into the
            // ring's room.
            let mut local = Affine::translate((0.0, baseline)) * Affine::scale(size_mm);
            if synth_italic {
                local = Affine::new([1.0, 0.0, 0.2, 1.0, 0.0, 0.0]) * local;
            }
            if let Some(w) = widen {
                local = w * local;
            }
            local = Affine::translate((ring_shift, 0.0)) * local;
            if let Some(a) = place {
                local = a * local;
            }
            let src = Arc::new(GlyphSource {
                font: font.clone(),
                gid: gid.0,
                local,
                text: cluster_text,
                // A ring drawn round the glyph goes with it as curves.
                exact: !synth_bold && !(ring && !ch.is_whitespace()),
            });
            // Character spacing goes between letters: a space takes the
            // word spacing alone, and the letter before it gives back its
            // character spacing (#2586).
            let word_break = ch == ' ' || ch == '\u{3000}';
            let spacing = if word_break { 0.0 } else { char_spacing };
            if word_break && !rtl {
                if let Some(prev) = out.last_mut().filter(|g| g.spacing != 0.0 && !g.rtl) {
                    prev.advance -= prev.spacing;
                    prev.spacing = 0.0;
                }
            }
            out.push(Glyph {
                path: Arc::new(gp),
                advance: adv + tracking + spacing,
                x_offset: pos.x_offset as f64 * scale * width,
                y_offset: pos.y_offset as f64 * scale,
                shift_x,
                ch,
                char_idx: char_base + cluster.unwrap_or(0),
                char_end: char_base + chars.partition_point(|(i, _)| *i < cluster_end),
                rtl,
                level,
                span: span_idx,
                joins,
                hyphen_after: hyphen_glyph.clone(),
                spacing,
                src: Some(src),
                kashida,
                grow: 0.0,
            });
        }
        // Right to left the glyphs come as they are seen: back to text
        // order, for the line breaker (#628).
        if rtl {
            out.reverse();
        }
        out
    }

    /// The kashida of span `si`'s face, shaped once for a layout; `None`
    /// when the face has none (#3827).
    fn tatweel(
        &self,
        spans: &[TextSpan],
        si: usize,
        size_scale: f64,
        ps: &ParagraphStyle,
    ) -> Option<Glyph> {
        let span = spans.get(si)?;
        self.shape_run(span, si, "\u{0640}", size_scale, 0, ps, &[], None)
            .into_iter()
            .next()
            .filter(|t| t.advance > 1e-6 && t.src.as_ref().is_some_and(|s| s.gid != 0))
    }

    /// `glyphs` with every word of connected letters lengthened at its
    /// best join by the paragraph's kashida growth (Medium and High,
    /// #5210), the join chosen as a line's stretch chooses it
    /// ([`kashida_widths`]): so the text runs longer and takes more lines.
    fn grow_words(
        &self,
        glyphs: &[Glyph],
        spans: &[TextSpan],
        metrics: &[Metrics],
        size_scale: f64,
        ps: &ParagraphStyle,
    ) -> Vec<Glyph> {
        let mut out = glyphs.to_vec();
        let grow = ps.kashida.grow_em();
        let mut has: HashMap<usize, bool> = HashMap::new();
        let mut best: Option<(u8, usize)> = None;
        let mut chosen: Vec<usize> = Vec::new();
        for i in 0..out.len() {
            let g = &out[i];
            if g.ch.is_whitespace() || !g.rtl {
                chosen.extend(best.take().map(|b| b.1));
                continue;
            }
            if g.kashida == 0 {
                continue;
            }
            let next = out[i + 1..].iter().find(|n| n.char_idx != g.char_idx);
            if !next.is_some_and(|n| n.rtl && n.char_idx == g.char_end) {
                continue;
            }
            let face_has = *has
                .entry(g.span)
                .or_insert_with(|| self.tatweel(spans, g.span, size_scale, ps).is_some());
            if face_has && best.is_none_or(|(r, _)| g.kashida <= r) {
                best = Some((g.kashida, i));
            }
        }
        chosen.extend(best.map(|b| b.1));
        for i in chosen {
            let w = grow * metrics.get(out[i].span).map_or(0.0, |m| m.size);
            out[i].advance += w;
            out[i].grow = w;
        }
        out
    }

    // ----- layout ------------------------------------------------------------

    /// Full layout of a text object.
    pub fn layout(&self, req: &TextRequest) -> TextLayout {
        self.layout_with(req, false, false)
    }

    /// [`FontSystem::layout`], shared: the same text asked for again
    /// (by the caret, the marks of non-printing characters, the outline
    /// drawn, in the same frame or the frames after) gets the layout
    /// already made instead of breaking its lines anew (#4172). Any
    /// change to the text, its formatting, its frame or path, the
    /// default tab step or the fonts makes a new one.
    pub fn layout_shared(&self, req: &TextRequest) -> Arc<TextLayout> {
        self.layout_keyed(req, Self::cache_key(req))
    }

    /// [`FontSystem::layout_shared`] for a text whose key is worked out.
    fn layout_keyed(&self, req: &TextRequest, key: TextKey) -> Arc<TextLayout> {
        /// Texts kept: those edited and drawn around the same time.
        const KEPT: usize = 16;
        // The entry for this text, made empty when new: only the work for
        // the same text waits on it, other texts lay out side by side.
        let cell = match self.laid.lock() {
            Ok(mut c) => match c.iter().rev().find(|(k, _)| *k == key) {
                Some((_, cell)) => cell.clone(),
                None => {
                    let cell = LaidCell::default();
                    c.push_back((key, cell.clone()));
                    while c.len() > KEPT {
                        c.pop_front();
                    }
                    cell
                }
            },
            Err(_) => return Arc::new(self.layout(req)),
        };
        cell.get_or_init(|| Arc::new(self.layout(req))).clone()
    }

    /// True when [`FontSystem::layout_shared`] keeps `req` laid out.
    #[cfg(test)]
    fn is_laid(&self, req: &TextRequest) -> bool {
        let key = Self::cache_key(req);
        self.laid
            .lock()
            .is_ok_and(|c| c.iter().any(|(k, cell)| *k == key && cell.get().is_some()))
    }

    /// The glyphs of a text object as its fonts draw them, placed as
    /// [`FontSystem::layout`] places its outline, and its other marks
    /// (underlines, strike lines, added hyphens) as curves.
    pub fn glyph_layout(&self, req: &TextRequest) -> GlyphLayout {
        self.layout_with(req, true, false).glyph_layout
    }

    /// [`FontSystem::layout`] of the part of a paragraph text its frame
    /// shows: the line breaking stops at the first line that does not
    /// fit, so a long text that overflows a small frame costs no more
    /// than what shows. `path`, `overflow` and `fitted_chars` are those of
    /// the whole layout; `lines`, `baselines` and `bounds` end at that
    /// line. For a frame being resized, laid out anew every frame (#1327).
    pub fn layout_fitted(&self, req: &TextRequest) -> TextLayout {
        self.layout_with(req, false, true)
    }

    /// True when the glyphs of `req` are shaped and kept (see
    /// [`FontSystem::shaped`]): laying it out in another frame only
    /// breaks its lines.
    pub fn is_shaped(&self, req: &TextRequest) -> bool {
        let key = self.shaping_key(req, 1.0);
        self.shaped.lock().is_ok_and(|c| c.contains_key(&key))
    }

    fn layout_with(&self, req: &TextRequest, collect: bool, fitted_only: bool) -> TextLayout {
        if req.para.type_block && req.frame.is_some() && req.on_path.is_none() {
            if let Some((spans, para)) = self.type_block(req) {
                let block = TextRequest {
                    spans: &spans,
                    para: &para,
                    align: TextAlign::ForceJustify,
                    ..*req
                };
                return self.layout_scaled(&block, 1.0, collect, fitted_only);
            }
        }
        if req.para.fit_to_frame && req.frame.is_some() {
            // Scale the font size so the text fills the frame height.
            let (mut lo, mut hi) = (0.1, 20.0);
            let mut best = 1.0;
            for _ in 0..14 {
                let mid = (lo + hi) / 2.0;
                let l = self.layout_scaled(req, mid, false, fitted_only);
                if l.overflow {
                    hi = mid;
                } else {
                    best = mid;
                    lo = mid;
                }
            }
            return self.layout_scaled(req, best, collect, fitted_only);
        }
        self.layout_scaled(req, 1.0, collect, fitted_only)
    }

    /// A type block of `req` (see `ParagraphStyle::type_block`): its
    /// spans with each line's sizes scaled to fill the frame's width and
    /// the space before each line turned into a line break (one
    /// character for another, so the characters keep their places), and
    /// the paragraph settings that lay it out line by line. The breaks
    /// come from a target width: each paragraph is broken into lines of
    /// about that natural width, every line scaled to the frame's width,
    /// and of the targets tried the one whose lines fill the frame's
    /// height most nearly without passing it wins (the most nearly, if
    /// every one passes it). `None` with no words.
    fn type_block(&self, req: &TextRequest) -> Option<(Vec<TextSpan>, ParagraphStyle)> {
        let frame = req.frame?;
        let para = req.para;
        let width = (frame.width - para.left_indent - para.right_indent).max(1.0);
        // The characters with the span each comes from.
        let chars: Vec<(char, usize)> = req
            .spans
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.text.chars().map(move |c| (c, i)))
            .collect();
        // Words: runs of characters between spaces and line breaks, by
        // paragraph.
        let mut paras: Vec<Vec<(usize, usize)>> = vec![Vec::new()];
        let mut start = None;
        for (k, (c, _)) in chars.iter().enumerate() {
            let gap = c.is_whitespace();
            if gap {
                if let Some(s) = start.take() {
                    if let Some(p) = paras.last_mut() {
                        p.push((s, k));
                    }
                }
                if *c == '\n' || *c == '\u{2029}' {
                    paras.push(Vec::new());
                }
            } else if start.is_none() {
                start = Some(k);
            }
        }
        if let Some(s) = start {
            if let Some(p) = paras.last_mut() {
                p.push((s, chars.len()));
            }
        }
        if paras.iter().all(|p| p.is_empty()) {
            return None;
        }
        // The spans of characters `a..b`, sizes times `scale`.
        let slice = |a: usize, b: usize, scale: f64| -> Vec<TextSpan> {
            let mut out: Vec<TextSpan> = Vec::new();
            for &(c, i) in &chars[a..b] {
                match out.last_mut() {
                    Some(last) if last_span_is(last, &req.spans[i], scale) => {
                        last.text.push(c)
                    }
                    _ => {
                        let mut s = req.spans[i].clone();
                        s.size_pt *= scale;
                        s.text = c.to_string();
                        out.push(s);
                    }
                }
            }
            out
        };
        fn last_span_is(last: &TextSpan, src: &TextSpan, scale: f64) -> bool {
            let mut a = src.clone();
            a.size_pt *= scale;
            a.text.clear();
            let mut b = last.clone();
            b.text.clear();
            a == b
        }
        let plain = ParagraphStyle {
            first_line_indent: 0.0,
            left_indent: 0.0,
            right_indent: 0.0,
            space_before: 0.0,
            space_after: 0.0,
            space_before_pct: None,
            space_after_pct: None,
            bullets: false,
            drop_cap_lines: 0,
            columns: 1,
            column_widths: Vec::new(),
            column_gutters: Vec::new(),
            fit_to_frame: false,
            type_block: false,
            hyphenate: false,
            ..para.clone()
        };
        // Each word's natural width and the size of its letters (mm).
        let measure = |a: usize, b: usize| -> f64 {
            let spans = slice(a, b, 1.0);
            let r = TextRequest {
                spans: &spans,
                frame: None,
                align: TextAlign::Left,
                para: &plain,
                on_path: None,
            };
            self.layout_scaled(&r, 1.0, false, false).bounds.width().max(0.0)
        };
        let size_of = |a: usize, b: usize| -> f64 {
            chars[a..b]
                .iter()
                .map(|(_, i)| req.spans[*i].size_pt * 25.4 / 72.0)
                .fold(0.0, f64::max)
        };
        let words: Vec<Vec<(f64, f64)>> = paras
            .iter()
            .map(|p| p.iter().map(|&(a, b)| (measure(a, b), size_of(a, b))).collect())
            .collect();
        // Lines of about `target` natural width: (first word, last word)
        // per paragraph.
        let lines_for = |target: f64| -> Vec<Vec<(usize, usize)>> {
            words
                .iter()
                .map(|ws| {
                    let mut lines = Vec::new();
                    let mut first = 0;
                    let mut run = 0.0;
                    for (k, (w, size)) in ws.iter().enumerate() {
                        let space = if k > first { size * 0.25 } else { 0.0 };
                        let with = run + space + w;
                        // Break before this word when the line without it
                        // is nearer the target than the line with it.
                        if k > first && (with - target).abs() > (run - target).abs() {
                            lines.push((first, k - 1));
                            first = k;
                            run = *w;
                        } else {
                            run = with;
                        }
                    }
                    if !ws.is_empty() {
                        lines.push((first, ws.len() - 1));
                    }
                    lines
                })
                .collect()
        };
        // Each line's natural width and letter size.
        let line_of = |p: usize, (a, b): (usize, usize)| -> (f64, f64) {
            let ws = &words[p][a..=b];
            let w: f64 = ws.iter().map(|(w, _)| w).sum::<f64>()
                + ws.iter().skip(1).map(|(_, s)| s * 0.25).sum::<f64>();
            let size = ws.iter().map(|(_, s)| *s).fold(0.0, f64::max);
            (w.max(1e-6), size.max(1e-6))
        };
        // How high the lines stand once each fills the width.
        let lead = 1.3;
        let height_of = |lines: &[Vec<(usize, usize)>]| -> f64 {
            lines
                .iter()
                .enumerate()
                .flat_map(|(p, ls)| ls.iter().map(move |l| (p, *l)))
                .map(|(p, l)| {
                    let (w, size) = line_of(p, l);
                    size * lead * width / w
                })
                .sum()
        };
        let widest = words
            .iter()
            .flatten()
            .map(|(w, _)| *w)
            .fold(0.0, f64::max);
        let longest = (0..words.len())
            .map(|p| {
                if words[p].is_empty() {
                    0.0
                } else {
                    line_of(p, (0, words[p].len() - 1)).0
                }
            })
            .fold(0.0, f64::max);
        // The targets' line sets, best first: those whose lines fit the
        // height before those that pass it, each the nearer the better.
        // (fits, how far from the height, the lines)
        type LineSet = (bool, f64, Vec<Vec<(usize, usize)>>);
        let mut sets: Vec<LineSet> = Vec::new();
        let tries = 48;
        for t in 0..=tries {
            let target = widest + (longest - widest).max(0.0) * t as f64 / tries as f64;
            let lines = lines_for(target);
            if sets.iter().any(|(_, _, l)| *l == lines) {
                continue;
            }
            let h = height_of(&lines);
            sets.push((h <= frame.height, (frame.height - h).abs(), lines));
        }
        sets.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.total_cmp(&y.1)));
        let block_para = ParagraphStyle {
            left_indent: para.left_indent,
            right_indent: para.right_indent,
            ..plain.clone()
        };
        // A line's own width as laid out (its words and the spaces
        // between them), characters `a..b`.
        let line_width = |a: usize, b: usize| -> f64 {
            let spans = slice(a, b, 1.0);
            let r = TextRequest {
                spans: &spans,
                frame: None,
                align: TextAlign::Left,
                para: &plain,
                on_path: None,
            };
            let l = self.layout_scaled(&r, 1.0, false, false);
            l.lines
                .first()
                .and_then(|x| Some(x.ends.last()? - x.starts.first()?))
                .filter(|w| *w > 1e-6)
                .unwrap_or_else(|| l.bounds.width().max(1e-6))
        };
        // The spans of a line set, every line `fill` of the width: each
        // line's characters scaled, a line break for the space before
        // each line but a paragraph's first.
        let build = |lines: &[Vec<(usize, usize)>], fill: f64| -> Vec<TextSpan> {
            let mut scale_at = vec![1.0f64; chars.len()];
            let mut breaks = Vec::new();
            for (p, ls) in lines.iter().enumerate() {
                for (n, &(a, b)) in ls.iter().enumerate() {
                    let (from, to) = (paras[p][a].0, paras[p][b].1);
                    let s = fill * width / line_width(from, to);
                    for v in &mut scale_at[from..to] {
                        *v = s;
                    }
                    if n > 0 {
                        // The gap before the line's first word.
                        let gap_start = paras[p][a - 1].1;
                        for v in &mut scale_at[gap_start..from] {
                            *v = s;
                        }
                        breaks.push(gap_start);
                    }
                }
            }
            let mut out: Vec<TextSpan> = Vec::new();
            for (k, &(c, i)) in chars.iter().enumerate() {
                let c = if breaks.binary_search(&k).is_ok() { '\n' } else { c };
                let s = scale_at[k];
                match out.last_mut() {
                    Some(last) if last_span_is(last, &req.spans[i], s) => last.text.push(c),
                    _ => {
                        let mut span = req.spans[i].clone();
                        span.size_pt *= s;
                        span.text = c.to_string();
                        out.push(span);
                    }
                }
            }
            out
        };
        // The first set whose block fits the frame, laid out for real (a
        // hair under the width, so rounding never wraps a line; forced
        // justification takes up the rest). None fits: the best set made
        // smaller as a whole until it does.
        let fits = |spans: &[TextSpan]| -> bool {
            let r = TextRequest {
                spans,
                frame: req.frame,
                align: TextAlign::ForceJustify,
                para: &block_para,
                on_path: None,
            };
            !self.layout_scaled(&r, 1.0, false, true).overflow
        };
        for (_, _, lines) in sets.iter().take(8) {
            let spans = build(lines, 0.99);
            if fits(&spans) {
                return Some((spans, block_para));
            }
        }
        let lines = &sets.first()?.2;
        let mut fill = 0.99;
        let mut spans = build(lines, fill);
        for _ in 0..12 {
            if fits(&spans) {
                break;
            }
            fill *= 0.92;
            spans = build(lines, fill);
        }
        Some((spans, block_para))
    }

    /// The key of a text's shaped glyphs: what [`FontSystem::cache_key`]
    /// holds but the frame, which only the line breaking uses, and the
    /// font scale of Fit Text to Frame.
    /// The "only laid out" mark of the spans is left out: a text drawn in
    /// parts, one per colour, shapes once for all its parts (#4953).
    fn shaping_key(&self, req: &TextRequest, size_scale: f64) -> TextKey {
        use std::fmt::Write as _;
        let all = Self::key_of(
            &TextRequest {
                spans: req.spans,
                frame: None,
                align: req.align,
                para: req.para,
                on_path: None,
            },
            false,
            tracedraw_core::default_tab_step().to_bits(),
        );
        let mut w = KeyWriter::new();
        let _ = write!(w, "{}|{}|{all:x}", self.generation(), size_scale.to_bits());
        w.finish()
    }

    /// The glyphs of a text in paragraphs, shaped, kept for the texts laid
    /// out last: a paragraph frame being resized asks for the same text in
    /// a new frame every frame of the drag, and shaping takes most of a
    /// layout (#1327).
    fn shaped<'s>(
        &self,
        req: &TextRequest,
        size_scale: f64,
        style_of: &dyn Fn(usize) -> &'s (TextAlign, ParagraphStyle),
    ) -> Arc<Shaped> {
        let key = self.shaping_key(req, size_scale);
        if let Ok(c) = self.shaped.lock() {
            if let Some(hit) = c.get(&key) {
                return hit.clone();
            }
        }
        let shaped = Arc::new(self.shape_paragraphs(req.spans, size_scale, style_of));
        // Kept by the bytes their glyphs take, the oldest let go first
        // (#4944: 64 texts at most were kept, so a page of many short
        // texts shaped them again on every pass).
        let bytes = shaped.bytes();
        if let Ok(mut c) = self.shaped.lock() {
            c.insert(key, shaped.clone(), bytes);
        }
        shaped
    }

    /// Shape `spans` into paragraphs of glyph runs, and the metrics of
    /// each span (see [`Shaped`]).
    fn shape_paragraphs<'s>(
        &self,
        spans: &[TextSpan],
        size_scale: f64,
        style_of: &dyn Fn(usize) -> &'s (TextAlign, ParagraphStyle),
    ) -> Shaped {
        let metrics: Vec<Metrics> = spans
            .iter()
            .map(|s| {
                let scaled = TextSpan {
                    size_pt: s.size_pt * size_scale,
                    ..s.clone()
                };
                self.metrics(&scaled)
            })
            .collect();
        // Split the spans into paragraphs of glyph runs. `char_idx`
        // counts characters of the concatenated span text, newlines and
        // tabs included, so lines can report where they start.
        let mut paragraphs: Vec<Vec<Glyph>> = vec![Vec::new()];
        let mut para_starts: Vec<usize> = vec![0];
        let mut para_spans: Vec<usize> = vec![0];
        let mut char_idx = 0usize;
        // A syllable a span boundary cuts (a vowel sign or the second half
        // of a conjunct in another colour) is shaped whole, in the style
        // of the span it starts in (#599): `taken[j]` bytes at the start
        // of span `j` went with the spans before it. Spans of plain ASCII
        // text take nothing.
        let mut taken: Vec<usize> = Vec::new();
        let levels = paragraph_levels(spans, &|i| style_of(i).1.direction.is_right_to_left());
        for (si, span) in spans.iter().enumerate() {
            let mut first = true;
            let skip = taken.get(si).copied().unwrap_or(0);
            let text = span.text.get(skip..).unwrap_or(&span.text);
            let mut pieces = text.split('\n').peekable();
            while let Some(piece) = pieces.next() {
                let last_piece = pieces.peek().is_none();
                if !first {
                    // The newline itself.
                    char_idx += 1;
                    if let Some(s) = para_spans.last_mut() {
                        *s = si;
                    }
                    paragraphs.push(Vec::new());
                    para_starts.push(char_idx);
                    para_spans.push(si);
                }
                first = false;
                // Tabs are kept as glyph-less markers so the line breaker can
                // expand them to the next tab stop, and so is a line break
                // inside the paragraph (Shift+Enter, U+2028), where the
                // breaker ends the line; shaped, it drew the font's empty
                // box (d#2238).
                let mut parts = split_markers(piece).into_iter().enumerate().peekable();
                while let Some((ti, (marker, part))) = parts.next() {
                    if ti > 0 {
                        if let Some(p) = paragraphs.last_mut() {
                            p.push(Glyph {
                                path: Arc::new(BezPath::new()),
                                advance: 0.0,
                                x_offset: 0.0,
                                y_offset: 0.0,
                                shift_x: 0.0,
                                ch: marker,
                                char_idx,
                                char_end: char_idx + 1,
                                rtl: false,
                                level: 0,
                                span: si,
                                joins: false,
                                hyphen_after: None,
                                src: None,
                                spacing: 0.0,
                                kashida: 0,
                                grow: 0.0,
                            })
                        }
                        char_idx += 1;
                    }
                    let mut shaped = std::borrow::Cow::Borrowed(part);
                    // The spans after this one that shape alike (the same
                    // font, size and character placement, another colour
                    // only) are shaped with it, so the font's kerning and
                    // contextual forms hold across the change of colour
                    // (#911): the characters each one gave, and where it
                    // starts.
                    let mut joined: Vec<(Range<usize>, usize)> = Vec::new();
                    let mut breaks: Vec<usize> = Vec::new();
                    if let (true, Some(mut prev)) = (
                        last_piece && parts.peek().is_none(),
                        part.chars().next_back(),
                    ) {
                        for (sj, next) in spans.iter().enumerate().skip(si + 1) {
                            let mut n = 0;
                            if shapes_alike(span, next) {
                                n = next
                                    .text
                                    .find(['\n', '\t', LINE_BREAK])
                                    .unwrap_or(next.text.len());
                                if let Some(c) =
                                    next.text.get(..n).and_then(|t| t.chars().next_back())
                                {
                                    let from = char_idx + shaped.chars().count();
                                    let count = next.text.get(..n).map_or(0, |t| t.chars().count());
                                    breaks.push(from);
                                    joined.push((from..from + count, sj));
                                    prev = c;
                                }
                            } else {
                                for c in next.text.chars() {
                                    if !continues_syllable(prev, c) {
                                        break;
                                    }
                                    prev = c;
                                    n += c.len_utf8();
                                }
                            }
                            if let Some(more) = next.text.get(..n).filter(|m| !m.is_empty()) {
                                shaped.to_mut().push_str(more);
                                if taken.len() <= sj {
                                    taken.resize(sj + 1, 0);
                                }
                                if let Some(t) = taken.get_mut(sj) {
                                    *t = n;
                                }
                            }
                            if n < next.text.len() {
                                break;
                            }
                        }
                    }
                    let pi = paragraphs.len().saturating_sub(1);
                    let mut run = self.shape_run(
                        span,
                        si,
                        &shaped,
                        size_scale,
                        char_idx,
                        &style_of(pi).1,
                        &breaks,
                        levels.as_deref(),
                    );
                    if !joined.is_empty() {
                        for g in &mut run {
                            if let Some((_, sj)) =
                                joined.iter().find(|(r, _)| r.contains(&g.char_idx))
                            {
                                g.span = *sj;
                                // The run was shaped with this span's
                                // tracking; the letter takes its own
                                // span's (#2171).
                                if let Some(own) = spans.get(*sj) {
                                    let d = own.tracking_pct - span.tracking_pct;
                                    if d != 0.0 {
                                        g.advance += d / 100.0 * span.size_pt * size_scale * PT_MM;
                                    }
                                }
                            }
                        }
                    }
                    char_idx += shaped.chars().count();
                    if let Some(p) = paragraphs.last_mut() {
                        p.extend(run);
                    }
                }
            }
        }
        // An empty last paragraph is sized by the (empty) span ending
        // the text, the size set for the line typed on.
        if paragraphs.last().is_some_and(Vec::is_empty) {
            if let Some(s) = para_spans.last_mut() {
                *s = (*s).max(spans.len().saturating_sub(1));
            }
        }
        let total_chars = char_idx;
        Shaped {
            paragraphs,
            para_starts,
            para_spans,
            total_chars,
            metrics,
        }
    }

    fn layout_scaled(
        &self,
        req: &TextRequest,
        size_scale: f64,
        collect: bool,
        fitted_only: bool,
    ) -> TextLayout {
        let spans = req.spans;
        // The default tab spacing (Options), read once for the layout.
        let tab_step = tracedraw_core::default_tab_step();
        if spans.is_empty() {
            return TextLayout {
                path: BezPath::new(),
                bounds: Rect::ZERO,
                glyphs: 0,
                overflow: false,
                fitted_chars: 0,
                baselines: Vec::new(),
                lines: Vec::new(),
                glyph_layout: GlyphLayout::default(),
                vertical: false,
                columns_left_to_right: false,
                on_path: None,
            };
        }
        let para = req.para;
        // Vertical text is laid out as written lines in a frame turned on
        // its side (the columns run down the frame's height), and turned
        // into columns as the glyphs are placed; see `orient` below.
        let vertical = para.vertical && req.on_path.is_none();
        // Columns going left to right: each line mirrored across its own
        // band (`mirrored_baseline`), as the glyphs are placed.
        let mirror = vertical && para.columns_left_to_right();
        let frame = req.frame.map(|f| {
            if vertical {
                Size::new(f.height, f.width)
            } else {
                f
            }
        });
        let turn = tracedraw_core::document::vertical_line_frame();
        // Each paragraph's alignment and style: its own, or the object's.
        let styles = tracedraw_core::paragraphs::paragraph_styles(spans, req.align, para);
        let fallback = (req.align, para.clone());
        let style_of =
            |pi: usize| -> &(TextAlign, ParagraphStyle) { styles.get(pi).unwrap_or(&fallback) };
        // 1. The glyphs, shaped once per text and kept: a frame being
        // resized only breaks them into lines anew (#1327).
        let shaped = self.shaped(req, size_scale, &style_of);
        let Shaped {
            paragraphs,
            para_starts,
            para_spans,
            total_chars,
            metrics,
        } = &*shaped;
        let total_chars = *total_chars;
        // Each paragraph's bullet number (#1443).
        let bullet_nums = tracedraw_core::bullet_numbers((0..paragraphs.len()).map(|pi| {
            let (_, ps) = style_of(pi);
            (ps.bullets, &ps.bullet)
        }));

        // 2. Flow the paragraphs into lines: break them to the room each
        // line has (the column, less indents, drop caps and the objects the
        // text wraps around) and give every line its place.
        let columns = para.columns.max(1) as usize;
        // Each column's left edge and width: equal ones, or widths of
        // their own, in the order the text flows (#2192).
        let col_boxes = frame.map(|f| para.column_boxes(f.width));
        let col_w = |col: usize| -> f64 {
            col_boxes
                .as_ref()
                .and_then(|b| b.get(col.min(columns - 1)))
                .map_or(1.0, |b| b.1)
        };
        let frame_h = frame.map(|f| f.height);
        let artistic = frame.is_none();
        // Vertical text does not wrap around objects.
        let wrap: &[WrapRegion] = if artistic || vertical {
            &[]
        } else {
            &para.flow.wrap
        };
        // Baseline grid: baselines snap to the grid line at or below their
        // natural position: the page's grid, or one measured from the frame
        // top (y is negative below the frame top).
        let grid = if !artistic && para.baseline_grid_mm > 1e-6 {
            Some(para.flow.grid.unwrap_or((0.0, para.baseline_grid_mm)))
        } else {
            None
        };
        let snap = |y: f64| -> f64 {
            match grid {
                Some((o, g)) if g > 1e-6 && g.is_finite() && o.is_finite() => {
                    o + ((y - o) / g + 1e-9).floor() * g
                }
                _ => y,
            }
        };
        // How far the first line of a column hangs from the frame top:
        // the line's ascent, or its Windows ascent for text read from
        // .cdr files (#5143).
        let win_hang = !artistic && !vertical && para.first_line_win_ascent;
        let hang = |m: &Metrics| -> f64 {
            if win_hang {
                m.win_ascent
            } else {
                m.ascent
            }
        };
        // The baseline after one at `y` in column `col` for a line with
        // metrics `m` that moves down by `advance`: (column, baseline). A
        // line that would leave the frame goes to the top of the next
        // column (except the frame's first line).
        let row_at = |y: f64, col: usize, advance: f64, m: &Metrics| -> (usize, f64) {
            let next = snap(y - advance);
            match frame_h {
                Some(h) if next - m.descent < -h - 1e-6 && (y != 0.0 || col > 0) => {
                    (col + 1, snap(-hang(m)))
                }
                _ => (col, next),
            }
        };
        let col_x_of = |col: usize| -> f64 {
            col_boxes
                .as_ref()
                .and_then(|b| b.get(col.min(columns - 1)))
                .map_or(0.0, |b| b.0)
        };
        let mut lines: Vec<Line> = Vec::new();
        let mut overflow = false;
        // The first line that does not fit the frame.
        let mut overflow_line: Option<usize> = None;
        let mut fitted_chars = total_chars;
        let mut col = 0usize;
        let mut y = 0.0f64; // top of the frame or baseline of artistic text
        let mut prev_para: Option<usize> = None;
        // A drop cap taller than its paragraph (#1995): the right edge of
        // its letter (from the column's left), the baseline of the last
        // line it spans and its column. The next paragraphs' lines beside
        // it are narrowed as its own are, and a paragraph with a drop cap
        // of its own starts below it, so the letters do not overlap. Then
        // how far its ink reaches below that baseline (a g, y or j hangs
        // over the next line, #2575).
        let mut cap_below: Option<(f64, f64, usize, f64)> = None;
        'paragraphs: for (pi, glyphs) in paragraphs.iter().enumerate() {
            let (p_align, ps) = style_of(pi);
            // Medium and High kashida lengthen every word of connected
            // letters before the lines are broken (#5210).
            let grown: Vec<Glyph>;
            let glyphs: &Vec<Glyph> = if ps.kashida.grow_em() > 0.0
                && !artistic
                && !vertical
                && req.on_path.is_none()
                && matches!(p_align, TextAlign::Justify | TextAlign::ForceJustify)
            {
                grown = self.grow_words(glyphs, spans, metrics, size_scale, ps);
                &grown
            } else {
                glyphs
            };
            // A paragraph running right to left (#2670): its indents
            // change sides, the first line's going to the right edge.
            let mirrored: ParagraphStyle;
            let (ps, first_right) = if ps.direction.is_right_to_left() && !vertical {
                let mut m = ps.clone();
                m.left_indent = ps.right_indent;
                m.right_indent = ps.left_indent;
                m.first_line_indent = 0.0;
                mirrored = m;
                (&mirrored, ps.first_line_indent)
            } else {
                (ps, 0.0)
            };
            let m_para = glyphs
                .first()
                .map(|g| metrics[g.span])
                .or_else(|| para_spans.get(pi).and_then(|&s| metrics.get(s)).copied())
                .unwrap_or_else(|| metrics[0]);
            // The text starts past the bullet's distance from the frame
            // and its indent; the lines after the first hang there too,
            // or go back under the bullet (#1443).
            // A bullet wider than its indent (a large one, or a number
            // of several digits) pushes the text on past it with a gap of
            // a quarter of its size; the indent alone let them overlap
            // (#4182).
            let bullet = if ps.bullets {
                // An empty paragraph measures its bullet in the first
                // span's style, as its line does: measured as nothing,
                // the caret stood over a bullet wider than its indent
                // (#4887).
                let fit = glyphs
                    .first()
                    .and_then(|g| spans.get(g.span))
                    .or_else(|| spans.first())
                    .map_or(0.0, |span| {
                        let bspan = bullet_span(span, ps);
                        let label = ps
                            .bullet
                            .label(&ps.bullet_char, bullet_nums.get(pi).copied().unwrap_or(1));
                        let w: f64 = self
                            .shape_run(&bspan, 0, &label, size_scale, 0, ps, &[], None)
                            .iter()
                            .map(|g| g.advance)
                            .sum();
                        w + 0.25 * bspan.size_pt * PT_MM * size_scale
                    });
                ps.bullet.lead() + ps.bullet_indent.max(fit)
            } else {
                0.0
            };
            let indent_first = ps.left_indent + ps.first_line_indent + bullet;
            // Without hanging, the lines after the first go back under the
            // bullet, set in by its list level (#3685).
            let under = if ps.bullets {
                ps.bullet.lead() - ps.bullet.offset.max(0.0)
            } else {
                0.0
            };
            let indent_rest = ps.left_indent + if ps.bullet.no_hanging { under } else { bullet };
            let para_start = para_starts.get(pi).copied().unwrap_or(0);
            if col_boxes.is_none() {
                // Artistic text: one line a paragraph, and one more for
                // each line break inside it (Shift+Enter).
                let pieces = split_at_line_breaks(glyphs);
                let count = pieces.len();
                // Where the next piece starts: after the line break that
                // ends the piece before it. The empty line a break at the
                // text's end leaves started at the paragraph's start, so
                // the caret on the line before it was drawn on it, and
                // clicks and arrows there went to the wrong place (#6969).
                let mut after = para_start;
                for (k, piece) in pieces.into_iter().enumerate() {
                    let m = line_metrics(&piece, metrics, m_para);
                    let advance = if pi == 0 && k == 0 {
                        0.0
                    } else {
                        ps.line_step(m.char_height_for(ps), m.size)
                    };
                    y -= advance;
                    let start_char = if k == 0 {
                        para_start
                    } else {
                        piece.first().map_or(after, |g| g.char_idx)
                    };
                    after = piece.last().map_or(after, |g| g.char_idx + 1);
                    lines.push(Line {
                        glyphs: piece,
                        hyphen: None,
                        metrics: m,
                        last_in_para: k + 1 == count,
                        para: pi,
                        start_char,
                        y,
                        x0: if k == 0 { indent_first } else { indent_rest },
                        avail: f64::INFINITY,
                        col_x: 0.0,
                        cap_x: None,
                        bullet_x: None,
                        trailing: Vec::new(),
                    });
                }
                prev_para = Some(pi);
                continue;
            };
            // A drop cap takes the first glyph out of the first line and
            // narrows the lines beside it.
            let cap = glyphs.first().filter(|_| ps.drop_cap_lines > 1).map(|_| {
                let step = ps.line_step(m_para.char_height_for(ps), m_para.size);
                let n = ps.drop_cap_lines as f64;
                let (outline, advance) = drop_cap_outline(glyphs);
                let below = drop_cap_room_below(step, m_para.ascent, m_para.descent);
                let (scale, base) =
                    drop_cap_placement(&outline, n, step, 0.0, m_para.ascent, below);
                // Below the last line's baseline.
                let last = -(n - 1.0) * step;
                DropCap {
                    width: drop_cap_extent(&outline, advance).1 * scale + 1.0,
                    depth: (drop_cap_depth(&outline) * scale - (base - last)).max(0.0),
                    lines: ps.drop_cap_lines as usize,
                    glyph_advance: advance,
                }
            });
            let mut br = Breaker::new(
                glyphs,
                ps.hyphenate,
                &ps.tabs,
                tab_step,
                metrics,
                pi,
                para_start,
            )
            .with_empty(m_para);
            if cap_below.is_some_and(|(_, _, c, _)| c != col) {
                cap_below = None;
            }
            if let (Some(_), Some((_, last, _, depth))) = (cap, cap_below) {
                // Its first line goes on the line after the cap above,
                // below the ink hanging from it.
                y = y.min(last - depth);
                cap_below = None;
            }
            let mut row = 0usize;
            // How far a line moves down from the one before it.
            let advance_of = |m: &Metrics, first: bool, prev: Option<usize>| -> f64 {
                let Some(pp) = prev else {
                    return hang(m);
                };
                let mut a = ps.line_step(m.char_height_for(ps), m.size);
                if first {
                    // In percent of the character height, the space
                    // follows the line's font (#2613).
                    a += ps.space_before_mm(m.char_height_for(ps));
                    if pp != pi {
                        a += style_of(pp).1.space_after_mm(m.char_height_for(&style_of(pp).1));
                    }
                }
                a
            };
            loop {
                let first = br.first;
                let indent = if first { indent_first } else { indent_rest };
                let right_indent = ps.right_indent + if first { first_right } else { 0.0 };
                // Whether the next line still stands beside the cap whose
                // last baseline is `last`: up to that line, and past it
                // while the line's letters would reach the ink hanging
                // below it.
                let beside = |last: f64, depth: f64| {
                    let m_est = br.peek().map(|g| metrics[g.span]).unwrap_or(m_para);
                    let next = y - advance_of(&m_est, first, prev_para);
                    next >= last - 1e-6 || (depth > 0.05 && next + m_est.ascent > last - depth)
                };
                let cap_w = match (cap, cap_below) {
                    (Some(c), _) if row < c.lines => c.width,
                    (Some(c), Some((_, last, _, depth))) if beside(last, depth) => c.width,
                    (None, Some((right, last, c, depth))) if c == col => {
                        if beside(last, depth) {
                            (right - indent).max(0.0)
                        } else {
                            cap_below = None;
                            0.0
                        }
                    }
                    _ => 0.0,
                };
                // The first line gives the letter it drops back.
                let back = match cap {
                    Some(c) if first => c.glyph_advance,
                    _ => 0.0,
                };
                // The width of the column the line goes in: the one it
                // is expected to land in, for columns of their own widths.
                let est_col = {
                    let m_est = br.peek().map(|g| metrics[g.span]).unwrap_or(m_para);
                    row_at(y, col, advance_of(&m_est, first, prev_para), &m_est).0
                };
                let w = col_w(est_col);
                let base = (w - indent - right_indent).max(1.0);
                let room = |seg: f64| (seg + back).max(1.0);
                let mut row_lines: Vec<Line> = Vec::new();
                let (row_col, row_y);
                let placed = !(wrap.is_empty() || overflow);
                if !placed {
                    let avail = if cap_w > 0.0 {
                        (base - cap_w + back).max(1.0)
                    } else {
                        base
                    };
                    let line = br.next(avail, indent + cap_w);
                    let m = line.metrics;
                    let (c, ny) = row_at(y, col, advance_of(&m, first, prev_para), &m);
                    row_col = c;
                    row_y = ny;
                    row_lines.push(Line {
                        avail: w - indent - right_indent - cap_w,
                        ..line
                    });
                } else {
                    // Find the first place down the frame with room beside
                    // the objects the text wraps around.
                    let m_est = br.peek().map(|g| metrics[g.span]).unwrap_or(m_para);
                    let advance = advance_of(&m_est, first, prev_para);
                    let (c0, y0) = row_at(y, col, advance, &m_est);
                    let (mut c, mut ty) = (c0, y0);
                    let shaped_inside = wrap.iter().any(|r| r.inside);
                    // Inside a shape the first line comes down only as far
                    // as the outline asks: a quarter line each step put it
                    // up to that much too low, and a balloon's last line
                    // fell out of it (discussion #5749).
                    let nudge = if shaped_inside {
                        0.25
                    } else {
                        (ps.line_step(m_est.char_height_for(ps), m_est.size) / 4.0).max(0.25)
                    };
                    let min_w = m_est.size.max(1.0);
                    let mut guard = 0usize;
                    // The parts of the line, the drop cap taken from the
                    // first one (the letter goes just before the text).
                    let segs = loop {
                        let col_x = col_x_of(c);
                        let lo = col_x + indent;
                        let hi = col_x + col_w(c) - right_indent;
                        if c >= columns || guard > 20_000 {
                            break vec![(lo + cap_w, hi.max(lo + cap_w + 1.0))];
                        }
                        // The first line's indent counts from where its
                        // first part starts, also beside an object that
                        // pushes it in (#1110); a hanging indent only
                        // reaches back at the column's edge.
                        let lo_rest = col_x + indent_rest;
                        let mut segs = free_segments(
                            lo_rest.min(lo),
                            hi,
                            ty - m_est.descent,
                            ty + m_est.ascent,
                            wrap,
                            min_w,
                        );
                        if first {
                            let fli = indent - indent_rest;
                            if let Some(s0) = segs.first_mut() {
                                if fli > 0.0 {
                                    s0.0 += fli;
                                } else if s0.0 > lo + 1e-9 {
                                    s0.0 = s0.0.max(lo_rest);
                                }
                            }
                            segs.retain(|(s, e)| e - s >= min_w);
                        }
                        if cap_w > 0.0 {
                            segs.retain(|(s, e)| e - s >= cap_w + min_w);
                            if let Some(first) = segs.first_mut() {
                                first.0 += cap_w;
                            }
                        }
                        // Inside a shape, a part of a line too short for
                        // the next word is passed over, not filled with
                        // the word cut letter by letter (the tail of a
                        // speech balloon, discussion #5749), unless the
                        // word is wider than the column itself.
                        if shaped_inside {
                            let need = br.next_piece_width();
                            if need <= hi - lo {
                                segs.retain(|(s, e)| e - s >= need - 1e-9);
                            }
                        }
                        if !segs.is_empty() {
                            break segs;
                        }
                        guard += 1;
                        let next = snap(ty - nudge);
                        ty = if next < ty - 1e-9 { next } else { ty - nudge };
                        if let Some(h) = frame_h {
                            if ty - m_est.descent < -h - 1e-6 {
                                c += 1;
                                ty = snap(-hang(&m_est));
                            }
                        }
                    };
                    for (k, (s, e)) in segs.iter().enumerate() {
                        if k > 0 && br.done() {
                            break;
                        }
                        let avail = if k == 0 {
                            room(e - s)
                        } else {
                            (e - s).max(1.0)
                        };
                        let line = br.next(avail, *s - col_x_of(c));
                        row_lines.push(Line {
                            x0: *s,
                            avail: e - s,
                            ..line
                        });
                        if br.done() {
                            break;
                        }
                    }
                    // The baseline from the line's own metrics where it
                    // stayed in place; moved down by a taller line where it
                    // had to find room.
                    let m = row_lines.first().map_or(m_est, |l| l.metrics);
                    let (c1, y1) = row_at(y, col, advance_of(&m, first, prev_para), &m);
                    if (c, ty) == (c0, y0) && c1 == c {
                        row_y = y1;
                    } else {
                        row_y = snap(ty - (m.ascent - m_est.ascent).max(0.0));
                    }
                    row_col = c;
                }
                if row_col >= columns && !overflow {
                    overflow = true;
                    overflow_line = Some(lines.len());
                    fitted_chars = row_lines
                        .first()
                        .map_or(total_chars, |l| l.start_char.min(total_chars));
                }
                col = row_col;
                y = row_y;
                prev_para = Some(pi);
                let col_x = col_x_of(col);
                for (k, mut line) in row_lines.into_iter().enumerate() {
                    line.y = y;
                    line.col_x = col_x;
                    if !placed {
                        line.x0 = col_x + indent + cap_w;
                    }
                    if k == 0 && first {
                        if cap.is_some() && !line.glyphs.is_empty() {
                            line.cap_x = Some(line.x0 - cap_w);
                        }
                        if ps.bullets {
                            line.bullet_x =
                                Some(line.x0 - cap_w - indent + ps.left_indent + ps.bullet.lead());
                        }
                    }
                    lines.push(line);
                }
                if let (Some(c), 0, Some(l)) = (cap, row, lines.last()) {
                    // The baseline of the cap's last line, in case the
                    // paragraph ends before it.
                    let step = ps.line_step(m_para.char_height_for(ps), m_para.size);
                    let last = l.y - (c.lines as f64 - 1.0) * step;
                    cap_below = Some((indent + c.width, last, col, c.depth));
                }
                row += 1;
                // The rest does not show: no need to break it into lines.
                if fitted_only && overflow {
                    break 'paragraphs;
                }
                if br.done() {
                    break;
                }
            }
        }

        // 3. Draw the lines: drop caps, bullets, alignment, glyphs,
        // underlines. Characters of a span that is only laid out take their
        // room but are not drawn (a text drawn in parts, one per character
        // colour).
        let span_drawn = |span: usize| spans.get(span).is_none_or(|s| !s.layout_only);
        let mut path = BezPath::new();
        let mut glyphs_out = GlyphLayout::default();
        let mut glyph_count = 0usize;
        let mut min_y = 0.0f64;
        // The far side of the lines placed mirrored (`mirror`).
        let mut max_y = 0.0f64;
        let mut max_x = 0.0f64;
        let mut line_baselines: Vec<(f64, f64)> = Vec::new();
        let mut line_boxes: Vec<LineBox> = Vec::new();
        // Where each line's characters end: the next line's start, or the
        // paragraph end (before its newline) for the last line of one.
        let line_ends: Vec<usize> = lines
            .iter()
            .enumerate()
            .map(|(li, line)| {
                if line.last_in_para {
                    para_starts
                        .get(line.para + 1)
                        .map(|s| s.saturating_sub(1))
                        .unwrap_or(total_chars)
                } else {
                    lines
                        .get(li + 1)
                        .map(|n| n.start_char)
                        .unwrap_or(total_chars)
                }
            })
            .collect();

        // Vertical text: a glyph's placing affine turned into the column.
        // Letters that lie on their side take the quarter turn whole; an
        // upright one (ideographs, kana, hangul) keeps its orientation,
        // centred on the column, the top of its em box at the pen (the
        // letter's ascent above its baseline), as the column advances
        // by the written advance.
        let orient = |a: Affine, g: &Glyph, ascent: f64| -> Affine {
            if !vertical {
                return a;
            }
            if upright(g.ch) {
                let c = a.as_coeffs();
                let pen = turn * Point::new(c[4], c[5]);
                let linear = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]);
                Affine::translate((pen.x - g.advance / 2.0, pen.y - ascent)) * linear
            } else {
                turn * a
            }
        };
        let orient_rest = |p: BezPath| -> BezPath {
            if vertical {
                turn * p
            } else {
                p
            }
        };
        // The kashida of each span's face (#3827), shaped when a line
        // first stretches a join in it; `None` when the face has none.
        let mut tatweels: HashMap<usize, Option<Glyph>> = HashMap::new();
        // Artistic text has no frame: justified lines spread to its widest
        // line, every line but the last of the text (all with forced
        // justification). They were set flush left, as if not justified
        // (#5062).
        let artistic_width = if artistic {
            lines
                .iter()
                .map(|l| {
                    let (_, ps) = style_of(l.para);
                    let kept = l
                        .glyphs
                        .iter()
                        .rposition(|g| !matches!(g.ch, ' ' | '\t' | '\u{3000}' | '\n' | '\r' | LINE_BREAK))
                        .map_or(0, |i| i + 1);
                    let trimmed = &l.glyphs[..kept];
                    l.x0 + line_width(trimmed, ps, l.x0, tab_step) - trimmed.last().map_or(0.0, |g| g.spacing)
                })
                .fold(0.0, f64::max)
        } else {
            0.0
        };
        for (li, line) in lines.iter().enumerate() {
            let m = line.metrics;
            let (align, ps) = style_of(line.para);
            let align = *align;
            let y = if mirror {
                mirrored_baseline(line.y, m.ascent, m.descent)
            } else {
                line.y
            };
            // Drawn only while the text fits the frame: the rest overflows.
            let line_drawn = overflow_line.is_none_or(|o| li < o);

            // The line's outlines; lines past the frame (overflow) are not
            // drawn.
            let mut line_path = BezPath::new();
            let mut line_glyphs = GlyphLayout::default();
            // Drop cap: the first glyph of a paragraph, scaled so its top
            // meets the top of the first line's letters and it sits on the
            // baseline of the Nth line.
            let mut glyphs: &[Glyph] = &line.glyphs;
            let x0 = line.x0;
            // The drop cap's character and where its letter stands: from,
            // to, left and right x and its baseline.
            let mut cap_box: Option<(usize, usize, f64, f64, f64)> = None;
            if let (Some(cap_x), Some(g), false) = (line.cap_x, glyphs.first(), artistic) {
                let n = ps.drop_cap_lines as f64;
                // The letter and the marks of its cluster (an accent, the
                // vowel sign of a syllable) drop together: a mark left in
                // the line stood over the text beside the letter (#2575).
                let count = drop_cap_glyphs(glyphs);
                let (outline, advance) = drop_cap_outline(glyphs);
                // Sized by its own paragraph's first letter, as the room
                // beside it was: a larger word on the first line made the
                // letter wider than its room (#2575).
                let mp = metrics.get(g.span).copied().unwrap_or(m);
                let cap_step = ps.line_step(mp.char_height_for(ps), mp.size);
                let below = drop_cap_room_below(cap_step, mp.ascent, mp.descent);
                let (scale, baseline) =
                    drop_cap_placement(&outline, n, cap_step, line.y, mp.ascent, below);
                let (lead, extent) = drop_cap_extent(&outline, advance);
                // Mirrored: the cap's band runs from the first line's top
                // to its own descent, its baseline on the band's left.
                let baseline = if mirror {
                    -(line.y + m.ascent) + m.descent * scale
                } else {
                    baseline
                };
                let to = glyphs
                    .get(count)
                    .filter(|n| n.char_idx > g.char_idx)
                    .map_or_else(
                        || {
                            glyphs[..count]
                                .iter()
                                .map(|c| c.char_end)
                                .max()
                                .unwrap_or(g.char_end)
                        },
                        |n| n.char_idx,
                    )
                    .max(g.char_idx + 1);
                cap_box = Some((g.char_idx, to, cap_x, cap_x + extent * scale, baseline));
                let mut pen_x = 0.0;
                for c in &glyphs[..count] {
                    let a = Affine::translate((cap_x + lead * scale, baseline))
                        * Affine::scale(scale)
                        * Affine::translate((pen_x + c.x_offset, c.y_offset));
                    let a = orient(a, c, m.ascent * scale);
                    if span_drawn(c.span) {
                        place_glyph(collect, a, c, &mut line_glyphs);
                        extend_moved(&mut line_path, a, &c.path);
                    }
                    pen_x += c.advance;
                }
                glyphs = &glyphs[count..];
                glyph_count += count;
            }
            // Bullet.
            if let (Some(bx), false) = (line.bullet_x, artistic) {
                let first_span = glyphs.first().map(|g| g.span).unwrap_or(0);
                // In a text drawn in parts, a bullet of its own colour is
                // drawn in that colour's part (#3682).
                let drawn = tracedraw_core::BulletPart::draws(
                    ps.bullet_part,
                    ps.bullet.color,
                    span_drawn(first_span),
                );
                if let Some(span) = spans.get(first_span).filter(|_| drawn) {
                    // The symbol or the paragraph's number, in the
                    // bullet's own font, size and shift (#1443).
                    let label = ps.bullet.label(
                        &ps.bullet_char,
                        bullet_nums.get(line.para).copied().unwrap_or(1),
                    );
                    let bspan = bullet_span(span, ps);
                    let b = self.shape_run(&bspan, 0, &label, size_scale, 0, ps, &[], None);
                    let mut bpen = bx;
                    for g in &b {
                        let a = orient(
                            Affine::translate((bpen + g.x_offset, y + g.y_offset)),
                            g,
                            m.ascent,
                        );
                        place_glyph(collect, a, g, &mut line_glyphs);
                        extend_moved(&mut line_path, a, &g.path);
                        bpen += g.advance;
                    }
                }
            }

            let avail = line.avail;
            let col_start = line.col_x;
            let content_w = line_width(glyphs, ps, x0 - col_start, tab_step);
            let hyphen_w = line.hyphen.as_ref().map(|h| h.advance).unwrap_or(0.0);
            let total_w = content_w + hyphen_w;
            // A centred or right-set line is placed by its letters: the
            // spaces and tabs it ends with and the character spacing after
            // its last letter take no room (#2586; a version 27 menu's
            // centred titles "DE POLLO" and "CAMARONES" end with a tab to a
            // stop 66 mm on, and stayed centred in the program that wrote
            // them, #6663).
            // So is a justified line a line break (Shift+Enter) ends: it
            // is spread up to its last letter (#6904).
            let broken = matches!(align, TextAlign::Justify | TextAlign::ForceJustify)
                && glyphs.last().is_some_and(|g| g.ch == LINE_BREAK);
            let total_w = match align {
                _ if broken => {
                    let kept = glyphs
                        .iter()
                        .rposition(|g| !matches!(g.ch, ' ' | '\t' | '\u{3000}' | LINE_BREAK))
                        .map_or(0, |i| i + 1);
                    let trimmed = &glyphs[..kept];
                    let w = line_width(trimmed, ps, x0 - col_start, tab_step);
                    w - trimmed.last().map_or(0.0, |g| g.spacing)
                }
                TextAlign::Center | TextAlign::Right if line.hyphen.is_none() => {
                    let kept = glyphs
                        .iter()
                        .rposition(|g| !matches!(g.ch, ' ' | '\t' | '\u{3000}' | '\n' | '\r' | LINE_BREAK))
                        .map_or(0, |i| i + 1);
                    let trimmed = &glyphs[..kept];
                    let w = line_width(trimmed, ps, x0 - col_start, tab_step);
                    w - trimmed.last().map_or(0.0, |g| g.spacing)
                }
                _ => total_w,
            };
            // The joins stretched on this line: (the character of the
            // cluster before the join, width), see [`kashida_widths`].
            let mut kash: Vec<(usize, f64)> = Vec::new();
            let (dx, extras) = match align {
                TextAlign::Left | TextAlign::None => (0.0, Vec::new()),
                TextAlign::Center => (((avail.min(1e9)) - total_w).max(0.0) / 2.0, Vec::new()),
                TextAlign::Right => ((avail.min(1e9) - total_w).max(0.0), Vec::new()),
                TextAlign::Justify | TextAlign::ForceJustify => {
                    // Forced justification spreads the last line too.
                    // A line ended by a line break (Shift+Enter) is not
                    // the paragraph's last and is spread like the others
                    // (#6904: it was left as set, like a paragraph's end).
                    // Artistic text: its lines are each a paragraph, and
                    // only the text's last line is left as it is.
                    let ends = if artistic {
                        li + 1 == lines.len()
                    } else {
                        line.last_in_para
                    };
                    let last = ends && align == TextAlign::Justify;
                    let avail = if artistic { artistic_width - x0 } else { avail };
                    // A paragraph running right to left (set so, or by
                    // its first strong letter) ends at the right: its
                    // last line is set from the right edge (#3216).
                    let rtl = ps.direction.is_right_to_left()
                        || glyphs
                            .iter()
                            .filter(|g| !g.ch.is_whitespace())
                            .map(|g| g.level)
                            .min()
                            .is_some_and(|l| l % 2 == 1);
                    if last && rtl && avail.is_finite() {
                        ((avail - total_w).max(0.0), Vec::new())
                    } else if last || !avail.is_finite() {
                        (0.0, Vec::new())
                    } else if ps.kashida.is_off() {
                        (0.0, justify_extras(glyphs, avail - total_w))
                    } else {
                        // Arabic-script words take their share by
                        // stretching a join; the spaces take the rest.
                        for g in glyphs.iter().filter(|g| g.kashida > 0) {
                            tatweels
                                .entry(g.span)
                                .or_insert_with(|| self.tatweel(spans, g.span, size_scale, ps));
                        }
                        kash = kashida_widths(
                            glyphs,
                            avail - total_w,
                            ps.kashida,
                            |si| metrics.get(si).map_or(0.0, |m| m.size),
                            |si| tatweels.get(&si).is_some_and(Option::is_some),
                        );
                        let used: f64 = kash.iter().map(|k| k.1).sum();
                        let rest = avail - total_w - used;
                        // A lone word whose joins took their most is not
                        // spread between its letters: it stays at the
                        // edge its paragraph starts from (#5212).
                        let spaced = glyphs
                            .iter()
                            .rev()
                            .skip_while(|g| g.ch.is_whitespace())
                            .any(|g| g.ch == ' ' || g.ch == '\u{3000}');
                        if !kash.is_empty() && !spaced {
                            (if rtl { rest.max(0.0) } else { 0.0 }, Vec::new())
                        } else {
                            (0.0, justify_extras(glyphs, rest))
                        }
                    }
                }
            };
            let dx = if artistic {
                match align {
                    TextAlign::Center => -total_w / 2.0,
                    TextAlign::Right => -total_w,
                    _ => 0.0,
                }
            } else {
                dx
            };

            // Emit glyphs.
            let mut pen = x0 + dx;
            let line_start = pen;
            // The stretches of underline and of strike line on this line:
            // (span, from x, to x).
            let mut underline_runs: Vec<(usize, f64, f64)> = Vec::new();
            let mut strike_runs: Vec<(usize, f64, f64)> = Vec::new();
            let end_char = line_ends.get(li).copied().unwrap_or(total_chars);
            let n_chars = end_char.saturating_sub(line.start_char);
            // Pen x before each character; clusters of several characters
            // share their glyph's advance evenly.
            let mut edges: Vec<f64> = vec![line_start; n_chars + 1];
            let mut starts: Vec<Option<f64>> = vec![None; n_chars];
            let mut ends: Vec<Option<f64>> = vec![None; n_chars];
            // Right-to-left characters run from x1 to x0: the pen before
            // one is at its right end (#629).
            let mut record = |from: usize, to: usize, x0: f64, x1: f64, rtl: bool| {
                let from = from.max(line.start_char);
                let to = to.min(end_char);
                if to <= from {
                    return;
                }
                let n = (to - from) as f64;
                let (a, b) = if rtl { (x1, x0) } else { (x0, x1) };
                for (k, c) in (from..to).enumerate() {
                    let x = a + (b - a) * k as f64 / n;
                    let next = a + (b - a) * (k + 1) as f64 / n;
                    let i = c - line.start_char;
                    if let Some(e) = edges.get_mut(i) {
                        *e = x;
                    }
                    if let Some(s) = starts.get_mut(i) {
                        if rtl {
                            *s = Some(next);
                        } else {
                            s.get_or_insert(x);
                        }
                    }
                    if let Some(e) = ends.get_mut(i) {
                        *e = Some(x.max(next));
                    }
                }
                // After the last character, unless the next one has a
                // glyph of its own placed elsewhere (where the direction
                // changes).
                let after = to - line.start_char;
                if !starts.get(after).is_some_and(|s| s.is_some()) {
                    if let Some(e) = edges.get_mut(after) {
                        *e = b;
                    }
                }
            };
            // The drop cap's character covers its letter, so a click or a
            // drag selects it for its colour or font (#2576); the caret
            // after it stands where the line's text starts.
            if let Some((from, to, a, b, _)) = cap_box {
                record(from, to, a, b, false);
            }
            // The first pen x of the right-to-left cluster being placed,
            // so the glyphs of one cluster (a letter and its marks) count
            // as one.
            let mut rtl_cluster: Option<(usize, f64)> = None;
            // The line's glyphs are in text order; they are placed in the
            // order they are seen (#628).
            let order = display_order(glyphs);
            for k in 0..glyphs.len() {
                let gi = order.as_ref().map_or(k, |o| o[k]);
                let Some(g) = glyphs.get(gi) else {
                    continue;
                };
                // Up to the next glyph's character in text order, or this
                // cluster's end.
                let next_idx = match glyphs.get(gi + 1) {
                    Some(n) if n.char_idx > g.char_idx => n.char_idx,
                    Some(_) => g.char_end,
                    // The spaces ending the line follow it (#4014).
                    None => match line.trailing.first() {
                        Some(t) if t.char_idx > g.char_idx => t.char_idx,
                        _ => end_char,
                    },
                }
                .max(g.char_idx + 1);
                if g.ch == '\t' {
                    let rel = pen - col_start;
                    let (next, stop) =
                        tab_to(rel, &ps.tabs, tab_step, glyphs.get(gi + 1..).unwrap_or(&[]));
                    let before = pen;
                    pen = col_start + next;
                    // A leader: copies of its character over the gap, on
                    // a grid from the column's edge so the leaders of
                    // neighbouring lines line up.
                    if let (Some(leader), Some(span)) = (
                        stop.leader.filter(|c| !c.is_whitespace()),
                        spans.get(g.span).filter(|_| span_drawn(g.span)),
                    ) {
                        let mark = self.shape_run(
                            span,
                            g.span,
                            &leader.to_string(),
                            size_scale,
                            0,
                            ps,
                            &[],
                            None,
                        );
                        let w: f64 = mark.iter().map(|d| d.advance).sum();
                        if w > 1e-3 {
                            let mut lx = col_start + ((before - col_start) / w).ceil() * w;
                            let mut guard = 0;
                            while lx + w <= pen - w * 0.25 + 1e-9 && guard < 10_000 {
                                let mut mx = lx;
                                for d in &mark {
                                    let a = Affine::translate((mx + d.x_offset, y + d.y_offset));
                                    let a = orient(a, d, metrics[g.span].ascent);
                                    place_glyph(collect, a, d, &mut line_glyphs);
                                    extend_moved(&mut line_path, a, &d.path);
                                    mx += d.advance;
                                }
                                lx += w;
                                guard += 1;
                            }
                        }
                    }
                    record(g.char_idx, next_idx, before, pen, false);
                    continue;
                }
                // A stretched join: the kashida drawn, widened, on the
                // left of the cluster before it (that cluster's first
                // glyph seen), where its next letter ends (#3827).
                // A word lengthened before the lines were broken (#5210)
                // draws its kashida there too, the line's stretch added.
                let stretch = match kash.iter().position(|(c, _)| *c == g.char_idx) {
                    Some(p) => kash.swap_remove(p).1,
                    None => 0.0,
                };
                if g.grow > 0.0 {
                    tatweels
                        .entry(g.span)
                        .or_insert_with(|| self.tatweel(spans, g.span, size_scale, ps));
                }
                let lead = match Some(stretch + g.grow).filter(|w| *w > 1e-9) {
                    Some(w) => {
                        if let Some(Some(t)) = tatweels.get(&g.span).filter(|_| span_drawn(g.span))
                        {
                            let stretched = Glyph {
                                char_idx: g.char_idx,
                                char_end: g.char_idx,
                                span: g.span,
                                src: t.src.as_ref().map(|s| {
                                    Arc::new(GlyphSource {
                                        font: s.font.clone(),
                                        gid: s.gid,
                                        local: s.local,
                                        text: String::new(),
                                        exact: s.exact,
                                    })
                                }),
                                ..t.clone()
                            };
                            let a = orient(
                                Affine::translate((pen, y + t.y_offset)),
                                &stretched,
                                metrics[g.span].ascent,
                            ) * Affine::scale_non_uniform(w / t.advance, 1.0);
                            place_glyph(collect, a, &stretched, &mut line_glyphs);
                            extend_moved(&mut line_path, a, &t.path);
                        }
                        pen += w;
                        w
                    }
                    None => 0.0,
                };
                if span_drawn(g.span) {
                    let a = Affine::translate((pen + g.x_offset, y + g.y_offset));
                    let a = orient(a, g, metrics[g.span].ascent);
                    place_glyph(collect, a, g, &mut line_glyphs);
                    extend_moved(&mut line_path, a, &g.path);
                }
                let adv = g.advance - g.grow + extras.get(gi).copied().unwrap_or(0.0);
                let span = &spans[g.span];
                if !span.layout_only {
                    // A word-only line skips the spaces (#1209).
                    let space = g.ch.is_whitespace();
                    let extend = |runs: &mut Vec<(usize, f64, f64)>, style: LineStyle| {
                        if !style.is_on() || (space && style.word_only()) {
                            return;
                        }
                        // From before the kashida, which the line runs under too.
                        let from = pen - lead;
                        match runs.last_mut() {
                            Some((s, _, end)) if *s == g.span && (*end - from).abs() < 1e-6 => {
                                *end = pen + adv
                            }
                            _ => runs.push((g.span, from, pen + adv)),
                        }
                    };
                    extend(&mut underline_runs, span.underline);
                    extend(&mut strike_runs, span.strikethrough);
                }
                if g.rtl {
                    let x0 = match rtl_cluster {
                        Some((c, x0)) if c == g.char_idx => x0,
                        _ => pen,
                    };
                    rtl_cluster = Some((g.char_idx, x0));
                    record(g.char_idx, next_idx, x0, pen + adv, true);
                } else {
                    rtl_cluster = None;
                    record(g.char_idx, next_idx, pen, pen + adv, false);
                }
                pen += adv;
                glyph_count += 1;
            }
            // The spaces that ended the line: no room in it. At the end
            // of a paragraph, where the text is being typed, the caret
            // after each stands a space further on, so a space typed
            // there moves the caret at once; it stayed put until the next
            // letter came (#4014). Where a line wraps, they stay at its
            // end, the line's width as before.
            // In a right-to-left paragraph they go on to the left of the
            // line, where its next word will come (#6930): the last letter
            // took them in, and the caret stayed by it.
            let rtl_line = glyphs
                .iter()
                .map(|g| g.level)
                .min()
                .is_some_and(|l| l % 2 == 1);
            let mut x = if rtl_line { line_start } else { pen };
            for (k, t) in line.trailing.iter().enumerate() {
                let next = line
                    .trailing
                    .get(k + 1)
                    .map_or(end_char, |n| n.char_idx)
                    .max(t.char_idx + 1);
                let adv = if line.last_in_para { t.advance } else { 0.0 };
                if rtl_line {
                    record(t.char_idx, next, x - adv, x, true);
                    x -= adv;
                } else {
                    record(t.char_idx, next, x, x + adv, false);
                    x += adv;
                }
            }
            let starts: Vec<f64> = starts
                .iter()
                .zip(&edges)
                .map(|(s, e)| s.unwrap_or(*e))
                .collect();
            let ends: Vec<f64> = ends
                .iter()
                .zip(&starts)
                .map(|(e, s)| e.unwrap_or(*s))
                .collect();
            line_boxes.push(LineBox {
                start_char: line.start_char,
                end_char,
                baseline: y,
                ascent: m.ascent,
                descent: m.descent,
                edges,
                starts,
                ends,
                cap: cap_box.map(|(from, to, _, right, base)| (right, base, to - from)),
                col_x: col_start,
            });
            if let Some(h) = &line.hyphen {
                if line.glyphs.last().is_none_or(|g| span_drawn(g.span)) {
                    let gp = orient_rest(Affine::translate((pen, y)) * h.path.clone());
                    line_path.extend(gp.elements().iter().copied());
                    if collect {
                        line_glyphs.rest.extend(gp.elements().iter().copied());
                    }
                }
                pen += h.advance;
            }
            // The letters' winding, so the lines below go round the same way.
            let glyph_area = if underline_runs.is_empty() && strike_runs.is_empty() {
                0.0
            } else {
                line_path.area()
            };
            // Underlines hang from the face's underline position, strike
            // lines are centred on its strikeout position (#1209).
            let lines = underline_runs
                .into_iter()
                .map(|(si, a, b)| (si, a, b, true))
                .chain(strike_runs.into_iter().map(|(si, a, b)| (si, a, b, false)));
            for (si, a, b, under) in lines {
                let sm = metrics[si];
                // An underline moved and resized by hand (#4674).
                let adjust = spans[si].underline_adjust.filter(|_| under).unwrap_or_default();
                let (style, anchor) = if under {
                    (
                        spans[si].underline,
                        y + sm.underline_pos - adjust.offset_share() * sm.size,
                    )
                } else {
                    (spans[si].strikethrough, y + sm.strike_pos)
                };
                for r in decoration_rects(style, a, b, anchor, sm.size, under, adjust.thickness_scale()) {
                    let rp = wound_like(orient_rest(r.to_path(0.01)), glyph_area);
                    line_path.extend(rp.elements().iter().copied());
                    if collect {
                        line_glyphs.rest.extend(rp.elements().iter().copied());
                    }
                }
            }
            if line_drawn {
                path.extend(line_path.elements().iter().copied());
                glyphs_out.glyphs.append(&mut line_glyphs.glyphs);
                glyphs_out
                    .rest
                    .extend(line_glyphs.rest.elements().iter().copied());
            }
            line_baselines.push((line_start, y));
            max_x = max_x.max(pen);
            min_y = min_y.min(y - m.descent);
            max_y = max_y.max(y + m.ascent);
        }

        // Vertical alignment in the frame: the lines move down together
        // by the room left under them (half of it for the middle). Text
        // that overflows stays at the top.
        if let (Some(h), false) = (frame_h, overflow) {
            let share = match para.vertical_align {
                VerticalAlign::Top => 0.0,
                VerticalAlign::Center => 0.5,
                VerticalAlign::Bottom => 1.0,
            };
            // Mirrored lines leave their room on the far side of the
            // frame (`max_y` from its edge) and move towards it.
            let dy = if mirror {
                (h - max_y).max(0.0) * share
            } else {
                -(h + min_y).max(0.0) * share
            };
            if dy.abs() > 1e-9 {
                // In the columns of vertical text the move is sideways.
                let shift = if vertical {
                    Affine::translate((dy, 0.0))
                } else {
                    Affine::translate((0.0, dy))
                };
                path.apply_affine(shift);
                for g in &mut glyphs_out.glyphs {
                    g.transform = shift * g.transform;
                    g.path.apply_affine(shift);
                }
                glyphs_out.rest.apply_affine(shift);
                for b in &mut line_baselines {
                    b.1 += dy;
                }
                for lb in &mut line_boxes {
                    lb.baseline += dy;
                }
                min_y += dy;
                max_y += dy;
            }
        }

        let top = if artistic {
            lines.first().map(|l| l.metrics.ascent).unwrap_or(0.0)
        } else {
            0.0
        };
        let (low, high) = if mirror { (-top, max_y) } else { (min_y, top) };
        let bounds = Rect::new(
            0.0,
            low,
            max_x.max(frame.map(|f| f.width).unwrap_or(0.0)),
            high,
        );
        let bounds = if vertical {
            (turn * bounds.to_path(0.01)).bounding_box()
        } else {
            bounds
        };

        // 4. Text on a path: re-place the glyphs of artistic text along the curve.
        if let (Some(tp), true) = (req.on_path, artistic) {
            let mut on_path = GlyphLayout::default();
            let (placed, placement) =
                place_on_path(&lines, tp, style_of(0).0, spans, collect, &mut on_path);
            let placement = placement.map(|mut pp| {
                if let Some(l) = line_boxes.first() {
                    pp.line_x0 = l.x_range().0;
                    pp.line_y = l.baseline;
                }
                pp
            });
            return TextLayout {
                path: placed,
                bounds,
                glyphs: glyph_count,
                overflow: false,
                fitted_chars: total_chars,
                baselines: line_baselines,
                lines: line_boxes,
                glyph_layout: on_path,
                vertical: false,
                columns_left_to_right: false,
                on_path: placement,
            };
        }

        TextLayout {
            path,
            bounds,
            glyphs: glyph_count,
            overflow,
            fitted_chars,
            baselines: line_baselines,
            lines: line_boxes,
            glyph_layout: glyphs_out,
            vertical,
            columns_left_to_right: mirror,
            on_path: None,
        }
    }
}

/// The baseline of a written line of vertical text whose columns go left
/// to right: the line at `y` (its band from `y - descent` to `y + ascent`)
/// mirrored across the frame's edge, `y = 0`, its band keeping its
/// orientation. The first line of a frame (at `-ascent`) lands at
/// `descent`, its band starting at the edge; the lines after it go up,
/// which the quarter turn of the columns makes rightwards.
pub fn mirrored_baseline(y: f64, ascent: f64, descent: f64) -> f64 {
    -y - ascent + descent
}

/// Whether a character stands upright in vertical text (ideographs,
/// kana, hangul, their punctuation and full-width forms, enclosed and
/// pictorial symbols) rather than lying on its side like Latin letters
/// and digits: the Unicode vertical orientation (UAX #50), by its main
/// ranges.
pub fn upright(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF       // Hangul Jamo
            | 0x2460..=0x24FF // enclosed alphanumerics
            | 0x25A0..=0x27BF // geometric shapes, miscellaneous symbols, dingbats
            | 0x2E80..=0x2FDF // CJK radicals, Kangxi radicals
            | 0x2FF0..=0x303F // ideographic description, CJK symbols and punctuation
            | 0x3040..=0x30FF // hiragana, katakana
            | 0x3100..=0x31FF // bopomofo, hangul compatibility jamo, kanbun, small kana
            | 0x3200..=0x4DBF // enclosed CJK, CJK compatibility, extension A
            | 0x4E00..=0x9FFF // CJK unified ideographs
            | 0xA000..=0xA4CF // Yi
            | 0xA960..=0xA97F // Hangul Jamo extended A
            | 0xAC00..=0xD7FF // Hangul syllables, Jamo extended B
            | 0xF900..=0xFAFF // CJK compatibility ideographs
            | 0xFE10..=0xFE1F // vertical forms
            | 0xFE30..=0xFE4F // CJK compatibility forms
            | 0xFF01..=0xFF60 // full-width forms
            | 0xFFE0..=0xFFE6 // full-width signs
            | 0x1F000..=0x1FAFF // mahjong, domino, playing cards, emoji, symbols
            | 0x20000..=0x3FFFF // CJK extensions B and on
    )
}

/// Whether a character missing from its own face is looked for in every
/// font of the system. Not a private-use character (U+E000 to U+F8FF and
/// the two supplementary private planes): each font puts its own pictures
/// there, so another font's glyph is never the one meant, and the search
/// read every font once per such character. A drawing in an old symbol
/// font that is not installed, whose letters sit in that range, took
/// minutes to open on a system with thousands of fonts (#3371).
fn searched_in_every_face(c: char) -> bool {
    !matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..=0x10FFFF)
}

/// The tallest metrics among a line's glyphs; `fallback` for a line with
/// none (a larger first span elsewhere in the paragraph, such as a big
/// first letter, does not open up the other lines).
fn line_metrics(glyphs: &[Glyph], metrics: &[Metrics], fallback: Metrics) -> Metrics {
    let Some(first) = glyphs.first() else {
        return fallback;
    };
    let mut m = metrics[first.span];
    for g in glyphs {
        let gm = metrics[g.span];
        m.ascent = m.ascent.max(gm.ascent);
        m.win_ascent = m.win_ascent.max(gm.win_ascent);
        m.descent = m.descent.max(gm.descent);
        m.line_height = m.line_height.max(gm.line_height);
        m.char_height = m.char_height.max(gm.char_height);
        m.size = m.size.max(gm.size);
    }
    m
}

/// Scale and baseline of a drop cap spanning `lines` lines `step` apart,
/// whose first line has its baseline at `baseline` (y up): the letter sits
/// on the last line's baseline and its top meets the top of the first
/// line's letters (the glyph's own height there, or 70 % of `ascent` for
/// a glyph without outline). A letter whose ink hangs below its baseline
/// (g, y, j, p) is made smaller so that ink ends within `below` under the
/// last baseline, the room the last line's own descenders take: scaled
/// to its top alone, a g hung into the line after the set count (#2979).
fn drop_cap_placement(
    glyph: &BezPath,
    lines: f64,
    step: f64,
    baseline: f64,
    ascent: f64,
    below: f64,
) -> (f64, f64) {
    let top = glyph.bounding_box().y1;
    let letter = if top.is_finite() && top > 1e-6 {
        top
    } else {
        ascent * 0.7
    };
    let last = baseline - (lines - 1.0) * step;
    let height = baseline + letter - last;
    let scale = if letter > 1e-6 {
        height / letter
    } else {
        lines
    };
    let scale = scale.max(1.0);
    let depth = drop_cap_depth(glyph);
    let below = below.max(0.0);
    if depth * scale > below + 1e-9 {
        // From the first line's top down to `below` under the last
        // baseline, the ink's top and bottom.
        let fit = (height + below) / (letter + depth);
        if fit < scale {
            return (fit, baseline + letter - letter * fit);
        }
    }
    (scale, last)
}

/// The room under a drop cap's last baseline its ink may take: the
/// line's descent, short of the next line's letters.
fn drop_cap_room_below(step: f64, ascent: f64, descent: f64) -> f64 {
    descent.min(step - ascent - 0.01).max(0.0)
}

/// How many glyphs at the start of `glyphs` a drop cap takes: the first
/// and the further glyphs of its cluster (marks, the parts of a syllable
/// shaped as one cluster).
fn drop_cap_glyphs(glyphs: &[Glyph]) -> usize {
    let Some(first) = glyphs.first() else {
        return 0;
    };
    1 + glyphs
        .iter()
        .skip(1)
        .take_while(|g| {
            g.char_idx >= first.char_idx && g.char_idx < first.char_end.max(first.char_idx + 1)
        })
        .count()
}

/// The outline of a drop cap's glyphs (see [`drop_cap_glyphs`]) at text
/// size, from the pen origin, and their advance.
fn drop_cap_outline(glyphs: &[Glyph]) -> (BezPath, f64) {
    let n = drop_cap_glyphs(glyphs);
    let mut path = BezPath::new();
    let mut pen = 0.0;
    for g in glyphs.iter().take(n) {
        let gp = Affine::translate((pen + g.x_offset, g.y_offset)) * g.path.as_ref().clone();
        path.extend(gp.elements().iter().copied());
        pen += g.advance;
    }
    (path, pen)
}

/// How far a drop cap's ink reaches below its baseline at text size (0
/// for a letter standing on it).
fn drop_cap_depth(glyph: &BezPath) -> f64 {
    let y0 = glyph.bounding_box().y0;
    if y0.is_finite() {
        (-y0).max(0.0)
    } else {
        0.0
    }
}

/// How far a drop cap's letter moves right so its ink starts at its
/// place, and the width it takes from there, at text size: the advance,
/// or the ink where it reaches past it (italic letters, a W or a J lean
/// out of their advance, and scaled up by the cap they ran over the text
/// beside them, #2575).
fn drop_cap_extent(glyph: &BezPath, advance: f64) -> (f64, f64) {
    let ink = glyph.bounding_box();
    if !(ink.x0.is_finite() && ink.x1.is_finite()) || ink.x1 <= ink.x0 {
        return (0.0, advance.max(0.0));
    }
    let lead = (-ink.x0).max(0.0);
    (lead, (advance + lead).max(ink.x1 + lead).max(0.0))
}

/// Width of a line's glyphs with tab expansion, for a line starting
/// `start` mm from its column's left edge (where tab stops count from).
fn line_width(glyphs: &[Glyph], para: &ParagraphStyle, start: f64, step: f64) -> f64 {
    tabbed_width(glyphs, &para.tabs, step, start)
}

/// [`line_width`] with the stops `tabs` and the default spacing `step`.
fn tabbed_width(glyphs: &[Glyph], tabs: &[TabStop], step: f64, start: f64) -> f64 {
    let mut x = start;
    for (i, g) in glyphs.iter().enumerate() {
        if g.ch == '\t' {
            x = tab_to(x, tabs, step, glyphs.get(i + 1..).unwrap_or(&[])).0;
        } else {
            x += g.advance;
        }
    }
    x - start
}

/// [`tabbed_width`] as a line's fit is judged: the figures after the
/// decimal point of text set at a decimal stop may run past the line's
/// end (the stop lies inside it, the point and the decimals hang out),
/// as prices set at a stop near a frame's right edge do; a price split
/// from its decimals went to the next line (#6663).
fn fitted_width(glyphs: &[Glyph], tabs: &[TabStop], step: f64, start: f64) -> f64 {
    let mut x = start;
    // Where the decimal point of the text at the last decimal stop
    // stands, while the line goes on in that text.
    let mut hang: Option<f64> = None;
    for (i, g) in glyphs.iter().enumerate() {
        if g.ch == '\t' {
            let rest = glyphs.get(i + 1..).unwrap_or(&[]);
            let (to, stop) = tab_to(x, tabs, step, rest);
            x = to;
            let seg = rest
                .iter()
                .position(|g| g.ch == '\t')
                .map_or(rest, |n| rest.get(..n).unwrap_or(rest));
            hang = match (stop.kind, seg.iter().position(|g| g.ch == '.' || g.ch == ',')) {
                (TabKind::Decimal, Some(d)) => {
                    let point = to + seg.iter().take(d).map(|g| g.advance).sum::<f64>();
                    (point <= stop.pos + 1e-6).then_some(point)
                }
                _ => None,
            };
        } else {
            x += g.advance;
        }
    }
    match hang {
        Some(point) => point.min(x) - start,
        None => x - start,
    }
}

/// The joins a justified line stretches with a kashida (#3827), as (the
/// character that starts the cluster before the join, width), and so
/// the share of `room` they take; the line's spaces take the rest.
///
/// Each word of connected Arabic-script letters stretches one join: the
/// best-ranked one (see [`kashida::rank`]), the last of equal ones. The
/// joins share the part of `room` that `setting` gives them equally,
/// none by more than its most (in ems of the letters' size), the rest
/// going back to the spaces; a line without spaces offers the joins all
/// of it, up to their most too. `size` is a span's font size (mm), and
/// `has_kashida` whether its face has a kashida to draw.
fn kashida_widths(
    glyphs: &[Glyph],
    room: f64,
    setting: tracedraw_core::document::Kashida,
    size: impl Fn(usize) -> f64,
    has_kashida: impl Fn(usize) -> bool,
) -> Vec<(usize, f64)> {
    let (share, cap_em) = setting.share_and_cap();
    if room <= 1e-9 || !room.is_finite() || share <= 0.0 {
        return Vec::new();
    }
    let last = glyphs
        .iter()
        .rposition(|g| !g.ch.is_whitespace())
        .unwrap_or(0);
    let spaces = glyphs[..last]
        .iter()
        .any(|g| g.ch == ' ' || g.ch == '\u{3000}');
    // The best join of each word: (rank, cluster character, span).
    let mut chosen: Vec<(u8, usize, usize)> = Vec::new();
    let mut best: Option<(u8, usize, usize)> = None;
    for (i, g) in glyphs.iter().enumerate().take(last + 1) {
        if g.ch.is_whitespace() || !g.rtl {
            chosen.extend(best.take());
            continue;
        }
        if g.kashida == 0 || !has_kashida(g.span) {
            continue;
        }
        // The next cluster must follow on this line, joined to this one.
        let next = glyphs[i + 1..].iter().find(|n| n.char_idx != g.char_idx);
        if !next.is_some_and(|n| {
            n.rtl && n.char_idx == g.char_end && n.char_idx <= glyphs[last].char_idx
        }) {
            continue;
        }
        if best.is_none_or(|(r, _, _)| g.kashida <= r) {
            best = Some((g.kashida, g.char_idx, g.span));
        }
    }
    chosen.extend(best);
    if chosen.is_empty() {
        return Vec::new();
    }
    // Without spaces the joins may take all of it, still no join past
    // its most: a lone word beside a wrapped object was drawn out into a
    // long bar (#5212).
    let share = if spaces { share } else { 1.0 };
    let each = room * share / chosen.len() as f64;
    chosen
        .into_iter()
        .map(|(_, c, si)| (c, each.min(cap_em * size(si))))
        .collect()
}

/// The width added after each glyph of a justified line (indexed like
/// `glyphs`, in text order) so that `room` more is spread over it (#952).
///
/// The room goes in equal shares to the line's justification
/// opportunities: its spaces, and the gaps between neighbouring glyphs of
/// which one is Chinese or Japanese (ideographs, kana and their
/// punctuation, written without spaces). A line with neither, such as a
/// single word broken to fit, spreads it between all its letters. Never
/// after the line's last glyph, inside a cluster, before a mark that
/// takes no room, in connected right-to-left script, or before the
/// line's last tab (the tab stop would take it back).
fn justify_extras(glyphs: &[Glyph], room: f64) -> Vec<f64> {
    let mut extras = vec![0.0; glyphs.len()];
    if room <= 1e-9 || !room.is_finite() {
        return extras;
    }
    let from = glyphs
        .iter()
        .rposition(|g| g.ch == '\t')
        .map_or(0, |t| t + 1);
    // A gap between glyph `i` and the next one that may be widened.
    let gap = |i: usize| -> bool {
        let (Some(a), Some(b)) = (glyphs.get(i), glyphs.get(i + 1)) else {
            return false;
        };
        !b.joins
            && b.char_idx != a.char_idx
            && b.advance > 0.0
            && !a.rtl
            && !b.rtl
            && ![a.ch, b.ch].iter().any(|c| *c == ' ' || *c == '\t')
    };
    // Up to the last letter: spaces after it, before a line break
    // (Shift+Enter) that ends the line, take no share (#6904).
    let last = glyphs
        .iter()
        .rposition(|g| !matches!(g.ch, ' ' | LINE_BREAK))
        .unwrap_or(0);
    let mut opportunities: Vec<usize> = (from..last)
        .filter(|&i| {
            glyphs.get(i).is_some_and(|g| g.ch == ' ')
                || (gap(i)
                    && glyphs
                        .get(i..i + 2)
                        .is_some_and(|p| p.iter().any(|g| cjk_char(g.ch))))
        })
        .collect();
    if opportunities.is_empty() {
        opportunities = (from..last).filter(|&i| gap(i)).collect();
    }
    if opportunities.is_empty() {
        return extras;
    }
    let share = room / opportunities.len() as f64;
    for i in opportunities {
        if let Some(e) = extras.get_mut(i) {
            *e = share;
        }
    }
    extras
}

/// The first tab stop after `x` (mm from the column's left edge): the
/// nearest of `tabs` (in any order), or past them a left stop of the default grid (every
/// `step` mm from the edge, the setting "Default tab spacing").
fn next_stop(x: f64, tabs: &[TabStop], step: f64) -> TabStop {
    tabs.iter()
        .copied()
        .filter(|t| t.pos > x + 1e-6)
        .min_by(|a, b| a.pos.total_cmp(&b.pos))
        .unwrap_or_else(|| {
            let step = if step > 1e-3 { step } else { DEFAULT_TAB_STEP };
            let mut pos = ((x + 1e-6) / step).floor() * step + step;
            if pos <= x + 1e-6 {
                pos += step;
            }
            TabStop::left(pos)
        })
}

/// Where the pen goes for a tab at `x` (mm from the column's left edge)
/// followed by the glyphs `rest` (in text order), and the stop it goes
/// to. The text up to the next tab is the tab's: a left stop starts it
/// at the stop, a centre stop centres it there, a right stop ends it
/// there and a decimal stop puts its first `.` or `,` there (or ends it
/// there when it has none). The pen never goes back: text too wide for
/// the room before the stop starts where the tab is.
fn tab_to(x: f64, tabs: &[TabStop], step: f64, rest: &[Glyph]) -> (f64, TabStop) {
    let stop = next_stop(x, tabs, step);
    let seg = rest
        .iter()
        .position(|g| g.ch == '\t')
        .map_or(rest, |n| rest.get(..n).unwrap_or(rest));
    let width = |gs: &[Glyph]| gs.iter().map(|g| g.advance).sum::<f64>();
    let back = match stop.kind {
        TabKind::Left => 0.0,
        TabKind::Center => width(seg) / 2.0,
        TabKind::Right => width(seg),
        TabKind::Decimal => match seg.iter().position(|g| g.ch == '.' || g.ch == ',') {
            Some(d) => width(seg.get(..d).unwrap_or(seg)),
            None => width(seg),
        },
    };
    ((stop.pos - back).max(x), stop)
}

/// Characters that never start a line in Chinese and Japanese text:
/// closing brackets and quotes, sentence and clause punctuation, the
/// iteration marks, the prolonged sound mark and small kana.
fn no_line_start(c: char) -> bool {
    matches!(
        c,
        '!' | ')' | ',' | '.' | ':' | ';' | '?' | ']' | '}' | '%'
            | '\u{00B0}' | '\u{00B7}' | '\u{00BB}'
            | '\u{2019}' | '\u{201D}' | '\u{2025}' | '\u{2026}' | '\u{2030}'
            | '\u{2032}' | '\u{2033}' | '\u{203A}' | '\u{203C}' | '\u{2047}'..='\u{2049}'
            | '\u{2103}'
            | '\u{3001}' | '\u{3002}' | '\u{3005}' | '\u{3009}' | '\u{300B}' | '\u{300D}'
            | '\u{300F}' | '\u{3011}' | '\u{3015}' | '\u{3017}' | '\u{3019}' | '\u{301B}'
            | '\u{301C}' | '\u{301E}' | '\u{301F}' | '\u{303B}'
            | '\u{3041}' | '\u{3043}' | '\u{3045}' | '\u{3047}' | '\u{3049}' | '\u{3063}'
            | '\u{3083}' | '\u{3085}' | '\u{3087}' | '\u{308E}' | '\u{3095}' | '\u{3096}'
            | '\u{309B}'..='\u{309E}'
            | '\u{30A0}' | '\u{30A1}' | '\u{30A3}' | '\u{30A5}' | '\u{30A7}' | '\u{30A9}'
            | '\u{30C3}' | '\u{30E3}' | '\u{30E5}' | '\u{30E7}' | '\u{30EE}' | '\u{30F5}'
            | '\u{30F6}' | '\u{30FB}'..='\u{30FE}' | '\u{31F0}'..='\u{31FF}'
            | '\u{FE10}'..='\u{FE19}' | '\u{FE30}' | '\u{FE31}' | '\u{FE36}' | '\u{FE38}'
            | '\u{FE3A}' | '\u{FE3C}' | '\u{FE3E}' | '\u{FE40}' | '\u{FE42}' | '\u{FE44}'
            | '\u{FE50}'..='\u{FE57}' | '\u{FE5A}' | '\u{FE5C}' | '\u{FE5E}'
            | '\u{FF01}' | '\u{FF05}' | '\u{FF09}' | '\u{FF0C}' | '\u{FF0E}' | '\u{FF1A}'
            | '\u{FF1B}' | '\u{FF1F}' | '\u{FF3D}' | '\u{FF5D}' | '\u{FF60}' | '\u{FF61}'
            | '\u{FF63}' | '\u{FF64}' | '\u{FF65}' | '\u{FF67}'..='\u{FF70}' | '\u{FF9E}'
            | '\u{FF9F}' | '\u{FFE0}'
    )
}

/// Characters that never end a line in Chinese and Japanese text:
/// opening brackets and quotes and the currency signs put before a sum.
fn no_line_end(c: char) -> bool {
    matches!(
        c,
        '(' | '['
            | '{'
            | '$'
            | '\u{00A3}'
            | '\u{00A5}'
            | '\u{00AB}'
            | '\u{2018}'
            | '\u{201C}'
            | '\u{2039}'
            | '\u{3008}'
            | '\u{300A}'
            | '\u{300C}'
            | '\u{300E}'
            | '\u{3010}'
            | '\u{3014}'
            | '\u{3016}'
            | '\u{3018}'
            | '\u{301A}'
            | '\u{301D}'
            | '\u{FE35}'
            | '\u{FE37}'
            | '\u{FE39}'
            | '\u{FE3B}'
            | '\u{FE3D}'
            | '\u{FE3F}'
            | '\u{FE41}'
            | '\u{FE43}'
            | '\u{FE59}'
            | '\u{FE5B}'
            | '\u{FE5D}'
            | '\u{FF04}'
            | '\u{FF08}'
            | '\u{FF3B}'
            | '\u{FF5B}'
            | '\u{FF5F}'
            | '\u{FF62}'
            | '\u{FFE1}'
            | '\u{FFE5}'
            | '\u{FFE6}'
    )
}

/// Chinese and Japanese characters and their punctuation: text written
/// without spaces, which lines may break between.
fn cjk_char(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FDF // radicals
            | 0x2FF0..=0x30FF // CJK symbols and punctuation, kana
            | 0x3100..=0x312F // bopomofo
            | 0x3190..=0x31FF // kanbun, CJK strokes, kana extensions
            | 0x3200..=0x4DBF // enclosed CJK, compatibility, extension A
            | 0x4E00..=0x9FFF // unified ideographs
            | 0xF900..=0xFAFF // compatibility ideographs
            | 0xFE10..=0xFE1F // vertical forms
            | 0xFE30..=0xFE4F // compatibility forms
            | 0xFE50..=0xFE6F // small form variants
            | 0xFF00..=0xFFEF // half-width and full-width forms
            | 0x20000..=0x3FFFF // extensions B and on
    )
}

/// A line may break between `a` and `b` (neighbours with no space between
/// them) because one of them is Chinese or Japanese, unless `b` may not
/// start a line or `a` may not end one (#847). Other text breaks only at
/// spaces and hyphenation points.
fn cjk_break(a: char, b: char) -> bool {
    (cjk_char(a) || cjk_char(b)) && !no_line_start(b) && !no_line_end(a)
}

/// The soft hyphen, U+00AD: where a word may break, a hyphen drawn at the
/// end of the line only when it does.
const SOFT_HYPHEN: char = '\u{AD}';

/// Where a word may break without hyphenation, as counts of its glyphs
/// before the break: after a hyphen with a letter after it (ANTI-|ADBLOCK;
/// before a digit it is a minus or a range, 2024-2025, and holds)
/// and after a soft hyphen the font draws nothing for (SER|VICE; a font
/// that has a letter there, #1937, keeps it whole). Text from files that
/// put soft hyphens in their words broke only at spaces, its long words
/// running out of the frame or its lines left short (discussion #5749).
fn natural_breaks(word: &[Glyph]) -> Vec<usize> {
    let mut out = Vec::new();
    for p in 1..word.len() {
        let (a, b) = (&word[p - 1], &word[p]);
        if b.joins || b.ch == ' ' || b.ch == '\t' || b.ch == LINE_BREAK {
            continue;
        }
        let hyphen = a.ch == '-'
            && p >= 2
            && word[p - 2].ch.is_alphanumeric()
            && b.ch.is_alphabetic();
        let soft = a.ch == SOFT_HYPHEN && a.advance.abs() < 1e-9;
        if hyphen || soft {
            out.push(p);
        }
    }
    out
}

/// The line break inside a paragraph (Shift+Enter): U+2028 LINE SEPARATOR.
const LINE_BREAK: char = '\u{2028}';

/// `piece` cut at its tabs and line breaks: each part with the marker
/// that comes before it (the first part's is unused).
fn split_markers(piece: &str) -> Vec<(char, &str)> {
    let mut out = Vec::new();
    let mut marker = '\t';
    let mut from = 0;
    for (i, c) in piece.char_indices() {
        if c == '\t' || c == LINE_BREAK {
            out.push((marker, &piece[from..i]));
            marker = c;
            from = i + c.len_utf8();
        }
    }
    out.push((marker, &piece[from..]));
    out
}

/// The span a paragraph's bullet is drawn with: the first character's,
/// in the bullet's own font, size, shift, bold and italic (#1443, #3682).
fn bullet_span(span: &TextSpan, ps: &ParagraphStyle) -> TextSpan {
    let mut bspan = span.clone();
    if let Some(f) = ps.bullet.font.as_ref().filter(|f| !f.is_empty()) {
        bspan.font_family = f.clone();
    }
    if ps.bullet.size_pct.is_finite() && ps.bullet.size_pct > 0.0 {
        bspan.size_pt *= (ps.bullet.size_pct / 100.0).clamp(0.01, 100.0);
    }
    if ps.bullet.baseline_shift.is_finite() {
        bspan.baseline_shift_pt += ps.bullet.baseline_shift / PT_MM;
    }
    if let Some(b) = ps.bullet.bold {
        bspan.bold = b;
    }
    if let Some(i) = ps.bullet.italic {
        bspan.italic = i;
    }
    bspan
}

/// A paragraph's glyphs cut into lines after each line break (the break
/// stays at the end of its line); one line when there is none.
fn split_at_line_breaks(glyphs: &[Glyph]) -> Vec<Vec<Glyph>> {
    let mut out = vec![Vec::new()];
    for g in glyphs {
        if let Some(l) = out.last_mut() {
            l.push(g.clone());
        }
        if g.ch == LINE_BREAK {
            out.push(Vec::new());
        }
    }
    out
}

/// Greedy line breaking at spaces, with optional hyphenation and a
/// fallback to breaking inside words that do not fit alone, one line at a
/// time for the room each line has.
struct Breaker<'a> {
    /// Runs separated by spaces; the space belongs to the preceding word.
    words: Vec<Vec<Glyph>>,
    i: usize,
    /// What is left of `words[i]` after a break inside it.
    tail: Option<Vec<Glyph>>,
    /// The next line is the paragraph's first.
    first: bool,
    /// An empty paragraph still owes its one empty line, as does a line
    /// break at the end of a paragraph.
    empty_pending: bool,
    /// Where that empty line after a line break starts, in characters.
    after_break: Option<usize>,
    hyphenate: bool,
    /// The paragraph's tab stops (a line's width depends on them) and
    /// the default spacing past them.
    tabs: &'a [TabStop],
    tab_step: f64,
    metrics: &'a [Metrics],
    /// The size of an empty line (an empty paragraph, or the one after
    /// a line break ending its paragraph).
    empty: Metrics,
    pi: usize,
    para_start: usize,
}

impl<'a> Breaker<'a> {
    fn new(
        glyphs: &[Glyph],
        hyphenate: bool,
        tabs: &'a [TabStop],
        tab_step: f64,
        metrics: &'a [Metrics],
        pi: usize,
        para_start: usize,
    ) -> Self {
        let mut words: Vec<Vec<Glyph>> = Vec::new();
        let mut cur: Vec<Glyph> = Vec::new();
        for (k, g) in glyphs.iter().enumerate() {
            let is_sep = g.ch == ' ' || g.ch == '\t' || g.ch == LINE_BREAK;
            cur.push(g.clone());
            // Text without spaces (Chinese, Japanese) breaks between its
            // characters, where the line-start and line-end rules allow.
            let cjk_break = glyphs
                .get(k + 1)
                .is_some_and(|n| !n.joins && n.ch != ' ' && n.ch != '\t' && cjk_break(g.ch, n.ch));
            if is_sep || cjk_break {
                words.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        Breaker {
            empty_pending: words.is_empty(),
            after_break: None,
            words,
            i: 0,
            tail: None,
            first: true,
            hyphenate,
            tabs,
            tab_step,
            metrics,
            empty: metrics.first().copied().unwrap_or_default(),
            pi,
            para_start,
        }
    }

    /// Empty lines take `m` (the paragraph's own size, #4907).
    fn with_empty(mut self, m: Metrics) -> Self {
        self.empty = m;
        self
    }

    /// After the line break ending `line`: the paragraph's last word
    /// leaves one empty line to come.
    fn break_after(&mut self, line: &[Glyph]) {
        if self.i >= self.words.len() {
            self.empty_pending = true;
            self.after_break = line.last().map(|g| g.char_idx + 1);
        }
    }

    fn done(&self) -> bool {
        !self.empty_pending && self.i >= self.words.len()
    }

    /// The width of what the next line has to take at least: the next
    /// word up to the first place it may break without hyphenation
    /// (see [`natural_breaks`]), its trailing space left out.
    fn next_piece_width(&self) -> f64 {
        let word = match &self.tail {
            Some(t) => t.as_slice(),
            None => match self.words.get(self.i) {
                Some(w) => w.as_slice(),
                None => return 0.0,
            },
        };
        let end = natural_breaks(word).first().copied().unwrap_or(word.len());
        word[..end]
            .iter()
            .filter(|g| g.ch != ' ' && g.ch != LINE_BREAK)
            .map(|g| g.advance)
            .sum()
    }

    /// The next glyph to place.
    fn peek(&self) -> Option<&Glyph> {
        match &self.tail {
            Some(t) => t.first(),
            None => self.words.get(self.i).and_then(|w| w.first()),
        }
    }

    fn line(&mut self, mut glyphs: Vec<Glyph>, hyphen: Option<Arc<HyphenGlyph>>) -> Line {
        self.first = false;
        let start_char = glyphs
            .first()
            .map(|g| g.char_idx)
            .or(self.after_break)
            .unwrap_or(self.para_start);
        // Trailing spaces do not count toward alignment: strip them.
        let mut trailing = Vec::new();
        while glyphs.last().map(|g| g.ch == ' ').unwrap_or(false) {
            trailing.extend(glyphs.pop());
        }
        trailing.reverse();
        let fallback = self.empty;
        Line {
            metrics: line_metrics(&glyphs, self.metrics, fallback),
            glyphs,
            hyphen,
            last_in_para: self.done(),
            para: self.pi,
            start_char,
            y: 0.0,
            x0: 0.0,
            avail: 0.0,
            col_x: 0.0,
            cap_x: None,
            bullet_x: None,
            trailing,
        }
    }

    /// The next line, `avail` wide and starting `start` mm from its
    /// column's left edge (where tab stops count from): at least one
    /// glyph while any is left.
    fn next(&mut self, avail: f64, start: f64) -> Line {
        if self.empty_pending {
            self.empty_pending = false;
            return self.line(Vec::new(), None);
        }
        let tabs = self.tabs;
        // A space or a tab ending the line takes no room: a tab whose
        // stop lies past the line's end sends what follows it to the
        // next line.
        let trimmed = |gs: &[Glyph]| -> f64 {
            let gs = match gs.last() {
                Some(l) if l.ch == ' ' || l.ch == '\t' => gs.get(..gs.len() - 1).unwrap_or(gs),
                _ => gs,
            };
            fitted_width(gs, tabs, self.tab_step, start)
        };
        let mut line: Vec<Glyph> = Vec::new();
        loop {
            let word = match &self.tail {
                Some(t) => t.clone(),
                None => match self.words.get(self.i) {
                    Some(w) => w.clone(),
                    None => break,
                },
            };
            let forced = word.last().is_some_and(|g| g.ch == LINE_BREAK);
            if trimmed(&[line.as_slice(), word.as_slice()].concat()) <= avail {
                line.extend(word);
                self.tail = None;
                self.i += 1;
                if forced {
                    // A line break inside the paragraph ends the line; one
                    // at its end still leaves the empty line after it.
                    self.break_after(&line);
                    break;
                }
                continue;
            }
            // Try breaking the word: after a hyphen or a soft hyphen in
            // it, at its hyphenation points, or anywhere when it does not
            // fit a line of its own.
            let natural = natural_breaks(&word);
            if self.hyphenate || line.is_empty() || !natural.is_empty() {
                let text: String = word.iter().map(|g| g.ch).collect();
                let mut points = natural.clone();
                if self.hyphenate {
                    points.extend(hyphen::break_points(text.trim_end()));
                }
                points.sort_unstable();
                points.dedup();
                // A hyphen is drawn at the end of the line after a soft
                // hyphen and after a hyphenation point; a word that breaks
                // after its own hyphen shows only that one.
                let shown = |p: usize| -> bool {
                    match word.get(p.wrapping_sub(1)).map(|g| g.ch) {
                        Some(SOFT_HYPHEN) => true,
                        Some('-') => false,
                        _ => self.hyphenate,
                    }
                };
                let fits = |points: &[usize], show: &dyn Fn(usize) -> bool| -> Option<usize> {
                    let mut best: Option<usize> = None;
                    for &p in points {
                        if p == 0 || word.get(p).is_none_or(|g| g.joins) {
                            continue;
                        }
                        let head = &word[..p];
                        let hy = if show(p) {
                            head.last()
                                .and_then(|g| g.hyphen_after.as_ref())
                                .map(|h| h.advance)
                                .unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        if trimmed(&[line.as_slice(), head].concat()) + hy <= avail {
                            best = Some(p);
                        } else {
                            break;
                        }
                    }
                    best
                };
                let mut best = fits(&points, &shown);
                let mut show = best.is_some_and(shown);
                if best.is_none() && line.is_empty() && !self.hyphenate {
                    // Forced break inside an over-long word: any position.
                    let any: Vec<usize> = (1..word.len()).collect();
                    best = fits(&any, &|_| false);
                    show = false;
                }
                if let Some(p) = best {
                    let head = word[..p].to_vec();
                    let hyphen = if show {
                        head.last().and_then(|g| g.hyphen_after.clone())
                    } else {
                        None
                    };
                    line.extend(head);
                    self.tail = Some(word[p..].to_vec());
                    return self.line(line, hyphen);
                }
            }
            if line.is_empty() {
                // Nothing fits at all; put the word anyway to make progress.
                line.extend(word);
                self.tail = None;
                self.i += 1;
                if forced {
                    self.break_after(&line);
                }
            }
            break;
        }
        self.line(line, None)
    }
}

/// The room a drop cap takes from the lines of its paragraph.
#[derive(Debug, Clone, Copy)]
struct DropCap {
    /// The indent of the lines beside it, mm.
    width: f64,
    /// How far its ink reaches below its baseline, mm (a g, y or j).
    depth: f64,
    /// How many lines it spans.
    lines: usize,
    /// The advance of the letter at text size (it leaves the first line).
    glyph_advance: f64,
}

/// Place artistic text along a path: each glyph is centred on its arc
/// length position along the baseline (see [`TextOnPath::baseline`]) and
/// turned to its direction there. Positions wrap around closed paths.
fn place_on_path(
    lines: &[Line],
    tp: &TextOnPath,
    align: TextAlign,
    spans: &[TextSpan],
    collect: bool,
    glyphs: &mut GlyphLayout,
) -> (BezPath, Option<PathPlacement>) {
    let mut out = BezPath::new();
    let Some(line) = lines.first() else {
        return (out, None);
    };
    let baseline = tp.baseline();
    let total = baseline.length();
    if total <= 0.0 {
        return (out, None);
    }
    let text_w: f64 = line.glyphs.iter().map(|g| g.advance).sum();
    let start = tp.offset
        + match align {
            TextAlign::Center => (total - text_w) / 2.0,
            TextAlign::Right => total - text_w,
            _ => 0.0,
        };
    // The line of the letters that sits on the path, as a shift of the
    // letters (y up) before they are placed.
    let m = &line.metrics;
    let lift = match tp.vertical {
        PathTextVertical::Baseline => 0.0,
        PathTextVertical::Ascender => -m.ascent,
        PathTextVertical::Descender => m.descent,
        PathTextVertical::Center => (m.descent - m.ascent) / 2.0,
    };
    // One mirror on: the letters are flipped across the baseline.
    let flip = if tp.flipped() {
        Affine::scale_non_uniform(1.0, -1.0)
    } else {
        Affine::IDENTITY
    };
    let centre = tp.path.bounding_box().center();
    let mut pen = start;
    let order = display_order(&line.glyphs);
    for k in 0..line.glyphs.len() {
        let Some(g) = line.glyphs.get(order.as_ref().map_or(k, |o| o[k])) else {
            continue;
        };
        // A character moved sideways goes that far along the path, turned
        // as the path is there (#3252).
        let mid = pen + g.advance / 2.0 + g.shift_x;
        pen += g.advance;
        let Some((p, dir)) = baseline.at(mid) else {
            continue;
        };
        let along = path_letter_frame(tp.orientation, dir, p, centre);
        let place = Affine::translate(p.to_vec2())
            * along
            * flip
            * Affine::translate((-g.advance / 2.0 + g.x_offset - g.shift_x, g.y_offset + lift));
        if spans.get(g.span).is_some_and(|s| s.layout_only) {
            continue;
        }
        place_glyph(collect, place, g, glyphs);
        let gp = place * g.path.as_ref().clone();
        out.extend(gp.elements().iter().copied());
    }
    let placement = PathPlacement {
        baseline,
        start,
        line_x0: 0.0,
        line_y: 0.0,
        width: text_w,
        lift,
        flip: tp.flipped(),
        orientation: tp.orientation,
        centre,
    };
    (out, Some(placement))
}

/// Add glyph `g`, placed by `a`, to the glyph layout when glyphs are
/// collected: as a font glyph, or as curves when it has no font glyph.
fn place_glyph(collect: bool, a: Affine, g: &Glyph, out: &mut GlyphLayout) {
    if !collect {
        return;
    }
    match &g.src {
        Some(src) => out.glyphs.push(PlacedGlyph {
            font: src.font.clone(),
            glyph_id: src.gid,
            transform: a * src.local,
            text: src.text.clone(),
            span: g.span,
            char_idx: g.char_idx,
            path: a * g.path.as_ref().clone(),
            exact: src.exact,
        }),
        None => extend_moved(&mut out.rest, a, &g.path),
    }
}

/// Add `path` moved by `a` to `out`, reading the cached glyph in place
/// rather than copying it first (#6083).
fn extend_moved(out: &mut BezPath, a: Affine, path: &BezPath) {
    out.extend(path.elements().iter().map(|&el| a * el));
}

/// How a letter centred at the point `at` of the path with unit direction
/// `dir` is turned or sheared there (before the letter's own flip);
/// `centre` is the middle of the path's box, for radial letters.
pub fn path_letter_frame(
    o: PathTextOrientation,
    dir: tracedraw_core::geometry::Vec2,
    at: Point,
    centre: Point,
) -> Affine {
    // The direction's horizontal part, kept away from zero so a nearly
    // vertical stretch of path does not shear a letter to a line.
    let cx = if dir.x.abs() < 0.2 {
        0.2_f64.copysign(if dir.x == 0.0 { 1.0 } else { dir.x })
    } else {
        dir.x
    };
    match o {
        PathTextOrientation::Rotate => Affine::rotate(dir.y.atan2(dir.x)),
        PathTextOrientation::Upright => Affine::IDENTITY,
        // x follows the path's slope, y stays vertical.
        PathTextOrientation::VerticalSkew => Affine::new([1.0, dir.y / cx, 0.0, 1.0, 0.0, 0.0]),
        // x stays horizontal, y leans along the path's normal.
        PathTextOrientation::HorizontalSkew => Affine::new([1.0, 0.0, -dir.y / cx, 1.0, 0.0, 0.0]),
        // The letter's upright lies on the line through the centre, its
        // top on the side of the path the letters stand on (its left); at
        // the centre itself, turned with the path.
        PathTextOrientation::Radial => {
            let out = at - centre;
            if out.hypot() < 1e-9 {
                return Affine::rotate(dir.y.atan2(dir.x));
            }
            let left = tracedraw_core::geometry::Vec2::new(-dir.y, dir.x);
            let up = if out.dot(left) < 0.0 { -out } else { out };
            Affine::rotate(up.y.atan2(up.x) - std::f64::consts::FRAC_PI_2)
        }
    }
}

struct OutlineSink {
    path: BezPath,
    scale: f64,
    x: f64,
    y: f64,
}

impl OutlineSink {
    fn p(&self, x: f32, y: f32) -> Point {
        Point::new(
            self.x + x as f64 * self.scale,
            self.y + y as f64 * self.scale,
        )
    }
}

impl ttf_parser::OutlineBuilder for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.p(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.p(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(self.p(x1, y1), self.p(x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .curve_to(self.p(x1, y1), self.p(x2, y2), self.p(x, y));
    }
    fn close(&mut self) {
        // Only an outline begun is closed: a path starting with a close
        // cannot be measured (#4119).
        if self
            .path
            .elements()
            .last()
            .is_some_and(|e| !matches!(e, kurbo::PathEl::ClosePath))
        {
            self.path.close_path();
        }
    }
}

#[cfg(test)]
mod devanagari_tests;
#[cfg(test)]
mod frame_envelope_tests;
#[cfg(test)]
mod effect_outline_tests;
#[cfg(test)]
mod tamil_tests;

/// `line` (an underline or a strike line) wound the same way as the
/// letters it crosses, whose summed signed area is `glyph_area`: text is
/// filled with the nonzero rule, so a line wound against the letters cut
/// holes where it crossed them (#1017). Fonts wind their outlines either
/// way, so the letters decide.
fn wound_like(line: BezPath, glyph_area: f64) -> BezPath {
    if glyph_area != 0.0 && line.area() * glyph_area < 0.0 {
        line.reverse_subpaths()
    } else {
        line
    }
}

/// `text` as capitals for an all-caps span (#1209): each letter's Unicode
/// uppercase when that is one letter, else the letter as typed, so the
/// characters still count one for one with the text stored.
fn capitals(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut up = c.to_uppercase();
            match (up.next(), up.next()) {
                (Some(u), None) => u,
                _ => c,
            }
        })
        .collect()
}

/// The size, in shares of the font size, of the circle drawn round an
/// enclosed character where the font has no enclosed forms (#1209): its
/// radius, its stroke, and the room the character takes at least.
const ENCLOSURE_RADIUS: f64 = 0.6;
const ENCLOSURE_STROKE: f64 = 1.0 / 14.0;
const ENCLOSURE_ADVANCE: f64 = 1.3;

/// The ring drawn round an enclosed glyph of `size` (mm) whose advance is
/// `advance`, centred on the advance, its centre `centre_y` up from the
/// pen: the outer circle wound like the glyph (`glyph_area`), the inner
/// one the other way, so the ring fills under the nonzero rule with the
/// letter inside it.
fn enclosure_ring(advance: f64, centre_y: f64, size: f64, glyph_area: f64) -> BezPath {
    use kurbo::Shape as _;
    let c = Point::new(advance / 2.0, centre_y);
    let r = ENCLOSURE_RADIUS * size;
    let outer = wound_like(kurbo::Circle::new(c, r).to_path(0.01), glyph_area);
    let inner = wound_like(
        kurbo::Circle::new(c, r - ENCLOSURE_STROKE * size).to_path(0.01),
        -outer.area(),
    );
    let mut ring = outer;
    ring.extend(inner.elements().iter().copied());
    ring
}

/// The rectangles of an underline or strike line in style `style` from
/// `a` to `b` (mm): for an underline (`under`) they hang from `anchor`,
/// the face's underline position; a strike line is centred on `anchor`,
/// the face's strikeout position. Each line is `style.thickness_share()`
/// of `size` thick; a double line is two thin lines a thin line apart.
fn decoration_rects(
    style: tracedraw_core::LineStyle,
    a: f64,
    b: f64,
    anchor: f64,
    size: f64,
    under: bool,
    scale: f64,
) -> Vec<Rect> {
    let thin = size / 14.0 * scale;
    let thick = style.thickness_share() * size * scale;
    if !style.is_on() {
        return Vec::new();
    }
    if under {
        let mut rects = vec![Rect::new(a, anchor - thick, b, anchor)];
        if style.double() {
            rects.push(Rect::new(a, anchor - 3.0 * thin, b, anchor - 2.0 * thin));
        }
        rects
    } else if style.double() {
        vec![
            Rect::new(a, anchor + thin / 2.0, b, anchor + 1.5 * thin),
            Rect::new(a, anchor - 1.5 * thin, b, anchor - thin / 2.0),
        ]
    } else {
        vec![Rect::new(a, anchor - thick / 2.0, b, anchor + thick / 2.0)]
    }
}

/// A face's character height, in font units: its Windows ascent and
/// descent, the height a .cdr file's spacing in percent of the character
/// height is taken of (#6689). `None` when the face gives none worth
/// having. Its typographic ascent and descent, which faces that ask for
/// them (FreeSans, Caladea) make a sixth or so smaller, set such a text's
/// lines that much closer, crushed at a compressed spacing (#6845).
fn char_height(face: &ttf_parser::Face) -> Option<f64> {
    let os2 = face.tables().os2?;
    let h = f64::from(os2.windows_ascender()) + f64::from(os2.windows_descender()).abs();
    let em = f64::from(face.units_per_em());
    (os2.windows_ascender() > 0 && h >= 0.5 * em && h <= 3.0 * em).then_some(h)
}

/// A face's line ascent, descent (below the baseline, positive) and
/// line gap in font units. Most faces say these in their line metrics;
/// some faces for Indian scripts give a descender above the baseline
/// (a positive number) or no room at all there, which put the caret and
/// a frame's lines above the letters (#6615). Such a face goes by its
/// typographic metrics instead, or else by its Windows metrics.
pub(crate) fn face_line_metrics(face: &ttf_parser::Face) -> (f64, f64, f64) {
    let em = f64::from(face.units_per_em());
    let sane = |asc: f64, desc: f64| asc > 0.0 && desc >= 0.0 && asc + desc >= 0.5 * em;
    let (asc, desc) = (f64::from(face.ascender()), -f64::from(face.descender()));
    if sane(asc, desc) {
        return (asc, desc, f64::from(face.line_gap()));
    }
    if let Some(os2) = face.tables().os2 {
        let (ta, td) = (
            f64::from(os2.typographic_ascender()),
            -f64::from(os2.typographic_descender()),
        );
        if sane(ta, td) {
            return (ta, td, f64::from(os2.typographic_line_gap()).max(0.0));
        }
        let (wa, wd) = (
            f64::from(os2.windows_ascender()),
            f64::from(os2.windows_descender()).abs(),
        );
        if sane(wa, wd) {
            return (wa, wd, 0.0);
        }
    }
    (asc, desc.abs(), f64::from(face.line_gap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #6225: a family whose bold face keeps the regular weight (400) in
    /// its OS/2 table and says Bold only in its names: regular text takes
    /// the face named Regular, whichever of the two was loaded first;
    /// bold text keeps the bold one.
    #[test]
    fn regular_text_takes_the_face_named_regular_when_bold_claims_400() {
        let data = std::sync::Arc::new(
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf").to_vec(),
        );
        let face = |ps: &str| fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: fontdb::Source::Binary(data.clone()),
            index: 0,
            families: vec![(
                "Weissenhof Test".into(),
                fontdb::Language::English_UnitedStates,
            )],
            post_script_name: ps.into(),
            style: fontdb::Style::Normal,
            weight: fontdb::Weight(400),
            stretch: fontdb::Stretch::Normal,
            monospaced: false,
        };
        let mut db = fontdb::Database::new();
        let bold = db.push_face_info(face("WeissenhofTest-Bold"));
        let regular = db.push_face_info(face("WeissenhofTest-Regular"));
        let q = fontdb::Query {
            families: &[fontdb::Family::Name("Weissenhof Test")],
            weight: fontdb::Weight(400),
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        let found = db.query(&q).expect("a face");
        assert_eq!(own_weight_face(&db, "Weissenhof Test", found, 400), regular);
        assert_eq!(own_weight_face(&db, "Weissenhof Test", found, 700), bold);
        assert_eq!(own_weight_face(&db, "weissenhof test", bold, 400), regular);
        assert_eq!(
            postscript_weight("WeissenhofGrotesk-MediumItalic"),
            Some(500)
        );
        assert_eq!(postscript_weight("WeissenhofGrotesk-Italic"), Some(400));
        assert_eq!(postscript_weight("Arial"), None);
    }

    /// #3371: a private-use character missing from its face is not looked
    /// for in every installed font; other characters still are.
    #[test]
    fn private_use_characters_are_not_searched_in_every_font() {
        for c in ['\u{E000}', '\u{F041}', '\u{F8FF}', '\u{F0000}', '\u{10FFFD}'] {
            assert!(!searched_in_every_face(c), "{c:?}");
        }
        for c in ['a', '\u{0915}', '\u{D7FF}', '\u{F900}', '\u{1F600}'] {
            assert!(searched_in_every_face(c), "{c:?}");
        }
    }

    /// #5151: interface texts in Arabic for a toolkit that shapes each
    /// word itself: the words run from right to left, each word's letters
    /// stay in typed order, and Latin, digits and brackets as in
    /// [`seen_order`].
    #[test]
    fn arabic_words_are_seen_right_to_left_and_kept_whole() {
        // "إعدادات رقم الصفحة..." (Page number settings...).
        let a = "\u{625}\u{639}\u{62F}\u{627}\u{62F}\u{627}\u{62A}";
        let b = "\u{631}\u{642}\u{645}";
        let c = "\u{627}\u{644}\u{635}\u{641}\u{62D}\u{629}";
        let text = format!("{a} {b} {c}...");
        assert_eq!(
            seen_word_order(&text).as_deref(),
            Some(format!("...{c} {b} {a}").as_str())
        );
        assert_eq!(
            seen_word_order(&format!("{a} 2026 PDF")).as_deref(),
            Some(format!("PDF 2026 {a}").as_str())
        );
        assert_eq!(
            seen_word_order(&format!("{a} ({b})")).as_deref(),
            Some(format!("({b}) {a}").as_str())
        );
        assert_eq!(seen_word_order("Page number settings"), None);
    }

    /// d#2122: a Hebrew file name of two words reads right to left, the
    /// second word left of the first, with Latin and digits kept left to
    /// right inside it; a name without right-to-left letters is left alone.
    #[test]
    fn a_hebrew_name_is_seen_right_to_left() {
        // "שלום עולם": the first word (shin lamed vav mem) on the right.
        let name = "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD}";
        assert_eq!(
            seen_order(name).as_deref(),
            Some("\u{5DD}\u{5DC}\u{5D5}\u{5E2} \u{5DD}\u{5D5}\u{5DC}\u{5E9}")
        );
        // Digits and a Latin word keep their own order inside it.
        let mixed = "\u{5D0}\u{5D1} 2026 abc";
        assert_eq!(
            seen_order(mixed).as_deref(),
            Some("abc 2026 \u{5D1}\u{5D0}")
        );
        // Brackets turn round in right-to-left text.
        assert_eq!(
            seen_order("\u{5D0}(\u{5D1})").as_deref(),
            Some("(\u{5D1})\u{5D0}")
        );
        // A Latin name with one Hebrew word keeps its own order around it.
        assert_eq!(
            seen_order("logo \u{5D0}\u{5D1}.tdraw").as_deref(),
            Some("logo \u{5D1}\u{5D0}.tdraw")
        );
        assert_eq!(seen_order("plain name"), None);
    }

    #[test]
    fn a_name_in_another_language_shows_its_english_name() {
        use fontdb::Language as L;
        let names = vec![
            ("Mangal".to_string(), L::English_UnitedStates),
            (
                "\u{092e}\u{0902}\u{0917}\u{0932}".to_string(),
                L::Hindi_India,
            ),
        ];
        let hindi = "\u{092e}\u{0902}\u{0917}\u{0932}";
        assert_eq!(english_name(hindi, &names).as_deref(), Some("Mangal"));
        assert_eq!(english_name("Mangal", &names), None, "already English");
        // A Latin legacy name of a face filed under another family.
        let arial = vec![("Arial".to_string(), L::English_UnitedStates)];
        assert_eq!(english_name("Arial Narrow", &arial), None);
        // A legacy name in another script (a code page name, #860).
        assert_eq!(
            english_name("\u{30e1}\u{30a4}\u{30ea}\u{30aa}", &arial).as_deref(),
            Some("Arial")
        );
        // Only names in other languages: nothing to show.
        let only = vec![(hindi.to_string(), L::Hindi_India)];
        assert_eq!(english_name(hindi, &only), None);
        // Any English when there is no US English one.
        let uk = vec![
            ("Gill".to_string(), L::English_UnitedKingdom),
            ("Gill FR".to_string(), L::French_France),
        ];
        assert_eq!(english_name("Gill FR", &uk).as_deref(), Some("Gill"));
    }

    /// Lines of `text` broken to `chars` full-width cells (every glyph is
    /// 1 mm wide), as strings.
    fn cjk_lines(text: &str, chars: usize) -> Vec<String> {
        let glyphs: Vec<Glyph> = text
            .chars()
            .enumerate()
            .map(|(i, ch)| Glyph {
                path: Arc::new(BezPath::new()),
                advance: 1.0,
                x_offset: 0.0,
                y_offset: 0.0,
                shift_x: 0.0,
                ch,
                char_idx: i,
                char_end: i + 1,
                rtl: false,
                level: 0,
                span: 0,
                joins: false,
                hyphen_after: None,
                src: None,
                spacing: 0.0,
                kashida: 0,
                grow: 0.0,
            })
            .collect();
        let metrics = [Metrics::default()];
        let mut br = Breaker::new(&glyphs, false, &[], DEFAULT_TAB_STEP, &metrics, 0, 0);
        let mut out = Vec::new();
        while !br.done() {
            out.push(
                br.next(chars as f64 + 0.01, 0.0)
                    .glyphs
                    .iter()
                    .map(|g| g.ch)
                    .collect(),
            );
        }
        out
    }

    /// Chinese text breaks between its characters, but a comma, a full
    /// stop or a closing quote never starts a line and an opening quote
    /// never ends one: the character before goes down with it (#847).
    #[test]
    fn cjk_punctuation_never_starts_a_line() {
        // Free breaking: five per line.
        assert_eq!(
            cjk_lines("相师得此奇遇潜心修习", 5),
            vec!["相师得此奇", "遇潜心修习"]
        );
        // The comma would start the second line: 成 goes down with it.
        assert_eq!(
            cjk_lines("小有所成，乃出。几番", 4),
            vec!["小有所", "成，乃", "出。几番"]
        );
        for text in [
            "我半生说学尽在相术尤精于风水之相。这青云山乃是人间罕有灵地",
            "名曰“青云”。因无名古卷所载近于道家，他便做道人打扮，自号“青云子”",
            "日本語の文章です。「かぎ括弧」も、ちゃんと処理されます。ー",
        ] {
            for width in 3..9 {
                let lines = cjk_lines(text, width);
                assert_eq!(lines.concat(), text);
                for l in &lines {
                    assert!(l.chars().count() <= width, "{l} wider than {width}");
                }
                for pair in lines.windows(2) {
                    let first = pair[1].chars().next().unwrap_or(' ');
                    let last = pair[0].chars().next_back().unwrap_or(' ');
                    assert!(
                        !no_line_start(first),
                        "{:?} starts a line at {width}",
                        pair[1]
                    );
                    assert!(!no_line_end(last), "{:?} ends a line at {width}", pair[0]);
                }
            }
        }
        // Latin text keeps breaking at spaces only.
        assert_eq!(cjk_lines("ab cd", 3), vec!["ab", "cd"]);
    }

    /// The box of a text object comes from the box kept with its cached
    /// outline when the object is not turned or skewed, and is the same
    /// as the outline's own; a turned one still measures its outline
    /// (#802).
    #[test]
    fn text_bounds_come_from_the_cached_box_and_match_the_outline() {
        install();
        let Some(family) = fonts().families().into_iter().next() else {
            return;
        };
        let mut s = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(1),
            tracedraw_core::ShapeKind::Text {
                spans: vec![TextSpan::new("Long text, many letters", &family, 40.0)],
                origin: Point::new(12.0, 30.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            },
        );
        let near = |a: Rect, b: Rect| {
            (a.x0 - b.x0).abs() < 1e-6
                && (a.y0 - b.y0).abs() < 1e-6
                && (a.x1 - b.x1).abs() < 1e-6
                && (a.y1 - b.y1).abs() < 1e-6
        };
        for t in [
            Affine::IDENTITY,
            Affine::translate((5.0, -7.0)) * Affine::scale_non_uniform(2.0, 0.5),
            Affine::scale_non_uniform(-1.0, 1.0),
            Affine::rotate(0.3),
        ] {
            s.transform = t;
            let outline = s.page_path().bounding_box();
            assert!(
                near(s.bounds(), outline),
                "{t:?}: {:?} {outline:?}",
                s.bounds()
            );
        }
        // The box is kept with the outline.
        s.transform = Affine::IDENTITY;
        let tracedraw_core::ShapeKind::Text { spans, para, .. } = &s.kind else {
            unreachable!()
        };
        let req = TextRequest {
            spans,
            frame: None,
            align: Default::default(),
            para,
            on_path: None,
        };
        let kept = fonts().bounds_cached(&req).expect("a box");
        assert!(near(kept, fonts().outline_cached(&req).bounding_box()));
    }
    use tracedraw_core::geometry::Size;

    /// Hindi after a Latin word is shaped as Hindi: the run is cut where
    /// the script changes, the space and digits going with the run before
    /// them, so its half forms and conjuncts are made (#599). One script,
    /// plain ASCII and right-to-left text stay whole.
    #[test]
    fn text_is_shaped_one_script_at_a_time() {
        let t = "PDF में स्थिति 12.";
        let parts: Vec<&str> = script_runs(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(parts, ["PDF ", "में स्थिति 12."]);
        let t = "1. स्थिति and more";
        let parts: Vec<&str> = script_runs(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(parts, ["1. स्थिति ", "and more"]);
        for whole in ["स्थिति क्षमता", "plain text", "مرحبا PDF", "Ünïcödé"]
        {
            assert_eq!(script_runs(whole), vec![0..whole.len()], "{whole}");
        }
    }

    /// In right-to-left text the caret before each letter is at the
    /// letter's right end, the end of the text at its left, and each letter
    /// covers its own glyph (#629).
    #[test]
    fn right_to_left_carets_run_from_the_right() {
        if !has_fonts() {
            return;
        }
        let l = fonts().layout(&TextRequest {
            spans: &[span("\u{645}\u{631}\u{62D}\u{628}\u{627}")],
            frame: None,
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        });
        if l.glyphs == 0 {
            return;
        }
        let line = &l.lines[0];
        assert_eq!(line.edges.len(), 6);
        assert!(
            line.edges.windows(2).all(|w| w[1] < w[0]),
            "{:?}",
            line.edges
        );
        let right = l.path.bounding_box().x1;
        assert!(line.edges[0] >= right - 0.5, "{:?} {right}", line.edges);
        assert!(line.edges[5].abs() < 1e-6, "{:?}", line.edges);
        for i in 0..5 {
            assert!((line.starts[i] - line.edges[i + 1]).abs() < 1e-9);
            assert!((line.ends[i] - line.edges[i]).abs() < 1e-9);
        }
        // Left-to-right text as before.
        let l = fonts().layout(&TextRequest {
            spans: &[span("abc")],
            frame: None,
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        });
        let line = &l.lines[0];
        assert!(
            line.edges.windows(2).all(|w| w[1] > w[0]),
            "{:?}",
            line.edges
        );
        assert_eq!(line.starts[..], line.edges[..3]);
        assert_eq!(line.ends[..], line.edges[1..]);
    }

    /// #3216: a justified paragraph running right to left sets its last
    /// line from the right edge, as a left-to-right one sets it from the
    /// left; set so, or by its Hebrew letters.
    #[test]
    fn a_justified_right_to_left_paragraph_ends_at_the_right() {
        if !has_fonts() {
            return;
        }
        use tracedraw_core::TextDirection;
        let width = 40.0;
        let lay = |text: &str, para: &ParagraphStyle| {
            fonts().layout(&TextRequest {
                spans: &[span(text)],
                frame: Some(Size::new(width, 100.0)),
                align: TextAlign::Justify,
                para,
                on_path: None,
            })
        };
        let words = "ab cd ef gh ij kl mn op qr st uv wx yz ab cd";
        let ltr = ParagraphStyle::default();
        let rtl = ParagraphStyle {
            direction: TextDirection::RightToLeft,
            ..ParagraphStyle::default()
        };
        let span_of = |l: &LineBox| {
            let lo = l.edges.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = l.edges.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lo, hi)
        };
        let l = lay(words, &ltr);
        if l.glyphs == 0 || l.lines.len() < 2 {
            return;
        }
        let (lo, hi) = span_of(l.lines.last().unwrap());
        assert!(lo.abs() < 1e-6 && hi < width - 1.0, "{lo} {hi}");
        let r = lay(words, &rtl);
        let (lo, hi) = span_of(r.lines.last().unwrap());
        assert!((hi - width).abs() < 1e-3 && lo > 1.0, "{lo} {hi}");
        // Hebrew letters make the paragraph right to left by themselves.
        let hebrew = "\u{5D0}\u{5D1} \u{5D2}\u{5D3} ".repeat(8);
        let h = lay(&hebrew, &ltr);
        if h.lines.len() > 1 {
            let (lo, hi) = span_of(h.lines.last().unwrap());
            assert!((hi - width).abs() < 1e-3 && lo > 1.0, "{lo} {hi}");
        }
    }

    /// A paragraph set to run right to left (#2670): Latin letters keep
    /// their order, the full stop goes to the left end, a right-to-left
    /// word after them to their left, and the indents change
    /// sides (the first line's going to the right).
    #[test]
    fn a_right_to_left_paragraph_runs_from_the_right() {
        if !has_fonts() {
            return;
        }
        use tracedraw_core::TextDirection;
        let lay = |text: &str, para: &ParagraphStyle| {
            fonts().layout(&TextRequest {
                spans: &[span(text)],
                frame: Some(Size::new(100.0, 50.0)),
                align: TextAlign::Right,
                para,
                on_path: None,
            })
        };
        let ltr = ParagraphStyle::default();
        let rtl = ParagraphStyle {
            direction: TextDirection::RightToLeft,
            ..ParagraphStyle::default()
        };
        let l = lay("abc.", &ltr);
        if l.glyphs == 0 {
            return;
        }
        let s = &l.lines[0].starts;
        assert!(s[0] < s[1] && s[1] < s[2] && s[2] < s[3], "{s:?}");
        let r = lay("abc.", &rtl);
        let s = &r.lines[0].starts;
        assert!(s[0] < s[1] && s[1] < s[2], "letters keep their order {s:?}");
        assert!(s[3] < s[0], "the full stop goes left {s:?}");
        // Latin words stay in their order between themselves, as the
        // bidirectional algorithm has them; a Hebrew word after them goes
        // to their left.
        let r = lay("ab cd \u{5D0}\u{5D1}", &rtl);
        let s = &r.lines[0].starts;
        assert!(s[0] < s[3], "{s:?}");
        assert!(s[6] < s[0], "{s:?}");
        // Indents: the left one is kept at the right edge, the first
        // line's indent too.
        let ind = ParagraphStyle {
            left_indent: 10.0,
            first_line_indent: 5.0,
            ..rtl.clone()
        };
        let r = lay("abc", &ind);
        let right = r.lines[0].ends.iter().copied().fold(f64::MIN, f64::max);
        assert!(right <= 85.0 + 1e-6 && right > 80.0, "{right}");
        let back = ParagraphStyle {
            direction: TextDirection::LeftToRight,
            ..ind.clone()
        };
        let l = lay("abc", &back);
        let right = l.lines[0].ends.iter().copied().fold(f64::MIN, f64::max);
        assert!((right - 100.0).abs() < 1.0, "{right}");
        // Arabic text in a right-to-left paragraph reads as before.
        let ar = "\u{645}\u{631}\u{62D}\u{628}\u{627}";
        let a = lay(ar, &ltr);
        let b = lay(ar, &rtl);
        assert_eq!(a.lines[0].starts, b.lines[0].starts);
    }

    /// Text put inside a speech balloon keeps its lines in the balloon's
    /// body: the first line just the inset below the top, no line in the
    /// narrow tail, no word cut letter by letter to fill it (discussion
    /// #5749).
    #[test]
    fn text_inside_a_balloon_stays_out_of_its_tail() {
        if !has_fonts() {
            return;
        }
        // Body 70 x 32 mm from the frame's top, a tail 10 mm below it.
        let mut balloon = BezPath::new();
        balloon.move_to((0.0, 0.0));
        balloon.line_to((70.0, 0.0));
        balloon.line_to((70.0, -32.0));
        balloon.line_to((36.0, -32.0));
        balloon.line_to((30.0, -42.0));
        balloon.line_to((28.0, -32.0));
        balloon.line_to((0.0, -32.0));
        balloon.close_path();
        let region = WrapRegion::inside_path(&balloon, 1.0).expect("region");
        let mut para = ParagraphStyle::default();
        para.flow = tracedraw_core::text_flow::FrameFlow::new(vec![region], None);
        let text = "WE SHOULD USE MORE EFFICIENT MEASURES IN USER ACCOUNTS \
                    AND LESS ADVERTISING EVERYWHERE PLEASE";
        let mut big = span(text);
        big.size_pt = 16.0;
        let lay = fonts().layout(&TextRequest {
            spans: &[big],
            frame: Some(Size::new(70.0, 42.0)),
            align: TextAlign::Center,
            para: &para,
            on_path: None,
        });
        if lay.glyphs == 0 {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let first = &lay.lines[0];
        assert!(
            first.baseline + first.ascent > -1.6,
            "first line top {}",
            first.baseline + first.ascent
        );
        for l in &lay.lines {
            if l.start_char >= l.end_char {
                continue;
            }
            assert!(
                l.baseline - l.descent >= -33.0 - 1e-6,
                "a line in the tail: {} {}",
                l.baseline,
                l.descent
            );
            let before = l.start_char.checked_sub(1).and_then(|i| chars.get(i));
            assert!(
                before.is_none_or(|c| *c == ' '),
                "a word cut at {}: {:?}",
                l.start_char,
                chars.get(l.start_char..l.end_char.min(chars.len()))
            );
        }
    }

    /// A word breaks after its hyphen and at a soft hyphen, the soft one
    /// drawing a hyphen at the end of its line, with hyphenation off
    /// (discussion #5749: "EFFICIENT ANTI-" over "ADBLOCK", "SER-" over
    /// "VICE" in a .cdr's speech balloons).
    #[test]
    fn words_break_after_their_hyphens_and_at_soft_hyphens() {
        if !has_fonts() {
            return;
        }
        let para = ParagraphStyle::default();
        let lay = |text: &str, width: f64| {
            fonts().layout(&TextRequest {
                spans: &[span(text)],
                frame: Some(Size::new(width, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        let wide = lay("WE ANTI-ADBLOCK", 500.0);
        if wide.glyphs == 0 {
            return;
        }
        let w = |t: &str| lay(t, 500.0).path.bounding_box().width();
        // Room for "WE ANTI-" but not the whole word.
        let room = (w("WE ANTI-") + w("WE ANTI-ADBLOCK")) / 2.0;
        let hard = lay("WE ANTI-ADBLOCK", room);
        let starts: Vec<usize> = hard.lines.iter().map(|l| l.start_char).collect();
        assert_eq!(starts, vec![0, 8], "breaks after the hyphen");
        // A hyphen before a digit is a minus or a range: it holds.
        let nums = lay("WE 2024-2025", (w("WE 2024-") + w("WE 2024-2025")) / 2.0);
        let starts: Vec<usize> = nums.lines.iter().map(|l| l.start_char).collect();
        assert_eq!(starts, vec![0, 3]);
        // A soft hyphen breaks too, and draws a hyphen only there.
        let soft = lay("WE SER\u{AD}VICES", room.min(w("WE SERVICES") - 0.5));
        let starts: Vec<usize> = soft.lines.iter().map(|l| l.start_char).collect();
        assert_eq!(starts, vec![0, 7], "breaks at the soft hyphen");
        let one = lay("WE SER\u{AD}VICES", 500.0);
        assert_eq!(one.lines.len(), 1);
        assert!(
            (one.path.bounding_box().width() - w("WE SERVICES")).abs() < 0.05,
            "no hyphen drawn inside a line: {} {}",
            one.path.bounding_box().width(),
            w("WE SERVICES")
        );
        let first = soft.lines[0].end_char;
        assert!(first >= 6, "{first}");
        assert!(
            soft.path.bounding_box().width() > w("WE SER") + 0.3,
            "a hyphen at the end of the line: {} {}",
            soft.path.bounding_box().width(),
            w("WE SER")
        );
    }

    /// Shift+Enter puts a line break (U+2028) in the paragraph: the line
    /// ends there and the next one starts under it, with no first-line
    /// indent and no space before, and nothing is drawn for the break
    /// itself (it showed as an empty box, d#2238).
    #[test]
    fn a_line_break_inside_a_paragraph_starts_a_new_line() {
        if !has_fonts() {
            return;
        }
        let para = ParagraphStyle {
            first_line_indent: 5.0,
            space_before: 4.0,
            ..ParagraphStyle::default()
        };
        let lay = |text: &str, frame: Option<Size>| {
            fonts().layout(&TextRequest {
                spans: &[span(text)],
                frame,
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        let frame = Some(Size::new(100.0, 50.0));
        let one = lay("ab", frame);
        if one.glyphs == 0 {
            return;
        }
        let two = lay("ab\u{2028}cd", frame);
        assert_eq!(two.lines.len(), 2, "two lines");
        assert_eq!(
            two.lines[1].start_char, 3,
            "the second starts after the break"
        );
        let w = |l: &TextLayout| l.path.bounding_box().width();
        let first_line = lay("ab\u{2028}", frame);
        assert!((w(&first_line) - w(&one)).abs() < 1e-6, "no box drawn");
        // The second line is the paragraph's: no first-line indent, and
        // one line step below the first, with no space before.
        let (x0, y0) = two.baselines[0];
        let (x1, y1) = two.baselines[1];
        assert!(x1 < x0 - 4.0, "{x0} {x1}");
        let paras = lay("ab\ncd", frame);
        let step_para = paras.baselines[0].1 - paras.baselines[1].1;
        assert!((y0 - y1) < step_para - 1.0, "{} {}", y0 - y1, step_para);
        // A break at the end leaves an empty line to type on.
        assert_eq!(first_line.lines.len(), 2);
        assert_eq!(first_line.lines[1].start_char, 3);
        // Artistic text breaks there too.
        let art = lay("ab\u{2028}cd", None);
        assert_eq!(art.lines.len(), 2);
        assert_eq!(art.lines[1].start_char, 3);
        assert!(art.baselines[1].1 < art.baselines[0].1, "under the first");
        // An artistic text ending with a break: the empty line after it
        // starts after the break, and the line before it keeps its own
        // characters (#6969: it started at the paragraph's start, so the
        // caret on the line before was drawn on the empty one).
        for text in ["ab\ncd\u{2028}", "ab\u{2028}cd\u{2028}"] {
            let art = lay(text, None);
            let lines: Vec<(usize, usize)> = art.lines.iter().map(|l| (l.start_char, l.end_char)).collect();
            assert_eq!(lines.len(), 3, "{text:?} {lines:?}");
            assert_eq!(lines[1].0, 3, "{text:?} {lines:?}");
            assert!(lines[1].1 >= 5, "{text:?} {lines:?}");
            assert_eq!(lines[2].0, 6, "{text:?} {lines:?}");
        }
    }

    /// Text mixing directions is cut into runs of one level, in text
    /// order; the first strong letter sets the text's own direction, and
    /// text with no right-to-left letter is not analysed (#628).
    #[test]
    fn mixed_text_is_cut_into_runs_of_one_direction() {
        let runs = |t: &str| -> Vec<(String, u8)> {
            bidi_runs(t, false)
                .unwrap_or_default()
                .into_iter()
                .map(|(r, l)| (t[r].to_string(), l))
                .collect()
        };
        assert!(bidi_runs("plain text", false).is_none());
        let ar = "\u{645}\u{631}\u{62D}\u{628}\u{627}";
        assert_eq!(runs(ar), [(ar.into(), 1)]);
        assert_eq!(
            runs(&format!("Asasa {ar}")),
            [("Asasa ".into(), 0), (ar.into(), 1)]
        );
        // Right to left first: the Latin word one level up.
        assert_eq!(
            runs(&format!("{ar} Asasa")),
            [(format!("{ar} "), 1), ("Asasa".into(), 2)]
        );
        // Digits inside right-to-left text read left to right.
        assert_eq!(
            runs(&format!("{ar} 123")),
            [(format!("{ar} "), 1), ("123".into(), 2)]
        );
        // Scripts of the planes above too (Adlam).
        assert_eq!(
            runs("\u{1E900}\u{1E901}"),
            [("\u{1E900}\u{1E901}".into(), 1)]
        );
    }

    /// Paragraph text mixing directions breaks in text order: "Hi مرحبا
    /// بك" in a frame too narrow for it puts the first Arabic word on the
    /// first line, right of "Hi", and the second on the next; a frame
    /// holding one line keeps text up to the word that flows on (#628).
    #[test]
    fn mixed_paragraph_text_breaks_in_text_order() {
        if !has_fonts() {
            return;
        }
        let t = "Hi \u{645}\u{631}\u{62D}\u{628}\u{627} \u{628}\u{643}";
        let lay = |frame: Option<Size>| {
            fonts().layout(&TextRequest {
                spans: &[span(t)],
                frame,
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            })
        };
        let whole = lay(None);
        if whole.glyphs == 0 {
            return;
        }
        let l = &whole.lines[0];
        let (w0, w1) = l.x_range();
        // Room for "Hi مرحبا " and a little more, not for "بك".
        let first: f64 = (0..9).map(|i| l.ends[i] - l.starts[i]).sum();
        let width = first + (w1 - w0 - first) * 0.3;
        let wrapped = lay(Some(Size::new(width, 100.0)));
        assert_eq!(wrapped.lines.len(), 2, "{width}");
        let (a, b) = (&wrapped.lines[0], &wrapped.lines[1]);
        assert_eq!((a.start_char, b.start_char, b.end_char), (0, 9, 11));
        // "Hi " left to right, the first word right to left right of it.
        assert!(a.starts[3..8].windows(2).all(|w| w[1] < w[0]), "{a:?}");
        assert!(
            a.starts[3..8].iter().all(|x| *x >= a.ends[2] - 1e-6),
            "{a:?}"
        );
        // The caret after "Hi " and the end of each line where it reads.
        assert!(b.starts[1] < b.starts[0], "{b:?}");
        // One line high: the frame keeps the text up to "بك".
        let lh = a.ascent + a.descent;
        let one = lay(Some(Size::new(width, lh * 1.2)));
        assert!(one.overflow);
        assert_eq!(one.fitted_chars, 9);
    }

    /// Glyphs in text order are seen with every right-to-left stretch
    /// turned round, numbers inside one kept left to right, and spaces at
    /// a line's end at the line's own level.
    #[test]
    fn lines_are_seen_in_bidi_order() {
        let g = |level: u8, ch: char| Glyph {
            path: Arc::new(BezPath::new()),
            advance: 1.0,
            x_offset: 0.0,
            y_offset: 0.0,
            shift_x: 0.0,
            ch,
            char_idx: 0,
            char_end: 1,
            rtl: level % 2 == 1,
            level,
            span: 0,
            hyphen_after: None,
            src: None,
            spacing: 0.0,
            kashida: 0,
            grow: 0.0,
            joins: false,
        };
        let order = |v: &[(u8, char)]| {
            let glyphs: Vec<Glyph> = v.iter().map(|(l, c)| g(*l, *c)).collect();
            display_order(&glyphs)
        };
        assert_eq!(order(&[(0, 'a'), (0, 'b')]), None);
        assert_eq!(
            order(&[(0, 'a'), (0, ' '), (1, 'x'), (1, 'y')]),
            Some(vec![0, 1, 3, 2])
        );
        // Right to left with a number: the number reads left to right.
        assert_eq!(
            order(&[(1, 'x'), (1, ' '), (2, '1'), (2, '2')]),
            Some(vec![2, 3, 1, 0])
        );
        // A space ending the line goes to the line's level.
        assert_eq!(
            order(&[(0, 'a'), (1, 'x'), (1, 'y'), (1, ' ')]),
            Some(vec![0, 2, 1, 3])
        );
    }

    /// A right-to-left word typed after a left-to-right one is shaped and
    /// laid out right to left, to the right of it: its first letter at its
    /// right end, as on its own; and the other way round (#628).
    #[test]
    fn mixed_directions_lay_each_run_its_own_way() {
        if !has_fonts() {
            return;
        }
        let lay = |t: &str| {
            fonts().layout(&TextRequest {
                spans: &[span(t)],
                frame: None,
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            })
        };
        let ar = "\u{645}\u{631}\u{62D}\u{628}\u{627}";
        let alone = lay(ar);
        if alone.glyphs == 0 {
            return;
        }
        let word = alone.lines[0].x_range();
        let mixed = lay(&format!("Asasa {ar}"));
        let line = &mixed.lines[0];
        // "Asasa " left to right from 0, then the Arabic word.
        assert!(
            line.edges[..7].windows(2).take(5).all(|w| w[1] > w[0]),
            "{:?}",
            line.edges
        );
        let start = line.ends[5];
        assert!(
            (line.edges[6] - (start + word.1 - word.0)).abs() < 1e-6,
            "{:?}",
            line.edges
        );
        assert!(
            line.edges[6..].windows(2).all(|w| w[1] < w[0]),
            "{:?}",
            line.edges
        );
        assert!((line.edges[11] - start).abs() < 1e-6, "{:?}", line.edges);
        // Each letter where it is on its own, moved by the Latin word.
        for i in 0..5 {
            let shifted = alone.lines[0].starts[i] + start;
            assert!((line.starts[6 + i] - shifted).abs() < 1e-6, "{i}");
        }
        // Right to left first: the Latin word at the left, the Arabic to
        // its right, the caret before the Latin word at its left.
        let other = lay(&format!("{ar} Asasa"));
        let line = &other.lines[0];
        assert!(line.edges[0] > line.edges[5], "{:?}", line.edges);
        assert!(line.edges[6].abs() < 1e-6, "{:?}", line.edges);
        assert!(line.starts[5] >= line.ends[10] - 1e-6, "{:?}", line);
    }

    /// A number, quote mark or bracket in a span of its own (another font
    /// or colour) between Arabic-script words sits where it sits when the
    /// text is one span: the direction comes from the whole paragraph, not
    /// from the span alone, which put "1802" and "«" on the wrong side of
    /// the words (#5249).
    #[test]
    fn a_number_or_quote_in_its_own_span_keeps_its_place_among_rtl_words() {
        if !has_fonts() {
            return;
        }
        let ar = "\u{645}\u{631}\u{62D}\u{628}\u{627}";
        for mid in ["1802", "\u{ab}", "(12)"] {
            // The middle span in another size, so it is shaped on its own.
            let spans = [
                span(&format!("{ar} ")),
                TextSpan {
                    size_pt: span("").size_pt * 1.5,
                    ..span(mid)
                },
                span(&format!(" {ar}")),
            ];
            let out = fonts().layout(&TextRequest {
                spans: &spans,
                frame: None,
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            });
            if out.glyphs == 0 {
                return;
            }
            let line = &out.lines[0];
            let n = mid.chars().count();
            let span_of = |r: std::ops::Range<usize>| {
                let xs = &line.starts[r];
                (
                    xs.iter().copied().fold(f64::MAX, f64::min),
                    xs.iter().copied().fold(f64::MIN, f64::max),
                )
            };
            // Read from the right: the first word, then the middle, then
            // the second word at the left.
            let first = span_of(0..5);
            let middle = span_of(6..6 + n);
            let second = span_of(7 + n..12 + n);
            assert!(
                first.0 > middle.1 && middle.0 > second.1,
                "{mid}: {first:?} {middle:?} {second:?} {:?}",
                line.starts
            );
        }
    }

    /// #4907: an empty line takes the size of its own newline's span,
    /// not that of the text before it.
    #[test]
    fn empty_line_takes_its_own_size() {
        if !has_fonts() {
            return;
        }
        let sized = |t: &str, pt: f64| TextSpan {
            size_pt: pt,
            ..span(t)
        };
        let lay = |mid: f64| {
            fonts().layout(&TextRequest {
                spans: &[sized("ab\n", 40.0), sized("\n", mid), sized("cd", 40.0)],
                frame: Some(Size::new(200.0, 200.0)),
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            })
        };
        let small = lay(8.0);
        let big = lay(40.0);
        if small.glyphs == 0 {
            return;
        }
        assert_eq!(small.baselines.len(), 3);
        let gap = |l: &TextLayout| l.baselines[0].1 - l.baselines[2].1;
        assert!(
            gap(&small) < gap(&big) - 5.0,
            "small empty line {} vs big {}",
            gap(&small),
            gap(&big)
        );
        // A frame-less (artistic) text too.
        let art = |mid: f64| {
            fonts().layout(&TextRequest {
                spans: &[sized("ab\n", 40.0), sized("\n", mid), sized("cd", 40.0)],
                frame: None,
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            })
        };
        assert!(gap(&art(8.0)) < gap(&art(40.0)) - 5.0);
        // An empty last line takes the empty span ending the text.
        let last = |pt: f64| {
            fonts().layout(&TextRequest {
                spans: &[sized("ab\n", 40.0), sized("", pt)],
                frame: Some(Size::new(200.0, 200.0)),
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            })
        };
        let step = |l: &TextLayout| l.baselines[0].1 - l.baselines[1].1;
        assert!(step(&last(8.0)) < step(&last(40.0)) - 5.0);
    }

    fn span(text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            font_family: "DejaVu Sans".into(),
            size_pt: 12.0,
            bold: false,
            italic: false,
            tracking_pct: 0.0,
            baseline_shift_pt: 0.0,
            offset_x_pct: 0.0,
            width_pct: 100.0,
            angle_deg: 0.0,
            underline: LineStyle::None,
            underline_adjust: None,
            strikethrough: LineStyle::None,
            all_caps: false,
            enclosed: false,
            overprint_fill: None,
            overprint_outline: None,
            fill: None,
            background: None,
            outline: None,
            layout_only: false,
            features: Vec::new(),
            position: tracedraw_core::TextPosition::Normal,
            variations: Vec::new(),
            paragraph: None,
        }
    }

    fn has_fonts() -> bool {
        !fonts().families().is_empty()
    }

    /// #4172: the text drawn and the caret's layout of it are laid out
    /// once: the outline's layout is kept, asked for again it is the
    /// same one, and any change to the text makes a new one.
    #[test]
    fn the_outline_and_the_caret_share_one_layout() {
        let f = fonts();
        let para = ParagraphStyle::default();
        let spans = [span("shared layout 4172")];
        let req = TextRequest {
            spans: &spans,
            frame: Some(tracedraw_core::geometry::Size::new(40.0, 30.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        f.outline_cached(&req);
        assert!(f.is_laid(&req), "the outline's layout is kept");
        let a = f.layout_shared(&req);
        let b = f.layout_shared(&req);
        assert!(Arc::ptr_eq(&a, &b), "asked again: the same layout");
        assert_eq!(a.fitted_chars, f.layout(&req).fitted_chars);
        let typed = [span("shared layout 41723")];
        let c = f.layout_shared(&TextRequest {
            spans: &typed,
            ..req
        });
        assert!(!Arc::ptr_eq(&a, &c), "a letter more: laid out anew");
    }

    /// Four threads asking at once for the same text nobody laid out
    /// yet share one layout (#6082: each made its own).
    #[test]
    fn concurrent_first_requests_share_one_layout() {
        let f = fonts();
        let para = ParagraphStyle::default();
        let spans = [span("four at once 6082 four at once 6082 four at once")];
        let frame = Some(tracedraw_core::geometry::Size::new(25.0, 60.0));
        let req = TextRequest {
            spans: &spans,
            frame,
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        assert!(!f.is_laid(&req));
        let start = std::sync::Barrier::new(4);
        let got: Vec<Arc<TextLayout>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        f.layout_shared(&TextRequest {
                            spans: &spans,
                            frame,
                            align: TextAlign::Left,
                            para: &para,
                            on_path: None,
                        })
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().expect("thread")).collect()
        });
        assert!(got.iter().all(|l| Arc::ptr_eq(l, &got[0])));
        assert!(Arc::ptr_eq(&got[0], &f.layout_shared(&req)));
    }

    /// The lines the core asks for (character backgrounds, the caret's
    /// line) come from the shared layout, not a new one each time
    /// (#6065), and are its lines.
    #[test]
    fn the_lines_asked_for_come_from_the_shared_layout() {
        install();
        let f = fonts();
        let para = ParagraphStyle::default();
        let spans = [span("lines from the shared layout 6065")];
        let req = TextRequest {
            spans: &spans,
            frame: Some(tracedraw_core::geometry::Size::new(30.0, 40.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        assert!(!f.is_laid(&req));
        let lines = tracedraw_core::document::text_outline::lines(&req).expect("lines");
        assert!(f.is_laid(&req), "the lines' layout is kept");
        let shared = f.layout_shared(&req);
        let want: Vec<_> = shared
            .lines
            .iter()
            .filter(|l| l.start_char < shared.fitted_chars || shared.fitted_chars == 0)
            .collect();
        assert_eq!(lines.len(), want.len());
        for (got, want) in lines.iter().zip(want) {
            assert_eq!((got.start_char, got.end_char), (want.start_char, want.end_char));
            assert_eq!(got.baseline, want.baseline);
            assert_eq!(got.edges, want.edges);
        }
    }

    #[test]
    fn shapes_some_text_if_any_font_exists() {
        let f = fonts();
        let layout = f.outline(&[span("Ab")]);
        if !has_fonts() {
            assert_eq!(layout.glyphs, 0);
        } else {
            assert_eq!(layout.glyphs, 2);
            assert!(layout.bounds.width() > 1.0);
            assert!(!layout.path.elements().is_empty());
        }
    }

    #[test]
    fn shifted_and_rotated_characters_leave_the_others_in_place() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let plain = f.outline(&[span("AB")]);
        let b_box = |l: &TextLayout| {
            // The second glyph's outline: the path after the first glyph's
            // subpaths, found by its x position.
            l.path.bounding_box()
        };
        let mut a = span("A");
        a.offset_x_pct = 50.0;
        let shifted = f.outline(&[a.clone(), span("B")]);
        // A moved right by half the size; B did not move, so the whole
        // outline grows on the left side only by what A covers.
        let size = 12.0 * PT_MM;
        assert!((shifted.path.bounding_box().x0 - (b_box(&plain).x0 + 0.5 * size)).abs() < 1e-6);
        assert!((shifted.path.bounding_box().x1 - b_box(&plain).x1).abs() < 1e-6);
        assert_eq!(shifted.lines[0].edges, plain.lines[0].edges);
        // Turning A a quarter turn about its origin puts it left of x = 0.
        let mut a = span("A");
        a.angle_deg = 90.0;
        let turned = f.outline(&[a, span("B")]);
        assert!(turned.path.bounding_box().x0 < -1.0);
    }

    /// Spaces typed at the end of a line of paragraph text move the
    /// caret a space each, though they take no room in the line's
    /// alignment (#4014); in centred text the letters stay centred.
    #[test]
    fn spaces_ending_a_paragraph_line_move_the_caret() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        for align in [TextAlign::Left, TextAlign::Center] {
            let lay = |text: &str| {
                f.layout(&TextRequest {
                    spans: &[span(text)],
                    frame: Some(Size::new(100.0, 40.0)),
                    align,
                    para: &ParagraphStyle::default(),
                    on_path: None,
                })
            };
            let bare = lay("ab");
            let spaced = lay("ab   ");
            let x = |l: &TextLayout, i: usize| l.caret(i).expect("caret").0;
            assert!((x(&spaced, 2) - x(&bare, 2)).abs() < 1e-6, "{align:?}");
            assert!(x(&spaced, 3) > x(&spaced, 2) + 0.1, "{align:?}");
            assert!(x(&spaced, 4) > x(&spaced, 3) + 0.1, "{align:?}");
            assert!(x(&spaced, 5) > x(&spaced, 4) + 0.1, "{align:?}");
            // The letters themselves sit where they did without the spaces.
            assert_eq!(spaced.lines[0].starts[..2], bare.lines[0].starts[..2]);
        }
    }

    /// #6930: a space typed after a Hebrew word in paragraph text moves
    /// the caret a space to the left at once, the word staying put; the
    /// last letter took the space in and the caret stood by it.
    #[test]
    fn a_space_after_a_hebrew_word_moves_the_caret_left() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            let lay = |text: &str| {
                f.layout(&TextRequest {
                    spans: &[span(text)],
                    frame: Some(Size::new(100.0, 40.0)),
                    align,
                    para: &ParagraphStyle::default(),
                    on_path: None,
                })
            };
            let word = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";
            let bare = lay(word);
            let spaced = lay(&format!("{word}  "));
            let x = |l: &TextLayout, i: usize| l.caret(i).expect("caret").0;
            assert!((x(&spaced, 4) - x(&bare, 4)).abs() < 1e-6, "{align:?}");
            assert!(x(&spaced, 5) < x(&spaced, 4) - 0.1, "{align:?}");
            assert!(x(&spaced, 6) < x(&spaced, 5) - 0.1, "{align:?}");
            assert_eq!(spaced.lines[0].starts[..4], bare.lines[0].starts[..4]);
        }
    }

    /// Character width (#2190): at 50 % the letters and their advances
    /// are half as wide, their height as before; at 200 % twice as wide.
    /// The exact glyphs (exports) carry the same width.
    #[test]
    fn character_width_scales_letters_and_advances() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let at = |w: f64| {
            let mut s = span("Hamburg");
            s.width_pct = w;
            f.outline(&[s])
        };
        let (plain, narrow, wide) = (at(100.0), at(50.0), at(200.0));
        let width = |l: &TextLayout| *l.lines[0].edges.last().expect("edges");
        assert!((width(&narrow) - width(&plain) / 2.0).abs() < 1e-6);
        assert!((width(&wide) - width(&plain) * 2.0).abs() < 1e-6);
        let (pb, nb) = (plain.path.bounding_box(), narrow.path.bounding_box());
        assert!(
            (nb.width() - pb.width() / 2.0).abs() < 1e-6,
            "{nb:?} {pb:?}"
        );
        assert!((nb.height() - pb.height()).abs() < 1e-6);
        // The glyphs as the fonts draw them match the outline.
        let mut s = span("H");
        s.width_pct = 50.0;
        let req = TextRequest {
            spans: &[s],
            frame: None,
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        };
        let g = f.glyph_layout(&req);
        let outline = f.layout(&req).path.bounding_box();
        let exact = g
            .glyphs
            .iter()
            .map(|gl| gl.transform.determinant())
            .next()
            .expect("a glyph");
        let mut full = span("H");
        full.width_pct = 100.0;
        let g_full = f.glyph_layout(&TextRequest {
            spans: &[full],
            ..req
        });
        let exact_full = g_full.glyphs[0].transform.determinant();
        assert!((exact / exact_full - 0.5).abs() < 1e-9);
        assert!(outline.width() > 0.0);
    }

    /// Columns of their own widths (#2192): the lines of each column
    /// start at its own left edge and keep to its width; right to left,
    /// the text starts in the right-hand column.
    #[test]
    fn uneven_columns_take_their_own_widths_and_order() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let text = "word ".repeat(400);
        let lay = |para: &ParagraphStyle| {
            f.layout(&TextRequest {
                spans: &[span(&text)],
                frame: Some(Size::new(100.0, 40.0)),
                align: TextAlign::Left,
                para,
                on_path: None,
            })
        };
        let uneven = ParagraphStyle {
            columns: 2,
            column_widths: vec![70.0, 20.0],
            column_gutters: vec![10.0],
            ..Default::default()
        };
        let l = lay(&uneven);
        let starts: Vec<f64> = l.lines.iter().map(|b| b.edges[0]).collect();
        let ends: Vec<f64> = l
            .lines
            .iter()
            .map(|b| *b.edges.last().expect("edge"))
            .collect();
        let first_col: Vec<usize> = (0..starts.len()).filter(|&i| starts[i] < 1.0).collect();
        let second_col: Vec<usize> = (0..starts.len()).filter(|&i| starts[i] > 79.0).collect();
        assert!(
            !first_col.is_empty() && !second_col.is_empty(),
            "{starts:?}"
        );
        assert_eq!(
            first_col.len() + second_col.len(),
            starts.len(),
            "{starts:?}"
        );
        assert!(
            first_col.iter().all(|&i| ends[i] <= 70.0 + 1e-6),
            "{ends:?}"
        );
        // The narrow column holds narrow lines.
        assert!(second_col
            .iter()
            .all(|&i| ends[i] <= 100.0 + 1e-6 && ends[i] - starts[i] <= 20.0 + 1e-6));
        // Right to left: the first line is in the right-hand column.
        let rtl = lay(&ParagraphStyle {
            columns: 2,
            gutter: 10.0,
            columns_right_to_left: true,
            ..Default::default()
        });
        assert!(
            (rtl.lines[0].edges[0] - 55.0).abs() < 1e-6,
            "{:?}",
            rtl.lines[0].edges[0]
        );
        let last = rtl.lines.last().expect("line");
        assert!(last.edges[0] < 1.0, "{:?}", last.edges[0]);
    }

    /// Numbered bullets (#1443): each paragraph shows its number with the
    /// suffix in place of the symbol, counting from the start set; with
    /// the hanging indent off, the second line of a paragraph goes back
    /// under the bullet.
    #[test]
    fn numbered_bullets_count_the_paragraphs() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let lay = |text: &str, para: &ParagraphStyle| {
            f.layout(&TextRequest {
                spans: &[span(text)],
                frame: Some(Size::new(60.0, 200.0)),
                align: TextAlign::Left,
                para,
                on_path: None,
            })
        };
        let symbols = ParagraphStyle {
            bullets: true,
            ..Default::default()
        };
        let mut numbers = symbols.clone();
        numbers.bullet.numbering = tracedraw_core::Numbering::Arabic;
        numbers.bullet.start = 9;
        // a, b, c: one glyph bullet each, or "9.", "10." and "11.".
        let drawn = |para: &ParagraphStyle| {
            f.glyph_layout(&TextRequest {
                spans: &[span("a\nb\nc")],
                frame: Some(Size::new(60.0, 200.0)),
                align: TextAlign::Left,
                para,
                on_path: None,
            })
            .glyphs
            .len()
        };
        let plain = drawn(&symbols);
        let counted = drawn(&numbers);
        assert_eq!(plain, 6);
        assert_eq!(counted, 3 + 2 + 3 + 3);
        // The bullet's distance from the frame moves the text along.
        let mut off = symbols.clone();
        off.bullet.offset = 4.0;
        let x = |l: &TextLayout| l.lines[0].edges[0];
        assert!((x(&lay("a", &off)) - x(&lay("a", &symbols)) - 4.0).abs() < 1e-6);
        // Hanging off: the second line starts at the left indent.
        let long = "word ".repeat(40);
        let hang = lay(&long, &symbols);
        let mut flat = symbols.clone();
        flat.bullet.no_hanging = true;
        let back = lay(&long, &flat);
        assert!((hang.lines[1].edges[0] - symbols.bullet_indent).abs() < 1e-6);
        assert!(
            back.lines[1].edges[0].abs() < 1e-6,
            "{}",
            back.lines[1].edges[0]
        );
        // A list level sets the bullet and the text in by its indent, and
        // without hanging the next lines go back under the bullet there
        // (#3685).
        let mut deep = symbols.clone();
        deep.bullet.level = 2;
        deep.bullet.level_indent = 5.0;
        assert!((x(&lay("a", &deep)) - x(&lay("a", &symbols)) - 10.0).abs() < 1e-6);
        deep.bullet.no_hanging = true;
        let back = lay(&long, &deep);
        assert!((back.lines[1].edges[0] - 10.0).abs() < 1e-6);
    }

    /// #4182: a bullet wider than its indent pushes the text past it, so
    /// the two never overlap whatever the font and size.
    #[test]
    fn a_bullet_wider_than_its_indent_pushes_the_text_on() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut big = ParagraphStyle {
            bullets: true,
            bullet_indent: 1.0,
            ..Default::default()
        };
        big.bullet.numbering = tracedraw_core::Numbering::Arabic;
        big.bullet.start = 1000;
        big.bullet.size_pct = 300.0;
        let layout = f.glyph_layout(&TextRequest {
            spans: &[span("a")],
            frame: Some(Size::new(200.0, 200.0)),
            align: TextAlign::Left,
            para: &big,
            on_path: None,
        });
        // "1000." then "a": the letter starts past the bullet's last glyph.
        let n = layout.glyphs.len();
        let x = |i: usize| layout.glyphs[i].transform.as_coeffs()[4];
        assert!(n >= 2);
        assert!(x(n - 1) > x(n - 2) + 1.0, "{} vs {}", x(n - 1), x(n - 2));
    }

    /// #4887: in an empty bulleted paragraph the caret stands where the
    /// text will start, past the bullet, as in a paragraph with text.
    #[test]
    fn the_caret_of_an_empty_bulleted_paragraph_is_past_its_bullet() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut big = ParagraphStyle {
            bullets: true,
            bullet_indent: 1.0,
            ..Default::default()
        };
        big.bullet.numbering = tracedraw_core::Numbering::Arabic;
        big.bullet.start = 1000;
        big.bullet.size_pct = 300.0;
        let layout = f.layout(&TextRequest {
            spans: &[span("a\n")],
            frame: Some(Size::new(200.0, 200.0)),
            align: TextAlign::Left,
            para: &big,
            on_path: None,
        });
        let first = layout.caret(0).expect("caret").0;
        let empty = layout.caret(2).expect("caret").0;
        assert!((first - empty).abs() < 1.0, "text at {first}, empty paragraph caret at {empty}");
    }

    #[test]
    fn numbered_bullet_glyphs_advance_without_overlapping() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut numbers = ParagraphStyle {
            bullets: true,
            ..Default::default()
        };
        numbers.bullet.numbering = tracedraw_core::Numbering::Arabic;
        numbers.bullet.start = 10;
        // "10." (3 glyphs) + "a" (1 glyph) = 4 glyphs.
        let layout = f.glyph_layout(&TextRequest {
            spans: &[span("a")],
            frame: Some(Size::new(60.0, 200.0)),
            align: TextAlign::Left,
            para: &numbers,
            on_path: None,
        });
        assert_eq!(layout.glyphs.len(), 4);
        let xs: Vec<f64> = layout.glyphs[..3]
            .iter()
            .map(|g| g.transform.as_coeffs()[4])
            .collect();
        assert!(
            xs[0] < xs[1] && xs[1] < xs[2],
            "bullet glyphs overlapped at {xs:?}"
        );
    }

    #[test]
    fn character_and_word_spacing_widen_the_text() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let measure = |para: &ParagraphStyle| {
            let l = f.layout(&TextRequest {
                spans: &[span("ab cd")],
                frame: None,
                align: TextAlign::Left,
                para,
                on_path: None,
            });
            *l.lines[0].edges.last().expect("edges")
        };
        let base = measure(&ParagraphStyle::default());
        let wide = measure(&ParagraphStyle {
            char_spacing_pct: 100.0,
            ..Default::default()
        });
        let words = measure(&ParagraphStyle {
            word_spacing_pct: 300.0,
            ..Default::default()
        });
        // Character spacing goes after each letter but the one before
        // the space (a, c and d: the letters' gaps and the end), never
        // after the space itself (#2586); the space three times as wide.
        let space = f.measure(&span(" "), " ");
        assert!(
            (wide - base - 3.0 * space).abs() < 1e-6,
            "{base} {wide} {space}"
        );
        assert!(
            (words - base - 2.0 * space).abs() < 1e-6,
            "{base} {words} {space}"
        );
    }

    #[test]
    fn centred_lines_leave_out_the_spaces_they_end_with() {
        // CorelDRAW centres "AAAAA " on its letters (#2586): the ending
        // space, and the character spacing after the last letter, take no
        // room, so every line shares the text's centre.
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let para = ParagraphStyle {
            char_spacing_pct: 50.0,
            ..Default::default()
        };
        let ink = |text: &str| {
            let l = f.layout(&TextRequest {
                spans: &[span(text)],
                frame: None,
                align: TextAlign::Center,
                para: &para,
                on_path: None,
            });
            l.path.bounding_box()
        };
        let plain = ink("HHH");
        let spaced = ink("HHH  ");
        assert!((plain.x0 - spaced.x0).abs() < 1e-9, "{plain:?} {spaced:?}");
        // The letters sit evenly about the origin (H's bearings are equal).
        assert!((plain.x0 + plain.x1).abs() < 0.05, "{plain:?}");
    }

    #[test]
    fn a_centred_line_ending_in_a_tab_stays_centred() {
        // A title "DE POLLO" ending with a tab to a stop 66 mm on keeps
        // the centre of the lines above it (#6663).
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let para = ParagraphStyle {
            tabs: vec![TabStop {
                pos: 66.0,
                kind: TabKind::Decimal,
                leader: None,
            }],
            ..Default::default()
        };
        let ink = |text: &str| {
            let l = f.layout(&TextRequest {
                spans: &[span(text)],
                frame: None,
                align: TextAlign::Center,
                para: &para,
                on_path: None,
            });
            l.path.bounding_box()
        };
        let plain = ink("HHH");
        let tabbed = ink("HHH\t");
        assert!((plain.x0 - tabbed.x0).abs() < 1e-9, "{plain:?} {tabbed:?}");
    }

    #[test]
    fn drop_cap_spans_its_lines_without_rising_above_the_text() {
        // The placement alone: a 2 mm tall letter over 3 lines 5 mm apart
        // sits on the third baseline and reaches the first line's top.
        let mut glyph = BezPath::new();
        glyph.move_to((0.0, 0.0));
        glyph.line_to((1.0, 2.0));
        glyph.line_to((2.0, 0.0));
        glyph.close_path();
        let (scale, base) = drop_cap_placement(&glyph, 3.0, 5.0, -4.0, 3.0, 1.0);
        assert!((base - (-14.0)).abs() < 1e-9, "{base}");
        assert!((base + 2.0 * scale - (-4.0 + 2.0)).abs() < 1e-9, "{scale}");
        if !has_fonts() {
            return;
        }
        // In a laid-out paragraph the drop cap neither rises above the
        // first line nor reaches below the text without one.
        let f = fonts();
        let words = "Words in a paragraph long enough to wrap over several lines, \
                     so the drop cap has room to span three of them.";
        let lay = |drop_cap_lines: u32| {
            f.layout(&TextRequest {
                spans: &[span(words)],
                frame: Some(Size::new(40.0, 100.0)),
                align: TextAlign::Left,
                para: &ParagraphStyle {
                    drop_cap_lines,
                    ..Default::default()
                },
                on_path: None,
            })
        };
        let plain = lay(0).path.bounding_box();
        let capped_layout = lay(3);
        let capped = capped_layout.path.bounding_box();
        assert!(capped.y1 <= plain.y1 + 0.3, "{capped:?} {plain:?}");
        assert!(capped.y0 >= plain.y0 - 6.0, "{capped:?} {plain:?}");
        // The lines beside the drop cap are narrowed, not pushed out of
        // the frame.
        for l in &capped_layout.lines {
            let right = l.edges.last().copied().unwrap_or(0.0);
            assert!(right <= 40.0 + 0.01, "line ends at {right}");
        }
    }

    /// A drop cap whose letter hangs below its baseline (g, y) keeps to
    /// its set line count: scaled to its low top alone it hung into the
    /// line after, which was narrowed too (#2979).
    #[test]
    fn a_drop_cap_with_a_descender_keeps_to_its_lines() {
        let mut g = BezPath::new();
        g.move_to((0.0, -1.0));
        g.line_to((1.0, 2.0));
        g.line_to((2.0, -1.0));
        g.close_path();
        // Top meets the first line's top, the ink ends 1 mm under the
        // third baseline.
        let (scale, base) = drop_cap_placement(&g, 3.0, 5.0, -4.0, 3.0, 1.0);
        assert!((base + 2.0 * scale - (-2.0)).abs() < 1e-9, "{scale} {base}");
        assert!((base - scale - (-15.0)).abs() < 1e-9, "{scale} {base}");
        if !has_fonts() {
            return;
        }
        let f = fonts();
        for word in ["ghjghj", "yghjg", "jfhfgh", "pfdhfd", "Ghjghj"] {
            let words = format!(
                "{word} dfhfgh fhfghf ghfghf fdhfdh dfhfgh fhfghf ghfghf \
                 fdhfdh dfhfgh fhfghf ghfghf fdhfdh dfhfgh fhfghf ghfghf"
            );
            let lay = f.layout(&TextRequest {
                spans: &[span(&words)],
                frame: Some(Size::new(40.0, 100.0)),
                align: TextAlign::Left,
                para: &ParagraphStyle {
                    drop_cap_lines: 3,
                    ..Default::default()
                },
                on_path: None,
            });
            assert!(lay.lines.len() > 4, "{word}: {}", lay.lines.len());
            let x = |i: usize| lay.lines[i].edges.first().copied().unwrap_or(0.0);
            for i in 1..3 {
                assert!(x(i) > 3.0, "{word}: line {i} starts at {}", x(i));
            }
            assert!(x(3) < 1.0, "{word}: line 3 starts at {}", x(3));
        }
    }

    /// The letter of a drop cap is a character to click and select like
    /// the others, for its colour or font (#2576): its caret edges span
    /// the letter, and a click anywhere on it, below the first line too,
    /// lands before or after it.
    #[test]
    fn a_drop_cap_letter_can_be_clicked_and_selected() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let words = "Words in a paragraph long enough to wrap over several lines.";
        let lay = f.layout(&TextRequest {
            spans: &[span(words)],
            frame: Some(Size::new(40.0, 100.0)),
            align: TextAlign::Left,
            para: &ParagraphStyle {
                drop_cap_lines: 3,
                ..Default::default()
            },
            on_path: None,
        });
        let first = &lay.lines[0];
        let (right, base, chars) = first.cap.expect("drop cap on the first line");
        assert_eq!(chars, 1);
        let (left, text_x) = (first.starts[0], first.edges[1]);
        assert!(right - left > 3.0, "letter from {left} to {right}");
        assert!((first.ends[0] - right).abs() < 1e-6);
        assert!(
            text_x >= right - 1e-6,
            "text at {text_x}, letter to {right}"
        );
        assert!(base < lay.lines[1].baseline, "cap baseline {base}");
        // The second line's band, on the letter's left and right halves.
        let y = lay.lines[1].baseline + 0.5;
        assert_eq!(lay.hit_char(Point::new(left + 0.2, y)), Some(0));
        assert_eq!(lay.hit_char(Point::new(right - 0.2, y)), Some(1));
        // Beside the letter, the second line's text.
        assert!(lay.hit_char(Point::new(text_x + 5.0, y)).unwrap_or(0) > 1);
        // Plain paragraphs keep no cap.
        let plain = f.layout(&TextRequest {
            spans: &[span(words)],
            frame: Some(Size::new(40.0, 100.0)),
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        });
        assert!(plain.lines.iter().all(|l| l.cap.is_none()));
    }

    /// A drop cap never runs over the text beside it (#2575): an italic
    /// letter whose ink leans past its advance gets the room of its ink,
    /// and a larger word on the first line does not make the letter
    /// larger than the room it was given.
    #[test]
    fn a_drop_cap_keeps_clear_of_the_text_beside_it() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let para = ParagraphStyle {
            drop_cap_lines: 3,
            ..Default::default()
        };
        let lay = |spans: &[TextSpan]| {
            f.layout(&TextRequest {
                spans,
                frame: Some(Size::new(60.0, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        let italic = |t: &str| {
            let mut s = span(t);
            s.italic = true;
            s
        };
        for letter in ["W", "V", "f", "T"] {
            // The letter alone: its ink as the cap draws it.
            let alone = lay(&[italic(letter)]);
            let ink = alone.path.bounding_box();
            let with_text = lay(&[italic(&format!(
                "{letter}ords in a paragraph long enough to wrap over several lines."
            ))]);
            let first = &with_text.lines[0];
            let (right, _, _) = first.cap.expect("cap");
            assert!(
                ink.x1 <= right + 1e-6,
                "{letter}: ink to {} past {right}",
                ink.x1
            );
            assert!(ink.x0 >= -1e-6, "{letter}: ink from {}", ink.x0);
            for l in &with_text.lines[1..3] {
                let x = l.starts.first().copied().unwrap_or(0.0);
                assert!(x > ink.x1, "{letter}: line at {x}, ink to {}", ink.x1);
            }
            assert!(
                first.edges[1] > ink.x1,
                "{letter}: {} {}",
                first.edges[1],
                ink.x1
            );
        }
        // A larger word on the first line: the letter keeps its size.
        let plain = lay(&[span("Words in a paragraph long enough to wrap over lines.")]);
        let mut big = span("BIG ");
        big.size_pt = 20.0;
        let mixed = lay(&[
            span("Wo "),
            big,
            span("in a paragraph long enough to wrap."),
        ]);
        let cap_right = |l: &TextLayout| l.lines[0].cap.expect("cap").0;
        assert!(
            (cap_right(&plain) - cap_right(&mixed)).abs() < 1e-6,
            "{} {}",
            cap_right(&plain),
            cap_right(&mixed)
        );
        assert!(mixed.lines[0].edges[1] > cap_right(&mixed));
        // A letter with a combining accent drops whole: the accent is
        // not left in the line, and both characters are the cap's.
        let accented = lay(&[span("E\u{301}cole in a paragraph long enough to wrap.")]);
        let first = &accented.lines[0];
        let (right, base, chars) = first.cap.expect("cap");
        assert_eq!(chars, 2);
        assert!(first.edges[2] > right, "{} {right}", first.edges[2]);
        let y = accented.lines[1].baseline + 0.5;
        assert!(y > base);
        assert_eq!(accented.hit_char(Point::new(right - 0.2, y)), Some(2));
        let alone = lay(&[span("E\u{301}")]).path.bounding_box();
        assert!(alone.x1 <= right + 1e-6, "{} {right}", alone.x1);
    }

    /// A drop cap with a descender (a g, y or j) keeps the lines its ink
    /// hangs beside narrowed, past the lines it spans, as the video of
    /// #2575 shows a "g" over the fourth line.
    #[test]
    fn a_drop_cap_descender_keeps_the_lines_below_clear() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let para = ParagraphStyle {
            drop_cap_lines: 3,
            ..Default::default()
        };
        let lay = |t: &str| {
            let mut s = span(t);
            s.bold = true;
            f.layout(&TextRequest {
                spans: &[s],
                frame: Some(Size::new(40.0, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        for letter in ["g", "y", "j", "u"] {
            let ink = lay(letter).path.bounding_box();
            let text = lay(&format!(
                "{letter}ood gkgd gjkkas gjhgkasd gkgkjad fsdg cfghffg cghf xcgd more words to wrap"
            ));
            assert!(text.lines.len() > 5, "{}", text.lines.len());
            for l in &text.lines[1..] {
                let left = l.starts.first().copied().unwrap_or(0.0);
                if l.baseline + l.ascent > ink.y0 + 1e-6 {
                    assert!(
                        left > ink.x1,
                        "{letter}: line at {} beside the ink down to {}, starts {left} < {}",
                        l.baseline,
                        ink.y0,
                        ink.x1
                    );
                }
            }
            // The lines below the ink go back to the margin.
            let last = text.lines.last().expect("lines");
            assert!(
                last.starts.first().copied().unwrap_or(9.0) < 1.0,
                "{letter}"
            );
        }
    }

    /// A drop cap taller than its paragraph (#1995): the next paragraph
    /// with a drop cap of its own starts below the letter instead of
    /// putting its letter over it, and one without a drop cap has its
    /// lines beside the letter narrowed as the paragraph's own are.
    #[test]
    fn a_drop_cap_taller_than_its_paragraph_keeps_the_next_one_clear() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let long = "Words in a paragraph long enough to wrap over several lines, \
                    so the drop cap has room to span three of them.";
        let text = format!("Short one.\n{long}");
        let para = ParagraphStyle {
            drop_cap_lines: 3,
            ..Default::default()
        };
        let lay = |spans: &[TextSpan]| {
            f.layout(&TextRequest {
                spans,
                frame: Some(Size::new(40.0, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        // Both with a drop cap: the second's first line comes after the
        // three lines the first letter spans.
        let both = lay(&[span(&text)]);
        let first_of_second = both
            .lines
            .iter()
            .position(|l| l.start_char >= 11)
            .expect("second paragraph");
        assert_eq!(first_of_second, 1);
        let step = both.lines[1].baseline - both.lines[2].baseline;
        let gap = both.lines[0].baseline - both.lines[1].baseline;
        assert!(gap > 2.5 * step, "{gap} {step}");
        // The second without one: its lines beside the letter start where
        // the first paragraph's text does, the next ones at the margin.
        let mut plain = span(long);
        plain.paragraph = Some(Box::new(tracedraw_core::paragraphs::ParagraphFormat::of(
            TextAlign::Left,
            &ParagraphStyle::default(),
        )));
        let mixed = lay(&[span("Short one.\n"), plain]);
        // The first line starts with the letter (#2576): its text after it.
        let left = |i: usize| mixed.lines[i].edges[usize::from(i == 0)];
        assert!(left(0) > 3.0, "{}", left(0));
        assert!((left(1) - left(0)).abs() < 0.01, "{} {}", left(1), left(0));
        assert!((left(2) - left(0)).abs() < 0.01, "{} {}", left(2), left(0));
        assert!(left(3) < 0.5, "{}", left(3));
    }

    #[test]
    fn paragraph_wraps_to_frame_width() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one two three four five six seven eight nine ten");
        let para = ParagraphStyle::default();
        let one_line = f.outline(std::slice::from_ref(&s));
        let wrapped = f.layout(&TextRequest {
            spans: &[s],
            frame: Some(Size::new(one_line.bounds.width() / 2.5, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert!(wrapped.bounds.height() > one_line.bounds.height() * 2.0);
        assert!(!wrapped.overflow);
    }

    /// A text laid out in another frame is shaped once: the second
    /// frame breaks the glyphs kept from the first into lines, and gives
    /// the layout a fresh shaping gives (#1327).
    #[test]
    fn a_text_in_a_new_frame_is_broken_anew_from_the_glyphs_kept() {
        if !has_fonts() {
            return;
        }
        // A font system of its own: other tests empty the shared one's.
        let f = FontSystem::load();
        let spans = [span(
            "one two three four five six seven eight nine ten eleven twelve",
        )];
        let para = ParagraphStyle::default();
        let req = |w: f64| TextRequest {
            spans: &spans,
            frame: Some(Size::new(w, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        let styles = tracedraw_core::paragraphs::paragraph_styles(&spans, TextAlign::Left, &para);
        let fallback = (TextAlign::Left, para.clone());
        let style_of =
            |pi: usize| -> &(TextAlign, ParagraphStyle) { styles.get(pi).unwrap_or(&fallback) };
        let wide = f.shaped(&req(80.0), 1.0, &style_of);
        let narrow = f.shaped(&req(30.0), 1.0, &style_of);
        assert!(Arc::ptr_eq(&wide, &narrow), "shaped once for both frames");
        let from_kept = f.layout(&req(30.0));
        f.shaped.lock().unwrap().clear();
        let fresh = f.layout(&req(30.0));
        assert_eq!(from_kept.lines.len(), fresh.lines.len());
        assert!(from_kept.lines.len() > f.layout(&req(80.0)).lines.len());
        assert_eq!(from_kept.path, fresh.path);
        assert_eq!(from_kept.fitted_chars, fresh.fitted_chars);
        // Other words are shaped on their own.
        let other = [span("other words")];
        let o = f.shaped(
            &TextRequest {
                spans: &other,
                ..req(30.0)
            },
            1.0,
            &style_of,
        );
        assert!(!Arc::ptr_eq(&o, &narrow));
        assert!(f.is_shaped(&req(55.0)));
        assert!(!f.is_shaped(&TextRequest {
            spans: &[span("never laid out")],
            ..req(30.0)
        }));
    }

    /// The layout of what a frame shows stops breaking lines at the first
    /// that does not fit, and draws what the whole layout draws.
    #[test]
    fn the_fitted_layout_draws_what_the_whole_one_does() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let text = "one two three four five six seven eight nine ten ".repeat(40);
        let spans = [span(&text)];
        let para = ParagraphStyle::default();
        let req = |h: f64| TextRequest {
            spans: &spans,
            frame: Some(Size::new(40.0, h)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        for h in [15.0, 40.0, 2000.0] {
            let whole = f.layout(&req(h));
            let fitted = f.layout_fitted(&req(h));
            assert_eq!(fitted.path, whole.path, "{h}");
            assert_eq!(fitted.overflow, whole.overflow);
            assert_eq!(fitted.fitted_chars, whole.fitted_chars);
            if whole.overflow {
                assert!(fitted.lines.len() < whole.lines.len());
            } else {
                assert_eq!(fitted.lines, whole.lines);
            }
        }
    }

    #[test]
    fn tracking_widens_text() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let a = f.outline(&[span("Hello")]).bounds.width();
        let mut t = span("Hello");
        t.tracking_pct = 50.0;
        let b = f.outline(&[t]).bounds.width();
        assert!(b > a * 1.5);
    }

    #[test]
    fn caret_geometry_follows_the_characters_and_lines() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let l = f.outline(&[span("ab\ncd")]);
        assert_eq!(l.lines.len(), 2);
        assert_eq!((l.lines[0].start_char, l.lines[0].end_char), (0, 2));
        assert_eq!((l.lines[1].start_char, l.lines[1].end_char), (3, 5));
        let c0 = l.caret(0).unwrap();
        let c1 = l.caret(1).unwrap();
        let c2 = l.caret(2).unwrap();
        let c3 = l.caret(3).unwrap();
        let c5 = l.caret(5).unwrap();
        assert!(c1.0 > c0.0 && c2.0 > c1.0, "carets advance along the line");
        assert!(c3.1 < c0.1, "the second line is below the first");
        assert!((c3.0 - c0.0).abs() < 1e-6, "line starts share x");
        assert!(c5.0 > c3.0);
        assert_eq!(l.line_of(2), Some(0));
        assert_eq!(l.line_of(3), Some(1));
        // Clicking before the first character of the second line, and
        // after the last of the first.
        assert_eq!(l.hit_char(Point::new(c3.0 - 1.0, c3.1)), Some(3));
        assert_eq!(l.hit_char(Point::new(c2.0 + 50.0, c0.1)), Some(2));
        // A caret past the end sits after the last character.
        assert_eq!(l.caret(99), Some(c5));
    }

    /// A type block: the words shared out between lines, each line as
    /// wide as the frame, its letters a size of their own; a narrower
    /// frame takes more lines; the characters keep their places.
    #[test]
    fn a_type_block_fills_the_frame_width_line_by_line() {
        if !has_fonts() {
            return;
        }
        use kurbo::Shape as _;
        let f = fonts();
        let s = span("TAKE IT EASY HOMIES WE ARE GOING TO OUTER SPACE");
        let para = ParagraphStyle {
            type_block: true,
            ..ParagraphStyle::default()
        };
        let lay = |w: f64, h: f64| {
            f.layout(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: Some(Size::new(w, h)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        let l = lay(60.0, 80.0);
        assert!(!l.overflow);
        assert!(l.lines.len() >= 3, "{} lines", l.lines.len());
        // Every line reaches across the frame.
        for line in &l.lines {
            let (a, b) = (line.starts.first().copied(), line.ends.last().copied());
            let (Some(a), Some(b)) = (a, b) else { continue };
            assert!(b - a > 60.0 * 0.93 && b - a <= 60.0 + 0.5, "line {a}..{b}");
        }
        // Lines of other sizes: the heights of the lines differ.
        let tall: Vec<f64> = l.lines.iter().map(|x| x.ascent).collect();
        let (lo, hi) = tall
            .iter()
            .fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        assert!(hi > lo * 1.2, "{tall:?}");
        // The block stays inside the frame's height.
        let b = l.path.bounding_box();
        assert!(b.height() <= 80.0 + 2.0, "{b:?}");
        // Narrower and taller: more lines.
        let n = lay(30.0, 120.0);
        assert!(n.lines.len() > l.lines.len(), "{} vs {}", n.lines.len(), l.lines.len());
        // The characters keep their places: the lines cover them all.
        let last = l.lines.last().map(|x| x.end_char).unwrap_or(0);
        assert!(last + 1 >= s.text.chars().count(), "{last}");
    }

    #[test]
    fn overflow_is_reported_and_fit_to_frame_fixes_it() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("a lot of text that will not fit in a tiny frame at all");
        let para = ParagraphStyle::default();
        let fit = ParagraphStyle {
            fit_to_frame: true,
            ..ParagraphStyle::default()
        };
        fn req<'a>(s: &'a TextSpan, p: &'a ParagraphStyle) -> TextRequest<'a> {
            TextRequest {
                spans: std::slice::from_ref(s),
                frame: Some(Size::new(20.0, 5.0)),
                align: TextAlign::Left,
                para: p,
                on_path: None,
            }
        }
        let over = f.layout(&req(&s, &para));
        assert!(over.overflow);
        assert!(!f.layout(&req(&s, &fit)).overflow);
        // The lines that do not fit are not drawn: nothing reaches more
        // than a line below the frame (5 mm tall, top at y = 0).
        use kurbo::Shape as _;
        let b = over.path.bounding_box();
        assert!(b.y0 > -5.0 - 3.0, "{b:?}");
        // Laid out in a tall frame, the same text draws more.
        let tall = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(20.0, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert!(tall.path.elements().len() > over.path.elements().len());
    }

    #[test]
    fn paragraph_text_sits_at_the_top_middle_or_bottom_of_its_frame() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one\ntwo");
        let lay = |v: VerticalAlign, h: f64| {
            let para = ParagraphStyle {
                vertical_align: v,
                ..ParagraphStyle::default()
            };
            f.layout(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: Some(Size::new(100.0, h)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
        };
        let top = lay(VerticalAlign::Top, 100.0);
        let mid = lay(VerticalAlign::Center, 100.0);
        let bottom = lay(VerticalAlign::Bottom, 100.0);
        // The bottom of the text: at the frame's bottom for Bottom, the
        // room shared evenly above and below for Center.
        let room = 100.0 + top.bounds.y0;
        assert!(room > 10.0, "{:?}", top.bounds);
        assert!(
            (bottom.bounds.y0 + 100.0).abs() < 1e-6,
            "{:?}",
            bottom.bounds
        );
        assert!((mid.bounds.y0 - (top.bounds.y0 - room / 2.0)).abs() < 1e-6);
        // Every baseline and the caret lines move with the text.
        for (a, b) in top.baselines.iter().zip(&bottom.baselines) {
            assert!((b.1 - (a.1 - room)).abs() < 1e-6);
        }
        assert!((bottom.lines[0].baseline - (top.lines[0].baseline - room)).abs() < 1e-6);
        use kurbo::Shape as _;
        let (tb, bb) = (top.path.bounding_box(), bottom.path.bounding_box());
        assert!((bb.y0 - (tb.y0 - room)).abs() < 1e-6);
        // Text that overflows starts at the top.
        let small = lay(VerticalAlign::Bottom, 3.0);
        let small_top = lay(VerticalAlign::Top, 3.0);
        assert!(small.overflow);
        assert_eq!(small.baselines, small_top.baselines);
    }

    #[test]
    fn justify_fills_the_width() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp");
        let para = ParagraphStyle::default();
        let l = f.layout(&TextRequest {
            spans: &[s],
            frame: Some(Size::new(30.0, 100.0)),
            align: TextAlign::Justify,
            para: &para,
            on_path: None,
        });
        assert!((l.bounds.width() - 30.0).abs() < 0.01);
    }

    /// Synthetic 1 mm glyphs for `text`, one per character.
    fn cells(text: &str) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, ch)| Glyph {
                path: Arc::new(BezPath::new()),
                advance: 1.0,
                x_offset: 0.0,
                y_offset: 0.0,
                shift_x: 0.0,
                ch,
                char_idx: i,
                char_end: i + 1,
                rtl: false,
                level: 0,
                span: 0,
                joins: false,
                hyphen_after: None,
                src: None,
                spacing: 0.0,
                kashida: 0,
                grow: 0.0,
            })
            .collect()
    }

    /// Each tab kind puts the text after it against its stop: left starts
    /// it there, centre centres it, right ends it, decimal puts its first
    /// `.` or `,` there; the pen never goes back (#1852).
    #[test]
    fn tab_kinds_place_the_text_after_the_tab() {
        let rest = cells("12,50\tx");
        let stop = |kind| [TabStop::new(20.0, kind)];
        let to = |kind| tab_to(3.0, &stop(kind), 12.7, &rest).0;
        assert_eq!(to(TabKind::Left), 20.0);
        // "12,50" is 5 wide up to the next tab.
        assert_eq!(to(TabKind::Center), 17.5);
        assert_eq!(to(TabKind::Right), 15.0);
        // Two characters before the comma.
        assert_eq!(to(TabKind::Decimal), 18.0);
        // No separator: a decimal stop ends the text there.
        assert_eq!(
            tab_to(3.0, &stop(TabKind::Decimal), 12.7, &cells("125")).0,
            17.0
        );
        // Too wide for the room before the stop: it starts at the tab.
        assert_eq!(tab_to(18.0, &stop(TabKind::Right), 12.7, &rest).0, 18.0);
        // The stop is the first one past the pen.
        let two = [TabStop::left(10.0), TabStop::new(30.0, TabKind::Right)];
        assert_eq!(tab_to(4.0, &two, 12.7, &rest).0, 10.0);
        assert_eq!(tab_to(10.0, &two, 12.7, &rest).0, 25.0);
    }

    /// A paragraph with no stops has a left stop every 12.7 mm unless the
    /// setting "Default tab spacing" says otherwise; past its last stop
    /// the same grid goes on (#1852).
    #[test]
    fn default_tab_stops_follow_the_spacing() {
        assert_eq!(DEFAULT_TAB_STEP, 12.7);
        let at = |x: f64, tabs: &[TabStop], step: f64| next_stop(x, tabs, step).pos;
        assert_eq!(at(0.0, &[], 12.7), 12.7);
        assert!((at(13.0, &[], 12.7) - 25.4).abs() < 1e-9);
        // Another spacing: every 5 mm.
        assert_eq!(at(0.0, &[], 5.0), 5.0);
        assert_eq!(at(4.9, &[], 5.0), 5.0);
        assert_eq!(at(5.0, &[], 5.0), 10.0);
        assert_eq!(at(12.3, &[], 5.0), 15.0);
        assert_eq!(next_stop(1.0, &[], 5.0).kind, TabKind::Left);
        let one = [TabStop::new(7.0, TabKind::Right)];
        assert_eq!(next_stop(1.0, &one, 5.0), one[0]);
        assert_eq!(at(7.0, &one, 5.0), 10.0);
        // A line's width counts its tabs to their stops.
        let p = ParagraphStyle::default();
        assert_eq!(line_width(&cells("ab\tc"), &p, 0.0, 5.0), 6.0);
        assert_eq!(line_width(&cells("ab\tc"), &p, 1.0, 5.0), 5.0);
        assert!((line_width(&cells("ab\tc"), &p, 0.0, 12.7) - 13.7).abs() < 1e-9);
    }

    /// The line breaker measures tabs to their stops: a tab whose stop is
    /// past the line's end sends the text after it to the next line, as
    /// the other program does when a stop is dragged past the frame.
    #[test]
    fn a_tab_past_the_line_end_wraps_what_follows() {
        let glyphs = cells("ab\tcd");
        let metrics = [Metrics::default()];
        let lines = |tabs: &[TabStop], avail: f64| {
            let mut br = Breaker::new(&glyphs, false, tabs, 5.0, &metrics, 0, 0);
            let mut out = Vec::new();
            while !br.done() && out.len() < 10 {
                let l = br.next(avail, 0.0);
                out.push(l.glyphs.iter().map(|g| g.ch).collect::<String>());
            }
            out
        };
        let right = [TabStop::new(8.0, TabKind::Right)];
        assert_eq!(lines(&right, 10.0), vec!["ab\tcd".to_string()]);
        let far = [TabStop::left(12.0)];
        assert_eq!(
            lines(&far, 10.0),
            vec!["ab\t".to_string(), "cd".to_string()]
        );
    }

    /// A price set at a decimal stop near the line's end stays on the
    /// line, its decimals hanging past the end, as menus set prices at a
    /// stop a hair inside the frame's right edge; split at its space, the
    /// "$" stayed and the figures went to the next line (#6663). Text
    /// that does not reach the stop's point still wraps.
    #[test]
    fn a_price_at_a_decimal_stop_by_the_line_end_stays_on_the_line() {
        let metrics = [Metrics::default()];
        let lines = |text: &str, avail: f64| {
            let glyphs = cells(text);
            let tabs = [TabStop::new(9.0, TabKind::Decimal)];
            let mut br = Breaker::new(&glyphs, false, &tabs, 5.0, &metrics, 0, 0);
            let mut out = Vec::new();
            while !br.done() && out.len() < 10 {
                let l = br.next(avail, 0.0);
                out.push(l.glyphs.iter().map(|g| g.ch).collect::<String>());
            }
            out
        };
        // "$ 4" ends at the stop (9), ".75" hangs out to 12, past 10.
        assert_eq!(lines("ab\t$ 4.75", 10.0), vec!["ab\t$ 4.75".to_string()]);
        // The stop past the line's end: the price goes to the next line.
        assert_eq!(
            lines("ab\t$ 4.75", 8.0),
            vec!["ab\t".to_string(), "$ 4.75".to_string()]
        );
        // No point: the text ends at the stop and must fit.
        assert_eq!(lines("ab\t$ 475", 9.5), vec!["ab\t$ 475".to_string()]);
    }

    /// Kashida (#3827): each word stretches its best-ranked join, the
    /// last of equal ones; the joins share all the room up to their most,
    /// the spaces taking only what is left (#5210), with or without
    /// spaces on the line. A face without a kashida stretches nothing.
    #[test]
    fn a_justified_line_stretches_the_best_join_of_each_word() {
        use tracedraw_core::document::Kashida;
        // Two words of four letters, ranks after each letter.
        let mut g = cells("abcd efgh");
        for x in &mut g {
            x.rtl = true;
            x.level = 1;
        }
        for (i, r) in [(0, 8), (1, 2), (2, 8), (5, 4), (6, 4)] {
            g[i].kashida = r;
        }
        let size = |_| 4.0;
        let w = kashida_widths(&g, 9.0, Kashida::High, size, |_| true);
        assert_eq!(w.iter().map(|k| k.0).collect::<Vec<_>>(), [1, 6]);
        // High: all the room, up to 3.5 ems (14 mm) each.
        assert!(w.iter().all(|k| (k.1 - 4.5).abs() < 1e-9), "{w:?}");
        let w = kashida_widths(&g, 100.0, Kashida::High, size, |_| true);
        assert!(w.iter().all(|k| (k.1 - 14.0).abs() < 1e-9), "{w:?}");
        // Low: all the room too (the spaces keep their width, #5210), up
        // to 2.5 ems.
        let w = kashida_widths(&g, 3.0, Kashida::Low, size, |_| true);
        assert!(w.iter().all(|k| (k.1 - 1.5).abs() < 1e-9), "{w:?}");
        let w = kashida_widths(&g, 100.0, Kashida::Low, size, |_| true);
        assert!(w.iter().all(|k| (k.1 - 10.0).abs() < 1e-9), "{w:?}");
        assert!(kashida_widths(&g, 9.0, Kashida::Off, size, |_| true).is_empty());
        assert!(kashida_widths(&g, 9.0, Kashida::High, size, |_| false).is_empty());
        // No spaces: the one word may take the whole room, but no more
        // than its most (#5212: a lone word beside a wrapped object was
        // drawn out into a long bar).
        let one: Vec<Glyph> = g[..4].to_vec();
        let w = kashida_widths(&one, 1.5, Kashida::Low, size, |_| true);
        assert_eq!(w.len(), 1);
        assert!((w[0].1 - 1.5).abs() < 1e-9, "{w:?}");
        let w = kashida_widths(&one, 30.0, Kashida::Low, size, |_| true);
        assert!((w[0].1 - 10.0).abs() < 1e-9, "{w:?}");
        let w = kashida_widths(&one, 30.0, Kashida::High, size, |_| true);
        assert!((w[0].1 - 14.0).abs() < 1e-9, "{w:?}");
        // Never after a word's last letter, nor joining the next line.
        let mut end = g.clone();
        end[3].kashida = 1;
        let w = kashida_widths(&end[..4], 4.0, Kashida::High, size, |_| true);
        assert_eq!(w.iter().map(|k| k.0).collect::<Vec<_>>(), [1]);
    }

    /// Kashida (#3827) in a justified Arabic paragraph: the lines break
    /// where they did, still fill the width, and each line but the last
    /// stretches joins of connected letters with the face's kashida,
    /// more for High than for Low; with it off nothing is stretched.
    #[test]
    fn justified_arabic_stretches_joins_with_kashida() {
        if !has_fonts() {
            return;
        }
        use tracedraw_core::document::Kashida;
        let text = "كتب الطالب درسه في المدرسة الكبيرة ".repeat(6);
        let width = 45.0;
        let req = |para: &ParagraphStyle| -> (TextLayout, GlyphLayout) {
            let spans = [span(&text)];
            let r = TextRequest {
                spans: &spans,
                frame: Some(Size::new(width, 200.0)),
                align: TextAlign::Justify,
                para,
                on_path: None,
            };
            (fonts().layout(&r), fonts().glyph_layout(&r))
        };
        let style = |k: Kashida| ParagraphStyle {
            kashida: k,
            ..ParagraphStyle::default()
        };
        let (off, off_g) = req(&style(Kashida::Off));
        // A face with the letters and the kashida is needed.
        let tatweel = fonts().glyph_layout(&TextRequest {
            spans: &[span("\u{0640}")],
            frame: None,
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        });
        let Some(t_id) = tatweel
            .glyphs
            .first()
            .map(|g| g.glyph_id)
            .filter(|id| *id != 0)
        else {
            return;
        };
        if off.lines.len() < 3 || off_g.glyphs.iter().any(|g| g.glyph_id == 0) {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let stretched = |g: &GlyphLayout| -> Vec<(usize, f64)> {
            g.glyphs
                .iter()
                .filter(|p| p.glyph_id == t_id && p.text.is_empty())
                .map(|p| (p.char_idx, p.path.bounding_box().width()))
                .collect()
        };
        assert!(stretched(&off_g).is_empty());
        let mut total = Vec::new();
        let mut counts = Vec::new();
        // The width of each space between a line's words, from its caret
        // edges.
        let space_widths = |l: &LineBox| -> Vec<f64> {
            let end = (l.start_char..l.end_char.min(chars.len()))
                .rev()
                .find(|c| chars[*c] != ' ')
                .unwrap_or(l.start_char);
            (l.start_char..end)
                .filter(|c| chars[*c] == ' ')
                .filter_map(|c| {
                    let i = c - l.start_char;
                    Some((l.edges.get(i + 1)? - l.edges.get(i)?).abs())
                })
                .collect()
        };
        // How far the spaces of a layout's lines (its last left out)
        // differ in width: justified by widening them, they differ.
        let spread = |l: &TextLayout| -> f64 {
            let w: Vec<f64> = l.lines[..l.lines.len() - 1]
                .iter()
                .flat_map(|b| space_widths(b))
                .collect();
            let max = w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let min = w.iter().copied().fold(f64::INFINITY, f64::min);
            max - min
        };
        assert!(spread(&off) > 0.1, "{}", spread(&off));
        for k in [Kashida::Low, Kashida::Medium, Kashida::High] {
            let (lay, g) = req(&style(k));
            let ranges = |l: &TextLayout| -> Vec<(usize, usize)> {
                l.lines.iter().map(|b| (b.start_char, b.end_char)).collect()
            };
            // Low only fills each line: the lines break where they did.
            // Medium and High lengthen the words: more lines (#5210).
            if k == Kashida::Low {
                assert_eq!(ranges(&lay), ranges(&off), "{k:?}");
            }
            counts.push(lay.lines.len());
            // The spaces keep their own width (#5210): all alike.
            assert!(spread(&lay) < 0.05, "{k:?}: {}", spread(&lay));
            for b in &lay.lines[..lay.lines.len() - 1] {
                let lo = b.edges.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = b.edges.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                assert!(
                    lo.abs() < 0.05 && (hi - width).abs() < 0.05,
                    "{k:?} {lo} {hi}"
                );
            }
            let s = stretched(&g);
            assert!(s.len() >= lay.lines.len() - 1, "{k:?} {s:?}");
            for (c, _) in &s {
                let (a, b) = (chars[*c], chars[*c + 1]);
                assert!(
                    kashida::rank(a, b, false).is_some() || kashida::rank(a, b, true).is_some(),
                    "{k:?}: no join between {a} and {b}"
                );
            }
            total.push(s.iter().map(|x| x.1).sum::<f64>());
        }
        assert!(total[2] > total[0] && total[0] > 0.0, "{total:?}");
        assert!(
            counts[0] <= counts[1] && counts[1] <= counts[2] && counts[0] < counts[2],
            "{counts:?} lines (Off {})",
            off.lines.len()
        );
    }

    /// #5212: in a column so narrow that each word stands alone on its
    /// line, a kashida stretches a word's join no more than the setting's
    /// most (2.5 ems for Low) instead of drawing it out into a long bar;
    /// what is left stays open at the left, the word set from the right
    /// edge.
    #[test]
    fn a_lone_word_is_not_drawn_out_past_the_kashida_most() {
        if !has_fonts() {
            return;
        }
        use tracedraw_core::document::Kashida;
        // A long Arabic word (al-madrasa), six times.
        let a = "\u{0627}\u{0644}\u{0645}\u{062F}\u{0631}\u{0633}\u{0629}";
        let text = format!("{a} ").repeat(6);
        let plain = |t: &str| {
            let spans = [span(t)];
            fonts()
                .layout(&TextRequest {
                    spans: &spans,
                    frame: None,
                    align: TextAlign::Left,
                    para: &ParagraphStyle::default(),
                    on_path: None,
                })
                .path
                .bounding_box()
                .width()
        };
        let wa = plain(a);
        let space = plain(&format!("{a} {a}")) - 2.0 * wa;
        let most = 2.5 * 12.0 * PT_MM;
        // Room for one word and its most, not for two words.
        let width = wa + most + 2.0;
        if width >= 2.0 * wa + space {
            return;
        }
        let tatweel = fonts().glyph_layout(&TextRequest {
            spans: &[span("\u{0640}")],
            frame: None,
            align: TextAlign::Left,
            para: &ParagraphStyle::default(),
            on_path: None,
        });
        let Some(t_id) = tatweel
            .glyphs
            .first()
            .map(|g| g.glyph_id)
            .filter(|id| *id != 0)
        else {
            return;
        };
        // The kashida's own width, drawn besides the stretch.
        let own = tatweel.glyphs[0].path.bounding_box().width();
        let para = ParagraphStyle {
            kashida: Kashida::Low,
            ..ParagraphStyle::default()
        };
        let spans = [span(&text)];
        let r = TextRequest {
            spans: &spans,
            frame: Some(Size::new(width, 200.0)),
            align: TextAlign::Justify,
            para: &para,
            on_path: None,
        };
        let lay = fonts().layout(&r);
        let g = fonts().glyph_layout(&r);
        if g.glyphs.iter().any(|g| g.glyph_id == 0) {
            return;
        }
        let mut stretched = 0;
        for p in g.glyphs.iter().filter(|p| p.glyph_id == t_id && p.text.is_empty()) {
            let w = p.path.bounding_box().width();
            assert!(w <= most + own + 0.05, "{w} > {most}");
            stretched += 1;
        }
        assert!(stretched > 0);
        // Each line but the last ends at the right edge, the room the
        // word's join could not take left open at the left.
        assert!(lay.lines.len() >= 4, "{}", lay.lines.len());
        for l in &lay.lines[..lay.lines.len() - 1] {
            let lo = l.edges.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = l.edges.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            assert!((hi - width).abs() < 0.05, "{lo} {hi}");
            assert!(lo > 0.5, "{lo} {hi}");
        }
    }

    /// Chinese text has no spaces: justification spreads the room between
    /// its characters, never after the last one; with spaces in a line
    /// of Latin letters only the spaces widen (#952).
    #[test]
    fn justification_spreads_chinese_between_characters() {
        let e = justify_extras(&cells("相师得此奇遇"), 1.0);
        assert_eq!(e.len(), 6);
        for x in &e[..5] {
            assert!((x - 0.2).abs() < 1e-9, "{e:?}");
        }
        assert_eq!(e[5], 0.0);
        // Latin with spaces: only the spaces.
        let e = justify_extras(&cells("ab cd ef"), 1.0);
        assert_eq!(e, vec![0.0, 0.0, 0.5, 0.0, 0.0, 0.5, 0.0, 0.0]);
        // Mixed: the spaces and the gaps touching a Chinese character.
        let e = justify_extras(&cells("ab 中文"), 1.0);
        assert_eq!(e, vec![0.0, 0.0, 0.5, 0.5, 0.0]);
        // Latin letters next to an ideograph get a share, a space next
        // to one only its own.
        let e = justify_extras(&cells("ab中c d"), 1.0);
        let third = 1.0 / 3.0;
        let want = [0.0, third, third, 0.0, third, 0.0];
        for (x, w) in e.iter().zip(want) {
            assert!((x - w).abs() < 1e-9, "{e:?}");
        }
        // A word with no space spreads between its letters.
        let e = justify_extras(&cells("abcde"), 2.0);
        assert_eq!(e, vec![0.5, 0.5, 0.5, 0.5, 0.0]);
        // No room, or one glyph: nothing moves.
        assert!(justify_extras(&cells("中文"), 0.0)
            .iter()
            .all(|x| *x == 0.0));
        assert!(justify_extras(&cells("中"), 3.0).iter().all(|x| *x == 0.0));
        // Not before the last tab, whose stop would take it back.
        let e = justify_extras(&cells("中文\t中文"), 1.0);
        assert_eq!(e, vec![0.0, 0.0, 0.0, 1.0, 0.0]);
        // Further glyphs of a cluster and marks without width stay.
        let mut g = cells("中文字");
        g[1].char_idx = 0;
        g[2].advance = 0.0;
        assert!(justify_extras(&g, 1.0).iter().all(|x| *x == 0.0));
    }

    /// The issue's paragraph, justified in a narrow frame: every line but
    /// the last ends at the right edge, the last stays as left aligned
    /// lays it out, and forced justification spreads it too (#952).
    #[test]
    fn justified_chinese_lines_end_at_the_right_edge() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut s = span(concat!(
            "据说开派祖师本是一个江湖相师，半生潦倒，郁郁不得志。在其四十九岁那年，",
            "云游四方，路经青云山，一眼便看出此山钟灵奇秀，聚天地灵气。"
        ));
        s.font_family = "WenQuanYi Zen Hei".into();
        let para = ParagraphStyle::default();
        let width = 31.0;
        let lay = |s: &TextSpan, align| {
            f.layout(&TextRequest {
                spans: std::slice::from_ref(s),
                frame: Some(Size::new(width, 200.0)),
                align,
                para: &para,
                on_path: None,
            })
        };
        let right = |l: &LineBox| l.edges.last().copied().unwrap_or(0.0);
        let left = |l: &LineBox| l.edges.first().copied().unwrap_or(0.0);
        let full = lay(&s, TextAlign::Justify);
        let plain = lay(&s, TextAlign::Left);
        assert!(full.lines.len() > 2, "{}", full.lines.len());
        assert_eq!(full.lines.len(), plain.lines.len());
        let (body, last) = full.lines.split_at(full.lines.len() - 1);
        for (l, p) in body.iter().zip(&plain.lines) {
            assert!((left(l) - left(p)).abs() < 1e-6);
            assert!(
                (right(l) - left(l) - width).abs() < 1e-6,
                "line ends at {} of {width}",
                right(l) - left(l)
            );
            // Left aligned, the same line stops short of the edge.
            assert!(right(p) - left(p) < width - 1e-3);
        }
        let plain_last = plain.lines.last().expect("lines");
        assert_eq!(last[0].edges, plain_last.edges);
        assert!(right(&last[0]) - left(&last[0]) < width - 1.0);
        let forced = lay(&s, TextAlign::ForceJustify);
        let forced_last = forced.lines.last().expect("lines");
        assert!((right(forced_last) - left(forced_last) - width).abs() < 1e-6);
        // Mixed Latin and Chinese lines fill the width too.
        s.text = "TraceDraw 支持中文排版 and Latin words 混合在同一行里面测试两端对齐".into();
        let mixed = lay(&s, TextAlign::Justify);
        assert!(mixed.lines.len() > 1);
        for l in &mixed.lines[..mixed.lines.len() - 1] {
            assert!((right(l) - left(l) - width).abs() < 1e-6);
        }
    }

    /// #5062: justified artistic text (no frame) spreads its lines to the
    /// widest one, all but the text's last line; forced justification
    /// spreads that one too. They were set flush left.
    #[test]
    fn justified_artistic_text_spreads_to_its_widest_line() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("aa bb cc\naaaa bbbb cccc dddd\nee ff gg hh\nii jj");
        let para = ParagraphStyle::default();
        let lay = |align| {
            f.layout(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: None,
                align,
                para: &para,
                on_path: None,
            })
        };
        let right = |l: &LineBox| l.edges.last().copied().unwrap_or(0.0);
        let left = |l: &LineBox| l.edges.first().copied().unwrap_or(0.0);
        let plain = lay(TextAlign::Left);
        let widest = plain.lines.iter().map(|l| right(l) - left(l)).fold(0.0, f64::max);
        let full = lay(TextAlign::Justify);
        assert_eq!(full.lines.len(), 4);
        for l in &full.lines[..3] {
            assert!((left(l) - left(&plain.lines[0])).abs() < 1e-6);
            assert!((right(l) - left(l) - widest).abs() < 0.05, "{} of {widest}", right(l) - left(l));
        }
        let last = &full.lines[3];
        assert!(right(last) - left(last) < widest - 1.0);
        let forced = lay(TextAlign::ForceJustify);
        let last = &forced.lines[3];
        assert!((right(last) - left(last) - widest).abs() < 0.05);
    }

    /// Full justification spreads a line ended by a line break
    /// (Shift+Enter) to the frame's width, as the paragraph's other lines
    /// (#6904: it was left as set); the paragraph's last line stays.
    #[test]
    fn a_line_ended_by_a_line_break_is_justified() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let para = ParagraphStyle::default();
        let lay = |text: &str| {
            f.layout(&TextRequest {
                spans: &[span(text)],
                frame: Some(Size::new(80.0, 100.0)),
                align: TextAlign::Justify,
                para: &para,
                on_path: None,
            })
        };
        for text in ["aa bb cc\u{2028}dd ee", "aa bb cc \u{2028}dd ee"] {
            let l = lay(text);
            let chars: Vec<char> = text.chars().collect();
            // The right end of the line's last letter.
            let right = |l: &TextLayout, i: usize| {
                let line = &l.lines[i];
                (line.start_char..line.end_char)
                    .zip(&line.ends)
                    .filter(|(c, _)| !chars[*c].is_whitespace() && chars[*c] != LINE_BREAK)
                    .map(|(_, e)| *e)
                    .fold(f64::MIN, f64::max)
            };
            if l.glyphs == 0 {
                return;
            }
            assert_eq!(l.lines.len(), 2, "{text:?}");
            assert!((right(&l, 0) - 80.0).abs() < 0.5, "{text:?}: first line ends at {}", right(&l, 0));
            assert!(right(&l, 1) < 40.0, "{text:?}: the last line stays as set");
        }
    }

    #[test]
    fn forced_justification_spreads_the_last_line_too() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp qq");
        let para = ParagraphStyle::default();
        let lay = |align| {
            f.layout(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: Some(Size::new(30.0, 100.0)),
                align,
                para: &para,
                on_path: None,
            })
        };
        let last_width = |l: &TextLayout| {
            let line = l.lines.last().expect("lines");
            line.edges.last().copied().unwrap_or(0.0) - line.edges.first().copied().unwrap_or(0.0)
        };
        let full = lay(TextAlign::Justify);
        let forced = lay(TextAlign::ForceJustify);
        assert!(full.lines.len() > 1);
        assert!(last_width(&forced) > last_width(&full) + 1.0);
        // No alignment lays out as left.
        assert_eq!(
            lay(TextAlign::None).baselines,
            lay(TextAlign::Left).baselines
        );
    }

    #[test]
    fn line_spacing_in_points_and_in_percent_of_the_size() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one\ntwo");
        let gap = |para: ParagraphStyle| {
            let l = f.layout(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: Some(Size::new(100.0, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            });
            l.lines[0].baseline - l.lines[1].baseline
        };
        let pts = gap(ParagraphStyle {
            leading_unit: tracedraw_core::LeadingUnit::Points,
            leading_pct: 36.0,
            ..ParagraphStyle::default()
        });
        assert!((pts - 36.0 * PT_MM).abs() < 1e-6, "{pts}");
        let size = s.size_pt * PT_MM;
        let pct = gap(ParagraphStyle {
            leading_unit: tracedraw_core::LeadingUnit::PercentPointSize,
            leading_pct: 150.0,
            ..ParagraphStyle::default()
        });
        assert!((pct - 1.5 * size).abs() < 1e-6, "{pct}");
    }

    /// #6689: a text read from a .cdr file at 100 % of the character
    /// height steps its lines by the face's ascent and descent alone; the
    /// face's line gap (Arial has one) set a thousand lines about 3 %
    /// longer than the file. Other texts keep the face's line height.
    #[test]
    fn a_cdr_texts_character_height_leaves_out_the_line_gap() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut checked = 0;
        for family in ["Liberation Sans", "FreeSans", "DejaVu Sans", "Inter", "Carlito", "Caladea"] {
            let mut s = span("one\ntwo");
            s.font_family = family.into();
            let m = f.metrics(&s);
            if m.line_height - m.char_height < 1e-3 {
                continue;
            }
            let gap = |para: ParagraphStyle| {
                let l = f.layout(&TextRequest {
                    spans: std::slice::from_ref(&s),
                    frame: Some(Size::new(100.0, 100.0)),
                    align: TextAlign::Left,
                    para: &para,
                    on_path: None,
                });
                l.lines[0].baseline - l.lines[1].baseline
            };
            let ours = gap(ParagraphStyle::default());
            assert!((ours - m.line_height).abs() < 1e-6, "{family}: {ours}");
            let cdr = gap(ParagraphStyle {
                leading_without_gap: true,
                ..ParagraphStyle::default()
            });
            assert!((cdr - m.char_height).abs() < 1e-6, "{family}: {cdr}");
            assert!(cdr < ours, "{family}");
            checked += 1;
        }
        assert!(checked > 0, "no face with a line gap");
    }

    /// #6845: a .cdr text's character height is the face's Windows
    /// ascent and descent. FreeSans asks for its typographic ascent and
    /// descent, a whole em against 1.2 em of Windows height, and a text
    /// read at 80 % set its lines a sixth too close, the letters on top
    /// of each other.
    #[test]
    fn a_cdr_texts_character_height_is_the_windows_height() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut s = span("one\ntwo");
        s.font_family = "FreeSans".into();
        let m = f.metrics(&s);
        if (m.ascent + m.descent - m.size).abs() > 1e-3 {
            return; // FreeSans is not installed
        }
        assert!((m.char_height - 1.2 * m.size).abs() < 1e-3, "{} of {}", m.char_height, m.size);
        let para = ParagraphStyle {
            leading_without_gap: true,
            leading_pct: 80.0,
            ..ParagraphStyle::default()
        };
        let l = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(100.0, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        let step = l.lines[0].baseline - l.lines[1].baseline;
        assert!((step - 0.96 * m.size).abs() < 1e-3, "{step} of {}", m.size);
    }

    /// A strike line or an underline crossing the letters fills with them:
    /// under the nonzero rule text is filled with, every point of a solid
    /// stem stays inside, whichever way the font winds its outlines
    /// (TrueType and CFF wind opposite ways, #1017).
    #[test]
    fn strike_lines_and_underlines_fill_with_the_letters_they_cross() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut checked = 0;
        for family in ["DejaVu Sans", "Inter", "FreeSans"] {
            let mut plain = span("I");
            plain.font_family = family.into();
            plain.size_pt = 72.0;
            let mut struck = plain.clone();
            struck.strikethrough = LineStyle::SingleThin;
            struck.underline = LineStyle::SingleThin;
            let bare = f.outline(&[plain]);
            let lined = f.outline(&[struck]);
            if bare.glyphs != 1 {
                continue;
            }
            let b = bare.path.bounding_box();
            let x = b.center().x;
            let mut inside_all = true;
            for i in 1..40 {
                let y = b.y0 + b.height() * i as f64 / 40.0;
                if lined.path.winding(Point::new(x, y)) == 0 {
                    inside_all = false;
                }
            }
            assert!(inside_all, "{family}: the lines cut holes in the stem");
            // The lines themselves are filled away from the letters too.
            let lb = lined.path.bounding_box();
            assert!(lb.x1 > b.x1, "{family}: {lb:?} {b:?}");
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn spans_only_laid_out_keep_their_room_but_are_not_drawn() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let whole = f.outline(&[span("ab"), span("cd")]);
        let mut hidden = span("ab");
        hidden.layout_only = true;
        let mut ul = span("cd");
        ul.underline = LineStyle::SingleThin;
        ul.layout_only = true;
        let part = f.outline(&[hidden, span("cd")]);
        let none = f.outline(&[span("ab"), ul]);
        // The visible letters stay where they are in the whole text.
        let wb = whole.path.bounding_box();
        let pb = part.path.bounding_box();
        assert!(pb.x0 > wb.x0 + 0.5, "{pb:?} {wb:?}");
        assert!((pb.x1 - wb.x1).abs() < 1e-6, "{pb:?} {wb:?}");
        assert_eq!(part.lines, whole.lines);
        // A hidden span draws neither its letters nor its underline.
        let nb = none.path.bounding_box();
        assert!(nb.x1 < wb.x1 - 0.5, "{nb:?} {wb:?}");
        assert_eq!(
            part.path.elements().len() + none.path.elements().len(),
            whole.path.elements().len()
        );
    }

    #[test]
    fn character_backgrounds_cover_their_characters() {
        if !has_fonts() {
            return;
        }
        install();
        let mut a = span("ab");
        a.background = Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(
            255, 255, 0,
        )));
        let b = span("cd");
        let kind = tracedraw_core::ShapeKind::Text {
            spans: vec![a, b],
            origin: Point::new(10.0, 20.0),
            frame: None,
            align: TextAlign::Left,
            para: ParagraphStyle::default(),
            on_path: None,
        };
        let rects = tracedraw_core::document::text_backgrounds(&kind);
        assert_eq!(rects.len(), 1);
        let r = rects[0].0;
        assert!((r.x0 - 10.0).abs() < 1e-6, "{r:?}");
        assert!(r.y0 < 20.0 && r.y1 > 20.0, "{r:?}");
        // The background stops where "cd" starts.
        let whole = tracedraw_core::document::text_outline::lines(
            &tracedraw_core::document::text_outline::TextRequest {
                spans: match &kind {
                    tracedraw_core::ShapeKind::Text { spans, .. } => spans,
                    _ => unreachable!(),
                },
                frame: None,
                align: TextAlign::Left,
                para: &ParagraphStyle::default(),
                on_path: None,
            },
        )
        .expect("lines");
        let end = whole[0].edges.last().copied().unwrap_or(0.0) + 10.0;
        assert!(r.x1 < end - 0.5, "{r:?} {end}");
    }

    /// #4192: a text's own box comes from the cached outline box, moved as
    /// its outline is, and matches the box of the outline itself for
    /// artistic and paragraph text.
    #[test]
    fn a_text_box_is_measured_without_its_outline() {
        if !has_fonts() {
            return;
        }
        install();
        for frame in [None, Some(tracedraw_core::geometry::Size::new(30.0, 20.0))] {
            let s = tracedraw_core::document::Shape::new(
                tracedraw_core::ShapeId(1),
                tracedraw_core::ShapeKind::Text {
                    spans: vec![span("Box 4192 gjq")],
                    origin: Point::new(10.0, 20.0),
                    frame,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            );
            let fast = s.local_bounds();
            let slow = s.local_path().bounding_box();
            for (a, b) in [
                (fast.x0, slow.x0),
                (fast.y0, slow.y0),
                (fast.x1, slow.x1),
                (fast.y1, slow.y1),
            ] {
                assert!((a - b).abs() < 1e-9, "{frame:?}: {fast:?} {slow:?}");
            }
        }
    }

    #[test]
    fn custom_hyphens_come_before_the_patterns() {
        hyphen::set_custom(vec![("zebracorn".into(), vec![3])]);
        assert_eq!(hyphen::break_points("Zebracorn"), vec![3]);
        hyphen::set_custom(Vec::new());
        assert_ne!(hyphen::break_points("zebracorn"), vec![3]);
    }

    fn frame_layout(
        f: &FontSystem,
        spans: &[TextSpan],
        para: &ParagraphStyle,
        w: f64,
    ) -> TextLayout {
        f.layout(&TextRequest {
            spans,
            frame: Some(Size::new(w, 200.0)),
            align: TextAlign::Left,
            para,
            on_path: None,
        })
    }

    #[test]
    fn paragraphs_with_their_own_alignment_and_spacing_lay_out_apart() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut kind = tracedraw_core::ShapeKind::Text {
            spans: vec![span("left\nright")],
            origin: Point::ZERO,
            frame: Some(Size::new(100.0, 100.0)),
            align: TextAlign::Left,
            para: ParagraphStyle::default(),
            on_path: None,
        };
        let plain = match &kind {
            tracedraw_core::ShapeKind::Text { spans, para, .. } => {
                frame_layout(f, spans, para, 100.0)
            }
            _ => unreachable!(),
        };
        // The second paragraph right aligned, with 4 mm before it.
        tracedraw_core::paragraphs::edit_paragraph_formats(&mut kind, Some((7, 7)), |p| {
            p.align = TextAlign::Right;
            p.space_before = 4.0;
        });
        let tracedraw_core::ShapeKind::Text { spans, para, .. } = &kind else {
            unreachable!()
        };
        let l = frame_layout(f, spans, para, 100.0);
        assert_eq!(l.baselines.len(), 2);
        // The first paragraph is where it was, at the left.
        assert!((l.baselines[0].0 - plain.baselines[0].0).abs() < 1e-9);
        assert!((l.baselines[0].1 - plain.baselines[0].1).abs() < 1e-9);
        // The second one ends at the right edge and is 4 mm lower.
        let right_end = l.lines[1].edges.last().copied().unwrap_or(0.0);
        assert!((right_end - 100.0).abs() < 0.05, "{right_end}");
        assert!(l.baselines[1].0 > 50.0);
        assert!((plain.baselines[1].1 - l.baselines[1].1 - 4.0).abs() < 1e-6);
    }

    /// The space before and after a paragraph in percent of the
    /// character height, as the reference program gives them: before
    /// 150 % is half a line more than the line spacing, after 131 % of
    /// the paragraph above 1.31 lines more, at any size (#2613).
    #[test]
    fn paragraph_space_in_percent_of_the_character_height() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let gap = |size: f64, before: Option<f64>, after: Option<f64>| {
            let mut sp = span("one\ntwo");
            sp.size_pt = size;
            let mut kind = tracedraw_core::ShapeKind::Text {
                spans: vec![sp],
                origin: Point::ZERO,
                frame: Some(Size::new(100.0, 200.0)),
                align: TextAlign::Left,
                para: ParagraphStyle {
                    space_after_pct: after,
                    ..ParagraphStyle::default()
                },
                on_path: None,
            };
            tracedraw_core::paragraphs::edit_paragraph_formats(&mut kind, Some((4, 4)), |p| {
                p.space_before_pct = before;
            });
            let tracedraw_core::ShapeKind::Text { spans, para, .. } = &kind else {
                unreachable!()
            };
            let l = frame_layout(f, spans, para, 100.0);
            assert_eq!(l.baselines.len(), 2);
            l.baselines[0].1 - l.baselines[1].1
        };
        for size in [12.0, 30.0] {
            let plain = gap(size, None, None);
            assert!(plain > 0.0);
            // 100 % before and 0 % after: no room.
            assert!((gap(size, Some(100.0), Some(0.0)) - plain).abs() < 1e-6);
            let before = gap(size, Some(150.0), None);
            assert!(
                (before - plain * 1.5).abs() < 1e-6,
                "{size}: {before} {plain}"
            );
            let after = gap(size, None, Some(131.0));
            assert!(
                (after - plain * 2.31).abs() < 1e-6,
                "{size}: {after} {plain}"
            );
        }
    }

    fn wrap_square(
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        side: tracedraw_core::WrapSide,
    ) -> WrapRegion {
        WrapRegion::from_path(
            &Rect::new(x0, y0, x1, y1).to_path(0.01),
            tracedraw_core::TextWrap {
                mode: tracedraw_core::WrapMode::Square,
                side,
                offset: 1.0,
            },
        )
        .unwrap()
    }

    /// #4366: a tab ending a line still draws its leader up to the stop,
    /// as when text follows it.
    #[test]
    fn a_tab_at_the_end_of_a_line_draws_its_leader() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let plain = ParagraphStyle {
            tabs: vec![TabStop::new(80.0, TabKind::Left)],
            ..ParagraphStyle::default()
        };
        let mut dotted = plain.clone();
        dotted.tabs[0].leader = Some('.');
        for text in ["Mango\t", "Mango\t\nKiwi\t"] {
            let count = |p: &ParagraphStyle| {
                let l = frame_layout(f, &[span(text)], p, 100.0);
                l.path.elements().len()
            };
            assert!(count(&dotted) > count(&plain) + 20, "{text:?}");
        }
    }

    /// Paragraph text with a right and a decimal stop: the prices end at
    /// the right stop, the decimal commas line up on the other, and a
    /// leader fills the gap with dots (#1852).
    #[test]
    fn right_and_decimal_tabs_line_up_prices() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let text = "Mango\t89,-\nRaspberry Sorbet\t890,-";
        let s = span(text);
        let caret_x = |l: &TextLayout, i: usize| l.caret(i).map(|c| c.0).unwrap_or(f64::NAN);
        let ends = |kind: TabKind| {
            let para = ParagraphStyle {
                tabs: vec![TabStop::new(80.0, kind)],
                ..ParagraphStyle::default()
            };
            let l = frame_layout(f, std::slice::from_ref(&s), &para, 100.0);
            // Line one: "89,-" is chars 6..10; line two: "890,-" 28..33.
            (
                caret_x(&l, 6),
                caret_x(&l, 8),
                caret_x(&l, 10),
                caret_x(&l, 28),
                caret_x(&l, 31),
                caret_x(&l, 33),
            )
        };
        let close = |a: f64, b: f64| (a - b).abs() < 0.05;
        let (_, _, e1, _, _, e2) = ends(TabKind::Right);
        assert!(close(e1, 80.0) && close(e2, 80.0), "{e1} {e2}");
        let (_, c1, _, _, c2, _) = ends(TabKind::Decimal);
        assert!(close(c1, 80.0) && close(c2, 80.0), "{c1} {c2}");
        let (s1, _, _, s2, _, _) = ends(TabKind::Left);
        assert!(close(s1, 80.0) && close(s2, 80.0), "{s1} {s2}");
        let (s1, _, e1, _, _, _) = ends(TabKind::Center);
        assert!(close((s1 + e1) / 2.0, 80.0), "{s1} {e1}");
        // A leader draws more than the text without one.
        let plain = ParagraphStyle {
            tabs: vec![TabStop::new(80.0, TabKind::Right)],
            ..ParagraphStyle::default()
        };
        let mut dotted = plain.clone();
        dotted.tabs[0].leader = Some('.');
        let count = |p: &ParagraphStyle| {
            let l = frame_layout(f, std::slice::from_ref(&s), p, 100.0);
            l.path.elements().len()
        };
        assert!(count(&dotted) > count(&plain) + 20);
        // No stops: the text after a tab starts on the default grid.
        let l = frame_layout(f, &[span("a\tb")], &ParagraphStyle::default(), 100.0);
        let step = tracedraw_core::default_tab_step();
        assert!(close(caret_x(&l, 2), step), "{}", caret_x(&l, 2));
    }

    fn words(n: usize) -> TextSpan {
        span(&vec!["word"; n].join(" "))
    }

    #[test]
    fn paragraph_text_flows_around_a_wrap_object() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = words(120);
        let plain = ParagraphStyle::default();
        let free = frame_layout(f, std::slice::from_ref(&s), &plain, 100.0);
        // A square in the middle of the frame, 20 to 40 mm down: lines
        // beside it come in two parts, none crosses it.
        let mut para = ParagraphStyle::default();
        para.flow = tracedraw_core::text_flow::FrameFlow::new(
            vec![wrap_square(
                40.0,
                -40.0,
                60.0,
                -20.0,
                tracedraw_core::WrapSide::Straddle,
            )],
            None,
        );
        let l = frame_layout(f, std::slice::from_ref(&s), &para, 100.0);
        assert!(l.lines.len() > free.lines.len());
        let mut split_rows = 0;
        for line in &l.lines {
            let (x0, x1) = (line.edges[0], line.edges.last().copied().unwrap_or(0.0));
            let band = (line.baseline - line.descent, line.baseline + line.ascent);
            if band.0 < -19.0 && band.1 > -41.0 {
                // Beside the square: wholly left of 39 or right of 61.
                assert!(
                    x1 <= 39.0 + 0.05 || x0 >= 61.0 - 0.05,
                    "{x0}..{x1} at {band:?}"
                );
                if x0 >= 61.0 - 0.05 {
                    split_rows += 1;
                }
            }
        }
        assert!(split_rows >= 2, "{split_rows}");
        // The text keeps its order: carets run on through both halves.
        let starts: Vec<usize> = l.lines.iter().map(|l| l.start_char).collect();
        assert!(starts.windows(2).all(|w| w[0] < w[1]));
        // Hit testing finds the right half of a split row.
        let right = l.lines.iter().find(|l| l.edges[0] >= 61.0 - 0.05).unwrap();
        let hit = l
            .hit_char(Point::new(right.edges[1], right.baseline))
            .unwrap();
        assert!(
            hit >= right.start_char && hit <= right.end_char,
            "{hit} {right:?}"
        );
    }

    #[test]
    fn wrap_sides_keep_the_text_left_right_or_above_and_below() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = words(120);
        let band = |side| {
            let mut para = ParagraphStyle::default();
            para.flow = tracedraw_core::text_flow::FrameFlow::new(
                vec![wrap_square(40.0, -40.0, 60.0, -20.0, side)],
                None,
            );
            let l = frame_layout(f, std::slice::from_ref(&s), &para, 100.0);
            l.lines
                .iter()
                .filter(|line| {
                    line.baseline - line.descent < -19.0 && line.baseline + line.ascent > -41.0
                })
                .map(|line| (line.edges[0], line.edges.last().copied().unwrap_or(0.0)))
                .collect::<Vec<_>>()
        };
        let left = band(tracedraw_core::WrapSide::Left);
        assert!(
            !left.is_empty() && left.iter().all(|(_, x1)| *x1 <= 39.05),
            "{left:?}"
        );
        let right = band(tracedraw_core::WrapSide::Right);
        assert!(
            !right.is_empty() && right.iter().all(|(x0, _)| *x0 >= 60.95),
            "{right:?}"
        );
        // Above and below: no line at the square's height at all.
        assert!(band(tracedraw_core::WrapSide::AboveBelow).is_empty());
    }

    /// The first line's indent counts from where the line starts, also
    /// beside an object the text wraps around (#1110).
    #[test]
    fn the_first_line_indent_holds_beside_a_wrap_object() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = words(120);
        let starts = |square: (f64, f64), side, indent: f64| {
            let mut para = ParagraphStyle {
                first_line_indent: indent,
                ..ParagraphStyle::default()
            };
            para.flow = tracedraw_core::text_flow::FrameFlow::new(
                vec![wrap_square(square.0, -15.0, square.1, 5.0, side)],
                None,
            );
            let l = frame_layout(f, std::slice::from_ref(&s), &para, 100.0);
            l.lines
                .iter()
                .take(3)
                .map(|l| l.edges[0])
                .collect::<Vec<_>>()
        };
        let close = |a: f64, b: f64| (a - b).abs() < 0.05;
        // An object at the left: the lines start past it (and the 1 mm
        // offset), the first one 10 mm further in.
        let left = starts((-5.0, 20.0), tracedraw_core::WrapSide::Straddle, 10.0);
        assert!(close(left[0], 31.0) && close(left[1], 21.0), "{left:?}");
        // Text on the right of an object in the middle: the same.
        let right = starts((40.0, 60.0), tracedraw_core::WrapSide::Right, 10.0);
        assert!(close(right[0], 71.0) && close(right[1], 61.0), "{right:?}");
        // Beside it on both sides only the first part is indented.
        let both = starts((40.0, 60.0), tracedraw_core::WrapSide::Straddle, 10.0);
        assert!(
            close(both[0], 10.0) && close(both[1], 61.0) && close(both[2], 0.0),
            "{both:?}"
        );
        // A hanging indent does not reach back over the object.
        let hanging = starts((-5.0, 20.0), tracedraw_core::WrapSide::Straddle, -5.0);
        assert!(close(hanging[0], 21.0), "{hanging:?}");
    }

    #[test]
    fn the_page_baseline_grid_lines_up_frames_at_different_heights() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one\ntwo\nthree");
        // Grid lines at y = 1.3 + 5k in the frame's layout space (the page
        // grid seen from this frame).
        let mut para = ParagraphStyle {
            baseline_grid_mm: 5.0,
            ..ParagraphStyle::default()
        };
        para.flow = tracedraw_core::text_flow::FrameFlow::new(Vec::new(), Some((1.3, 5.0)));
        let l = frame_layout(f, std::slice::from_ref(&s), &para, 100.0);
        assert_eq!(l.baselines.len(), 3);
        for (_, y) in &l.baselines {
            let k = (y - 1.3) / 5.0;
            assert!((k - k.round()).abs() < 1e-6, "{y}");
        }
    }

    #[test]
    fn baseline_grid_snaps_every_baseline_to_the_pitch() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one\ntwo\nthree");
        let para = ParagraphStyle {
            baseline_grid_mm: 5.0,
            ..ParagraphStyle::default()
        };
        let l = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(100.0, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert_eq!(l.baselines.len(), 3);
        let mut prev = 0.0;
        for (_, y) in &l.baselines {
            assert!(*y < prev, "baselines go down: {:?}", l.baselines);
            let k = -y / 5.0;
            assert!(
                (k - k.round()).abs() < 1e-6 && k.round() >= 1.0,
                "baseline {y} is not on the 5 mm grid: {:?}",
                l.baselines
            );
            prev = *y;
        }
        assert!(!l.overflow);
        assert_eq!(l.fitted_chars, 13);
        // Without the grid the same text has baselines off the grid
        // (12 pt lines are about 5.9 mm apart, the first one one ascent down).
        let free = ParagraphStyle::default();
        let l2 = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(100.0, 100.0)),
            align: TextAlign::Left,
            para: &free,
            on_path: None,
        });
        assert_eq!(l2.baselines.len(), 3);
        assert!(l2.baselines.iter().any(|(_, y)| {
            let k = -y / 5.0;
            (k - k.round()).abs() > 1e-3
        }));
        // Snapping never moves a baseline up.
        for (a, b) in l.baselines.iter().zip(&l2.baselines) {
            assert!(a.1 <= b.1 + 1e-9, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn fitted_chars_counts_what_the_frame_holds() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("one\ntwo\nthree");
        let para = ParagraphStyle::default();
        // Artistic text: everything fits by definition.
        assert_eq!(f.outline(std::slice::from_ref(&s)).fitted_chars, 13);
        // A frame tall enough for one 12 pt line only.
        let l = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(60.0, 6.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert!(l.overflow);
        assert_eq!(
            l.fitted_chars, 4,
            "\"one\\n\" fits, \"two\" starts the overflow"
        );
        let (head, tail) = tracedraw_core::split_spans_at(std::slice::from_ref(&s), l.fitted_chars);
        assert_eq!(head[0].text, "one\n");
        assert_eq!(tail[0].text, "two\nthree");
        // A frame that holds everything reports the full count.
        let l = f.layout(&TextRequest {
            spans: std::slice::from_ref(&s),
            frame: Some(Size::new(60.0, 100.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert!(!l.overflow);
        assert_eq!(l.fitted_chars, 13);
    }

    #[test]
    fn fitted_chars_splits_inside_a_wrapped_paragraph_and_across_spans() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let a = span("aaaa bbbb ");
        let mut b = span("cccc dddd eeee");
        b.underline = LineStyle::SingleThin;
        let spans = vec![a, b];
        let para = ParagraphStyle::default();
        let one_line = f.outline(&[span("aaaa bbbb")]);
        // Width for one word pair per line, height for two lines.
        let l = f.layout(&TextRequest {
            spans: &spans,
            frame: Some(Size::new(one_line.bounds.width() + 1.0, 11.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        assert!(l.overflow);
        assert_eq!(
            l.fitted_chars, 20,
            "two lines of two words: 'aaaa bbbb ' + 'cccc dddd ' = 20 chars"
        );
        let (head, tail) = tracedraw_core::split_spans_at(&spans, l.fitted_chars);
        assert_eq!(head.len(), 2);
        assert_eq!(head[1].text, "cccc dddd ");
        assert!(head[1].underline.is_on());
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].text, "eeee");
        assert!(tail[0].underline.is_on());
    }

    #[test]
    fn text_on_path_follows_the_curve() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let s = span("curve");
        let para = ParagraphStyle::default();
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((0.0, 50.0));
        let tp = TextOnPath {
            path: p,
            offset: 0.0,
            distance: 0.0,
            mirror: false,
            ..Default::default()
        };
        let l = f.layout(&TextRequest {
            spans: &[s],
            frame: None,
            align: TextAlign::Left,
            para: &para,
            on_path: Some(&tp),
        });
        let b = l.path.bounding_box();
        assert!(
            b.height() > b.width(),
            "vertical path should give tall text: {b:?}"
        );
    }

    /// A character moved sideways on text fitted to a path goes that far
    /// along the path, turned with it: on a vertical path it goes up, not
    /// off to the side (#3252).
    #[test]
    fn a_character_moved_sideways_on_a_path_moves_along_it() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((0.0, 100.0));
        let tp = TextOnPath {
            path: p,
            ..Default::default()
        };
        let para = ParagraphStyle::default();
        let box_of = |shift: f64| {
            let mut a = span("I");
            a.offset_x_pct = shift;
            f.layout(&TextRequest {
                spans: &[a],
                frame: None,
                align: TextAlign::Left,
                para: &para,
                on_path: Some(&tp),
            })
            .path
            .bounding_box()
        };
        let still = box_of(0.0);
        // Half the font size along the path.
        let moved = box_of(50.0);
        let size = span("I").size_pt * PT_MM;
        assert!(
            (moved.y0 - still.y0 - size / 2.0).abs() < 0.05,
            "{still:?} {moved:?}"
        );
        assert!((moved.x0 - still.x0).abs() < 0.05, "{still:?} {moved:?}");
    }

    fn on_path(f: &FontSystem, text: &str, tp: &TextOnPath, align: TextAlign) -> BezPath {
        let s = span(text);
        f.layout(&TextRequest {
            spans: &[s],
            frame: None,
            align,
            para: &ParagraphStyle::default(),
            on_path: Some(tp),
        })
        .path
    }

    #[test]
    fn mirrored_text_on_a_path_reads_along_its_other_side() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((100.0, 0.0));
        let mut tp = TextOnPath {
            path: line,
            offset: 0.0,
            distance: 2.0,
            mirror: false,
            ..Default::default()
        };
        let above = on_path(f, "Fit", &tp, TextAlign::Center);
        tp.mirror = true;
        let below = on_path(f, "Fit", &tp, TextAlign::Center);
        // The same letters turned half round about the line's middle: in
        // order when the page is turned, 2 mm below the line.
        let turned = Affine::translate((100.0, 0.0)) * Affine::scale(-1.0) * above.clone();
        assert_eq!(below.elements().len(), turned.elements().len());
        let ends = |p: &BezPath| -> Vec<Point> {
            p.elements().iter().filter_map(|e| e.end_point()).collect()
        };
        for (a, b) in ends(&below).iter().zip(ends(&turned).iter()) {
            assert!((*a - *b).hypot() < 1e-6, "{a:?} {b:?}");
        }
        assert!(above.bounding_box().y0 > 1.5);
        assert!(below.bounding_box().y1 < -1.5);
    }

    fn flat_line() -> BezPath {
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((100.0, 0.0));
        line
    }

    #[test]
    fn the_letters_line_on_the_path_follows_the_vertical_placement() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut tp = TextOnPath {
            path: flat_line(),
            ..Default::default()
        };
        let base = on_path(f, "Hxg", &tp, TextAlign::Left).bounding_box();
        // Baseline: "g" hangs below, "H" stands above.
        assert!(base.y0 < -0.3 && base.y1 > 2.0, "{base:?}");
        tp.vertical = PathTextVertical::Ascender;
        let asc = on_path(f, "Hxg", &tp, TextAlign::Left).bounding_box();
        assert!(asc.y1 <= 0.05 && asc.y1 > -1.5, "{asc:?}");
        tp.vertical = PathTextVertical::Descender;
        let desc = on_path(f, "Hxg", &tp, TextAlign::Left).bounding_box();
        assert!(desc.y0 >= -0.05 && desc.y0 < 1.0, "{desc:?}");
        tp.vertical = PathTextVertical::Center;
        let mid = on_path(f, "Hxg", &tp, TextAlign::Left).bounding_box();
        assert!(mid.y0 < 0.0 && mid.y1 > 0.0, "{mid:?}");
        assert!((mid.y0 + mid.y1).abs() < base.height() * 0.5, "{mid:?}");
    }

    #[test]
    fn single_mirrors_flip_the_letters_and_both_turn_them_round() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let mut tp = TextOnPath {
            path: flat_line(),
            distance: 2.0,
            ..Default::default()
        };
        let plain = on_path(f, "L", &tp, TextAlign::Left);
        // Vertical mirror: the same letter upside down below the line.
        tp.set_mirrors(false, true);
        let v = on_path(f, "L", &tp, TextAlign::Left);
        let flipped = Affine::scale_non_uniform(1.0, -1.0) * plain.clone();
        let ends = |p: &BezPath| -> Vec<Point> {
            p.elements().iter().filter_map(|e| e.end_point()).collect()
        };
        for (a, b) in ends(&v).iter().zip(ends(&flipped).iter()) {
            assert!((*a - *b).hypot() < 1e-6, "{a:?} {b:?}");
        }
        // Horizontal mirror: above the line, reading from its end.
        tp.set_mirrors(true, false);
        let h = on_path(f, "L", &tp, TextAlign::Left).bounding_box();
        assert!(h.y0 > 1.5 && h.x1 > 95.0, "{h:?}");
        // Both: the old mirror, turned half round below the line.
        tp.set_mirrors(true, true);
        let both = on_path(f, "L", &tp, TextAlign::Left).bounding_box();
        assert!(both.y1 < -1.5 && both.x1 > 95.0, "{both:?}");
        assert_eq!(tp.mirrors(), (true, true));
    }

    #[test]
    fn upright_and_skewed_letters_keep_their_strokes_straight() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        // A 45 degree line.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((100.0, 100.0));
        let mut tp = TextOnPath {
            path: line,
            ..Default::default()
        };
        let straight = f.outline(&[span("I")]).path.bounding_box();
        let rotated = on_path(f, "I", &tp, TextAlign::Left).bounding_box();
        tp.orientation = PathTextOrientation::Upright;
        let upright = on_path(f, "I", &tp, TextAlign::Left).bounding_box();
        // Upright: the letter keeps its own size; turned, its box grows.
        assert!(
            (upright.width() - straight.width()).abs() < 1e-6,
            "{upright:?}"
        );
        assert!(
            (upright.height() - straight.height()).abs() < 1e-6,
            "{upright:?}"
        );
        assert!(rotated.width() > straight.width() + 1.0, "{rotated:?}");
        // Vertical skew keeps the height; horizontal skew keeps the width
        // of each horizontal slice and leans the letter.
        tp.orientation = PathTextOrientation::VerticalSkew;
        let vs = on_path(f, "I", &tp, TextAlign::Left).bounding_box();
        assert!((vs.width() - straight.width()).abs() < 1e-6, "{vs:?}");
        assert!(vs.height() > straight.height(), "{vs:?}");
        tp.orientation = PathTextOrientation::HorizontalSkew;
        let hs = on_path(f, "I", &tp, TextAlign::Left).bounding_box();
        assert!((hs.height() - straight.height()).abs() < 1e-6, "{hs:?}");
        assert!(hs.width() > straight.width() + 1.0, "{hs:?}");
    }

    #[test]
    fn radial_letters_line_up_with_the_middle_of_the_path() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        // An L: along the bottom, then up the right side. Near its start
        // the middle of the box is up and to the right, on the side the
        // letters stand on, so a radial letter leans its top towards it;
        // a turned one stands straight on the flat bottom.
        let mut l = BezPath::new();
        l.move_to((0.0, 0.0));
        l.line_to((100.0, 0.0));
        l.line_to((100.0, 100.0));
        let mut tp = TextOnPath {
            path: l,
            ..Default::default()
        };
        let straight = f.outline(&[span("I")]).path.bounding_box();
        let turned = on_path(f, "I", &tp, TextAlign::Left).bounding_box();
        assert!((turned.width() - straight.width()).abs() < 1e-6);
        tp.orientation = PathTextOrientation::Radial;
        let radial = on_path(f, "I", &tp, TextAlign::Left);
        let b = radial.bounding_box();
        assert!(b.width() > straight.width() + 1.0, "{b:?}");
        // The highest point is right of the lowest one.
        let pts: Vec<Point> = radial
            .elements()
            .iter()
            .filter_map(|e| e.end_point())
            .collect();
        let top = pts.iter().copied().fold(pts[0], |a, p| if p.y > a.y { p } else { a });
        let bottom = pts.iter().copied().fold(pts[0], |a, p| if p.y < a.y { p } else { a });
        assert!(top.x > bottom.x, "{top:?} {bottom:?}");
    }

    #[test]
    fn a_text_refitted_to_another_path_of_the_same_kind_is_laid_out_again() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        let e = |cx: f64| {
            tracedraw_core::geometry::Ellipse::new((cx, 0.0), (40.0, 20.0), 0.0).to_path(0.01)
        };
        let s = span("same");
        let para = ParagraphStyle::default();
        let first = TextOnPath {
            path: e(0.0),
            ..Default::default()
        };
        let second = TextOnPath {
            path: e(200.0),
            ..Default::default()
        };
        assert_eq!(first.path.elements().len(), second.path.elements().len());
        let out = |tp: &TextOnPath| {
            f.outline_cached(&TextRequest {
                spans: std::slice::from_ref(&s),
                frame: None,
                align: TextAlign::Left,
                para: &para,
                on_path: Some(tp),
            })
            .bounding_box()
        };
        let a = out(&first);
        let b = out(&second);
        assert!(b.x0 > a.x1, "{a:?} {b:?}");
    }

    #[test]
    fn text_on_a_closed_path_continues_past_its_start() {
        if !has_fonts() {
            return;
        }
        let f = fonts();
        // A 100 mm square from the origin, counter-clockwise; the text
        // starts 5 mm before the end of the last side.
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((100.0, 0.0));
        path.line_to((100.0, 100.0));
        path.line_to((0.0, 100.0));
        path.close_path();
        let tp = TextOnPath {
            path,
            offset: 395.0,
            distance: 0.0,
            mirror: false,
            ..Default::default()
        };
        let b = on_path(f, "MMMMMM", &tp, TextAlign::Left).bounding_box();
        // On along the first side, not heaped at the corner.
        assert!(b.x1 > 10.0, "{b:?}");
        assert!(b.y1 < 10.0, "{b:?}");
    }

    /// The bundled interface font (SIL Open Font License).
    const SELAWIK: &[u8] =
        include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Regular.ttf");

    /// The characters of code page 1252's places 0x80 to 0x9F go by
    /// either name: a font that maps one draws text holding the other,
    /// one for one (#1358).
    #[test]
    fn code_page_1252_places_go_by_either_name() {
        assert_eq!(cp1252_twin('\u{82}'), Some('\u{201A}'));
        assert_eq!(cp1252_twin('\u{201A}'), Some('\u{82}'));
        assert_eq!(cp1252_twin('\u{2122}'), Some('\u{99}'));
        // The places the page leaves empty have one name only.
        assert_eq!(cp1252_twin('\u{81}'), None);
        assert_eq!(cp1252_twin('A'), None);
        assert_eq!(cp1252_twin('\u{0B95}'), None);
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let quote = face
            .glyph_index('\u{201A}')
            .expect("the font has the quote");
        assert!(face.glyph_index('\u{82}').is_none());
        assert_eq!(face_glyph(&face, '\u{82}'), Some(quote));
        assert_eq!(
            cp1252_remapped(&face, "a\u{82}b").as_deref(),
            Some("a\u{201A}b")
        );
        assert_eq!(cp1252_remapped(&face, "a\u{201A}b"), None);
        // Laid out, the code draws the quote, not a stand-in's box.
        let fonts = system_with(&[SELAWIK]);
        let family = fonts.families().first().cloned().expect("family");
        let drawn = |text: &str| {
            fonts
                .outline(&[TextSpan::new(text, &family, 24.0)])
                .path
                .elements()
                .len()
        };
        assert_eq!(drawn("\u{82}"), drawn("\u{201A}"));
        assert!(drawn("\u{82}") > 0);
    }
    /// A variable font (weight 300 to 700, 300 by default) with letters
    /// Selawik lacks ("Ĉ") and without one it has (U+0336).
    const QUICKSAND: &[u8] = include_bytes!("../testdata/Quicksand-VF.ttf");

    pub(crate) fn system_with(files: &[&[u8]]) -> FontSystem {
        let mut db = fontdb::Database::new();
        for f in files {
            db.load_font_data(f.to_vec());
        }
        FontSystem::from_db(db)
    }

    /// #4192: a drawing of thousands of labels keeps every label's
    /// outline, and the count of points kept follows what is held.
    #[test]
    fn thousands_of_labels_stay_shaped() {
        let f = system_with(&[SELAWIK]);
        let family = f.families().first().cloned().expect("family");
        let labels: Vec<[TextSpan; 1]> = (0..3000)
            .map(|k| [TextSpan::new(&format!("R{k}"), &family, 8.0)])
            .collect();
        static PARA: std::sync::LazyLock<ParagraphStyle> =
            std::sync::LazyLock::new(ParagraphStyle::default);
        fn req(spans: &[TextSpan; 1]) -> TextRequest<'_> {
            TextRequest {
                spans: spans.as_slice(),
                frame: None,
                align: TextAlign::Left,
                para: &PARA,
                on_path: None,
            }
        }
        let mut points = 0;
        for l in &labels {
            points += f.outline_cached(&req(l)).elements().len().max(1);
        }
        let kept: usize = f.cache.iter().map(|c| c.read().expect("cache").outlines.len()).sum();
        assert_eq!(kept, labels.len());
        let key = FontSystem::cache_key(&req(&labels[0]));
        assert!(f.shard(key).read().expect("cache").outlines.contains_key(&key));
        assert_eq!(f.cached_points.load(Ordering::Relaxed), points);
    }

    /// #6083: the key, written as raw numbers rather than formatted
    /// text, still tells apart texts that lay out differently: fractional
    /// sizes and frames, where one span ends and the next begins, and
    /// where one feature name ends and the next begins.
    #[test]
    fn cache_keys_keep_fractions_and_span_ends_apart() {
        let para = ParagraphStyle::default();
        let key = |spans: &[TextSpan], frame: Option<Size>| {
            FontSystem::cache_key(&TextRequest { spans, frame, align: TextAlign::Left, para: &para, on_path: None })
        };
        let one = |t: &str, size: f64| TextSpan::new(t, "Sans", size);
        let base = key(&[one("abc", 12.0)], None);
        assert_eq!(base, key(&[one("abc", 12.0)], None));
        assert_ne!(base, key(&[one("abc", 12.000_001)], None));
        assert_ne!(base, key(&[one("abc", 12.0)], Some(Size::new(30.0, 40.0))));
        assert_ne!(
            key(&[one("abc", 12.0)], Some(Size::new(30.0, 40.0))),
            key(&[one("abc", 12.0)], Some(Size::new(30.0, 40.000_001)))
        );
        assert_ne!(
            key(&[one("ab", 12.0), one("c", 12.0)], None),
            key(&[one("a", 12.0), one("bc", 12.0)], None)
        );
        assert_ne!(key(&[one("abc", 12.0)], None), key(&[one("ab", 12.0), one("c", 12.0)], None));
        let mut a = one("abc", 12.0);
        a.font_family = "Sans A".into();
        let mut b = one("abc", 12.0);
        b.font_family = "Sans".into();
        b.text = " Aabc".into();
        assert_ne!(key(&[a.clone()], None), key(&[b], None));
        let mut f1 = a.clone();
        f1.features = vec!["smcp".into(), "liga".into()];
        let mut f2 = a.clone();
        f2.features = vec!["smcpliga".into()];
        assert_ne!(key(&[f1], None), key(&[f2], None));
        let mut l = a.clone();
        l.layout_only = true;
        assert_ne!(key(&[a.clone()], None), key(&[l.clone()], None));
        let unpainted = |spans: &[TextSpan]| {
            FontSystem::key_of(&TextRequest { spans, frame: None, align: TextAlign::Left, para: &para, on_path: None }, false, tracedraw_core::default_tab_step().to_bits())
        };
        assert_eq!(unpainted(&[a]), unpainted(&[l]));
    }

    /// #4953: the parts of one text painted in different colours (the
    /// layout part and each paint part) are shaped once.
    #[test]
    fn paint_parts_of_one_text_share_the_shaping() {
        let f = system_with(&[SELAWIK]);
        let family = f.families().first().cloned().expect("family");
        let para = ParagraphStyle::default();
        let shown = [TextSpan::new("Two colours here", &family, 10.0)];
        let mut layout = shown.clone();
        layout[0].layout_only = true;
        fn mk<'a>(s: &'a [TextSpan], para: &'a ParagraphStyle) -> TextRequest<'a> {
            TextRequest { spans: s, frame: Some(Size::new(30.0, 40.0)), align: TextAlign::Left, para, on_path: None }
        }
        let req = |s| mk(s, &para);
        let a = f.layout(&req(&shown));
        assert_eq!(f.shaped.lock().expect("shaped").map.len(), 1);
        let b = f.layout(&req(&layout));
        assert_eq!(f.shaped.lock().expect("shaped").map.len(), 1);
        assert_eq!(a.bounds, b.bounds);
        assert_eq!(a.fitted_chars, b.fitted_chars);
    }

    #[test]
    fn prepared_outline_keys_match_exact_lookups_and_keep_paint_parts_distinct() {
        let fonts = system_with(&[SELAWIK]);
        let family = fonts.families().first().cloned().expect("family");
        let para = ParagraphStyle::default();
        let mut spans = [
            TextSpan::new("One\t", &family, 10.0),
            TextSpan::new("two", &family, 10.0),
        ];
        spans[1].italic = true;
        let mut paint_part = spans.clone();
        paint_part[0].layout_only = true;
        let first = TextRequest {
            spans: &spans,
            frame: Some(Size::new(80.0, 30.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        let second = TextRequest { spans: &paint_part, ..first };
        let tab_step = tracedraw_core::default_tab_step().to_bits();
        let first_key = FontSystem::key_of(&first, true, tab_step);
        let second_key = FontSystem::key_of(&second, true, tab_step);
        assert_ne!(first_key, second_key);
        let different_tab_step = (f64::from_bits(tab_step) + 1.0).to_bits();
        assert_ne!(first_key, FontSystem::key_of(&first, true, different_tab_step));
        for (req, key) in [(first, first_key), (second, second_key)] {
            assert_eq!(fonts.measured_keyed(&req, key), fonts.measured(&req));
            assert!(Arc::ptr_eq(&fonts.cached_keyed(&req, key).0, &fonts.outline_cached(&req)));
        }
    }

    /// #4944: measuring texts for their bounds never pushes a drawn
    /// outline out of the cache: with the budget full, the boxes are kept
    /// apart from the outlines.
    #[test]
    fn measuring_texts_keeps_the_drawn_outlines() {
        let f = system_with(&[SELAWIK]);
        let family = f.families().first().cloned().expect("family");
        let para = ParagraphStyle::default();
        let drawn = [TextSpan::new("Drawn", &family, 10.0)];
        fn mk<'a>(s: &'a [TextSpan], para: &'a ParagraphStyle) -> TextRequest<'a> {
            TextRequest { spans: s, frame: None, align: TextAlign::Left, para, on_path: None }
        }
        let req = |s| mk(s, &para);
        let kept = f.outline_cached(&req(&drawn));
        // As if the outlines kept had filled the budget.
        f.cached_points.store(OUTLINE_POINTS_KEPT, Ordering::Relaxed);
        let points = OUTLINE_POINTS_KEPT;
        let measured: Vec<[TextSpan; 1]> =
            (0..2000).map(|k| [TextSpan::new(&format!("M{k}"), &family, 10.0)]).collect();
        for m in &measured {
            assert!(f.bounds_cached(&req(m)).is_some());
        }
        assert_eq!(f.cached_points.load(Ordering::Relaxed), points);
        let measures: usize = f.cache.iter().map(|c| c.read().expect("cache").measures.len()).sum();
        assert_eq!(measures, measured.len());
        let key = FontSystem::cache_key(&req(&drawn));
        let again = f.shard(key).read().expect("cache").outlines.get(&key).map(|e| e.0.clone());
        assert!(again.is_some_and(|p| Arc::ptr_eq(&p, &kept)));
    }

    #[test]
    fn drawing_outlines_does_not_exceed_the_global_budget() {
        let f = system_with(&[]);
        let key = 0;
        let mut shard = f.shard(key).write().expect("cache");
        // The other shards already use the entire budget.
        f.cached_points.store(OUTLINE_POINTS_KEPT, Ordering::Relaxed);
        let entry = (Arc::new(BezPath::new()), None, false);
        assert!(!f.admit(&mut shard, key, entry, true));
        assert!(shard.outlines.is_empty());
        assert_eq!(f.cached_points.load(Ordering::Relaxed), OUTLINE_POINTS_KEPT);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn drawing_outlines_in_different_shards_shares_the_remaining_budget() {
        let f = system_with(&[]);
        f.cached_points.store(OUTLINE_POINTS_KEPT - 1, Ordering::Relaxed);
        let start = std::sync::Barrier::new(2);
        let admit = |key| {
            let mut shard = f.shard(key).write().expect("cache");
            start.wait();
            f.admit(&mut shard, key, (Arc::new(BezPath::new()), None, false), true)
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| admit(0));
            let second = admit(1 << 64);
            assert_ne!(first.join().expect("admission"), second);
        });
        assert_eq!(f.cached_points.load(Ordering::Relaxed), OUTLINE_POINTS_KEPT);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn changing_fonts_keeps_refilled_shards_accounted_for() {
        let f = system_with(&[]);
        let early = 0;
        let later = 1 << 64;
        let entry = (Arc::new(BezPath::new()), None, false);
        for key in [early, later] {
            let mut shard = f.shard(key).write().expect("cache");
            assert!(f.admit(&mut shard, key, entry.clone(), true));
        }
        std::thread::scope(|scope| {
            // The change can clear the first shard but must wait on the second.
            let blocked = f.shard(later).write().expect("cache");
            let update = scope.spawn(|| f.fonts_changed());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let refilled = loop {
                let cleared = f.shard(early).try_write().ok().filter(|c| c.outlines.is_empty());
                if let Some(mut shard) = cleared {
                    break f.admit(&mut shard, early, entry.clone(), true);
                }
                if std::time::Instant::now() >= deadline {
                    break false;
                }
                std::thread::yield_now();
            };
            drop(blocked);
            update.join().expect("font change");
            assert!(refilled, "the first shard was refilled during the change");
        });
        assert!(f.shard(early).read().expect("cache").outlines.contains_key(&early));
        assert!(f.shard(later).read().expect("cache").outlines.is_empty());
        assert_eq!(f.cached_points.load(Ordering::Relaxed), 1);
    }

    /// #4946: glyph outlines read once from the font give the same text
    /// as outlines read afresh.
    #[test]
    fn kept_glyph_outlines_draw_the_same_text() {
        let f = system_with(&[SELAWIK]);
        let family = f.families().first().cloned().expect("family");
        let para = ParagraphStyle::default();
        let spans = [TextSpan::new("abc abc ABC 123", &family, 12.0)];
        let req = TextRequest {
            spans: &spans,
            frame: None,
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        };
        let first = f.layout(&req).path.clone();
        let held: usize = f.raw_glyphs.iter().map(|s| s.lock().expect("glyphs").map.len()).sum();
        // a, b, c, A, B, C, 1, 2, 3, and at most the space and the
        // hyphen kept for breaking words.
        assert!((9..=11).contains(&held), "{held}");
        f.fonts_changed();
        assert!(f.raw_glyphs.iter().all(|s| s.lock().expect("glyphs").map.is_empty()));
        let spans2 = [TextSpan::new("abc abc ABC 123", &family, 12.0)];
        let fresh = f.layout(&TextRequest { spans: &spans2, ..req }).path.clone();
        assert_eq!(first.elements(), fresh.elements());
    }

    /// The bounding box of each subpath of `path`, in order.
    fn subpath_boxes(path: &BezPath) -> Vec<Rect> {
        let mut out = Vec::new();
        let mut cur: Vec<kurbo::PathEl> = Vec::new();
        for el in path.elements() {
            if matches!(el, kurbo::PathEl::MoveTo(_)) && !cur.is_empty() {
                out.push(BezPath::from_vec(std::mem::take(&mut cur)).bounding_box());
            }
            cur.push(*el);
        }
        if !cur.is_empty() {
            out.push(BezPath::from_vec(cur).bounding_box());
        }
        out
    }

    /// The glyph layout of artistic text in `spans`.
    fn marks_layout(f: &FontSystem, spans: &[TextSpan]) -> GlyphLayout {
        let para = ParagraphStyle::default();
        f.glyph_layout(&TextRequest {
            spans,
            frame: None,
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        })
    }

    /// The marks of a text other than its letters (underlines, strike
    /// lines, rings), as the glyph layout gives them.
    fn marks(f: &FontSystem, spans: &[TextSpan]) -> BezPath {
        marks_layout(f, spans).rest
    }

    /// #6615: a face whose line metrics put its descender above the
    /// baseline (some faces for Indian scripts do) goes by its other
    /// metrics, so the caret and a frame's lines take the letters' room
    /// as for a well made face.
    #[test]
    fn a_descender_given_above_the_baseline_still_gives_room_below_it() {
        let good = system_with(&[SELAWIK]).metrics(&TextSpan::new("II", "Selawik", 70.0));
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let mut hhea = face
            .raw_face()
            .table(ttf_parser::Tag::from_bytes(b"hhea"))
            .expect("hhea")
            .to_vec();
        let flipped = -face.descender();
        hhea[6..8].copy_from_slice(&flipped.to_be_bytes());
        let mut os2 = face
            .raw_face()
            .table(ttf_parser::Tag::from_bytes(b"OS/2"))
            .expect("OS/2")
            .to_vec();
        // typographic descender flipped too: the Windows metrics are left.
        let typo = i16::from_be_bytes([os2[70], os2[71]]);
        os2[70..72].copy_from_slice(&(-typo).to_be_bytes());
        let bad = with_table(&with_table(SELAWIK, b"hhea", &hhea), b"OS/2", &os2);
        let m = system_with(&[&bad]).metrics(&TextSpan::new("II", "Selawik", 70.0));
        let size = 70.0 * PT_MM;
        assert!(m.descent > 0.1 * size, "{m:?} {good:?}");
        assert!(m.ascent > 0.7 * size, "{m:?}");
        assert!(
            m.line_height >= good.ascent + good.descent - 1e-6 || m.line_height > size,
            "{m:?} {good:?}"
        );
    }

    /// #4674: an underline moved down by a share of the size and made
    /// thicker by hand; the strike line is not touched.
    #[test]
    fn an_underline_moves_and_thickens_as_set() {
        let f = system_with(&[SELAWIK]);
        let plain = TextSpan::new("II", "Selawik", 70.0);
        let m = f.metrics(&plain);
        let size = 70.0 * PT_MM;
        let thin = size / 14.0;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let mut moved = plain.clone();
        moved.underline = LineStyle::SingleThin;
        moved.underline_adjust = Some(tracedraw_core::UnderlineAdjust {
            offset_pct: 10.0,
            thickness_pct: 200.0,
        });
        moved.strikethrough = LineStyle::SingleThin;
        let mut lines = subpath_boxes(&marks(&f, &[moved]));
        lines.sort_by(|a, b| a.y1.total_cmp(&b.y1));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(close(lines[0].y1, m.underline_pos - 0.1 * size), "{lines:?} {m:?}");
        assert!(close(lines[0].height(), 2.0 * thin), "{lines:?}");
        assert!(close(lines[1].height(), thin), "the strike line keeps its width");
    }

    /// Underline styles (#1209): a thin line is a fourteenth of the size
    /// thick and hangs from the face's underline position, a thick one a
    /// seventh, a double line is two thin lines a thin line apart; a
    /// strike line is centred on the strikeout position.
    #[test]
    fn double_underlines_are_two_thin_lines_a_thin_line_apart() {
        let f = system_with(&[SELAWIK]);
        let plain = TextSpan::new("II", "Selawik", 70.0);
        let m = f.metrics(&plain);
        let size = 70.0 * PT_MM;
        let thin = size / 14.0;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let letters = f.outline(&[plain.clone()]).path.bounding_box();

        let mut single = plain.clone();
        single.underline = LineStyle::SingleThin;
        let lines = subpath_boxes(&marks(&f, &[single]));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(close(lines[0].y1, m.underline_pos), "{lines:?} {m:?}");
        assert!(close(lines[0].height(), thin), "{lines:?}");
        assert!(close(lines[0].x0, letters.x0.min(0.0)) || lines[0].x0 <= letters.x0);
        assert!(lines[0].x1 >= letters.x1 - 1e-6, "{lines:?} {letters:?}");

        let mut thick = plain.clone();
        thick.underline = LineStyle::SingleThick;
        let lines = subpath_boxes(&marks(&f, &[thick]));
        assert_eq!(lines.len(), 1);
        assert!(close(lines[0].y1, m.underline_pos));
        assert!(close(lines[0].height(), 2.0 * thin), "{lines:?}");

        let mut double = plain.clone();
        double.underline = LineStyle::DoubleThin;
        let mut lines = subpath_boxes(&marks(&f, &[double]));
        lines.sort_by(|a, b| b.y1.total_cmp(&a.y1));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(close(lines[0].y1, m.underline_pos));
        assert!(close(lines[0].y0, m.underline_pos - thin));
        assert!(close(lines[1].y1, m.underline_pos - 2.0 * thin));
        assert!(close(lines[1].y0, m.underline_pos - 3.0 * thin));

        // Strike lines: centred, double ones a thin line apart.
        let mut struck = plain.clone();
        struck.strikethrough = LineStyle::SingleThick;
        let lines = subpath_boxes(&marks(&f, &[struck]));
        assert_eq!(lines.len(), 1);
        assert!(close(lines[0].center().y, m.strike_pos), "{lines:?} {m:?}");
        assert!(close(lines[0].height(), 2.0 * thin));
        let mut struck = plain.clone();
        struck.strikethrough = LineStyle::DoubleThinWord;
        let mut lines = subpath_boxes(&marks(&f, &[struck]));
        lines.sort_by(|a, b| b.y1.total_cmp(&a.y1));
        assert_eq!(lines.len(), 2);
        assert!(close(lines[0].y0, m.strike_pos + thin / 2.0));
        assert!(close(lines[1].y1, m.strike_pos - thin / 2.0));
        assert!(close(lines[0].height(), thin) && close(lines[1].height(), thin));
        // No style, no line; the outline itself holds the lines too.
        assert!(marks(&f, &[plain.clone()]).elements().is_empty());
        let mut both = plain;
        both.underline = LineStyle::DoubleThin;
        both.strikethrough = LineStyle::SingleThin;
        let with = f.outline(&[both]).path;
        assert_eq!(
            subpath_boxes(&with).len(),
            subpath_boxes(&f.outline(&[TextSpan::new("II", "Selawik", 70.0)]).path).len() + 3
        );
    }

    /// A word-only underline (#1209) skips the space between two words:
    /// two stretches with a gap where the space is, while the plain
    /// underline runs through.
    #[test]
    fn word_only_underlines_skip_the_spaces() {
        let f = system_with(&[SELAWIK]);
        let mut through = TextSpan::new("ab cd", "Selawik", 40.0);
        through.underline = LineStyle::SingleThin;
        let lines = subpath_boxes(&marks(&f, &[through.clone()]));
        assert_eq!(lines.len(), 1, "{lines:?}");
        let whole = lines[0];
        let mut words = through.clone();
        words.underline = LineStyle::SingleThinWord;
        let mut lines = subpath_boxes(&marks(&f, &[words.clone()]));
        lines.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!((lines[0].x0 - whole.x0).abs() < 1e-6);
        assert!((lines[1].x1 - whole.x1).abs() < 1e-6);
        // The gap is the space's width.
        let layout = f.outline(&[words.clone()]);
        let edges = &layout.lines[0].edges;
        assert!((lines[0].x1 - edges[2]).abs() < 1e-6, "{lines:?} {edges:?}");
        assert!((lines[1].x0 - edges[3]).abs() < 1e-6, "{lines:?} {edges:?}");
        // Thick word-only lines are thick; a double one is two per word.
        words.underline = LineStyle::SingleThickWord;
        let lines = subpath_boxes(&marks(&f, &[words.clone()]));
        assert_eq!(lines.len(), 2);
        assert!((lines[0].height() - 40.0 * PT_MM / 7.0).abs() < 1e-6);
        words.underline = LineStyle::DoubleThinWord;
        assert_eq!(subpath_boxes(&marks(&f, &[words])).len(), 4);
    }

    /// All caps (#1209): "ab" is shaped as the glyphs of "AB" while the
    /// text stays "ab"; a letter whose capital is two letters stays as it
    /// is, so the characters still count one for one.
    #[test]
    fn all_caps_shapes_the_capitals_and_keeps_the_text() {
        let f = system_with(&[SELAWIK]);
        let mut caps = TextSpan::new("ab", "Selawik", 30.0);
        caps.all_caps = true;
        let shaped = f.outline(&[caps.clone()]);
        let upper = f.outline(&[TextSpan::new("AB", "Selawik", 30.0)]);
        let lower = f.outline(&[TextSpan::new("ab", "Selawik", 30.0)]);
        assert_eq!(shaped.path.elements(), upper.path.elements());
        assert_ne!(shaped.path.elements(), lower.path.elements());
        assert_eq!(shaped.lines[0].edges, upper.lines[0].edges);
        assert_eq!(caps.text, "ab");
        // The glyph layout shows the capitals' glyphs too.
        let a = marks_layout(&f, std::slice::from_ref(&caps));
        let b = marks_layout(&f, &[TextSpan::new("AB", "Selawik", 30.0)]);
        let ids = |l: &GlyphLayout| l.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
        assert_eq!(capitals("straße 1"), "STRAßE 1");
        assert_eq!(capitals("ab").chars().count(), 2);
        // Two spans alike but for all caps are shaped apart.
        let plain = TextSpan::new("ab", "Selawik", 30.0);
        assert!(!shapes_alike(&plain, &caps));
    }

    /// #5249: a paragraph set to Persian digits draws "1802" with the
    /// glyphs of "۱۸۰۲", the text kept as typed; Arabic-Indic likewise,
    /// and as typed draws the digits typed.
    #[test]
    fn paragraph_digits_draw_persian_or_arabic_indic_glyphs() {
        use tracedraw_core::document::Digits;
        let f = fonts();
        let Some(family) = f.families().first().cloned() else {
            return;
        };
        let ids = |text: &str, digits: Digits| {
            let para = ParagraphStyle { digits, ..ParagraphStyle::default() };
            let spans = [TextSpan::new(text, family.clone(), 20.0)];
            f.glyph_layout(&TextRequest {
                spans: &spans,
                frame: None,
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            })
            .glyphs
            .iter()
            .map(|g| g.glyph_id)
            .collect::<Vec<_>>()
        };
        let persian = ids("\u{06F1}\u{06F8}\u{06F0}\u{06F2}", Digits::AsTyped);
        let indic = ids("\u{0661}\u{0668}\u{0660}\u{0662}", Digits::AsTyped);
        let latin = ids("1802", Digits::AsTyped);
        assert_eq!(ids("1802", Digits::Persian), persian);
        assert_eq!(ids("1802", Digits::ArabicIndic), indic);
        assert_eq!(ids("\u{0661}\u{0668}\u{0660}\u{0662}", Digits::Persian), persian);
        // Words around the number keep their own glyphs.
        assert_eq!(ids("a 1802 b", Digits::Persian).len(), latin.len() + 4);
        if !persian.contains(&0) && persian != latin {
            assert_ne!(ids("1802", Digits::Persian), latin);
        }
    }

    /// #2171: a letter given tracking of its own (the letter spacing keys
    /// at the caret) is shaped with its neighbours, so it keeps the
    /// kerning with the letter before it and stays in place; only the
    /// letters after it move, by the tracking.
    #[test]
    fn a_letter_with_its_own_tracking_keeps_its_kerning() {
        let f = system_with(&[SELAWIK]);
        let whole = f.outline(&[TextSpan::new("WAVAVAW", "Selawik", 30.0)]);
        let mut v = TextSpan::new("V", "Selawik", 30.0);
        v.tracking_pct = 10.0;
        let split = f.outline(&[
            TextSpan::new("WA", "Selawik", 30.0),
            v,
            TextSpan::new("AVAW", "Selawik", 30.0),
        ]);
        let (a, b) = (&whole.lines[0].edges, &split.lines[0].edges);
        assert_eq!(a.len(), b.len());
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-9, "edge {i}: {a:?} {b:?}");
        }
        let shift = 10.0 / 100.0 * 30.0 * PT_MM;
        for i in 3..a.len() {
            assert!((b[i] - a[i] - shift).abs() < 1e-6, "edge {i}: {a:?} {b:?}");
        }
    }

    /// Enclosed characters (#1209) in a font without enclosed forms: a
    /// ring (two circles) round each glyph, none round a space, the
    /// glyph's room grown to the ring; the glyph goes to exports as
    /// curves.
    #[test]
    fn enclosed_characters_get_a_ring_each_where_the_font_has_no_forms() {
        let f = system_with(&[SELAWIK]);
        let size = 30.0 * PT_MM;
        let plain = TextSpan::new("ab", "Selawik", 30.0);
        let mut enclosed = plain.clone();
        enclosed.enclosed = true;
        let bare = f.outline(&[plain.clone()]);
        let ringed = f.outline(&[enclosed.clone()]);
        assert_eq!(ringed.glyphs, 2);
        assert_eq!(
            subpath_boxes(&ringed.path).len(),
            subpath_boxes(&bare.path).len() + 4
        );
        // Each ring is 1.2 of the size across, centred on its glyph's room,
        // which is at least 1.3 of the size.
        let edges = &ringed.lines[0].edges;
        assert!(
            edges[1] - edges[0] >= ENCLOSURE_ADVANCE * size - 1e-6,
            "{edges:?}"
        );
        assert!(edges[1] > bare.lines[0].edges[1]);
        let boxes = subpath_boxes(&ringed.path);
        let rings: Vec<&Rect> = boxes
            .iter()
            .filter(|b| (b.width() - 2.0 * ENCLOSURE_RADIUS * size).abs() < 1e-3)
            .collect();
        assert_eq!(rings.len(), 2, "{boxes:?}");
        assert!((rings[0].center().x - (edges[0] + edges[1]) / 2.0).abs() < 1e-6);
        // The ring is filled and the letter inside it stays filled too.
        use kurbo::Shape as _;
        let c = rings[0].center();
        let on_ring = Point::new(
            c.x + ENCLOSURE_RADIUS * size - ENCLOSURE_STROKE * size / 2.0,
            c.y,
        );
        assert_ne!(ringed.path.winding(on_ring), 0);
        let inside = Point::new(
            c.x + ENCLOSURE_RADIUS * size - 2.0 * ENCLOSURE_STROKE * size,
            c.y,
        );
        assert_eq!(ringed.path.winding(inside), 0);
        // A space gets no ring.
        let mut spaced = TextSpan::new("a b", "Selawik", 30.0);
        spaced.enclosed = true;
        let with_space = f.outline(&[spaced.clone()]);
        assert_eq!(
            subpath_boxes(&with_space.path).len(),
            subpath_boxes(&f.outline(&[TextSpan::new("a b", "Selawik", 30.0)]).path).len() + 4
        );
        // Exports draw the ringed glyphs as curves.
        let layout = marks_layout(&f, &[enclosed]);
        assert!(layout.glyphs.iter().all(|g| !g.exact));
        let plain_layout = marks_layout(&f, &[plain]);
        assert!(plain_layout.glyphs.iter().all(|g| g.exact));
    }

    /// `font` with its `name` table replaced by one holding `records`
    /// (platform, encoding, language, name id, bytes), the tables laid
    /// out again; checksums are not kept (fonts are read without them).
    fn with_names(font: &[u8], records: &[(u16, u16, u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut name = Vec::new();
        name.extend_from_slice(&0u16.to_be_bytes());
        name.extend_from_slice(&(records.len() as u16).to_be_bytes());
        name.extend_from_slice(&(6 + 12 * records.len() as u16).to_be_bytes());
        let mut strings = Vec::new();
        for (p, e, l, id, bytes) in records {
            for v in [*p, *e, *l, *id, bytes.len() as u16, strings.len() as u16] {
                name.extend_from_slice(&v.to_be_bytes());
            }
            strings.extend_from_slice(bytes);
        }
        name.extend_from_slice(&strings);
        with_table(font, b"name", &name)
    }

    /// `font` with its table `which` replaced by `table`, the tables laid
    /// out again; checksums are not kept (fonts are read without them).
    fn with_table(font: &[u8], which: &[u8; 4], table: &[u8]) -> Vec<u8> {
        let be16 = |d: &[u8], at: usize| u16::from_be_bytes([d[at], d[at + 1]]);
        let be32 = |d: &[u8], at: usize| u32::from_be_bytes(d[at..at + 4].try_into().expect("4"));
        let n = usize::from(be16(font, 4));
        let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..n)
            .map(|i| {
                let at = 12 + 16 * i;
                let tag: [u8; 4] = font[at..at + 4].try_into().expect("tag");
                let off = be32(font, at + 8) as usize;
                let len = be32(font, at + 12) as usize;
                let data = if &tag == which {
                    table.to_vec()
                } else {
                    font[off..off + len].to_vec()
                };
                (tag, data)
            })
            .collect();
        tables.sort_by_key(|t| t.0);
        let mut out = font[..12].to_vec();
        let mut body = Vec::new();
        let start = 12 + 16 * n;
        for (tag, data) in &tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&((start + body.len()) as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            body.extend_from_slice(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
        }
        out.extend_from_slice(&body);
        out
    }

    /// Text set in a colour font made only of pictures (as Noto Color
    /// Emoji: CBDT, no glyf table) was drawn as nothing on screen, in
    /// print and in PDF files: its letters come from a font that draws
    /// them now.
    #[test]
    fn text_in_a_picture_only_font_is_drawn_from_another_font() {
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        // Its outlines' table renamed to the colour bitmaps' one (the
        // tables sorted again by the new name table).
        let mut font = SELAWIK.to_vec();
        let n = usize::from(u16::from_be_bytes([font[4], font[5]]));
        for (from, to) in [(b"glyf", b"CBDT"), (b"loca", b"CBLC"), (b"gvar", b"zvar")] {
            if let Some(at) = (0..n)
                .map(|i| 12 + 16 * i)
                .find(|at| &font[*at..*at + 4] == from)
            {
                font[at..at + 4].copy_from_slice(to);
            }
        }
        let pictures = with_names(
            &font,
            &[
                (3, 1, 0x409, 1, utf16("Picture Emoji")),
                (3, 1, 0x409, 2, utf16("Regular")),
                (3, 1, 0x409, 4, utf16("Picture Emoji")),
                (3, 1, 0x409, 6, utf16("PictureEmoji")),
            ],
        );
        let f = system_with(&[&pictures, QUICKSAND]);
        assert!(f.has_family("Picture Emoji"), "{:?}", f.families());
        let layout = f.outline(&[TextSpan::new("Hello", "Picture Emoji", 24.0)]);
        let b = layout.path.bounding_box();
        assert!(layout.path.elements().len() > 10, "nothing drawn");
        assert!(b.width() > 10.0, "{b:?}");
    }

    /// A font that names its family in Chinese only in the GBK code page
    /// (Windows encoding 3), as older Chinese fonts do, is found by that
    /// name as well as its English one, and not reported missing (#860,
    /// #898); a Big5 name too, with or without the zero high bytes.
    #[test]
    fn family_names_in_chinese_code_pages_are_found() {
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let gbk = encoding_rs::GBK.encode("方正黑体_GBK").0.into_owned();
        // Big5 kept as 16-bit values: "_" with a zero high byte.
        let mut big5 = Vec::new();
        for c in "華康_W5".chars() {
            let b = encoding_rs::BIG5.encode(&c.to_string()).0.into_owned();
            if b.len() == 1 {
                big5.push(0);
            }
            big5.extend_from_slice(&b);
        }
        let font = with_names(
            SELAWIK,
            &[
                (3, 1, 0x409, 1, utf16("FZHei-B01")),
                (3, 1, 0x409, 2, utf16("Regular")),
                (3, 1, 0x409, 4, utf16("FZHei-B01")),
                (3, 1, 0x409, 6, utf16("FZHei-B01")),
                (3, 3, 0x804, 1, gbk),
                (3, 1, 0x804, 1, utf16("方正测试")),
                (3, 4, 0x404, 16, big5),
                // Johab is not read; nothing breaks.
                (3, 6, 0x412, 1, vec![0x88, 0x61]),
            ],
        );
        let f = system_with(&[&font]);
        let families = f.families();
        assert!(families.iter().any(|n| n == "FZHei-B01"), "{families:?}");
        assert!(families.iter().any(|n| n == "方正黑体_GBK"), "{families:?}");
        assert!(families.iter().any(|n| n == "華康_W5"), "{families:?}");
        // A Unicode name in Chinese, as most fonts give it.
        assert!(families.iter().any(|n| n == "方正测试"), "{families:?}");
        assert!(f.has_family("方正测试"));
        assert!(f.has_family("方正黑体_GBK"));
        assert_eq!(f.substitute("方正黑体_GBK"), None);
        assert_eq!(
            f.face_for("方正黑体_GBK", false, false),
            f.face_for("FZHei-B01", false, false)
        );
        assert!(f.family_info("方正黑体_GBK").is_some());
    }

    /// A font that names itself only in the GBK code page (every record
    /// Windows encoding 3, no Unicode and no Macintosh English name), as
    /// the older "_GBK" Chinese fonts do, is not left out: the font
    /// database drops a face it finds no family name for, so such a font
    /// was reported missing although installed (#1238). Loaded from a
    /// file in a folder, from data and through `add_fonts` alike.
    #[test]
    fn fonts_named_only_in_a_code_page_are_installed() {
        let gbk = |s: &str| -> Vec<u8> {
            // Kept as 16-bit values: one-byte characters get a zero high byte.
            let mut out = Vec::new();
            for c in s.chars() {
                let b = encoding_rs::GBK.encode(&c.to_string()).0.into_owned();
                if b.len() == 1 {
                    out.push(0);
                }
                out.extend_from_slice(&b);
            }
            out
        };
        let font = with_names(
            SELAWIK,
            &[
                (3, 3, 0x804, 1, gbk("方正黑体_GBK")),
                (3, 3, 0x804, 2, gbk("Regular")),
                (3, 3, 0x804, 4, gbk("方正黑体_GBK")),
                (3, 3, 0x804, 6, gbk("FZHTK--GBK1-0")),
            ],
        );
        // The font database alone does not take it.
        let mut plain = fontdb::Database::new();
        plain.load_font_data(font.clone());
        assert_eq!(plain.len(), 0);

        let mut db = fontdb::Database::new();
        let ids = load_source(&mut db, fontdb::Source::Binary(Arc::new(font.clone())));
        assert_eq!(ids.len(), 1);
        let face = db.face(ids[0]).expect("face");
        assert_eq!(face.families[0].0, "方正黑体_GBK");
        assert_eq!(face.post_script_name, "FZHTK--GBK1-0");
        assert_eq!(face.weight, fontdb::Weight::NORMAL);
        let f = FontSystem::from_db(db);
        assert!(f.has_family("方正黑体_GBK"));
        assert_eq!(f.substitute("方正黑体_GBK"), None);
        assert!(f.face_for("方正黑体_GBK", false, false).is_some());
        assert!(f.family_info("方正黑体_GBK").is_some());

        // In a font folder.
        let dir = std::env::temp_dir().join(format!("td_gbk_names_{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("sub"));
        std::fs::write(dir.join("sub").join("FZHTK.TTF"), &font).expect("write");
        std::fs::write(dir.join("Selawik.ttf"), SELAWIK).expect("write");
        let mut db = fontdb::Database::new();
        db.load_fonts_dir(&dir);
        assert_eq!(db.len(), 1, "only the font the database names");
        load_code_page_named_in(&mut db, std::slice::from_ref(&dir));
        assert_eq!(db.len(), 2);
        // Twice adds nothing.
        load_code_page_named_in(&mut db, std::slice::from_ref(&dir));
        assert_eq!(db.len(), 2);
        assert!(FontSystem::from_db(db).has_family("方正黑体_GBK"));
        let _ = std::fs::remove_dir_all(&dir);

        // Supplied by the application.
        let f = FontSystem::empty();
        let added = f.add_fonts(vec![font]);
        assert_eq!(added, vec!["方正黑体_GBK".to_string()]);
        assert!(f.has_family("方正黑体_GBK"));
    }

    /// `font` named `names` (name id, text; Windows English records)
    /// with the OS/2 weight class `weight`.
    fn named_face(font: &[u8], names: &[(u16, &str)], weight: u16) -> Vec<u8> {
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let records: Vec<(u16, u16, u16, u16, Vec<u8>)> = names
            .iter()
            .map(|(id, s)| (3, 1, 0x409, *id, utf16(s)))
            .collect();
        let named = with_names(font, &records);
        let face = ttf_parser::RawFace::parse(&named, 0).expect("font");
        let mut os2 = face
            .table(ttf_parser::Tag::from_bytes(b"OS/2"))
            .expect("OS/2")
            .to_vec();
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        with_table(&named, b"OS/2", &os2)
    }

    /// Bold text in a static face listed only under its weight's name
    /// ("Khand Light": name ID 1, the family "Khand" in ID 16) is drawn by
    /// the family's bold face, as the program that reads `.cdr` files
    /// draws it, not by the light face thickened (#1455); text that is
    /// not bold keeps the light face, and without a bold face the light
    /// one draws bold text as before.
    #[test]
    fn bold_text_in_a_light_static_face_takes_the_family_bold() {
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let light = named_face(
            SELAWIK,
            &[
                (1, "Khand Light"),
                (2, "Regular"),
                (4, "Khand Light"),
                (6, "Khand-Light"),
                (16, "Khand"),
                (17, "Light"),
            ],
            300,
        );
        let bold = named_face(
            SELAWIK_BOLD,
            &[
                (1, "Khand"),
                (2, "Bold"),
                (4, "Khand Bold"),
                (6, "Khand-Bold"),
            ],
            700,
        );
        let f = system_with(&[&light, &bold]);
        let file = |family: &str, b: bool, i: bool| f.face_file(family, b, i).map(|d| d.to_vec());
        assert_eq!(file("Khand Light", false, false), Some(light.clone()));
        assert_eq!(file("Khand Light", true, false), Some(bold.clone()));
        assert_eq!(file("Khand Light", true, true), Some(bold.clone()));
        assert_eq!(file("Khand", true, false), Some(bold.clone()));
        assert_eq!(
            f.face_and_weight("Khand Light", true, false)
                .map(|(_, w)| w),
            Some(700)
        );
        // Only the light face: it draws the bold text.
        let g = system_with(&[&light]);
        assert_eq!(
            g.face_file("Khand Light", true, false).map(|d| d.to_vec()),
            Some(light)
        );
    }

    #[test]
    fn families_tell_how_they_are_built_and_their_styles() {
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let f = system_with(&[SELAWIK, SELAWIK_BOLD, QUICKSAND]);
        let selawik = f.family_info("Selawik").expect("installed");
        assert_eq!(selawik.kind, FontKind::TrueType);
        let names: Vec<&str> = selawik.faces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Regular", "Bold"]);
        assert!(selawik.faces[1].weight >= 600 && !selawik.faces[1].italic);
        assert!(!selawik.embedded && !selawik.symbol);
        // What the Font Manager's collections remember each face by, and
        // fonts loaded from memory are none of the system's (#867); a
        // collection file names them by family and style (#5479).
        assert_eq!(
            selawik.face_keys,
            ["Selawik-Bold", "Selawik-Regular", "Selawik|Bold", "Selawik|Regular"]
        );
        assert!(!selawik.system);
        let quicksand = f.family_info("Quicksand").expect("installed");
        assert_eq!(quicksand.kind, FontKind::Variable);
        assert_eq!(quicksand.faces.len(), 1);
        // Found by its legacy name too.
        assert_eq!(
            f.family_info("Quicksand Light").map(|i| i.kind),
            Some(FontKind::Variable)
        );
        // An offered family: fetched when asked for, here by a font list.
        assert_eq!(f.family_info("Far Away"), None);
        f.offer_families(&["Far Away".to_string()]);
        let offered = f.family_info("Far Away").expect("offered");
        assert_eq!(offered.kind, FontKind::Offered);
        assert!(offered.faces.is_empty());
        assert!(f.request_family("Far Away"));
        assert!(!f.request_family("Nowhere"));
        assert_eq!(f.take_font_requests(), ["Far Away"]);
        // A family that came with a document says so.
        let g = system_with(&[]);
        g.add_document_fonts(&[DocumentFont::new("Selawik", SELAWIK.to_vec())]);
        assert!(g.family_info("Selawik").is_some_and(|i| i.embedded));
    }

    /// A face picked from a family's styles is named the way drawings
    /// name it: a semibold face by the family with its weight, not as
    /// bold (#892, #624).
    #[test]
    fn faces_of_in_between_weights_are_named_by_their_weight() {
        let face = |name: &str, weight: u16, italic: bool| FaceStyle {
            name: name.into(),
            weight,
            italic,
        };
        let pick = |family: &str, f: FaceStyle| face_family(family, &f);
        assert_eq!(
            pick("Titillium Web", face("SemiBold", 600, false)),
            ("Titillium Web SemiBold".to_string(), false, false)
        );
        assert_eq!(
            pick("Titillium Web", face("SemiBold Italic", 600, true)),
            ("Titillium Web SemiBold".to_string(), false, true)
        );
        assert_eq!(
            pick("Lato", face("Semi Bold", 600, false)),
            ("Lato Semi Bold".to_string(), false, false)
        );
        // A style name that is not a weight: the weight's usual name.
        assert_eq!(
            pick("Some Sans", face("Demi", 600, false)),
            ("Some Sans SemiBold".to_string(), false, false)
        );
        assert_eq!(
            pick("Some Sans", face("Thin Italic", 100, true)),
            ("Some Sans Thin".to_string(), false, true)
        );
        // Regular and bold faces keep the family and the Bold switch.
        assert_eq!(
            pick("Titillium Web", face("Bold", 700, false)),
            ("Titillium Web".to_string(), true, false)
        );
        assert_eq!(
            pick("Titillium Web", face("Regular", 400, false)),
            ("Titillium Web".to_string(), false, false)
        );
        assert_eq!(
            pick("Titillium Web", face("Bold Italic", 700, true)),
            ("Titillium Web".to_string(), true, true)
        );
        // A family named with its weight already keeps its name.
        assert_eq!(
            pick("Titillium Web SemiBold", face("SemiBold", 600, false)),
            ("Titillium Web SemiBold".to_string(), false, false)
        );
        // What the bars show as the style of such a family.
        assert_eq!(weight_suffix("Titillium Web SemiBold"), Some("SemiBold"));
        assert_eq!(weight_suffix("Lato Semi Bold"), Some("Semi Bold"));
        assert_eq!(weight_suffix("Titillium Web"), None);
        // The face picked that way draws at its weight and is not missing.
        let f = system_with(&[SELAWIK]);
        let (family, bold, _) = pick("Selawik", face("SemiBold", 600, false));
        assert!(!bold);
        assert!(f.has_family(&family));
        assert_eq!(f.substitute(&family), None);
    }

    #[test]
    fn fonts_are_found_by_their_legacy_family_names() {
        // Quicksand lists "Quicksand" as its family and "Quicksand Light"
        // as its legacy one (name ID 1): text set in either finds it.
        let f = system_with(&[QUICKSAND]);
        assert!(f.has_family("Quicksand Light"));
        assert_eq!(f.substitute("Quicksand Light"), None);
        let a = f.outline(&[TextSpan::new("Hello", "Quicksand Light", 24.0)]);
        let b = f.outline(&[TextSpan::new("Hello", "Quicksand", 24.0)]);
        assert_eq!(a.path.elements().len(), b.path.elements().len());
        // A face listed under the name draws as that face does, at 400.
        assert!((a.bounds.width() - b.bounds.width()).abs() < 1e-9);
    }

    /// A family named with its weight keeps that weight where no face of
    /// that name is installed (#624): on a variable font's weight axis,
    /// as a thickened regular face, in a stand-in, and when fetching.
    #[test]
    fn a_weight_in_the_family_name_reaches_every_way_of_drawing() {
        let advance = |l: &TextLayout| l.lines[0].edges.last().copied().unwrap_or(0.0);
        let em = 100.0 * PT_MM;
        // The variable font at 600: between its 400 and 700 widths
        // (2339 and 2463 units of 1000 for "Hello").
        let f = system_with(&[QUICKSAND]);
        let semi = f.outline(&[TextSpan::new("Hello", "Quicksand SemiBold", 100.0)]);
        let w = advance(&semi) / em;
        assert!(w > 2.36 && w < 2.45, "{w}");
        // Only a regular face: a black weight is thickened as bold is.
        let g = system_with(&[SELAWIK]);
        let mut bold = TextSpan::new("Hello", "Selawik", 100.0);
        bold.bold = true;
        let black = g.outline(&[TextSpan::new("Hello", "Selawik Black", 100.0)]);
        let thick = g.outline(&[bold]);
        assert_eq!(black.path.elements().len(), thick.path.elements().len());
        let plain = g.outline(&[TextSpan::new("Hello", "Selawik", 100.0)]);
        // Thickened: the same nodes, moved outward (#5326).
        assert_ne!(black.path, plain.path);
        assert_eq!(black.path.elements().len(), plain.path.elements().len());
        // A missing family's stand-in at the weight: the same as bold
        // text in the plain family name gets.
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let h = system_with(&[SELAWIK, SELAWIK_BOLD]);
        assert_eq!(
            h.face_for("Segoe UI SemiBold", false, false),
            h.face_for("Segoe UI", true, false),
            "Selawik's bold stands in"
        );
        assert_ne!(
            h.face_for("Segoe UI SemiBold", false, false),
            h.face_for("Segoe UI", false, false)
        );
        // Fetching: the family is asked for, not the name with the weight.
        let k = system_with(&[]);
        k.offer_families(&["Quicksand".into()]);
        let _ = k.outline(&[TextSpan::new("Hello", "Quicksand SemiBold", 24.0)]);
        assert_eq!(k.take_font_requests(), ["Quicksand"]);
        // A family of its own whose name ends in a weight word is fetched
        // as itself.
        let m = system_with(&[]);
        m.offer_families(&["Archivo".into(), "Archivo Black".into()]);
        let _ = m.outline(&[TextSpan::new("Hello", "Archivo Black", 24.0)]);
        assert_eq!(m.take_font_requests(), ["Archivo Black"]);
        // A face listed under a name ending in a weight word (as "Archivo
        // Black" is a regular face of its own family) draws at 400, not
        // at the word's weight: "Quicksand Light" is listed by the font.
        assert_eq!(
            f.face_and_weight("Quicksand Light", false, false)
                .map(|(_, w)| w),
            Some(400)
        );
        assert_eq!(
            f.face_and_weight("Quicksand SemiBold", false, false)
                .map(|(_, w)| w),
            Some(600)
        );
        // Names match their fonts' legacy names whatever the case.
        assert!(f.face_for("quicksand light", false, false).is_some());
        assert_eq!(target_weight("Lato Black", false), 900);
        assert_eq!(target_weight("Lato Light", true), 700);
        assert_eq!(target_weight("Lato", false), 400);
    }

    #[test]
    fn family_names_ending_in_a_weight_split() {
        assert_eq!(
            split_weight("Titillium Web SemiBold"),
            Some(("Titillium Web", 600))
        );
        assert_eq!(
            split_weight("Titillium Web Semi Bold"),
            Some(("Titillium Web", 600))
        );
        assert_eq!(split_weight("Segoe UI Semibold"), Some(("Segoe UI", 600)));
        assert_eq!(split_weight("Lato Light"), Some(("Lato", 300)));
        assert_eq!(split_weight("Arial Black"), Some(("Arial", 900)));
        assert_eq!(split_weight("Arial"), None);
        assert_eq!(split_weight("Arial Bold"), None);
        assert_eq!(split_weight("Light"), None);
        assert_eq!(split_weight("Semi Bold"), None);
    }

    #[test]
    fn a_family_named_with_its_weight_draws_with_the_nearest_face() {
        // "Selawik SemiBold" is not a family: drawn with Selawik's face
        // nearest 600 (its bold), not reported missing (#624).
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let f = system_with(&[SELAWIK, SELAWIK_BOLD]);
        assert!(f.has_family("Selawik SemiBold"));
        assert_eq!(f.substitute("Selawik SemiBold"), None);
        let bold = f.face_for("Selawik", true, false);
        assert_eq!(f.face_for("Selawik SemiBold", false, false), bold);
        assert_eq!(
            f.face_for("Selawik Light", false, false),
            f.face_for("Selawik", false, false)
        );
        assert!(!f.has_family("Missing SemiBold"));
    }

    #[test]
    fn embedded_regular_face_loads_after_bold_with_the_same_declared_weight() {
        let font = |legacy, postscript| {
            named_face(
                SELAWIK,
                &[
                    (1, legacy),
                    (2, "Regular"),
                    (6, postscript),
                    (16, "Example Sans"),
                ],
                400,
            )
        };
        let bold = font("Example Sans Bold", "ExampleSans-Bold");
        let regular = font("Example Sans", "ExampleSans-Regular");
        let embedded = [
            DocumentFont::new("Example Sans Bold", bold.clone()),
            DocumentFont::new("Example Sans", regular.clone()),
        ];
        for installed in [&[][..], &[bold.as_slice()][..], &[regular.as_slice()][..]] {
            let fonts = system_with(installed);
            fonts.add_document_fonts(&embedded);
            assert!(
                fonts.face_file("Example Sans", false, false).as_deref() == Some(&regular),
                "regular text must use the regular face"
            );
            assert!(
                fonts.face_file("Example Sans", true, false).as_deref() == Some(&bold),
                "bold text must use the bold face"
            );
            assert!(fonts.add_document_fonts(&embedded).is_empty());
        }
    }

    #[test]
    fn a_family_named_with_regular_is_the_family() {
        // A `.cdr` file names the regular face "Genora Sans Regular"; the
        // installed family is "Genora Sans", so it is not missing.
        let f = system_with(&[SELAWIK]);
        assert!(f.has_family("Selawik Regular"));
        assert_eq!(f.substitute("Selawik Regular"), None);
        assert_eq!(
            f.face_for("Selawik Regular", false, false),
            f.face_for("Selawik", false, false)
        );
        assert!(f.face_for("Selawik Regular", true, false).is_some());
        assert!(!f.has_family("Missing Regular"));
        assert!(!f.has_family("Regular"));
        // The bars still name a regular face by its family alone.
        assert_eq!(split_weight("Selawik Regular"), None);
    }

    #[test]
    fn a_drawing_brings_every_face_of_a_family() {
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let f = system_with(&[]);
        let regular = DocumentFont::new("Selawik", SELAWIK.to_vec());
        let bold = DocumentFont::new("Selawik", SELAWIK_BOLD.to_vec());
        // The bold face of the same family loads too.
        assert_eq!(
            f.add_document_fonts(std::slice::from_ref(&regular)),
            ["Selawik"]
        );
        assert_eq!(
            f.add_document_fonts(std::slice::from_ref(&bold)),
            ["Selawik"]
        );
        assert_eq!(f.db().len(), 2);
        // The same faces again: nothing new.
        assert!(f.add_document_fonts(&[regular, bold]).is_empty());
        assert_eq!(f.db().len(), 2);
        // Bold text is drawn with the bold face, not a thickened regular one.
        let mut span = TextSpan::new("Hello", "Selawik", 100.0);
        let plain = f.outline(std::slice::from_ref(&span));
        span.bold = true;
        let heavy = f.outline(&[span]);
        assert!(heavy.path.elements().len() < plain.path.elements().len() * 2);
        let advance = |l: &TextLayout| l.lines[0].edges.last().copied().unwrap_or(0.0);
        assert!((advance(&heavy) - advance(&plain)).abs() > 0.1);
    }

    #[test]
    fn fonts_the_application_offers_are_asked_for_once_and_then_draw() {
        let f = system_with(&[]);
        let _ = f.outline(&[TextSpan::new("Hello", "Quicksand", 24.0)]);
        assert!(f.take_font_requests().is_empty(), "nothing offered");
        let g = f.generation();
        f.offer_families(&["Quicksand".into(), "Unused Sans".into()]);
        assert!(f.generation() > g);
        assert_eq!(f.available_families(), ["Quicksand", "Unused Sans"]);
        assert!(!f.has_family("Quicksand"));
        // Text in the family asks for it, once in the session.
        let _ = f.outline(&[TextSpan::new("Hello", "Quicksand", 24.0)]);
        let _ = f.outline(&[TextSpan::new("Hello!", "Quicksand", 24.0)]);
        assert_eq!(f.take_font_requests(), ["Quicksand"]);
        let _ = f.outline(&[TextSpan::new("Hello?", "Quicksand", 24.0)]);
        assert!(f.take_font_requests().is_empty());
        // The files arrive: the family is installed, no longer offered,
        // and draws; a file that is not a font is skipped.
        let g = f.generation();
        let added = f.add_fonts(vec![QUICKSAND.to_vec(), b"not a font".to_vec()]);
        // The family, and the legacy name of its default instance.
        assert_eq!(added, ["Quicksand", "Quicksand Light"]);
        assert!(f.generation() > g);
        assert!(f.has_family("Quicksand"));
        assert_eq!(
            f.available_families(),
            ["Quicksand", "Quicksand Light", "Unused Sans"]
        );
        let l = f.outline(&[TextSpan::new("Hello", "Quicksand", 24.0)]);
        assert!(l.path.elements().len() > 20);
        assert!(f.add_fonts(vec![vec![1, 2, 3]]).is_empty());

        // A missing family asks for its stand-in, letters of another
        // script for the fonts made for it.
        let f = system_with(&[SELAWIK]);
        f.offer_families(&["Carlito".into(), "Noto Sans JP".into()]);
        let _ = f.outline(&[TextSpan::new("Hello", "Calibri", 24.0)]);
        assert_eq!(f.take_font_requests(), ["Carlito"]);
        let _ = f.outline(&[TextSpan::new("Hello \u{3042}", "Selawik", 24.0)]);
        assert_eq!(f.take_font_requests(), ["Noto Sans JP"]);
    }

    #[test]
    fn letters_a_font_lacks_are_drawn_with_a_font_that_has_them() {
        let f = system_with(&[SELAWIK, QUICKSAND]);
        let one = |family: &str, text: &str| f.outline(&[TextSpan::new(text, family, 100.0)]);
        // Selawik has no "Ĉ": Quicksand draws it, as it does on its own.
        let mixed = one("Selawik", "\u{108}");
        let own = one("Quicksand", "\u{108}");
        assert!(!own.path.elements().is_empty());
        assert_eq!(mixed.path.elements().len(), own.path.elements().len());
        let (a, b) = (mixed.path.bounding_box(), own.path.bounding_box());
        assert!(
            (a.x0 - b.x0).abs() < 1e-6 && (a.x1 - b.x1).abs() < 1e-6,
            "{a:?} {b:?}"
        );
        // Within a word: each letter from the face that has it, one run of
        // glyphs, characters in order.
        let word = one("Selawik", "A\u{108}A");
        assert_eq!(word.glyphs, 3);
        let edges = &word.lines[0].edges;
        assert_eq!(edges.len(), 4);
        assert!(edges.windows(2).all(|w| w[1] > w[0]), "{edges:?}");
        // The other way round, and a letter no face has: drawn with the
        // span's face, no panic.
        assert!(!one("Quicksand", "A\u{336}").path.elements().is_empty());
        let _ = one("Selawik", "\u{10FFFD}x");
    }

    /// A font made for the symbol encoding (only a Windows symbol
    /// character map, its glyphs at U+F020 to U+F0FF) draws the letters
    /// typed as their codes 0x20 to 0xFF, as legacy script fonts do, and
    /// lists them as those letters: they went to another font (#447,
    /// #469).
    #[test]
    fn a_symbol_font_draws_the_codes_typed() {
        // Selawik's "A", "B", "C" and space at U+F041.. only.
        const TEST_SYMBOL: &[u8] = include_bytes!("../testdata/TestSymbol.ttf");
        let f = system_with(&[TEST_SYMBOL, QUICKSAND]);
        assert_eq!(f.char_coverage("TestSymbol"), [' ', 'A', 'B', 'C']);
        let got = f.outline(&[TextSpan::new("AB", "TestSymbol", 100.0)]);
        let want = system_with(&[SELAWIK]).outline(&[TextSpan::new("AB", "Selawik", 100.0)]);
        assert_eq!(got.glyphs, 2);
        assert_eq!(got.path.elements().len(), want.path.elements().len());
        let (a, b) = (got.path.bounding_box(), want.path.bounding_box());
        assert!(
            (a.x0 - b.x0).abs() < 1e-6 && (a.x1 - b.x1).abs() < 1e-6,
            "{a:?} {b:?}"
        );
    }

    /// A mark whose advance an older font stores as a small negative
    /// number (-5 written as 65531, a mark drawn left of its origin) takes
    /// no room: the letters after it follow on, not pushed far away
    /// (#5240).
    #[test]
    fn a_mark_with_a_negative_advance_takes_no_room() {
        const TEST_SYMBOL: &[u8] = include_bytes!("../testdata/TestSymbol.ttf");
        let mut font = TEST_SYMBOL.to_vec();
        let face = ttf_parser::Face::parse(TEST_SYMBOL, 0).expect("font");
        let gid = face
            .tables()
            .cmap
            .expect("cmap")
            .subtables
            .into_iter()
            .find_map(|t| t.glyph_index(0xF042))
            .expect("B")
            .0 as usize;
        // The hmtx table's place, from the table directory.
        let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        let hmtx = (0..tables)
            .map(|k| 12 + 16 * k)
            .find(|&r| &font[r..r + 4] == b"hmtx")
            .map(|r| u32::from_be_bytes(font[r + 8..r + 12].try_into().unwrap()) as usize)
            .expect("hmtx");
        font[hmtx + 4 * gid..hmtx + 4 * gid + 2].copy_from_slice(&65531u16.to_be_bytes());
        let f = system_with(&[&font, QUICKSAND]);
        let width = |t: &str| f.outline(&[TextSpan::new(t, "TestSymbol", 100.0)]).path.bounding_box();
        let (with, without) = (width("ABC"), width("AC"));
        // C sits about where it sits with no B between (B's own outline,
        // drawn about A, may reach a little further).
        assert!(with.x1 - without.x1 < 15.0, "{with:?} vs {without:?}");
    }

    /// A font made for the symbol encoding with a letter at code 0x84
    /// (where older Tamil fonts set letters such as ஷ): typed on Windows,
    /// the code comes in as the character code page 1252 has there
    /// ("„", U+201E), and text from other programs holds it as U+F084:
    /// each draws the font's glyph at U+F084 as the code itself does,
    /// never a box or another font's quote (#1937).
    #[test]
    fn a_symbol_font_draws_its_letters_at_the_places_of_code_page_1252() {
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let a = face.glyph_index('A').expect("A").0;
        // A symbol map only, with Selawik's "A" at U+F084.
        let mut symbol = Vec::new();
        for v in [
            4u16,
            32,
            0,
            4,
            4,
            1,
            0,
            0xF084,
            0xFFFF,
            0,
            0xF084,
            0xFFFF,
            a.wrapping_sub(0xF084),
            1,
            0,
            0,
        ] {
            symbol.extend_from_slice(&v.to_be_bytes());
        }
        let mut table = Vec::new();
        for v in [0u16, 1, 3, 0] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&12u32.to_be_bytes());
        table.extend_from_slice(&symbol);
        let font = with_table(SELAWIK, b"cmap", &table);
        let parsed = ttf_parser::Face::parse(&font, 0).expect("font");
        assert_eq!(face_glyph(&parsed, '\u{84}').map(|g| g.0), Some(a));
        assert_eq!(face_glyph(&parsed, '\u{201E}').map(|g| g.0), Some(a));
        assert_eq!(face_glyph(&parsed, '\u{F084}').map(|g| g.0), Some(a));
        let fonts = system_with(&[&font, QUICKSAND]);
        let family = "Selawik";
        assert!(fonts.families().iter().any(|f| f == family));
        let want = system_with(&[SELAWIK]).outline(&[TextSpan::new("A", "Selawik", 100.0)]);
        for typed in ["\u{84}", "\u{201E}", "\u{F084}"] {
            let got = fonts.outline(&[TextSpan::new(typed, family, 100.0)]);
            assert_eq!(got.glyphs, 1, "{typed:?}");
            assert_eq!(
                got.path.elements().len(),
                want.path.elements().len(),
                "{typed:?} draws the font's letter"
            );
        }
    }

    /// An older Chinese font maps its letters only by GBK codes (a
    /// Windows encoding 3 character map, format 2, no Unicode map): its
    /// letters were taken from another font, so the text showed in a
    /// font it was not set in (#6747). They come from the font itself.
    #[test]
    fn a_font_mapped_only_by_gbk_codes_draws_its_own_letters() {
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let a = face.glyph_index('A').expect("A").0;
        let b = face.glyph_index('B').expect("B").0;
        // "A" at code 0x41, Selawik's "B" at the GBK code of 文 (CE C4).
        let mut keys = [0u16; 256];
        keys[0xCE] = 8;
        let mut sub = Vec::new();
        for v in [2u16, 0, 0] {
            sub.extend_from_slice(&v.to_be_bytes());
        }
        for k in keys {
            sub.extend_from_slice(&k.to_be_bytes());
        }
        // Two sub-headers, then the glyph array they point into.
        for v in [0x41u16, 1, 0, 10, 0xC4, 1, 0, 4, a, b] {
            sub.extend_from_slice(&v.to_be_bytes());
        }
        let len = sub.len() as u16;
        sub[2..4].copy_from_slice(&len.to_be_bytes());
        let mut table = Vec::new();
        for v in [0u16, 1, 3, 3] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&12u32.to_be_bytes());
        table.extend_from_slice(&sub);
        let font = with_table(SELAWIK, b"cmap", &table);
        let fonts = system_with(&[&font, QUICKSAND]);
        let want = |t: &str| system_with(&[SELAWIK]).outline(&[TextSpan::new(t, "Selawik", 100.0)]);
        for (typed, like) in [("文", "B"), ("A", "A"), ("A文", "AB")] {
            let got = fonts.outline(&[TextSpan::new(typed, "Selawik", 100.0)]);
            let want = want(like);
            assert_eq!(got.glyphs, want.glyphs, "{typed}");
            assert_eq!(
                got.path.elements().len(),
                want.path.elements().len(),
                "{typed} draws the font's own letters"
            );
            let (g, w) = (got.path.bounding_box(), want.path.bounding_box());
            assert!((g.x1 - w.x1).abs() < 1e-6 && (g.y0 - w.y0).abs() < 1e-6, "{typed}: {g:?} {w:?}");
        }
    }

    /// A font made for the symbol encoding with a letter at code 0xAD
    /// (older Tamil fonts set ஷ there, and their keyboard layout sends
    /// that code for its key): the code comes in as U+00AD, the soft
    /// hyphen, which draws nothing in a font of letters. In a symbol
    /// font it draws the font's glyph at U+F0AD, with its width; in any
    /// other font it stays the invisible soft hyphen (#1937).
    #[test]
    fn a_symbol_font_draws_its_letter_at_the_place_of_the_soft_hyphen() {
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let a = face.glyph_index('A').expect("A").0;
        // A symbol map only, with Selawik's "A" at U+F0AD.
        let mut symbol = Vec::new();
        for v in [
            4u16,
            32,
            0,
            4,
            4,
            1,
            0,
            0xF0AD,
            0xFFFF,
            0,
            0xF0AD,
            0xFFFF,
            a.wrapping_sub(0xF0AD),
            1,
            0,
            0,
        ] {
            symbol.extend_from_slice(&v.to_be_bytes());
        }
        let mut table = Vec::new();
        for v in [0u16, 1, 3, 0] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&12u32.to_be_bytes());
        table.extend_from_slice(&symbol);
        let font = with_table(SELAWIK, b"cmap", &table);
        let fonts = system_with(&[&font, QUICKSAND]);
        let plain = system_with(&[SELAWIK]);
        let want = plain.outline(&[TextSpan::new("A", "Selawik", 100.0)]);
        for typed in ["\u{AD}", "\u{F0AD}"] {
            let got = fonts.outline(&[TextSpan::new(typed, "Selawik", 100.0)]);
            assert_eq!(
                got.path.elements().len(),
                want.path.elements().len(),
                "{typed:?} draws the font's letter"
            );
            let (g, w) = (got.path.bounding_box(), want.path.bounding_box());
            assert!((g.width() - w.width()).abs() < 1e-6, "{g:?} {w:?}");
            // Two of them stand side by side, each its glyph's width on.
            let two = fonts.outline(&[TextSpan::new(typed.repeat(2), "Selawik", 100.0)]);
            let pair = plain.outline(&[TextSpan::new("AA", "Selawik", 100.0)]);
            assert_eq!(two.path.elements().len(), pair.path.elements().len());
            assert!(
                (two.path.bounding_box().width() - pair.path.bounding_box().width()).abs() < 1e-6,
                "{typed:?}: {:?} {:?}",
                two.path.bounding_box(),
                pair.path.bounding_box()
            );
        }
        // A font of letters keeps its soft hyphen out of sight.
        let with = plain.outline(&[TextSpan::new("A\u{AD}A", "Selawik", 100.0)]);
        assert_eq!(with.path.elements().len(), pair_len(&plain));
        fn pair_len(f: &FontSystem) -> usize {
            f.outline(&[TextSpan::new("AA", "Selawik", 100.0)])
                .path
                .elements()
                .len()
        }
    }

    /// A font whose Unicode map puts a letter at U+00AD (older Tamil
    /// fonts made over the Latin codes keep ஷ there, and their keyboard
    /// layout sends it): the letter draws, though the soft hyphen is a
    /// character the shaper hides in every font of letters (#5202).
    #[test]
    fn a_letter_at_the_soft_hyphen_of_a_unicode_map_draws() {
        letter_at_the_soft_hyphen_draws('A');
        // Senthamil draws its ஷ small in the em, under a third of it: a
        // letter shape that low (the degree sign stands in) draws too.
        letter_at_the_soft_hyphen_draws('\u{B0}');
        // Selawik's own soft hyphen stays out of sight.
        let plain = system_with(&[SELAWIK]);
        let one = plain.outline(&[TextSpan::new("A", "Selawik", 100.0)]);
        let with = plain.outline(&[TextSpan::new("A\u{AD}", "Selawik", 100.0)]);
        assert_eq!(with.path.elements().len(), one.path.elements().len());
    }

    /// Selawik with U+00AD mapped to the glyph of `letter`: typing the
    /// soft hyphen draws that glyph.
    fn letter_at_the_soft_hyphen_draws(letter: char) {
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let a = face.glyph_index(letter).expect("letter").0;
        let mut map = Vec::new();
        for v in [
            4u16,
            32,
            0,
            4,
            4,
            1,
            0,
            0x00AD,
            0xFFFF,
            0,
            0x00AD,
            0xFFFF,
            a.wrapping_sub(0x00AD),
            1,
            0,
            0,
        ] {
            map.extend_from_slice(&v.to_be_bytes());
        }
        let mut table = Vec::new();
        for v in [0u16, 1, 3, 1] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&12u32.to_be_bytes());
        table.extend_from_slice(&map);
        let font = with_table(SELAWIK, b"cmap", &table);
        let fonts = system_with(&[&font, QUICKSAND]);
        let plain = system_with(&[SELAWIK]);
        let text = letter.to_string();
        let want = plain.outline(&[TextSpan::new(&text, "Selawik", 100.0)]);
        let got = fonts.outline(&[TextSpan::new("\u{AD}", "Selawik", 100.0)]);
        assert_eq!(got.path.elements().len(), want.path.elements().len(), "{letter}");
        let (g, w) = (got.path.bounding_box(), want.path.bounding_box());
        assert!((g.width() - w.width()).abs() < 1e-6, "{letter} {g:?} {w:?}");
    }

    /// #5143: a face whose Windows ascent is larger than its line ascent.
    /// Paragraph text read from .cdr files hangs its first line by the
    /// Windows ascent (the reporter's file set it about 7 mm too high at
    /// 65 pt); other text keeps hanging by the line ascent, and a face
    /// whose two ascents agree sits where it did.
    #[test]
    fn cdr_frames_hang_their_first_line_by_the_windows_ascent() {
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let upm = f64::from(face.units_per_em());
        let line_ascent = f64::from(face.ascender());
        let mut os2 = face
            .raw_face()
            .table(ttf_parser::Tag::from_bytes(b"OS/2"))
            .expect("OS/2")
            .to_vec();
        let taller = (line_ascent * 1.4) as u16;
        os2[74..76].copy_from_slice(&taller.to_be_bytes());
        let tall = with_table(SELAWIK, b"OS/2", &os2);
        let first_baseline = |font: &[u8], win: bool| {
            let fonts = system_with(&[font]);
            let mut para = ParagraphStyle::default();
            para.first_line_win_ascent = win;
            let l = fonts.layout(&TextRequest {
                spans: &[TextSpan::new("Hi", "Selawik", 72.0)],
                frame: Some(Size::new(200.0, 100.0)),
                align: TextAlign::Left,
                para: &para,
                on_path: None,
            });
            l.lines[0].baseline
        };
        let mm = 72.0 * PT_MM / upm;
        let plain = first_baseline(&tall, false);
        assert!((plain + line_ascent * mm).abs() < 1e-6, "{plain}");
        let cdr = first_baseline(&tall, true);
        assert!((cdr + f64::from(taller) * mm).abs() < 1e-6, "{cdr}");
        // Selawik's own ascents agree: the same place either way.
        let (a, b) = (first_baseline(SELAWIK, true), first_baseline(SELAWIK, false));
        assert!((a - b).abs() < 1e-9, "{a} {b}");
    }

    /// A font with a symbol character map beside its Unicode one, the
    /// symbol map lacking letters the Unicode one has (as older fonts
    /// with a script at the places of Latin letters can be made): the
    /// shaper reads the symbol map only, yet every letter the font lists
    /// draws its own glyph, never the empty notdef (#1358).
    #[test]
    fn letters_one_character_map_lacks_draw_from_the_other() {
        let be16 = |d: &[u8], at: usize| u16::from_be_bytes([d[at], d[at + 1]]);
        let be32 = |d: &[u8], at: usize| u32::from_be_bytes(d[at..at + 4].try_into().expect("4"));
        let face = ttf_parser::Face::parse(SELAWIK, 0).expect("font");
        let a = face.glyph_index('A').expect("A").0;
        // Selawik's Unicode map, as it is.
        let n = usize::from(be16(SELAWIK, 4));
        let (off, len) = (0..n)
            .map(|i| 12 + 16 * i)
            .find(|at| &SELAWIK[*at..*at + 4] == b"cmap")
            .map(|at| {
                (
                    be32(SELAWIK, at + 8) as usize,
                    be32(SELAWIK, at + 12) as usize,
                )
            })
            .expect("cmap");
        let cmap = &SELAWIK[off..off + len];
        let unicode_at = (0..usize::from(be16(cmap, 2)))
            .map(|i| 4 + 8 * i)
            .find(|at| be16(cmap, *at) == 3 && be16(cmap, at + 2) == 1)
            .map(|at| be32(cmap, at + 4) as usize)
            .expect("Windows Unicode map");
        let unicode = &cmap[unicode_at..unicode_at + usize::from(be16(cmap, unicode_at + 2))];
        // A symbol map with "A" alone, at U+F041.
        let mut symbol = Vec::new();
        let delta = a.wrapping_sub(0xF041);
        for v in [
            4u16, 32, 0, 4, 4, 1, 0, // header: two segments
            0xF041, 0xFFFF, 0, // end codes, pad
            0xF041, 0xFFFF, // start codes
            delta, 1, // deltas
            0, 0, // range offsets
        ] {
            symbol.extend_from_slice(&v.to_be_bytes());
        }
        let mut table = Vec::new();
        for v in [0u16, 2, 3, 0] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&20u32.to_be_bytes());
        for v in [3u16, 1] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        table.extend_from_slice(&(20 + symbol.len() as u32).to_be_bytes());
        table.extend_from_slice(&symbol);
        table.extend_from_slice(unicode);
        let font = with_table(SELAWIK, b"cmap", &table);
        let fonts = system_with(&[&font]);
        let family = fonts.families().first().cloned().expect("family");
        assert!(fonts.char_coverage(&family).contains(&'B'));
        let got = fonts.outline(&[TextSpan::new("AB", &family, 100.0)]);
        let want = system_with(&[SELAWIK]).outline(&[TextSpan::new("AB", "Selawik", 100.0)]);
        assert_eq!(got.glyphs, 2);
        assert_eq!(got.path.elements().len(), want.path.elements().len());
        let (g, w) = (got.path.bounding_box(), want.path.bounding_box());
        assert!(
            (g.x0 - w.x0).abs() < 1e-6 && (g.x1 - w.x1).abs() < 1e-6,
            "{g:?} {w:?}"
        );
        // "B" alone, as wide as the font has it.
        let one = |f: &FontSystem, family: &str| {
            f.outline(&[TextSpan::new("B", family, 100.0)]).lines[0]
                .edges
                .clone()
        };
        assert_eq!(
            one(&fonts, &family),
            one(&system_with(&[SELAWIK]), "Selawik")
        );
    }

    /// Fonts with another script at the places of Latin letters: a
    /// symbol character map, or a script claimed and none of its
    /// characters mapped (#1358). A font that maps the script it claims,
    /// or claims none, is not one.
    #[test]
    fn fonts_with_a_script_at_latin_places_are_told_apart() {
        const TEST_SYMBOL: &[u8] = include_bytes!("../testdata/TestSymbol.ttf");
        let be32 = |d: &[u8], at: usize| u32::from_be_bytes(d[at..at + 4].try_into().expect("4"));
        // Selawik claiming Tamil (bit 20 of the first Unicode range).
        let n = usize::from(u16::from_be_bytes([SELAWIK[4], SELAWIK[5]]));
        let (off, len) = (0..n)
            .map(|i| 12 + 16 * i)
            .find(|at| &SELAWIK[*at..*at + 4] == b"OS/2")
            .map(|at| {
                (
                    be32(SELAWIK, at + 8) as usize,
                    be32(SELAWIK, at + 12) as usize,
                )
            })
            .expect("OS/2");
        let mut os2 = SELAWIK[off..off + len].to_vec();
        let range = be32(&os2, 42) | 1 << 20;
        os2[42..46].copy_from_slice(&range.to_be_bytes());
        let claims_tamil = with_table(SELAWIK, b"OS/2", &os2);
        let tamil_font = include_bytes!("../testdata/NotoSansTamil-VF.ttf");
        for (font, legacy) in [
            (TEST_SYMBOL, true),
            (SELAWIK, false),
            (&claims_tamil[..], true),
            (&tamil_font[..], false),
        ] {
            let f = system_with(&[font]);
            let family = f.families().first().cloned().expect("family");
            assert_eq!(
                f.latin_places_hold_another_script(&family),
                legacy,
                "{family}"
            );
        }
        assert!(system_with(&[]).latin_places_hold_another_script("Symbol"));
        assert!(!system_with(&[]).latin_places_hold_another_script("Unknown"));
    }

    /// Letters in another colour keep the font's kerning with their
    /// neighbours: "Hell" and "o" in two colours are as wide as "Hello"
    /// in one, its "lo" pair kerned, and each part draws its own letters
    /// where the whole text has them (#911).
    #[test]
    fn a_colour_change_keeps_the_kerning_across_it() {
        let f = system_with(&[QUICKSAND]);
        let whole = f.outline(&[TextSpan::new("Hello", "Quicksand", 100.0)]);
        let mut a = TextSpan::new("Hell", "Quicksand", 100.0);
        a.fill = Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(
            0, 255, 255,
        )));
        let b = TextSpan::new("o", "Quicksand", 100.0);
        let split = f.outline(&[a.clone(), b.clone()]);
        assert_eq!(whole.lines[0].edges, split.lines[0].edges);
        assert_eq!(split.glyphs, 5);
        // Shaped apart the pair loses its kerning: the test sees it.
        let apart = |t: &str| f.outline(&[TextSpan::new(t, "Quicksand", 100.0)]);
        let loose = apart("Hell").lines[0].edges[4] + apart("o").lines[0].edges[1];
        assert!((loose - whole.lines[0].edges[5]).abs() > 1e-3, "{loose}");
        // The two parts of the coloured text: each its own letters, at
        // their places in the whole.
        let part = |first_drawn: bool| {
            let mut a = a.clone();
            let mut b = b.clone();
            a.layout_only = !first_drawn;
            b.layout_only = first_drawn;
            f.outline(&[a, b]).path.bounding_box()
        };
        let all = whole.path.bounding_box();
        assert!((part(true).x0 - all.x0).abs() < 1e-9);
        assert!((part(false).x1 - all.x1).abs() < 1e-9);
        // Another size is shaped on its own, as before.
        let mut big = b.clone();
        big.size_pt = 200.0;
        let mixed = f.outline(&[a.clone(), big]);
        assert_eq!(mixed.glyphs, 5);
    }

    /// A feature switched off changes the glyphs (#1201): "fi" with
    /// standard ligatures off is two glyphs where the font joins them by
    /// default; a feature switched on changes them too (slashed zero);
    /// the font's features are listed for the buttons.
    #[test]
    fn features_switched_off_and_on_change_the_glyphs() {
        let f = system_with(&[QUICKSAND, SELAWIK]);
        let quicksand = f.face_features("Quicksand", false, false);
        for tag in ["liga", "dlig", "zero", "sups", "subs", "kern"] {
            assert!(quicksand.iter().any(|t| t == tag), "{tag} {quicksand:?}");
        }
        assert!(!quicksand.iter().any(|t| t == "smcp"));
        let selawik = f.face_features("Selawik", false, false);
        assert!(selawik.iter().any(|t| t == "sups"), "{selawik:?}");
        assert!(!selawik.iter().any(|t| t == "subs"), "{selawik:?}");
        // A family that is not here: the stand-in's features.
        assert!(!f.face_features("No Such Family", false, false).is_empty());

        let plain = TextSpan::new("fi", "Quicksand", 100.0);
        let joined = f.outline(&[plain.clone()]);
        assert_eq!(joined.glyphs, 1, "the font joins fi by default");
        let mut off = plain.clone();
        off.set_feature("liga", Some(false));
        let apart = f.outline(&[off]);
        assert_eq!(apart.glyphs, 2);
        assert_ne!(apart.path.bounding_box(), joined.path.bounding_box());
        // The old spelling of a feature on still works, and an entry that
        // is no feature is skipped.
        let mut on = plain.clone();
        on.features = vec!["liga".into(), "not a feature".into()];
        assert_eq!(f.outline(&[on]).glyphs, 1);

        let zero = TextSpan::new("0", "Quicksand", 100.0);
        let round = f.outline(&[zero.clone()]);
        let mut slashed = zero.clone();
        slashed.set_feature("zero", Some(true));
        let slashed = f.outline(&[slashed]);
        assert_eq!((round.glyphs, slashed.glyphs), (1, 1));
        assert_ne!(round.path.elements().len(), slashed.path.elements().len());
    }

    /// Superscript and subscript (#1201): the font's own forms where it
    /// has the feature (Selawik has sups), else the characters at 58 % of
    /// the size, shifted by 33 % up or 15 % down (Selawik has no subs);
    /// the pen keeps the full size.
    #[test]
    fn superscripts_use_the_font_or_a_smaller_shifted_form() {
        use tracedraw_core::TextPosition;
        let f = system_with(&[SELAWIK]);
        let plain = TextSpan::new("2", "Selawik", 100.0);
        let normal = f.outline(&[plain.clone()]);
        let mut sup = plain.clone();
        sup.position = TextPosition::Superscript;
        let sup = f.outline(&[sup]);
        let (nb, sb) = (normal.path.bounding_box(), sup.path.bounding_box());
        assert_eq!(sup.glyphs, 1);
        // Smaller and raised (the outline's y grows upwards).
        assert!(sb.height() < nb.height(), "{nb:?} {sb:?}");
        assert!(sb.y0 > nb.y0, "{nb:?} {sb:?}");
        // The font's form, not the synthetic one drawn by hand.
        let mut by_hand = plain.clone();
        by_hand.size_pt = 100.0 * TextPosition::SYNTHETIC_SCALE;
        by_hand.baseline_shift_pt = 33.0;
        let hb = f.outline(&[by_hand]).path.bounding_box();
        assert!(
            (sb.y0 - hb.y0).abs() > 1e-3 || (sb.y1 - hb.y1).abs() > 1e-3,
            "{sb:?} {hb:?}"
        );

        let mut sub = plain.clone();
        sub.position = TextPosition::Subscript;
        let sub = f.outline(&[sub]);
        // The same as the glyph at 58 % of the size, 15 % of the size
        // lower, drawn by hand with the baseline shift.
        let mut by_hand = plain.clone();
        by_hand.size_pt = 100.0 * TextPosition::SYNTHETIC_SCALE;
        by_hand.baseline_shift_pt = -15.0;
        let by_hand = f.outline(&[by_hand]);
        let (a, b) = (sub.path.bounding_box(), by_hand.path.bounding_box());
        assert!(
            (a.x0 - b.x0).abs() < 1e-6 && (a.y0 - b.y0).abs() < 1e-6,
            "{a:?} {b:?}"
        );
        assert!(
            (a.x1 - b.x1).abs() < 1e-6 && (a.y1 - b.y1).abs() < 1e-6,
            "{a:?} {b:?}"
        );
        let (nb, lb) = (normal.path.bounding_box(), a);
        assert!((lb.height() / nb.height() - TextPosition::SYNTHETIC_SCALE).abs() < 0.01);
        // Its bottom below the plain glyph's bottom.
        assert!(lb.y0 < nb.y0, "{nb:?} {lb:?}");
        // After another letter the subscript keeps its form: the two are
        // not shaped as one run, and the whole is narrower than with a
        // plain "2".
        let mut x2 = vec![TextSpan::new("x", "Selawik", 100.0), plain.clone()];
        let plain_box = f.outline(&x2).path.bounding_box();
        x2[1].position = TextPosition::Subscript;
        let sub_box = f.outline(&x2).path.bounding_box();
        assert!(sub_box.x1 < plain_box.x1, "{sub_box:?} {plain_box:?}");
        assert!(sub_box.y0 < plain_box.y0, "{sub_box:?} {plain_box:?}");
    }

    /// No ligature joins letters of two colours: each keeps its glyph.
    #[test]
    fn a_colour_change_breaks_ligatures() {
        for font in [SELAWIK, QUICKSAND] {
            let f = system_with(&[font]);
            let family = f.families().into_iter().next().unwrap_or_default();
            for pair in ["fi", "fl", "ff"] {
                let one = f.outline(&[TextSpan::new(pair, &family, 100.0)]);
                let mut a = TextSpan::new(&pair[..1], &family, 100.0);
                a.fill = Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(
                    255, 0, 0,
                )));
                let two = f.outline(&[a, TextSpan::new(&pair[1..], &family, 100.0)]);
                assert!(one.glyphs <= 2);
                assert_eq!(two.glyphs, 2, "{family} {pair}");
            }
        }
    }

    /// `font` with byte `at` of its OS/2 table set to each of `bytes`.
    fn with_os2(font: &[u8], at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut out = font.to_vec();
        let n = usize::from(u16::from_be_bytes([font[4], font[5]]));
        for i in 0..n {
            let rec = 12 + 16 * i;
            if &font[rec..rec + 4] == b"OS/2" {
                let off =
                    u32::from_be_bytes(font[rec + 8..rec + 12].try_into().expect("4")) as usize;
                out[off + at..off + at + bytes.len()].copy_from_slice(bytes);
            }
        }
        out
    }

    #[test]
    fn font_lists_filter_families_by_what_their_tables_say() {
        use traits::{FontClass, FontFilter, FontTrait};
        // Selawik as a sans serif by its family class (8), and as a
        // monospaced serif by its PANOSE digits.
        let sans = with_os2(SELAWIK, 30, &[8, 0]);
        let f = system_with(&[&sans, QUICKSAND]);
        let selawik = f.family_info("Selawik").expect("installed");
        assert_eq!(selawik.class, FontClass::SansSerif);
        assert!(!selawik.monospace);
        assert_ne!(selawik.kind, FontKind::Variable);
        let quicksand = f.family_info("Quicksand").expect("installed");
        assert_eq!(quicksand.kind, FontKind::Variable);
        // No class in its tables nor its name.
        assert_eq!(quicksand.class, FontClass::Unknown);

        let mono_serif = with_os2(SELAWIK, 32, &[2, 2, 6, 9]);
        let g = system_with(&[&mono_serif]);
        let info = g.family_info("Selawik").expect("installed");
        assert_eq!(info.class, FontClass::Serif);
        assert!(info.monospace);

        let mut filter = FontFilter {
            tech: traits::Technology::Variable.bit(),
            ..Default::default()
        };
        assert!(filter.matches(Some(&quicksand)));
        assert!(!filter.matches(Some(&selawik)));
        // Weights, widths, rights, scripts and features from the files.
        use traits::{script_bit, Technology, WeightClass, WidthClass};
        assert_eq!(quicksand.kinds, Technology::Variable.bit());
        assert_ne!(
            quicksand.weights & WeightClass::Light.bit(),
            0,
            "wght axis from 300"
        );
        assert_ne!(quicksand.weights & WeightClass::Bold.bit(), 0, "to 700");
        assert_eq!(selawik.weights, WeightClass::Normal.bit());
        assert_eq!(selawik.widths, WidthClass::Normal.bit());
        assert_ne!(selawik.scripts & script_bit(catalog::Script::Latin), 0);
        assert!(selawik.embedding.is_some());
        assert!(
            selawik.feature_tags.windows(2).all(|w| w[0] < w[1]),
            "sorted once"
        );
        assert!(selawik.folders.is_empty(), "loaded from memory");
        let condensed = with_os2(SELAWIK, 6, &[0, 3]);
        let c = system_with(&[&condensed]);
        let ci = c.family_info("Selawik").expect("installed");
        assert_eq!(ci.widths, WidthClass::Condensed.bit());
        let restricted = with_os2(SELAWIK, 8, &[0, 2]);
        let r = system_with(&[&restricted]);
        assert_eq!(
            r.family_info("Selawik").and_then(|i| i.embedding),
            Some(catalog::Embedding::Restricted)
        );
        filter = FontFilter {
            widths: WidthClass::Condensed.bit(),
            ..Default::default()
        };
        assert!(filter.matches(Some(&ci)) && !filter.matches(Some(&selawik)));
        filter = FontFilter::default();
        filter.set(FontTrait::SansSerif, true);
        assert!(filter.matches(Some(&selawik)));
        assert!(!filter.matches(Some(&quicksand)));
        assert!(!filter.matches(Some(&info)));
        // Styles widen: sans serif or monospaced.
        filter.set(FontTrait::Monospace, true);
        assert!(filter.matches(Some(&selawik)));
        assert!(filter.matches(Some(&info)));
        assert!(!filter.matches(Some(&quicksand)));
    }

    /// Reading what the filter needs for every installed family stays
    /// quick (#867); run with `--ignored --nocapture` on a machine with
    /// many fonts.
    #[test]
    #[ignore]
    fn family_infos_of_every_installed_family_time() {
        let f = FontSystem::load();
        let families = f.families();
        let t = std::time::Instant::now();
        let one_by_one: Vec<Option<FamilyInfo>> =
            families.iter().map(|n| f.family_info(n)).collect();
        let single = t.elapsed();
        let t = std::time::Instant::now();
        let batch = f.family_infos(&families);
        println!(
            "{} of {} families read in {:?} (one by one {single:?})",
            batch.iter().flatten().count(),
            families.len(),
            t.elapsed()
        );
        assert_eq!(batch, one_by_one);
    }

    #[test]
    fn variable_fonts_draw_bold_with_their_weight_axis() {
        let f = system_with(&[QUICKSAND]);
        let set = |bold: bool, italic: bool| {
            let mut s = TextSpan::new("Hello", "Quicksand", 100.0);
            s.bold = bold;
            s.italic = italic;
            f.outline(&[s])
        };
        let em = 100.0 * PT_MM;
        let advance = |l: &TextLayout| l.lines[0].edges.last().copied().unwrap_or(0.0);
        // Regular at weight 400, not the font's default 300: "Hello" is
        // 2339 units of 1000 wide there with its "lo" kerning of -10
        // (2295 at 300, 2463 at 700).
        let regular = set(false, false);
        assert!(
            (advance(&regular) - 2.339 * em).abs() < 0.002 * em,
            "{}",
            advance(&regular) / em
        );
        let bold = set(true, false);
        assert!(
            (advance(&bold) - 2.463 * em).abs() < 0.002 * em,
            "{}",
            advance(&bold) / em
        );
        // The weight comes from the axis, not from drawing the letters twice.
        assert_eq!(bold.path.elements().len(), regular.path.elements().len());
        // No slant axis: italic is slanted synthetically.
        let italic = set(false, true);
        assert_eq!(italic.path.elements().len(), regular.path.elements().len());
        assert!(italic.path.bounding_box().x1 > regular.path.bounding_box().x1);
    }

    /// Axis values the text sets (#870) draw the font at them, clamped to
    /// its range, and turn off the synthetic bold they replace.
    #[test]
    fn variable_font_axes_set_on_the_text_draw_it_there() {
        let f = system_with(&[QUICKSAND, SELAWIK]);
        let axes = f.variation_axes("Quicksand", false, false);
        assert_eq!(axes.len(), 1, "{axes:?}");
        let w = &axes[0];
        assert_eq!(w.tag, "wght");
        assert_eq!((w.min, w.default, w.max), (300.0, 300.0, 700.0));
        assert_eq!(w.auto, 400.0);
        assert!(!w.name.is_empty() && !w.hidden);
        assert_eq!(f.variation_axes("Quicksand", true, false)[0].auto, 700.0);
        // A static font has none.
        assert!(f.variation_axes("Selawik", false, false).is_empty());
        assert!(f
            .variation_axes("Not Installed Anywhere", false, false)
            .is_empty());

        let em = 100.0 * PT_MM;
        let advance = |l: &TextLayout| l.lines[0].edges.last().copied().unwrap_or(0.0);
        let draw = |bold: bool, wght: Option<f64>| {
            let mut s = TextSpan::new("Hello", "Quicksand", 100.0);
            s.bold = bold;
            s.set_variation("wght", wght);
            f.outline(&[s])
        };
        // Weight 700 set on regular text draws as bold text does.
        let bold = draw(true, None);
        let heavy = draw(false, Some(700.0));
        assert!((advance(&heavy) - 2.463 * em).abs() < 0.002 * em);
        assert_eq!(heavy.path, bold.path);
        // 300 on bold text: the light letters, not thickened.
        let light = draw(true, Some(300.0));
        assert!((advance(&light) - 2.295 * em).abs() < 0.002 * em);
        assert_eq!(light.path, draw(false, Some(300.0)).path);
        // Out of range values are clamped; axes the font lacks are left out.
        assert_eq!(draw(false, Some(5000.0)).path, heavy.path);
        let mut s = TextSpan::new("Hello", "Quicksand", 100.0);
        s.set_variation("wdth", Some(50.0));
        assert_eq!(f.outline(&[s]).path, draw(false, None).path);
        // A static font ignores them.
        let mut s = TextSpan::new("Hello", "Selawik", 100.0);
        let plain = f.outline(std::slice::from_ref(&s)).path;
        s.set_variation("wght", Some(900.0));
        assert_eq!(f.outline(&[s]).path, plain);

        // The family named with a weight draws the variable font at it:
        // a weight of 600 saved in a .cdr file reopens as the SemiBold
        // face of the family (#1013) and draws as the axis at 600 does.
        let semi = f.outline(&[TextSpan::new("Hello", "Quicksand SemiBold", 100.0)]);
        assert_eq!(semi.path, draw(false, Some(600.0)).path);
        assert_ne!(semi.path, draw(false, None).path);
        assert_eq!(
            f.variation_axes("Quicksand SemiBold", false, false)[0].auto,
            600.0
        );
    }

    /// `data` with the OS/2 embedding bits set to `fs_type`.
    fn with_fs_type(data: &[u8], fs_type: u16) -> Vec<u8> {
        let mut out = data.to_vec();
        let n = u16::from_be_bytes([data[4], data[5]]) as usize;
        for i in 0..n {
            let rec = 12 + 16 * i;
            if &data[rec..rec + 4] == b"OS/2" {
                let off = u32::from_be_bytes([
                    data[rec + 8],
                    data[rec + 9],
                    data[rec + 10],
                    data[rec + 11],
                ]) as usize;
                out[off + 8..off + 10].copy_from_slice(&fs_type.to_be_bytes());
            }
        }
        out
    }

    #[test]
    fn missing_fonts_get_stand_ins_with_the_same_widths_or_style() {
        assert_eq!(substitutes("Arial")[0], "Liberation Sans");
        assert_eq!(substitutes("ArialMT")[0], "Liberation Sans");
        assert_eq!(substitutes("Helvetica")[0], "Liberation Sans");
        assert_eq!(substitutes("Times New Roman")[0], "Liberation Serif");
        assert_eq!(substitutes("TimesNewRomanPSMT")[0], "Liberation Serif");
        assert_eq!(substitutes("Courier New")[0], "Liberation Mono");
        assert_eq!(substitutes("Calibri")[0], "Carlito");
        assert_eq!(substitutes("Cambria")[0], "Caladea");
        assert_eq!(substitutes("Arial Narrow")[0], "Liberation Sans Narrow");
        assert_eq!(substitutes("Palatino Linotype")[0], "TeX Gyre Pagella");
        // Style words and foundry endings do not hide the family.
        assert_eq!(substitutes("Arial-BoldMT")[0], "Liberation Sans");
        assert_eq!(
            substitutes("Times New Roman Bold Italic")[0],
            "Liberation Serif"
        );
        assert_eq!(substitutes("Comic Sans MS")[0], "Comic Neue");
        assert_eq!(substitutes("Helvetica Neue LT Std")[0], "Liberation Sans");
        assert_eq!(substitutes("Menlo")[1], "Liberation Mono");
        assert_eq!(substitutes("Avenir Book")[0], "Liberation Sans");
        assert_eq!(substitutes("Minion Pro")[0], "Liberation Serif");
        // Calibri falls back to a sans-serif, Cambria to a serif.
        assert!(substitutes("Calibri").contains(&"Liberation Sans"));
        assert!(substitutes("Cambria").contains(&"Liberation Serif"));
        // By the name's style when nothing is drawn to its widths.
        assert_eq!(substitutes("Fancy Serif Display")[0], "Liberation Serif");
        assert_eq!(substitutes("Bodoni 72")[0], "Liberation Serif");
        assert_eq!(substitutes("Fira Code")[0], "Liberation Mono");
        assert_eq!(substitutes("Some Sans Serif")[0], "Liberation Sans");
        assert_eq!(substitutes("Century Gothic")[0], "TeX Gyre Adventor");
        assert_eq!(substitutes("Unknown Face")[0], "Liberation Sans");
        assert_eq!(substitutes("")[0], "Liberation Sans");
        // With Liberation installed, a missing Arial is drawn with it.
        let f = fonts();
        if f.has_family("Liberation Sans") && !f.has_family("Arial") {
            assert_eq!(f.substitute("Arial").as_deref(), Some("Liberation Sans"));
            let id = f.face_for("Arial", false, false).expect("face");
            let db = f.db();
            let face = db.face(id).expect("info");
            assert!(face.families.iter().any(|(n, _)| n == "Liberation Sans"));
        }
        if let Some(installed) = f.families().first() {
            assert_eq!(f.substitute(installed), None);
        }
    }

    /// With neither the missing family nor any of its stand-ins
    /// installed, text is drawn with a face that draws its letters, not
    /// with the first font loaded: on a computer with thousands of fonts
    /// that was a symbol or colour emoji font, every letter was looked
    /// for in the other fonts, and Arial was said to be drawn with it
    /// (#4636).
    #[test]
    fn a_missing_family_with_no_stand_in_is_drawn_with_a_font_of_letters() {
        const TEST_SYMBOL: &[u8] = include_bytes!("../testdata/TestSymbol.ttf");
        let f = system_with(&[TEST_SYMBOL, QUICKSAND]);
        let letters = system_with(&[QUICKSAND]).families()[0].clone();
        assert!(f.has_family("TestSymbol"));
        for family in ["Arial", "Unknown Face 4636"] {
            assert_eq!(f.substitute(family).as_deref(), Some(letters.as_str()));
            for (bold, italic) in [(false, false), (true, false), (false, true)] {
                let id = f.face_for(family, bold, italic).expect("face");
                let db = f.db();
                let face = db.face(id).expect("info");
                assert!(face.families.iter().any(|(n, _)| *n == letters), "{family}");
            }
        }
        // The text keeps one face: none of its letters is looked up
        // elsewhere.
        let id = f.face_for("Arial", false, false).expect("face");
        assert_eq!(f.coverage_runs(id, "Proprietor 350/-", false, false).len(), 1);
        // Only a symbol font: it is still used rather than nothing.
        let only = system_with(&[TEST_SYMBOL]);
        assert_eq!(only.substitute("Arial").as_deref(), Some("TestSymbol"));
    }

    #[test]
    fn a_font_licence_decides_whether_a_document_may_use_it() {
        // Editable (the bundled font), installable, preview and print.
        assert!(usable_in_documents(SELAWIK));
        assert!(usable_in_documents(&with_fs_type(SELAWIK, 0)));
        assert!(usable_in_documents(&with_fs_type(SELAWIK, 4)));
        // Restricted, or bitmaps only: not used.
        assert!(!usable_in_documents(&with_fs_type(SELAWIK, 2)));
        assert!(!usable_in_documents(&with_fs_type(SELAWIK, 0x0208)));
        assert!(
            !usable_in_documents(&with_fs_type(SELAWIK, 3)),
            "restricted with a reserved bit"
        );
        // A reserved bit alone (old fonts set bit 0): not a restriction
        // (#313). Several bits: the most permissive wins.
        assert!(usable_in_documents(&with_fs_type(SELAWIK, 1)));
        assert!(usable_in_documents(&with_fs_type(SELAWIK, 0x000a)));
        assert!(usable_in_documents(&with_fs_type(SELAWIK, 0x0006)));
        // Not a font, or a cut one.
        assert!(!usable_in_documents(b"not a font at all"));
        assert!(!usable_in_documents(&SELAWIK[..40]));
        assert!(!usable_in_documents(&[]));
    }

    #[test]
    fn fonts_a_document_brings_are_loaded_once_unless_installed() {
        let f = fonts();
        let installed = f.has_family("Selawik");
        let font = DocumentFont::new("Selawik", SELAWIK.to_vec());
        let added = f.add_document_fonts(std::slice::from_ref(&font));
        // Added unless the machine has the font; usable either way.
        assert_eq!(added.is_empty(), installed, "{added:?}");
        assert!(f.has_family("Selawik"));
        assert!(f.families().iter().any(|n| n == "Selawik"));
        assert_eq!(f.is_document_family("Selawik"), !installed);
        // A second document with the same font adds nothing.
        assert!(f.add_document_fonts(std::slice::from_ref(&font)).is_empty());
        // Text in that family is laid out with it.
        let id = f.face_for("Selawik", false, false).expect("a face");
        let db = f.db();
        let face = db.face(id).expect("face info");
        assert!(face.families.iter().any(|(n, _)| n == "Selawik"));
        drop(db);
        let mut s = span("Hello");
        s.font_family = "Selawik".into();
        assert!(f.outline(&[s]).glyphs > 0);
        // A drawing using the family without carrying the font gets it
        // when saved (unless the machine has it installed).
        let mut doc = tracedraw_core::Document::default();
        doc.pages[0].layers[0]
            .shapes
            .push(tracedraw_core::Shape::new(
                tracedraw_core::ShapeId(1),
                tracedraw_core::ShapeKind::Text {
                    spans: vec![TextSpan::new("Hi", "Selawik", 12.0)],
                    origin: Point::ZERO,
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            ));
        let saved = f.with_carried_fonts(&doc);
        assert_eq!(saved.fonts.len(), usize::from(!installed));
        if !installed {
            assert!(Arc::ptr_eq(&saved.fonts[0].data, &font.data));
            // Once carried, nothing more is added.
            let again = f.with_carried_fonts(&saved);
            assert!(matches!(again, std::borrow::Cow::Borrowed(_)));
        }
        // A restricted or damaged font is refused.
        let restricted = DocumentFont::new("Selawik", with_fs_type(SELAWIK, 2));
        let junk = DocumentFont::new("Junk", vec![1, 2, 3]);
        assert!(f.add_document_fonts(&[restricted, junk]).is_empty());
        assert!(!f.has_family("Junk"));
    }

    /// A stand-in chosen for a missing family draws its text for the
    /// session and goes back to the automatic one when cleared (#936).
    #[test]
    fn a_chosen_stand_in_draws_a_missing_family() {
        let f = system_with(&[SELAWIK, QUICKSAND]);
        let auto = f.substitute("Gone Grotesk").expect("a stand-in");
        let other = if auto == "Quicksand" {
            "Selawik"
        } else {
            "Quicksand"
        };
        let before = f.generation();
        f.set_substitute("Gone Grotesk", Some(other));
        assert!(f.generation() > before, "views redraw");
        assert_eq!(f.chosen_substitute("Gone Grotesk").as_deref(), Some(other));
        assert_eq!(f.substitute("Gone Grotesk").as_deref(), Some(other));
        // The automatic one is still known (#6441).
        assert_eq!(f.automatic_substitute("Gone Grotesk").as_deref(), Some(auto.as_str()));
        // Bold text of the family too, and other families are not touched.
        assert!(f.face_for("Gone Grotesk", true, false).is_some());
        assert_eq!(f.substitute("Other Gone").as_deref(), Some(auto.as_str()));
        f.set_substitute("Gone Grotesk", None);
        assert_eq!(f.substitute("Gone Grotesk"), Some(auto));
        assert!(f.chosen_substitute("Gone Grotesk").is_none());
    }

    /// The file to embed for a face is the one that draws its text
    /// (#1009): found by the legacy name, by the family of a name with a
    /// weight, the regular face for a style the family lacks, a variable
    /// font at any weight; never a stand-in's.
    #[test]
    fn the_file_embedded_for_a_face_is_the_one_that_draws_it() {
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let f = system_with(&[SELAWIK, SELAWIK_BOLD, QUICKSAND]);
        let file = |family: &str, bold: bool, italic: bool| {
            f.face_file(family, bold, italic).map(|d| d.len())
        };
        assert_eq!(file("Selawik", false, false), Some(SELAWIK.len()));
        assert_eq!(file("Selawik", true, false), Some(SELAWIK_BOLD.len()));
        assert_eq!(file("Selawik", true, true), Some(SELAWIK_BOLD.len()));
        assert_eq!(file("Selawik", false, true), Some(SELAWIK.len()));
        assert_eq!(
            file("Selawik SemiBold", false, false),
            Some(SELAWIK_BOLD.len())
        );
        assert_eq!(file("Quicksand", true, false), Some(QUICKSAND.len()));
        assert_eq!(file("Quicksand Light", false, false), Some(QUICKSAND.len()));
        assert_eq!(file("Nowhere Sans", false, false), None);
    }

    /// A package copies the file a face came from (#852): the path of
    /// the face that draws the text, none for a stand-in or a font loaded
    /// from memory.
    #[test]
    fn the_path_of_a_face_is_the_file_it_came_from() {
        let dir = std::env::temp_dir().join(format!("tracedraw-facepath-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("Selawik-Regular.ttf");
        std::fs::write(&path, SELAWIK).expect("written");
        let f = system_with(&[QUICKSAND]);
        f.install_paths(std::slice::from_ref(&path));
        assert_eq!(f.face_path("Selawik", false, false), Some(path.clone()));
        assert_eq!(f.face_path("Selawik", true, true), Some(path));
        assert_eq!(f.face_path("Quicksand", false, false), None, "from memory");
        assert_eq!(f.face_path("Nowhere Sans", false, false), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Save As's Embed fonts: the installed faces the text uses go with
    /// the drawing when their licence allows it, each file once, the
    /// regular face standing in for a style the family lacks; a family
    /// that came with a document or a file already carried is not added
    /// again (#275).
    #[test]
    fn installed_fonts_the_text_uses_are_embedded_when_their_licence_allows() {
        const SELAWIK_BOLD: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Bold.ttf");
        let restricted = with_fs_type(QUICKSAND, 2);
        let f = system_with(&[SELAWIK, SELAWIK_BOLD, &restricted]);
        let text = |family: &str, bold: bool, italic: bool| {
            let mut sp = TextSpan::new("Hi", family, 12.0);
            sp.bold = bold;
            sp.italic = italic;
            tracedraw_core::Shape::new(
                tracedraw_core::ShapeId(1),
                tracedraw_core::ShapeKind::Text {
                    spans: vec![sp],
                    origin: Point::ZERO,
                    frame: None,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                },
            )
        };
        let mut doc = tracedraw_core::Document::default();
        let shapes = &mut doc.pages[0].layers[0].shapes;
        shapes.push(text("Selawik", false, false));
        shapes.push(text("Selawik", true, false));
        // Italic: the family has none, so its regular face goes (once).
        shapes.push(text("Selawik", false, true));
        // A restricted licence: left out. A family nobody has: nothing.
        shapes.push(text("Quicksand", false, false));
        shapes.push(text("Nowhere Sans", false, false));
        let add = f.fonts_to_embed(&doc);
        let mut families: Vec<&str> = add.iter().map(|d| d.family.as_str()).collect();
        families.sort();
        assert_eq!(families, ["Selawik", "Selawik"]);
        let mut sizes: Vec<usize> = add.iter().map(|d| d.data.len()).collect();
        sizes.sort();
        let mut want = vec![SELAWIK.len(), SELAWIK_BOLD.len()];
        want.sort();
        assert_eq!(sizes, want);
        let saved = f.with_embedded_fonts(&doc);
        assert_eq!(saved.fonts.len(), 2);
        // Saved again, the carried files are not added twice.
        assert!(matches!(
            f.with_embedded_fonts(&saved),
            std::borrow::Cow::Borrowed(_)
        ));
        // A family that came with a document is the carried fonts' business.
        let g = system_with(&[]);
        g.add_document_fonts(&[DocumentFont::new("Selawik", SELAWIK.to_vec())]);
        assert!(g.fonts_to_embed(&doc).is_empty());
        // Nothing to embed: the drawing is left as it is.
        assert!(matches!(
            g.with_embedded_fonts(&doc),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// Vertical text with its columns left to right (#1986): every
    /// written line is the right to left one mirrored across its band, so
    /// the columns go right from the frame's left edge, the letters keep
    /// their orientation (each column is the other's moved sideways), and
    /// the caret's lines say so.
    #[test]
    fn vertical_columns_can_run_left_to_right() {
        use tracedraw_core::document::VerticalColumns;
        let f = system_with(&[SELAWIK]);
        let mut sp = TextSpan::new("abcd abcd abcd abcd abcd", "Selawik", 24.0);
        sp.size_pt = 24.0;
        let spans = [sp];
        let mut rtl = ParagraphStyle::default();
        rtl.vertical = true;
        let mut ltr = rtl.clone();
        ltr.vertical_columns = VerticalColumns::LeftToRight;
        // Columns 40 mm deep across a frame 60 mm wide.
        let frame = Some(Size::new(60.0, 40.0));
        let lay = |para: &ParagraphStyle, frame: Option<Size>| {
            f.layout(&TextRequest {
                spans: &spans,
                frame,
                align: TextAlign::Left,
                para,
                on_path: None,
            })
        };
        let (r, l) = (lay(&rtl, frame), lay(&ltr, frame));
        assert!(!r.columns_left_to_right && l.columns_left_to_right);
        assert!(r.lines.len() >= 2, "{} lines", r.lines.len());
        assert_eq!(r.lines.len(), l.lines.len());
        assert_eq!(r.glyphs, l.glyphs);
        assert_eq!(r.overflow, l.overflow);
        for (a, b) in r.lines.iter().zip(&l.lines) {
            assert_eq!((a.start_char, a.end_char), (b.start_char, b.end_char));
            assert_eq!(a.edges, b.edges);
            let m = mirrored_baseline(a.baseline, a.ascent, a.descent);
            assert!((b.baseline - m).abs() < 1e-9, "{} vs {m}", b.baseline);
        }
        // Across the frame: right to left the columns go left from its
        // right edge (x <= 0), left to right they go right from its left
        // edge (x >= 0), the first column at the edge.
        let col =
            |t: &TextLayout, i: usize| (t.line_frame() * Point::new(0.0, t.lines[i].baseline)).x;
        assert!(col(&r, 0) > col(&r, 1) && col(&r, 0) < 0.0);
        assert!(col(&l, 0) < col(&l, 1) && col(&l, 0) > 0.0);
        let (rb, lb) = (r.path.bounding_box(), l.path.bounding_box());
        assert!(rb.x1 <= 0.5 && rb.x0 < -5.0, "{rb:?}");
        assert!(lb.x0 >= -0.5 && lb.x1 > 5.0, "{lb:?}");
        // The same depth down the columns, the same room across.
        assert!((rb.y0 - lb.y0).abs() < 1e-6 && (rb.y1 - lb.y1).abs() < 1e-6);
        assert!((rb.width() - lb.width()).abs() < 1.0, "{rb:?} {lb:?}");
        assert!(l.bounds.x0.abs() < 1e-9 && r.bounds.x1.abs() < 1e-9);

        // One column: the letters only move sideways, never mirror.
        let short = [TextSpan {
            text: "ab".into(),
            ..spans[0].clone()
        }];
        let one = |para: &ParagraphStyle| {
            f.layout(&TextRequest {
                spans: &short,
                frame: None,
                align: TextAlign::Left,
                para,
                on_path: None,
            })
        };
        let (r1, l1) = (one(&rtl), one(&ltr));
        let line = &r1.lines[0];
        let dx = mirrored_baseline(line.baseline, line.ascent, line.descent) - line.baseline;
        let moved = Affine::translate((dx, 0.0)) * r1.path.clone();
        let (a, b) = (moved.bounding_box(), l1.path.bounding_box());
        for (p, q) in [(a.x0, b.x0), (a.x1, b.x1), (a.y0, b.y0), (a.y1, b.y1)] {
            assert!((p - q).abs() < 1e-6, "{a:?} vs {b:?}");
        }
        assert!((moved.area() - l1.path.area()).abs() < 1e-6);
        // The setting is ignored for text in lines.
        let mut flat = ltr.clone();
        flat.vertical = false;
        let h = lay(&flat, frame);
        assert!(!h.vertical && !h.columns_left_to_right);
    }

    /// Vertical text (#257): the written line becomes a column going
    /// down from the origin, Latin letters turned a quarter clockwise
    /// (their tops to the right of the column's axis), an upright letter
    /// centred on the axis with its em top at the pen; the reported
    /// lines stay as written, and `line_frame` turns them.
    #[test]
    fn vertical_text_sets_columns_with_turned_and_upright_letters() {
        let mut para = ParagraphStyle::default();
        para.vertical = true;
        fn req<'a>(spans: &'a [TextSpan], para: &'a ParagraphStyle) -> TextRequest<'a> {
            TextRequest {
                spans,
                frame: None,
                align: TextAlign::Left,
                para,
                on_path: None,
            }
        }
        let f = system_with(&[SELAWIK]);
        // Four letters: a line longer than it is high.
        let mut ab = TextSpan::new("abcd", "Selawik", 72.0);
        ab.size_pt = 72.0;
        let flat = f.layout(&req(std::slice::from_ref(&ab), &ParagraphStyle::default()));
        let tall = f.layout(&req(std::slice::from_ref(&ab), &para));
        assert!(tall.vertical && !flat.vertical);
        assert_eq!(tall.glyphs, 4);
        // The same written line: edges from the origin to the right.
        assert_eq!(tall.lines.len(), 1);
        assert_eq!(tall.lines[0].edges, flat.lines[0].edges);
        assert_eq!(
            tall.line_frame(),
            tracedraw_core::document::vertical_line_frame()
        );
        // Turned: the glyphs run down from the top, as deep as the line
        // was long, and sit to the right of the axis (x = 0) as high as
        // the letters stood.
        let (fb, tb) = (flat.bounds, tall.bounds);
        assert!(tb.height() > tb.width(), "{tb:?}");
        assert!(
            (tb.y0 - -fb.x1).abs() < 1e-6 && tb.y1.abs() < 1e-6,
            "{tb:?} vs {fb:?}"
        );
        assert!(
            (tb.x1 - fb.y1).abs() < 1e-6 && (tb.x0 - fb.y0).abs() < 1e-6,
            "{tb:?} vs {fb:?}"
        );
        let pb = tall.path.bounding_box();
        assert!(pb.y1 < 0.5 && pb.y0 > -fb.x1 - 0.5, "{pb:?}");
        assert!(pb.x0 > -0.5 && pb.x1 < fb.y1 + 0.5, "{pb:?}");
        // The turn itself: a point of the written line maps as a quarter
        // turn clockwise.
        let turn = tall.line_frame();
        let p = turn * Point::new(10.0, 2.0);
        assert!(
            (p.x - 2.0).abs() < 1e-9 && (p.y - -10.0).abs() < 1e-9,
            "{p:?}"
        );

        // An upright letter (a circle the system fonts have): centred on
        // the axis, within the em below the pen.
        let f = fonts();
        let mut circle = TextSpan::new("\u{25CB}", "Selawik", 72.0);
        circle.size_pt = 72.0;
        let l = f.layout(&req(std::slice::from_ref(&circle), &para));
        if l.glyphs == 1 && !l.path.elements().is_empty() {
            // (The circle may come from another font, with its own
            // ascent: it hangs from the pen by that ascent.)
            let b = l.path.bounding_box();
            let em = 72.0 * PT_MM;
            assert!(b.center().x.abs() < em * 0.2, "{b:?}");
            assert!(b.y1 <= 0.5 && b.y0 >= -1.4 * em, "{b:?}");
        }
        // Text on a path is never vertical.
        let on_path = TextOnPath {
            path: {
                let mut p = BezPath::new();
                p.move_to((0.0, 0.0));
                p.line_to((100.0, 0.0));
                p
            },
            ..Default::default()
        };
        let l = f.layout(&TextRequest {
            spans: std::slice::from_ref(&ab),
            frame: None,
            align: TextAlign::Left,
            para: &para,
            on_path: Some(&on_path),
        });
        assert!(!l.vertical);
    }

    #[test]
    fn letters_that_stand_upright_in_columns() {
        for c in ['日', 'あ', 'ア', '한', '。', '「', 'ａ', '○', '①', '😀'] {
            assert!(upright(c), "{c}");
        }
        for c in ['A', 'z', '1', '.', ' ', 'é', 'Ω', 'я', 'ب'] {
            assert!(!upright(c), "{c}");
        }
    }

    #[test]
    fn paragraph_text_splits_into_one_artistic_text_per_line() {
        if !has_fonts() {
            return;
        }
        install();
        let kind = tracedraw_core::ShapeKind::Text {
            spans: vec![span("one two three four five six seven eight nine ten")],
            origin: Point::ZERO,
            frame: Some(Size::new(20.0, 200.0)),
            align: TextAlign::Center,
            para: ParagraphStyle::default(),
            on_path: None,
        };
        let lines = tracedraw_core::document::paragraph_lines(&kind).expect("lines");
        assert!(lines.len() > 1);
        let mut joined = String::new();
        let mut last_y = f64::INFINITY;
        for line in &lines {
            let tracedraw_core::ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                ..
            } = line
            else {
                panic!("not text");
            };
            assert!(frame.is_none());
            assert!(matches!(align, TextAlign::Left));
            // Lines run downwards from the top of the frame.
            assert!(origin.y < last_y && origin.y <= 200.0);
            last_y = origin.y;
            for sp in spans {
                joined.push_str(&sp.text);
            }
        }
        let words: Vec<&str> = joined.split_whitespace().collect();
        assert_eq!(
            words.join(" "),
            "one two three four five six seven eight nine ten"
        );
        // Artistic text has no lines to split.
        let artistic = tracedraw_core::ShapeKind::Text {
            spans: vec![span("x")],
            origin: Point::ZERO,
            frame: None,
            align: TextAlign::Left,
            para: ParagraphStyle::default(),
            on_path: None,
        };
        assert!(tracedraw_core::document::paragraph_lines(&artistic).is_none());
    }

    #[test]
    fn paragraph_lines_preserving_align_keeps_center_and_right() {
        if !has_fonts() {
            return;
        }
        install();
        for align in [TextAlign::Center, TextAlign::Right] {
            let kind = tracedraw_core::ShapeKind::Text {
                spans: vec![span("first centered line\nsecond shorter")],
                origin: Point::ZERO,
                frame: Some(Size::new(60.0, 100.0)),
                align,
                para: ParagraphStyle::default(),
                on_path: None,
            };
            let plain = tracedraw_core::document::paragraph_lines(&kind).expect("plain");
            let aligned =
                tracedraw_core::document::paragraph_lines_preserving_align(&kind).expect("aligned");
            assert_eq!(plain.len(), aligned.len());
            for (p, a) in plain.iter().zip(&aligned) {
                let tracedraw_core::ShapeKind::Text { align: got, .. } = a else {
                    panic!("expected text line");
                };
                assert_eq!(*got, align);
                let bp = tracedraw_core::document::text_outline::bounds(
                    &tracedraw_core::document::text_outline::TextRequest {
                        spans: match p {
                            tracedraw_core::ShapeKind::Text { spans, .. } => spans,
                            _ => panic!("text"),
                        },
                        frame: None,
                        align: TextAlign::Left,
                        para: &ParagraphStyle::default(),
                        on_path: None,
                    },
                )
                .expect("plain bounds");
                let op = match p {
                    tracedraw_core::ShapeKind::Text { origin, .. } => *origin,
                    _ => panic!("text"),
                };
                let ba = tracedraw_core::document::text_outline::bounds(
                    &tracedraw_core::document::text_outline::TextRequest {
                        spans: match a {
                            tracedraw_core::ShapeKind::Text { spans, .. } => spans,
                            _ => panic!("text"),
                        },
                        frame: None,
                        align,
                        para: &ParagraphStyle::default(),
                        on_path: None,
                    },
                )
                .expect("aligned bounds");
                let oa = match a {
                    tracedraw_core::ShapeKind::Text { origin, .. } => *origin,
                    _ => panic!("text"),
                };
                assert!(
                    ((bp.x0 + op.x) - (ba.x0 + oa.x)).abs() < 1e-4
                        && ((bp.x1 + op.x) - (ba.x1 + oa.x)).abs() < 1e-4
                        && (op.y - oa.y).abs() < 1e-6,
                    "placed glyph box drifted for {align:?}: {:?} vs {:?}",
                    (bp.x0 + op.x, bp.x1 + op.x, op.y),
                    (ba.x0 + oa.x, ba.x1 + oa.x, oa.y),
                );
            }
        }
    }

    /// #6937: paragraph text written as one artistic text a line keeps
    /// each paragraph's bullet as a text of its own, before the line,
    /// where the frame draws it; a line without a bullet gets none.
    #[test]
    fn paragraph_lines_keep_the_bullets() {
        if !has_fonts() {
            return;
        }
        install();
        let kind = tracedraw_core::ShapeKind::Text {
            spans: vec![span("One\nTwo")],
            origin: Point::ZERO,
            frame: Some(Size::new(100.0, 50.0)),
            align: TextAlign::Left,
            para: ParagraphStyle {
                bullets: true,
                bullet_indent: 6.0,
                ..ParagraphStyle::default()
            },
            on_path: None,
        };
        let texts: Vec<(String, f64, f64)> = tracedraw_core::document::paragraph_lines(&kind)
            .expect("lines")
            .into_iter()
            .filter_map(|l| match l {
                tracedraw_core::ShapeKind::Text { spans, origin, .. } => Some((
                    spans.iter().map(|s| s.text.as_str()).collect(),
                    origin.x,
                    origin.y,
                )),
                _ => None,
            })
            .collect();
        let bullets: Vec<_> = texts.iter().filter(|(t, _, _)| t == "\u{2022}").collect();
        assert_eq!(bullets.len(), 2, "{texts:?}");
        for word in ["One", "Two"] {
            let w = texts.iter().find(|(t, _, _)| t == word).expect("word");
            let b = bullets
                .iter()
                .find(|(_, _, y)| (y - w.2).abs() < 1e-6)
                .expect("a bullet on the word's line");
            assert!(b.1 < w.1 - 1.0, "{texts:?}");
        }
    }

    /// #5347: paragraph text written as one artistic text a line keeps
    /// a tab's dotted leader as a text of dots over the gap, between
    /// the parts the tab parts; a stop without a leader leaves the gap
    /// blank as before.
    #[test]
    fn paragraph_lines_keep_tab_leaders_as_dots() {
        if !has_fonts() {
            return;
        }
        install();
        let kind = |leader: Option<char>| tracedraw_core::ShapeKind::Text {
            spans: vec![span("Intro\t12")],
            origin: Point::ZERO,
            frame: Some(Size::new(100.0, 50.0)),
            align: TextAlign::Left,
            para: ParagraphStyle {
                tabs: vec![tracedraw_core::TabStop {
                    pos: 80.0,
                    kind: tracedraw_core::TabKind::Right,
                    leader,
                }],
                ..ParagraphStyle::default()
            },
            on_path: None,
        };
        let texts = |k| -> Vec<(String, f64)> {
            tracedraw_core::document::paragraph_lines(&k)
                .expect("lines")
                .into_iter()
                .filter_map(|l| match l {
                    tracedraw_core::ShapeKind::Text { spans, origin, .. } => {
                        Some((spans.iter().map(|s| s.text.as_str()).collect(), origin.x))
                    }
                    _ => None,
                })
                .collect()
        };
        let plain = texts(kind(None));
        assert_eq!(plain.len(), 2, "{plain:?}");
        let dotted = texts(kind(Some('.')));
        assert_eq!(dotted.len(), 3, "{dotted:?}");
        let dots = dotted
            .iter()
            .find(|(t, _)| t.chars().all(|c| c == '.'))
            .expect("a text of dots");
        assert!(dots.0.len() > 20, "{dots:?}");
        // Between the word and the number.
        let intro = dotted.iter().find(|(t, _)| t == "Intro").expect("intro");
        let num = dotted.iter().find(|(t, _)| t == "12").expect("number");
        assert!(dots.1 > intro.1 && dots.1 < num.1, "{dotted:?}");
    }

    #[test]
    fn symbol_encoded_text_reads_as_the_characters_it_draws() {
        assert!(symbol_encoded("Symbol") && symbol_encoded("SymbolMT"));
        assert!(!symbol_encoded("Times New Roman"));
        assert_eq!(symbol_to_unicode('\u{c4}'), '\u{2297}');
        assert_eq!(symbol_to_unicode('\u{f0ac}'), '\u{2190}');
        assert_eq!(symbol_to_unicode('a'), '\u{3b1}');
        assert_eq!(symbol_to_unicode('1'), '1');
        // No character there, or outside the encoding: unchanged.
        assert_eq!(symbol_to_unicode('\u{80}'), '\u{80}');
        assert_eq!(symbol_to_unicode('\u{2295}'), '\u{2295}');
        // Without a symbol font installed the codes draw as those signs.
        let f = fonts();
        if f.has_family("Symbol") || !has_fonts() {
            return;
        }
        let mut code = span("\u{c4}");
        code.font_family = "Symbol".into();
        let mut sign = span("\u{2297}");
        sign.font_family = "Symbol".into();
        let a = f.outline(&[code]);
        let b = f.outline(&[sign]);
        assert_eq!(a.path.elements().len(), b.path.elements().len());
    }

    #[test]
    fn a_big_first_letter_opens_up_only_its_own_line() {
        if !has_fonts() {
            return;
        }
        let mut cap = span("L");
        cap.size_pt = 48.0;
        let body = span(&"word ".repeat(60));
        let para = ParagraphStyle::default();
        let layout = fonts().layout(&TextRequest {
            spans: &[cap, body.clone()],
            frame: Some(Size::new(40.0, 400.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        let plain = fonts().layout(&TextRequest {
            spans: &[body],
            frame: Some(Size::new(40.0, 400.0)),
            align: TextAlign::Left,
            para: &para,
            on_path: None,
        });
        let gap = |l: &TextLayout, i: usize| l.lines[i].baseline - l.lines[i + 1].baseline;
        assert!(layout.lines.len() > 3);
        // The first line drops by the big letter's height; the others keep
        // the spacing of the body text.
        assert!(layout.lines[0].baseline < plain.lines[0].baseline * 2.0);
        assert!((gap(&layout, 1) - gap(&plain, 1)).abs() < 1e-6);
        assert!((gap(&layout, 2) - gap(&plain, 2)).abs() < 1e-6);
    }
}

#[cfg(test)]
mod many_tuples {
    use super::*;

    /// A subset of Roboto Flex (13 axes, 68 variation tuples on its
    /// "H"): the letters draw, at the default and at axis values set
    /// on the text (#870). The glyph reader refused any glyph with more
    /// than 32 variation tuples, so the font listed but drew nothing.
    #[test]
    fn a_variable_font_with_many_tuples_per_glyph_draws() {
        const ROBOTO_FLEX: &[u8] = include_bytes!("../testdata/RobotoFlex-subset.ttf");
        let mut db = fontdb::Database::new();
        db.load_font_data(ROBOTO_FLEX.to_vec());
        let f = FontSystem::from_db(db);
        assert!(f.has_family("Roboto Flex"));
        let axes = f.variation_axes("Roboto Flex", false, false);
        assert_eq!(axes.len(), 13, "{axes:?}");
        assert!(axes.iter().any(|a| a.tag == "wght"));
        let draw = |wdth: Option<f64>| {
            let mut s = TextSpan::new("Hello", "Roboto Flex", 100.0);
            s.set_variation("wdth", wdth);
            f.outline(&[s])
        };
        let plain = draw(None);
        assert!(!plain.path.elements().is_empty(), "the letters draw");
        let width = |l: &TextLayout| l.lines[0].edges.last().copied().unwrap_or(0.0);
        assert!(width(&plain) > 0.0);
        // The width axis at its narrowest makes the word narrower.
        let narrow = draw(Some(25.0));
        assert!(!narrow.path.elements().is_empty());
        assert!(
            width(&narrow) < width(&plain),
            "{} vs {}",
            width(&narrow),
            width(&plain)
        );
    }
}

#[cfg(test)]
mod optical_size {
    use super::*;

    /// #5858: a variable font's optical size follows the text's size in
    /// points (kept within the axis) when the text sets none; one the
    /// text sets still wins. It stayed at the font's default at every
    /// size, so small text came out wider or narrower than laid out
    /// elsewhere.
    #[test]
    fn the_optical_size_follows_the_text_size() {
        const ROBOTO_FLEX: &[u8] = include_bytes!("../testdata/RobotoFlex-subset.ttf");
        let mut db = fontdb::Database::new();
        db.load_font_data(ROBOTO_FLEX.to_vec());
        let f = FontSystem::from_db(db);
        let axes = f.variation_axes("Roboto Flex", false, false);
        let opsz = axes.iter().find(|a| a.tag == "opsz").expect("an opsz axis");
        assert!(opsz.min <= 9.0 && opsz.default > 9.0, "{opsz:?}");
        let width = |size: f64, opsz: Option<f64>| {
            let mut s = TextSpan::new("Hello", "Roboto Flex", size);
            s.set_variation("opsz", opsz);
            let l = f.outline(&[s]);
            l.lines[0].edges.last().copied().unwrap_or(0.0)
        };
        let default = opsz.default;
        // At 9 pt: drawn at optical size 9, not the default.
        assert!((width(9.0, None) - width(9.0, Some(9.0))).abs() < 1e-6);
        assert!(
            (width(9.0, None) - width(9.0, Some(default))).abs() > 1e-3,
            "{} {}",
            width(9.0, None),
            width(9.0, Some(default))
        );
        // A size past the axis keeps to its end.
        assert!((width(400.0, None) - width(400.0, Some(opsz.max))).abs() < 1e-6);
    }
}

#[cfg(test)]
mod font_folders {
    use super::*;

    /// The filter's folders are the font libraries' folders and the
    /// system's, not the subfolder each file is in (#867).
    #[test]
    fn fonts_count_as_in_their_library_folder() {
        const QUICKSAND: &[u8] = include_bytes!("../testdata/Quicksand-VF.ttf");
        let dir = std::env::temp_dir().join(format!("tracedraw-folders-{}", std::process::id()));
        let root = dir.join("My Fonts");
        let deep = root.join("google").join("quicksand");
        std::fs::create_dir_all(&deep).expect("dirs");
        let file = deep.join("Quicksand-VF.ttf");
        std::fs::write(&file, QUICKSAND).expect("font");
        let mut db = fontdb::Database::new();
        db.load_font_file(&file).expect("load");
        let f = FontSystem::from_db(db);
        // No library folder set: the file's own folder.
        assert_eq!(f.font_folders(), vec![deep.clone()]);
        assert_eq!(
            f.family_info("Quicksand").expect("info").folders,
            vec![deep.clone()]
        );
        // The library folder it lies under, once, whatever the subfolder.
        let g = f.generation();
        f.set_font_roots(std::slice::from_ref(&root));
        assert!(f.generation() > g, "cached lists read again");
        let g = f.generation();
        f.set_font_roots(std::slice::from_ref(&root));
        assert_eq!(f.generation(), g, "the same folders change nothing");
        assert_eq!(f.font_folders(), vec![root.clone()]);
        assert_eq!(
            f.family_info("Quicksand").expect("info").folders,
            vec![root.clone()]
        );
        // The deepest root wins; a root elsewhere does not count.
        f.set_font_roots(&[dir.clone(), root.join("google"), dir.join("Other")]);
        assert_eq!(f.folder_of(&file), Some(root.join("google")));
        assert!(!system_font_roots().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The system's font folders are left out of the filter's Folders,
    /// unless one was added to the font libraries (#867).
    #[test]
    fn the_filter_folders_leave_out_the_systems() {
        use std::path::PathBuf;
        let p = |s: &str| PathBuf::from(s);
        let found = vec![
            p("/home/u/My Fonts"),
            p("/usr/share/fonts"),
            p("/usr/share/fonts/truetype/dejavu"),
            p("/usr/local/share/fonts"),
        ];
        let system = [p("/usr/share/fonts"), p("/usr/local/share/fonts")];
        assert_eq!(
            without_system_folders(found.clone(), &[p("/home/u/My Fonts")], &system),
            vec![p("/home/u/My Fonts")]
        );
        assert_eq!(
            without_system_folders(found, &[p("/usr/local/share/fonts")], &system),
            vec![p("/home/u/My Fonts"), p("/usr/local/share/fonts")]
        );
    }

    /// The system's font folders are read once: the font list asks for
    /// them with every family it looks at, and reading them parses the
    /// whole fontconfig configuration on Linux (1.4 ms on a small one,
    /// so a list of a thousand families spent over a second in it).
    /// A thousand calls after the first take a few milliseconds, where
    /// a thousand fresh reads took over a second.
    #[test]
    fn system_font_roots_are_read_once() {
        let first = system_font_roots();
        assert_eq!(first, read_system_font_roots());
        let t = std::time::Instant::now();
        for _ in 0..1000 {
            assert_eq!(system_font_roots(), first);
        }
        let cached = t.elapsed();
        assert!(cached < std::time::Duration::from_millis(100), "{cached:?}");
    }

    /// #2741: Creative Cloud's Adobe Fonts folders, and its font files
    /// with no extension load while its other files are left.
    #[test]
    fn adobe_fonts_with_no_extension_are_loaded() {
        use std::path::PathBuf;
        let env = |name: &str| -> Option<String> {
            match name {
                "APPDATA" => Some("C:\\Users\\me\\AppData\\Roaming".into()),
                _ => None,
            }
        };
        let livetype = PathBuf::from("C:\\Users\\me\\AppData\\Roaming")
            .join("Adobe")
            .join("CoreSync")
            .join("plugins")
            .join("livetype");
        assert_eq!(
            adobe_font_dirs(&env),
            vec![livetype.join(".r"), livetype.join("r")]
        );
        let mac = adobe_font_dirs(&|name| (name == "HOME").then(|| "/Users/me".to_string()));
        assert!(mac[0].ends_with("Library/Application Support/Adobe/CoreSync/plugins/livetype/.r"));
        assert!(starts_a_font(b"OTTO...."));
        assert!(starts_a_font(&[0, 1, 0, 0, 0]));
        assert!(!starts_a_font(b"<?xml"));
        assert!(!starts_a_font(b"OT"));

        let dir = std::env::temp_dir().join(format!("tracedraw-adobe-{}", std::process::id()));
        let r = dir.join(".r");
        std::fs::create_dir_all(&r).unwrap();
        let font = include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Regular.ttf");
        std::fs::write(r.join("28419"), font).unwrap();
        std::fs::write(r.join("manifest"), b"<?xml version=\"1.0\"?>").unwrap();
        let mut db = fontdb::Database::new();
        let dirs = vec![r.clone(), dir.join("r")];
        assert_eq!(load_font_files_in(&mut db, &dirs), 1);
        assert!(db
            .faces()
            .any(|f| f.families.iter().any(|(n, _)| n.starts_with("Selawik"))));
        // Already loaded: not added twice.
        assert_eq!(load_font_files_in(&mut db, &dirs), 0);
        assert_eq!(db.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The system's folders are the ones the font database reads, so a
    /// font in a subfolder of one counts as in it (#867).
    #[test]
    fn system_folders_are_the_ones_the_database_reads() {
        use std::path::PathBuf;
        // Windows: the system folder is named by SYSTEMROOT, the user's
        // local and roaming folders by the profile.
        let env = |name: &str| -> Option<String> {
            match name {
                "SYSTEMROOT" => Some("C:\\WINDOWS".into()),
                "WINDIR" => Some("C:\\Windows".into()),
                "USERPROFILE" => Some("C:\\Users\\me".into()),
                "LOCALAPPDATA" => Some("C:\\Users\\me\\AppData\\Local".into()),
                _ => None,
            }
        };
        let roots = windows_font_roots(&env);
        let profile = PathBuf::from("C:\\Users\\me").join("AppData");
        let roaming = profile
            .join("Roaming")
            .join("Microsoft")
            .join("Windows")
            .join("Fonts");
        assert_eq!(roots[0], PathBuf::from("C:\\WINDOWS").join("Fonts"));
        assert!(roots.contains(&roaming), "{roots:?}");
        assert!(roots.contains(
            &profile
                .join("Local")
                .join("Microsoft")
                .join("Windows")
                .join("Fonts")
        ));
        let font = roaming.join("Quicksand-VF.ttf");
        assert_eq!(folder_under(&font, &roots), Some(roaming));
        // Without SYSTEMROOT, WINDIR; without either, C:\Windows.
        let windir = |name: &str| (name == "WINDIR").then(|| "D:\\Win".to_string());
        assert_eq!(
            windows_font_roots(&windir),
            vec![PathBuf::from("D:\\Win").join("Fonts")]
        );
        assert_eq!(
            windows_font_roots(&|_| None),
            vec![PathBuf::from("C:\\Windows").join("Fonts")]
        );

        // macOS: the on-demand fonts' asset folders, each font in a
        // subfolder of its own, count as the asset folder.
        let dir = std::env::temp_dir().join(format!("tracedraw-roots-{}", std::process::id()));
        let assets = dir.join("AssetsV2");
        let fonts7 = assets.join("com_apple_MobileAsset_Font7");
        let font3 = assets.join("com_apple_MobileAsset_Font3");
        let deep = fonts7.join("1234abcd.asset").join("AssetData");
        std::fs::create_dir_all(&deep).expect("dirs");
        std::fs::create_dir_all(&font3).expect("dirs");
        std::fs::create_dir_all(assets.join("com_apple_MobileAsset_Other")).expect("dirs");
        let roots = asset_font_roots(&assets);
        assert_eq!(roots, vec![font3, fonts7.clone()]);
        let font = deep.join("Font.ttf");
        assert_eq!(folder_under(&font, &roots), Some(fonts7));
        assert_eq!(folder_under(&font, &[]), Some(deep));
        assert!(asset_font_roots(&dir.join("missing")).is_empty());

        // Linux: the folders fontconfig lists, a library sorted into
        // subfolders among them; the usual folders when it lists none.
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            let library = dir.join("Library");
            let conf = dir.join("fonts.conf");
            std::fs::write(
                &conf,
                format!(
                    "<?xml version=\"1.0\"?><fontconfig><dir>{}</dir><dir>/usr/share/fonts</dir></fontconfig>",
                    library.display()
                ),
            )
            .expect("conf");
            let file = conf.to_string_lossy().into_owned();
            let env = move |name: &str| (name == "FONTCONFIG_FILE").then(|| file.clone());
            let roots = fontconfig_font_roots(&env);
            assert_eq!(
                roots,
                vec![library.clone(), PathBuf::from("/usr/share/fonts")]
            );
            let font = library
                .join("google")
                .join("quicksand")
                .join("Quicksand-VF.ttf");
            assert_eq!(folder_under(&font, &roots), Some(library));
            std::fs::write(&conf, "<?xml version=\"1.0\"?><fontconfig></fontconfig>")
                .expect("conf");
            let file = conf.to_string_lossy().into_owned();
            let env = move |name: &str| match name {
                "FONTCONFIG_FILE" => Some(file.clone()),
                "HOME" => Some("/home/me".to_string()),
                _ => None,
            };
            assert_eq!(
                fontconfig_font_roots(&env),
                vec![
                    PathBuf::from("/usr/share/fonts"),
                    PathBuf::from("/usr/local/share/fonts"),
                    PathBuf::from("/home/me/.fonts"),
                    PathBuf::from("/home/me/.local/share/fonts"),
                ]
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod family_spelling {
    use super::*;

    /// A family named without its spaces, as PDF files name fonts
    /// ("RobotoFlex" for Roboto Flex), draws in that family, not in a
    /// stand-in with other widths (#2323).
    #[test]
    fn a_family_spelt_without_spaces_is_found() {
        const ROBOTO_FLEX: &[u8] = include_bytes!("../testdata/RobotoFlex-subset.ttf");
        const QUICKSAND: &[u8] = include_bytes!("../testdata/Quicksand-VF.ttf");
        let mut db = fontdb::Database::new();
        db.load_font_data(QUICKSAND.to_vec());
        db.load_font_data(ROBOTO_FLEX.to_vec());
        let f = FontSystem::from_db(db);
        let own = f.face_for("Roboto Flex", false, false);
        assert!(own.is_some());
        assert_eq!(f.face_for("RobotoFlex", false, false), own);
        assert_eq!(f.face_for("roboto-flex", false, false), own);
        assert_ne!(f.face_for("Quicksand", false, false), own);
    }
}

#[cfg(test)]
mod font_refresh_tests {
    use super::font_file_changes;
    use std::path::{Path, PathBuf};

    /// Fonts installed with the program open are taken in, each file
    /// once; a removed file drops its faces; a font from another folder
    /// (not read again with the system's) stays (#5550).
    #[test]
    fn new_and_removed_font_files_are_found() {
        let id = fontdb::ID::dummy();
        let known = vec![
            (id, PathBuf::from("/fonts/a.ttf")),
            (id, PathBuf::from("/fonts/b.ttf")),
            (id, PathBuf::from("/library/own.otf")),
        ];
        let fresh = vec![
            PathBuf::from("/fonts/a.ttf"),
            PathBuf::from("/fonts/new.ttc"),
            PathBuf::from("/fonts/new.ttc"),
        ];
        let exists = |p: &Path| p != Path::new("/fonts/b.ttf");
        let (new_files, gone) = font_file_changes(&known, &fresh, exists);
        assert_eq!(new_files, vec![PathBuf::from("/fonts/new.ttc")]);
        assert_eq!(gone.len(), 1, "only the removed file's face goes");
        let (none, kept) = font_file_changes(&known, &fresh[..1], |_| true);
        assert!(none.is_empty() && kept.is_empty());
    }
}
