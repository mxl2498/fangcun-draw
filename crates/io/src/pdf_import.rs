//! PDF (and PDF-compatible AI) import.
//!
//! The content stream of every page is interpreted into TraceDraw objects:
//! paths with fills and outlines, images, text runs, form XObjects, axial
//! and radial shadings as fountain fills, constant alpha from ExtGStates,
//! and clipping paths as clip frames. The object parsing (xref, streams,
//! filters) is `lopdf`'s; everything after the operator list is here.
//!
//! Units: a PDF user unit is a point; the page's media box bottom-left
//! corner becomes our origin. Every result is best effort: anything the
//! importer does not understand is skipped with a warning, never an error.

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document as PdfDoc, Object, Stream};
use std::collections::HashMap;
use tracedraw_core::{
    document::{ParagraphStyle, Shape, ShapeKind, TextSpan},
    geometry::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Size, Vec2},
    id::IdSource,
    style::{Fountain, FountainKind, LineCap, LineJoin, Stop},
    Color, Fill, ShapeId, Stroke, TextAlign,
};

const PT_MM: f64 = 25.4 / 72.0;
const MAX_FORM_DEPTH: usize = 12;
const MAX_OPS: usize = 2_000_000;

/// One imported page.
#[derive(Debug, Clone)]
pub struct ImportedPage {
    pub size: Size,
    pub shapes: Vec<Shape>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportedPdf {
    pub pages: Vec<ImportedPage>,
    pub warnings: Vec<String>,
    pub title: Option<String>,
    /// The spot inks the pages' Separation colours name, numbered from 1
    /// in the order they came; `Color::Spot` of the shapes refers to them.
    pub inks: Vec<tracedraw_core::document::Ink>,
    /// The pictures that came in smaller than the file holds them, past
    /// [`ImportOptions::max_picture_pixels`] or when there was no memory
    /// for them (#1835), for the caller to say so.
    pub shrunk_pictures: Vec<ShrunkPicture>,
}

/// A picture read at a smaller size than the file holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShrunkPicture {
    /// The page it is on, from 0.
    pub page: usize,
    /// Its size in the file, in pixels.
    pub width: u32,
    pub height: u32,
    /// Its size in the drawing.
    pub new_width: u32,
    pub new_height: u32,
}

/// Does the buffer hold a PDF, possibly after an AI/PostScript preamble?
pub fn is_pdf(bytes: &[u8]) -> bool {
    pdf_start(bytes).is_some()
}

fn pdf_start(bytes: &[u8]) -> Option<usize> {
    let limit = bytes.len().min(1 << 20);
    bytes[..limit].windows(5).position(|w| w == b"%PDF-")
}

/// Why a PDF could not be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// The file is protected with a password to open it, and the password
    /// given (none, or a wrong one) does not open it.
    NeedsPassword,
    Failed(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NeedsPassword => {
                write!(f, "PDF is protected: the file needs a password to open")
            }
            ImportError::Failed(e) => write!(f, "{e}"),
        }
    }
}

impl From<String> for ImportError {
    fn from(e: String) -> Self {
        ImportError::Failed(e)
    }
}

/// How a PDF is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    /// Text drawn as curves from the fonts the file embeds, so it looks as
    /// it does in the file (text whose font is not embedded stays text,
    /// for the caller to turn into curves with the fonts it has, #386).
    pub text_as_curves: bool,
    /// The most pixels of a picture as it comes into the drawing: a larger
    /// one is shrunk by the smallest whole factor that brings it within,
    /// and listed in [`ImportedPdf::shrunk_pictures`]. By default
    /// [`FULL_PICTURE_PIXELS`], a memory guard: pictures come in at their
    /// own size (#1835). [`REDUCED_PICTURE_PIXELS`] for devices with
    /// less memory, or when the user asks for smaller pictures.
    pub max_picture_pixels: u64,
    /// Lines of text one under the other in the same font become
    /// paragraph text frames, linked where the text goes on in the next
    /// column or page (#2323); off, every line is a text of its own.
    /// Not with `text_as_curves`.
    pub text_as_paragraphs: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            text_as_curves: false,
            max_picture_pixels: FULL_PICTURE_PIXELS,
            text_as_paragraphs: false,
        }
    }
}

/// Most pixels of a picture read at its own size: 1.5 GB of RGBA, a guard
/// against running out of memory rather than a limit a picture is meant
/// to meet (the 165 megapixel picture of #1804 comes in whole).
pub const FULL_PICTURE_PIXELS: u64 = 375_000_000;

/// Most pixels of a picture when pictures are reduced (the browser, Android,
/// or the "Reduce very large pictures" choice): 320 MB of RGBA, no side
/// longer than 20000 pixels.
pub const REDUCED_PICTURE_PIXELS: u64 = 80_000_000;

/// Parse a PDF (or an AI file with embedded PDF) into pages of shapes.
pub fn parse(bytes: &[u8], ids: &mut IdSource) -> Result<ImportedPdf, String> {
    parse_with_password(bytes, ids, "").map_err(|e| e.to_string())
}

/// [`parse`] for a protected file, with its user or owner password.
pub fn parse_with_password(
    bytes: &[u8],
    ids: &mut IdSource,
    password: &str,
) -> Result<ImportedPdf, ImportError> {
    parse_with_options(bytes, ids, password, ImportOptions::default())
}

/// [`parse_with_password`] with the import options.
pub fn parse_with_options(
    bytes: &[u8],
    ids: &mut IdSource,
    password: &str,
    options: ImportOptions,
) -> Result<ImportedPdf, ImportError> {
    let start = pdf_start(bytes).ok_or_else(|| "not a PDF file".to_string())?;
    let doc = load(&bytes[start..], password)?;
    let mut out = ImportedPdf::default();
    out.title = doc
        .trailer
        .get(b"Info")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|d| d.get(b"Title").ok())
        .and_then(|t| t.as_str().ok())
        .map(pdf_string)
        .filter(|s| !s.trim().is_empty());
    let pages: Vec<lopdf::ObjectId> = doc.page_iter().collect();
    if pages.is_empty() {
        return Err(ImportError::Failed("PDF has no pages".into()));
    }
    let mut tounicode_fixes = HashMap::new();
    let mut line_widths = HashMap::new();
    let mut char_xs = HashMap::new();
    for (index, page_id) in pages.iter().enumerate() {
        let mut imp = Importer {
            doc: &doc,
            ids,
            tounicode_fixes: &mut tounicode_fixes,
            warnings: Vec::new(),
            shapes: Vec::new(),
            open: None,
            fonts: HashMap::new(),
            ops: 0,
            curves: options.text_as_curves,
            actual: None,
            second_strike: false,
            last_shown: None,
            shading_frame: None,
            type3_depth: 0,
            inks: std::mem::take(&mut out.inks),
            max_pixels: options.max_picture_pixels.max(1),
            shrunk: Vec::new(),
            in_mask: false,
            line_widths: std::mem::take(&mut line_widths),
            char_xs: std::mem::take(&mut char_xs),
            clip_texts: Vec::new(),
        };
        let mut page = imp.import_page(*page_id, index);
        crate::isolate_blends(&mut page.shapes, imp.ids);
        line_widths = std::mem::take(&mut imp.line_widths);
        char_xs = std::mem::take(&mut imp.char_xs);
        out.inks = std::mem::take(&mut imp.inks);
        out.shrunk_pictures.extend(
            imp.shrunk
                .into_iter()
                .map(|p| ShrunkPicture { page: index, ..p }),
        );
        out.warnings.extend(imp.warnings);
        out.pages.push(page);
    }
    out.warnings.dedup();
    if options.text_as_paragraphs && !options.text_as_curves {
        crate::pdf_paragraphs::make_paragraphs(&mut out.pages, &line_widths, &char_xs);
    } else if !options.text_as_curves {
        for page in &mut out.pages {
            crate::pdf_paragraphs::join_line_pieces(&mut page.shapes, &mut line_widths, &char_xs);
            narrow_wide_lines(&mut page.shapes, &line_widths);
        }
    }
    Ok(out)
}

/// Each line of text that comes out wider than the file draws it (its
/// font missing, or some of its letters, as the Hindi of a page mostly in
/// English, drawn by another font) narrowed to the file's width with its
/// character width (#4741): it ran on over the words after it on the
/// line. A line as wide as the file's, or narrower, stays as it is.
fn narrow_wide_lines(shapes: &mut [Shape], widths: &HashMap<ShapeId, f64>) {
    for s in shapes {
        match &mut s.kind {
            ShapeKind::Group { children } => narrow_wide_lines(children, widths),
            ShapeKind::ClipFrame { contents, .. } => narrow_wide_lines(contents, widths),
            ShapeKind::Text { spans, frame: None, on_path: None, .. } if spans.len() == 1 => {
                let Some(&want) = widths.get(&s.id) else {
                    continue;
                };
                let span = &mut spans[0];
                let text = span.text.trim_end().to_string();
                let drawn = tracedraw_text::fonts().measure(span, &text);
                if let Some(pct) = narrowed_width_pct(drawn, want) {
                    span.width_pct = pct;
                }
            }
            _ => {}
        }
    }
}

/// The character width that fits a line `drawn` mm wide into the `want`
/// mm the file gives it: only when it is more than 4% too wide, and never
/// below 40%.
fn narrowed_width_pct(drawn: f64, want: f64) -> Option<f64> {
    (drawn.is_finite() && want.is_finite() && want > 0.0 && drawn > want * 1.04)
        .then(|| (want / drawn * 100.0).clamp(40.0, 100.0))
}

// ----- Protected files ---------------------------------------------------
//
// The parser's own decryption is never used: the trailer's /Encrypt key is
// renamed (same length, so every offset stays right) and the objects are
// decrypted as they are read, with `pdf_crypt::Decryptor`.

/// What the trailer's /Encrypt key is renamed to.
const HIDDEN_ENCRYPT: &[u8] = b"/TDcrypt";

/// `bytes` with every /Encrypt name (not /EncryptMetadata) renamed; `None`
/// when there is none.
fn hide_encryption(bytes: &[u8]) -> Option<Vec<u8>> {
    const KEY: &[u8] = b"/Encrypt";
    let ends_name = |c: u8| {
        matches!(
            c,
            b' ' | b'\t'
                | b'\r'
                | b'\n'
                | 0x0C
                | 0
                | b'/'
                | b'<'
                | b'>'
                | b'['
                | b']'
                | b'('
                | b')'
                | b'{'
                | b'}'
                | b'%'
        )
    };
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0;
    while i + KEY.len() <= bytes.len() {
        if bytes[i] == b'/' && &bytes[i..i + KEY.len()] == KEY {
            let end = i + KEY.len();
            if bytes.get(end).is_none_or(|c| ends_name(*c)) {
                let o = out.get_or_insert_with(|| bytes.to_vec());
                o[i..end].copy_from_slice(HIDDEN_ENCRYPT);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// The decryption under way while the parser reads a protected file.
struct Pass {
    decryptor: crate::pdf_crypt::Decryptor,
    /// The /Encrypt dictionary's object, which is never encrypted.
    encrypt: Option<lopdf::ObjectId>,
    /// The objects of the object stream just read, which the parser hands
    /// over next; their strings were decrypted with the stream.
    members: std::collections::VecDeque<lopdf::ObjectId>,
    /// Streams whose data the parser fills in after the filter.
    late: Vec<lopdf::ObjectId>,
}

thread_local! {
    static PASS: std::cell::RefCell<Option<Pass>> = const { std::cell::RefCell::new(None) };
}

/// Clears the decryption state however the read ends.
struct PassGuard;

impl Drop for PassGuard {
    fn drop(&mut self) {
        PASS.with(|p| *p.borrow_mut() = None);
    }
}

/// Parser filter of the first read: dictionaries only (no streams), to
/// find the /Encrypt dictionary quickly.
fn dictionaries_only(
    id: lopdf::ObjectId,
    object: &mut Object,
) -> Option<(lopdf::ObjectId, Object)> {
    matches!(object, Object::Dictionary(_)).then(|| (id, object.clone()))
}

/// Parser filter of the second read: every object decrypted as it is read.
fn decrypt_as_read(id: lopdf::ObjectId, object: &mut Object) -> Option<(lopdf::ObjectId, Object)> {
    PASS.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(pass) = cell.as_mut() else {
            return;
        };
        if pass.members.front() == Some(&id) {
            pass.members.pop_front();
            return;
        }
        pass.members.clear();
        if pass.encrypt == Some(id) {
            return;
        }
        pass.decryptor.decrypt_object(id, object);
        if let Object::Stream(stream) = object {
            if stream.content.is_empty() && stream.start_position.is_some() {
                pass.late.push(id);
            } else if stream.dict.has_type(b"ObjStm") {
                if let Ok(objects) = lopdf::ObjectStream::new(stream) {
                    pass.members = objects.objects.keys().copied().collect();
                }
            }
        }
    });
    // The parser keeps `object` for objects read from the file and the
    // returned copy for objects from object streams.
    Some((id, object.clone()))
}

/// Parse a PDF, decrypting it with `password` (empty: the file opens
/// without one) when it is protected.
fn load(bytes: &[u8], password: &str) -> Result<PdfDoc, ImportError> {
    let Some(hidden) = hide_encryption(bytes) else {
        return PdfDoc::load_mem(bytes).map_err(|e| ImportError::Failed(format!("PDF: {e}")));
    };
    let read = |filter: fn(lopdf::ObjectId, &mut Object) -> Option<(lopdf::ObjectId, Object)>| {
        PdfDoc::load_mem_with_options(&hidden, lopdf::LoadOptions::with_filter(filter))
            .map_err(|e| ImportError::Failed(format!("PDF: {e}")))
    };
    let probe = read(dictionaries_only)?;
    let hidden_key = &HIDDEN_ENCRYPT[1..];
    let (encrypt, dict) = match probe.trailer.get(hidden_key) {
        Ok(Object::Reference(r)) => match probe.get_dictionary(*r) {
            Ok(d) => (Some(*r), d.clone()),
            Err(_) => {
                return Err(ImportError::Failed(
                    "PDF: the encryption dictionary is missing".into(),
                ))
            }
        },
        Ok(Object::Dictionary(d)) => (None, d.clone()),
        // The name was not the trailer's: a plain file.
        _ => return PdfDoc::load_mem(bytes).map_err(|e| ImportError::Failed(format!("PDF: {e}"))),
    };
    let id = probe
        .trailer
        .get(b"ID")
        .and_then(Object::as_array)
        .ok()
        .and_then(|a| a.first())
        .and_then(|o| o.as_str().ok())
        .map(<[u8]>::to_vec)
        .unwrap_or_default();
    drop(probe);
    let decryptor =
        crate::pdf_crypt::Decryptor::open(&dict, &id, password).map_err(|e| match e {
            crate::pdf_crypt::OpenError::NeedsPassword => ImportError::NeedsPassword,
            other => ImportError::Failed(format!("PDF is protected: {other}")),
        })?;
    let _guard = PassGuard;
    PASS.with(|p| {
        *p.borrow_mut() = Some(Pass {
            decryptor,
            encrypt,
            members: Default::default(),
            late: Vec::new(),
        })
    });
    let mut doc = read(decrypt_as_read)?;
    if let Some(pass) = PASS.with(|p| p.borrow_mut().take()) {
        for id in pass.late {
            if let Ok(Object::Stream(stream)) = doc.get_object_mut(id) {
                pass.decryptor.decrypt_stream_data(id, stream);
            }
        }
    }
    doc.trailer.remove(hidden_key);
    if let Some(e) = encrypt {
        doc.objects.remove(&e);
    }
    Ok(doc)
}

/// A `TJ` step on (in thousandths of an em) past which the next string
/// is a text of its own at its place, not the same text after a space: a
/// word space is about a quarter of an em, and a justified line stretches
/// it to about an em.
const TJ_APART: f64 = 1200.0;

/// Convert an imported PDF into a document (one page per PDF page).
pub fn to_document(imp: ImportedPdf, title: &str) -> tracedraw_core::Document {
    use tracedraw_core::document::{Layer, Page};
    let first = imp
        .pages
        .first()
        .map(|p| p.size)
        .unwrap_or(tracedraw_core::document::paper::A4);
    let mut doc = tracedraw_core::Document::new(imp.title.as_deref().unwrap_or(title), first);
    doc.pages.clear();
    doc.inks = imp.inks;
    for (i, p) in imp.pages.into_iter().enumerate() {
        let pid = doc.ids_mut().page();
        let lid = doc.ids_mut().layer();
        let mut layer = Layer::new(lid, "Layer 1");
        layer.shapes = p.shapes;
        doc.pages.push(Page {
            id: pid,
            name: format!("Page {}", i + 1),
            size: p.size,
            layers: vec![layer],
            guides: Vec::new(),
            background: None,
        });
    }
    open_in_colour_mode(&mut doc);
    doc
}

/// A drawing in RGB colours opens as an RGB document, so that saving it
/// keeps it one: a .cdr written as a CMYK document showed the contents of
/// its clip frames in CMYK in other readers (#3917). Every way a PDF
/// becomes a document calls this; the app's own open did not, so a PDF
/// opened there and saved as .cdr still went out as CMYK (#4096).
pub fn open_in_colour_mode(doc: &mut tracedraw_core::Document) {
    if mostly_rgb(doc) {
        let mode = tracedraw_core::document::PrimaryColorMode::Rgb;
        doc.metadata.primary_color_mode = mode;
        doc.defaults = doc.defaults.in_mode(mode);
    }
}

/// Whether more of the drawing's colours (fills, fountain stops and
/// outlines, inside groups and clip frames too) are RGB than CMYK.
fn mostly_rgb(doc: &tracedraw_core::Document) -> bool {
    use tracedraw_core::document::{Shape, ShapeKind};
    fn count(c: &Color, n: &mut (usize, usize)) {
        match c {
            Color::Rgb { .. } => n.0 += 1,
            Color::Cmyk { .. } => n.1 += 1,
            _ => {}
        }
    }
    fn walk(s: &Shape, n: &mut (usize, usize)) {
        match &s.fill {
            Fill::Solid(c) => count(c, n),
            Fill::Fountain(f) => f.stops.iter().for_each(|st| count(&st.color, n)),
            _ => {}
        }
        if let Some(st) = &s.stroke {
            count(&st.color, n);
        }
        match &s.kind {
            ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, n)),
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, n);
                contents.iter().for_each(|c| walk(c, n));
            }
            _ => {}
        }
    }
    let mut n = (0, 0);
    for s in doc
        .pages
        .iter()
        .flat_map(|p| &p.layers)
        .flat_map(|l| &l.shapes)
    {
        walk(s, &mut n);
    }
    n.0 > n.1
}

/// Text string (PDFDocEncoding or UTF-16BE with BOM).
fn pdf_string(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xfe && b[1] == 0xff {
        let units: Vec<u16> = b[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

#[derive(Clone)]
struct GState {
    ctm: Affine,
    /// The CTM the content stream started with (the page's, or a form's
    /// at its `Do` with its own matrix): pattern space is placed from
    /// it, not from the CTM at the time the pattern is chosen (8.7.2).
    pattern_ctm: Affine,
    fill: Option<Color>,
    stroke: Option<Color>,
    fill_pattern: Option<Fill>,
    /// Where the shading of `fill_pattern` lies on the page (see
    /// `Importer::shading_frame`).
    fill_frame: Option<[Point; 3]>,
    /// A shading chosen as the outline's colour (`/Pattern CS ... SCN`),
    /// with where it lies on the page, as `fill_pattern`.
    stroke_pattern: Option<Fill>,
    stroke_frame: Option<[Point; 3]>,
    fill_cs: ColorSpace,
    stroke_cs: ColorSpace,
    line_width: f64,
    cap: LineCap,
    join: LineJoin,
    /// The mitre limit as a ratio of mitre length to width (`M`, 10 when
    /// none is set).
    miter: f64,
    dash: Vec<f64>,
    /// How far along the dash pattern each subpath starts (the phase
    /// of `d`), in user space units.
    dash_phase: f64,
    fill_alpha: f64,
    stroke_alpha: f64,
    clip: Clip,
    // Text state.
    font: Option<std::rc::Rc<FontInfo>>,
    font_size: f64,
    char_spacing: f64,
    word_spacing: f64,
    hscale: f64,
    leading: f64,
    rise: f64,
    render_mode: i64,
    /// The luminosity soft mask objects are drawn under, as its fill.
    soft_mask: Option<SoftMask>,
    /// The blend mode (`BM`) objects are drawn with, as a merge mode;
    /// Normal when the state sets none.
    blend: tracedraw_core::live::MergeMode,
    /// Text drawn with a clipping render mode (4 to 7): what a shading
    /// painted after it fills, as the letters themselves (#5580).
    text_clip: Option<std::rc::Rc<Vec<Shape>>>,
}

impl Default for GState {
    fn default() -> Self {
        GState {
            ctm: Affine::IDENTITY,
            pattern_ctm: Affine::IDENTITY,
            fill: Some(Color::BLACK),
            stroke: Some(Color::BLACK),
            fill_pattern: None,
            fill_frame: None,
            stroke_pattern: None,
            stroke_frame: None,
            fill_cs: ColorSpace::Gray,
            stroke_cs: ColorSpace::Gray,
            line_width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 10.0,
            dash: Vec::new(),
            dash_phase: 0.0,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            clip: None,
            font: None,
            font_size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            hscale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render_mode: 0,
            soft_mask: None,
            blend: Default::default(),
            text_clip: None,
        }
    }
}

/// The clipping path in force, shared by every graphics state (and text
/// run) it applies to: objects clipped by the same one go in one clip
/// frame.
type Clip = Option<std::rc::Rc<ClipPath>>;

/// A clipping path in page space (mm): the intersection of every `W`,
/// `W*` and form bounding box in force (ISO 32000-1, 8.5.4), as a path
/// that covers the clipped area under the even-odd rule, which is how
/// curves fill in TraceDraw.
struct ClipPath {
    path: BezPath,
    bounds: Rect,
    /// The path when it is an axis-aligned rectangle: an object inside it
    /// is not changed by the clip and needs no frame.
    rect: Option<Rect>,
}

impl ClipPath {
    /// A clip from a path and the rule it is read with. Subpaths with no
    /// segment (a lone `m` before `W n`, as some producers write) clip
    /// nothing and are left out; `None` when nothing is left. A path read
    /// with the nonzero rule becomes its nonzero area as an even-odd path
    /// (a rectangle aside, which is the same under both), so a doubled
    /// outline or the middle of a star does not read as a hole.
    fn new(path: &BezPath, even_odd: bool) -> Option<ClipPath> {
        let mut subs: Vec<BezPath> = Vec::new();
        for el in path.elements() {
            if matches!(el, PathEl::MoveTo(_)) || subs.is_empty() {
                subs.push(BezPath::new());
            }
            if let Some(last) = subs.last_mut() {
                last.push(*el);
            }
        }
        subs.retain(|s| {
            s.elements()
                .iter()
                .any(|e| !matches!(e, PathEl::MoveTo(_) | PathEl::ClosePath))
        });
        if subs.is_empty() {
            return None;
        }
        let mut joined = BezPath::new();
        for s in &subs {
            joined.extend(s.elements().iter().copied());
        }
        let path = if !even_odd && axis_rect(&joined).is_none() {
            tracedraw_core::shaping::simplify(&joined)
        } else {
            joined
        };
        Some(ClipPath::from_path(path))
    }

    fn from_path(path: BezPath) -> ClipPath {
        let bounds = path.bounding_box();
        let rect = axis_rect(&path);
        ClipPath { path, bounds, rect }
    }

    fn from_rect(r: Rect) -> ClipPath {
        ClipPath::from_path(r.to_path(0.01))
    }

    /// Nothing can show through: an empty intersection.
    fn is_empty(&self) -> bool {
        self.path.elements().is_empty() || self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0
    }

    /// A box the clip leaves as it is (the clip is a rectangle round it).
    fn leaves(&self, b: Rect) -> bool {
        self.rect.is_some_and(|r| rect_contains(r, b))
    }

    /// The clip in force after clipping again with `path` (the current
    /// clip intersected with it, 8.5.4). The same clip comes back when the
    /// new path is a rectangle round it, so the objects before and after
    /// stay in one frame; a rectangle inside a rectangle is their
    /// overlap; anything else is the exact intersection of the two areas.
    fn intersect(old: &Clip, path: &BezPath, even_odd: bool) -> Clip {
        let Some(new) = ClipPath::new(path, even_odd) else {
            return old.clone();
        };
        let Some(old) = old else {
            return Some(std::rc::Rc::new(new));
        };
        if new.leaves(old.bounds) {
            return Some(old.clone());
        }
        let next = if old.leaves(new.bounds) {
            new
        } else if let (Some(a), Some(b)) = (old.rect, new.rect) {
            ClipPath::from_rect(a.intersect(b))
        } else {
            use tracedraw_core::shaping::{overlay, Op};
            ClipPath::from_path(overlay(&old.path, &new.path, Op::Intersect))
        };
        Some(std::rc::Rc::new(next))
    }
}

/// The box an object paints in: its outline's box grown by how far its
/// stroke reaches past the path (half the width, a square cap's or a mitred
/// corner's reach), so a thick stroke near a clip edge is judged by its ink.
fn ink_bounds(shape: &Shape) -> Rect {
    let b = shape.bounds();
    let Some(st) = &shape.stroke else {
        return b;
    };
    if !st.width.is_finite() || st.width <= 0.0 {
        return b;
    }
    let mut reach: f64 = 1.0;
    if st.cap == LineCap::Square {
        reach = reach.max(std::f64::consts::SQRT_2);
    }
    // A mitre reaches out only at a corner: a single straight or curved
    // stroke has none (with PDF's limit of 10, every line counted as ten
    // half widths wide).
    if st.join == LineJoin::Miter && has_corner(&shape.page_path()) {
        reach = reach.max(st.miter_ratio());
    }
    b.inflate(0.5 * st.width * reach, 0.5 * st.width * reach)
}

/// Whether `path` turns a corner a join is drawn at: a subpath of two
/// segments or more, or a closed one.
fn has_corner(path: &BezPath) -> bool {
    let mut segments = 0;
    for el in path.elements() {
        match el {
            PathEl::MoveTo(_) => segments = 0,
            PathEl::ClosePath => return true,
            _ => {
                segments += 1;
                if segments >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

fn rect_contains(r: Rect, b: Rect) -> bool {
    const EPS: f64 = 1e-6;
    r.x0 <= b.x0 + EPS && r.y0 <= b.y0 + EPS && r.x1 >= b.x1 - EPS && r.y1 >= b.y1 - EPS
}

/// The rectangle a path draws when it is one axis-aligned rectangle (`re`,
/// or four lines round one).
fn axis_rect(path: &BezPath) -> Option<Rect> {
    let mut pts: Vec<Point> = Vec::new();
    for (i, el) in path.elements().iter().enumerate() {
        match el {
            PathEl::MoveTo(p) if i == 0 => pts.push(*p),
            PathEl::LineTo(p) if i > 0 => pts.push(*p),
            PathEl::ClosePath if i > 0 => {}
            _ => return None,
        }
    }
    const EPS: f64 = 1e-7;
    let same = |a: f64, b: f64| (a - b).abs() <= EPS;
    if pts.len() == 5 && same(pts[0].x, pts[4].x) && same(pts[0].y, pts[4].y) {
        pts.pop();
    }
    if pts.len() != 4 {
        return None;
    }
    let (p0, p1, p2, p3) = (pts[0], pts[1], pts[2], pts[3]);
    let along_x = same(p0.y, p1.y) && same(p1.x, p2.x) && same(p2.y, p3.y) && same(p3.x, p0.x);
    let along_y = same(p0.x, p1.x) && same(p1.y, p2.y) && same(p2.x, p3.x) && same(p3.y, p0.y);
    (along_x || along_y).then(|| Rect::from_points(p0, p2))
}

/// Objects under one clip, collected until the clip changes or an object
/// the clip leaves alone comes: they become one clip frame.
struct OpenFrame {
    clip: std::rc::Rc<ClipPath>,
    shapes: Vec<Shape>,
}

/// A colour space as colours are read in it (ISO 32000-1 section 8.6).
/// ICC-based and CIE-based spaces go by their number of components.
#[derive(Clone, Debug, PartialEq)]
enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
    Pattern,
    /// A Separation space, or a DeviceN space with one colourant: one
    /// tint, 0 = no ink, 1 = full ink.
    Separation(Colorant),
    /// A DeviceN space: one tint per colourant.
    DeviceN(std::rc::Rc<[Colorant]>),
    /// An Indexed space: one index into a table of base colours.
    Indexed(std::rc::Rc<IndexedSpace>),
    /// A CIE L*a*b* space: L* from 0 to 100, a* and b* within `range`
    /// (amin, amax, bmin, bmax). Colours are read relative to the space's
    /// white point, so it needs no keeping.
    Lab(LabSpace),
}

/// The a*, b* range of a Lab colour space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LabSpace {
    range: [f64; 4],
}

impl LabSpace {
    /// The space with the default range.
    const DEFAULT: LabSpace = LabSpace {
        range: [-100.0, 100.0, -100.0, 100.0],
    };

    /// L*, a*, b* from samples of 0 to 1, as the default Decode array of
    /// a picture or the bytes of an Indexed table read them.
    fn decode_unit(&self, u: [f64; 3]) -> [f64; 3] {
        let [amin, amax, bmin, bmax] = self.range;
        [u[0] * 100.0, amin + u[1] * (amax - amin), bmin + u[2] * (bmax - bmin)]
    }

    /// The sRGB colour of L*, a*, b* (CIE 1976 to XYZ, relative to the
    /// white point, then the D50-adapted sRGB primaries).
    fn rgb(&self, lab: [f64; 3]) -> Color {
        let [amin, amax, bmin, bmax] = self.range;
        let l = lab[0].clamp(0.0, 100.0);
        let a = lab[1].clamp(amin.min(amax), amin.max(amax));
        let b = lab[2].clamp(bmin.min(bmax), bmin.max(bmax));
        let fy = (l + 16.0) / 116.0;
        let fx = fy + a / 500.0;
        let fz = fy - b / 200.0;
        let g = |t: f64| {
            if t > 6.0 / 29.0 {
                t * t * t
            } else {
                3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0)
            }
        };
        // Relative to the white point, then placed on D50.
        let (x, y, z) = (g(fx) * 0.9642, g(fy), g(fz) * 0.8249);
        let lin = [
            3.1338561 * x - 1.6168667 * y - 0.4906146 * z,
            -0.9787684 * x + 1.9161415 * y + 0.0334540 * z,
            0.0719453 * x - 0.2289914 * y + 1.4052427 * z,
        ];
        let [r, g, b] = lin.map(|c| {
            let c = c.clamp(0.0, 1.0);
            let v = if c <= 0.0031308 {
                12.92 * c
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            v as f32
        });
        Color::Rgb { r, g, b }
    }
}

/// The table of an Indexed colour space.
#[derive(Debug, PartialEq)]
struct IndexedSpace {
    base: ColorSpace,
    /// The highest index.
    hival: usize,
    /// `hival + 1` entries of one byte per base component.
    lookup: Vec<u8>,
}

/// The colourant of a Separation (or one of a DeviceN) colour space.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Colorant {
    /// `All`: every separation, the registration colour.
    All,
    /// `None`: never marks.
    None,
    /// A process colourant (`Cyan`, `Magenta`, `Yellow`, `Black`): its
    /// place in C, M, Y, K.
    Process(usize),
    /// A spot ink: its number among the import's inks and its process
    /// stand-in at full tint.
    Ink { id: u32, cmyk: [f32; 4] },
}

impl Colorant {
    /// The colour at tint `t` (0 to 1); `None` for the `None` colourant.
    fn color(self, t: f32) -> Option<Color> {
        match self {
            // Registration colour has no tint: a lighter one is the same
            // share of every process ink.
            Colorant::All if t >= 1.0 - 1e-4 => Some(Color::Registration),
            Colorant::Ink { id, cmyk } => Some(Color::Spot {
                ink: id,
                tint: t,
                c: cmyk[0],
                m: cmyk[1],
                y: cmyk[2],
                k: cmyk[3],
            }),
            Colorant::None => None,
            other => {
                let [c, m, y, k] = other.cmyk(t);
                Some(Color::Cmyk { c, m, y, k })
            }
        }
    }

    /// The process inks of tint `t`.
    fn cmyk(self, t: f32) -> [f32; 4] {
        match self {
            Colorant::All => [t; 4],
            Colorant::None => [0.0; 4],
            Colorant::Process(i) => {
                let mut v = [0.0; 4];
                if let Some(x) = v.get_mut(i) {
                    *x = t;
                }
                v
            }
            Colorant::Ink { cmyk, .. } => cmyk.map(|v| v * t),
        }
    }
}

impl ColorSpace {
    fn components(&self) -> usize {
        match self {
            ColorSpace::Gray | ColorSpace::Separation(_) | ColorSpace::Indexed(_) => 1,
            ColorSpace::Rgb | ColorSpace::Lab(_) => 3,
            ColorSpace::Cmyk => 4,
            ColorSpace::DeviceN(c) => c.len(),
            ColorSpace::Pattern => 0,
        }
    }

    /// The components of the colour `cs` and `CS` start with: full tint
    /// in Separation and DeviceN spaces, black in the others (index 0 in
    /// an Indexed space).
    fn initial(&self) -> Vec<f64> {
        match self {
            ColorSpace::Separation(_) | ColorSpace::DeviceN(_) => vec![1.0; self.components()],
            ColorSpace::Cmyk => vec![0.0, 0.0, 0.0, 1.0],
            _ => vec![0.0; self.components()],
        }
    }

    /// Paints nothing: the `None` colourant (ISO 32000-1 8.6.6.4).
    fn never_marks(&self) -> bool {
        match self {
            ColorSpace::Separation(c) => *c == Colorant::None,
            ColorSpace::DeviceN(cs) => cs.iter().all(|c| *c == Colorant::None),
            _ => false,
        }
    }
}

/// The glyph procedures of a Type 3 font.
struct Type3Glyphs {
    procs: HashMap<u32, Vec<u8>>,
    resources: Dictionary,
    /// Glyph space to text space.
    matrix: Affine,
}

struct FontInfo {
    family: String,
    bold: bool,
    italic: bool,
    /// Two-byte codes (Type0).
    two_byte: bool,
    to_unicode: Option<HashMap<u32, String>>,
    /// The ToUnicode map was scrambled and put right: its glyphs' texts
    /// come in drawn order, one glyph at a time.
    drawn_order: bool,
    one_byte: Option<[Option<char>; 256]>,
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// A Type 3 font's glyph procedures, by code, with the resources they
    /// name: run where the glyphs are drawn as they are (text as curves,
    /// or an outline laid under a text, #5685).
    type3: Option<Type3Glyphs>,
    /// The embedded font program's outlines, read when text is imported
    /// as curves or when the file does not say what its glyphs stand for.
    glyphs: Option<crate::pdf_glyphs::GlyphSource>,
    /// The file does not say which characters the glyphs are: a two-byte
    /// font with no ToUnicode map, or a symbolic TrueType font with
    /// neither a map nor an encoding, or a font whose map leaves out
    /// glyphs the file shows (#5603). Its text is drawn as curves from
    /// the embedded program; as text it came in empty or as wrong
    /// letters, and Hebrew text of such a file was missing (#4645).
    unmapped: bool,
}

impl FontInfo {
    fn decode(&self, bytes: &[u8]) -> Vec<(u32, String, bool)> {
        // (code, text, is_single_byte_space)
        let mut out = Vec::new();
        if self.two_byte {
            for c in bytes.chunks(2) {
                let code = if c.len() == 2 {
                    u16::from_be_bytes([c[0], c[1]]) as u32
                } else {
                    c[0] as u32
                };
                let s = self
                    .to_unicode
                    .as_ref()
                    .and_then(|m| m.get(&code).cloned())
                    .unwrap_or_default();
                out.push((code, s, false));
            }
        } else {
            for &b in bytes {
                let code = b as u32;
                let s = self
                    .to_unicode
                    .as_ref()
                    .and_then(|m| m.get(&code).cloned())
                    .or_else(|| {
                        self.one_byte
                            .as_ref()
                            .and_then(|t| t[b as usize])
                            .map(|c| c.to_string())
                    })
                    .unwrap_or_else(|| (b as char).to_string());
                out.push((code, s, b == 32));
            }
        }
        out
    }

    /// Glyph advance in text space units (1/1000 em).
    fn width(&self, code: u32) -> f64 {
        self.widths
            .get(&code)
            .copied()
            .unwrap_or(self.default_width)
    }
}

struct Importer<'a> {
    doc: &'a PdfDoc,
    ids: &'a mut IdSource,
    /// The corrected ToUnicode entries of each two-byte font whose map
    /// is scrambled (see [`unscramble_tounicode`]), worked out once for
    /// the whole file.
    tounicode_fixes: &'a mut HashMap<lopdf::ObjectId, HashMap<u32, String>>,
    warnings: Vec<String>,
    shapes: Vec<Shape>,
    /// The clip frame being filled, behind the last of `shapes`.
    open: Option<OpenFrame>,
    fonts: HashMap<(u32, u16), std::rc::Rc<FontInfo>>,
    ops: usize,
    /// Text as curves from the embedded fonts.
    curves: bool,
    /// The `ActualText` of the marked content being drawn.
    actual: Option<ActualText>,
    /// Inside marked content whose `ActualText` is empty.
    second_strike: bool,
    /// Where the last string of a font with a program of its own was
    /// shown, its text and its size on the page: a Type 3 string that
    /// repeats it there is its outline (#5685).
    last_shown: Option<(Point, String, f64)>,
    /// Where the shading [`Self::shading_fill`] read last lies on the
    /// page: the start and the end of its line (the centre and a point of
    /// the circle of a radial one), and a point square to them, as far
    /// from the start as the end is. [`place_fountain`] sets the fountain's
    /// nodes from it once the object it fills is known.
    shading_frame: Option<[Point; 3]>,
    /// Type 3 glyph procedures being run, one inside another.
    type3_depth: usize,
    /// The spot inks met so far (all pages).
    inks: Vec<tracedraw_core::document::Ink>,
    /// [`ImportOptions::max_picture_pixels`].
    max_pixels: u64,
    /// The pictures shrunk on this page.
    shrunk: Vec<ShrunkPicture>,
    /// A picture's soft mask is being read (its shrinking is the
    /// picture's own).
    in_mask: bool,
    /// How long each text made of a run is along its baseline, mm, as
    /// the file draws it: for [`crate::pdf_paragraphs`].
    line_widths: HashMap<ShapeId, f64>,
    /// Where each character of such a text starts along its baseline,
    /// mm from the text's origin, as the file draws it: for the
    /// underlines [`crate::pdf_paragraphs`] gives back to the letters
    /// they are drawn under (#2569).
    char_xs: HashMap<ShapeId, Vec<f64>>,
    /// The texts of the open text object drawn with a clipping render
    /// mode (4 to 7), which become its clip at `ET` (#5580).
    clip_texts: Vec<Shape>,
}

/// The text marked content gives its glyphs, shown in place of their own
/// characters while they all stay in one text run.
struct ActualText {
    text: String,
    /// Shown yet (in place of its first glyph).
    shown: bool,
    /// Where it went in the run's text.
    at: Option<usize>,
    /// The glyphs' own characters so far.
    own: String,
    /// Its glyphs went on in another run: they keep their own characters.
    broken: bool,
}

/// A luminosity soft mask as a fill, and for a fountain where it lies on
/// the page (the start, the end and the third point of its frame, see
/// [`crate::place_fountain`]): the fill's own nodes are relative to the box
/// of the shape the mask painted, which is seldom the box of the object
/// drawn under it.
#[derive(Debug, Clone, PartialEq)]
struct SoftMask {
    fill: Fill,
    frame: Option<[tracedraw_core::geometry::Point; 3]>,
}

/// An object drawn under a soft mask fades as the mask's fill shows: a
/// transparency on the whole object, white keeping it, black clearing it.
/// A fountain mask is placed on the object's box where it lay on the page:
/// left relative to the box of what the mask painted (a shading over the
/// whole mask group, tens of metres across), a mask's fade round a sphere
/// shrank to a speck, and the sphere's shading came in cut in two hard
/// colours (#6575).
fn masked(shape: &mut Shape, mask: &Option<SoftMask>, blend: tracedraw_core::live::MergeMode) {
    use tracedraw_core::geometry::Shape as _;
    let mask = mask
        .as_ref()
        .map(|m| crate::place_fountain(m.fill.clone(), m.frame, shape.page_path().bounding_box()));
    // A blend mode other than Normal goes in as the merge of a
    // transparency that keeps the object whole when there is no mask: it
    // was left out, so a multiplied shadow came in as a flat dark shape.
    let normal = blend == tracedraw_core::live::MergeMode::Normal;
    // A blend mode alone over an object already under a mask of its own
    // (a shading masked inside a group drawn multiplied): one
    // transparency, the mask merged by that mode. A second one was left
    // out when drawn, so the white of a multiplied shadow showed as a pale
    // halo round it (#6575).
    if mask.is_none() && !normal {
        if let Some(tracedraw_core::live::Effect::Transparency { merge, .. }) =
            shape.effects.iter_mut().find(|e| {
                matches!(
                    e,
                    tracedraw_core::live::Effect::Transparency {
                        merge: tracedraw_core::live::MergeMode::Normal,
                        ..
                    }
                )
            })
        {
            *merge = blend;
            return;
        }
    }
    if mask.is_some() || !normal {
        shape
            .effects
            .push(tracedraw_core::live::Effect::Transparency {
                mask: mask.unwrap_or(Fill::Solid(Color::WHITE)),
                merge: blend,
                target: 2,
            });
    }
}

/// The merge mode a PDF blend mode name draws as (11.3.5); `None` for
/// a name the format does not have.
fn merge_of_blend(name: &[u8]) -> Option<tracedraw_core::live::MergeMode> {
    use tracedraw_core::live::MergeMode as M;
    Some(match name {
        b"Normal" | b"Compatible" => M::Normal,
        b"Multiply" => M::Multiply,
        b"Screen" => M::Screen,
        b"Overlay" => M::Overlay,
        b"Darken" => M::IfDarker,
        b"Lighten" => M::IfLighter,
        b"ColorDodge" => M::ColorDodge,
        b"ColorBurn" => M::ColorBurn,
        b"HardLight" => M::HardLight,
        b"SoftLight" => M::SoftLight,
        b"Difference" => M::Difference,
        b"Exclusion" => M::Exclusion,
        b"Hue" => M::Hue,
        b"Saturation" => M::Saturation,
        b"Color" => M::Color,
        b"Luminosity" => M::Lightness,
        _ => return None,
    })
}

/// A run of text being assembled while inside BT ... ET.
struct TextRun {
    text: String,
    font: std::rc::Rc<FontInfo>,
    size_pt: f64,
    /// Device-space matrix of the run's origin (without the font size).
    matrix: Affine,
    /// Advance along the baseline in text space, for appending.
    end_x: f64,
    fill: Option<Color>,
    /// The pattern the text is filled with, when it is (#4283: a gold
    /// gradient on titles came in as grey).
    pattern: Option<Fill>,
    alpha: f64,
    clip: Clip,
    /// A gap the producer left for a space: a space goes in before the
    /// next string unless that continues the syllable.
    space_pending: bool,
    /// The furthest the run has reached along its baseline: a sign drawn
    /// back over its letter moves the pen back, not the end of the text.
    reach: f64,
    /// The parts of `text` (byte ranges) an `ActualText` gave, which are
    /// in typed order.
    typed: Vec<std::ops::Range<usize>>,
    /// The run holds a reph glyph (one glyph for र् with no advance).
    reph_glyph: bool,
    /// Where each character of `text` starts along the baseline, in the
    /// units of `end_x`; `None` once they no longer match.
    xs: Option<Vec<f64>>,
    /// The advance each character of `text` takes beyond its glyph's
    /// own (character spacing and the numbers of a `TJ` array after it),
    /// in the units of `end_x`; `None` once they no longer match. Alike
    /// throughout, it is the text's letter spacing ([`even_spacing`]).
    extra: Option<Vec<f64>>,
    /// The spaces put in for gaps the file left between its strings: the
    /// character index each went in at and the gap, in the units of
    /// `end_x`.
    gap_spaces: Vec<(usize, f64)>,
    /// The em in the units of `end_x`: the font size, scaled across.
    em: f64,
    /// The width of the font's space glyph in the units of `end_x`, once
    /// one is drawn.
    space_w: Option<f64>,
    /// Where the first glyph that is not a space or a tab starts along
    /// the baseline, in the units of `end_x`: a text that starts with
    /// the space glyph of a tab starts there instead (#3718).
    ink_x: Option<f64>,
    /// Filled and outlined (render mode 2 or 6): the way a word processor
    /// draws bold in a font that has no bold face (#2569).
    stroked_bold: bool,
    /// Drawn filled (render modes 0, 2, 4 and 6).
    filled: bool,
    /// The outline it is drawn with: render mode 1 or 5, or 2 or 6 in
    /// an outline colour of its own ([`text_outline`]).
    outline: Option<Stroke>,
    /// The soft mask the run was drawn under.
    mask: Option<SoftMask>,
    /// The blend mode the run was drawn with.
    blend: tracedraw_core::live::MergeMode,
    /// Drawn with a clipping render mode (4 to 7): the text clips what
    /// is painted after its text object (#5580).
    clips: bool,
    /// Drawn at all (not render mode 3 or 7).
    drawn: bool,
    /// The code of each glyph and where it starts on the page, for
    /// telling a second strike of the same glyphs.
    spots: Vec<(u32, Point)>,
    /// How many of the glyphs were struck a second time a hair aside,
    /// inside marked content that stands for no text: the way some
    /// programs draw bold in a font that has no bold face (#5603).
    struck_twice: usize,
}

/// In a font's ToUnicode fixes, not a code: the file shows glyphs the
/// map leaves out and nothing told what they stand for.
const HOLES_LEFT: u32 = u32::MAX;

/// At most this many glyph places are kept for a text.
const MAX_SPOTS: usize = 4096;

/// A Devanagari consonant (with the nukta forms).
fn deva_consonant(c: char) -> bool {
    matches!(c, '\u{0915}'..='\u{0939}' | '\u{0958}'..='\u{095F}' | '\u{0978}'..='\u{097F}')
}

const DEVA_NUKTA: char = '\u{093C}';
const DEVA_VIRAMA: char = '\u{094D}';
const DEVA_SIGN_I: char = '\u{093F}';
const DEVA_RA: char = '\u{0930}';

/// A sign that goes on a consonant: vowel signs, candrabindu, anusvara,
/// visarga, nukta, virama.
fn deva_mark(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{094F}' | '\u{0951}'..='\u{0957}' | '\u{0962}' | '\u{0963}')
}

/// A zero width joiner or non-joiner.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// `c` after `prev` belongs to the syllable `prev` is in: a sign on a
/// consonant, a combining accent, a joiner, or a consonant after a
/// virama or a zero width joiner. Strings a PDF draws apart (a vowel sign
/// moved down or back, the second half of a conjunct) are taken into one
/// text when they continue a syllable (#599).
fn joins_syllable(prev: char, c: char) -> bool {
    deva_mark(c)
        || is_joiner(c)
        || matches!(c, '\u{0300}'..='\u{036F}')
        || ((prev == DEVA_VIRAMA || prev == '\u{200D}') && deva_consonant(c))
}

/// Devanagari vowels a PDF draws as two glyphs, each mapped to its own
/// character: the pairs the Unicode Standard lists as not to be used for
/// the vowel letters (अ + ा for आ and the like), and a vowel sign split
/// into the aa sign and a sign on top (ा + े for ो), back to the one
/// character (#599). Typed text never has these pairs; shaped as they
/// are they show a dotted circle.
pub(crate) fn devanagari_compose(text: &str) -> String {
    if !text.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        return text.to_string();
    }
    let pair = |a: char, b: char| -> Option<char> {
        Some(match (a, b) {
            ('\u{0905}', '\u{093E}') => '\u{0906}',
            ('\u{0905}', '\u{0945}') => '\u{0972}',
            ('\u{0905}', '\u{0946}') => '\u{0904}',
            ('\u{0905}', '\u{093A}') => '\u{0973}',
            ('\u{0905}', '\u{093B}') => '\u{0974}',
            ('\u{0905}', '\u{094F}') => '\u{0975}',
            ('\u{0905}', '\u{0956}') => '\u{0976}',
            ('\u{0905}', '\u{0957}') => '\u{0977}',
            ('\u{0909}', '\u{0941}') => '\u{090A}',
            ('\u{0905}', '\u{0949}') | ('\u{0906}', '\u{0945}') => '\u{0911}',
            ('\u{0905}', '\u{094A}') | ('\u{0906}', '\u{0946}') => '\u{0912}',
            ('\u{0905}', '\u{094B}') | ('\u{0906}', '\u{0947}') => '\u{0913}',
            ('\u{0905}', '\u{094C}') | ('\u{0906}', '\u{0948}') => '\u{0914}',
            ('\u{090F}', '\u{0945}') => '\u{090D}',
            ('\u{090F}', '\u{0946}') => '\u{090E}',
            ('\u{090F}', '\u{0947}') => '\u{0910}',
            ('\u{093E}', '\u{0945}') | ('\u{0945}', '\u{093E}') => '\u{0949}',
            ('\u{093E}', '\u{0946}') | ('\u{0946}', '\u{093E}') => '\u{094A}',
            ('\u{093E}', '\u{0947}') | ('\u{0947}', '\u{093E}') => '\u{094B}',
            ('\u{093E}', '\u{0948}') | ('\u{0948}', '\u{093E}') => '\u{094C}',
            _ => return None,
        })
    };
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    for c in text.chars() {
        match out.last().and_then(|&l| pair(l, c)) {
            Some(one) => {
                out.pop();
                // अ + ा + े: आ, then ओ.
                match out.last().and_then(|&l| pair(l, one)) {
                    Some(two) => {
                        out.pop();
                        out.push(two);
                    }
                    None => out.push(one),
                }
            }
            None => out.push(c),
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
fn devanagari_logical_order(text: &str, reph_glyph: bool) -> String {
    devanagari_typed_order(text, reph_glyph, false)
}

/// Devanagari text taken from a PDF in the order its glyphs are drawn,
/// put back in the order it is typed (#585). A PDF draws the short i sign
/// (ि) before the consonant cluster it follows when typed, and the reph
/// (र्, drawn on top) after the syllable it begins; the text kept the
/// drawn order, so the signs went on the wrong letters. Only text that
/// shows the drawn order is changed: an i sign at the start of a word or
/// after another sign never happens in typed text.
///
/// With `drawn` the font is known to give each glyph its own characters
/// in drawn order (a ToUnicode map put right by [`unscramble_tounicode`]):
/// there every short i sign before a consonant is drawn before it, also
/// after another consonant (वि is drawn ि व), so it moves wherever it is
/// (#1806).
fn devanagari_typed_order(text: &str, reph_glyph: bool, drawn: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied();
    // A reph (र्) after a consonant or a sign at the end of a word, when
    // the run holds a reph glyph (one glyph for र् with no advance, not a
    // ra and a visible virama): typed text puts it before the consonant
    // it goes on (#599). Word-final र् typed with its virama (Nepali गर्,
    // Sanskrit पुनर्) is drawn as a ra and a virama and stays.
    let final_reph = |i: usize| -> bool {
        let mut j = i + 2;
        while at(Some(j)).is_some_and(|c| matches!(c, '\u{0900}'..='\u{0902}')) {
            j += 1;
        }
        let before = at(i.checked_sub(1));
        reph_glyph
            && at(Some(i)) == Some(DEVA_RA)
            && at(Some(i + 1)) == Some(DEVA_VIRAMA)
            && before.is_some_and(|b| b != DEVA_VIRAMA && (deva_consonant(b) || deva_mark(b)))
            && !at(Some(j)).is_some_and(|n| deva_consonant(n) || deva_mark(n) || is_joiner(n))
    };
    let visual = drawn
        || chars.iter().enumerate().any(|(i, &c)| {
            (c == DEVA_SIGN_I
                && at(Some(i + 1)).is_some_and(deva_consonant)
                && !at(i.checked_sub(1)).is_some_and(|b| deva_consonant(b) || b == DEVA_NUKTA))
                || final_reph(i)
        });
    if !visual {
        return text.to_string();
    }
    // The end of the consonant cluster starting at `i`: consonants joined
    // by viramas, each with its nukta.
    let cluster_end = |i: usize| -> usize {
        let mut j = i;
        loop {
            if !chars.get(j).is_some_and(|c| deva_consonant(*c)) {
                return j;
            }
            j += 1;
            if chars.get(j) == Some(&DEVA_NUKTA) {
                j += 1;
            }
            if chars.get(j) == Some(&DEVA_VIRAMA)
                && chars.get(j + 1).is_some_and(|c| deva_consonant(*c))
            {
                j += 1;
                continue;
            }
            return j;
        }
    };
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == DEVA_SIGN_I && chars.get(i + 1).is_some_and(|n| deva_consonant(*n)) {
            // One glyph for the short i sign with the reph or a nasal
            // sign on it (drawn order, glyph by glyph: ि, then र्, then
            // the nasal sign, all before the letter): the reph goes
            // before the cluster, the i sign after it, the nasal sign
            // last (र्किं).
            let mut from = i + 1;
            let reph = drawn
                && chars.get(from) == Some(&DEVA_RA)
                && chars.get(from + 1) == Some(&DEVA_VIRAMA)
                && chars
                    .get(from + 2)
                    .is_some_and(|n| deva_consonant(*n) || matches!(n, '\u{0901}' | '\u{0902}'));
            if reph {
                from += 2;
            }
            let nasal = chars
                .get(from)
                .copied()
                .filter(|n| drawn && matches!(n, '\u{0901}' | '\u{0902}'));
            if nasal.is_some() {
                from += 1;
            }
            if from == i + 1 || chars.get(from).is_some_and(|n| deva_consonant(*n)) {
                let end = cluster_end(from);
                if reph {
                    out.extend([DEVA_RA, DEVA_VIRAMA]);
                }
                out.extend_from_slice(&chars[from..end]);
                out.push(DEVA_SIGN_I);
                out.extend(nasal);
                i = end;
                continue;
            }
        }
        // The same with only a nasal sign between the i sign and its
        // letter.
        if drawn
            && c == DEVA_SIGN_I
            && chars
                .get(i + 1)
                .is_some_and(|n| matches!(n, '\u{0901}' | '\u{0902}'))
            && chars.get(i + 2).is_some_and(|n| deva_consonant(*n))
        {
            let end = cluster_end(i + 2);
            out.extend_from_slice(&chars[i + 2..end]);
            out.push(DEVA_SIGN_I);
            out.push(chars[i + 1]);
            i = end;
            continue;
        }
        // A reph drawn after its syllable: back to the start of that
        // syllable. In drawn order a र् before a consonant is that
        // consonant's reph only in typed order, so it moves too (#599);
        // a र् in a conjunct (after a virama) or before a joiner stays.
        if c == DEVA_RA
            && chars.get(i + 1) == Some(&DEVA_VIRAMA)
            && out.last() != Some(&DEVA_VIRAMA)
            && !chars.get(i + 2).is_some_and(|n| {
                // (Glyph by glyph in drawn order, a reph also stands
                // before the vowel sign drawn after its letter: र्वा is
                // drawn व, the reph, ा. Typed text has no sign after a
                // virama.)
                *n == DEVA_VIRAMA
                    || is_joiner(*n)
                    || (!drawn && deva_mark(*n) && !matches!(n, '\u{0900}'..='\u{0902}'))
            })
        {
            let mut start = out.len();
            while start > 0 && deva_mark(out[start - 1]) {
                start -= 1;
            }
            if start > 0 && deva_consonant(out[start - 1]) {
                start -= 1;
                // Back over the rest of the cluster.
                while start >= 2 && out[start - 1] == DEVA_VIRAMA && deva_consonant(out[start - 2])
                {
                    start -= 2;
                }
                out.insert(start, DEVA_VIRAMA);
                out.insert(start, DEVA_RA);
                i += 2;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out.into_iter().collect()
}

/// The order in which pieces of Devanagari text, given in the order
/// their glyphs are drawn, are typed: `order[j]` is the drawn index of
/// the `j`th typed piece. A piece is the text of one glyph: a short i
/// sign (ि) goes after the consonant cluster it is drawn before (half
/// forms, then one full consonant or conjunct), a reph (र्) before the
/// syllable it is drawn after, as in [`devanagari_typed_order`].
fn devanagari_piece_order(pieces: &[&str]) -> Vec<usize> {
    let first = |p: &str| p.chars().next();
    let consonant = |p: &str| first(p).is_some_and(deva_consonant) && p != "\u{0930}\u{094D}";
    let half = |p: &str| consonant(p) && p.ends_with(DEVA_VIRAMA);
    let mark = |p: &str| first(p).is_some_and(deva_mark);
    let mut out: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut i = 0;
    while i < pieces.len() {
        let p = pieces[i];
        if p == "\u{093F}" && pieces.get(i + 1).is_some_and(|n| consonant(n)) {
            let mut j = i + 1;
            while pieces.get(j).is_some_and(|n| half(n)) {
                j += 1;
            }
            if pieces.get(j).is_some_and(|n| consonant(n)) {
                j += 1;
            }
            while pieces.get(j) == Some(&"\u{093C}") {
                j += 1;
            }
            out.extend(i + 1..j);
            out.push(i);
            i = j;
            continue;
        }
        if p == "\u{0930}\u{094D}" {
            let mut start = out.len();
            while start > 0 && mark(pieces[out[start - 1]]) {
                start -= 1;
            }
            if start > 0 && consonant(pieces[out[start - 1]]) && !half(pieces[out[start - 1]]) {
                start -= 1;
                while start > 0 && half(pieces[out[start - 1]]) {
                    start -= 1;
                }
                out.insert(start, i);
                i += 1;
                continue;
            }
        }
        out.push(i);
        i += 1;
    }
    out
}

/// The syllables of typed Devanagari text, as char ranges: consonants
/// joined by viramas (each with its nukta) and the signs on the last, or
/// an independent vowel and its signs; any other character alone.
fn devanagari_syllables(chars: &[char]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        if deva_consonant(chars[i]) {
            loop {
                i += 1;
                if chars.get(i) == Some(&DEVA_NUKTA) {
                    i += 1;
                }
                if chars.get(i) == Some(&DEVA_VIRAMA)
                    && chars.get(i + 1).is_some_and(|c| deva_consonant(*c))
                {
                    i += 1;
                    continue;
                }
                break;
            }
        } else {
            i += 1;
        }
        if !chars[start].is_whitespace() {
            while chars.get(i).is_some_and(|c| deva_mark(*c) || is_joiner(*c)) {
                i += 1;
            }
        }
        out.push(start..i);
    }
    out
}

/// Pieces of text one glyph of a Devanagari font can stand for: a
/// consonant cluster (consonants joined by viramas, with nuktas, maybe
/// ending in a virama), an independent vowel, or one or two signs.
fn devanagari_piece(p: &[char]) -> bool {
    match p {
        [] => false,
        [a] => deva_mark(*a) || deva_consonant(*a) || ('\u{0904}'..='\u{0914}').contains(a),
        [a, b] if deva_mark(*a) && deva_mark(*b) => true,
        [first, ..] if deva_consonant(*first) => {
            let mut i = 0;
            loop {
                if !p.get(i).is_some_and(|c| deva_consonant(*c)) {
                    return false;
                }
                i += 1;
                if p.get(i) == Some(&DEVA_NUKTA) {
                    i += 1;
                }
                if i == p.len() {
                    return true;
                }
                if p[i] != DEVA_VIRAMA {
                    return false;
                }
                i += 1;
                if i == p.len() {
                    return true;
                }
            }
        }
        _ => false,
    }
}

/// Correct a ToUnicode map that gives glyphs the characters of other
/// glyphs of the syllable they first appear in (#1806). An office word
/// processor's PDFs of Hindi in a font with a `cmap` were seen to map
/// the glyphs of each syllable, taken in drawn order, to its characters
/// in typed order: every glyph after the first to one character, the
/// first to the rest. A glyph keeps the text of the first syllable it
/// appears in. In उर्मिला, drawn उ ि म र् ल ा, the i sign glyph was
/// mapped to र् and the reph glyph to ि; in वार्ड, drawn व ा ड र्, the
/// letter ड was mapped to र्; in सम्प्रभुता the half म glyph to म्प्.
///
/// `nominal` gives the glyphs whose letter the font's `cmap` names, which
/// are taken as they are, and `shaped` the glyphs whose text their
/// outlines tell (see [`crate::pdf_indic_shapes`]), taken the same way;
/// `marks` the glyphs with no advance (only they can be a reph); `units`
/// the codes each text operator shows, in drawing order. Each other
/// glyph gets, at its first appearance, the text that gives back the
/// map's entries for the new glyphs of its unit under that rule, tried
/// among the pieces of the text those entries spell, the short i sign
/// and the reph (at most three such glyphs in one unit). Gives the codes
/// whose text changes.
fn unscramble_tounicode(
    map: &HashMap<u32, String>,
    nominal: &HashMap<u32, char>,
    shaped: &HashMap<u32, String>,
    marks: &std::collections::HashSet<u32>,
    units: &[Vec<u32>],
) -> HashMap<u32, String> {
    let mut known: HashMap<u32, String> =
        nominal.iter().map(|(k, c)| (*k, c.to_string())).collect();
    known.extend(shaped.iter().map(|(k, t)| (*k, t.clone())));
    let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for unit in units {
        // The first appearance of each code new in this unit.
        let mut fresh: Vec<usize> = Vec::new();
        for (j, code) in unit.iter().enumerate() {
            if seen.insert(*code) {
                fresh.push(j);
            }
        }
        let mut unknown: Vec<u32> = fresh
            .iter()
            .map(|&j| unit[j])
            .filter(|c| !known.contains_key(c) && map.contains_key(c))
            .collect();
        unknown.dedup();
        if unknown.is_empty() || unknown.len() > 3 {
            continue;
        }
        // The pieces of the text the entries of the unit's new glyphs
        // spell (the others were given text elsewhere).
        let spelled: Vec<char> = fresh
            .iter()
            .filter_map(|&j| map.get(&unit[j]))
            .flat_map(|t| t.chars())
            .collect();
        let mut options: Vec<String> = Vec::new();
        for a in 0..spelled.len() {
            for b in a + 1..=(a + 8).min(spelled.len()) {
                if devanagari_piece(&spelled[a..b]) {
                    options.push(spelled[a..b].iter().collect());
                }
            }
        }
        for t in unknown.iter().filter_map(|c| map.get(c)) {
            options.push(t.clone());
            // A letter that has a glyph of its own: this one is likely
            // its half form.
            let mut c = t.chars();
            if let (Some(l), None) = (c.next(), c.next()) {
                if deva_consonant(l) && nominal.values().any(|n| *n == l) {
                    options.push(format!("{l}{DEVA_VIRAMA}"));
                }
            }
        }
        // The short i sign and the reph, which the map often gives to
        // another glyph of their syllable.
        options.extend(["\u{093F}".to_string(), "\u{0930}\u{094D}".to_string()]);
        options.sort_unstable();
        options.dedup();
        let Some(combos) = options
            .len()
            .checked_pow(unknown.len() as u32)
            .filter(|n| (1..=20_000).contains(n))
        else {
            continue;
        };
        // Texts other glyphs already stand for: a glyph is seldom another
        // glyph's letter or conjunct again (signs often have variants).
        let taken: std::collections::HashSet<&str> = known
            .values()
            .map(String::as_str)
            .filter(|t| !t.chars().next().is_some_and(deva_mark))
            .collect();
        // (no other glyph's text, own entry, starts with it, shortness)
        type Score = (usize, usize, usize, usize);
        let mut best: Option<(Score, Vec<usize>)> = None;
        let mut tied = false;
        for n in 0..combos {
            let mut pick = Vec::with_capacity(unknown.len());
            let mut k = n;
            for _ in &unknown {
                pick.push(k % options.len());
                k /= options.len();
            }
            // Only a glyph with no advance is a reph.
            if unknown
                .iter()
                .zip(&pick)
                .any(|(u, p)| options[*p] == "\u{0930}\u{094D}" && !marks.contains(u))
            {
                continue;
            }
            let text = |code: u32| -> &str {
                match unknown.iter().position(|u| *u == code) {
                    Some(i) => options[pick[i]].as_str(),
                    None => known
                        .get(&code)
                        .or_else(|| map.get(&code))
                        .map_or("", String::as_str),
                }
            };
            let pieces: Vec<&str> = unit.iter().map(|c| text(*c)).collect();
            if !fits_scrambled(map, unit, &fresh, &pieces) {
                continue;
            }
            // Prefer texts no other glyph stands for,
            // then glyphs keeping their entry, then texts that start with
            // it, then the shorter texts.
            let plausible = pick
                .iter()
                .filter(|p| !taken.contains(options[**p].as_str()))
                .count();
            let own = unknown
                .iter()
                .zip(&pick)
                .filter(|(u, p)| map.get(u) == Some(&options[**p]))
                .count();
            // Texts that start with the glyph's entry (its half form).
            let related = unknown
                .iter()
                .zip(&pick)
                .filter(|(u, p)| {
                    map.get(u)
                        .is_some_and(|t| options[**p].starts_with(t.as_str()))
                })
                .count();
            let len: usize = pick.iter().map(|p| options[*p].chars().count()).sum();
            let score = (plausible, own, related, usize::MAX - len);
            match &best {
                Some((b, _)) if score < *b => {}
                Some((b, _)) if score == *b => tied = true,
                _ => {
                    best = Some((score, pick));
                    tied = false;
                }
            }
        }
        // Two equally good readings: the file does not tell which.
        if tied {
            continue;
        }
        if let Some((_, pick)) = best {
            for (code, p) in unknown.iter().zip(pick) {
                known.insert(*code, options[p].clone());
            }
        }
    }
    known
        .into_iter()
        .filter(|(code, text)| map.get(code).is_some_and(|t| t != text))
        .collect()
}

/// Whether glyphs standing for `pieces` (drawn order) would have been
/// given the map's entries at the first appearances `fresh`, under the
/// rule [`unscramble_tounicode`] describes.
fn fits_scrambled(
    map: &HashMap<u32, String>,
    unit: &[u32],
    fresh: &[usize],
    pieces: &[&str],
) -> bool {
    let order = devanagari_piece_order(pieces);
    // The typed text, and the char range each glyph's piece takes in it.
    let mut chars: Vec<char> = Vec::new();
    let mut span = vec![0..0; pieces.len()];
    for &g in &order {
        let start = chars.len();
        chars.extend(pieces[g].chars());
        span[g] = start..chars.len();
    }
    // Typed text has a vowel sign or a virama only after a consonant.
    let sign = |c: char| {
        matches!(c, '\u{093A}'..='\u{094F}' | '\u{0955}'..='\u{0957}' | '\u{0962}' | '\u{0963}')
            && c != DEVA_NUKTA
    };
    if chars.iter().enumerate().any(|(i, &c)| {
        sign(c) && !(i > 0 && (deva_consonant(chars[i - 1]) || chars[i - 1] == DEVA_NUKTA))
    }) {
        return false;
    }
    let syllables = devanagari_syllables(&chars);
    // What each glyph of each syllable is given.
    let mut given: Vec<Option<String>> = vec![None; pieces.len()];
    for syl in &syllables {
        let mut glyphs: Vec<usize> = (0..pieces.len())
            .filter(|&g| !span[g].is_empty() && syl.contains(&span[g].start))
            .collect();
        glyphs.sort_unstable();
        let (m, k) = (syl.len(), glyphs.len());
        if k == 0 || m < k {
            continue;
        }
        for (i, &g) in glyphs.iter().enumerate() {
            let r = if i == 0 {
                syl.start..syl.start + m - k + 1
            } else {
                syl.start + m - k + i..syl.start + m - k + i + 1
            };
            given[g] = Some(chars[r].iter().collect());
        }
    }
    fresh
        .iter()
        .all(|&j| given[j].is_some() && given[j].as_ref() == map.get(&unit[j]))
}

impl<'a> Importer<'a> {
    fn warn(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        if self.warnings.len() < 100 && !self.warnings.contains(&msg) {
            self.warnings.push(msg);
        }
    }

    fn deref<'b>(&self, o: &'b Object) -> &'b Object
    where
        'a: 'b,
    {
        match o {
            Object::Reference(id) => self.doc.get_object(*id).unwrap_or(&Object::Null),
            other => other,
        }
    }

    fn dict_of<'b>(&self, o: &'b Object) -> Option<&'b Dictionary>
    where
        'a: 'b,
    {
        match self.deref(o) {
            Object::Dictionary(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }

    fn get<'b>(&self, d: &'b Dictionary, key: &[u8]) -> Option<&'b Object>
    where
        'a: 'b,
    {
        d.get(key).ok().map(|o| self.deref(o))
    }

    fn num(o: &Object) -> Option<f64> {
        match o {
            Object::Integer(i) => Some(*i as f64),
            Object::Real(r) => Some(*r as f64),
            _ => None,
        }
    }

    fn nums(&self, o: &Object) -> Vec<f64> {
        match self.deref(o) {
            Object::Array(a) => a.iter().filter_map(|x| Self::num(self.deref(x))).collect(),
            other => Self::num(other).into_iter().collect(),
        }
    }

    fn rect_of(&self, o: &Object) -> Option<Rect> {
        let v = self.nums(o);
        if v.len() != 4 || v.iter().any(|x| !x.is_finite()) {
            return None;
        }
        Some(Rect::new(
            v[0].min(v[2]),
            v[1].min(v[3]),
            v[0].max(v[2]),
            v[1].max(v[3]),
        ))
    }

    fn matrix_of(&self, o: &Object) -> Option<Affine> {
        let v = self.nums(o);
        if v.len() != 6 || v.iter().any(|x| !x.is_finite()) {
            return None;
        }
        Some(Affine::new([v[0], v[1], v[2], v[3], v[4], v[5]]))
    }

    /// Inherited page attribute (MediaBox, Resources, Rotate).
    fn page_attr<'b>(&self, page: &'b Dictionary, key: &[u8]) -> Option<&'b Object>
    where
        'a: 'b,
    {
        let mut d = page;
        for _ in 0..32 {
            if let Some(o) = self.get(d, key) {
                return Some(o);
            }
            let parent = self.get(d, b"Parent")?;
            d = self.dict_of(parent)?;
        }
        None
    }

    fn import_page(&mut self, page_id: lopdf::ObjectId, index: usize) -> ImportedPage {
        let Ok(page) = self.doc.get_dictionary(page_id) else {
            self.warn(format!("page {} is not a dictionary", index + 1));
            return ImportedPage {
                size: tracedraw_core::document::paper::A4,
                shapes: Vec::new(),
            };
        };
        let media = self
            .page_attr(page, b"MediaBox")
            .and_then(|o| self.rect_of(o))
            .filter(|r| r.width() > 1.0 && r.height() > 1.0 && r.width() < 200_000.0)
            .unwrap_or(Rect::new(0.0, 0.0, 612.0, 792.0));
        let crop = self
            .page_attr(page, b"CropBox")
            .and_then(|o| self.rect_of(o))
            .map(|c| c.intersect(media))
            .filter(|r| r.width() > 1.0 && r.height() > 1.0)
            .unwrap_or(media);
        let rotate = self
            .page_attr(page, b"Rotate")
            .and_then(Self::num)
            .map(|r| (r.round() as i64).rem_euclid(360))
            .unwrap_or(0);
        let (w_pt, h_pt) = if rotate == 90 || rotate == 270 {
            (crop.height(), crop.width())
        } else {
            (crop.width(), crop.height())
        };
        // Base transform: points to mm, crop box origin to (0,0), rotation.
        let to_origin = Affine::translate((-crop.x0, -crop.y0));
        let rot = match rotate {
            90 => {
                Affine::translate((0.0, crop.width()))
                    * Affine::rotate(-std::f64::consts::FRAC_PI_2)
            }
            180 => {
                Affine::translate((crop.width(), crop.height()))
                    * Affine::rotate(std::f64::consts::PI)
            }
            270 => {
                Affine::translate((crop.height(), 0.0))
                    * Affine::rotate(std::f64::consts::FRAC_PI_2)
            }
            _ => Affine::IDENTITY,
        };
        let base = Affine::scale(PT_MM) * rot * to_origin;
        let resources = self
            .page_attr(page, b"Resources")
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default();
        let content = self.doc.get_page_content(page_id);
        let mut gs = GState {
            ctm: base,
            pattern_ctm: base,
            ..GState::default()
        };
        self.shapes.clear();
        self.open = None;
        self.run_content(&content, &resources, &mut gs, 0);
        // Annotations' appearance streams (stamps, form fields) are drawn too.
        self.import_annotations(page, base);
        self.close_frame();
        ImportedPage {
            size: Size::new(w_pt * PT_MM, h_pt * PT_MM),
            shapes: std::mem::take(&mut self.shapes),
        }
    }

    fn import_annotations(&mut self, page: &Dictionary, base: Affine) {
        let Some(Object::Array(annots)) = self.get(page, b"Annots").cloned() else {
            return;
        };
        for a in annots.iter().take(500) {
            let Some(ad) = self.dict_of(a).cloned() else {
                continue;
            };
            let subtype = self
                .get(&ad, b"Subtype")
                .and_then(|o| o.as_name().ok())
                .unwrap_or(b"");
            if subtype == b"Link" || subtype == b"Popup" {
                continue;
            }
            let flags = self.get(&ad, b"F").and_then(Self::num).unwrap_or(0.0) as i64;
            if flags & 2 != 0 {
                continue; // hidden
            }
            let Some(rect) = self.get(&ad, b"Rect").and_then(|o| self.rect_of(o)) else {
                continue;
            };
            let Some(ap) = self.get(&ad, b"AP").and_then(|o| self.dict_of(o)) else {
                continue;
            };
            let Some(n) = self.get(ap, b"N") else {
                continue;
            };
            let n = match self.deref(n) {
                Object::Stream(s) => s.clone(),
                Object::Dictionary(states) => {
                    // Appearance sub-dictionary: pick /AS or the first state.
                    let as_name = self
                        .get(&ad, b"AS")
                        .and_then(|o| o.as_name().ok())
                        .map(|v| v.to_vec());
                    let pick = as_name
                        .and_then(|k| states.get(&k).ok())
                        .or_else(|| states.iter().next().map(|(_, v)| v));
                    match pick.map(|o| self.deref(o)) {
                        Some(Object::Stream(s)) => s.clone(),
                        _ => continue,
                    }
                }
                _ => continue,
            };
            // Form bbox mapped into the annotation rectangle (PDF 12.5.5).
            let bbox = self.get(&n.dict, b"BBox").and_then(|o| self.rect_of(o));
            let matrix = self
                .get(&n.dict, b"Matrix")
                .and_then(|o| self.matrix_of(o))
                .unwrap_or(Affine::IDENTITY);
            let a_mat = match bbox {
                Some(b) => {
                    let tb = matrix.transform_rect_bbox(b);
                    let sx = if tb.width() > 1e-9 {
                        rect.width() / tb.width()
                    } else {
                        1.0
                    };
                    let sy = if tb.height() > 1e-9 {
                        rect.height() / tb.height()
                    } else {
                        1.0
                    };
                    Affine::translate((rect.x0, rect.y0))
                        * Affine::scale_non_uniform(sx, sy)
                        * Affine::translate((-tb.x0, -tb.y0))
                }
                None => Affine::IDENTITY,
            };
            let mut gs = GState {
                ctm: base * a_mat,
                ..GState::default()
            };
            self.draw_form(&n, &mut gs, 1);
        }
    }

    // ----- content interpretation -------------------------------------------

    fn run_content(&mut self, data: &[u8], resources: &Dictionary, gs: &mut GState, depth: usize) {
        let content = match Content::decode(data) {
            Ok(c) => c,
            Err(e) => {
                self.warn(format!("content stream not parsed: {e}"));
                return;
            }
        };
        let mut stack: Vec<GState> = Vec::new();
        let mut path = BezPath::new();
        let mut start = Point::ZERO;
        let mut current = Point::ZERO;
        let mut pending_clip: Option<bool> = None; // Some(even_odd)
        let mut text_matrix = Affine::IDENTITY;
        let mut line_matrix = Affine::IDENTITY;
        let mut run: Option<TextRun> = None;
        let mut compat = 0usize;
        // Open marked content: whether each set `self.actual`.
        let mut marked: Vec<bool> = Vec::new();
        // Open marked content: whether each has an empty `ActualText`.
        let mut no_text: Vec<bool> = Vec::new();
        let struck_outside = self.second_strike;

        for op in content.operations.iter() {
            self.ops += 1;
            if self.ops > MAX_OPS {
                self.warn("content too long; the rest was skipped");
                break;
            }
            let Operation { operator, operands } = op;
            let n = |i: usize| -> f64 { operands.get(i).and_then(Self::num).unwrap_or(0.0) };
            match operator.as_str() {
                "q" => {
                    stack.push(gs.clone());
                    if stack.len() > 256 {
                        stack.remove(0);
                    }
                }
                "Q" => {
                    if let Some(g) = stack.pop() {
                        *gs = g;
                    }
                }
                "cm" => {
                    if operands.len() >= 6 {
                        let m = Affine::new([n(0), n(1), n(2), n(3), n(4), n(5)]);
                        gs.ctm *= m;
                    }
                }
                "w" => gs.line_width = n(0).max(0.0),
                "J" => gs.cap = pdf_cap(n(0)),
                "j" => gs.join = pdf_join(n(0)),
                // The mitre limit was passed over, so every outline took
                // the program's own (a ratio of 2.6) and corners sharper
                // than that came in bevelled where the page mitres them.
                "M" => gs.miter = n(0),
                "d" => {
                    gs.dash = operands
                        .first()
                        .map(|a| self.nums(a))
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .collect();
                    if gs.dash.iter().all(|v| *v == 0.0) {
                        gs.dash.clear();
                    }
                    gs.dash_phase = operands
                        .get(1)
                        .and_then(Self::num)
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.0);
                }
                "gs" => {
                    if let Some(name) = operands.first().and_then(|o| o.as_name().ok()) {
                        self.apply_ext_gstate(resources, name, gs, depth);
                    }
                }
                // Path construction (points are mapped through the CTM now).
                "m" => {
                    if operands.len() >= 2 {
                        current = Point::new(n(0), n(1));
                        start = current;
                        path.move_to(gs.ctm * current);
                    }
                }
                // A segment before any start point (a damaged stream)
                // starts its subpath where the segment starts: a path
                // cannot take a segment first.
                "l" => {
                    if operands.len() >= 2 {
                        if path.elements().is_empty() {
                            path.move_to(gs.ctm * current);
                            start = current;
                        }
                        current = Point::new(n(0), n(1));
                        path.line_to(gs.ctm * current);
                    }
                }
                "c" => {
                    if operands.len() >= 6 {
                        if path.elements().is_empty() {
                            path.move_to(gs.ctm * current);
                            start = current;
                        }
                        let p1 = Point::new(n(0), n(1));
                        let p2 = Point::new(n(2), n(3));
                        current = Point::new(n(4), n(5));
                        path.curve_to(gs.ctm * p1, gs.ctm * p2, gs.ctm * current);
                    }
                }
                "v" => {
                    if operands.len() >= 4 {
                        if path.elements().is_empty() {
                            path.move_to(gs.ctm * current);
                            start = current;
                        }
                        let p1 = current;
                        let p2 = Point::new(n(0), n(1));
                        current = Point::new(n(2), n(3));
                        path.curve_to(gs.ctm * p1, gs.ctm * p2, gs.ctm * current);
                    }
                }
                "y" => {
                    if operands.len() >= 4 {
                        if path.elements().is_empty() {
                            path.move_to(gs.ctm * current);
                            start = current;
                        }
                        let p1 = Point::new(n(0), n(1));
                        current = Point::new(n(2), n(3));
                        path.curve_to(gs.ctm * p1, gs.ctm * current, gs.ctm * current);
                    }
                }
                "h" => {
                    if !path.elements().is_empty() {
                        path.close_path();
                        current = start;
                    }
                }
                "re" => {
                    if operands.len() >= 4 {
                        let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                        let pts = [
                            Point::new(x, y),
                            Point::new(x + w, y),
                            Point::new(x + w, y + h),
                            Point::new(x, y + h),
                        ];
                        path.move_to(gs.ctm * pts[0]);
                        for p in &pts[1..] {
                            path.line_to(gs.ctm * *p);
                        }
                        path.close_path();
                        current = pts[0];
                        start = pts[0];
                    }
                }
                // Path painting.
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                    let o = operator.as_str();
                    if matches!(o, "s" | "b" | "b*") && !path.elements().is_empty() {
                        path.close_path();
                    }
                    let fill = matches!(o, "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
                    let stroke = matches!(o, "S" | "s" | "B" | "B*" | "b" | "b*");
                    let even_odd = o.ends_with('*');
                    if fill || stroke {
                        self.paint_path(&path, fill, stroke, even_odd, gs);
                    }
                    // The clip takes effect after the painting operator
                    // (8.5.4), with the path's own rule: `W` nonzero,
                    // `W*` even-odd.
                    if let Some(even_odd) = pending_clip.take() {
                        gs.clip = ClipPath::intersect(&gs.clip, &path, even_odd);
                    }
                    path = BezPath::new();
                }
                "W" => pending_clip = Some(false),
                "W*" => pending_clip = Some(true),
                // Colour.
                "g" | "G" => {
                    let c = Color::Gray {
                        v: n(0).clamp(0.0, 1.0) as f32,
                    };
                    self.set_color(gs, operator == "g", Some(c), ColorSpace::Gray);
                }
                "rg" | "RG" => {
                    let c = Color::Rgb {
                        r: n(0).clamp(0.0, 1.0) as f32,
                        g: n(1).clamp(0.0, 1.0) as f32,
                        b: n(2).clamp(0.0, 1.0) as f32,
                    };
                    self.set_color(gs, operator == "rg", Some(c), ColorSpace::Rgb);
                }
                "k" | "K" => {
                    let c = Color::Cmyk {
                        c: n(0).clamp(0.0, 1.0) as f32,
                        m: n(1).clamp(0.0, 1.0) as f32,
                        y: n(2).clamp(0.0, 1.0) as f32,
                        k: n(3).clamp(0.0, 1.0) as f32,
                    };
                    self.set_color(gs, operator == "k", Some(c), ColorSpace::Cmyk);
                }
                "cs" | "CS" => {
                    let cs = operands
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .map(|name| self.color_space(resources, name))
                        .unwrap_or(ColorSpace::Gray);
                    let initial = if cs.never_marks() {
                        None
                    } else {
                        Some(color_from_components(&cs.initial(), &cs).unwrap_or(Color::BLACK))
                    };
                    if operator == "cs" {
                        gs.fill_cs = cs;
                        gs.fill = initial;
                        gs.fill_pattern = None;
                    } else {
                        gs.stroke_cs = cs;
                        gs.stroke = initial;
                        gs.stroke_pattern = None;
                    }
                }
                "sc" | "scn" | "SC" | "SCN" => {
                    let is_fill = operator.starts_with("sc");
                    let cs = if is_fill { &gs.fill_cs } else { &gs.stroke_cs };
                    let vals: Vec<f64> = operands.iter().filter_map(Self::num).collect();
                    if *cs == ColorSpace::Pattern {
                        if let Some(name) = operands.last().and_then(|o| o.as_name().ok()) {
                            self.shading_frame = None;
                            let pat = self.pattern_fill(resources, name, gs, depth);
                            if is_fill {
                                gs.fill_pattern = pat.clone();
                                gs.fill_frame = self.shading_frame.take();
                                gs.fill = match pat {
                                    Some(Fill::Solid(c)) => Some(c),
                                    Some(_) => Some(Color::Gray { v: 0.5 }),
                                    None => None,
                                };
                            } else {
                                gs.stroke_pattern = pat.clone();
                                gs.stroke_frame = self.shading_frame.take();
                                gs.stroke = match pat {
                                    Some(Fill::Solid(c)) => Some(c),
                                    Some(Fill::Fountain(f)) => f.stops.first().map(|s| s.color),
                                    _ => Some(Color::Gray { v: 0.5 }),
                                };
                            }
                        }
                    } else if cs.never_marks() {
                        if is_fill {
                            gs.fill = None;
                            gs.fill_pattern = None;
                        } else {
                            gs.stroke = None;
                            gs.stroke_pattern = None;
                        }
                    } else {
                        let c = color_from_components(&vals, cs);
                        if let Some(c) = c {
                            if is_fill {
                                gs.fill = Some(c);
                                gs.fill_pattern = None;
                            } else {
                                gs.stroke = Some(c);
                                gs.stroke_pattern = None;
                            }
                        }
                    }
                }
                // XObjects and shadings.
                "Do" => {
                    if let Some(name) = operands.first().and_then(|o| o.as_name().ok()) {
                        self.do_xobject(resources, name, gs, depth);
                    }
                }
                "sh" => {
                    if let Some(name) = operands.first().and_then(|o| o.as_name().ok()) {
                        self.paint_shading(resources, name, gs);
                    }
                }
                "BI" => {
                    // Inline images carry their data in the operands.
                    self.inline_image(operands, gs);
                }
                // Text.
                "BT" => {
                    text_matrix = Affine::IDENTITY;
                    line_matrix = Affine::IDENTITY;
                    run = None;
                    self.clip_texts.clear();
                }
                "ET" => {
                    if let Some(r) = run.take() {
                        self.flush_run(r);
                    }
                    if !self.clip_texts.is_empty() {
                        gs.text_clip = Some(std::rc::Rc::new(std::mem::take(&mut self.clip_texts)));
                    }
                }
                "Tf" => {
                    let name = operands
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .unwrap_or(b"");
                    gs.font_size = n(1);
                    gs.font = self.font(resources, name);
                }
                "Td" => {
                    line_matrix *= Affine::translate((n(0), n(1)));
                    text_matrix = line_matrix;
                }
                "TD" => {
                    gs.leading = -n(1);
                    line_matrix *= Affine::translate((n(0), n(1)));
                    text_matrix = line_matrix;
                }
                "Tm" => {
                    if operands.len() >= 6 {
                        line_matrix = Affine::new([n(0), n(1), n(2), n(3), n(4), n(5)]);
                        text_matrix = line_matrix;
                    }
                }
                "T*" => {
                    line_matrix *= Affine::translate((0.0, -gs.leading));
                    text_matrix = line_matrix;
                }
                "TL" => gs.leading = n(0),
                "Tc" => gs.char_spacing = n(0),
                "Tw" => gs.word_spacing = n(0),
                "Tz" => gs.hscale = n(0) / 100.0,
                "Ts" => gs.rise = n(0),
                "Tr" => gs.render_mode = n(0) as i64,
                "Tj" | "'" | "\"" => {
                    if operator != "Tj" {
                        if operator == "\"" {
                            gs.word_spacing = n(0);
                            gs.char_spacing = n(1);
                        }
                        line_matrix *= Affine::translate((0.0, -gs.leading));
                        text_matrix = line_matrix;
                    }
                    if let Some(Object::String(s, _)) = operands.last() {
                        self.show_text(s, gs, &mut text_matrix, &mut run);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = operands.first() {
                        for it in items {
                            match it {
                                Object::String(s, _) => {
                                    self.show_text(s, gs, &mut text_matrix, &mut run)
                                }
                                other => {
                                    if let Some(adj) = Self::num(other) {
                                        let tx = -adj / 1000.0 * gs.font_size * gs.hscale;
                                        // A jump of more than an em back, or
                                        // of more than a wide space on, places
                                        // the next string somewhere else (a
                                        // drawing program sets labels apart
                                        // in one array): it starts a text of
                                        // its own where it is, instead of
                                        // running on in this one, where it
                                        // landed elsewhere (#3508). Labels two
                                        // ems apart ran on with a space between
                                        // them, so the second one sat right
                                        // after the first (#4100).
                                        if !(-TJ_APART..=1000.0).contains(&adj) {
                                            if let Some(r) = run.take() {
                                                self.flush_run(r);
                                            }
                                        }
                                        text_matrix *= Affine::translate((tx, 0.0));
                                        if let Some(r) = run.as_mut() {
                                            r.end_x += tx;
                                            if let Some(last) =
                                                r.extra.as_mut().and_then(|e| e.last_mut())
                                            {
                                                *last += tx;
                                            }
                                            // A big gap is a space the producer left
                                            // out, unless a sign of the syllable
                                            // comes next. A step back for a sign
                                            // and on again is no gap.
                                            let em = (gs.font_size * gs.hscale).abs();
                                            if adj < -180.0 && r.end_x - r.reach > em * 0.18 {
                                                r.space_pending = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                "BX" => compat += 1,
                "EX" => compat = compat.saturating_sub(1),
                // Marked content: the text an `ActualText` gives its glyphs
                // (a word in typed order, whatever the glyphs map to).
                "BMC" => {
                    marked.push(false);
                    no_text.push(false);
                }
                "BDC" => {
                    let actual = match operands.get(1) {
                        Some(Object::Name(n)) => self
                            .get(resources, b"Properties")
                            .and_then(|p| self.dict_of(p))
                            .and_then(|p| self.get(p, n))
                            .and_then(|o| self.dict_of(o)),
                        Some(o) => self.dict_of(o),
                        None => None,
                    }
                    .and_then(|d| match self.get(d, b"ActualText") {
                        Some(Object::String(t, _)) => Some(pdf_string(t)),
                        _ => None,
                    });
                    // An outer ActualText covers the content inside it. An
                    // empty one or a soft hyphen leaves the glyphs (a
                    // hyphen drawn at a line end) their own characters.
                    // Content that stands for no text at all may strike
                    // glyphs a second time ([`TextRun::struck_twice`]).
                    no_text.push(actual.as_ref().is_some_and(|t| t.is_empty()));
                    self.second_strike = no_text.contains(&true);
                    let actual = actual.filter(|t| !t.trim_matches('\u{AD}').trim().is_empty());
                    let own = actual.is_some() && self.actual.is_none();
                    if own {
                        self.actual = actual.map(|text| ActualText {
                            text,
                            shown: false,
                            at: None,
                            own: String::new(),
                            broken: false,
                        });
                    }
                    marked.push(own);
                }
                "EMC" => {
                    if marked.pop() == Some(true) {
                        self.actual = None;
                    }
                    no_text.pop();
                    self.second_strike = no_text.contains(&true);
                }
                "d0" | "d1" | "MP" | "DP" | "ri" | "i" => {}
                other => {
                    if compat == 0 {
                        self.warn(format!("operator {other} not supported"));
                    }
                }
            }
        }
        if let Some(r) = run.take() {
            self.flush_run(r);
        }
        if marked.contains(&true) {
            self.actual = None;
        }
        self.second_strike = struck_outside;
    }

    fn set_color(&mut self, gs: &mut GState, fill: bool, c: Option<Color>, cs: ColorSpace) {
        if fill {
            gs.fill = c;
            gs.fill_cs = cs;
            gs.fill_pattern = None;
        } else {
            gs.stroke = c;
            gs.stroke_cs = cs;
            gs.stroke_pattern = None;
        }
    }

    fn color_space(&mut self, resources: &Dictionary, name: &[u8]) -> ColorSpace {
        match name {
            b"DeviceGray" | b"G" | b"CalGray" => return ColorSpace::Gray,
            b"DeviceRGB" | b"RGB" | b"CalRGB" => return ColorSpace::Rgb,
            b"DeviceCMYK" | b"CMYK" => return ColorSpace::Cmyk,
            b"Pattern" => return ColorSpace::Pattern,
            _ => {}
        }
        let cs_dict = self
            .get(resources, b"ColorSpace")
            .and_then(|o| self.dict_of(o));
        let entry = cs_dict.and_then(|d| self.get(d, name)).cloned();
        match entry {
            Some(o) => self.color_space_object(&o, 0),
            None => {
                self.warn(format!(
                    "colour space {} unknown; treated as gray",
                    String::from_utf8_lossy(name)
                ));
                ColorSpace::Gray
            }
        }
    }

    fn color_space_object(&mut self, o: &Object, depth: usize) -> ColorSpace {
        if depth > 4 {
            return ColorSpace::Gray;
        }
        match self.deref(o) {
            Object::Name(n) => match n.as_slice() {
                b"DeviceGray" | b"G" | b"CalGray" => ColorSpace::Gray,
                b"DeviceRGB" | b"RGB" | b"CalRGB" => ColorSpace::Rgb,
                b"Lab" => ColorSpace::Lab(LabSpace::DEFAULT),
                b"DeviceCMYK" | b"CMYK" => ColorSpace::Cmyk,
                b"Pattern" => ColorSpace::Pattern,
                _ => ColorSpace::Gray,
            },
            Object::Array(a) => {
                let family = a
                    .first()
                    .and_then(|f| self.deref(f).as_name().ok())
                    .unwrap_or(b"");
                match family {
                    b"ICCBased" => {
                        let n = a
                            .get(1)
                            .and_then(|s| self.dict_of(s))
                            .and_then(|d| self.get(d, b"N"))
                            .and_then(Self::num)
                            .unwrap_or(3.0) as usize;
                        match n {
                            1 => ColorSpace::Gray,
                            4 => ColorSpace::Cmyk,
                            _ => ColorSpace::Rgb,
                        }
                    }
                    b"CalRGB" => ColorSpace::Rgb,
                    b"Lab" => {
                        // [/Lab << /WhitePoint [X 1 Z] /Range [...] >>]:
                        // the colours read relative to the white point.
                        let d = a.get(1).and_then(|d| self.dict_of(d)).cloned();
                        let nums = |key: &[u8], n: usize| -> Option<Vec<f64>> {
                            let v: Vec<f64> = d
                                .as_ref()
                                .and_then(|d| self.get(d, key))
                                .and_then(|o| self.deref(o).as_array().ok())?
                                .iter()
                                .filter_map(|x| Self::num(self.deref(x)))
                                .filter(|x| x.is_finite())
                                .collect();
                            (v.len() == n).then_some(v)
                        };
                        let mut lab = LabSpace::DEFAULT;
                        if let Some(r) = nums(b"Range", 4) {
                            lab.range = [r[0], r[1], r[2], r[3]];
                        }
                        ColorSpace::Lab(lab)
                    }
                    b"CalGray" => ColorSpace::Gray,
                    b"Indexed" | b"I" => {
                        // [/Indexed base hival lookup]
                        let base = a
                            .get(1)
                            .map(|b| self.color_space_object(b, depth + 1))
                            .unwrap_or(ColorSpace::Rgb);
                        let hival = a
                            .get(2)
                            .and_then(|h| Self::num(self.deref(h)))
                            .filter(|h| h.is_finite())
                            .unwrap_or(0.0)
                            .clamp(0.0, 255.0) as usize;
                        let lookup = match a.get(3).map(|l| self.deref(l)) {
                            Some(Object::String(s, _)) => s.clone(),
                            Some(Object::Stream(s)) => s
                                .decompressed_content()
                                .unwrap_or_else(|_| s.content.clone()),
                            _ => Vec::new(),
                        };
                        ColorSpace::Indexed(std::rc::Rc::new(IndexedSpace {
                            base,
                            hival,
                            lookup,
                        }))
                    }
                    b"Separation" => {
                        // [/Separation name alternateSpace tintTransform]
                        let name = a
                            .get(1)
                            .and_then(|n| self.deref(n).as_name().ok())
                            .unwrap_or(b"");
                        ColorSpace::Separation(self.colorant(name, a.get(2), a.get(3), depth, true))
                    }
                    b"DeviceN" => {
                        // [/DeviceN names alternateSpace tintTransform attributes]
                        let names: Vec<Vec<u8>> = a
                            .get(1)
                            .and_then(|names| self.deref(names).as_array().ok())
                            .map(|v| {
                                v.iter()
                                    .filter_map(|n| {
                                        self.deref(n).as_name().ok().map(<[u8]>::to_vec)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        if let [name] = names.as_slice() {
                            return ColorSpace::Separation(self.colorant(
                                name,
                                a.get(2),
                                a.get(3),
                                depth,
                                true,
                            ));
                        }
                        // The colourants mix as their process inks: the
                        // tint transform takes more than one input, and a
                        // spot colourant's stand-in comes from the
                        // Separation space the attributes give it.
                        let described = a
                            .get(4)
                            .and_then(|at| self.dict_of(at))
                            .and_then(|at| self.get(at, b"Colorants"))
                            .and_then(|c| self.dict_of(c))
                            .cloned();
                        let colorants: Vec<Colorant> = names
                            .iter()
                            .map(|name| {
                                if let Some(c) = Self::named_colorant(name) {
                                    return c;
                                }
                                let sep = described.as_ref().and_then(|d| d.get(name).ok());
                                let sep =
                                    sep.map(|s| self.deref(s)).and_then(|s| s.as_array().ok());
                                match sep {
                                    Some(sep) => {
                                        self.colorant(name, sep.get(2), sep.get(3), depth, false)
                                    }
                                    None => {
                                        self.warn(format!(
                                            "colourant {} has no process stand-in; shown as black",
                                            String::from_utf8_lossy(name)
                                        ));
                                        Colorant::Process(3)
                                    }
                                }
                            })
                            .collect();
                        ColorSpace::DeviceN(colorants.into())
                    }
                    b"Pattern" => ColorSpace::Pattern,
                    b"DeviceGray" => ColorSpace::Gray,
                    b"DeviceRGB" => ColorSpace::Rgb,
                    b"DeviceCMYK" => ColorSpace::Cmyk,
                    _ => {
                        self.warn(format!(
                            "colour space family {} approximated",
                            String::from_utf8_lossy(family)
                        ));
                        ColorSpace::Gray
                    }
                }
            }
            _ => ColorSpace::Gray,
        }
    }

    /// The colourants whose names the PDF reference reserves (ISO
    /// 32000-1 8.6.6.4): `All`, `None` and the four process colourants.
    fn named_colorant(name: &[u8]) -> Option<Colorant> {
        Some(match name {
            b"All" => Colorant::All,
            b"None" => Colorant::None,
            b"Cyan" => Colorant::Process(0),
            b"Magenta" => Colorant::Process(1),
            b"Yellow" => Colorant::Process(2),
            b"Black" => Colorant::Process(3),
            _ => return None,
        })
    }

    /// The colourant `name` of a Separation space whose alternate space
    /// and tint transform are `alternate` and `tint`. Any other name than
    /// the reserved ones is a spot ink: with `register`, one of the
    /// import's inks (the same name, the same ink), its process stand-in
    /// being the alternate colour at full tint.
    fn colorant(
        &mut self,
        name: &[u8],
        alternate: Option<&Object>,
        tint: Option<&Object>,
        depth: usize,
        register: bool,
    ) -> Colorant {
        if let Some(c) = Self::named_colorant(name) {
            return c;
        }
        let name = String::from_utf8_lossy(name).into_owned();
        if register {
            if let Some(ink) = self.inks.iter().find(|i| i.name == name) {
                return Colorant::Ink {
                    id: ink.id,
                    cmyk: ink.cmyk,
                };
            }
        }
        let alt = alternate
            .map(|a| self.color_space_object(a, depth + 1))
            .unwrap_or(ColorSpace::Cmyk);
        let comps = match tint {
            Some(f) => self.eval_function(f, 1.0, 0),
            None => Vec::new(),
        };
        // A transform this reader cannot evaluate (a PostScript
        // calculator) gives a number of components that does not fit.
        let fits = comps.len() == alt.components();
        let stand_in = fits
            .then(|| color_from_components(&comps, &alt))
            .flatten()
            .map(|c| c.convert_to("CMYK"));
        let cmyk = match stand_in {
            Some(Color::Cmyk { c, m, y, k }) => [c, m, y, k],
            _ => {
                self.warn(format!(
                    "spot colour {name}: no process stand-in; shown as black"
                ));
                [0.0, 0.0, 0.0, 1.0]
            }
        };
        if !register {
            return Colorant::Ink { id: 0, cmyk };
        }
        let id = self.inks.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        self.inks
            .push(tracedraw_core::document::Ink { id, name, cmyk });
        Colorant::Ink { id, cmyk }
    }

    fn apply_ext_gstate(
        &mut self,
        resources: &Dictionary,
        name: &[u8],
        gs: &mut GState,
        depth: usize,
    ) {
        let Some(eg) = self
            .get(resources, b"ExtGState")
            .and_then(|o| self.dict_of(o))
            .and_then(|d| self.get(d, name))
            .and_then(|o| self.dict_of(o))
            .cloned()
        else {
            return;
        };
        if let Some(v) = self.get(&eg, b"ca").and_then(Self::num) {
            gs.fill_alpha = v.clamp(0.0, 1.0);
        }
        if let Some(v) = self.get(&eg, b"CA").and_then(Self::num) {
            gs.stroke_alpha = v.clamp(0.0, 1.0);
        }
        if let Some(v) = self.get(&eg, b"LW").and_then(Self::num) {
            gs.line_width = v.max(0.0);
        }
        // Ends, corners and the mitre limit set by a graphics state.
        if let Some(v) = self.get(&eg, b"LC").and_then(Self::num) {
            gs.cap = pdf_cap(v);
        }
        if let Some(v) = self.get(&eg, b"LJ").and_then(Self::num) {
            gs.join = pdf_join(v);
        }
        if let Some(v) = self.get(&eg, b"ML").and_then(Self::num) {
            gs.miter = v;
        }
        if let Some(Object::Array(font)) = self.get(&eg, b"Font") {
            if let (Some(fd), Some(size)) = (
                font.first().and_then(|f| self.dict_of(f)).cloned(),
                font.get(1).and_then(Self::num),
            ) {
                let key = (0u32, 0u16);
                let _ = key;
                gs.font = Some(std::rc::Rc::new(self.font_info(&fd, None)));
                gs.font_size = size;
            }
        }
        // The blend mode: a name, or an array whose first known name
        // counts (11.3.5).
        let blend_names = match self.get(&eg, b"BM") {
            Some(Object::Name(n)) => vec![n.clone()],
            Some(Object::Array(a)) => a
                .iter()
                .filter_map(|o| o.as_name().ok().map(|n| n.to_vec()))
                .collect(),
            _ => Vec::new(),
        };
        if let Some(m) = blend_names.iter().find_map(|n| merge_of_blend(n)) {
            gs.blend = m;
        }
        match self.get(&eg, b"SMask").cloned() {
            Some(Object::Name(n)) if n == b"None" => gs.soft_mask = None,
            Some(Object::Dictionary(sm)) if sm.has(b"G") => {
                gs.soft_mask = self.soft_mask_fill(&sm, gs, depth);
                if gs.soft_mask.is_none() {
                    self.warn("soft mask (SMask) in graphics state ignored");
                }
            }
            _ => {}
        }
    }

    /// A luminosity soft mask whose group paints one fill (a fountain or
    /// a flat colour, as the drawing window's transparencies write it) as
    /// that fill: it comes in as the transparency of the objects drawn
    /// under it. Any other mask is left out.
    fn soft_mask_fill(&mut self, sm: &Dictionary, gs: &GState, depth: usize) -> Option<SoftMask> {
        if depth >= MAX_FORM_DEPTH {
            return None;
        }
        let luminosity = self
            .get(sm, b"S")
            .and_then(|o| o.as_name().ok())
            .is_some_and(|n| n == b"Luminosity");
        if !luminosity {
            return None;
        }
        let Object::Stream(group) = self.get(sm, b"G").map(|o| self.deref(o).clone())? else {
            return None;
        };
        // The group's content is collected apart from the page's, as a
        // pattern tile's is.
        let saved_open = self.open.take();
        let saved = std::mem::take(&mut self.shapes);
        let mut inner = GState {
            ctm: gs.ctm,
            ..GState::default()
        };
        let before = self.ops;
        self.draw_form(&group, &mut inner, depth + 1);
        self.ops = before + 1;
        self.close_frame();
        let shapes = std::mem::replace(&mut self.shapes, saved);
        self.open = saved_open;
        // Each fill with the box of the shape it lies on.
        fn fills(shapes: &[Shape], out: &mut Vec<(Fill, Rect)>) {
            use tracedraw_core::geometry::Shape as _;
            for s in shapes {
                match &s.kind {
                    ShapeKind::ClipFrame { contents, .. } => fills(contents, out),
                    ShapeKind::Group { children } => fills(children, out),
                    _ if s.stroke.is_none() => {
                        out.push((s.fill.clone(), s.page_path().bounding_box()))
                    }
                    _ => out.push((Fill::None, Rect::ZERO)),
                }
            }
        }
        let mut found = Vec::new();
        fills(&shapes, &mut found);
        // A mask that hides what lies outside its shapes paints black
        // under them first (#6575); black hides, so with the fading
        // shape on top the fade is the mask.
        if found.len() > 1 {
            let black = |f: &Fill| matches!(f, Fill::Solid(c) if c.luminance() < 0.01);
            if found[1..].iter().all(|(f, _)| !black(f)) && black(&found[0].0) {
                found.remove(0);
            }
        }
        match found.as_slice() {
            [(f @ Fill::Solid(_), _)] => Some(SoftMask {
                fill: f.clone(),
                frame: None,
            }),
            [(Fill::Fountain(f), b)] => {
                let h = f.handles.unwrap_or_else(|| f.default_handles(*b));
                let page = |p| tracedraw_core::Fountain::rel_to_page(*b, p);
                Some(SoftMask {
                    fill: Fill::Fountain(f.clone()),
                    frame: Some([page(h.start), page(h.end), page(h.skew)]),
                })
            }
            _ => None,
        }
    }

    fn scale_of(m: Affine) -> f64 {
        let c = m.as_coeffs();
        (c[0] * c[3] - c[1] * c[2]).abs().sqrt()
    }

    fn new_shape(&mut self, kind: ShapeKind) -> Shape {
        let id = ShapeId(self.ids.shape().0);
        Shape::new(id, kind)
    }

    /// An object drawn under `clip`. An object the clip cuts goes in the
    /// clip frame of that clip, the one open behind the last object or a
    /// new one; an object outside it is dropped; one the clip leaves as
    /// it is (a rectangle round it) goes on the page as it is.
    fn push(&mut self, shape: Shape, clip: &Clip) {
        let Some(clip) = clip else {
            self.push_free(shape);
            return;
        };
        if clip.is_empty() {
            return; // everything clipped away
        }
        let (cb, sb) = (clip.bounds, ink_bounds(&shape));
        if sb.x1 < cb.x0 || sb.x0 > cb.x1 || sb.y1 < cb.y0 || sb.y0 > cb.y1 {
            return;
        }
        // Text is laid out with substitute fonts, so its box may poke out
        // of a rectangle that the original glyphs fitted; keep it unclipped
        // while most of it is inside.
        let text_mostly_in = clip.rect.is_some()
            && matches!(shape.kind, ShapeKind::Text { .. })
            && sb.intersect(cb).area() >= 0.6 * sb.area();
        if clip.leaves(sb) || text_mostly_in {
            self.push_free(shape);
            return;
        }
        match &mut self.open {
            Some(open) if std::rc::Rc::ptr_eq(&open.clip, clip) => open.shapes.push(shape),
            _ => {
                self.close_frame();
                self.open = Some(OpenFrame {
                    clip: clip.clone(),
                    shapes: vec![shape],
                });
            }
        }
    }

    /// An object on the page as it is, after the clip frame open before it.
    fn push_free(&mut self, shape: Shape) {
        self.close_frame();
        self.shapes.push(shape);
    }

    /// The open clip frame, if any, becomes a clip frame on the page: the
    /// clipping path as its frame (no fill, no outline), the objects it
    /// clips as its contents.
    fn close_frame(&mut self) {
        let Some(open) = self.open.take() else {
            return;
        };
        let mut frame = self.new_shape(ShapeKind::Path {
            path: open.clip.path.clone(),
            closed: true,
        });
        frame.fill = Fill::None;
        frame.stroke = None;
        let mut pc = self.new_shape(ShapeKind::ClipFrame {
            frame: Box::new(frame),
            contents: open.shapes,
        });
        pc.fill = Fill::None;
        pc.stroke = None;
        self.shapes.push(pc);
    }

    fn paint_path(
        &mut self,
        path: &BezPath,
        fill: bool,
        stroke: bool,
        even_odd: bool,
        gs: &GState,
    ) {
        if path.elements().is_empty() {
            return;
        }
        let b = path.bounding_box();
        if !(b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite()) {
            return;
        }
        // A fill closes the shapes left open (ISO 32000-1, 8.5.3: "Any
        // subpaths that are open shall be implicitly closed before being
        // filled"); with no outline they come in closed, as from SVG, so
        // formats that fill closed shapes only keep the fill (#5890: open
        // glyph outlines of a text in curves lost their fill in .cdr).
        // With an outline the open ends stay open, not outlined across.
        let path = if fill && !stroke {
            crate::closed_subpaths(path)
        } else {
            path.clone()
        };
        let closed = path
            .elements()
            .iter()
            .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath));
        let mut shape = self.new_shape(ShapeKind::Path {
            path: path.clone(),
            closed: closed || fill,
        });
        shape.fill = if fill {
            match (&gs.fill_pattern, gs.fill) {
                (Some(p), _) => crate::place_fountain(p.clone(), gs.fill_frame, b),
                (None, Some(c)) => Fill::Solid(c),
                (None, None) => Fill::None,
            }
        } else {
            Fill::None
        };
        if even_odd && fill {
            shape.data.push(("fill.rule".into(), "evenodd".into()));
        } else if fill && crate::nonzero_matters(&path) {
            // `f`, `B` and `b` fill by the nonzero rule: overlapping
            // letters of a text in curves stay filled (#3224).
            shape.fill_rule = tracedraw_core::shaping::FillRule::NonZero;
        }
        shape.stroke = if stroke {
            gs.stroke.map(|c| {
                let scale = Self::scale_of(gs.ctm);
                let mut s = Stroke::new(c, (gs.line_width * scale).max(0.0));
                if s.width < Stroke::HAIRLINE {
                    s.width = Stroke::HAIRLINE;
                }
                s.cap = gs.cap;
                s.join = gs.join;
                s.miter_limit = Stroke::miter_angle_from_ratio(gs.miter);
                if !gs.dash.is_empty() && s.width > 0.0 {
                    s.dash = outline_dash(gs, scale, s.width);
                }
                // A gradient outline keeps its gradient as the outline's
                // own fill (it came in as its first colour alone).
                if let Some(p @ Fill::Fountain(_)) = &gs.stroke_pattern {
                    s.fill = Some(Box::new(crate::place_fountain(p.clone(), gs.stroke_frame, b)));
                }
                s
            })
        } else {
            None
        };
        // A paint at alpha 0 draws nothing (Canva puts such see-through
        // boxes over its pictures, #2640). Leave that part out so the shape
        // is not an invisible object on the page, and keep the other part
        // at its own alpha.
        let has_fill = !matches!(shape.fill, Fill::None);
        let fill_gone = has_fill && gs.fill_alpha <= 0.0;
        let stroke_gone = shape.stroke.is_some() && gs.stroke_alpha <= 0.0;
        if fill_gone {
            shape.fill = Fill::None;
        }
        if stroke_gone {
            shape.stroke = None;
        }
        if (fill_gone || stroke_gone) && matches!(shape.fill, Fill::None) && shape.stroke.is_none()
        {
            return;
        }
        shape.opacity = if has_fill && !fill_gone {
            gs.fill_alpha
        } else if shape.stroke.is_some() {
            gs.stroke_alpha
        } else if fill {
            gs.fill_alpha
        } else {
            gs.stroke_alpha
        };
        masked(&mut shape, &gs.soft_mask, gs.blend);
        self.push(shape, &gs.clip);
    }

    // ----- XObjects ---------------------------------------------------------

    fn do_xobject(&mut self, resources: &Dictionary, name: &[u8], gs: &mut GState, depth: usize) {
        let Some(x) = self
            .get(resources, b"XObject")
            .and_then(|o| self.dict_of(o))
            .and_then(|d| d.get(name).ok())
            .cloned()
        else {
            self.warn(format!("XObject {} missing", String::from_utf8_lossy(name)));
            return;
        };
        let Object::Stream(stream) = self.deref(&x).clone() else {
            return;
        };
        let subtype = self
            .get(&stream.dict, b"Subtype")
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b"");
        match subtype {
            b"Form" => {
                if depth >= MAX_FORM_DEPTH {
                    self.warn("form XObjects nested too deeply; skipped");
                    return;
                }
                let group = self
                    .get(&stream.dict, b"Group")
                    .and_then(|o| self.dict_of(o))
                    .and_then(|g| self.get(g, b"S"))
                    .and_then(|o| o.as_name().ok())
                    .is_some_and(|n| n == b"Transparency");
                // Drawn with an alpha or a blend mode, a transparency
                // group is put together first and then laid over as one
                // (11.4.7); its content sets its own blend inside.
                if group
                    && (gs.fill_alpha < 1.0 || gs.blend != tracedraw_core::live::MergeMode::Normal)
                {
                    self.draw_see_through_group(&stream, gs, depth);
                    return;
                }
                let mut inner = gs.clone();
                self.draw_form(&stream, &mut inner, depth + 1);
            }
            b"Image" => self.draw_image(&stream, gs),
            other => self.warn(format!(
                "XObject subtype {} not supported",
                String::from_utf8_lossy(other)
            )),
        }
    }

    /// A transparency group form painted with a fill alpha below 1: the
    /// alpha goes on the group as a whole (11.6.6), its content drawn
    /// with the alpha, the soft mask and the clip set back, as one group
    /// drawn as one. The content's own alpha settings replaced the
    /// group's, so a group a browser printed at half opacity came in
    /// solid; on each member, overlapping members would show through
    /// each other.
    fn draw_see_through_group(&mut self, stream: &Stream, gs: &GState, depth: usize) {
        let saved_open = self.open.take();
        let saved = std::mem::take(&mut self.shapes);
        let mut inner = gs.clone();
        inner.fill_alpha = 1.0;
        inner.stroke_alpha = 1.0;
        inner.soft_mask = None;
        inner.blend = Default::default();
        inner.clip = None;
        self.draw_form(stream, &mut inner, depth + 1);
        self.close_frame();
        let mut shapes = std::mem::replace(&mut self.shapes, saved);
        self.open = saved_open;
        let mut group = match shapes.len() {
            0 => return,
            1 => shapes.pop().expect("one shape"),
            _ => {
                let mut g = self.new_shape(ShapeKind::Group { children: shapes });
                g.group_look = Some(tracedraw_core::document::GroupLook {
                    as_one: true,
                    knockout: false,
                });
                g
            }
        };
        group.opacity *= gs.fill_alpha;
        masked(&mut group, &gs.soft_mask, gs.blend);
        self.push(group, &gs.clip);
    }

    fn draw_form(&mut self, stream: &Stream, gs: &mut GState, depth: usize) {
        if let Some(m) = self
            .get(&stream.dict, b"Matrix")
            .and_then(|o| self.matrix_of(o))
        {
            gs.ctm *= m;
        }
        gs.pattern_ctm = gs.ctm;
        if let Some(b) = self
            .get(&stream.dict, b"BBox")
            .and_then(|o| self.rect_of(o))
        {
            // The bounding box clips the form's content (8.10.1).
            gs.clip = ClipPath::intersect(&gs.clip, &(gs.ctm * b.to_path(0.01)), true);
        }
        let resources = self
            .get(&stream.dict, b"Resources")
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default();
        let data = stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone());
        self.run_content(&data, &resources, gs, depth);
    }

    fn draw_image(&mut self, stream: &Stream, gs: &GState) {
        let Some((png, w, h)) = self.decode_image(stream) else {
            return;
        };
        // The image fills the unit square of the current CTM.
        let unit = Rect::new(0.0, 0.0, 1.0, 1.0);
        let mut shape = self.new_shape(ShapeKind::Bitmap {
            rect: unit,
            width_px: w,
            height_px: h,
            png: png.into(),
            fx: None,
        });
        shape.transform = gs.ctm;
        shape.stroke = None;
        shape.fill = Fill::None;
        shape.opacity = gs.fill_alpha;
        masked(&mut shape, &gs.soft_mask, gs.blend);
        // Painted through text drawn as a clip (text render mode 7, as a
        // compressor rewrites each coloured title: the letters as a clip,
        // then a page-sized picture of their colours): the picture inside
        // the letters only. It covered the whole page, a white or
        // coloured sheet over everything drawn before (#6808).
        if let Some(texts) = gs.text_clip.clone() {
            for t in texts.iter() {
                let mut frame = t.clone();
                frame.id = ShapeId(self.ids.shape().0);
                if let Some(w) = self.line_widths.get(&t.id).copied() {
                    self.line_widths.insert(frame.id, w);
                }
                if let Some(xs) = self.char_xs.get(&t.id).cloned() {
                    self.char_xs.insert(frame.id, xs);
                }
                frame.fill = Fill::None;
                frame.stroke = None;
                frame.opacity = 1.0;
                let mut picture = shape.clone();
                picture.id = ShapeId(self.ids.shape().0);
                let mut pc = self.new_shape(ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents: vec![picture],
                });
                pc.fill = Fill::None;
                pc.stroke = None;
                self.push(pc, &gs.clip);
            }
            return;
        }
        self.push(shape, &gs.clip);
    }

    fn inline_image(&mut self, operands: &[Object], gs: &GState) {
        // lopdf gives the inline image as a stream operand.
        for o in operands {
            if let Object::Stream(s) = o {
                let mut s = s.clone();
                expand_inline_keys(&mut s.dict);
                self.draw_image(&s, gs);
                return;
            }
        }
    }

    /// Decode an image XObject to PNG (RGBA). A picture comes in at its
    /// own size (#1835); one past the importer's limit
    /// ([`ImportOptions::max_picture_pixels`]), or one there is no memory
    /// for, is shrunk by a whole factor, each pixel the mean of a block of
    /// the picture's own (#1804), and listed as shrunk; only one past
    /// [`MAX_SOURCE_SIDE`] or [`MAX_SOURCE_PIXELS`] is skipped.
    fn decode_image(&mut self, stream: &Stream) -> Option<(Vec<u8>, u32, u32)> {
        let (rgba, w, h) = self.decode_pixels(stream)?;
        Some((tracedraw_render_png(w, h, &rgba), w, h))
    }

    /// The samples of a fax-compressed (CCITTFaxDecode) picture, one bit
    /// a pixel, rows padded to whole bytes, as the filter gives them: 0
    /// black and 1 white unless `BlackIs1` says otherwise. Group 4 (`K`
    /// below 0) and one-dimensional Group 3 (`K` 0) are read. Before, the
    /// filter was not read at all and such a picture (a scanned black and
    /// white page) was missing (#4644). Filters before it are undone first.
    fn ccitt_samples(&self, stream: &Stream, filters: &[Vec<u8>], w: u32, h: u32) -> Option<Vec<u8>> {
        let d = &stream.dict;
        let data = if filters.len() > 1 {
            let mut tmp = stream.clone();
            tmp.dict.set(
                "Filter",
                Object::Array(
                    filters[..filters.len() - 1]
                        .iter()
                        .map(|f| Object::Name(f.clone()))
                        .collect(),
                ),
            );
            tmp.dict.remove(b"DecodeParms");
            tmp.decompressed_content().ok()?
        } else {
            stream.content.clone()
        };
        // The parameters of the last filter.
        let parms = match self.get(d, b"DecodeParms") {
            Some(Object::Dictionary(p)) => Some(p),
            Some(Object::Array(a)) => a.last().and_then(|o| self.deref(o).as_dict().ok()),
            _ => None,
        };
        let param = |key: &[u8]| parms.and_then(|p| self.get(p, key));
        let k = param(b"K").and_then(Self::num).unwrap_or(0.0);
        let black_is_1 = matches!(param(b"BlackIs1"), Some(Object::Boolean(true)));
        let width = u16::try_from(w).ok()?;
        let height = u16::try_from(h).ok()?;
        let row = (w as usize).div_ceil(8);
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(row.checked_mul(h as usize)?).ok()?;
        let mut lines = 0usize;
        let mut put = |line: &[u16]| {
            if lines >= h as usize {
                return;
            }
            lines += 1;
            let start = out.len();
            out.resize(start + row, 0);
            for (x, c) in fax::decoder::pels(line, width).enumerate() {
                let white = c == fax::Color::White;
                if white != black_is_1 {
                    out[start + x / 8] |= 0x80 >> (x % 8);
                }
            }
        };
        let read = if k < 0.0 {
            fax::decoder::decode_g4(data.iter().copied(), width, Some(height), &mut put)
        } else if k == 0.0 {
            fax::decoder::decode_g3(data.iter().copied(), &mut put)
        } else {
            None
        };
        // A picture cut short keeps the lines read, the rest white.
        if read.is_none() && lines == 0 {
            return None;
        }
        let white = if black_is_1 { 0 } else { 0xff };
        out.resize(row * h as usize, white);
        Some(out)
    }

    /// The samples of a JBIG2-compressed picture (JBIG2Decode, as
    /// scanners write black and white pages), one bit a pixel, rows padded
    /// to whole bytes, 0 black and 1 white as the filter gives them; the
    /// shared symbols of `JBIG2Globals` are read first when the file has
    /// them. Before, the filter was not read and every page of a scanned
    /// file came in empty (#6955). Filters before it are undone first.
    fn jbig2_samples(&self, stream: &Stream, filters: &[Vec<u8>], w: u32, h: u32) -> Option<Vec<u8>> {
        let d = &stream.dict;
        let data = if filters.len() > 1 {
            let mut tmp = stream.clone();
            tmp.dict.set(
                "Filter",
                Object::Array(
                    filters[..filters.len() - 1]
                        .iter()
                        .map(|f| Object::Name(f.clone()))
                        .collect(),
                ),
            );
            tmp.dict.remove(b"DecodeParms");
            tmp.decompressed_content().ok()?
        } else {
            stream.content.clone()
        };
        let parms = match self.get(d, b"DecodeParms") {
            Some(Object::Dictionary(p)) => Some(p),
            Some(Object::Array(a)) => a.last().and_then(|o| self.deref(o).as_dict().ok()),
            _ => None,
        };
        let settings = hayro_jbig2::DecodeSettings::default();
        let globals = parms
            .and_then(|p| self.get(p, b"JBIG2Globals"))
            .and_then(|o| o.as_stream().ok())
            .and_then(|g| g.decompressed_content().ok().or_else(|| Some(g.content.clone())))
            .and_then(|g| hayro_jbig2::Globals::new(&g, &settings).ok());
        let page = hayro_jbig2::Page::new_embedded(&data, globals.as_ref(), &settings).ok()?;
        let bitmap = page.decode().ok()?;
        let gray = bitmap.data_u8().ok()?;
        let (bw, bh) = (bitmap.width() as usize, bitmap.height() as usize);
        let row = (w as usize).div_ceil(8);
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(row.checked_mul(h as usize)?).ok()?;
        // White where the page is smaller than the picture says.
        out.resize(row * h as usize, 0xff);
        for y in 0..bh.min(h as usize) {
            let line = &mut out[y * row..(y + 1) * row];
            for x in 0..bw.min(w as usize) {
                if gray[y * bw + x] < 128 {
                    line[x / 8] &= !(0x80 >> (x % 8));
                }
            }
        }
        Some(out)
    }

    /// An image XObject's RGBA pixels and size, as [`Self::decode_image`]
    /// gives them before they are put into a PNG.
    fn decode_pixels(&mut self, stream: &Stream) -> Option<(Vec<u8>, u32, u32)> {
        let d = &stream.dict;
        let w = self.get(d, b"Width").and_then(Self::num)? as u32;
        let h = self.get(d, b"Height").and_then(Self::num)? as u32;
        if w == 0
            || h == 0
            || w > MAX_SOURCE_SIDE
            || h > MAX_SOURCE_SIDE
            || (w as u64) * (h as u64) > MAX_SOURCE_PIXELS
        {
            self.warn(format!("image of {w} x {h} pixels too large; skipped"));
            return None;
        }
        // The memory for the result is taken now: when there is none, the
        // picture is shrunk further until there is.
        let (mut shrink, f) =
            shrink_within(w, h, shrink_factor(w, h, self.max_pixels), usize::MAX)?;
        let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
        if f > 1 {
            self.warn(format!("image of {w} x {h} pixels shrunk to {ow} x {oh}"));
            if !self.in_mask {
                self.shrunk.push(ShrunkPicture {
                    page: 0,
                    width: w,
                    height: h,
                    new_width: ow,
                    new_height: oh,
                });
            }
        }
        // The soft mask is read first, at the picture's size: its own
        // pixels are gone before the picture's are filled in, so a large
        // picture never has both in memory at once (#1835).
        let alpha = match self.get(d, b"SMask").cloned() {
            Some(Object::Stream(sm)) => self.decode_gray(&sm, ow, oh),
            _ => None,
        };
        let bpc = self
            .get(d, b"BitsPerComponent")
            .and_then(Self::num)
            .unwrap_or(8.0) as u32;
        let is_mask = matches!(self.get(d, b"ImageMask"), Some(Object::Boolean(true)));
        let filters: Vec<Vec<u8>> = match self.get(d, b"Filter") {
            Some(Object::Name(n)) => vec![n.clone()],
            Some(Object::Array(a)) => a
                .iter()
                .filter_map(|x| self.deref(x).as_name().ok().map(|n| n.to_vec()))
                .collect(),
            _ => Vec::new(),
        };
        let last = filters.last().map(|f| f.as_slice()).unwrap_or(b"");
        let mut rgba: Vec<u8>;
        let cs_obj = d.get(b"ColorSpace").ok().cloned();
        // A picture keeps its pixels: the spot inks it names do not come
        // into the drawing.
        let inks = self.inks.len();
        let cs = cs_obj
            .as_ref()
            .map(|o| self.color_space_object(o, 0))
            .unwrap_or(ColorSpace::Gray);
        let palette = cs_obj.as_ref().and_then(|o| self.indexed_palette(o));
        self.inks.truncate(inks);
        let decode_arr = self
            .get(d, b"Decode")
            .map(|o| self.nums(o))
            .unwrap_or_default();
        let inverted = decode_arr.first().map(|v| *v == 1.0).unwrap_or(false);
        match last {
            b"DCTDecode" | b"DCT" | b"JPXDecode" => {
                // The decoder takes its own memory.
                drop(shrink);
                // Strip the other filters first (Flate over JPEG is rare but legal).
                let data = if filters.len() > 1 {
                    let mut tmp = stream.clone();
                    tmp.dict.set(
                        "Filter",
                        Object::Array(
                            filters[..filters.len() - 1]
                                .iter()
                                .map(|f| Object::Name(f.clone()))
                                .collect(),
                        ),
                    );
                    tmp.decompressed_content()
                        .unwrap_or_else(|_| stream.content.clone())
                } else {
                    stream.content.clone()
                };
                if last == b"JPXDecode" {
                    self.warn("JPEG 2000 image replaced by a grey box");
                    rgba = vec![160; (ow as usize) * (oh as usize) * 4];
                    for px in rgba.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                } else {
                    let img = match image::load_from_memory_with_format(
                        &data,
                        image::ImageFormat::Jpeg,
                    ) {
                        Ok(i) => i,
                        Err(e) => {
                            self.warn(format!("JPEG image not decoded: {e}"));
                            return None;
                        }
                    };
                    // A CMYK JPEG's samples are its inks as the Decode
                    // array reads them, as for any other picture. The
                    // image decoder makes RGB of them as if they were
                    // stored inverted, and the result was turned over
                    // again for a picture with an inverting Decode array,
                    // the usual way such pictures are written: they came
                    // in as negatives (#2322).
                    rgba = match (cs == ColorSpace::Cmyk)
                        .then(|| cmyk_jpeg_rgba(&data, &decode_arr))
                        .flatten()
                    {
                        Some(px)
                            if px.len() == img.width() as usize * img.height() as usize * 4 =>
                        {
                            px
                        }
                        _ => img.to_rgba8().into_raw(),
                    };
                    if let ColorSpace::Separation(_) = cs {
                        // Grey samples are tints: 255 is full ink.
                        let tints: Vec<[u8; 3]> = (0..=255u8)
                            .map(|v| {
                                let t = v as f64 / 255.0;
                                let t = if inverted { 1.0 - t } else { t };
                                color_from_components(&[t], &cs).map_or([255; 3], Color::to_rgb8)
                            })
                            .collect();
                        for px in rgba.chunks_exact_mut(4) {
                            if let Some(c) = tints.get(px[0] as usize) {
                                px[..3].copy_from_slice(c);
                            }
                        }
                    }
                    // Decoded JPEG size wins over the dictionary.
                    let (jw, jh) = (img.width(), img.height());
                    let jf = if jw == w && jh == h {
                        f
                    } else {
                        shrink_factor(jw, jh, self.max_pixels)
                    };
                    let (jw, jh, rgba_j) =
                        match (jf > 1).then(|| Shrink::new_within(jw, jh, jf, usize::MAX)) {
                            Some(Some(mut shrink)) => {
                                for row in rgba.chunks_exact(jw as usize * 4) {
                                    shrink.push_row(row);
                                }
                                (jw.div_ceil(jf), jh.div_ceil(jf), shrink.finish())
                            }
                            Some(None) => return None,
                            None => (jw, jh, rgba),
                        };
                    rgba = rgba_j;
                    if jw != ow || jh != oh {
                        return Some((rgba, jw, jh));
                    }
                }
            }
            _ => {
                let ncomp = if is_mask { 1 } else { cs.components().max(1) };
                let row_bytes = ((w as usize) * ncomp * (bpc as usize)).div_ceil(8);
                // A picture compressed with Flate alone and without a
                // predictor is inflated a row at a time, whether shrunk or
                // not: its samples (500 MB for the picture of #1804) never
                // sit in memory beside its pixels.
                let streamed = filters.len() == 1
                    && last == b"FlateDecode"
                    && self.get(d, b"DecodeParms").is_none();
                let mut source: Box<dyn std::io::Read + '_> = if streamed {
                    Box::new(flate2::read::ZlibDecoder::new(stream.content.as_slice()))
                } else {
                    let data = if filters.is_empty() {
                        stream.content.clone()
                    } else {
                        if (row_bytes as u64) * (h as u64) > MAX_BUFFERED_BYTES {
                            self.warn(format!("image of {w} x {h} pixels too large; skipped"));
                            return None;
                        }
                        if matches!(last, b"CCITTFaxDecode" | b"CCF") {
                            match self.ccitt_samples(stream, &filters, w, h) {
                                Some(d) => d,
                                None => {
                                    self.warn("fax-compressed (CCITT) image not decoded; skipped");
                                    return None;
                                }
                            }
                        } else if last == b"JBIG2Decode" {
                            match self.jbig2_samples(stream, &filters, w, h) {
                                Some(d) => d,
                                None => {
                                    self.warn("JBIG2-compressed image not decoded; skipped");
                                    return None;
                                }
                            }
                        } else {
                            match stream.decompressed_content() {
                                Ok(d) => d,
                                Err(e) => {
                                    self.warn(format!("image data not decoded: {e}"));
                                    return None;
                                }
                            }
                        }
                    };
                    if data.len() < row_bytes * (h as usize) {
                        self.warn("image data shorter than its size; skipped");
                        return None;
                    }
                    Box::new(std::io::Cursor::new(data))
                };
                let mut row = vec![0u8; row_bytes];
                let mut px_row: Vec<u8> = Vec::with_capacity(w as usize * 4);
                let max = ((1u32 << bpc) - 1) as f32;
                // A Separation picture: the colour of each tint, 1 being
                // full ink.
                let tints: Vec<[u8; 3]> = match &cs {
                    ColorSpace::Separation(_) if bpc <= 16 => (0..=max as u32)
                        .map(|v| {
                            let t = v as f64 / max as f64;
                            let t = if inverted { 1.0 - t } else { t };
                            color_from_components(&[t], &cs).map_or([255; 3], Color::to_rgb8)
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let mut cmyk_screen = CmykScreen::default();
                for _ in 0..h {
                    if source.read_exact(&mut row).is_err() {
                        self.warn("image data shorter than its size; skipped");
                        return None;
                    }
                    px_row.clear();
                    // Plain 8-bit RGB or grey samples, the most common
                    // and the largest pictures: no conversion per sample.
                    if bpc == 8 && !is_mask && !inverted && palette.is_none() && tints.is_empty() {
                        match cs {
                            ColorSpace::Rgb => {
                                for p in row.chunks_exact(3) {
                                    px_row.extend_from_slice(&[p[0], p[1], p[2], 255]);
                                }
                                shrink.push_row(&px_row);
                                continue;
                            }
                            ColorSpace::Gray => {
                                for &g in &row {
                                    px_row.extend_from_slice(&[g, g, g, 255]);
                                }
                                shrink.push_row(&px_row);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    let mut bits = BitReader::new(&row);
                    for _ in 0..w {
                        let mut comps = [0f32; 4];
                        let mut raw0 = 0u32;
                        for (ci, c) in comps.iter_mut().enumerate().take(ncomp.min(4)) {
                            let v = bits.read(bpc);
                            if ci == 0 {
                                raw0 = v;
                            }
                            *c = v as f32 / max;
                        }
                        for _ in 4..ncomp {
                            bits.read(bpc);
                        }
                        if is_mask {
                            // 1 = masked out (transparent) unless Decode [1 0].
                            let on = (raw0 == 0) != inverted;
                            let c = gs_fill_rgb(None);
                            px_row.extend_from_slice(&[c[0], c[1], c[2], if on { 255 } else { 0 }]);
                            continue;
                        }
                        let (r, g, b) = if let Some([r, g, b]) = tints.get(raw0 as usize) {
                            (*r, *g, *b)
                        } else if let Some(pal) = &palette {
                            let i = (raw0 as usize) * 3;
                            (
                                *pal.get(i).unwrap_or(&0),
                                *pal.get(i + 1).unwrap_or(&0),
                                *pal.get(i + 2).unwrap_or(&0),
                            )
                        } else {
                            let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                            match cs {
                                ColorSpace::Rgb => (to8(comps[0]), to8(comps[1]), to8(comps[2])),
                                ColorSpace::Cmyk => {
                                    let (c, m, yy, k) = if inverted {
                                        (
                                            1.0 - comps[0],
                                            1.0 - comps[1],
                                            1.0 - comps[2],
                                            1.0 - comps[3],
                                        )
                                    } else {
                                        (comps[0], comps[1], comps[2], comps[3])
                                    };
                                    let [r, g, b] =
                                        cmyk_screen.rgb([to8(c), to8(m), to8(yy), to8(k)]);
                                    (r, g, b)
                                }
                                ColorSpace::Lab(lab) => {
                                    let u = comps.map(|v| if inverted { 1.0 - v } else { v } as f64);
                                    let [r, g, b] =
                                        lab.rgb(lab.decode_unit([u[0], u[1], u[2]])).to_rgb8();
                                    (r, g, b)
                                }
                                ColorSpace::DeviceN(_) => {
                                    let n = cs.components();
                                    let tints: Vec<f64> = comps
                                        .iter()
                                        .take(n)
                                        .map(|v| if inverted { 1.0 - *v } else { *v } as f64)
                                        .collect();
                                    let [r, g, b] = color_from_components(&tints, &cs)
                                        .map_or([255; 3], Color::to_rgb8);
                                    (r, g, b)
                                }
                                _ => {
                                    let v = if inverted { 1.0 - comps[0] } else { comps[0] };
                                    (to8(v), to8(v), to8(v))
                                }
                            }
                        };
                        px_row.extend_from_slice(&[r, g, b, 255]);
                    }
                    shrink.push_row(&px_row);
                }
                rgba = shrink.finish();
            }
        }
        if rgba.len() != (ow as usize) * (oh as usize) * 4 {
            return None;
        }
        // Soft mask: alpha from a gray image, resampled to the picture's
        // size (a large one shrunk as the picture is).
        if let Some(alpha) = alpha {
            for (px, a) in rgba.chunks_exact_mut(4).zip(alpha) {
                px[3] = a;
            }
        }
        Some((rgba, ow, oh))
    }

    /// An SMask as 8-bit alpha, resampled to `w` x `h` (nearest).
    fn decode_gray(&mut self, sm: &Stream, w: u32, h: u32) -> Option<Vec<u8>> {
        let was = std::mem::replace(&mut self.in_mask, true);
        let decoded = self.decode_pixels(sm);
        self.in_mask = was;
        let (px, sw, sh) = decoded?;
        let mut out = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            let sy = (y as u64 * sh as u64 / h as u64) as usize;
            for x in 0..w {
                let sx = (x as u64 * sw as u64 / w as u64) as usize;
                let p = px.get((sy * sw as usize + sx) * 4).copied().unwrap_or(255);
                out.push(p);
            }
        }
        Some(out)
    }

    /// The RGB of each entry of an Indexed colour space's table.
    fn indexed_palette(&mut self, cs: &Object) -> Option<Vec<u8>> {
        let ColorSpace::Indexed(table) = self.color_space_object(cs, 0) else {
            return None;
        };
        let n = table.base.components().max(1);
        let mut pal = Vec::with_capacity(table.lookup.len() / n * 3);
        for e in table.lookup.chunks_exact(n).take(table.hival + 1) {
            let comps: Vec<f64> = e.iter().map(|b| *b as f64 / 255.0).collect();
            let c = color_from_components(&comps, &table.base).unwrap_or(Color::BLACK);
            pal.extend_from_slice(&c.to_rgb8());
        }
        Some(pal)
    }

    // ----- shadings and patterns --------------------------------------------

    /// The fill a pattern resource gives: a fountain for a shading
    /// pattern, a vector pattern of the tile's shapes for a tiling
    /// pattern. `depth` is the nesting of the content stream asking, as
    /// [`Self::run_content`] counts it: a tile is content too, and one
    /// that paints with its own pattern (a damaged or hostile file) would
    /// otherwise go round without end.
    fn pattern_fill(
        &mut self,
        resources: &Dictionary,
        name: &[u8],
        gs: &GState,
        depth: usize,
    ) -> Option<Fill> {
        let pat = self
            .get(resources, b"Pattern")
            .and_then(|o| self.dict_of(o))
            .and_then(|d| d.get(name).ok())
            .cloned()?;
        let pd = self.dict_of(&pat)?.clone();
        let ptype = self
            .get(&pd, b"PatternType")
            .and_then(Self::num)
            .unwrap_or(2.0) as i64;
        let matrix = self
            .get(&pd, b"Matrix")
            .and_then(|o| self.matrix_of(o))
            .unwrap_or(Affine::IDENTITY);
        if ptype == 2 {
            if let Some(mesh) = pd
                .get(b"Shading")
                .ok()
                .cloned()
                .and_then(|o| self.lattice_mesh(&o, gs.pattern_ctm * matrix))
            {
                return Some(Fill::Mesh(mesh));
            }
            let sh = self
                .get(&pd, b"Shading")
                .and_then(|o| self.dict_of(o))
                .cloned()?;
            return self
                .shading_fill(&sh, gs.pattern_ctm * matrix)
                .map(Fill::Fountain);
        }
        // Tiling pattern: the tile content is rendered into a vector
        // pattern fill when it is small enough, else its average colour.
        if let Object::Stream(tile) = self.deref(&pat).clone() {
            if depth >= MAX_FORM_DEPTH {
                self.warn("pattern tiles nested too deep; the pattern was left out");
                return None;
            }
            let bbox = self
                .get(&tile.dict, b"BBox")
                .and_then(|o| self.rect_of(o))?;
            let xstep = self
                .get(&tile.dict, b"XStep")
                .and_then(Self::num)
                .unwrap_or(bbox.width());
            let ystep = self
                .get(&tile.dict, b"YStep")
                .and_then(Self::num)
                .unwrap_or(bbox.height());
            // The tile's content is collected apart from the page's, with
            // the page's open clip frame set aside and taken up again after.
            let saved_open = self.open.take();
            let saved = std::mem::take(&mut self.shapes);
            // Pattern space to the page: the pattern's matrix from the
            // CTM its content stream started with, not the CTM of the
            // moment (a fill chosen after a `cm` that scales the text
            // would otherwise blow the tiles up by that scale).
            let m = gs.pattern_ctm * matrix;
            let [a, b, c, d, _, _] = m.as_coeffs();
            // Tiles that stay upright (flipped or not) are drawn in their
            // own mm with Y up, from the corner of the box nearest the
            // origin, and placed where that corner falls on the page;
            // turned ones keep the scale only.
            let upright = b.abs() < 1e-9 && c.abs() < 1e-9;
            let (sx, sy) = if upright {
                (a, d)
            } else {
                let s = Self::scale_of(m);
                (s, s)
            };
            let corner = Point::new(
                if sx < 0.0 { bbox.x1 } else { bbox.x0 },
                if sy < 0.0 { bbox.y1 } else { bbox.y0 },
            );
            let mut inner = GState {
                ctm: Affine::scale_non_uniform(sx, sy) * Affine::translate((-corner.x, -corner.y)),
                ..GState::default()
            };
            // The tile stream's `Matrix` is the pattern's, taken in `m`
            // above: drawing the tile as a form must not apply it again,
            // or a pattern placed away from the origin draws its content
            // outside its own tile and fills with nothing (#4632).
            let mut tile = tile.clone();
            tile.dict.remove(b"Matrix");
            let before = self.ops;
            self.draw_form(&tile, &mut inner, depth + 1);
            self.ops = before + 1;
            self.close_frame();
            let shapes = std::mem::replace(&mut self.shapes, saved);
            self.open = saved_open;
            if shapes.is_empty() {
                return None;
            }
            let tile_size = Size::new(
                (xstep * sx).abs().max(tracedraw_core::Pattern::MIN_TILE_MM),
                (ystep * sy).abs().max(tracedraw_core::Pattern::MIN_TILE_MM),
            );
            let at = m * corner;
            let placement = tracedraw_core::style::PatternPlacement {
                offset_x: if upright { at.x } else { 0.0 },
                offset_y: if upright { at.y } else { 0.0 },
                ..Default::default()
            };
            return Some(Fill::Pattern(tracedraw_core::Pattern::Vector {
                shapes,
                tile: tile_size,
                placement,
            }));
        }
        None
    }

    fn paint_shading(&mut self, resources: &Dictionary, name: &[u8], gs: &GState) {
        let Some(sh) = self
            .get(resources, b"Shading")
            .and_then(|o| self.dict_of(o))
            .and_then(|d| self.get(d, name))
            .and_then(|o| self.dict_of(o))
            .cloned()
        else {
            return;
        };
        // `sh` paints the whole clip region.
        let area = match &gs.clip {
            _ if gs.text_clip.is_some() => BezPath::new(),
            Some(c) => c.path.clone(),
            None => {
                self.warn("shading without a clip painted over the page");
                gs.ctm * Rect::new(-10_000.0, -10_000.0, 20_000.0, 20_000.0).to_path(0.01)
            }
        };
        // A lattice of vertices with their colours: a mesh fill over the
        // clip region (#6896).
        let lattice = self
            .get(resources, b"Shading")
            .and_then(|o| self.dict_of(o))
            .and_then(|d| d.get(name).ok())
            .cloned()
            .and_then(|o| self.lattice_mesh(&o, gs.ctm));
        if let Some(mesh) = lattice.filter(|_| gs.text_clip.is_none()) {
            let mut shape = self.new_shape(ShapeKind::Path {
                path: area,
                closed: true,
            });
            shape.fill = Fill::Mesh(mesh);
            shape.stroke = None;
            shape.opacity = gs.fill_alpha;
            masked(&mut shape, &gs.soft_mask, gs.blend);
            self.push_free(shape);
            return;
        }
        self.shading_frame = None;
        let Some(f) = self.shading_fill(&sh, gs.ctm) else {
            return;
        };
        let frame = self.shading_frame.take();
        // Painted through text drawn as a clip: the letters filled with
        // the shading, as text that stays text, instead of a box as big
        // as the clip around them (or as the page's surroundings without
        // one: a 10 m square behind a 50 mm label, #5580).
        if let Some(texts) = gs.text_clip.clone() {
            for t in texts.iter() {
                let mut shape = t.clone();
                shape.id = ShapeId(self.ids.shape().0);
                if let Some(w) = self.line_widths.get(&t.id).copied() {
                    self.line_widths.insert(shape.id, w);
                }
                if let Some(xs) = self.char_xs.get(&t.id).cloned() {
                    self.char_xs.insert(shape.id, xs);
                }
                shape.fill = Fill::Fountain(f.clone());
                shape.stroke = None;
                shape.opacity = gs.fill_alpha;
                masked(&mut shape, &gs.soft_mask, gs.blend);
                self.push(shape, &gs.clip);
            }
            return;
        }
        let mut shape = self.new_shape(ShapeKind::Path {
            path: area,
            closed: true,
        });
        shape.fill = crate::place_fountain(Fill::Fountain(f), frame, shape.bounds());
        shape.stroke = None;
        shape.opacity = gs.fill_alpha;
        masked(&mut shape, &gs.soft_mask, gs.blend);
        self.push_free(shape);
    }

    /// A lattice-form Gouraud shading (type 5) as a mesh fill: its
    /// vertices, row by row, are the mesh's nodes with their colours,
    /// placed on the page by `m` (#6896: it came in flat grey). `None`
    /// for other shadings or data that does not make a grid.
    fn lattice_mesh(&mut self, sh: &Object, m: Affine) -> Option<tracedraw_core::style::Mesh> {
        use tracedraw_core::style::{Mesh, MeshNode};
        let Object::Stream(stream) = self.deref(sh).clone() else {
            return None;
        };
        let d = &stream.dict;
        let int = |s: &Self, k: &[u8]| s.get(d, k).and_then(Self::num).map(|v| v as i64);
        if int(self, b"ShadingType")? != 5 {
            return None;
        }
        let bpc = int(self, b"BitsPerCoordinate")?;
        let bpcomp = int(self, b"BitsPerComponent")?;
        let per_row = int(self, b"VerticesPerRow")?;
        if !(1..=32).contains(&bpc) || !(1..=16).contains(&bpcomp) || per_row < 2 {
            return None;
        }
        let cs = d
            .get(b"ColorSpace")
            .ok()
            .cloned()
            .map(|o| self.color_space_object(&o, 0))
            .unwrap_or(ColorSpace::Rgb);
        let func = d.get(b"Function").ok().cloned();
        let ncomp = if func.is_some() { 1 } else { cs.components() };
        if ncomp == 0 {
            return None;
        }
        let decode = self.get(d, b"Decode").map(|o| self.nums(o)).unwrap_or_default();
        if decode.len() < 4 + 2 * ncomp {
            return None;
        }
        let data = stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone());
        // Big-endian bits, one vertex after the other.
        let mut bit = 0usize;
        let mut read = |n: i64| -> Option<f64> {
            let mut v: u64 = 0;
            for _ in 0..n {
                let byte = *data.get(bit / 8)?;
                v = (v << 1) | u64::from((byte >> (7 - bit % 8)) & 1);
                bit += 1;
            }
            Some(v as f64)
        };
        let scale = |raw: f64, bits: i64, lo: f64, hi: f64| {
            lo + raw * (hi - lo) / ((1u64 << bits) - 1) as f64
        };
        let mut verts: Vec<(Point, Vec<f64>)> = Vec::new();
        while let (Some(x), Some(y)) = (read(bpc), read(bpc)) {
            let mut c = Vec::with_capacity(ncomp);
            for i in 0..ncomp {
                let Some(r) = read(bpcomp) else {
                    break;
                };
                c.push(scale(r, bpcomp, decode[4 + 2 * i], decode[5 + 2 * i]));
            }
            if c.len() < ncomp {
                break;
            }
            let p = Point::new(
                scale(x, bpc, decode[0], decode[1]),
                scale(y, bpc, decode[2], decode[3]),
            );
            verts.push((p, c));
            if verts.len() > 1_000_000 {
                return None;
            }
        }
        let per_row = per_row as usize;
        let rows = verts.len() / per_row;
        if rows < 2 {
            return None;
        }
        let mut nodes = Vec::with_capacity(rows * per_row);
        for (p, c) in verts.into_iter().take(rows * per_row) {
            let comps = match &func {
                Some(f) => self.eval_function(f, c[0], 0),
                None => c,
            };
            let color = color_from_components(&comps, &cs).unwrap_or(Color::Gray { v: 0.5 });
            nodes.push(MeshNode::new(m * p, color));
        }
        Some(Mesh {
            rows: (rows - 1) as u32,
            cols: (per_row - 1) as u32,
            nodes,
            smooth: false,
        })
    }

    /// Axial and radial shadings as fountain fills; other types take the
    /// shading's background or first colour.
    fn shading_fill(&mut self, sh: &Dictionary, m: Affine) -> Option<Fountain> {
        let stype = self
            .get(sh, b"ShadingType")
            .and_then(Self::num)
            .unwrap_or(2.0) as i64;
        let cs = sh.get(b"ColorSpace").ok().cloned();
        let cs = cs
            .as_ref()
            .map(|o| self.color_space_object(o, 0))
            .unwrap_or(ColorSpace::Rgb);
        if stype == 1 {
            if let Some(f) = self.function_shading(sh, m, &cs) {
                return Some(f);
            }
        }
        let func = sh.get(b"Function").ok().cloned();
        let stops = match &func {
            Some(f) => self.sample_function(f, &cs),
            None => Vec::new(),
        };
        let stops = if stops.len() >= 2 {
            stops
        } else {
            let c = stops
                .first()
                .map(|s| s.color)
                .unwrap_or(Color::Gray { v: 0.5 });
            vec![Stop::new(0.0, c), Stop::new(1.0, c)]
        };
        let coords = self
            .get(sh, b"Coords")
            .map(|o| self.nums(o))
            .unwrap_or_default();
        let (kind, angle) = match (stype, coords.len()) {
            (2, 4) => {
                let (p0, p1) = (
                    Point::new(coords[0], coords[1]),
                    Point::new(coords[2], coords[3]),
                );
                let a = m * p0;
                let b = m * p1;
                let d = b - a;
                // The bands run square to the line in the shading's own
                // space.
                let across = p0 + Vec2::new(-(p1.y - p0.y), p1.x - p0.x);
                self.shading_frame = Some([a, b, m * across]);
                (FountainKind::Linear, d.y.atan2(d.x).to_degrees())
            }
            (3, 6) => {
                // The outer circle: its centre and its radius both ways.
                let (c, r) = (Point::new(coords[3], coords[4]), coords[5]);
                if r > 0.0 {
                    self.shading_frame = Some([
                        m * c,
                        m * (c + Vec2::new(r, 0.0)),
                        m * (c + Vec2::new(0.0, r)),
                    ]);
                }
                (FountainKind::Radial, 0.0)
            }
            (4..=7, _) => {
                self.warn("mesh shading approximated by a linear fountain");
                (FountainKind::Linear, 0.0)
            }
            _ => (FountainKind::Linear, 0.0),
        };
        Some(Fountain {
            kind,
            stops,
            angle,
            offset: Point::ZERO,
            edge_pad: 0.0,
            ..Default::default()
        })
    }

    /// A function-based shading (type 1) whose PostScript calculator
    /// function varies along the first coordinate only, or with the
    /// distance from the origin only: a linear or a radial fountain over
    /// the shading's domain, its colours sampled from the function. This
    /// is how a browser prints a gradient that repeats or reflects
    /// (CSS repeating gradients, SVG spread methods); its two inputs were
    /// read as one, and the gradient came in black to white.
    fn function_shading(&mut self, sh: &Dictionary, m: Affine, cs: &ColorSpace) -> Option<Fountain> {
        let func = sh.get(b"Function").ok().cloned()?;
        let obj = self.deref(&func).clone();
        let Object::Stream(stream) = &obj else {
            return None;
        };
        let fd = stream.dict.clone();
        if self.get(&fd, b"FunctionType").and_then(Self::num)? as i64 != 4 {
            return None;
        }
        let data = stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone());
        let range = self
            .get(&fd, b"Range")
            .map(|o| self.nums(o))
            .unwrap_or_default();
        let domain = self
            .get(sh, b"Domain")
            .map(|o| self.nums(o))
            .unwrap_or_else(|| vec![0.0, 1.0, 0.0, 1.0]);
        let [x0, x1, y0, y1] = domain.get(..4)? else {
            return None;
        };
        let (x0, x1, y0, y1) = (*x0, *x1, *y0, *y1);
        if !(x1 > x0 && y1 > y0) {
            return None;
        }
        let m = m * self
            .get(sh, b"Matrix")
            .and_then(|o| self.matrix_of(o))
            .unwrap_or(Affine::IDENTITY);
        let colour = |x: f64, y: f64| {
            crate::pdf_calc::eval(&data, &[x, y], &range)
                .and_then(|c| color_from_components(&c, cs))
        };
        let near = |a: Color, b: Color| {
            let (a, b) = (a.to_rgb8(), b.to_rgb8());
            a.iter().zip(b).all(|(p, q)| (i32::from(*p) - i32::from(q)).abs() <= 3)
        };
        // Which way the colours run: across the first coordinate alone,
        // or out from the origin alone.
        let (mut along_x, mut radial) = (true, true);
        let n = 12;
        for i in 0..=n {
            for j in 0..=n {
                let x = x0 + (x1 - x0) * f64::from(i) / f64::from(n);
                let y = y0 + (y1 - y0) * f64::from(j) / f64::from(n);
                let c = colour(x, y)?;
                along_x &= near(c, colour(x, y0)?);
                radial &= near(c, colour(x.hypot(y), 0.0)?);
            }
        }
        // The colours along the run, every step kept where it bends.
        let sample = |from: f64, to: f64, at: &dyn Fn(f64) -> Option<Color>| {
            let k = 512;
            let mut all = Vec::with_capacity(k + 1);
            for i in 0..=k {
                let t = i as f64 / k as f64;
                all.push(Stop::new(t, at(from + (to - from) * t)?));
            }
            Some(fewer_stops(all))
        };
        let (kind, stops, frame) = if along_x {
            let yc = (y0 + y1) / 2.0;
            let stops = sample(x0, x1, &|x| colour(x, yc))?;
            let (p0, p1) = (Point::new(x0, yc), Point::new(x1, yc));
            let across = p0 + Vec2::new(0.0, x1 - x0);
            (FountainKind::Linear, stops, [m * p0, m * p1, m * across])
        } else if radial {
            let r = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                .iter()
                .map(|(x, y)| x.hypot(*y))
                .fold(0.0, f64::max);
            let stops = sample(0.0, r, &|d| colour(d, 0.0))?;
            let c = Point::ZERO;
            (
                FountainKind::Radial,
                stops,
                [m * c, m * Point::new(r, 0.0), m * Point::new(0.0, r)],
            )
        } else {
            return None;
        };
        if stops.len() < 2 {
            return None;
        }
        let d = frame[1] - frame[0];
        self.shading_frame = Some(frame);
        Some(Fountain {
            kind,
            stops,
            angle: if kind == FountainKind::Linear {
                d.y.atan2(d.x).to_degrees()
            } else {
                0.0
            },
            offset: Point::ZERO,
            edge_pad: 0.0,
            ..Default::default()
        })
    }

    /// Sample a shading function into colour stops.
    fn sample_function(&mut self, f: &Object, cs: &ColorSpace) -> Vec<Stop> {
        let mut stops = Vec::new();
        let obj = self.deref(f).clone();
        // An array of functions, one per component.
        if let Object::Array(parts) = &obj {
            let fs: Vec<Object> = parts.iter().map(|p| self.deref(p).clone()).collect();
            for i in 0..=8 {
                let t = i as f64 / 8.0;
                let comps: Vec<f64> = fs
                    .iter()
                    .map(|p| self.eval_function(p, t, 0).first().copied().unwrap_or(0.0))
                    .collect();
                if let Some(c) = color_from_components(&comps, cs) {
                    stops.push(Stop::new(t, c));
                }
            }
            return dedup_stops(stops);
        }
        let Some(fd) = self.dict_of(&obj) else {
            return stops;
        };
        let ftype = self
            .get(fd, b"FunctionType")
            .and_then(Self::num)
            .unwrap_or(2.0) as i64;
        if ftype == 2 {
            let c0 = self
                .get(fd, b"C0")
                .map(|o| self.nums(o))
                .unwrap_or_else(|| vec![0.0]);
            let c1 = self
                .get(fd, b"C1")
                .map(|o| self.nums(o))
                .unwrap_or_else(|| vec![1.0]);
            let n = self.get(fd, b"N").and_then(Self::num).unwrap_or(1.0);
            if (n - 1.0).abs() < 1e-9 {
                if let (Some(a), Some(b)) = (
                    color_from_components(&c0, cs),
                    color_from_components(&c1, cs),
                ) {
                    return vec![Stop::new(0.0, a), Stop::new(1.0, b)];
                }
            }
        }
        if ftype == 3 {
            // Stitching: sub-functions over Bounds; sample each boundary.
            let funcs: Vec<Object> = self
                .get(fd, b"Functions")
                .and_then(|o| o.as_array().ok())
                .map(|a| a.iter().map(|x| self.deref(x).clone()).collect())
                .unwrap_or_default();
            let bounds = self
                .get(fd, b"Bounds")
                .map(|o| self.nums(o))
                .unwrap_or_default();
            let domain = self
                .get(fd, b"Domain")
                .map(|o| self.nums(o))
                .unwrap_or_else(|| vec![0.0, 1.0]);
            let (d0, d1) = (
                domain.first().copied().unwrap_or(0.0),
                domain.get(1).copied().unwrap_or(1.0),
            );
            let mut edges = vec![d0];
            edges.extend(bounds.iter().copied());
            edges.push(d1);
            // Each part runs over its `Encode` pair: [1 0] runs it
            // backwards. Read from 0 to 1 always, a part written reversed
            // put its colours the wrong way round, so a sphere's shading
            // jumped from red to black at the part's start (#6575).
            let encode = self
                .get(fd, b"Encode")
                .map(|o| self.nums(o))
                .unwrap_or_default();
            for (i, f) in funcs.iter().enumerate() {
                let (lo, hi) = (
                    edges.get(i).copied().unwrap_or(0.0),
                    edges.get(i + 1).copied().unwrap_or(1.0),
                );
                let (e0, e1) = (
                    encode.get(i * 2).copied().unwrap_or(0.0),
                    encode.get(i * 2 + 1).copied().unwrap_or(1.0),
                );
                // A part that curves (an exponent other than 1) is
                // sampled along its run, not only at its ends.
                let curved = self
                    .dict_of(f)
                    .and_then(|d| self.get(d, b"N"))
                    .and_then(Self::num)
                    .is_some_and(|n| (n - 1.0).abs() > 1e-9);
                let samples = if curved { 4 } else { 1 };
                let span = (d1 - d0).abs().max(1e-9);
                for k in 0..=samples {
                    let t = k as f64 / samples as f64;
                    let sub_t = (e0 + (e1 - e0) * t).clamp(0.0, 1.0);
                    let comps = self.eval_function(f, sub_t, 1);
                    if let Some(c) = color_from_components(&comps, cs) {
                        let pos = ((lo + (hi - lo) * t) - d0) / span;
                        stops.push(Stop::new(pos.clamp(0.0, 1.0), c));
                    }
                }
            }
            return dedup_stops(stops);
        }
        // Sampled (type 0), PostScript (type 4) and non-linear type 2:
        // evaluate at a few points.
        for i in 0..=8 {
            let t = i as f64 / 8.0;
            let comps = self.eval_function(&obj, t, 0);
            if let Some(c) = color_from_components(&comps, cs) {
                stops.push(Stop::new(t, c));
            }
        }
        dedup_stops(stops)
    }

    /// Evaluate a 1-in function at `t` in 0..1 (mapped onto its domain).
    fn eval_function(&mut self, f: &Object, t: f64, depth: usize) -> Vec<f64> {
        if depth > 4 {
            return Vec::new();
        }
        let obj = self.deref(f).clone();
        let Some(fd) = self.dict_of(&obj) else {
            return Vec::new();
        };
        let domain = self
            .get(fd, b"Domain")
            .map(|o| self.nums(o))
            .unwrap_or_else(|| vec![0.0, 1.0]);
        let (d0, d1) = (
            domain.first().copied().unwrap_or(0.0),
            domain.get(1).copied().unwrap_or(1.0),
        );
        let x = d0 + (d1 - d0) * t;
        let ftype = self
            .get(fd, b"FunctionType")
            .and_then(Self::num)
            .unwrap_or(2.0) as i64;
        match ftype {
            2 => {
                let c0 = self
                    .get(fd, b"C0")
                    .map(|o| self.nums(o))
                    .unwrap_or_else(|| vec![0.0]);
                let c1 = self
                    .get(fd, b"C1")
                    .map(|o| self.nums(o))
                    .unwrap_or_else(|| vec![1.0]);
                let n = self.get(fd, b"N").and_then(Self::num).unwrap_or(1.0);
                let tt = if n == 1.0 { t } else { t.powf(n) };
                c0.iter()
                    .zip(c1.iter())
                    .map(|(a, b)| a + (b - a) * tt)
                    .collect()
            }
            3 => {
                let funcs: Vec<Object> = self
                    .get(fd, b"Functions")
                    .and_then(|o| o.as_array().ok())
                    .map(|a| a.iter().map(|x| self.deref(x).clone()).collect())
                    .unwrap_or_default();
                let bounds = self
                    .get(fd, b"Bounds")
                    .map(|o| self.nums(o))
                    .unwrap_or_default();
                let mut idx = 0;
                while idx < bounds.len() && x >= bounds[idx] {
                    idx += 1;
                }
                let lo = if idx == 0 { d0 } else { bounds[idx - 1] };
                let hi = if idx >= bounds.len() { d1 } else { bounds[idx] };
                let local = if (hi - lo).abs() < 1e-12 {
                    0.0
                } else {
                    (x - lo) / (hi - lo)
                };
                let encode = self
                    .get(fd, b"Encode")
                    .map(|o| self.nums(o))
                    .unwrap_or_default();
                let (e0, e1) = (
                    encode.get(idx * 2).copied().unwrap_or(0.0),
                    encode.get(idx * 2 + 1).copied().unwrap_or(1.0),
                );
                let sub_t = e0 + (e1 - e0) * local;
                match funcs.get(idx) {
                    Some(sf) => self.eval_function(sf, sub_t.clamp(0.0, 1.0), depth + 1),
                    None => Vec::new(),
                }
            }
            0 => {
                // Sampled function: nearest sample along the first input.
                let Object::Stream(s) = &obj else {
                    return Vec::new();
                };
                let data = s
                    .decompressed_content()
                    .unwrap_or_else(|_| s.content.clone());
                let size = self
                    .get(fd, b"Size")
                    .map(|o| self.nums(o))
                    .unwrap_or_default();
                let bps = self
                    .get(fd, b"BitsPerSample")
                    .and_then(Self::num)
                    .unwrap_or(8.0) as u32;
                let range = self
                    .get(fd, b"Range")
                    .map(|o| self.nums(o))
                    .unwrap_or_default();
                let nout = (range.len() / 2).max(1);
                let n0 = size.first().copied().unwrap_or(2.0).max(1.0) as usize;
                let i = ((t * (n0 as f64 - 1.0)).round() as usize).min(n0 - 1);
                let max = ((1u64 << bps.min(32)) - 1) as f64;
                let mut br = BitReader::new(&data);
                br.skip(i * nout * bps as usize);
                (0..nout)
                    .map(|k| {
                        let v = br.read(bps) as f64 / max;
                        let (r0, r1) = (
                            range.get(k * 2).copied().unwrap_or(0.0),
                            range.get(k * 2 + 1).copied().unwrap_or(1.0),
                        );
                        r0 + (r1 - r0) * v
                    })
                    .collect()
            }
            4 => {
                // A PostScript calculator program (#4283).
                let range = self
                    .get(fd, b"Range")
                    .map(|o| self.nums(o))
                    .unwrap_or_default();
                let out = match &obj {
                    Object::Stream(s) => {
                        let data = s
                            .decompressed_content()
                            .unwrap_or_else(|_| s.content.clone());
                        crate::pdf_calc::eval(&data, &[x], &range)
                    }
                    _ => None,
                };
                out.unwrap_or_else(|| {
                    self.warn("PostScript calculator function not readable; approximated");
                    vec![t]
                })
            }
            _ => vec![t],
        }
    }

    // ----- text ---------------------------------------------------------------

    fn font(&mut self, resources: &Dictionary, name: &[u8]) -> Option<std::rc::Rc<FontInfo>> {
        let fonts = self.get(resources, b"Font").and_then(|o| self.dict_of(o))?;
        let entry = fonts.get(name).ok()?;
        let key = match entry {
            Object::Reference(id) => Some(*id),
            _ => None,
        };
        if let Some(k) = key {
            if let Some(f) = self.fonts.get(&k) {
                return Some(f.clone());
            }
        }
        let fd = self.dict_of(entry)?.clone();
        let info = std::rc::Rc::new(self.font_info(&fd, key));
        if let Some(k) = key {
            self.fonts.insert(k, info.clone());
        }
        Some(info)
    }

    fn font_info(&mut self, fd: &Dictionary, key: Option<lopdf::ObjectId>) -> FontInfo {
        let subtype = self
            .get(fd, b"Subtype")
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b"")
            .to_vec();
        let base = self
            .get(fd, b"BaseFont")
            .and_then(|o| o.as_name().ok())
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_else(|| "Helvetica".into());
        let (family, mut bold, mut italic) = split_font_name(&base);
        let two_byte = subtype == b"Type0";
        // Descriptor (own or the descendant's) for flags and missing width.
        let desc_font: Dictionary = if two_byte {
            self.get(fd, b"DescendantFonts")
                .and_then(|o| o.as_array().ok())
                .and_then(|a| a.first())
                .and_then(|d| self.dict_of(d))
                .cloned()
                .unwrap_or_default()
        } else {
            fd.clone()
        };
        let descriptor = self
            .get(&desc_font, b"FontDescriptor")
            .and_then(|o| self.dict_of(o))
            .cloned();
        let mut default_width = 500.0;
        if let Some(desc) = &descriptor {
            let flags = self.get(desc, b"Flags").and_then(Self::num).unwrap_or(0.0) as i64;
            if flags & (1 << 18) != 0 {
                bold = true;
            }
            if flags & (1 << 6) != 0 {
                italic = true;
            }
            // The weight the font itself states (an embedded TrueType or
            // OpenType font's own, else the descriptor's FontWeight) goes
            // before the stem width, which some producers only estimate
            // (#4212: a regular font with /StemV 131 came out bold).
            let stated = self
                .get(desc, b"FontFile2")
                .or_else(|| self.get(desc, b"FontFile3"))
                .and_then(|o| match o {
                    Object::Stream(s) => {
                        let data = s
                            .decompressed_content()
                            .unwrap_or_else(|_| s.content.clone());
                        ttf_parser::Face::parse(&data, 0)
                            .ok()
                            .filter(|f| f.tables().os2.is_some())
                            .map(|f| f.weight().to_number())
                    }
                    _ => None,
                })
                .map(f64::from)
                .or_else(|| self.get(desc, b"FontWeight").and_then(Self::num));
            match stated {
                Some(w) => {
                    if w >= 600.0 {
                        bold = true;
                    }
                }
                None => {
                    if let Some(w) = self.get(desc, b"StemV").and_then(Self::num) {
                        if w >= 120.0 {
                            bold = true;
                        }
                    }
                }
            }
            if let Some(mw) = self.get(desc, b"MissingWidth").and_then(Self::num) {
                if mw > 0.0 {
                    default_width = mw;
                }
            }
        }
        // ToUnicode CMap.
        let to_unicode = self
            .get(fd, b"ToUnicode")
            .and_then(|o| match o {
                Object::Stream(s) => Some(s.clone()),
                _ => None,
            })
            .and_then(|s| s.decompressed_content().ok().or(Some(s.content.clone())))
            .map(|data| parse_tounicode(&data));
        // Simple-font encoding table.
        let one_byte = if two_byte {
            None
        } else {
            let builtin = descriptor
                .as_ref()
                .and_then(|d| self.type1_program_encoding(d));
            Some(self.simple_encoding(fd, &base, &subtype, builtin))
        };
        // Widths.
        let mut widths = HashMap::new();
        if two_byte {
            if let Some(dw) = self.get(&desc_font, b"DW").and_then(Self::num) {
                default_width = dw;
            } else {
                default_width = 1000.0;
            }
            if let Some(Object::Array(w)) = self.get(&desc_font, b"W").cloned() {
                let items: Vec<Object> = w.iter().map(|x| self.deref(x).clone()).collect();
                let mut i = 0;
                while i < items.len() {
                    let Some(first) = Self::num(&items[i]) else {
                        break;
                    };
                    match items.get(i + 1) {
                        Some(Object::Array(ws)) => {
                            for (k, wv) in ws.iter().enumerate() {
                                if let Some(wv) = Self::num(self.deref(wv)) {
                                    widths.insert(first as u32 + k as u32, wv);
                                }
                            }
                            i += 2;
                        }
                        Some(last) => {
                            let last = Self::num(last).unwrap_or(first);
                            let wv = items
                                .get(i + 2)
                                .and_then(Self::num)
                                .unwrap_or(default_width);
                            let (a, b) = (first as u32, (last as u32).min(first as u32 + 65535));
                            if b >= a && b - a < 65536 {
                                for c in a..=b {
                                    widths.insert(c, wv);
                                }
                            }
                            i += 3;
                        }
                        None => break,
                    }
                }
            }
        } else {
            let first = self
                .get(fd, b"FirstChar")
                .and_then(Self::num)
                .unwrap_or(0.0) as u32;
            if let Some(Object::Array(w)) = self.get(fd, b"Widths").cloned() {
                for (k, wv) in w.iter().enumerate() {
                    if let Some(wv) = Self::num(self.deref(wv)) {
                        widths.insert(first + k as u32, wv);
                    }
                }
            } else {
                // Standard 14 fonts without widths: rough metrics.
                let lower = base.to_ascii_lowercase();
                default_width = if lower.contains("courier") || lower.contains("mono") {
                    600.0
                } else {
                    520.0
                };
                for (c, w) in STANDARD_WIDTHS {
                    widths.insert(*c as u32, *w);
                }
            }
        }
        // A scrambled ToUnicode map put right (#1806).
        let mut drawn_order = false;
        let mut to_unicode = to_unicode;
        if let (Some(map), Some(key), true) = (to_unicode.as_mut(), key, two_byte) {
            let marks = map
                .keys()
                .copied()
                .filter(|c| widths.get(c).copied().unwrap_or(default_width).abs() < 150.0)
                .collect();
            drawn_order =
                self.fix_scrambled_tounicode(map, key, &desc_font, descriptor.as_ref(), &marks);
        }
        // Glyphs the map leaves out and nothing else could name (#5603).
        let holes_left = to_unicode
            .as_mut()
            .is_some_and(|m| m.remove(&HOLES_LEFT).is_some());
        let type3_matrix = if subtype == b"Type3" {
            self.get(fd, b"FontMatrix").and_then(|o| self.matrix_of(o))
        } else {
            None
        };
        let type3 = match type3_matrix {
            Some(matrix) => self.type3_glyphs(fd, matrix),
            None => None,
        };
        if subtype == b"Type3" {
            // The widths are in glyph space.
            if let Some(m) = type3_matrix {
                let s = m.as_coeffs()[0] * 1000.0;
                for w in widths.values_mut() {
                    *w *= s;
                }
                default_width *= s;
            }
        }
        let symbolic = descriptor.as_ref().is_some_and(|d| {
            let flags = self.get(d, b"Flags").and_then(Self::num).unwrap_or(0.0) as i64;
            flags & (1 << 2) != 0 && self.get(d, b"FontFile2").is_some()
        });
        // Only the identity encodings give the glyph of a code directly.
        let identity = matches!(
            self.get(fd, b"Encoding").and_then(|o| o.as_name().ok()),
            Some(b"Identity-H" | b"Identity-V")
        );
        let unmapped = (to_unicode.as_ref().is_none_or(|m| m.is_empty())
            && ((two_byte && identity)
                || (subtype == b"TrueType" && symbolic && self.get(fd, b"Encoding").is_none())))
            || (holes_left && two_byte && identity);
        let glyphs = if (self.curves || unmapped) && type3_matrix.is_none() {
            self.glyph_source(fd, &desc_font, descriptor.as_ref(), two_byte, one_byte)
        } else {
            None
        };
        FontInfo {
            family,
            bold,
            italic,
            two_byte,
            to_unicode,
            drawn_order,
            one_byte,
            widths,
            default_width,
            type3,
            glyphs,
            unmapped,
        }
    }

    /// The glyph procedures of the Type 3 font `fd`, by the codes its
    /// encoding gives their names.
    fn type3_glyphs(&self, fd: &Dictionary, matrix: Affine) -> Option<Type3Glyphs> {
        let names = self.encoding_glyph_names(fd)?;
        let procs_dict = self.get(fd, b"CharProcs").and_then(|o| self.dict_of(o))?;
        let mut procs = HashMap::new();
        for (code, name) in names.iter().enumerate() {
            let Some(name) = name else {
                continue;
            };
            let Ok(o) = procs_dict.get(name.as_bytes()) else {
                continue;
            };
            if let Object::Stream(st) = self.deref(o) {
                let data = st
                    .decompressed_content()
                    .unwrap_or_else(|_| st.content.clone());
                procs.insert(code as u32, data);
            }
        }
        if procs.is_empty() {
            return None;
        }
        let resources = self
            .get(fd, b"Resources")
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default();
        Some(Type3Glyphs {
            procs,
            resources,
            matrix,
        })
    }

    /// The outlines of the font program `descriptor` embeds, with the
    /// descendant font's `CIDToGIDMap` for a two-byte font.
    fn glyph_source(
        &self,
        font_dict: &Dictionary,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        two_byte: bool,
        encoding: Option<[Option<char>; 256]>,
    ) -> Option<crate::pdf_glyphs::GlyphSource> {
        let desc = descriptor?;
        let stream_bytes = |o: &Object| match o {
            Object::Stream(s) => s.decompressed_content().ok().or(Some(s.content.clone())),
            _ => None,
        };
        let (data, cff) = if let Some(d) = self.get(desc, b"FontFile2").and_then(stream_bytes) {
            (d, false)
        } else if let Some(Object::Stream(s)) = self.get(desc, b"FontFile3") {
            let sub = s
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                .unwrap_or(b"")
                .to_vec();
            let d = s.decompressed_content().ok().or(Some(s.content.clone()))?;
            (d, sub != b"OpenType")
        } else {
            // A Type 1 program, read as the OpenType font a Type 1 font
            // file installed here becomes (#3810).
            let d = self.get(desc, b"FontFile").and_then(stream_bytes)?;
            (tracedraw_text::type1::convert(&d, None)?, false)
        };
        let cid_to_gid = if two_byte {
            match self.get(desc_font, b"CIDToGIDMap") {
                Some(o @ Object::Stream(_)) => stream_bytes(o).map(|b| {
                    b.chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect::<Vec<u16>>()
                }),
                _ => None,
            }
        } else {
            None
        };
        let names = if two_byte {
            None
        } else {
            self.encoding_glyph_names(font_dict)
        };
        crate::pdf_glyphs::GlyphSource::new(data, cff, two_byte, cid_to_gid, encoding, names)
    }

    /// Correct a two-byte font's ToUnicode map that gives Indic glyphs
    /// the characters of other glyphs (#1806; see
    /// [`unscramble_tounicode`]). Only a map that contradicts the
    /// embedded font's own `cmap` on a glyph of an Indic letter or sign
    /// is touched. Whether it was.
    fn fix_scrambled_tounicode(
        &mut self,
        map: &mut HashMap<u32, String>,
        key: lopdf::ObjectId,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        marks: &std::collections::HashSet<u32>,
    ) -> bool {
        if let Some(fixes) = self.tounicode_fixes.get(&key) {
            map.extend(fixes.iter().map(|(k, v)| (*k, v.clone())));
            return !fixes.is_empty();
        }
        let nominal = self.nominal_indic(desc_font, descriptor, map);
        let scrambled = nominal
            .iter()
            .any(|(code, c)| map.get(code).is_some_and(|t| *t != c.to_string()));
        let fixes = if scrambled {
            let units = self.text_units(key, map, false);
            // The glyphs whose text their own outlines tell (a letter
            // with a sign, a half form, a longer short i sign).
            let shaped = self.outline_indic(desc_font, descriptor, &units, None);
            let mut fixes = unscramble_tounicode(map, &nominal, &shaped, marks, &units);
            // The same font installed here says outright what each of its
            // glyphs stands for; the map is worked out only for the
            // others.
            for (code, text) in
                self.installed_glyph_texts(map, desc_font, descriptor, &units, false)
            {
                if map.get(&code) == Some(&text) {
                    fixes.remove(&code);
                } else {
                    fixes.insert(code, text);
                }
            }
            fixes
        } else {
            self.tounicode_holes(map, key, desc_font, descriptor)
        };
        map.extend(fixes.iter().map(|(k, v)| (*k, v.clone())));
        let fixed = !fixes.is_empty();
        self.tounicode_fixes.insert(key, fixes);
        fixed
    }

    /// The text of the codes a two-byte TrueType font's ToUnicode map
    /// leaves out although the file shows them, for a font that shows
    /// Devanagari (#5603). A program that writes each word glyph by
    /// glyph gives a map from each glyph to one character, and has
    /// nothing to say for a conjunct, a half form or a longer short i
    /// sign: those glyphs came in as nothing, the words with letters
    /// missing. The glyphs' own outlines tell most of them (the map
    /// names the single letters where the font kept no `cmap`), and the
    /// same font installed here tells the conjuncts.
    fn tounicode_holes(
        &self,
        map: &HashMap<u32, String>,
        key: lopdf::ObjectId,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
    ) -> HashMap<u32, String> {
        let deva = |c: char| ('\u{0900}'..='\u{097F}').contains(&c);
        if !map.values().any(|t| t.chars().any(deva)) {
            return HashMap::new();
        }
        // Glyphs inside an `ActualText` need no characters of their own.
        let units = self.text_units(key, map, true);
        let holes: std::collections::HashSet<u32> = units
            .iter()
            .flatten()
            .copied()
            .filter(|c| !map.contains_key(c))
            .collect();
        if holes.is_empty() {
            return HashMap::new();
        }
        let mut fixes = self.outline_indic(desc_font, descriptor, &units, Some(map));
        for (code, text) in self.installed_glyph_texts(map, desc_font, descriptor, &units, true) {
            fixes.entry(code).or_insert(text);
        }
        fixes.retain(|code, _| holes.contains(code));
        // A glyph still without a text would be left out of its word:
        // the font's text is then drawn as curves, like that of a font
        // with no map at all.
        let drawn = self.outlined_codes(desc_font, descriptor, &holes);
        if drawn.iter().any(|code| !fixes.contains_key(code)) {
            fixes.insert(HOLES_LEFT, String::new());
        }
        fixes
    }

    /// The text of the codes `units` show in a two-byte TrueType font,
    /// as the font of the same name installed on the system draws it
    /// with those glyphs (see [`crate::pdf_indic`]); empty when that
    /// font is not installed or is not the embedded one.
    fn installed_glyph_texts(
        &self,
        map: &HashMap<u32, String>,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        units: &[Vec<u32>],
        renumbered: bool,
    ) -> HashMap<u32, String> {
        let mut out = HashMap::new();
        let Some(Object::Stream(s)) = descriptor.and_then(|d| self.get(d, b"FontFile2")) else {
            return out;
        };
        let Some(data) = s.decompressed_content().ok() else {
            return out;
        };
        let cid_to_gid: Option<Vec<u16>> = match self.get(desc_font, b"CIDToGIDMap") {
            Some(Object::Stream(m)) => m.decompressed_content().ok().map(|b| {
                b.chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect()
            }),
            _ => None,
        };
        let gid_of = |code: u32| match &cid_to_gid {
            Some(m) => m.get(code as usize).copied(),
            None => u16::try_from(code).ok(),
        };
        // The codes that show Devanagari, or nothing the map knows.
        let mut codes: Vec<u32> = units
            .iter()
            .flatten()
            .copied()
            .filter(|c| {
                map.get(c).is_none_or(|t| {
                    t.is_empty() || t.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c))
                })
            })
            .collect();
        codes.sort_unstable();
        codes.dedup();
        let used: Vec<u16> = codes.iter().filter_map(|c| gid_of(*c)).collect();
        // The family the embedded font names itself, then the PDF's name
        // for it without the subset's tag and the style.
        let mut families: Vec<String> = Vec::new();
        if let Ok(face) = ttf_parser::Face::parse(&data, 0) {
            for id in [
                ttf_parser::name_id::TYPOGRAPHIC_FAMILY,
                ttf_parser::name_id::FAMILY,
            ] {
                families.extend(
                    face.names()
                        .into_iter()
                        .filter(|n| n.name_id == id)
                        .filter_map(|n| n.to_string()),
                );
            }
        }
        let base = descriptor
            .and_then(|d| self.get(d, b"FontName"))
            .or_else(|| self.get(desc_font, b"BaseFont"))
            .and_then(|o| o.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned());
        if let Some(base) = base {
            // The whole family ("Lohit Devanagari", #3651), then its first
            // word as before.
            families.push(split_font_name(&base).0);
            let name = base.split_once('+').map_or(base.as_str(), |(_, n)| n);
            let name = name.split([',', '-']).next().unwrap_or(name);
            families.push(name.to_string());
        }
        families.retain(|f| !f.trim().is_empty());
        families.dedup();
        let texts = if renumbered {
            crate::pdf_indic::glyph_texts_renumbered(&data, &families, &used)
        } else {
            crate::pdf_indic::glyph_texts(&data, &families, &used)
        };
        for code in codes {
            if let Some(t) = gid_of(code).and_then(|g| texts.get(&g)) {
                out.insert(code, t.clone());
            }
        }
        out
    }

    /// Those of `codes` whose glyph in the embedded TrueType font has an
    /// outline.
    fn outlined_codes(
        &self,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        codes: &std::collections::HashSet<u32>,
    ) -> Vec<u32> {
        let Some(Object::Stream(s)) = descriptor.and_then(|d| self.get(d, b"FontFile2")) else {
            return Vec::new();
        };
        let Some(data) = s.decompressed_content().ok() else {
            return Vec::new();
        };
        let Ok(face) = ttf_parser::Face::parse(&data, 0) else {
            return Vec::new();
        };
        let cid_to_gid: Option<Vec<u16>> = match self.get(desc_font, b"CIDToGIDMap") {
            Some(Object::Stream(m)) => m.decompressed_content().ok().map(|b| {
                b.chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect()
            }),
            _ => None,
        };
        codes
            .iter()
            .copied()
            .filter(|code| {
                let gid = match &cid_to_gid {
                    Some(m) => m.get(*code as usize).copied(),
                    None => u16::try_from(*code).ok(),
                };
                gid.is_some_and(|g| face.glyph_bounding_box(ttf_parser::GlyphId(g)).is_some())
            })
            .collect()
    }

    /// The text of the codes `units` show in a two-byte TrueType font
    /// whose glyphs the font's `cmap` does not name, as far as their
    /// outlines tell (see [`crate::pdf_indic_shapes`]).
    fn outline_indic(
        &self,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        units: &[Vec<u32>],
        named: Option<&HashMap<u32, String>>,
    ) -> HashMap<u32, String> {
        let mut out = HashMap::new();
        let Some(Object::Stream(s)) = descriptor.and_then(|d| self.get(d, b"FontFile2")) else {
            return out;
        };
        let Some(data) = s.decompressed_content().ok() else {
            return out;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, 0) else {
            return out;
        };
        let cid_to_gid: Option<Vec<u16>> = match self.get(desc_font, b"CIDToGIDMap") {
            Some(Object::Stream(m)) => m.decompressed_content().ok().map(|b| {
                b.chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect()
            }),
            _ => None,
        };
        let gid_of = |code: u32| match &cid_to_gid {
            Some(m) => m.get(code as usize).copied(),
            None => u16::try_from(code).ok(),
        };
        let mut codes: Vec<u32> = units.iter().flatten().copied().collect();
        codes.sort_unstable();
        codes.dedup();
        let used: Vec<u16> = codes.iter().filter_map(|c| gid_of(*c)).collect();
        // The glyphs the file's map gives one character.
        let mut more: HashMap<u16, char> = HashMap::new();
        for (code, text) in named.into_iter().flatten() {
            let mut chars = text.chars();
            if let (Some(c), None, Some(g)) = (chars.next(), chars.next(), gid_of(*code)) {
                more.insert(g, c);
            }
        }
        let texts = crate::pdf_indic_shapes::glyph_texts_named(&face, &used, &more);
        for code in codes {
            if let Some(t) = gid_of(code).and_then(|g| texts.get(&g)) {
                out.insert(code, t.clone());
            }
        }
        out
    }

    /// The codes of a two-byte TrueType font whose glyph the font's own
    /// `cmap` gives to one Indic character (U+0900 to U+0DFF), with that
    /// character, for the codes `map` lists.
    fn nominal_indic(
        &self,
        desc_font: &Dictionary,
        descriptor: Option<&Dictionary>,
        map: &HashMap<u32, String>,
    ) -> HashMap<u32, char> {
        let mut out = HashMap::new();
        let Some(Object::Stream(s)) = descriptor.and_then(|d| self.get(d, b"FontFile2")) else {
            return out;
        };
        let Some(data) = s.decompressed_content().ok() else {
            return out;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, 0) else {
            return out;
        };
        let cid_to_gid: Option<Vec<u16>> = match self.get(desc_font, b"CIDToGIDMap") {
            Some(Object::Stream(m)) => m.decompressed_content().ok().map(|b| {
                b.chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect()
            }),
            _ => None,
        };
        // Glyph to the characters the font maps to it.
        let mut chars: HashMap<u16, Vec<char>> = HashMap::new();
        if let Some(cmap) = face.tables().cmap {
            for st in cmap.subtables {
                if !st.is_unicode() {
                    continue;
                }
                st.codepoints(|cp| {
                    if let (Some(c), Some(g)) = (char::from_u32(cp), st.glyph_index(cp)) {
                        let v = chars.entry(g.0).or_default();
                        if !v.contains(&c) {
                            v.push(c);
                        }
                    }
                });
            }
        }
        for &code in map.keys() {
            let gid = match &cid_to_gid {
                Some(m) => m.get(code as usize).copied(),
                None => u16::try_from(code).ok(),
            };
            if let Some([c]) = gid.and_then(|g| chars.get(&g)).map(Vec::as_slice) {
                if ('\u{0900}'..='\u{0DFF}').contains(c) {
                    out.insert(code, *c);
                }
            }
        }
        out
    }

    /// The codes every text-showing operator of the file shows in font
    /// `key`, page by page in drawing order: one list for each `Tj` or
    /// `TJ`, split at spaces. With `own_text` only what is shown outside
    /// marked content with an `ActualText`: the glyphs inside take that
    /// text, whatever the map says of them.
    fn text_units(
        &self,
        key: lopdf::ObjectId,
        map: &HashMap<u32, String>,
        own_text: bool,
    ) -> Vec<Vec<u32>> {
        let mut units = Vec::new();
        let mut ops = 0usize;
        for page_id in self.doc.page_iter() {
            let Ok(page) = self.doc.get_dictionary(page_id) else {
                continue;
            };
            let Some(fonts) = self
                .page_attr(page, b"Resources")
                .and_then(|o| self.dict_of(o))
                .and_then(|r| self.get(r, b"Font"))
                .and_then(|o| self.dict_of(o))
            else {
                continue;
            };
            let names: Vec<Vec<u8>> = fonts
                .iter()
                .filter(|(_, v)| matches!(v, Object::Reference(id) if *id == key))
                .map(|(k, _)| k.clone())
                .collect();
            if names.is_empty() {
                continue;
            }
            let Ok(content) = Content::decode(&self.doc.get_page_content(page_id)) else {
                continue;
            };
            let properties = self
                .page_attr(page, b"Resources")
                .and_then(|o| self.dict_of(o))
                .and_then(|r| self.get(r, b"Properties"))
                .and_then(|o| self.dict_of(o));
            let mut current = false;
            // Open marked content: whether each gives an `ActualText`.
            let mut given: Vec<bool> = Vec::new();
            for op in &content.operations {
                ops += 1;
                if ops > MAX_OPS {
                    return units;
                }
                let strings: Vec<&Vec<u8>> = match op.operator.as_str() {
                    "BMC" => {
                        given.push(false);
                        continue;
                    }
                    "BDC" => {
                        let dict = match op.operands.get(1) {
                            Some(Object::Name(n)) => properties
                                .and_then(|p| self.get(p, n))
                                .and_then(|o| self.dict_of(o)),
                            Some(o) => self.dict_of(o),
                            None => None,
                        };
                        given.push(dict.is_some_and(|d| {
                            matches!(
                                self.get(d, b"ActualText"),
                                Some(Object::String(t, _)) if !pdf_string(t).is_empty()
                            )
                        }));
                        continue;
                    }
                    "EMC" => {
                        given.pop();
                        continue;
                    }
                    "Tf" => {
                        current = op
                            .operands
                            .first()
                            .and_then(|o| o.as_name().ok())
                            .is_some_and(|n| names.iter().any(|k| k == n));
                        continue;
                    }
                    "Tj" | "'" | "\"" => match op.operands.last() {
                        Some(Object::String(s, _)) => vec![s],
                        _ => continue,
                    },
                    "TJ" => match op.operands.first() {
                        Some(Object::Array(items)) => items
                            .iter()
                            .filter_map(|o| match o {
                                Object::String(s, _) => Some(s),
                                _ => None,
                            })
                            .collect(),
                        _ => continue,
                    },
                    _ => continue,
                };
                if !current || (own_text && given.contains(&true)) {
                    continue;
                }
                let mut unit = Vec::new();
                for s in strings {
                    for c in s.chunks_exact(2) {
                        let code = u32::from(u16::from_be_bytes([c[0], c[1]]));
                        if map.get(&code).is_some_and(|t| t.trim().is_empty()) {
                            units.push(std::mem::take(&mut unit));
                        } else {
                            unit.push(code);
                        }
                    }
                }
                units.push(unit);
            }
        }
        units.retain(|u| !u.is_empty());
        units
    }

    /// The glyph names a simple font's `/Encoding` gives codes in its
    /// `Differences`, by code; `None` for a font that names no encoding
    /// (its program's own applies).
    fn encoding_glyph_names(&self, fd: &Dictionary) -> Option<Vec<Option<String>>> {
        let mut names = vec![None; 256];
        match self.get(fd, b"Encoding")? {
            Object::Name(_) => {}
            Object::Dictionary(ed) => {
                if let Some(Object::Array(diff)) = self.get(ed, b"Differences") {
                    let mut code = 0usize;
                    for item in diff {
                        match self.deref(item) {
                            Object::Integer(i) => code = (*i).max(0) as usize,
                            Object::Real(r) => code = (*r).max(0.0) as usize,
                            Object::Name(g) => {
                                if let Some(slot) = names.get_mut(code) {
                                    *slot = Some(String::from_utf8_lossy(g).into_owned());
                                }
                                code += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => return None,
        }
        Some(names)
    }

    fn simple_encoding(
        &mut self,
        fd: &Dictionary,
        base: &str,
        subtype: &[u8],
        builtin: Option<[Option<char>; 256]>,
    ) -> [Option<char>; 256] {
        let symbolic = base.contains("Symbol") || base.contains("Dingbat");
        let mut table: [Option<char>; 256] = if symbolic && subtype != b"TrueType" {
            [None; 256]
        } else {
            standard_table(STANDARD_ENCODING)
        };
        match self.get(fd, b"Encoding").cloned() {
            Some(Object::Name(n)) => {
                table = named_encoding(&n).unwrap_or(table);
            }
            Some(Object::Dictionary(ed)) => {
                if let Some(Object::Name(n)) = self.get(&ed, b"BaseEncoding") {
                    if let Some(t) = named_encoding(n) {
                        table = t;
                    }
                } else if let Some(b) = builtin {
                    // Differences from no named base start from the
                    // embedded program's own encoding (9.6.5.1).
                    table = b;
                } else if !symbolic {
                    table = standard_table(STANDARD_ENCODING);
                }
                if let Some(Object::Array(diff)) = self.get(&ed, b"Differences").cloned() {
                    let mut code = 0usize;
                    for item in diff {
                        match self.deref(&item) {
                            Object::Integer(i) => code = (*i).max(0) as usize,
                            Object::Real(r) => code = (*r).max(0.0) as usize,
                            Object::Name(g) => {
                                if code < 256 {
                                    if let Some(c) = glyph_name_to_char(g) {
                                        table[code] = Some(c);
                                    }
                                }
                                code += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {
                if let Some(b) = builtin {
                    // No encoding named: an embedded Type 1 program's codes
                    // are those of its own encoding (#3810).
                    table = b;
                } else if !symbolic {
                    table = standard_table(WIN_ANSI_ENCODING);
                }
            }
        }
        table
    }

    /// The built-in encoding of the Type 1 program a font descriptor
    /// embeds (`FontFile`), as the characters its codes stand for; `None`
    /// with no such program or one that uses the Standard encoding.
    fn type1_program_encoding(&self, desc: &Dictionary) -> Option<[Option<char>; 256]> {
        let Some(Object::Stream(s)) = self.get(desc, b"FontFile") else {
            return None;
        };
        let data = s
            .decompressed_content()
            .ok()
            .unwrap_or_else(|| s.content.clone());
        let entries = tracedraw_text::type1::own_encoding(&data)?;
        let mut table = [None; 256];
        for (code, name) in entries {
            table[usize::from(code)] = glyph_name_to_char(name.as_bytes());
        }
        Some(table)
    }

    fn show_text(
        &mut self,
        bytes: &[u8],
        gs: &mut GState,
        text_matrix: &mut Affine,
        run: &mut Option<TextRun>,
    ) {
        let Some(font) = gs.font.clone() else {
            // Text without a font: advance only.
            return;
        };
        if gs.font_size == 0.0 {
            return;
        }
        let items = font.decode(bytes);
        let invisible = gs.render_mode == 3 || gs.render_mode == 7;
        // A Type 3 font draws its glyphs itself and no installed font
        // has them. With text as curves they are drawn as they are. As
        // text they stay text, but for a string that repeats, in the same
        // place, the text another font has just shown there: that is an
        // outline or a shadow laid under the letters, which came in as a
        // second copy of the text in a stand-in font (#5685).
        let here = (gs.ctm * *text_matrix * Affine::translate((0.0, gs.rise))) * Point::ZERO;
        let shown: String = items.iter().map(|i| i.1.as_str()).collect();
        let under_a_text = font.type3.is_some()
            && self.last_shown.as_ref().is_some_and(|(at, text, size)| {
                *text == shown && !shown.trim().is_empty() && (*at - here).hypot() <= 0.05 * size
            });
        if font.type3.is_none() {
            let size = (gs.font_size
                * Self::scale_of(gs.ctm * *text_matrix))
                .abs();
            self.last_shown = Some((here, shown.clone(), size));
        }
        if let Some(t3) = font
            .type3
            .as_ref()
            .filter(|_| (self.curves || under_a_text) && self.type3_depth < 2)
        {
            if let Some(r) = run.take() {
                self.flush_run(r);
            }
            let trm = gs.ctm * *text_matrix * Affine::translate((0.0, gs.rise));
            let mut advance = 0.0;
            for (code, _, is_space) in &items {
                if !invisible {
                    if let Some(proc) = t3.procs.get(code) {
                        let mut inner = gs.clone();
                        inner.ctm = trm
                            * Affine::translate((advance, 0.0))
                            * Affine::scale_non_uniform(gs.font_size * gs.hscale, gs.font_size)
                            * t3.matrix;
                        self.type3_depth += 1;
                        self.run_content(proc, &t3.resources, &mut inner, 0);
                        self.type3_depth -= 1;
                    }
                }
                let mut tx =
                    (font.width(*code) / 1000.0 * gs.font_size + gs.char_spacing) * gs.hscale;
                if *is_space {
                    tx += gs.word_spacing * gs.hscale;
                }
                advance += tx;
            }
            *text_matrix *= Affine::translate((advance, 0.0));
            return;
        }
        // Text as curves: each glyph's outline from the embedded font, in
        // place, as one filled object per string.
        if let Some(glyphs) = font.glyphs.as_ref().filter(|_| self.curves || font.unmapped) {
            if let Some(r) = run.take() {
                self.flush_run(r);
            }
            let trm = gs.ctm * *text_matrix * Affine::translate((0.0, gs.rise));
            let mut path = BezPath::new();
            let mut advance = 0.0;
            for (code, _, is_space) in &items {
                if !invisible {
                    if let Some(g) = glyphs.outline(*code) {
                        let at = trm
                            * Affine::translate((advance, 0.0))
                            * Affine::scale_non_uniform(gs.font_size * gs.hscale, gs.font_size);
                        for el in (at * g).elements() {
                            path.push(*el);
                        }
                    }
                }
                let w0 = font.width(*code) / 1000.0;
                let mut tx = (w0 * gs.font_size + gs.char_spacing) * gs.hscale;
                if *is_space {
                    tx += gs.word_spacing * gs.hscale;
                }
                advance += tx;
            }
            *text_matrix *= Affine::translate((advance, 0.0));
            if !path.elements().is_empty() {
                // Glyph outlines fill by the nonzero rule: where letters
                // touch or overlap (script fonts, tight spacing) or a
                // letter's own contours cross, the overlap stays filled
                // rather than becoming a hole (#3525).
                let nonzero = crate::nonzero_matters(&path);
                let mut shape = self.new_shape(ShapeKind::Path { path, closed: true });
                if nonzero {
                    shape.fill_rule = tracedraw_core::shaping::FillRule::NonZero;
                }
                shape.fill = if text_filled(gs) {
                    match &gs.fill_pattern {
                        Some(p) => p.clone(),
                        None => Fill::Solid(gs.fill.unwrap_or(Color::BLACK)),
                    }
                } else {
                    Fill::None
                };
                // Filled and outlined text (bold made up for a font with
                // no bold face) keeps its outline, so it stays bold; text
                // with an outline of its own keeps that outline.
                shape.stroke = gs
                    .stroke
                    .filter(|_| fake_bold(gs))
                    .map(|c| {
                        let w = (gs.line_width * Self::scale_of(gs.ctm)).max(Stroke::HAIRLINE);
                        let mut st = Stroke::new(c, w);
                        st.join = LineJoin::Round;
                        st
                    })
                    .or_else(|| text_outline(gs));
                shape.opacity = gs.fill_alpha;
                masked(&mut shape, &gs.soft_mask, gs.blend);
                let clip = gs.clip.clone();
                self.push(shape, &clip);
            }
            return;
        }
        // The characters each glyph stands for: its own, or inside marked
        // content with an `ActualText`, that text in place of the first
        // glyph's and nothing for the others, as long as all its glyphs
        // stay in one text.
        let own_piece: String = items.iter().map(|i| i.1.as_str()).collect();
        let mut given = self.actual.as_ref().filter(|a| !a.broken).map(|a| a.shown);
        let piece = match given {
            Some(false) => self
                .actual
                .as_ref()
                .map(|a| a.text.clone())
                .unwrap_or_default(),
            Some(true) => String::new(),
            None => own_piece.clone(),
        };
        // Device matrix of the glyph origin: ctm * Tm * [1 0 0 1 0 rise].
        let trm = gs.ctm * *text_matrix * Affine::translate((0.0, gs.rise));
        let scale = Self::scale_of(trm);
        let size_pt = (gs.font_size * scale / PT_MM).abs();
        let size_pt = if size_pt.is_finite() { size_pt } else { 0.0 };
        // A second strike of glyphs the text already holds, a hair
        // aside, makes them bold and is no text of its own: kept, every
        // word was there twice, one copy on top of the other (#5603).
        if self.second_strike {
            let same = run.as_mut().filter(|r| {
                std::rc::Rc::ptr_eq(&r.font, &font) && (r.size_pt - size_pt).abs() < 1e-6
            });
            if let Some(r) = same {
                let near = 0.08 * (gs.font_size * scale).abs();
                let mut advance = 0.0;
                let mut again = !items.is_empty();
                for (code, _, is_space) in &items {
                    let at = trm * Point::new(advance, 0.0);
                    if !r
                        .spots
                        .iter()
                        .any(|(c, p)| c == code && (*p - at).hypot() <= near)
                    {
                        again = false;
                        break;
                    }
                    let mut tx =
                        (font.width(*code) / 1000.0 * gs.font_size + gs.char_spacing) * gs.hscale;
                    if *is_space {
                        tx += gs.word_spacing * gs.hscale;
                    }
                    advance += tx;
                }
                if again {
                    r.struck_twice += items.len();
                    *text_matrix *= Affine::translate((advance, 0.0));
                    return;
                }
            }
        }
        // Where this string starts along the run's baseline (text space
        // units of the run), and whether it continues the run's last
        // syllable: a vowel sign or the rest of a conjunct the producer
        // placed apart (moved down, up or back) stays in the same text,
        // with no space put in (#599).
        let along = run.as_ref().map(|r| {
            let a = r.matrix.as_coeffs();
            let here = trm.as_coeffs();
            let d = Vec2::new(here[4] - a[4], here[5] - a[5]);
            let dir = Vec2::new(a[0], a[1]);
            let len2 = dir.hypot2().max(1e-12);
            ((d.x * dir.x + d.y * dir.y) / len2, len2.sqrt())
        });
        // A consonant after a virama joins only when it touches: a word
        // may end in a virama (परिषद्, अर्थात्), and the next word or table
        // cell must not join it into a conjunct.
        let mut tight = false;
        let joins = match (run.as_ref(), along) {
            (Some(r), Some((at, len))) => {
                // The further glyphs of a word an ActualText gave stay with it.
                if given == Some(true) && !r.text.is_empty() {
                    true
                } else if continues_text(&r.text, &piece, at < r.end_x - 1e-9) {
                    tight = starts_conjunct(&r.text, &piece);
                    !tight || (!r.space_pending && (at - r.reach) * len <= 0.18 * r.size_pt * PT_MM)
                } else {
                    false
                }
            }
            _ => false,
        };
        let same_run = match run {
            Some(r) => {
                std::rc::Rc::ptr_eq(&r.font, &font)
                    && r.stroked_bold == fake_bold(gs)
                    && r.filled == text_filled(gs)
                    && r.outline == text_outline(gs)
                    && r.mask == gs.soft_mask
                    && r.blend == gs.blend
                    && (r.size_pt - size_pt).abs() < 1e-6
                    && r.fill == gs.fill
                    && r.pattern == gs.fill_pattern
                    && (same_line(&r.matrix, &trm, r.end_x, gs.font_size)
                        || (joins
                            && near_line(
                                &r.matrix,
                                &trm,
                                r.end_x,
                                gs.font_size,
                                if tight { 0.18 } else { 3.0 },
                            )))
            }
            None => false,
        };
        if !same_run {
            if let Some(mut r) = run.take() {
                // An ActualText whose glyphs go on in another text: both
                // texts keep their glyphs' own characters.
                // Only spaces shown so far, for an ActualText that starts
                // with a space or tab (a tab stop, then the word): the
                // spaces stay here and the rest of it goes to the glyphs
                // in the next text (#3177).
                if given == Some(true) {
                    if let Some(a) = self.actual.as_mut() {
                        if let Some(at) = a.at {
                            r.xs = None;
                            r.extra = None;
                            r.text.truncate(at);
                            r.text.push_str(&a.own);
                            r.typed.retain(|t| t.start < at);
                        }
                        let rest = a.text.trim_start();
                        if a.own.trim().is_empty() && !rest.is_empty() && rest.len() < a.text.len()
                        {
                            a.text = rest.to_string();
                            a.shown = false;
                            a.at = None;
                            a.own.clear();
                            given = Some(false);
                        } else {
                            a.broken = true;
                            given = None;
                        }
                    }
                }
                self.flush_run(r);
            }
            let clips = (4..=7).contains(&gs.render_mode);
            if (!invisible || clips) && size_pt > 0.0 {
                *run = Some(TextRun {
                    text: String::new(),
                    font: font.clone(),
                    size_pt,
                    matrix: trm,
                    end_x: 0.0,
                    fill: gs.fill,
                    pattern: gs.fill_pattern.clone(),
                    alpha: gs.fill_alpha,
                    clip: gs.clip.clone(),
                    space_pending: false,
                    reach: 0.0,
                    typed: Vec::new(),
                    reph_glyph: false,
                    xs: Some(Vec::new()),
                    extra: Some(Vec::new()),
                    gap_spaces: Vec::new(),
                    em: gs.font_size * gs.hscale,
                    space_w: None,
                    ink_x: None,
                    stroked_bold: fake_bold(gs),
                    filled: text_filled(gs),
                    outline: text_outline(gs),
                    mask: gs.soft_mask.clone(),
                    blend: gs.blend,
                    clips,
                    drawn: !invisible,
                    spots: Vec::new(),
                    struck_twice: 0,
                });
            }
        } else if let (Some(r), Some((new_end, len))) = (run.as_mut(), along) {
            // Continuing on the same line: a gap means a space, unless the
            // string continues the syllable or brings the space itself (a
            // justified line's wider word gap before the space glyph:
            // the words came in two spaces apart, #5679).
            let gap = (new_end - r.reach) * len;
            let em = r.size_pt * PT_MM;
            let brings_space = piece.starts_with([' ', '\t', '\u{a0}']);
            if (gap > em * 0.18 || r.space_pending)
                && !joins
                && !brings_space
                && !r.text.ends_with(' ')
            {
                r.gap_spaces.push((r.text.chars().count(), new_end - r.reach));
                r.text.push(' ');
                if let Some(xs) = r.xs.as_mut() {
                    xs.push(r.reach);
                }
            }
            r.space_pending = false;
            // A string set on by a move of its own (a browser places
            // every glyph): the move past the last glyph's end is spacing
            // after it, as a number in a `TJ` array is.
            if let Some(last) = r.extra.as_mut().and_then(|e| e.last_mut()) {
                *last += new_end - r.end_x;
            }
            r.end_x = new_end;
        }
        let mut advance = 0.0; // text space units (before Tm)
        for (code, own, is_space) in items {
            let w0 = font.width(code) / 1000.0;
            let mut tx = (w0 * gs.font_size + gs.char_spacing) * gs.hscale;
            if is_space {
                tx += gs.word_spacing * gs.hscale;
            }
            if let Some(r) = run.as_mut() {
                if r.spots.len() < MAX_SPOTS {
                    r.spots.push((code, trm * Point::new(advance, 0.0)));
                }
                // One glyph for र् with no advance is a reph, not a ra and
                // a visible virama.
                if own == "\u{0930}\u{094D}" && w0.abs() < 0.15 {
                    r.reph_glyph = true;
                }
                // The first glyph that draws something, by its own
                // character (inside an ActualText too, whose text starts
                // with the tab its space glyph stands for).
                if r.ink_x.is_none() && !own.trim().is_empty() {
                    r.ink_x = Some(r.end_x + advance);
                }
                match (given.is_some(), self.actual.as_mut()) {
                    (true, Some(a)) => {
                        if !a.shown {
                            a.shown = true;
                            a.at = Some(r.text.len());
                            let at = r.text.len();
                            r.text.push_str(&a.text);
                            if let Some(xs) = r.xs.as_mut() {
                                xs.extend(a.text.chars().map(|_| r.end_x + advance));
                            }
                            // The text stands for its glyphs as one (a
                            // ligature's letters): spacing after it all.
                            if let Some(e) = r.extra.as_mut() {
                                let n = a.text.chars().count();
                                e.extend(std::iter::repeat_n(0.0, n.saturating_sub(1)));
                                e.push(gs.char_spacing * gs.hscale);
                            }
                            r.typed.push(at..r.text.len());
                        } else if let Some(last) = r.extra.as_mut().and_then(|e| e.last_mut()) {
                            *last += gs.char_spacing * gs.hscale;
                        }
                        a.own.push_str(&own);
                    }
                    _ => {
                        r.text.push_str(&own);
                        if let Some(xs) = r.xs.as_mut() {
                            xs.extend(own.chars().map(|_| r.end_x + advance));
                        }
                        // A glyph's spacing is what the pen moves past
                        // its own width, after its last character (a
                        // ligature's first letters take none). A word
                        // spacing of the file's own is no even spacing.
                        let n = own.chars().count();
                        let one = n >= 1;
                        let worded = is_space && gs.word_spacing != 0.0;
                        let same_em = (r.em - gs.font_size * gs.hscale).abs() < 1e-9;
                        if own == " " && r.space_w.is_none() {
                            r.space_w = Some(w0 * gs.font_size * gs.hscale);
                        }
                        match r.extra.as_mut() {
                            Some(e) if one && !worded && same_em => {
                                e.extend(std::iter::repeat_n(0.0, n - 1));
                                e.push(gs.char_spacing * gs.hscale)
                            }
                            _ => r.extra = None,
                        }
                    }
                }
            } else if let Some(a) = self.actual.as_mut().filter(|_| given.is_some()) {
                a.shown = true;
                a.own.push_str(&own);
            }
            advance += tx;
        }
        if let Some(r) = run.as_mut() {
            r.end_x += advance;
            r.reach = r.reach.max(r.end_x);
        }
        *text_matrix *= Affine::translate((advance, 0.0));
    }

    fn flush_run(&mut self, mut r: TextRun) {
        if r.text.trim().is_empty() {
            return;
        }
        letter_spaced_gaps(&mut r);
        let scale = Self::scale_of(r.matrix);
        if scale <= 0.0 || !scale.is_finite() {
            return;
        }
        // Take the size out of the matrix: the span carries it in points.
        let mut transform = r.matrix * Affine::scale(1.0 / scale);
        // Upright text slanted forward by its matrix is italic made up for
        // a font with no italic face: the span says italic and the slant
        // goes, so the letters are not slanted twice (#2569).
        let mut slanted = false;
        {
            let c = transform.as_coeffs();
            let det = c[0] * c[3] - c[1] * c[2];
            if c[1].abs() < 1e-6 && c[0] > 0.0 && c[3] > 0.0 && det > 0.0 {
                let shear = c[2] / c[3];
                if (0.1..0.5).contains(&shear) {
                    slanted = true;
                    transform = Affine::new([c[0], 0.0, 0.0, c[3], c[4], c[5]]);
                }
            }
        }
        // Hindi and the other Devanagari languages: back from the order
        // the glyphs are drawn in to the order they are typed (#585).
        // Vowels drawn as two glyphs become one character again first.
        // Text an ActualText gave is in typed order already: only the
        // parts between change.
        let mut text = String::with_capacity(r.text.len());
        let mut from = 0;
        for part in r
            .typed
            .iter()
            .chain(std::iter::once(&(r.text.len()..r.text.len())))
        {
            if let Some(between) = r.text.get(from..part.start) {
                let between = devanagari_compose(between);
                // A short i sign right after the letter an ActualText
                // gave is typed after it: the text after an ActualText
                // is read with that letter before it (#3177).
                let before = text
                    .chars()
                    .last()
                    .filter(|c| deva_consonant(*c) || *c == DEVA_NUKTA);
                let ordered = match before {
                    Some(b) if between.starts_with(DEVA_SIGN_I) => {
                        let with = devanagari_typed_order(
                            &format!("{b}{between}"),
                            r.reph_glyph,
                            r.font.drawn_order,
                        );
                        with.strip_prefix(b).map(str::to_string).unwrap_or_else(|| {
                            devanagari_typed_order(&between, r.reph_glyph, r.font.drawn_order)
                        })
                    }
                    _ => devanagari_typed_order(&between, r.reph_glyph, r.font.drawn_order),
                };
                text.push_str(&ordered);
            }
            if let Some(given) = r.text.get(part.clone()) {
                text.push_str(&devanagari_compose(given));
            }
            from = part.end;
        }
        // Hebrew and Arabic: back from the order the glyphs are drawn in,
        // left to right on the page, to the order they are typed. Text an
        // ActualText gave is in typed order already.
        let (text, turned) = if r.typed.is_empty() {
            let typed = rtl_typed_order(&text);
            let turned = typed != text;
            (typed, turned)
        } else {
            (text, false)
        };
        // A text that starts with spaces or tabs (the space glyph a word
        // processor draws for a tab before a list item's words) starts at
        // its first letter, where the file draws it, without them: the
        // tab went to a tab stop of TraceDraw's and a space did not, so
        // the words of one item stood further on than the file has them
        // and those of another (an item whose tab glyph came in as a
        // space, as "डॉ." did) over the bullet before it (#3718).
        let lead = text.len() - text.trim_start_matches([' ', '\t']).len();
        // Text turned around from right to left keeps its spaces: those it
        // starts with stand on the right of its letters, not before the
        // first one drawn, and they are the gap between its words and the
        // words on its right, which a line drawn in pieces needs (#6143).
        let shift = match r.ink_x {
            Some(x) if lead > 0 && !turned && x > 0.0 && x.is_finite() => x,
            _ => 0.0,
        };
        let (text, xs) = if shift > 0.0 {
            let dropped = text[..lead].chars().count();
            let xs = r.xs.map(|xs| {
                xs.into_iter()
                    .skip(dropped)
                    .map(|x| x - shift)
                    .collect::<Vec<_>>()
            });
            let rest = text[lead..].to_string();
            let same = text == r.text;
            (rest, xs.filter(|_| same))
        } else {
            let same = text == r.text;
            (text, r.xs.filter(|_| same))
        };
        transform *= Affine::translate((shift * scale, 0.0));
        // The characters' places hold only while the text is as drawn.
        let text_chars = text.chars().count();
        let spacing = even_spacing(&text, r.extra.as_deref(), r.em, r.space_w, shift > 0.0);
        let span = TextSpan {
            bold: r.font.bold
                || r.stroked_bold
                || (r.struck_twice > 0 && r.struck_twice * 2 >= r.spots.len()),
            italic: r.font.italic || slanted,
            tracking_pct: spacing.0,
            ..TextSpan::new(text, r.font.family.clone(), r.size_pt)
        };
        let mut shape = self.new_shape(ShapeKind::Text {
            spans: vec![span],
            origin: Point::ZERO,
            frame: None,
            align: TextAlign::Left,
            para: ParagraphStyle {
                word_spacing_pct: spacing.1,
                ..ParagraphStyle::default()
            },
            on_path: None,
        });
        shape.transform = transform;
        shape.fill = match r.fill {
            _ if !r.filled => Fill::None,
            _ if r.pattern.is_some() => r.pattern.clone().unwrap_or_default(),
            Some(c) => Fill::Solid(c),
            None => Fill::Solid(Color::BLACK),
        };
        shape.stroke = r.outline;
        shape.opacity = r.alpha;
        masked(&mut shape, &r.mask, r.blend);
        self.line_widths.insert(shape.id, (r.reach - shift) * scale);
        if let Some(xs) = xs.filter(|xs| xs.len() == text_chars) {
            self.char_xs
                .insert(shape.id, xs.iter().map(|x| x * scale).collect());
        }
        if r.clips {
            self.clip_texts.push(shape.clone());
        }
        if r.drawn {
            self.push(shape, &r.clip);
        }
    }
}

/// How far kerning moves a pair of letters, as a share of the em: gaps
/// within this of each other are one spacing.
const KERN_REACH: f64 = 0.12;

/// Letters drawn one string each with an even gap between them (a
/// text with wide letter spacing) are one word: the spaces put in for
/// those gaps go, and the gaps stay as the text's spacing. A word set
/// with letter spacing a quarter of an em came in as "S p a c e d".
/// Spaces put in between words of several letters stay, even and
/// uneven alike (a justified line drawn a word at a time).
fn letter_spaced_gaps(r: &mut TextRun) {
    if r.gap_spaces.len() < 2 {
        return;
    }
    let chars: Vec<char> = r.text.chars().collect();
    let em = r.em.abs();
    let least = r.gap_spaces.iter().map(|g| g.1).fold(f64::INFINITY, f64::min);
    // Kerning moves a pair of letters closer or apart by up to about a
    // tenth of an em.
    let tol = em * KERN_REACH;
    // The gaps near the narrowest are between letters; the rest, clearly
    // wider, between words. One in between tells nothing.
    let letters: Vec<usize> = r
        .gap_spaces
        .iter()
        .filter(|g| g.1 - least <= tol)
        .map(|g| g.0)
        .collect();
    let apart = r
        .gap_spaces
        .iter()
        .all(|g| g.1 - least <= tol || g.1 - least > em * 0.18);
    // Most of what the gaps set apart single letters (a pair kerned
    // closer than the threshold may stay together): words of several
    // letters keep their spaces.
    let pieces: Vec<usize> = r
        .text
        .split(' ')
        .filter(|p| !p.is_empty())
        .map(|p| p.chars().count())
        .collect();
    let singles = pieces.iter().filter(|n| **n == 1).count();
    let single = singles * 10 >= pieces.len() * 7;
    if letters.len() < 2 || !apart || !single || least.abs() >= em {
        return;
    }
    let drop: std::collections::HashSet<usize> = letters.into_iter().collect();
    r.text = chars
        .iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, c)| *c)
        .collect();
    if let Some(xs) = r.xs.as_mut() {
        if xs.len() == chars.len() {
            *xs = xs
                .iter()
                .enumerate()
                .filter(|(i, _)| !drop.contains(i))
                .map(|(_, x)| *x)
                .collect();
        } else {
            r.xs = None;
        }
    }
    r.typed.clear();
    r.gap_spaces.clear();
}

/// The letter spacing, % of the em, and the width of its spaces, % of
/// their own (100 as drawn), of `text` whose characters each took
/// `extra` beyond their glyphs' own advance (the last's spacing leads
/// nowhere and does not count). Letters: most alike and the rest a
/// kerning pair off them, at least three to tell. Spaces: all alike,
/// wider or narrower than the letters' spacing by more than a hair, on
/// a space glyph `space_w` wide (a justified line, its word gaps
/// stretched, as browsers write it). A text written with letter
/// spacing comes in with it, where its letters came in set tight and
/// the line short (the spacing was there only as the numbers between
/// its glyphs), and a justified line comes in as wide as drawn. No
/// spacing for uneven gaps, and for a text that lost its leading spaces
/// (`trimmed`).
fn even_spacing(
    text: &str,
    extra: Option<&[f64]>,
    em: f64,
    space_w: Option<f64>,
    trimmed: bool,
) -> (f64, f64) {
    const NONE: (f64, f64) = (0.0, 100.0);
    let chars: Vec<char> = text.chars().collect();
    let Some(extra) = extra.filter(|e| e.len() == chars.len() && chars.len() >= 3 && !trimmed)
    else {
        return NONE;
    };
    if !(em.is_finite() && em.abs() > 1e-9) {
        return NONE;
    }
    let em = em.abs();
    let n = chars.len() - 1;
    let letters: Vec<f64> = (0..n).filter(|i| chars[*i] != ' ').map(|i| extra[i]).collect();
    let spaces: Vec<f64> = (0..n).filter(|i| chars[*i] == ' ').map(|i| extra[i]).collect();
    // Most gaps alike, the others a kerning pair off them: the font's
    // kerning went out in the same numbers as the spacing.
    let mut tracking = 0.0;
    let mut letter_extra = 0.0;
    if letters.len() >= 2 {
        let mut sorted = letters.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        let close = |v: f64| (v - median).abs() <= (em * 1e-3).max(median.abs() * 0.01);
        let alike = letters.iter().filter(|v| close(**v)).count();
        let kerned = letters.iter().all(|v| (v - median).abs() <= em * KERN_REACH);
        if !kerned || alike * 5 < letters.len() * 3 {
            return NONE;
        }
        if median.abs() >= em * 1e-3 {
            let mean = letters.iter().filter(|v| close(**v)).sum::<f64>() / alike as f64;
            let pct = mean / em * 100.0;
            // Wider than an em between letters is words set apart.
            if pct.abs() > 100.0 {
                return NONE;
            }
            tracking = (pct * 1000.0).round() / 1000.0;
            letter_extra = tracking / 100.0 * em;
        }
    }
    let mut words = 100.0;
    if let (Some(&first), Some(w)) = (spaces.first(), space_w.filter(|w| *w > em * 0.05)) {
        let alike = spaces.iter().all(|v| (v - first).abs() <= em * 2e-3);
        let more = first - letter_extra;
        if alike && more.abs() > em * 2e-3 {
            let pct = (w + more) / w * 100.0;
            if (0.0..=2000.0).contains(&pct) {
                words = (pct * 100.0).round() / 100.0;
            }
        }
    }
    (tracking, words)
}

/// `visual`, a line of text in the order its glyphs are drawn (left to
/// right on the page), in the order it is typed: the words of Hebrew and
/// Arabic (letters written right to left) turned around, with the Latin
/// words and the numbers among them kept as they read, as the Unicode
/// bidirectional algorithm lays typed text out (applied to the drawn
/// text, it gives it back as typed). A letter keeps the marks after it
/// (Hebrew points, Arabic vowels). Text with no such letters is left as
/// it is. A PDF draws such text so, and Hebrew came in reversed: "שלום"
/// drawn ם ו ל ש came in as "םולש".
fn rtl_typed_order(visual: &str) -> String {
    use unicode_bidi::{bidi_class, BidiClass, BidiInfo};
    let rtl = |c: char| matches!(bidi_class(c), BidiClass::R | BidiClass::AL);
    if !visual.chars().any(rtl) {
        return visual.to_string();
    }
    let info = BidiInfo::new(visual, None);
    let level_at = |i: usize| info.levels.get(i).map_or(0, |l| l.number());
    let mark = |c: char| bidi_class(c) == BidiClass::NSM;
    // A producer that draws each mark before its letter (a word
    // processor: the vowel over a word's last letter came after the space
    // on its left, and a damma went to the letter before its own, #6143):
    // a mark at the start or after a space shows it, and each letter then
    // takes the marks before it.
    let mut prev: Option<char> = None;
    let marks_first = visual.chars().any(|c| {
        let lead = mark(c) && prev.is_none_or(char::is_whitespace);
        prev = Some(c);
        lead
    });
    // Each letter with its marks, after it, at the letter's level.
    let mut clusters: Vec<(u8, String)> = Vec::new();
    if marks_first {
        let mut marks = String::new();
        for (i, c) in visual.char_indices() {
            if mark(c) {
                marks.push(c);
            } else {
                let mut cluster = c.to_string();
                cluster.push_str(&marks);
                marks.clear();
                clusters.push((level_at(i), cluster));
            }
        }
        if !marks.is_empty() {
            clusters.push((level_at(visual.len() - marks.len()), marks));
        }
    } else {
        let mut start = 0;
        for (i, c) in visual.char_indices().skip(1) {
            if !mark(c) {
                clusters.push((level_at(start), visual[start..i].to_string()));
                start = i;
            }
        }
        clusters.push((level_at(start), visual[start..].to_string()));
    }
    // From the highest level down to the lowest odd one, every run of
    // clusters at that level or higher turns around.
    let highest = clusters.iter().map(|c| c.0).max().unwrap_or(0);
    let lowest = clusters.iter().map(|c| c.0).min().unwrap_or(0);
    let lowest_odd = lowest | 1;
    let mut level = highest;
    while level >= lowest_odd && level > 0 {
        let mut i = 0;
        while i < clusters.len() {
            if clusters[i].0 >= level {
                let from = i;
                while i < clusters.len() && clusters[i].0 >= level {
                    i += 1;
                }
                clusters[from..i].reverse();
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    clusters.into_iter().map(|c| c.1).collect()
}

/// Text drawn filled and outlined (render mode 2, or 6 with clipping) with
/// an outline: how bold is made up for a font with no bold face.
fn fake_bold(gs: &GState) -> bool {
    matches!(gs.render_mode, 2 | 6)
        && gs.stroke.is_some()
        && gs.line_width > 0.0
        && gs.stroke == gs.fill
}

/// Text drawn filled: render modes 0, 2, 4 and 6 (3 and 7 draw nothing,
/// 1 and 5 only outline).
fn text_filled(gs: &GState) -> bool {
    matches!(gs.render_mode, 0 | 2 | 4 | 6)
}

/// The line end of a PDF line cap number (`J`, `/LC`).
fn pdf_cap(v: f64) -> LineCap {
    match v as i64 {
        1 => LineCap::Round,
        2 => LineCap::Square,
        _ => LineCap::Butt,
    }
}

/// The corner of a PDF line join number (`j`, `/LJ`).
fn pdf_join(v: f64) -> LineJoin {
    match v as i64 {
        1 => LineJoin::Round,
        2 => LineJoin::Bevel,
        _ => LineJoin::Miter,
    }
}

/// The outline text is drawn with: outlined only (render mode 1 or 5),
/// or filled and outlined (2 or 6) in an outline colour other than the
/// fill's, as TraceDraw writes text with an outline. Filled and outlined
/// in its fill colour is bold made up ([`fake_bold`]), not an outline.
fn text_outline(gs: &GState) -> Option<Stroke> {
    let outlined = match gs.render_mode {
        1 | 5 => true,
        2 | 6 => !fake_bold(gs),
        _ => false,
    };
    let c = gs.stroke.filter(|_| outlined)?;
    let scale = Importer::scale_of(gs.ctm);
    let mut st = Stroke::new(c, (gs.line_width * scale).max(Stroke::HAIRLINE));
    st.cap = gs.cap;
    st.join = gs.join;
    st.miter_limit = Stroke::miter_angle_from_ratio(gs.miter);
    if !gs.dash.is_empty() && st.width > 0.0 {
        st.dash = outline_dash(gs, scale, st.width);
    }
    // A gradient outline keeps its gradient, as a gradient fill does.
    if let Some(p @ Fill::Fountain(_)) = &gs.stroke_pattern {
        st.fill = Some(Box::new(p.clone()));
    }
    Some(st)
}

/// The dash pattern of `gs` for an outline `width` wide, in widths, its
/// phase folded in ([`crate::dash_from_offset`]): dashes started partway
/// along came in starting at the start of the pattern.
fn outline_dash(gs: &GState, scale: f64, width: f64) -> Vec<f64> {
    let dash: Vec<f64> = gs.dash.iter().map(|d| d * scale / width).collect();
    crate::dash_from_offset(&dash, gs.dash_phase * scale / width, gs.cap == LineCap::Butt)
}

/// Same baseline and direction, continuing after the previous advance.
/// The reach is in ems of the text (`font_size`, in text space): a PDF
/// that sets the size with the font and draws with a plain text matrix
/// gave ems of one point, so a vowel sign placed a fraction of a point
/// off the baseline, or the next syllable starting a little before the
/// sign's end, began a new text in the middle of a word (#771).
fn same_line(prev: &Affine, next: &Affine, end_x: f64, font_size: f64) -> bool {
    let a = prev.as_coeffs();
    let size = if font_size.is_finite() && font_size.abs() > 1e-9 {
        font_size.abs()
    } else {
        1.0
    };
    let em = (size * (a[0] * a[3] - a[1] * a[2]).abs().sqrt()).max(1e-9);
    // Along the baseline: anything short of a line break; across it: tiny.
    on_line(prev, next, end_x, em * 0.05, em * -0.2, em * 3.0)
}

/// Close to the end of the previous string: a sign drawn above, below or
/// back over its letter, up to an em (`em`, the font size in text space)
/// off the baseline, three back and `ahead_em` ahead.
fn near_line(prev: &Affine, next: &Affine, end_x: f64, em: f64, ahead_em: f64) -> bool {
    let a = prev.as_coeffs();
    let em = (em * (a[0] * a[3] - a[1] * a[2]).abs().sqrt()).max(1e-9);
    on_line(prev, next, end_x, em, em * -3.0, em * ahead_em)
}

/// The same direction, at most `across_max` off the baseline and from
/// `back` to `ahead` past the end of the previous string (page units).
fn on_line(
    prev: &Affine,
    next: &Affine,
    end_x: f64,
    across_max: f64,
    back: f64,
    ahead: f64,
) -> bool {
    let a = prev.as_coeffs();
    let b = next.as_coeffs();
    let dir_same = (a[0] - b[0]).abs() < 1e-6
        && (a[1] - b[1]).abs() < 1e-6
        && (a[2] - b[2]).abs() < 1e-6
        && (a[3] - b[3]).abs() < 1e-6;
    if !dir_same {
        return false;
    }
    let expected = *prev * Affine::translate((end_x, 0.0));
    let e = expected.as_coeffs();
    let d = Vec2::new(b[4] - e[4], b[5] - e[5]);
    let dir = Vec2::new(a[0], a[1]);
    let len = dir.hypot().max(1e-9);
    let along = (d.x * dir.x + d.y * dir.y) / len;
    let across = (d.x * -dir.y + d.y * dir.x).abs() / len;
    across < across_max && along > back && along < ahead
}

/// `piece` starts with a consonant joined to the virama (or zero width
/// joiner) `text` ends with.
fn starts_conjunct(text: &str, piece: &str) -> bool {
    text.chars()
        .next_back()
        .is_some_and(|p| p == DEVA_VIRAMA || p == '\u{200D}')
        && piece.chars().next().is_some_and(deva_consonant)
}

/// The string `piece` continues the syllable `text` ends with (see
/// [`joins_syllable`]). A reph glyph (र्) goes with the syllable before
/// it; the short i sign, which starts a syllable when glyphs come in
/// drawn order, continues one only when it is placed back over the
/// letter before it (`backwards`).
fn continues_text(text: &str, piece: &str, backwards: bool) -> bool {
    let (Some(prev), Some(first)) = (text.chars().next_back(), piece.chars().next()) else {
        return false;
    };
    if prev.is_whitespace() {
        return false;
    }
    if piece == "\u{0930}\u{094D}" {
        return deva_consonant(prev) || deva_mark(prev);
    }
    if first == DEVA_SIGN_I {
        return backwards && (deva_consonant(prev) || prev == DEVA_NUKTA);
    }
    joins_syllable(prev, first)
}

/// `stops` sampled closely along a run, without those that lie on the
/// straight blend between their neighbours: a sawtooth of a few cycles
/// keeps its corners and edges, not hundreds of stops.
fn fewer_stops(stops: Vec<Stop>) -> Vec<Stop> {
    let rgb = |s: &Stop| s.color.to_rgb8().map(f64::from);
    let mut out: Vec<Stop> = Vec::new();
    for (i, s) in stops.iter().enumerate() {
        let (Some(last), Some(next)) = (out.last(), stops.get(i + 1)) else {
            out.push(*s);
            continue;
        };
        let span = next.pos - last.pos;
        let t = if span > 1e-12 { (s.pos - last.pos) / span } else { 0.0 };
        let (a, b, c) = (rgb(last), rgb(next), rgb(s));
        let on_line = (0..3).all(|k| (a[k] + (b[k] - a[k]) * t - c[k]).abs() <= 2.0);
        if !on_line {
            out.push(*s);
        }
    }
    out
}

fn dedup_stops(mut stops: Vec<Stop>) -> Vec<Stop> {
    stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    stops.dedup_by(|a, b| (a.pos - b.pos).abs() < 1e-9 && a.color == b.color);
    stops
}

fn color_from_components(v: &[f64], cs: &ColorSpace) -> Option<Color> {
    // A component that is not a number (a function's 0 times infinity)
    // is no ink; `clamp` would keep it.
    let c = |i: usize| {
        let x = v.get(i).copied().unwrap_or(0.0);
        if x.is_finite() {
            x.clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    };
    match (cs, v.len()) {
        (ColorSpace::Gray, 1) => Some(Color::Gray { v: c(0) }),
        (ColorSpace::Rgb, 3) => Some(Color::Rgb {
            r: c(0),
            g: c(1),
            b: c(2),
        }),
        // L*, a*, b* as they are, not 0 to 1 (#5095).
        (ColorSpace::Lab(lab), 3) => {
            let raw = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
            Some(lab.rgb([raw(0), raw(1), raw(2)]))
        }
        (ColorSpace::Cmyk, 4) => Some(Color::Cmyk {
            c: c(0),
            m: c(1),
            y: c(2),
            k: c(3),
        }),
        // A tint: 1 is full ink.
        (ColorSpace::Separation(colorant), 1) => colorant.color(c(0)),
        (ColorSpace::DeviceN(colorants), n) if n == colorants.len() => {
            let mut ink = [0.0f32; 4];
            for (i, colorant) in colorants.iter().enumerate() {
                for (sum, x) in ink.iter_mut().zip(colorant.cmyk(c(i))) {
                    *sum += x;
                }
            }
            let [c, m, y, k] = ink.map(|x| x.clamp(0.0, 1.0));
            Some(Color::Cmyk { c, m, y, k })
        }
        (ColorSpace::Indexed(table), 1) => {
            let x = v.first().copied().unwrap_or(0.0);
            let index = if x.is_finite() {
                x.round().clamp(0.0, table.hival as f64) as usize
            } else {
                0
            };
            let n = table.base.components();
            let entry = table.lookup.get(index * n..(index + 1) * n)?;
            let comps: Vec<f64> = entry.iter().map(|b| *b as f64 / 255.0).collect();
            if let (ColorSpace::Lab(lab), [l, a, b]) = (&table.base, comps.as_slice()) {
                return Some(lab.rgb(lab.decode_unit([*l, *a, *b])));
            }
            color_from_components(&comps, &table.base)
        }
        // A function giving another number of components than its
        // device space has: read by their number.
        (ColorSpace::Rgb | ColorSpace::Cmyk, 1) => color_from_components(v, &ColorSpace::Gray),
        (ColorSpace::Gray | ColorSpace::Cmyk, 3) => color_from_components(v, &ColorSpace::Rgb),
        (ColorSpace::Gray | ColorSpace::Rgb, 4) => color_from_components(v, &ColorSpace::Cmyk),
        _ => None,
    }
}

fn gs_fill_rgb(c: Option<Color>) -> [u8; 3] {
    let c = c.unwrap_or(Color::BLACK);
    let [r, g, b] = c.to_rgb8();
    [r, g, b]
}

/// Inline image abbreviations to their full keys.
fn expand_inline_keys(d: &mut Dictionary) {
    let pairs: [(&[u8], &str); 8] = [
        (b"W", "Width"),
        (b"H", "Height"),
        (b"BPC", "BitsPerComponent"),
        (b"CS", "ColorSpace"),
        (b"F", "Filter"),
        (b"IM", "ImageMask"),
        (b"D", "Decode"),
        (b"DP", "DecodeParms"),
    ];
    for (short, long) in pairs {
        if let Ok(v) = d.get(short).cloned() {
            if !d.has(long.as_bytes()) {
                d.set(long, v);
            }
        }
    }
    // Abbreviated filter names.
    if let Ok(Object::Name(n)) = d.get(b"Filter").cloned() {
        let full = match n.as_slice() {
            b"Fl" => Some("FlateDecode"),
            b"AHx" => Some("ASCIIHexDecode"),
            b"A85" => Some("ASCII85Decode"),
            b"LZW" => Some("LZWDecode"),
            b"RL" => Some("RunLengthDecode"),
            b"CCF" => Some("CCITTFaxDecode"),
            b"DCT" => Some("DCTDecode"),
            _ => None,
        };
        if let Some(f) = full {
            d.set("Filter", Object::Name(f.as_bytes().to_vec()));
        }
    }
}

/// A picture's RGBA pixels as a PNG, written straight from them: no
/// premultiplied copy and no copy back, so a picture of 660 MB (#1835)
/// takes its PNG beside it and nothing more.
fn tracedraw_render_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    let encoded = image::codecs::png::PngEncoder::new(&mut out).write_image(
        rgba,
        w,
        h,
        image::ExtendedColorType::Rgba8,
    );
    match encoded {
        Ok(()) => out,
        Err(_) => crate::svg::encode_png(w, h, rgba),
    }
}

/// MSB-first bit reader for packed image samples.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }
    fn skip(&mut self, bits: usize) {
        self.pos += bits;
    }
    fn read(&mut self, bits: u32) -> u32 {
        let mut v = 0u32;
        for _ in 0..bits.min(32) {
            let byte = self.data.get(self.pos / 8).copied().unwrap_or(0);
            let bit = (byte >> (7 - (self.pos % 8))) & 1;
            v = (v << 1) | bit as u32;
            self.pos += 1;
        }
        v
    }
}

/// "ABCDEF+Arial-BoldItalicMT" -> ("Arial", bold, italic).
fn split_font_name(base: &str) -> (String, bool, bool) {
    let name = match base.find('+') {
        Some(6) => &base[7..],
        _ => base,
    };
    let lower = name.to_ascii_lowercase();
    let bold = lower.contains("bold")
        || lower.contains("black")
        || lower.contains("heavy")
        || lower.contains("semibold");
    // Older fonts cut the style's words short ("-ReguItal", "-BoldItal").
    let italic =
        lower.contains("italic") || lower.contains("oblique") || lower.ends_with("ital");
    // The parts after the last dashes or commas that only name a style
    // go ("-BoldItalicMT", ",Bold"). The rest is the family's own name: a
    // number tells one font of a series from the next ("Raj-01" is not
    // "Raj-02", #3554), and a word is part of the name ("Lohit-Devanagari"
    // is the family Lohit Devanagari, not Lohit, #3651).
    let mut family = name.to_string();
    while let Some(at) = family.rfind([',', '-']) {
        if !style_words_only(&family[at + 1..]) {
            break;
        }
        family.truncate(at);
    }
    // A dash before a word is a space in the family's name; one before a
    // number stays ("Raj-01").
    let family_parts: Vec<&str> = family.split('-').collect();
    let mut family = family_parts.first().copied().unwrap_or("").to_string();
    for part in &family_parts[1..] {
        let sep = if part.chars().any(|c| c.is_ascii_digit()) {
            '-'
        } else {
            ' '
        };
        family.push(sep);
        family.push_str(part);
    }
    for suffix in ["MT", "PSMT", "PS"] {
        if family.len() > suffix.len() + 2 && family.ends_with(suffix) {
            family.truncate(family.len() - suffix.len());
        }
    }
    // Camel-case base names like "TimesNewRoman" get their spaces back.
    let family = match family.as_str() {
        "TimesNewRoman" | "Times" | "TimesNewRomanPS" => "Times New Roman".to_string(),
        "ArialNarrow" => "Arial Narrow".to_string(),
        "CourierNew" | "Courier" => "Courier New".to_string(),
        "Helvetica" | "ArialMT" => "Arial".to_string(),
        "Symbol" => "Symbol".to_string(),
        "ZapfDingbats" => "Zapf Dingbats".to_string(),
        other => other.to_string(),
    };
    (family, bold, italic)
}

/// Whether what follows a font name's dash or comma only names a style, so
/// that it can go: "BoldItalicMT", "Regular" and "Regu" go; "01", "55Roman" and
/// a word of the name such as "Devanagari" stay (#3651).
fn style_words_only(tail: &str) -> bool {
    // Longer words first, so "semibold" is not read as "semi" and "bold".
    const WORDS: &str = "semibold demibold extrabold ultrabold extralight ultralight \
        semicondensed extracondensed ultracondensed semiexpanded \
        bolditalic bold italic oblique regular roman light medium black heavy thin book \
        condensed cond narrow extended expanded normal demi psmt mt ps regu ital it bd \
        semi -";
    let mut rest = tail.to_ascii_lowercase();
    rest.retain(|c| c != ',' && c != ' ');
    while !rest.is_empty() {
        match WORDS.split_whitespace().find(|w| rest.starts_with(w)) {
            Some(w) => rest.drain(..w.len()),
            // Anything else is part of the family's name.
            None => return false,
        };
    }
    true
}

/// Parse a ToUnicode CMap (bfchar and bfrange sections) into code -> text.
fn parse_tounicode(data: &[u8]) -> HashMap<u32, String> {
    let text = String::from_utf8_lossy(data);
    let mut map = HashMap::new();
    let tokens: Vec<&str> = tokenize(&text);
    let hex = |t: &str| -> Option<Vec<u8>> {
        let t = t.strip_prefix('<')?.strip_suffix('>')?;
        let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
        (0..t.len().saturating_sub(1))
            .step_by(2)
            // A damaged map can hold anything between the brackets.
            .map(|i| u8::from_str_radix(t.get(i..i + 2)?, 16).ok())
            .collect()
    };
    let code_of = |b: &[u8]| -> u32 { b.iter().fold(0u32, |a, x| (a << 8) | *x as u32) };
    let utf16 = |b: &[u8]| -> String {
        let units: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "beginbfchar" => {
                i += 1;
                while i + 1 < tokens.len() && tokens[i] != "endbfchar" {
                    if let (Some(src), Some(dst)) = (hex(tokens[i]), hex(tokens[i + 1])) {
                        map.insert(code_of(&src), utf16(&dst));
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < tokens.len() && tokens[i] != "endbfrange" {
                    let (lo, hi) = (hex(tokens[i]), hex(tokens[i + 1]));
                    if tokens[i + 2] == "[" {
                        // Explicit list of destinations.
                        let mut k = i + 3;
                        let mut code = lo.as_ref().map(|b| code_of(b)).unwrap_or(0);
                        while k < tokens.len() && tokens[k] != "]" {
                            if let Some(d) = hex(tokens[k]) {
                                map.insert(code, utf16(&d));
                            }
                            code += 1;
                            k += 1;
                        }
                        i = k + 1;
                        continue;
                    }
                    if let (Some(lo), Some(hi), Some(dst)) = (lo, hi, hex(tokens[i + 2])) {
                        let (a, b) = (code_of(&lo), code_of(&hi));
                        if b >= a && b - a < 65536 {
                            let base = utf16(&dst);
                            let mut chars: Vec<char> = base.chars().collect();
                            for c in a..=b {
                                map.insert(c, chars.iter().collect());
                                if let Some(last) = chars.last_mut() {
                                    *last = char::from_u32(*last as u32 + 1).unwrap_or(*last);
                                }
                            }
                        }
                    }
                    i += 3;
                }
            }
            _ => i += 1,
        }
    }
    map
}

fn tokenize(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'<' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            i = (i + 1).min(bytes.len());
            out.push(&text[start..i]);
        } else if c == b'[' || c == b']' {
            out.push(&text[i..i + 1]);
            i += 1;
        } else if c == b'%' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'<' | b'[' | b']')
            {
                i += 1;
            }
            out.push(&text[start..i]);
        }
    }
    out
}

/// Encoding tables: index = code, value = Unicode scalar (0 = undefined).
type EncTable = &'static [(u8, u32)];

fn standard_table(t: EncTable) -> [Option<char>; 256] {
    let mut out = [None; 256];
    for (code, u) in t {
        out[*code as usize] = char::from_u32(*u);
    }
    // ASCII printable range is shared by every Latin encoding.
    for c in 0x20u8..0x7f {
        if out[c as usize].is_none() {
            out[c as usize] = Some(c as char);
        }
    }
    out
}

fn named_encoding(n: &[u8]) -> Option<[Option<char>; 256]> {
    match n {
        b"WinAnsiEncoding" => Some(standard_table(WIN_ANSI_ENCODING)),
        b"MacRomanEncoding" => Some(standard_table(MAC_ROMAN_ENCODING)),
        b"StandardEncoding" | b"PDFDocEncoding" => Some(standard_table(STANDARD_ENCODING)),
        b"MacExpertEncoding" => Some(standard_table(STANDARD_ENCODING)),
        _ => None,
    }
}

/// Differences from ASCII in the Standard encoding (high half only).
const STANDARD_ENCODING: EncTable = &[
    (0x27, 0x2019),
    (0x60, 0x2018),
    (0xa1, 0xa1),
    (0xa2, 0xa2),
    (0xa3, 0xa3),
    (0xa4, 0x2044),
    (0xa5, 0xa5),
    (0xa6, 0x192),
    (0xa7, 0xa7),
    (0xa8, 0xa4),
    (0xa9, 0x27),
    (0xaa, 0x201c),
    (0xab, 0xab),
    (0xac, 0x2039),
    (0xad, 0x203a),
    (0xae, 0xfb01),
    (0xaf, 0xfb02),
    (0xb1, 0x2013),
    (0xb2, 0x2020),
    (0xb3, 0x2021),
    (0xb4, 0xb7),
    (0xb6, 0xb6),
    (0xb7, 0x2022),
    (0xb8, 0x201a),
    (0xb9, 0x201e),
    (0xba, 0x201d),
    (0xbb, 0xbb),
    (0xbc, 0x2026),
    (0xbd, 0x2030),
    (0xbf, 0xbf),
    (0xc1, 0x60),
    (0xc2, 0xb4),
    (0xc3, 0x2c6),
    (0xc4, 0x2dc),
    (0xc5, 0xaf),
    (0xc6, 0x2d8),
    (0xc7, 0x2d9),
    (0xc8, 0xa8),
    (0xca, 0x2da),
    (0xcb, 0xb8),
    (0xcd, 0x2dd),
    (0xce, 0x2db),
    (0xcf, 0x2c7),
    (0xd0, 0x2014),
    (0xe1, 0xc6),
    (0xe3, 0xaa),
    (0xe8, 0x141),
    (0xe9, 0xd8),
    (0xea, 0x152),
    (0xeb, 0xba),
    (0xf1, 0xe6),
    (0xf5, 0x131),
    (0xf8, 0x142),
    (0xf9, 0xf8),
    (0xfa, 0x153),
    (0xfb, 0xdf),
];

/// WinAnsi: Latin-1 above 0xa0 plus the 0x80..0x9f specials.
const WIN_ANSI_ENCODING: EncTable = &[
    (0x80, 0x20ac),
    (0x82, 0x201a),
    (0x83, 0x192),
    (0x84, 0x201e),
    (0x85, 0x2026),
    (0x86, 0x2020),
    (0x87, 0x2021),
    (0x88, 0x2c6),
    (0x89, 0x2030),
    (0x8a, 0x160),
    (0x8b, 0x2039),
    (0x8c, 0x152),
    (0x8e, 0x17d),
    (0x91, 0x2018),
    (0x92, 0x2019),
    (0x93, 0x201c),
    (0x94, 0x201d),
    (0x95, 0x2022),
    (0x96, 0x2013),
    (0x97, 0x2014),
    (0x98, 0x2dc),
    (0x99, 0x2122),
    (0x9a, 0x161),
    (0x9b, 0x203a),
    (0x9c, 0x153),
    (0x9e, 0x17e),
    (0x9f, 0x178),
    (0xa0, 0xa0),
    (0xa1, 0xa1),
    (0xa2, 0xa2),
    (0xa3, 0xa3),
    (0xa4, 0xa4),
    (0xa5, 0xa5),
    (0xa6, 0xa6),
    (0xa7, 0xa7),
    (0xa8, 0xa8),
    (0xa9, 0xa9),
    (0xaa, 0xaa),
    (0xab, 0xab),
    (0xac, 0xac),
    (0xad, 0xad),
    (0xae, 0xae),
    (0xaf, 0xaf),
    (0xb0, 0xb0),
    (0xb1, 0xb1),
    (0xb2, 0xb2),
    (0xb3, 0xb3),
    (0xb4, 0xb4),
    (0xb5, 0xb5),
    (0xb6, 0xb6),
    (0xb7, 0xb7),
    (0xb8, 0xb8),
    (0xb9, 0xb9),
    (0xba, 0xba),
    (0xbb, 0xbb),
    (0xbc, 0xbc),
    (0xbd, 0xbd),
    (0xbe, 0xbe),
    (0xbf, 0xbf),
    (0xc0, 0xc0),
    (0xc1, 0xc1),
    (0xc2, 0xc2),
    (0xc3, 0xc3),
    (0xc4, 0xc4),
    (0xc5, 0xc5),
    (0xc6, 0xc6),
    (0xc7, 0xc7),
    (0xc8, 0xc8),
    (0xc9, 0xc9),
    (0xca, 0xca),
    (0xcb, 0xcb),
    (0xcc, 0xcc),
    (0xcd, 0xcd),
    (0xce, 0xce),
    (0xcf, 0xcf),
    (0xd0, 0xd0),
    (0xd1, 0xd1),
    (0xd2, 0xd2),
    (0xd3, 0xd3),
    (0xd4, 0xd4),
    (0xd5, 0xd5),
    (0xd6, 0xd6),
    (0xd7, 0xd7),
    (0xd8, 0xd8),
    (0xd9, 0xd9),
    (0xda, 0xda),
    (0xdb, 0xdb),
    (0xdc, 0xdc),
    (0xdd, 0xdd),
    (0xde, 0xde),
    (0xdf, 0xdf),
    (0xe0, 0xe0),
    (0xe1, 0xe1),
    (0xe2, 0xe2),
    (0xe3, 0xe3),
    (0xe4, 0xe4),
    (0xe5, 0xe5),
    (0xe6, 0xe6),
    (0xe7, 0xe7),
    (0xe8, 0xe8),
    (0xe9, 0xe9),
    (0xea, 0xea),
    (0xeb, 0xeb),
    (0xec, 0xec),
    (0xed, 0xed),
    (0xee, 0xee),
    (0xef, 0xef),
    (0xf0, 0xf0),
    (0xf1, 0xf1),
    (0xf2, 0xf2),
    (0xf3, 0xf3),
    (0xf4, 0xf4),
    (0xf5, 0xf5),
    (0xf6, 0xf6),
    (0xf7, 0xf7),
    (0xf8, 0xf8),
    (0xf9, 0xf9),
    (0xfa, 0xfa),
    (0xfb, 0xfb),
    (0xfc, 0xfc),
    (0xfd, 0xfd),
    (0xfe, 0xfe),
    (0xff, 0xff),
];

const MAC_ROMAN_ENCODING: EncTable = &[
    (0x80, 0xc4),
    (0x81, 0xc5),
    (0x82, 0xc7),
    (0x83, 0xc9),
    (0x84, 0xd1),
    (0x85, 0xd6),
    (0x86, 0xdc),
    (0x87, 0xe1),
    (0x88, 0xe0),
    (0x89, 0xe2),
    (0x8a, 0xe4),
    (0x8b, 0xe3),
    (0x8c, 0xe5),
    (0x8d, 0xe7),
    (0x8e, 0xe9),
    (0x8f, 0xe8),
    (0x90, 0xea),
    (0x91, 0xeb),
    (0x92, 0xed),
    (0x93, 0xec),
    (0x94, 0xee),
    (0x95, 0xef),
    (0x96, 0xf1),
    (0x97, 0xf3),
    (0x98, 0xf2),
    (0x99, 0xf4),
    (0x9a, 0xf6),
    (0x9b, 0xf5),
    (0x9c, 0xfa),
    (0x9d, 0xf9),
    (0x9e, 0xfb),
    (0x9f, 0xfc),
    (0xa0, 0x2020),
    (0xa1, 0xb0),
    (0xa2, 0xa2),
    (0xa3, 0xa3),
    (0xa4, 0xa7),
    (0xa5, 0x2022),
    (0xa6, 0xb6),
    (0xa7, 0xdf),
    (0xa8, 0xae),
    (0xa9, 0xa9),
    (0xaa, 0x2122),
    (0xab, 0xb4),
    (0xac, 0xa8),
    (0xae, 0xc6),
    (0xaf, 0xd8),
    (0xb1, 0xb1),
    (0xb4, 0xa5),
    (0xb5, 0xb5),
    (0xbb, 0xaa),
    (0xbc, 0xba),
    (0xbe, 0xe6),
    (0xbf, 0xf8),
    (0xc0, 0xbf),
    (0xc1, 0xa1),
    (0xc2, 0xac),
    (0xc4, 0x192),
    (0xc7, 0xab),
    (0xc8, 0xbb),
    (0xc9, 0x2026),
    (0xca, 0xa0),
    (0xcb, 0xc0),
    (0xcc, 0xc3),
    (0xcd, 0xd5),
    (0xce, 0x152),
    (0xcf, 0x153),
    (0xd0, 0x2013),
    (0xd1, 0x2014),
    (0xd2, 0x201c),
    (0xd3, 0x201d),
    (0xd4, 0x2018),
    (0xd5, 0x2019),
    (0xd6, 0xf7),
    (0xd8, 0xff),
    (0xd9, 0x178),
    (0xda, 0x2044),
    (0xdb, 0x20ac),
    (0xdc, 0x2039),
    (0xdd, 0x203a),
    (0xde, 0xfb01),
    (0xdf, 0xfb02),
    (0xe0, 0x2021),
    (0xe1, 0xb7),
    (0xe2, 0x201a),
    (0xe3, 0x201e),
    (0xe4, 0x2030),
    (0xe5, 0xc2),
    (0xe6, 0xca),
    (0xe7, 0xc1),
    (0xe8, 0xcb),
    (0xe9, 0xc8),
    (0xea, 0xcd),
    (0xeb, 0xce),
    (0xec, 0xcf),
    (0xed, 0xcc),
    (0xee, 0xd3),
    (0xef, 0xd4),
    (0xf1, 0xd2),
    (0xf2, 0xda),
    (0xf3, 0xdb),
    (0xf4, 0xd9),
    (0xf5, 0x131),
    (0xf6, 0x2c6),
    (0xf7, 0x2dc),
    (0xf8, 0xaf),
    (0xf9, 0x2d8),
    (0xfa, 0x2d9),
    (0xfb, 0x2da),
    (0xfc, 0xb8),
    (0xfd, 0x2dd),
    (0xfe, 0x2db),
    (0xff, 0x2c7),
];

/// Helvetica widths for the standard 14 fonts without a Widths array.
const STANDARD_WIDTHS: &[(u8, f64)] = &[
    (b' ', 278.0),
    (b'!', 278.0),
    (b'"', 355.0),
    (b'#', 556.0),
    (b'$', 556.0),
    (b'%', 889.0),
    (b'&', 667.0),
    (b'\'', 191.0),
    (b'(', 333.0),
    (b')', 333.0),
    (b'*', 389.0),
    (b'+', 584.0),
    (b',', 278.0),
    (b'-', 333.0),
    (b'.', 278.0),
    (b'/', 278.0),
    (b'0', 556.0),
    (b'1', 556.0),
    (b'2', 556.0),
    (b'3', 556.0),
    (b'4', 556.0),
    (b'5', 556.0),
    (b'6', 556.0),
    (b'7', 556.0),
    (b'8', 556.0),
    (b'9', 556.0),
    (b':', 278.0),
    (b';', 278.0),
    (b'<', 584.0),
    (b'=', 584.0),
    (b'>', 584.0),
    (b'?', 556.0),
    (b'@', 1015.0),
    (b'A', 667.0),
    (b'B', 667.0),
    (b'C', 722.0),
    (b'D', 722.0),
    (b'E', 667.0),
    (b'F', 611.0),
    (b'G', 778.0),
    (b'H', 722.0),
    (b'I', 278.0),
    (b'J', 500.0),
    (b'K', 667.0),
    (b'L', 556.0),
    (b'M', 833.0),
    (b'N', 722.0),
    (b'O', 778.0),
    (b'P', 667.0),
    (b'Q', 778.0),
    (b'R', 722.0),
    (b'S', 667.0),
    (b'T', 611.0),
    (b'U', 722.0),
    (b'V', 667.0),
    (b'W', 944.0),
    (b'X', 667.0),
    (b'Y', 667.0),
    (b'Z', 611.0),
    (b'[', 278.0),
    (b'\\', 278.0),
    (b']', 278.0),
    (b'^', 469.0),
    (b'_', 556.0),
    (b'`', 333.0),
    (b'a', 556.0),
    (b'b', 556.0),
    (b'c', 500.0),
    (b'd', 556.0),
    (b'e', 556.0),
    (b'f', 278.0),
    (b'g', 556.0),
    (b'h', 556.0),
    (b'i', 222.0),
    (b'j', 222.0),
    (b'k', 500.0),
    (b'l', 222.0),
    (b'm', 833.0),
    (b'n', 556.0),
    (b'o', 556.0),
    (b'p', 556.0),
    (b'q', 556.0),
    (b'r', 333.0),
    (b's', 500.0),
    (b't', 278.0),
    (b'u', 556.0),
    (b'v', 500.0),
    (b'w', 722.0),
    (b'x', 500.0),
    (b'y', 500.0),
    (b'z', 500.0),
    (b'{', 334.0),
    (b'|', 260.0),
    (b'}', 334.0),
    (b'~', 584.0),
];

/// Glyph names of the Adobe Glyph List that matter for Latin text, plus
/// the `uniXXXX` and `uXXXX[X[X]]` forms.
fn glyph_name_to_char(name: &[u8]) -> Option<char> {
    let n = std::str::from_utf8(name).ok()?;
    if let Some(hex) = n.strip_prefix("uni") {
        if hex.len() >= 4 {
            return u32::from_str_radix(&hex[..4], 16)
                .ok()
                .and_then(char::from_u32);
        }
    }
    if let Some(hex) = n.strip_prefix('u') {
        if (4..=6).contains(&hex.len()) {
            if let Ok(v) = u32::from_str_radix(hex, 16) {
                return char::from_u32(v);
            }
        }
    }
    if n.len() == 1 {
        return n.chars().next();
    }
    // gXX / cidXX / GXX are glyph indices with no Unicode meaning.
    let table = glyph_name_table();
    table.iter().find(|(k, _)| *k == n).map(|(_, c)| *c)
}

/// The glyph names a font may give the character `c`, likeliest first:
/// its names in [`glyph_name_table`] (a letter of ASCII by itself), then
/// the `uniXXXX` form.
pub(crate) fn char_glyph_names(c: char) -> Vec<String> {
    let mut out: Vec<String> = glyph_name_table()
        .iter()
        .filter(|(_, k)| *k == c)
        .map(|(n, _)| (*n).to_string())
        .collect();
    if c.is_ascii_alphabetic() {
        out.insert(0, c.to_string());
    }
    if let Ok(v) = u16::try_from(u32::from(c)) {
        out.push(format!("uni{v:04X}"));
    }
    out
}

/// Glyph names and their characters, for [`glyph_name_to_char`].
fn glyph_name_table() -> &'static [(&'static str, char)] {
    let table: &[(&str, char)] = &[
        ("space", ' '),
        ("exclam", '!'),
        ("quotedbl", '"'),
        ("numbersign", '#'),
        ("dollar", '$'),
        ("percent", '%'),
        ("ampersand", '&'),
        ("quotesingle", '\''),
        ("parenleft", '('),
        ("parenright", ')'),
        ("asterisk", '*'),
        ("plus", '+'),
        ("comma", ','),
        ("hyphen", '-'),
        ("period", '.'),
        ("slash", '/'),
        ("zero", '0'),
        ("one", '1'),
        ("two", '2'),
        ("three", '3'),
        ("four", '4'),
        ("five", '5'),
        ("six", '6'),
        ("seven", '7'),
        ("eight", '8'),
        ("nine", '9'),
        ("colon", ':'),
        ("semicolon", ';'),
        ("less", '<'),
        ("equal", '='),
        ("greater", '>'),
        ("question", '?'),
        ("at", '@'),
        ("bracketleft", '['),
        ("backslash", '\\'),
        ("bracketright", ']'),
        ("asciicircum", '^'),
        ("underscore", '_'),
        ("grave", '`'),
        ("braceleft", '{'),
        ("bar", '|'),
        ("braceright", '}'),
        ("asciitilde", '~'),
        ("exclamdown", '\u{a1}'),
        ("cent", '\u{a2}'),
        ("sterling", '\u{a3}'),
        ("currency", '\u{a4}'),
        ("yen", '\u{a5}'),
        ("brokenbar", '\u{a6}'),
        ("section", '\u{a7}'),
        ("dieresis", '\u{a8}'),
        ("copyright", '\u{a9}'),
        ("ordfeminine", '\u{aa}'),
        ("guillemotleft", '\u{ab}'),
        ("logicalnot", '\u{ac}'),
        ("registered", '\u{ae}'),
        ("macron", '\u{af}'),
        ("degree", '\u{b0}'),
        ("plusminus", '\u{b1}'),
        ("twosuperior", '\u{b2}'),
        ("threesuperior", '\u{b3}'),
        ("acute", '\u{b4}'),
        ("mu", '\u{b5}'),
        ("paragraph", '\u{b6}'),
        ("periodcentered", '\u{b7}'),
        ("cedilla", '\u{b8}'),
        ("onesuperior", '\u{b9}'),
        ("ordmasculine", '\u{ba}'),
        ("guillemotright", '\u{bb}'),
        ("onequarter", '\u{bc}'),
        ("onehalf", '\u{bd}'),
        ("threequarters", '\u{be}'),
        ("questiondown", '\u{bf}'),
        ("Agrave", '\u{c0}'),
        ("Aacute", '\u{c1}'),
        ("Acircumflex", '\u{c2}'),
        ("Atilde", '\u{c3}'),
        ("Adieresis", '\u{c4}'),
        ("Aring", '\u{c5}'),
        ("AE", '\u{c6}'),
        ("Ccedilla", '\u{c7}'),
        ("Egrave", '\u{c8}'),
        ("Eacute", '\u{c9}'),
        ("Ecircumflex", '\u{ca}'),
        ("Edieresis", '\u{cb}'),
        ("Igrave", '\u{cc}'),
        ("Iacute", '\u{cd}'),
        ("Icircumflex", '\u{ce}'),
        ("Idieresis", '\u{cf}'),
        ("Eth", '\u{d0}'),
        ("Ntilde", '\u{d1}'),
        ("Ograve", '\u{d2}'),
        ("Oacute", '\u{d3}'),
        ("Ocircumflex", '\u{d4}'),
        ("Otilde", '\u{d5}'),
        ("Odieresis", '\u{d6}'),
        ("multiply", '\u{d7}'),
        ("Oslash", '\u{d8}'),
        ("Ugrave", '\u{d9}'),
        ("Uacute", '\u{da}'),
        ("Ucircumflex", '\u{db}'),
        ("Udieresis", '\u{dc}'),
        ("Yacute", '\u{dd}'),
        ("Thorn", '\u{de}'),
        ("germandbls", '\u{df}'),
        ("agrave", '\u{e0}'),
        ("aacute", '\u{e1}'),
        ("acircumflex", '\u{e2}'),
        ("atilde", '\u{e3}'),
        ("adieresis", '\u{e4}'),
        ("aring", '\u{e5}'),
        ("ae", '\u{e6}'),
        ("ccedilla", '\u{e7}'),
        ("egrave", '\u{e8}'),
        ("eacute", '\u{e9}'),
        ("ecircumflex", '\u{ea}'),
        ("edieresis", '\u{eb}'),
        ("igrave", '\u{ec}'),
        ("iacute", '\u{ed}'),
        ("icircumflex", '\u{ee}'),
        ("idieresis", '\u{ef}'),
        ("eth", '\u{f0}'),
        ("ntilde", '\u{f1}'),
        ("ograve", '\u{f2}'),
        ("oacute", '\u{f3}'),
        ("ocircumflex", '\u{f4}'),
        ("otilde", '\u{f5}'),
        ("odieresis", '\u{f6}'),
        ("divide", '\u{f7}'),
        ("oslash", '\u{f8}'),
        ("ugrave", '\u{f9}'),
        ("uacute", '\u{fa}'),
        ("ucircumflex", '\u{fb}'),
        ("udieresis", '\u{fc}'),
        ("yacute", '\u{fd}'),
        ("thorn", '\u{fe}'),
        ("ydieresis", '\u{ff}'),
        ("quoteleft", '\u{2018}'),
        ("quoteright", '\u{2019}'),
        ("quotedblleft", '\u{201c}'),
        ("quotedblright", '\u{201d}'),
        ("quotesinglbase", '\u{201a}'),
        ("quotedblbase", '\u{201e}'),
        ("endash", '\u{2013}'),
        ("emdash", '\u{2014}'),
        ("bullet", '\u{2022}'),
        ("ellipsis", '\u{2026}'),
        ("dagger", '\u{2020}'),
        ("daggerdbl", '\u{2021}'),
        ("perthousand", '\u{2030}'),
        ("guilsinglleft", '\u{2039}'),
        ("guilsinglright", '\u{203a}'),
        ("trademark", '\u{2122}'),
        ("Euro", '\u{20ac}'),
        ("fi", '\u{fb01}'),
        ("fl", '\u{fb02}'),
        ("OE", '\u{152}'),
        ("oe", '\u{153}'),
        ("Scaron", '\u{160}'),
        ("scaron", '\u{161}'),
        ("Zcaron", '\u{17d}'),
        ("zcaron", '\u{17e}'),
        ("Ydieresis", '\u{178}'),
        ("florin", '\u{192}'),
        ("circumflex", '\u{2c6}'),
        ("tilde", '\u{2dc}'),
        ("caron", '\u{2c7}'),
        ("breve", '\u{2d8}'),
        ("dotaccent", '\u{2d9}'),
        ("ring", '\u{2da}'),
        ("ogonek", '\u{2db}'),
        ("hungarumlaut", '\u{2dd}'),
        ("dotlessi", '\u{131}'),
        ("Lslash", '\u{141}'),
        ("lslash", '\u{142}'),
        ("minus", '\u{2212}'),
        ("fraction", '\u{2044}'),
        ("nbspace", '\u{a0}'),
        ("sfthyphen", '\u{ad}'),
        ("middot", '\u{b7}'),
        ("Ccaron", '\u{10c}'),
        ("ccaron", '\u{10d}'),
        ("Rcaron", '\u{158}'),
        ("rcaron", '\u{159}'),
        ("Ecaron", '\u{11a}'),
        ("ecaron", '\u{11b}'),
        ("Dcaron", '\u{10e}'),
        ("dcaron", '\u{10f}'),
        ("Ncaron", '\u{147}'),
        ("ncaron", '\u{148}'),
        ("Tcaron", '\u{164}'),
        ("tcaron", '\u{165}'),
        ("Uring", '\u{16e}'),
        ("uring", '\u{16f}'),
        ("Aogonek", '\u{104}'),
        ("aogonek", '\u{105}'),
        ("Eogonek", '\u{118}'),
        ("eogonek", '\u{119}'),
        ("Sacute", '\u{15a}'),
        ("sacute", '\u{15b}'),
        ("Zacute", '\u{179}'),
        ("zacute", '\u{17a}'),
        ("Zdotaccent", '\u{17b}'),
        ("zdotaccent", '\u{17c}'),
        ("Cacute", '\u{106}'),
        ("cacute", '\u{107}'),
        ("Nacute", '\u{143}'),
        ("nacute", '\u{144}'),
        ("Gbreve", '\u{11e}'),
        ("gbreve", '\u{11f}'),
        ("Idotaccent", '\u{130}'),
        ("Scedilla", '\u{15e}'),
        ("scedilla", '\u{15f}'),
    ];
    table
}

/// Most pixels on a side of a picture as it comes into the drawing when
/// pictures are reduced ([`REDUCED_PICTURE_PIXELS`] or less).
const MAX_IMAGE_SIDE: u32 = 20_000;
/// Most pixels on a side of a picture read at all.
const MAX_SOURCE_SIDE: u32 = 400_000;
/// Most pixels of a picture read at all: a 1.6 gigapixel picture
/// shrinks by 5, past it a damaged size more likely than a picture.
const MAX_SOURCE_PIXELS: u64 = 1_600_000_000;
/// Most bytes of picture data inflated at once when it cannot be read a
/// row at a time (filters other than Flate alone).
const MAX_BUFFERED_BYTES: u64 = 1 << 30;

/// The smallest whole factor that brings a `w` x `h` picture within
/// `max_pixels` and, when that is [`REDUCED_PICTURE_PIXELS`] or less,
/// [`MAX_IMAGE_SIDE`]: 1 for a picture that is already.
fn shrink_factor(w: u32, h: u32, max_pixels: u64) -> u32 {
    let side = if max_pixels <= REDUCED_PICTURE_PIXELS {
        MAX_IMAGE_SIDE
    } else {
        u32::MAX
    };
    let fits = |f: u32| {
        let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
        ow <= side && oh <= side && (ow as u64) * (oh as u64) <= max_pixels
    };
    (1..=w.max(h).max(1))
        .find(|&f| fits(f))
        .unwrap_or(w.max(h).max(1))
}

/// A [`Shrink`] of a `w` x `h` picture by `f`, or by twice, four times
/// ... `f` when there is no memory for the result (only `available`
/// bytes, or less), with the factor it took. None when not even one
/// pixel fits.
fn shrink_within(w: u32, h: u32, f: u32, available: usize) -> Option<(Shrink, u32)> {
    let mut f = f.max(1);
    loop {
        if let Some(s) = Shrink::new_within(w, h, f, available) {
            return Some((s, f));
        }
        if w.div_ceil(f) <= 1 && h.div_ceil(f) <= 1 {
            return None;
        }
        f = f.saturating_mul(2);
    }
}

/// Shrinks RGBA rows by a whole factor `f`: each pixel of the result is
/// the mean of an `f` x `f` block (smaller at the right and bottom
/// edges). With `f` 1 the rows pass as they are.
struct Shrink {
    f: usize,
    w: usize,
    sums: Vec<u32>,
    rows: usize,
    out: Vec<u8>,
}

impl Shrink {
    /// A shrink of a `w` x `h` picture by `f`, its result's memory taken
    /// at once; None when there is no memory for it (`available` bytes at
    /// most, else what the allocator gives).
    fn new_within(w: u32, h: u32, f: u32, available: usize) -> Option<Self> {
        let f = f.max(1) as usize;
        let (ow, oh) = ((w as usize).div_ceil(f), (h as usize).div_ceil(f));
        let bytes = ow.checked_mul(oh)?.checked_mul(4)?;
        if bytes > available {
            return None;
        }
        let mut out = Vec::new();
        out.try_reserve_exact(bytes).ok()?;
        Some(Shrink {
            f,
            w: w as usize,
            sums: if f > 1 { vec![0; ow * 4] } else { Vec::new() },
            rows: 0,
            out,
        })
    }

    /// One row of `w` RGBA pixels.
    fn push_row(&mut self, row: &[u8]) {
        if self.f == 1 {
            self.out.extend_from_slice(row);
            return;
        }
        for (x, px) in row.chunks_exact(4).take(self.w).enumerate() {
            let o = x / self.f * 4;
            for (s, c) in self.sums[o..o + 4].iter_mut().zip(px) {
                *s += u32::from(*c);
            }
        }
        self.rows += 1;
        if self.rows == self.f {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.rows == 0 {
            return;
        }
        for (ox, px) in self.sums.chunks_exact(4).enumerate() {
            let bw = self.f.min(self.w - ox * self.f);
            let n = (bw * self.rows) as u32;
            for s in px {
                self.out.push(((s + n / 2) / n) as u8);
            }
        }
        self.sums.fill(0);
        self.rows = 0;
    }

    /// The shrunk picture's RGBA pixels.
    fn finish(mut self) -> Vec<u8> {
        self.flush();
        self.out
    }
}

/// The RGBA pixels of a JPEG with four components (CMYK, or CMYK stored
/// as YCCK) whose samples are the inks as `decode` reads them: a pair
/// starting at 1 turns that ink over, as for any picture of a PDF. `None`
/// when the JPEG has no four components or cannot be decoded.
fn cmyk_jpeg_rgba(data: &[u8], decode: &[f64]) -> Option<Vec<u8>> {
    use zune_jpeg::zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace as Zcs, options::DecoderOptions,
    };
    use zune_jpeg::JpegDecoder;
    let mut probe = JpegDecoder::new(ZCursor::new(data));
    probe.decode_headers().ok()?;
    let input = probe.input_colorspace()?;
    if !matches!(input, Zcs::CMYK | Zcs::YCCK) {
        return None;
    }
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(input)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX);
    let mut dec = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let raw = dec.decode().ok()?;
    let turn: [bool; 4] = std::array::from_fn(|i| decode.get(2 * i).is_some_and(|v| *v == 1.0));
    let mut screen = CmykScreen::default();
    let mut out = Vec::with_capacity(raw.len());
    for px in raw.chunks_exact(4) {
        let mut ink = [px[0], px[1], px[2], px[3]];
        if input == Zcs::YCCK {
            // The first three are a YCbCr colour whose components, turned
            // over, are the cyan, magenta and yellow samples.
            let (y, cb, cr) = (px[0] as f32, px[1] as f32 - 128.0, px[2] as f32 - 128.0);
            let to8 = |v: f32| v.round().clamp(0.0, 255.0) as u8;
            ink[0] = 255 - to8(y + 1.402 * cr);
            ink[1] = 255 - to8(y - 0.344_136 * cb - 0.714_136 * cr);
            ink[2] = 255 - to8(y + 1.772 * cb);
        }
        for (v, t) in ink.iter_mut().zip(turn) {
            if t {
                *v = 255 - *v;
            }
        }
        let [r, g, b] = screen.rgb(ink);
        out.extend_from_slice(&[r, g, b, 255]);
    }
    Some(out)
}

/// Screen colours of CMYK samples, as a CMYK colour of the drawing shows
/// (the press model, or the CMYK profile when one is loaded), each
/// sample worked out once. Taken as plain 1 - ink, solid cyan and
/// magenta came in as a pure RGB blue far brighter than any press
/// prints, unlike the same colour drawn as a vector (#3225).
#[derive(Default)]
struct CmykScreen {
    seen: std::collections::HashMap<[u8; 4], [u8; 3]>,
}

impl CmykScreen {
    fn rgb(&mut self, ink: [u8; 4]) -> [u8; 3] {
        *self.seen.entry(ink).or_insert_with(|| {
            let f = |v: u8| v as f32 / 255.0;
            Color::Cmyk {
                c: f(ink[0]),
                m: f(ink[1]),
                y: f(ink[2]),
                k: f(ink[3]),
            }
            .to_rgb8()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny PDF writer for the tests: objects in order, xref built here.
    fn pdf(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objects.len() + 1,
                xref
            )
            .as_bytes(),
        );
        out
    }

    fn stream(dict: &str, content: &str) -> String {
        format!(
            "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    }

    /// #6575: a soft mask that hides what lies outside it paints black
    /// under its fading shape first. The fade still comes in as the
    /// object's transparency, so the object fades instead of standing
    /// solid.
    #[test]
    fn a_fading_mask_painted_over_black_still_fades() {
        let page = "0 0 1 rg 0 0 600 500 re f\nq /GS0 gs /Fm0 Do Q";
        let shape = "q 100 100 400 300 re W n /Sh0 sh Q";
        let mask = "0 g 0 0 600 500 re f\nq 100 100 400 300 re W n /Sh1 sh Q";
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 500] /Contents 4 0 R \
             /Resources << /ExtGState << /GS0 5 0 R >> /XObject << /Fm0 6 0 R >> >> >>"
                .into(),
            stream("", page),
            "<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 7 0 R >> >>".into(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 600 500] \
                 /Group << /S /Transparency /CS /DeviceRGB >> /Resources << /Shading << /Sh0 8 0 R >> >>",
                shape,
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 600 500] \
                 /Group << /S /Transparency /CS /DeviceGray >> /Resources << /Shading << /Sh1 9 0 R >> >>",
                mask,
            ),
            "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [100 0 500 0] /Extend [true true] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0.2 0 0] /C1 [0.2 0 0] /N 1 >> >>"
                .into(),
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [100 0 500 0] /Extend [true true] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> >>"
                .into(),
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        fn walk<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
            for s in shapes {
                match &s.kind {
                    ShapeKind::ClipFrame { contents, .. } => walk(contents, out),
                    ShapeKind::Group { children } => walk(children, out),
                    _ => out.push(s),
                }
            }
        }
        let mut found = Vec::new();
        walk(&imp.pages[0].shapes, &mut found);
        let faded: Vec<_> = found
            .iter()
            .filter(|s| {
                s.effects.iter().any(|e| {
                    matches!(
                        e,
                        tracedraw_core::live::Effect::Transparency {
                            mask: Fill::Fountain(_),
                            ..
                        }
                    )
                })
            })
            .collect();
        assert_eq!(faded.len(), 1, "{found:#?} {:?}", imp.warnings);
    }

    /// #6575, the reporter's file: a sphere is a radial shading painted
    /// in a circle under a luminosity mask whose group paints a grey
    /// radial shading with no clip, and its colours run through a
    /// stitched function with a part written backwards (`Encode [1 0]`).
    /// The mask's fade was relative to the 30 m square the unclipped
    /// shading fills, so on the 80 mm circle it shrank to a speck, and the
    /// reversed part put black where its dark red goes: the sphere came in
    /// cut in two hard colours. A group drawn multiplied over the masked
    /// shading gives it one transparency, merged by Multiply.
    #[test]
    fn a_sphere_masked_by_an_unclipped_shading_keeps_its_fade_and_its_colours() {
        let circle = "300 250 m 300 333 263 400 220 400 c 177 400 140 333 140 250 c \
                      140 167 177 100 220 100 c 263 100 300 167 300 250 c";
        let page = "q /GS1 gs /Fm0 Do Q".to_string();
        let shape = format!("q {circle} W n q /GS0 gs /Sh0 sh Q Q");
        let mask = "q 0 g 1 0 0 1 220 250 cm /Sh1 sh Q";
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 500] /Contents 4 0 R \
             /Resources << /ExtGState << /GS1 10 0 R >> /XObject << /Fm0 6 0 R >> >> >>"
                .into(),
            stream("", &page),
            "<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 7 0 R >> >>".into(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 600 500] \
                 /Group << /S /Transparency /CS /DeviceRGB >> \
                 /Resources << /ExtGState << /GS0 5 0 R >> /Shading << /Sh0 8 0 R >> >>",
                &shape,
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [-32768 -32768 32767 32767] \
                 /Group << /S /Transparency /CS /DeviceGray >> /Resources << /Shading << /Sh1 9 0 R >> >>",
                mask,
            ),
            "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [220 250 0 220 250 150] /Extend [true true] \
             /Function << /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 1 0] \
             /Functions [<< /FunctionType 2 /Domain [0 1] /C0 [0.9 0.2 0.1] /C1 [0.6 0.1 0] /N 1 >> \
             << /FunctionType 2 /Domain [0 1] /C0 [0.05 0.05 0.05] /C1 [0.6 0.1 0] /N 1 >>] >> >>"
                .into(),
            "<< /ShadingType 3 /ColorSpace /DeviceGray /Coords [0 0 0 0 0 80] /Extend [true true] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> >>"
                .into(),
            "<< /Type /ExtGState /BM /Multiply >>".into(),
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        fn walk<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
            for s in shapes {
                match &s.kind {
                    ShapeKind::ClipFrame { contents, .. } => walk(contents, out),
                    ShapeKind::Group { children } => walk(children, out),
                    _ => out.push(s),
                }
            }
        }
        let mut found = Vec::new();
        walk(&imp.pages[0].shapes, &mut found);
        let sphere: Vec<_> = found
            .iter()
            .filter(|s| matches!(s.fill, Fill::Fountain(_)))
            .collect();
        assert_eq!(sphere.len(), 1, "{found:#?} {:?}", imp.warnings);
        let sphere = sphere[0];
        // Its colours: red, dark red, then black at the edge.
        let Fill::Fountain(f) = &sphere.fill else {
            unreachable!()
        };
        let at = |pos: f64| {
            f.stops
                .iter()
                .min_by(|a, b| (a.pos - pos).abs().total_cmp(&(b.pos - pos).abs()))
                .map(|s| s.color.to_rgb8())
                .unwrap()
        };
        assert!(at(0.5)[0] > 130, "{:?}", f.stops);
        assert!(at(1.0)[0] < 30, "{:?}", f.stops);
        // One transparency, multiplied, its fade as wide as the sphere.
        let fades: Vec<_> = sphere
            .effects
            .iter()
            .filter_map(|e| match e {
                tracedraw_core::live::Effect::Transparency { mask, merge, .. } => Some((mask, *merge)),
                _ => None,
            })
            .collect();
        assert_eq!(fades.len(), 1, "{:?}", sphere.effects);
        assert_eq!(fades[0].1, tracedraw_core::live::MergeMode::Multiply);
        let Fill::Fountain(m) = fades[0].0 else {
            panic!("{:?}", fades[0].0);
        };
        use tracedraw_core::geometry::Shape as _;
        let b = sphere.page_path().bounding_box();
        let h = m.handles.unwrap_or_else(|| m.default_handles(b));
        let (c, e) = (Fountain::rel_to_page(b, h.start), Fountain::rel_to_page(b, h.end));
        let radius = (e - c).hypot();
        // 80 pt, in mm.
        assert!((radius - 80.0 * 25.4 / 72.0).abs() < 1.0, "{radius} {b:?} {h:?}");
    }

    fn one_page(content: &str, resources: &str, extra: &[String]) -> Vec<u8> {
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources {resources} >>"
            ),
            stream("", content),
        ];
        objs.extend(extra.iter().cloned());
        pdf(&objs)
    }

    /// A fill closes the shapes left open (ISO 32000-1, 8.5.3): with no
    /// outline they come in closed, so a format that fills closed shapes
    /// only keeps the fill; with an outline the open end stays open
    /// (#5890: glyph outlines a text in curves left open lost their fill
    /// in .cdr).
    #[test]
    fn a_fill_closes_its_open_shapes_unless_outlined() {
        let bytes = one_page(
            "0 0 1 rg 20 20 m 90 20 l 55 90 l f \
             1 0 0 rg 110 20 m 180 20 l 145 90 l h f \
             0 g 120 10 m 150 10 l 140 30 l B",
            "<< >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 3);
        let closes = |s: &Shape| match &s.kind {
            ShapeKind::Path { path, .. } => path
                .elements()
                .iter()
                .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
                .count(),
            _ => panic!("curve"),
        };
        assert_eq!(closes(&shapes[0]), 1, "the open triangle comes in closed");
        assert_eq!(closes(&shapes[1]), 1, "the closed one as it was");
        assert_eq!(closes(&shapes[2]), 0, "filled and outlined: left open");
        assert!(shapes.iter().all(|s| s.fill != Fill::None));
    }

    /// #5685: a Type 3 font draws its glyphs with procedures of its own.
    /// A string of one that repeats, in the same place, the text another
    /// font has just shown is that text's outline: it comes in as the
    /// curves its procedures draw, under the text, not as a second copy
    /// of the text in a stand-in font. A Type 3 string on its own stays
    /// text; with text as curves every Type 3 glyph is drawn.
    #[test]
    fn a_type3_outline_under_a_text_comes_in_as_curves() {
        let type3 = "<< /Type /Font /Subtype /Type3 /FontMatrix [0.001 0 0 -0.001 0 0] \
                     /FontBBox [0 0 1000 -1000] /FirstChar 65 /LastChar 65 /Widths [600] \
                     /Encoding << /Type /Encoding /Differences [65 /gA] >> \
                     /CharProcs << /gA 7 0 R >> >>";
        let extra = [
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_string(),
            type3.to_string(),
            stream("", "600 0 0 -700 600 0 d1 0 0 m 600 0 l 600 -700 l 0 -700 l h f"),
        ];
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 50 Tm (A) Tj ET \
             0.5 g BT /F2 10 Tf 1 0 0 1 20 50 Tm (A) Tj ET \
             BT /F2 10 Tf 1 0 0 1 100 50 Tm (A) Tj ET",
            "<< /Font << /F1 5 0 R /F2 6 0 R >> >>",
            &extra,
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        let kinds: Vec<&str> = shapes
            .iter()
            .map(|s| match &s.kind {
                ShapeKind::Text { .. } => "text",
                ShapeKind::Path { .. } => "curve",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["text", "curve", "text"], "{:?}", imp.warnings);
        // The glyph's box: 6 by 7 pt, standing on the baseline at 20, 50.
        let b = shapes[1].bounds();
        let mm = |pt: f64| pt * PT_MM;
        assert!((b.x0 - mm(20.0)).abs() < 1e-5 && (b.x1 - mm(26.0)).abs() < 1e-5, "{b:?}");
        assert!((b.y0 - mm(50.0)).abs() < 1e-5 && (b.y1 - mm(57.0)).abs() < 1e-5, "{b:?}");
        assert!(matches!(shapes[1].fill, Fill::Solid(_)));

        let mut ids = IdSource::default();
        let options = ImportOptions {
            text_as_curves: true,
            ..Default::default()
        };
        let imp = parse_with_options(&bytes, &mut ids, "", options).expect("parse");
        let curves = imp.pages[0]
            .shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Path { .. }))
            .count();
        assert_eq!(curves, 2, "both Type 3 glyphs are drawn");
    }

    /// `f` fills by the nonzero rule, `f*` by even-odd: two overlapping
    /// squares in one path stay filled where they overlap with `f`, as
    /// a letter in curves does (#3224). A one-subpath fill stays as is.
    #[test]
    fn nonzero_fills_keep_their_overlaps() {
        use tracedraw_core::shaping::FillRule;
        let bytes = one_page(
            "0 g 10 10 m 50 10 l 50 50 l 10 50 l h 30 30 m 70 30 l 70 70 l 30 70 l h f \
             20 20 m 60 20 l 60 60 l 20 60 l h 40 40 m 80 40 l 80 80 l 40 80 l h f* \
             10 10 m 50 10 l 50 50 l h f",
            "<< >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 3, "{:?}", imp.warnings);
        assert_eq!(shapes[0].fill_rule, FillRule::NonZero);
        assert_eq!(shapes[1].fill_rule, FillRule::EvenOdd);
        assert!(shapes[1]
            .data
            .iter()
            .any(|(k, v)| k == "fill.rule" && v == "evenodd"));
        assert_eq!(shapes[2].fill_rule, FillRule::EvenOdd);
    }

    /// The mitre limit comes in from `M` and a graphics state's `/ML`
    /// (10 when none is set, as PDF has it), with the ends and corners
    /// a graphics state sets: it was passed over, so sharp corners came
    /// in bevelled at the program's own limit.
    #[test]
    fn the_mitre_limit_and_line_style_come_in() {
        let bytes = one_page(
            "4 w 10 10 m 60 40 l 110 10 l S \
             3 M 10 50 m 60 80 l 110 50 l S \
             /G1 gs 10 90 m 60 99 l 110 90 l S",
            "<< /ExtGState << /G1 << /ML 1.5 /LJ 2 /LC 1 >> >> >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 3, "{:?}", imp.warnings);
        let st: Vec<&Stroke> = shapes
            .iter()
            .map(|s| s.stroke.as_ref().expect("outline"))
            .collect();
        for (s, ratio) in st.iter().zip([10.0, 3.0, 1.5]) {
            assert!(
                (s.miter_ratio() - ratio).abs() < 1e-6,
                "{} vs {ratio}",
                s.miter_ratio()
            );
        }
        assert_eq!((st[0].cap, st[0].join), (LineCap::Butt, LineJoin::Miter));
        assert_eq!((st[2].cap, st[2].join), (LineCap::Round, LineJoin::Bevel));
    }

    #[test]
    fn paths_fills_strokes_and_page_size() {
        let bytes = one_page(
            "1 0 0 RG 0 0 1 rg 4 w 10 10 m 60 10 l 60 40 l h B 0.5 g 100 50 50 30 re f",
            "<< >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        assert_eq!(imp.pages.len(), 1);
        let p = &imp.pages[0];
        assert!((p.size.width - 200.0 * PT_MM).abs() < 1e-9);
        assert!((p.size.height - 100.0 * PT_MM).abs() < 1e-9);
        assert_eq!(p.shapes.len(), 2, "{:?}", imp.warnings);
        let tri = &p.shapes[0];
        assert_eq!(
            tri.fill,
            Fill::Solid(Color::Rgb {
                r: 0.0,
                g: 0.0,
                b: 1.0
            })
        );
        let s = tri.stroke.as_ref().expect("stroke");
        assert_eq!(
            s.color,
            Color::Rgb {
                r: 1.0,
                g: 0.0,
                b: 0.0
            }
        );
        assert!((s.width - 4.0 * PT_MM).abs() < 1e-9);
        let b = tri.bounds();
        assert!((b.x0 - 10.0 * PT_MM).abs() < 1e-6 && (b.x1 - 60.0 * PT_MM).abs() < 1e-6);
        let rect = &p.shapes[1];
        assert_eq!(rect.fill, Fill::Solid(Color::Gray { v: 0.5 }));
        assert!(rect.stroke.is_none());
        let rb = rect.bounds();
        assert!((rb.y1 - 80.0 * PT_MM).abs() < 1e-6);
    }

    /// Devanagari in drawn order comes back in typed order: the short i
    /// sign after its consonant (and the whole cluster), a reph before
    /// its syllable; text already in typed order is left alone (#585).
    #[test]
    fn devanagari_text_from_a_pdf_comes_back_in_typed_order() {
        // किताब (book): drawn ि क ता ब.
        assert_eq!(
            devanagari_logical_order("\u{093F}\u{0915}\u{0924}\u{093E}\u{092C}", false),
            "किताब"
        );
        // हिन्दी: drawn ि ह न ् द ी.
        assert_eq!(
            devanagari_logical_order("\u{093F}\u{0939}\u{0928}\u{094D}\u{0926}\u{0940}", false),
            "हिन्दी"
        );
        // A cluster: स्थिति drawn ि स ् थ ि त → स्थिति.
        assert_eq!(
            devanagari_logical_order("\u{093F}\u{0938}\u{094D}\u{0925}\u{093F}\u{0924}", false),
            "स्थिति"
        );
        // कर्म with its reph drawn last: क म र ् , in a run that shows the
        // drawn order (कि drawn first).
        assert_eq!(
            devanagari_logical_order("\u{093F}\u{0915} \u{0915}\u{092E}\u{0930}\u{094D}", false),
            "कि कर्म"
        );
        // A reph glyph alone at the end of a word shows the drawn order
        // too: कर्म drawn क म र्, and कीर्ति drawn क ी ि त र्. Without a
        // reph glyph (र and a visible virama) a word-final र् stays:
        // Nepali गर्, Sanskrit पुनर्.
        assert_eq!(
            devanagari_logical_order("\u{0915}\u{092E}\u{0930}\u{094D}", true),
            "कर्म"
        );
        assert_eq!(
            devanagari_logical_order("\u{0915}\u{0940}\u{093F}\u{0924}\u{0930}\u{094D}", true),
            "कीर्ति"
        );
        for typed in ["गर्", "पुनर्", "पर् मैं"] {
            assert_eq!(devanagari_logical_order(typed, false), typed);
        }
        // In drawn order a reph before a consonant goes back too:
        // प्रार्थना drawn प ् र ा थ र् न ा after a word with ि first.
        assert_eq!(
            devanagari_logical_order(
                "\u{093F}\u{0915} \u{092A}\u{094D}\u{0930}\u{093E}\u{0925}\u{0930}\u{094D}\u{0928}\u{093E}",
                false
            ),
            "कि प्रार्थना"
        );
        // Typed order stays as it is.
        for typed in [
            "किताब",
            "समिति",
            "कर्म",
            "हिन्दी",
            "abc",
            "प्रार्थना",
            "धर्मों",
            "क्र",
            "आर्थिक",
        ] {
            assert_eq!(devanagari_logical_order(typed, false), typed);
            assert_eq!(devanagari_logical_order(typed, true), typed);
        }
    }

    /// A word processor draws each Arabic vowel mark before its letter
    /// (the mark over a word's last letter right after the space on its
    /// left): the marks stay on their own letters, and the space stays
    /// between the words (#6143). A damma went to the letter before its
    /// own, and a tanween over a word's last letter after the space.
    #[test]
    fn marks_drawn_before_their_letters_stay_on_them() {
        // Shadda, dal, ain, damma, yeh, as drawn: yeh damma ain dal shadda.
        assert_eq!(
            rtl_typed_order("\u{651}\u{62F}\u{639}\u{64F}\u{64A}"),
            "\u{64A}\u{64F}\u{639}\u{62F}\u{651}"
        );
        // Space, tanween, alif, hamza, dal, beh: the word, then the space.
        assert_eq!(
            rtl_typed_order(" \u{64B}\u{627}\u{621}\u{62F}\u{628}"),
            "\u{628}\u{62F}\u{621}\u{627}\u{64B} "
        );
    }

    /// Hebrew and Arabic drawn as PDFs draw them, left to right on the
    /// page, come back in the order they are typed: the words turned
    /// around, Latin words and numbers among them as they read, points
    /// staying on their letters. Hebrew came in reversed.
    #[test]
    fn hebrew_and_arabic_from_a_pdf_come_back_in_typed_order() {
        let cases = [
            (
                "\u{5DD}\u{5DC}\u{5D5}\u{5E2} \u{5DD}\u{5D5}\u{5DC}\u{5E9}",
                "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD}",
            ),
            (
                "Hebrew \u{5DD}\u{5D5}\u{5DC}\u{5E9}",
                "Hebrew \u{5E9}\u{5DC}\u{5D5}\u{5DD}",
            ),
            (
                "123 \u{5DD}\u{5D5}\u{5DC}\u{5E9}",
                "\u{5E9}\u{5DC}\u{5D5}\u{5DD} 123",
            ),
            // שָׁלוֹם with its points: drawn ם, וֹ, ל, שָׁ.
            (
                "\u{5DD}\u{5D5}\u{5B9}\u{5DC}\u{5E9}\u{5B8}\u{5C1}",
                "\u{5E9}\u{5B8}\u{5C1}\u{5DC}\u{5D5}\u{5B9}\u{5DD}",
            ),
            // مرحبا
            (
                "\u{627}\u{628}\u{62D}\u{631}\u{645}",
                "\u{645}\u{631}\u{62D}\u{628}\u{627}",
            ),
        ];
        for (drawn, typed) in cases {
            assert_eq!(rtl_typed_order(drawn), typed, "{drawn}");
        }
        for plain in [
            "abc def",
            "\u{915}\u{93F}\u{924}\u{93E}\u{92C}",
            "12.5 %",
            "",
        ] {
            assert_eq!(rtl_typed_order(plain), plain);
        }
        // A file: a simple font whose codes A to D are ש ל ו ם, drawing
        // "שלום" as its glyphs go on the page, ם first.
        let cmap = "/CIDInit /ProcSet findresource begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange 4 beginbfchar <41> <05E9> <42> <05DC> <43> <05D5> <44> <05DD> endbfchar endcmap";
        let font = "<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FirstChar 65 /LastChar 68 /Widths [500 500 500 500] /ToUnicode 6 0 R >>".to_string();
        let bytes = one_page(
            "BT /F1 12 Tf 20 50 Td (DCBA) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font, stream("", cmap)],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<String> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["\u{5E9}\u{5DC}\u{5D5}\u{5DD}".to_string()]);
    }

    /// #4741: a line whose font is missing comes in no wider than the
    /// file draws it, its character width narrowed, so it does not run
    /// over the words after it; a line that fits stays at 100%.
    #[test]
    fn a_line_in_a_missing_font_keeps_the_file_s_width() {
        assert_eq!(narrowed_width_pct(10.3, 10.0), None);
        assert_eq!(narrowed_width_pct(9.0, 10.0), None);
        assert_eq!(narrowed_width_pct(20.0, 10.0), Some(50.0));
        assert_eq!(narrowed_width_pct(100.0, 10.0), Some(40.0));
        assert_eq!(narrowed_width_pct(f64::NAN, 10.0), None);
        assert_eq!(narrowed_width_pct(12.0, 0.0), None);
        // A font no system has, its letters half an em wide: "WWWW" in
        // any stand-in is wider.
        let font = "<< /Type /Font /Subtype /TrueType /BaseFont /NoSuchFontAnywhere /FirstChar 87 /LastChar 87 /Widths [500] >>".to_string();
        let bytes = one_page(
            "BT /F1 12 Tf 20 50 Td (WWWWWWWW) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let span = imp.pages[0]
            .shapes
            .iter()
            .find_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].clone()),
                _ => None,
            })
            .expect("a text");
        let plain = TextSpan {
            width_pct: 100.0,
            ..span.clone()
        };
        let wide = tracedraw_text::fonts().measure(&plain, &plain.text);
        if wide <= 0.0 {
            return; // no font to draw it with here
        }
        // 8 letters of half an em at 12 pt, in mm.
        let file = 8.0 * 0.5 * 12.0 * 25.4 / 72.0;
        assert!(span.width_pct < 100.0, "{}", span.width_pct);
        let now = tracedraw_text::fonts().measure(&span, &span.text);
        assert!(now <= file * 1.05, "{now} <= {file}");
    }

    /// A simple font whose codes A to O stand for Devanagari glyphs the
    /// way real Hindi PDFs map them: some to a letter with its virama, one
    /// to a whole conjunct.
    fn deva_page(content: &str, properties: &str) -> Vec<String> {
        deva_page_with(content, properties, &[])
    }

    /// [`deva_page`] with the glyphs at `zero` (indexes from code A) as
    /// wide as nothing, as signs drawn over their letter are.
    fn deva_page_with(content: &str, properties: &str, zero: &[usize]) -> Vec<String> {
        let map = [
            ("41", "0915"),
            ("42", "093F"),
            ("43", "0924"),
            ("44", "093E"),
            ("45", "092C"),
            ("46", "0930094D"),
            ("47", "092E"),
            ("48", "0941"),
            ("49", "0938094D"),
            ("4A", "0925"),
            ("4B", "0947"),
            ("4C", "0902"),
            ("4D", "0927"),
            ("4E", "0915094D0937"),
            ("4F", "0905"),
            ("50", "0930094D"),
        ];
        let entries: String = map.iter().map(|(c, u)| format!("<{c}> <{u}> ")).collect();
        let cmap = format!(
            "/CIDInit /ProcSet findresource begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange {} beginbfchar {entries}endbfchar endcmap",
            map.len()
        );
        // F is a reph glyph (no advance), P a ra with its virama shown.
        let mut widths = vec!["500"; 16];
        widths[5] = "0";
        for &z in zero {
            if let Some(w) = widths.get_mut(z) {
                *w = "0";
            }
        }
        let widths = widths.join(" ");
        let font = format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Mangal /FirstChar 65 /LastChar 80 /Widths [{widths}] /ToUnicode 6 0 R >>"
        );
        let bytes = one_page(
            content,
            &format!("<< /Font << /F1 5 0 R >> /Properties << {properties} >> >>"),
            &[font, stream("", &cmap)],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.clone()),
                _ => None,
            })
            .collect()
    }

    /// A PDF that sets the size with the font (10 Tf) and places each
    /// glyph with a plain text matrix, as office suites write Hindi: a
    /// vowel sign moved a fraction of a point up and ahead of its letter,
    /// or a kerned sign, and the next syllable starting a little before
    /// the sign's end stay in one word. Each began a new text there, so
    /// क्षेत्र came in as क्षे and त्र, and the words broke apart when
    /// edited (#771).
    #[test]
    fn hindi_placed_glyph_by_glyph_stays_one_word() {
        // H (the u sign), K (the e sign) and B (the i sign) draw no advance.
        let zero = [1, 7, 10];
        // कुति: क, then ु 0.4 pt ahead and 0.2 pt up, then ति from 0.4 pt
        // back, each part with its ActualText.
        assert_eq!(
            deva_page_with(
                "BT /F1 10 Tf \
                 /Span << /ActualText <FEFF09150941> >> BDC 1 0 0 1 10 50 Tm (A) Tj \
                 1 0 0 1 15.4 50.2 Tm (H) Tj EMC \
                 /Span << /ActualText <FEFF0924093F> >> BDC 1 0 0 1 15 50 Tm (CB) Tj EMC ET",
                "",
                &zero
            ),
            ["कुति"]
        );
        // क्षेत: the e sign kerned 0.59 pt along, then त placed where the
        // conjunct ends.
        assert_eq!(
            deva_page_with(
                "BT /F1 10 Tf /Span << /ActualText <FEFF0915094D09370947> >> BDC \
                 1 0 0 1 10 50 Tm [(N) -59 (K)] TJ EMC 1 0 0 1 15 50 Tm (C) Tj ET",
                "",
                &zero
            ),
            ["क्षेत"]
        );
        // A line below, or the next word after a gap, still starts anew
        // or takes a space.
        assert_eq!(
            deva_page_with(
                "BT /F1 10 Tf 1 0 0 1 10 50 Tm (A) Tj 1 0 0 1 10 38 Tm (C) Tj ET",
                "",
                &zero
            ),
            ["क", "त"]
        );
        assert_eq!(
            deva_page_with(
                "BT /F1 10 Tf 1 0 0 1 10 50 Tm (A) Tj 1 0 0 1 18 50 Tm (C) Tj ET",
                "",
                &zero
            ),
            ["क त"]
        );
    }

    /// A ToUnicode map scrambled as an office word processor's Hindi PDF
    /// was (#1806): उर्मिला drawn उ ि म र् ल ा with the i sign glyph (2)
    /// mapped to र् and the reph glyph (4) to ि, then वार्ड drawn व ा ड र्
    /// with ड (7) mapped to र्. The font's cmap names 2 and 7; the reph
    /// glyph, which has no advance, is worked out from the first word.
    #[test]
    fn a_scrambled_tounicode_map_is_put_right() {
        let map: HashMap<u32, String> = [
            (1, "\u{0909}"),
            (2, "\u{0930}\u{094D}"),
            (3, "\u{092E}"),
            (4, "\u{093F}"),
            (5, "\u{0932}"),
            (6, "\u{093E}"),
            (7, "\u{0930}\u{094D}"),
            (8, "\u{0935}"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_string()))
        .collect();
        let nominal: HashMap<u32, char> = [
            (1, '\u{0909}'),
            (2, '\u{093F}'),
            (3, '\u{092E}'),
            (5, '\u{0932}'),
            (6, '\u{093E}'),
            (7, '\u{0921}'),
            (8, '\u{0935}'),
        ]
        .into_iter()
        .collect();
        let marks = [4].into_iter().collect();
        let fixes = unscramble_tounicode(
            &map,
            &nominal,
            &HashMap::new(),
            &marks,
            &[vec![1, 2, 3, 4, 5, 6], vec![8, 6, 7, 4]],
        );
        let mut got: Vec<(u32, String)> = fixes.into_iter().collect();
        got.sort();
        assert_eq!(
            got,
            [
                (2, "\u{093F}".to_string()),
                (4, "\u{0930}\u{094D}".to_string()),
                (7, "\u{0921}".to_string())
            ]
        );
        // Those glyphs in drawn order give the words as typed.
        assert_eq!(
            devanagari_typed_order(
                "\u{0909}\u{093F}\u{092E}\u{0930}\u{094D}\u{0932}\u{093E}",
                true,
                true
            ),
            "उर्मिला"
        );
        assert_eq!(
            devanagari_typed_order("\u{0935}\u{093E}\u{0921}\u{0930}\u{094D}", true, true),
            "वार्ड"
        );
        // A short i sign after a consonant moves only when the font is
        // known to give drawn order.
        assert_eq!(devanagari_typed_order("पिश्चम", false, true), "पश्चिम");
        assert_eq!(devanagari_typed_order("पिश्चम", false, false), "पिश्चम");
        // A map that agrees with the font is left alone.
        let ok: HashMap<u32, String> = nominal.iter().map(|(k, c)| (*k, c.to_string())).collect();
        assert!(
            unscramble_tounicode(&ok, &nominal, &HashMap::new(), &marks, &[vec![1, 2, 3]])
                .is_empty()
        );
    }

    /// The Devanagari test corpus written to PDF by an office suite
    /// (`testdata/devanagari-corpus.pdf`, a FreeMono subset embedded,
    /// one word a line) comes back word for word, each line one text
    /// (#771); 6 of its 59 words came in as two texts before.
    #[test]
    fn an_office_suite_hindi_pdf_comes_back_word_for_word() {
        let bytes = include_bytes!("../testdata/devanagari-corpus.pdf");
        let corpus = include_str!("../../text/testdata/devanagari-corpus.txt");
        let want: Vec<&str> = corpus
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let mut ids = IdSource::default();
        let imp = parse(bytes, &mut ids).expect("parse");
        let got: Vec<String> = imp
            .pages
            .iter()
            .flat_map(|p| p.shapes.iter())
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some(spans.iter().map(|s| s.text.as_str()).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(got, want);
    }

    /// Hindi as PDFs draw it comes in as one text in typed order (#599):
    /// a reph at the end of a word with no short i sign around, a reph
    /// before the next consonant, vowel signs placed apart (moved down and
    /// back, or after a big adjustment), vowels drawn as two glyphs, and
    /// words an ActualText gives.
    #[test]
    fn hindi_drawn_apart_or_with_actual_text_comes_in_as_typed_words() {
        // कर्म drawn क म र्.
        assert_eq!(deva_page("BT /F1 12 Tf 10 50 Td (AGF) Tj ET", ""), ["कर्म"]);
        // आर्थिक drawn अ ा ि थ र् क.
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td (ODBJFA) Tj ET", ""),
            ["आर्थिक"]
        );
        // धर्मों drawn ध म ो र् ं with the o sign as ा and े.
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td (MGDKFL) Tj ET", ""),
            ["धर्मों"]
        );
        // कुत: the u sign drawn down and back under its letter, then the
        // next letter after it.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td (A) Tj -1 -3 Td (H) Tj 7 3 Td (C) Tj ET",
                ""
            ),
            ["कुत"]
        );
        // The same with the size in the text matrix.
        assert_eq!(
            deva_page(
                "BT /F1 1 Tf 12 0 0 12 10 50 Tm (A) Tj 12 0 0 12 9 47 Tm (H) Tj 12 0 0 12 16 50 Tm (C) Tj ET",
                ""
            ),
            ["कुत"]
        );
        // A word ending in a virama, then a gap: the next word does not
        // join it into a conjunct (परिषद् द्वारा); touching, it does.
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td [(I) -300 (A)] TJ ET", ""),
            ["स् क"]
        );
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td (I) Tj 8.5 0 Td (A) Tj ET", ""),
            ["स् क"]
        );
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td (I) Tj (A) Tj ET", ""),
            ["स्क"]
        );
        // A ra with its virama shown at the end of a word stays (कर्).
        assert_eq!(deva_page("BT /F1 12 Tf 10 50 Td (AP) Tj ET", ""), ["कर्"]);
        // An ActualText whose glyphs go on to another line: each line
        // keeps its glyphs' own characters, none vanish.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td /Span << /ActualText <FEFF0915093F0924> >> BDC (BA) Tj 0 -20 Td (C) Tj EMC ET",
                ""
            ),
            ["कि", "त"]
        );
        // A soft hyphen ActualText leaves the drawn glyph its character.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td (A) Tj /Span << /ActualText <FEFF00AD> >> BDC (C) Tj EMC ET",
                ""
            ),
            ["कत"]
        );
        // A big adjustment before a sign is no space.
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td [(A) -300 (H) -300 (C)] TJ ET", ""),
            ["कु त"]
        );
        // किताब: its first glyphs (ि क) in an ActualText, inline and from
        // the page's properties.
        let actual = "/Span << /ActualText <FEFF0915093F> >> BDC (BA) Tj EMC (CDE) Tj";
        assert_eq!(
            deva_page(&format!("BT /F1 12 Tf 10 50 Td {actual} ET"), ""),
            ["किताब"]
        );
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td /Span /P0 BDC (BA) Tj EMC (CDE) Tj ET",
                "/P0 << /ActualText <FEFF0915093F> >>"
            ),
            ["किताब"]
        );
        // Only the text an ActualText gives keeps its order: कित after it
        // is drawn ि क त.
        assert_eq!(
            deva_page(
                &format!("BT /F1 12 Tf 10 50 Td {actual} [() -300] TJ (BAC) Tj ET"),
                ""
            ),
            ["किताब कित"]
        );
        // कर्म with the reph of its ActualText cluster placed up and back:
        // still one word, in the ActualText's order.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td (A) Tj /Span << /ActualText <FEFF0930094D092E> >> BDC 6 0 Td (G) Tj 3 4 Td (F) Tj EMC ET",
                ""
            ),
            ["कर्म"]
        );
        // क्ष from one glyph, with the e sign: क्षे.
        assert_eq!(deva_page("BT /F1 12 Tf 10 50 Td (NK) Tj ET", ""), ["क्षे"]);
    }

    /// A word processor's Hindi PDF that gives some letters by ActualText
    /// and the rest by the glyphs' own characters, already in typed order
    /// (#3177): the short i sign after such a letter stays on it, and an
    /// ActualText that starts with a tab keeps its letter when the tab
    /// stop puts that letter in another text.
    #[test]
    fn hindi_typed_after_an_actual_text_letter_keeps_its_i_signs() {
        // किताब: क by ActualText, then ि त ा ब as typed.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td /Span << /ActualText <FEFF0915> >> BDC (E) Tj EMC (BCDE) Tj ET",
                ""
            ),
            ["किताब"]
        );
        // The same with the i sign drawn first and no ActualText still
        // goes back to typed order.
        assert_eq!(
            deva_page("BT /F1 12 Tf 10 50 Td (BACDE) Tj ET", ""),
            ["किताब"]
        );
        // A tab, then बु: the tab and ब in one ActualText over a space
        // glyph and a glyph whose own character is the i sign.
        assert_eq!(
            deva_page(
                "BT /F1 12 Tf 10 50 Td (A) Tj /Span << /ActualText <FEFF0009092C> >> BDC ( ) Tj 100 0 Td (B) Tj EMC (H) Tj ET",
                ""
            ),
            ["क ", "बु"]
        );
    }

    #[test]
    fn vowels_drawn_as_two_glyphs_become_one_character() {
        for (drawn, typed) in [
            ("\u{0905}\u{093E}", "आ"),
            ("\u{0905}\u{093E}\u{0947}", "ओ"),
            ("\u{0905}\u{0947}\u{093E}", "ओ"),
            ("\u{0905}\u{094C}", "औ"),
            ("\u{0909}\u{0941}", "ऊ"),
            ("\u{0905}\u{0957}", "\u{0977}"),
            ("\u{090F}\u{0947}", "ऐ"),
            ("\u{092E}\u{093E}\u{0947}", "मो"),
            ("\u{092E}\u{093E}\u{0948}", "मौ"),
            ("\u{092E}\u{0947}\u{093E}", "मो"),
            ("आम और ओस", "आम और ओस"),
        ] {
            assert_eq!(devanagari_compose(drawn), typed, "{drawn}");
        }
    }

    #[test]
    fn text_runs_merge_and_carry_font_and_size() {
        let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 12 Tf 20 30 Td (Hello) Tj ( World) Tj 0 -20 Td [(Se) -250 (cond)] TJ ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        let texts: Vec<(String, f64, bool)> = p
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some((spans[0].text.clone(), spans[0].size_pt, spans[0].bold))
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 2, "{:?} {:?}", texts, imp.warnings);
        assert_eq!(texts[0].0, "Hello World");
        assert!((texts[0].1 - 12.0).abs() < 1e-6);
        assert!(texts[0].2);
        assert_eq!(texts[1].0, "Se cond");
        // Origin of the first run at (20, 30) pt.
        let t = p.shapes[0].transform.as_coeffs();
        assert!((t[4] - 20.0 * PT_MM).abs() < 1e-6 && (t[5] - 30.0 * PT_MM).abs() < 1e-6);
    }

    #[test]
    fn form_xobject_clip_and_alpha() {
        let form = stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 50 50] /Matrix [1 0 0 1 100 0]",
            "0 0 1 rg 0 0 50 50 re f",
        );
        let bytes = one_page(
            "/GS1 gs /Fx Do q 0 0 20 20 re W n 1 0 0 rg 0 0 100 100 re f Q",
            "<< /XObject << /Fx 5 0 R >> /ExtGState << /GS1 << /ca 0.5 >> >> >>",
            &[form],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 2, "{:?}", imp.warnings);
        // The form's square moved by its matrix, with the page alpha.
        let b = p.shapes[0].bounds();
        assert!((b.x0 - 100.0 * PT_MM).abs() < 1e-6, "{b:?}");
        assert!((p.shapes[0].opacity - 0.5).abs() < 1e-9);
        // The clipped rectangle became a clip frame with the clip as frame.
        match &p.shapes[1].kind {
            ShapeKind::ClipFrame { frame, contents } => {
                let fb = frame.bounds();
                assert!((fb.x1 - 20.0 * PT_MM).abs() < 1e-6);
                assert_eq!(contents.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A transparency group painted at half opacity, as a browser prints
    /// an element with `opacity`: its content sets the alpha back to 1
    /// with a graphics state of its own, which replaced the group's, so
    /// the group came in solid. The group's alpha goes on the group as a
    /// whole, drawn as one.
    #[test]
    fn a_see_through_transparency_group_keeps_its_opacity() {
        let form = stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Group << /Type /Group /S /Transparency /I true >> /Resources << /ExtGState << /G3 << /ca 1 >> >> >>",
            "1 0 0 rg /G3 gs 10 10 40 40 re f 0 0 1 rg 30 30 40 40 re f",
        );
        let bytes = one_page(
            "/G4 gs /X5 Do 0 1 0 rg 150 10 20 20 re f",
            "<< /XObject << /X5 5 0 R >> /ExtGState << /G4 << /ca 0.5 >> >> >>",
            &[form],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 2, "{:?}", imp.warnings);
        let g = &p.shapes[0];
        let ShapeKind::Group { children } = &g.kind else {
            panic!("{:?}", g.kind);
        };
        assert_eq!(children.len(), 2);
        assert!(children.iter().all(|c| (c.opacity - 1.0).abs() < 1e-9));
        assert!((g.opacity - 0.5).abs() < 1e-9, "{}", g.opacity);
        assert!(g.group_look.is_some_and(|l| l.as_one), "{:?}", g.group_look);
        // After the group, the page's own alpha as set.
        assert!((p.shapes[1].opacity - 0.5).abs() < 1e-9);
    }

    /// A blend mode set by a graphics state goes in as the object's
    /// merge, and a transparency group drawn under one comes in as one
    /// group with it (its content's own Normal inside); both were left
    /// out, so a multiplied shadow came in as a flat dark shape.
    #[test]
    fn a_blend_mode_comes_in_as_the_merge() {
        use tracedraw_core::live::{Effect, MergeMode};
        let merge_of = |s: &Shape| {
            s.effects.iter().find_map(|e| match e {
                Effect::Transparency { merge, .. } => Some(*merge),
                _ => None,
            })
        };
        let form = stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Group << /Type /Group /S /Transparency /I true >> /Resources << /ExtGState << /G3 << /BM /Normal >> >> >>",
            "1 1 1 rg /G3 gs 10 10 40 40 re f 1 1 0 rg 30 30 40 40 re f",
        );
        let bytes = one_page(
            "/GM gs 1 0 0 rg 0 0 50 50 re f /GD gs /X5 Do /GN gs 0 1 0 rg 150 10 20 20 re f",
            "<< /XObject << /X5 5 0 R >> /ExtGState << /GM << /BM /Multiply >> /GD << /BM [/Bogus /Difference] >> /GN << /BM /Normal >> >> >>",
            &[form],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        // What lies up to the last blended object is one group drawn as
        // one, so the blends mix with the page's objects only (#5887).
        assert_eq!(p.shapes.len(), 2, "{:?}", imp.warnings);
        assert!(p.shapes[0].group_look.is_some_and(|l| l.as_one));
        let ShapeKind::Group { children: page } = &p.shapes[0].kind else {
            panic!("{:?}", p.shapes[0].kind);
        };
        assert_eq!(page.len(), 2);
        assert_eq!(merge_of(&page[0]), Some(MergeMode::Multiply));
        let g = &page[1];
        assert_eq!(merge_of(g), Some(MergeMode::Difference));
        let ShapeKind::Group { children } = &g.kind else {
            panic!("{:?}", g.kind);
        };
        assert!(children.iter().all(|c| merge_of(c).is_none()));
        assert_eq!(merge_of(&p.shapes[1]), None, "Normal again");
    }

    #[test]
    fn paint_at_alpha_zero_leaves_no_invisible_object() {
        // Canva lays see-through boxes (ca 0) over its pictures (#2640).
        let bytes = one_page(
            "0 0 0 rg 0 0 50 50 re f /G0 gs 60 0 40 40 re f \
             1 0 0 RG 5 w 0 60 40 40 re B /G1 gs 0 0 1 rg 60 60 30 30 re B",
            "<< /ExtGState << /G0 << /ca 0 >> /G1 << /ca 1 /CA 0 >> >> >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 3, "{:?}", imp.warnings);
        assert!(matches!(p.shapes[0].fill, Fill::Solid(_)));
        // Fill at alpha 0 and a red outline: only the outline, seen.
        assert!(matches!(p.shapes[1].fill, Fill::None));
        assert!(p.shapes[1].stroke.is_some());
        assert!((p.shapes[1].opacity - 1.0).abs() < 1e-9);
        // Outline at alpha 0: only the blue fill.
        assert!(matches!(p.shapes[2].fill, Fill::Solid(_)));
        assert!(p.shapes[2].stroke.is_none());
        assert!((p.shapes[2].opacity - 1.0).abs() < 1e-9);
    }

    /// A circle as four curves, counter-clockwise from its right end, for
    /// the content streams of the clip tests.
    fn circle_ops(cx: f64, cy: f64, r: f64) -> String {
        let k = 0.552_284_75 * r;
        format!(
            "{} {cy} m {} {} {} {} {cx} {} c {} {} {} {} {} {cy} c {} {} {} {} {cx} {} c {} {} {} {} {} {cy} c h",
            cx + r,
            cx + r, cy + k, cx + k, cy + r, cy + r,
            cx - k, cy + r, cx - r, cy + k, cx - r,
            cx - r, cy - k, cx - k, cy - r, cy - r,
            cx + k, cy - r, cx + r, cy - k, cx + r,
        )
    }

    /// The clip frames of a page, each with its frame's path and the
    /// number of objects it holds.
    fn clip_frames(p: &ImportedPage) -> Vec<(BezPath, usize)> {
        p.shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::ClipFrame { frame, contents } => {
                    Some((frame.page_path(), contents.len()))
                }
                _ => None,
            })
            .collect()
    }

    /// Whether a point given in points falls in a path (mm) under the
    /// even-odd rule, the way TraceDraw fills curves.
    fn covers(path: &BezPath, x_pt: f64, y_pt: f64) -> bool {
        path.winding(Point::new(x_pt * PT_MM, y_pt * PT_MM)) % 2 != 0
    }

    /// Lines clipped by a circle all go in one clip frame whose frame is
    /// the circle, the ones inside the circle's square box but outside the
    /// circle too (they were left unclipped, every other line had a frame
    /// of its own, #1616); lines that miss the circle are dropped and an
    /// object after the clip's `Q` stays outside.
    #[test]
    fn objects_under_one_clip_share_one_frame() {
        let mut content = String::from("1 1 0 rg ");
        content.push_str(&circle_ops(100.0, 50.0, 40.0));
        content.push_str(" f q ");
        content.push_str(&circle_ops(100.0, 50.0, 40.0));
        content.push_str(" W n 0 G 6 w ");
        for i in 0..6 {
            let x = 50.0 + 20.0 * i as f64;
            content.push_str(&format!(
                "{x} 0 m {} 100 l S {} 0 m {x} 100 l S ",
                x + 40.0,
                x + 40.0
            ));
        }
        // Inside the circle's box, outside the circle: its corner.
        content.push_str("63 13 m 66 16 l S Q 0 0 1 rg 0 0 10 10 re f");
        let bytes = one_page(&content, "<< >>", &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        let frames = clip_frames(p);
        assert_eq!(frames.len(), 1, "{:?}", imp.warnings);
        let (frame, n) = &frames[0];
        // Ten lines cross the circle, the last two miss it, plus the
        // corner line.
        assert_eq!(*n, 11);
        assert!(covers(frame, 100.0, 50.0) && covers(frame, 139.0, 50.0));
        assert!(!covers(frame, 63.0, 13.0) && !covers(frame, 141.0, 50.0));
        // The disc, the frame, the square after it.
        assert_eq!(p.shapes.len(), 3);
        assert!(matches!(p.shapes[2].kind, ShapeKind::Path { .. }));
    }

    /// A clip whose outline is drawn twice under the nonzero rule, ending
    /// with a lone `m` (as one producer writes it), clips to the disc: read
    /// even-odd the doubled outline cancelled out and nothing was clipped.
    /// A nonzero star keeps its middle (#1616).
    #[test]
    fn nonzero_clips_keep_their_nonzero_area() {
        let c = circle_ops(100.0, 50.0, 40.0);
        let content = format!("q {c} {c} 140 50 m W n 0 G 6 w 40 0 m 160 100 l S Q");
        let bytes = one_page(&content, "<< >>", &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let frames = clip_frames(&imp.pages[0]);
        assert_eq!(frames.len(), 1, "{:?}", imp.warnings);
        assert!(covers(&frames[0].0, 100.0, 50.0));
        assert!(covers(&frames[0].0, 135.0, 50.0));
        assert!(!covers(&frames[0].0, 145.0, 50.0));

        // A five-pointed star drawn in one stroke: under `W` its middle
        // is inside (winding 2), under `W*` it is a hole.
        let pts: Vec<(f64, f64)> = (0..5)
            .map(|i| {
                let a = std::f64::consts::FRAC_PI_2 + i as f64 * 4.0 * std::f64::consts::PI / 5.0;
                (100.0 + 45.0 * a.cos(), 50.0 + 45.0 * a.sin())
            })
            .collect();
        let mut star = format!("{} {} m", pts[0].0, pts[0].1);
        for (x, y) in &pts[1..] {
            star.push_str(&format!(" {x} {y} l"));
        }
        star.push_str(" h");
        for (op, middle) in [("W", true), ("W*", false)] {
            let content = format!("q {star} {op} n 0 0 1 rg 0 0 200 100 re f Q");
            let bytes = one_page(&content, "<< >>", &[]);
            let imp = parse(&bytes, &mut ids).expect("parse");
            let frames = clip_frames(&imp.pages[0]);
            assert_eq!(frames.len(), 1, "{op} {:?}", imp.warnings);
            assert_eq!(covers(&frames[0].0, 100.0, 50.0), middle, "{op}");
            // A point of the star is inside either way.
            assert!(covers(&frames[0].0, 100.0, 90.0), "{op}");
        }
    }

    /// Clips nest: a second `W` inside a `q` clips to the overlap of both
    /// (here two discs, their lens), `Q` brings the first one back, and a
    /// clip that leaves nothing hides what is drawn under it.
    #[test]
    fn nested_clips_intersect_and_restore() {
        let a = circle_ops(80.0, 50.0, 40.0);
        let b = circle_ops(120.0, 50.0, 40.0);
        let content = format!(
            "q {a} W n q {b} W n 0 0 1 rg 0 0 200 100 re f Q 1 0 0 rg 0 0 200 100 re f Q \
             q 0 0 20 20 re W n 180 80 20 20 re W n 0 g 0 0 200 100 re f Q"
        );
        let bytes = one_page(&content, "<< >>", &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        let frames = clip_frames(p);
        assert_eq!(frames.len(), 2, "{:?}", imp.warnings);
        assert_eq!(p.shapes.len(), 2);
        let lens = &frames[0].0;
        assert!(covers(lens, 100.0, 50.0));
        assert!(!covers(lens, 50.0, 50.0) && !covers(lens, 150.0, 50.0));
        let first = &frames[1].0;
        assert!(covers(first, 50.0, 50.0) && !covers(first, 150.0, 50.0));
    }

    /// A rectangle clip round an object changes nothing and makes no frame,
    /// unless the object's stroke reaches past it; an object outside the
    /// clip is dropped, one whose stroke reaches in is kept.
    #[test]
    fn rectangle_clips_judge_objects_by_their_ink() {
        let content = "q 10 10 180 80 re W n 0 G \
             1 w 20 20 m 60 20 l S \
             10 w 20 50 m 189 50 l S \
             1 w 195 20 m 195 80 l S \
             10 w 192 20 m 192 80 l S Q";
        let bytes = one_page(content, "<< >>", &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 2, "{:?}", imp.warnings);
        assert!(matches!(p.shapes[0].kind, ShapeKind::Path { .. }));
        match &p.shapes[1].kind {
            ShapeKind::ClipFrame { contents, .. } => assert_eq!(contents.len(), 2),
            other => panic!("{other:?}"),
        }
    }

    /// An object filled with a tiling pattern between two objects under
    /// the same clip keeps the three in one frame: the tile's own content
    /// does not close it.
    #[test]
    fn a_pattern_fill_does_not_split_a_clip_frame() {
        let tile = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10",
            "0 0 1 rg 0 0 5 5 re f",
        );
        let c = circle_ops(100.0, 50.0, 40.0);
        let content = format!(
            "q {c} W n 1 0 0 rg 50 0 100 100 re f /Pattern cs /P scn 50 0 100 100 re f 0 g 50 0 100 100 re f Q"
        );
        let bytes = one_page(&content, "<< /Pattern << /P 5 0 R >> >>", &[tile]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 1, "{:?}", imp.warnings);
        assert_eq!(clip_frames(p)[0].1, 3);
    }

    /// A tiling pattern whose tile paints with the pattern itself (a
    /// damaged or hostile file) is bounded like forms inside forms: the
    /// tile was drawn with a fixed depth whatever asked for it, so the
    /// pattern drew its tile, whose content asked for the pattern again,
    /// without end, until the stack ran out and the program closed. The
    /// tile's shapes still come through, once per level up to the bound.
    #[test]
    fn a_pattern_painting_with_itself_is_bounded() {
        let tile = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << /Pattern << /P 5 0 R >> >>",
            "0 0 1 rg 0 0 5 5 re f /Pattern cs /P scn 0 0 10 10 re f",
        );
        let bytes = one_page(
            "/Pattern cs /P scn 0 0 100 100 re f",
            "<< /Pattern << /P 5 0 R >> >>",
            &[tile],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 1, "{:?}", imp.warnings);
        assert!(
            matches!(p.shapes[0].fill, Fill::Pattern(_)),
            "{:?}",
            p.shapes[0].fill
        );
        assert!(imp.warnings.iter().any(|w| w.contains("nested too deep")));
        // A pattern used from a form inside a form is still read.
        let form = stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /Pattern << /P 6 0 R >> >>",
            "/Pattern cs /P scn 0 0 100 100 re f",
        );
        let tile = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10",
            "0 0 1 rg 0 0 5 5 re f",
        );
        let bytes = one_page("/Fx Do", "<< /XObject << /Fx 5 0 R >> >>", &[form, tile]);
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 1, "{:?}", imp.warnings);
        assert!(matches!(p.shapes[0].fill, Fill::Pattern(_)));
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    }

    /// A tiling pattern placed away from the origin by its matrix, and
    /// chosen after a `cm` that scales the text, keeps its tiles at the
    /// size and place its matrix gives from the page: the tile's content
    /// was moved by the pattern's matrix a second time, out of its own
    /// tile, and the tiles were scaled by the `cm`, so text filled with
    /// a gradient picture came out with no gradient (#4632).
    #[test]
    fn a_tiling_pattern_keeps_its_place_and_size() {
        let tile = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 10] \
             /XStep 20 /YStep 10 /Matrix [1 0 0 1 40 30]",
            "0 0 1 rg 0 0 20 10 re f",
        );
        let bytes = one_page(
            "q 3 0 0 3 0 0 cm /Pattern cs /P scn 10 5 10 5 re f Q",
            "<< /Pattern << /P 5 0 R >> >>",
            &[tile],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let p = &imp.pages[0];
        assert_eq!(p.shapes.len(), 1, "{:?}", imp.warnings);
        let Fill::Pattern(tracedraw_core::Pattern::Vector {
            shapes,
            tile,
            placement,
        }) = &p.shapes[0].fill
        else {
            panic!("{:?}", p.shapes[0].fill);
        };
        assert!((tile.width - 20.0 * PT_MM).abs() < 1e-6, "{tile:?}");
        assert!((tile.height - 10.0 * PT_MM).abs() < 1e-6, "{tile:?}");
        assert!((placement.offset_x - 40.0 * PT_MM).abs() < 1e-6);
        assert!((placement.offset_y - 30.0 * PT_MM).abs() < 1e-6);
        // The tile's square fills its own tile, not a place 40 pt away.
        let b = shapes[0].bounds();
        assert!(b.x0.abs() < 1e-6 && b.y0.abs() < 1e-6, "{b:?}");
        assert!((b.x1 - 20.0 * PT_MM).abs() < 1e-6, "{b:?}");
        assert!((b.y1 - 10.0 * PT_MM).abs() < 1e-6, "{b:?}");
    }

    /// A PDF in RGB colours, clipped ones too, opens as an RGB document,
    /// and one in CMYK colours as a CMYK one, so a .cdr saved from it
    /// keeps its colour model (#3917).
    #[test]
    fn an_rgb_pdf_opens_as_an_rgb_document() {
        use tracedraw_core::document::PrimaryColorMode;
        let mode = |content: &str| {
            let mut ids = IdSource::default();
            let imp = parse(&one_page(content, "<< >>", &[]), &mut ids).expect("parse");
            to_document(imp, "mode").metadata.primary_color_mode
        };
        let clipped = "q 0 0 50 50 re W n 1 0 0 rg 0 0 100 100 re f Q 0 0 1 rg 60 60 10 10 re f";
        assert_eq!(mode(clipped), PrimaryColorMode::Rgb);
        assert_eq!(mode("0 1 0 0 k 0 0 100 100 re f"), PrimaryColorMode::Cmyk);
    }

    /// A shading painted through text drawn as a clip (render mode 7):
    /// the text, filled with the shading, not a box 10 m wide behind the
    /// page (#5580: "SON" on a 50 by 60 mm label).
    #[test]
    fn a_shading_through_clipping_text_fills_the_text() {
        let res = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> \
                   /Shading << /Sh0 << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 90 0 100] /Extend [true true] \
                   /Function << /FunctionType 2 /Domain [0 1] /C0 [0.6 0.4 0.1] /C1 [0.9 0.8 0.5] /N 1 >> >> >> >>";
        let bytes = one_page(
            "0 0 0 rg 0 0 141 170 re f q BT 7 Tr 1 0 0 1 58 91 Tm /F1 10.7 Tf (SON) Tj ET 3 Tr /Sh0 sh Q \
             BT 0 0 0 rg 1 0 0 1 40 80 Tm /F1 4 Tf (AFTER) Tj ET",
            res,
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 3, "{shapes:#?}");
        let text = |s: &Shape| match &s.kind {
            ShapeKind::Text { spans, .. } => spans[0].text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(&shapes[1]), "SON");
        let Fill::Fountain(f) = &shapes[1].fill else {
            panic!("{:?}", shapes[1].fill);
        };
        assert!((f.angle - 90.0).abs() < 1e-6, "{}", f.angle);
        // The clip ends with the state: the next text is plain.
        assert_eq!(text(&shapes[2]), "AFTER");
        assert!(matches!(shapes[2].fill, Fill::Solid(_)));
        assert!(imp.warnings.iter().all(|w| !w.contains("shading")), "{:?}", imp.warnings);
        assert_ne!(shapes[1].id, shapes[2].id);
    }

    /// A picture painted through text drawn as a clip (render mode 7)
    /// shows only inside the letters, not as a whole sheet over the page
    /// (#6808: white boxes over a photo where titles were).
    #[test]
    fn a_picture_through_clipping_text_shows_only_in_the_letters() {
        let res = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> \
                   /XObject << /Im1 5 0 R >> >>";
        let bytes = one_page(
            "q BT 7 Tr 1 0 0 1 10 40 Tm /F1 20 Tf (TITLE) Tj ET q 100 0 0 100 0 0 cm /Im1 Do Q Q \
             q 50 0 0 50 0 0 cm /Im1 Do Q",
            res,
            &["<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 3 >>\nstream\nABC\nendstream".to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 2, "{shapes:#?}");
        let ShapeKind::ClipFrame { frame, contents } = &shapes[0].kind else {
            panic!("{:?}", shapes[0].kind);
        };
        let ShapeKind::Text { spans, .. } = &frame.kind else {
            panic!("{:?}", frame.kind);
        };
        assert_eq!(spans[0].text, "TITLE");
        assert_eq!(contents.len(), 1);
        assert!(matches!(contents[0].kind, ShapeKind::Bitmap { .. }), "{:?}", contents[0].kind);
        assert_ne!(frame.id, contents[0].id);
        // The clip ends with the state: the next picture is plain.
        assert!(matches!(shapes[1].kind, ShapeKind::Bitmap { .. }), "{:?}", shapes[1].kind);
    }

    #[test]
    fn axial_shading_pattern_becomes_a_fountain() {
        let bytes = one_page(
            "/Pattern cs /P1 scn 0 0 100 100 re f",
            "<< /Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >> >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let s = &imp.pages[0].shapes[0];
        match &s.fill {
            Fill::Fountain(f) => {
                assert_eq!(f.kind, FountainKind::Linear);
                assert_eq!(f.stops.len(), 2);
                assert_eq!(
                    f.stops[0].color,
                    Color::Rgb {
                        r: 1.0,
                        g: 0.0,
                        b: 0.0
                    }
                );
                assert!(f.angle.abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A gradient whose function is a PostScript calculator program, and
    /// one in a Separation space whose tint transform is one, keep their
    /// colours (#4283: a yellow gradient came in as one grey).
    #[test]
    fn calculator_functions_keep_a_gradients_colours() {
        let yellow = stream(
            "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1 0 1]",
            "{ 0 exch 0 exch 0 }",
        );
        let tint = stream(
            "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1 0 1]",
            "{ dup 0 mul exch dup 0.2 mul exch dup 1 mul exch 0 mul }",
        );
        let bytes = one_page(
            "/Pattern cs /P1 scn 0 0 100 100 re f /Pattern cs /P2 scn 100 0 100 100 re f",
            "<< /Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 100 0] /Function 5 0 R >> >> \
             /P2 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace [/Separation /Gold /DeviceCMYK 6 0 R] /Coords [100 0 200 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> >> >> >>",
            &[yellow, tint],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        let Fill::Fountain(f) = &shapes[0].fill else {
            panic!("{:?}", shapes[0].fill);
        };
        let last = f.stops.last().unwrap().color;
        assert_eq!(
            last,
            Color::Cmyk {
                c: 0.0,
                m: 0.0,
                y: 1.0,
                k: 0.0
            },
            "{:?}",
            f.stops
        );
        assert_eq!(imp.inks.len(), 1);
        let cmyk = imp.inks[0].cmyk;
        assert!(
            cmyk[0].abs() < 1e-6 && (cmyk[1] - 0.2).abs() < 1e-6 && (cmyk[2] - 1.0).abs() < 1e-6,
            "{cmyk:?}"
        );
    }

    /// A lattice-form shading (type 5), painted with `sh` and as a
    /// pattern, comes in as a mesh fill with its vertices' colours where
    /// they lie (#6896: it came in flat grey).
    #[test]
    fn a_lattice_shading_comes_in_as_a_mesh_fill() {
        // Two rows of two vertices, 8 bits each: x, y, r, g, b; 127 is
        // full (the decode range reaches 255/127).
        let v = |x: u8, y: u8, r: u8, g: u8, b: u8| [x, y, r, g, b];
        let data: Vec<u8> = [
            v(0, 0, 127, 0, 0),
            v(100, 0, 0, 0, 127),
            v(0, 100, 0, 127, 0),
            v(100, 100, 127, 127, 127),
        ]
        .concat();
        let data = String::from_utf8(data).expect("ascii");
        let hi = 255.0 / 127.0;
        let lattice = stream(
            &format!(
                "/ShadingType 5 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
                 /VerticesPerRow 2 /Decode [0 255 0 255 0 {hi} 0 {hi} 0 {hi}]"
            ),
            &data,
        );
        let bytes = one_page(
            "q 0 0 100 100 re W n /Sh0 sh Q /Pattern cs /P1 scn 0 0 100 100 re f",
            "<< /Shading << /Sh0 5 0 R >> /Pattern << /P1 << /PatternType 2 /Shading 5 0 R >> >> >>",
            &[lattice],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 2, "{shapes:?}");
        for s in shapes {
            let Fill::Mesh(m) = &s.fill else {
                panic!("{:?}", s.fill);
            };
            assert_eq!((m.rows, m.cols), (1, 1));
            let red = Color::Rgb { r: 1.0, g: 0.0, b: 0.0 };
            let near = |a: Color, b: Color| {
                let (a, b) = (a.to_rgb_f32(), b.to_rgb_f32());
                (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>() < 0.02
            };
            assert!(near(m.nodes[0].color, red), "{:?}", m.nodes[0].color);
            assert!(near(m.nodes[1].color, Color::Rgb { r: 0.0, g: 0.0, b: 1.0 }));
            // The far corner lies 100 pt from the first, on the page.
            let d = m.nodes[3].pos - m.nodes[0].pos;
            let side = 100.0 * PT_MM;
            assert!((d.x.abs() - side).abs() < 1e-6 && (d.y.abs() - side).abs() < 1e-6, "{d:?}");
        }
    }

    /// A function-based shading whose calculator takes two inputs, as a
    /// browser prints a reflected or repeated gradient: the colours run
    /// along the first input (or out from the origin) and repeat over the
    /// domain. Its two inputs were read as one: black to white.
    #[test]
    fn a_function_shading_of_a_repeating_gradient_keeps_its_colours() {
        // Reflected: red at whole even x, blue at whole odd x.
        let linear = stream(
            "/FunctionType 4 /Domain [-2 3 0 1] /Range [0 1 0 1 0 1]",
            "{ pop abs dup truncate dup cvi 2 mod 0 gt 3 1 roll sub exch { 1 exch sub } if dup 1 exch sub exch 0 exch }",
        );
        // Repeated from the origin: black at each whole distance, white
        // just before it.
        let radial = stream(
            "/FunctionType 4 /Domain [-3 3 -3 3] /Range [0 1 0 1 0 1]",
            "{ dup mul exch dup mul add sqrt dup truncate sub dup dup }",
        );
        let bytes = one_page(
            "/Pattern cs /P1 scn 0 0 100 100 re f /Pattern cs /P2 scn 100 0 100 100 re f",
            "<< /Pattern << /P1 << /PatternType 2 /Matrix [20 0 0 100 40 0] /Shading << /ShadingType 1 /ColorSpace /DeviceRGB /Domain [-2 3 0 1] /Function 5 0 R >> >> \
             /P2 << /PatternType 2 /Matrix [15 0 0 15 150 50] /Shading << /ShadingType 1 /ColorSpace /DeviceRGB /Domain [-3 3 -3 3] /Function 6 0 R >> >> >> >>",
            &[linear, radial],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 2, "{:?}", imp.warnings);
        let colour = |s: &Shape, x: f64, y: f64| {
            let Fill::Fountain(f) = &s.fill else {
                panic!("{:?}", s.fill);
            };
            let b = s.bounds();
            let t = f.param_at(b, Point::new(x * PT_MM, y * PT_MM)).expect("a run");
            f.color_at(t).to_rgb8()
        };
        let Fill::Fountain(f) = &shapes[0].fill else {
            panic!("{:?}", shapes[0].fill);
        };
        assert_eq!(f.kind, FountainKind::Linear);
        assert!(f.stops.len() < 40, "{}", f.stops.len());
        // x = 0 at 40 pt, one unit every 20 pt.
        for (x, want) in [(40.0, [255, 0, 0]), (60.0, [0, 0, 255]), (70.0, [128, 0, 128]), (80.0, [255, 0, 0]), (20.0, [0, 0, 255])] {
            let got = colour(&shapes[0], x, 50.0);
            assert!(got.iter().zip(want).all(|(g, w)| (i32::from(*g) - w).abs() <= 6), "{x}: {got:?}");
        }
        let Fill::Fountain(f) = &shapes[1].fill else {
            panic!("{:?}", shapes[1].fill);
        };
        assert_eq!(f.kind, FountainKind::Radial);
        // Centre at (150, 50), one unit every 15 pt: half way through the
        // second ring at 22.5 pt from the centre.
        let got = colour(&shapes[1], 172.5, 50.0);
        assert!(got.iter().all(|g| (i32::from(*g) - 128).abs() <= 8), "{got:?}");
        let got = colour(&shapes[1], 150.0, 50.0 + 15.0 * 0.25);
        assert!(got.iter().all(|g| (i32::from(*g) - 64).abs() <= 8), "{got:?}");
    }

    /// Text filled with a gradient pattern keeps the gradient, in a text
    /// and as curves alike (#4283: gold titles came in grey).
    #[test]
    fn text_filled_with_a_gradient_keeps_it() {
        let res = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> \
             /Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 40 0 60] /Function << /FunctionType 2 /Domain [0 1] /C0 [0.6 0.45 0.1] /C1 [1 0.85 0.4] /N 1 >> >> >> >> >>";
        let bytes = one_page(
            "/Pattern cs /P1 scn BT /F1 20 Tf 20 40 Td (Gold) Tj ET 0 g BT /F1 20 Tf 20 10 Td (Plain) Tj ET",
            res,
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<&tracedraw_core::Shape> = imp.pages[0]
            .shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .collect();
        assert_eq!(texts.len(), 2, "{:?}", imp.warnings);
        let Fill::Fountain(f) = &texts[0].fill else {
            panic!("{:?}", texts[0].fill);
        };
        assert_eq!(f.stops.len(), 2);
        assert_eq!(texts[1].fill, Fill::Solid(Color::Gray { v: 0.0 }));
    }

    /// An outline drawn with a gradient pattern keeps the gradient as the
    /// outline's own fill, on a path and on a text alike: it came in as
    /// the gradient's first colour (a red outline running to blue came
    /// in all red). A plain outline after it stays plain.
    #[test]
    fn a_gradient_outline_keeps_its_gradient() {
        let res = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> \
             /Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [10 0 110 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> >> >>";
        let bytes = one_page(
            "/Pattern CS /P1 SCN 8 w 10 10 100 60 re S 1 Tr BT /F1 20 Tf 20 80 Td (Line) Tj ET 0 G 0 Tr 10 120 m 110 120 l S",
            res,
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        let outlined: Vec<&Stroke> = shapes.iter().filter_map(|s| s.stroke.as_ref()).collect();
        assert_eq!(outlined.len(), 3, "{shapes:?}");
        for st in &outlined[..2] {
            let Some(f) = st.fill.as_deref() else {
                panic!("{st:?}");
            };
            let Fill::Fountain(f) = f else {
                panic!("{f:?}");
            };
            assert_eq!(f.stops.first().unwrap().color.to_rgb8(), [255, 0, 0]);
            assert_eq!(f.stops.last().unwrap().color.to_rgb8(), [0, 0, 255]);
        }
        assert!(outlined[2].fill.is_none(), "{:?}", outlined[2]);
        assert!(matches!(shapes[0].fill, Fill::None), "{:?}", shapes[0].fill);
    }

    /// A damaged file opens without taking the program down: a gradient
    /// whose function gives no number (a negative exponent at 0 makes 0
    /// times infinity) has its colours read as no ink, so every output
    /// has a colour for them (the screen colour conversion went round
    /// for ever on a component that is not a number); segments before
    /// any start point begin their path where they start, instead of a
    /// path that cannot hold them.
    #[test]
    fn a_damaged_file_opens_without_a_crash() {
        let bytes = one_page(
            "/Pattern cs /P1 scn 0 0 100 100 re f 1 0 0 RG 10 10 l 60 10 l 60 40 l S 20 20 30 30 40 40 c S 5 5 6 6 v 7 7 8 8 y S",
            "<< /Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [1 0 1] /N -1 >> >> >> >> >>",
            &[],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let page = &imp.pages[0];
        assert!(page.shapes.len() >= 2, "{:?}", imp.warnings);
        let Fill::Fountain(f) = &page.shapes[0].fill else {
            panic!("{:?}", page.shapes[0].fill);
        };
        for stop in &f.stops {
            let Color::Rgb { r, g, b } = stop.color else {
                panic!("{:?}", stop.color);
            };
            assert!(
                r.is_finite() && g.is_finite() && b.is_finite(),
                "{:?}",
                stop.color
            );
            let _ = stop.color.to_rgb8();
        }
        let doc = to_document(imp, "damaged");
        let _ = crate::svg::page_to_svg(&doc, 0);
        let _ = crate::pdf::document_to_pdf(&doc);
    }

    /// Separation, DeviceN and Indexed colours read as the PDF reference
    /// gives them: a tint of 1 is full ink (the registration colour for
    /// `All`, a process ink for its own name, the spot ink otherwise,
    /// one ink per name), `None` paints nothing, an index picks its
    /// table entry (#1703).
    #[test]
    fn separation_devicen_and_indexed_colors() {
        let content = "/CS0 CS 1 SCN 10 10 m 50 10 l S \
             /CS1 CS 1 SCN 10 20 m 50 20 l S \
             /CS2 cs 0.4 scn 0 0 10 10 re f \
             0 0 1 rg /CS3 CS 1 SCN 20 0 10 10 re B \
             /CS4 cs 1 scn 40 0 10 10 re f \
             /CS5 cs 0.5 1 scn 60 0 10 10 re f \
             /CS6 cs 80 0 10 10 re f";
        let resources = "<< /ColorSpace << \
             /CS0 [/Separation /All /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>] \
             /CS1 [/Separation /Cyan /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 0 0 0] /N 1 >>] \
             /CS2 [/Separation /Warm#20Red /DeviceRGB << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [1 0 0] /N 1 >>] \
             /CS3 [/Separation /None /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >>] \
             /CS4 [/Indexed /DeviceRGB 1 <FF000000FF00>] \
             /CS5 [/DeviceN [/Cyan /Black] /DeviceCMYK << /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1] >>] \
             /CS6 [/DeviceN [/Warm#20Red] /DeviceRGB << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [1 0 0] /N 1 >>] \
             >> >>";
        let bytes = one_page(content, resources, &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let s = &imp.pages[0].shapes;
        assert_eq!(s.len(), 7, "{:?}", imp.warnings);
        let stroke = |i: usize| s[i].stroke.as_ref().map(|st| st.color);
        let fill = |i: usize| match s[i].fill {
            Fill::Solid(c) => Some(c),
            _ => None,
        };
        assert_eq!(stroke(0), Some(Color::Registration));
        assert_eq!(
            stroke(1),
            Some(Color::Cmyk {
                c: 1.0,
                m: 0.0,
                y: 0.0,
                k: 0.0
            })
        );
        assert_eq!(imp.inks.len(), 1, "{:?}", imp.inks);
        let ink = &imp.inks[0];
        assert_eq!(ink.name, "Warm Red");
        let red = Color::Rgb {
            r: 1.0,
            g: 0.0,
            b: 0.0,
        };
        let Color::Cmyk { c, m, y, k } = red.convert_to("CMYK") else {
            panic!("CMYK");
        };
        assert_eq!(ink.cmyk, [c, m, y, k]);
        assert_eq!(fill(2), Some(ink.color(0.4)));
        // `None` never marks: the stroke goes, the fill stays.
        assert_eq!(stroke(3), None);
        assert_eq!(
            fill(3),
            Some(Color::Rgb {
                r: 0.0,
                g: 0.0,
                b: 1.0
            })
        );
        assert_eq!(
            fill(4),
            Some(Color::Rgb {
                r: 0.0,
                g: 1.0,
                b: 0.0
            })
        );
        assert_eq!(
            fill(5),
            Some(Color::Cmyk {
                c: 0.5,
                m: 0.0,
                y: 0.0,
                k: 1.0
            })
        );
        // A DeviceN space of one colourant is its Separation; `cs` starts
        // at full tint.
        assert_eq!(fill(6), Some(ink.color(1.0)));
        // The ink comes into the document.
        let doc = to_document(imp, "spots");
        assert_eq!(doc.inks.len(), 1);
        assert_eq!(doc.inks[0].name, "Warm Red");
    }

    /// A spot ink whose stand-in is given in a Lab space reads L* from 0
    /// to 100 and a*, b* as they are, not as RGB: a dark red and a cream
    /// came out white, and the artwork vanished on a white page (#5095).
    #[test]
    fn spot_ink_with_a_lab_stand_in() {
        let content = "/CS0 cs 1 scn 0 0 10 10 re f /CS1 cs 1 scn 20 0 10 10 re f /CS2 cs 50 0 0 sc 40 0 10 10 re f";
        let resources = "<< /ColorSpace << \
             /CS0 [/Separation /PANTONE#201815#20C [/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>] << /FunctionType 2 /Domain [0 1] /C0 [100 0 0] /C1 [29.8 38 20] /N 1 >>] \
             /CS1 [/Separation /Cream [/Lab << /WhitePoint [0.9642 1 0.8249] >>] << /FunctionType 2 /Domain [0 1] /C0 [100 0 0] /C1 [92.5 2 7] /N 1 >>] \
             /CS2 [/Lab << /WhitePoint [0.9642 1 0.8249] >>] \
             >> >>";
        let bytes = one_page(content, resources, &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        assert_eq!(imp.inks.len(), 2, "{:?}", imp.warnings);
        let rgb = |cmyk: [f32; 4]| {
            Color::Cmyk { c: cmyk[0], m: cmyk[1], y: cmyk[2], k: cmyk[3] }.to_rgb8()
        };
        let [r, g, b] = rgb(imp.inks[0].cmyk);
        assert!(r > 80 && r < 180 && g < 70 && b < 80, "dark red: {r} {g} {b}");
        let [r, g, b] = rgb(imp.inks[1].cmyk);
        assert!(r > 200 && g > 200 && b > 180 && b < r, "cream: {r} {g} {b}");
        // A plain Lab colour: L* 50 is a middle grey.
        let Fill::Solid(c) = imp.pages[0].shapes[2].fill else {
            panic!("solid fill");
        };
        let [r, g, b] = c.to_rgb8();
        assert!((110..=125).contains(&r) && r == g && g.abs_diff(b) <= 2, "grey: {r} {g} {b}");
    }

    /// A one-bit picture in a Separation space: 0 is no ink (white), 1
    /// full ink, not the other way round (#1703); its ink stays out of the
    /// drawing's inks, the picture keeping its pixels.
    #[test]
    fn separation_picture_tints_are_ink() {
        // '@' = 0b0100_0000: the first pixel 0, the second 1.
        let bytes = one_page(
            "q 20 0 0 10 10 10 cm /Im1 Do Q",
            "<< /XObject << /Im1 5 0 R >> >>",
            &["<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace [/Separation /Gold /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.2 0.8 0.1] /N 1 >>] /BitsPerComponent 1 /Length 1 >>\nstream\n@\nendstream".to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        assert!(imp.inks.is_empty(), "{:?}", imp.inks);
        let ShapeKind::Bitmap { png, .. } = &imp.pages[0].shapes[0].kind else {
            panic!("{:?}", imp.pages[0].shapes[0].kind);
        };
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        let px = pm.pixels();
        assert_eq!((px[0].red(), px[0].green(), px[0].blue()), (255, 255, 255));
        let gold = Color::Cmyk {
            c: 0.0,
            m: 0.2,
            y: 0.8,
            k: 0.1,
        }
        .to_rgb8();
        assert_eq!([px[1].red(), px[1].green(), px[1].blue()], gold);
    }

    /// A fax-compressed (CCITT Group 4) black and white picture, as a
    /// scanned page is stored, was not read and went missing (#4644). The
    /// picture: 8 x 2, the first row white then black, the second black.
    #[test]
    fn fax_compressed_pictures_are_read() {
        let g4: &[u8] = &[0x36, 0xc9, 0xa8, 0xa0, 0x02, 0x00, 0x20];
        let read = |parms: &str| {
            let mut image = format!(
                "<< /Type /XObject /Subtype /Image /Width 8 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 8 /Rows 2 {parms} >> /Length {} >>\nstream\n",
                g4.len()
            )
            .into_bytes();
            image.extend_from_slice(g4);
            image.extend_from_slice(b"\nendstream");
            let bytes = pdf_bin(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_vec(),
                stream("", "q 80 0 0 20 10 10 cm /Im1 Do Q").into_bytes(),
                image,
            ]);
            let mut ids = IdSource::default();
            let imp = parse(&bytes, &mut ids).expect("parse");
            let ShapeKind::Bitmap { png, .. } = &imp.pages[0].shapes[0].kind else {
                panic!("{:?} {:?}", imp.pages[0].shapes.first().map(|s| &s.kind), imp.warnings);
            };
            let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
            pm.pixels().iter().map(|p| p.red()).collect::<Vec<_>>()
        };
        let px = read("");
        assert_eq!(px.len(), 16);
        assert_eq!(&px[..8], &[255, 255, 255, 255, 0, 0, 0, 0]);
        assert!(px[8..].iter().all(|v| *v == 0), "{px:?}");
        // BlackIs1 turns the samples over.
        let px = read("/BlackIs1 true");
        assert_eq!(&px[..8], &[0, 0, 0, 0, 255, 255, 255, 255]);
        assert!(px[8..].iter().all(|v| *v == 255), "{px:?}");
    }

    /// A JBIG2-compressed black and white picture, as a scanner stores a
    /// page (#6955: 92 pages of handwriting that all came in empty). The
    /// picture: 8 x 2, the first row white then black, the second black,
    /// as one page of a page information segment and a generic region
    /// coded like a Group 4 fax.
    #[test]
    fn jbig2_compressed_pictures_are_read() {
        let g4: &[u8] = &[0x36, 0xc9, 0xa8, 0xa0, 0x02, 0x00, 0x20];
        let be = |v: u32| v.to_be_bytes();
        let mut data = Vec::new();
        // Page information: segment 0, type 48, page 1, 19 bytes.
        data.extend_from_slice(&be(0));
        data.extend_from_slice(&[48, 0, 1]);
        data.extend_from_slice(&be(19));
        for v in [8, 2, 0, 0] {
            data.extend_from_slice(&be(v));
        }
        data.extend_from_slice(&[0, 0, 0]);
        // Immediate lossless generic region, coded MMR: segment 1, type 38.
        data.extend_from_slice(&be(1));
        data.extend_from_slice(&[38, 0, 1]);
        data.extend_from_slice(&be(18 + g4.len() as u32));
        for v in [8, 2, 0, 0] {
            data.extend_from_slice(&be(v));
        }
        data.extend_from_slice(&[0, 1]);
        data.extend_from_slice(g4);
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width 8 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /JBIG2Decode /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        image.extend_from_slice(&data);
        image.extend_from_slice(b"\nendstream");
        let bytes = pdf_bin(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_vec(),
            stream("", "q 80 0 0 20 10 10 cm /Im1 Do Q").into_bytes(),
            image,
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let ShapeKind::Bitmap { png, .. } = &imp.pages[0].shapes[0].kind else {
            panic!("{:?} {:?}", imp.pages[0].shapes.first().map(|s| &s.kind), imp.warnings);
        };
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        let px: Vec<u8> = pm.pixels().iter().map(|p| p.red()).collect();
        assert_eq!(&px[..8], &[255, 255, 255, 255, 0, 0, 0, 0]);
        assert!(px[8..].iter().all(|v| *v == 0), "{px:?}");
    }

    /// A one-page PDF drawing the CMYK JPEG `jpeg` (8 x 8 pixels) with
    /// `decode` in its dictionary, and the first and last pixels of the
    /// picture it imports as.
    fn cmyk_jpeg_pixels(jpeg: &[u8], decode: &str) -> ([u8; 3], [u8; 3]) {
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode {decode} /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        image.extend_from_slice(jpeg);
        image.extend_from_slice(b"\nendstream");
        let bytes = pdf_bin(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_vec(),
            stream("", "q 80 0 0 80 10 10 cm /Im1 Do Q").into_bytes(),
            image,
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let ShapeKind::Bitmap { png, .. } = &imp.pages[0].shapes[0].kind else {
            panic!("{:?}", imp.pages[0].shapes[0].kind);
        };
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        let px = pm.pixels();
        let rgb = |p: &tiny_skia::PremultipliedColorU8| [p.red(), p.green(), p.blue()];
        (rgb(&px[8 + 1]), rgb(&px[8 * 7 - 2]))
    }

    /// A CMYK JPEG stored with its inks turned over and drawn with an
    /// inverting Decode array, the usual way such pictures are written,
    /// comes in as it looks, not as a negative (#2322). Its left half is
    /// full cyan, its right half half black. The inks show as the same
    /// CMYK colours drawn as vectors do (#3225).
    #[test]
    fn cmyk_jpeg_with_inverting_decode_is_not_a_negative() {
        let jpeg = include_bytes!("../testdata/cmyk-inverted.jpg");
        let (cyan, grey) = cmyk_jpeg_pixels(jpeg, "/Decode [1 0 1 0 1 0 1 0]");
        let near = |got: [u8; 3], c: f32, k: f32| {
            let want = Color::Cmyk {
                c,
                m: 0.0,
                y: 0.0,
                k,
            }
            .to_rgb8();
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 16)
        };
        assert!(near(cyan, 1.0, 0.0), "{cyan:?}");
        assert!(near(grey, 0.0, 0.5), "{grey:?}");
        // Without the Decode array the same samples are the inks as
        // stored: no cyan and full black on the left, so near black.
        let (left, _) = cmyk_jpeg_pixels(jpeg, "");
        assert!(left.iter().all(|v| *v < 40), "{left:?}");
    }

    /// Solid cyan and magenta in a plain CMYK picture show as the press
    /// prints that blue, as the same colour drawn as a vector, not as
    /// a pure RGB blue (#3225).
    #[test]
    fn cmyk_pictures_show_as_cmyk_colours_do() {
        // 2 x 1 pixels: C+M, then paper.
        let samples = [255u8, 255, 0, 0, 0, 0, 0, 0];
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Length {} >>\nstream\n",
            samples.len()
        )
        .into_bytes();
        image.extend_from_slice(&samples);
        image.extend_from_slice(b"\nendstream");
        let bytes = pdf_bin(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_vec(),
            stream("", "q 80 0 0 80 10 10 cm /Im1 Do Q").into_bytes(),
            image,
        ]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let ShapeKind::Bitmap { png, .. } = &imp.pages[0].shapes[0].kind else {
            panic!("{:?}", imp.pages[0].shapes[0].kind);
        };
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        let p = pm.pixels()[0];
        let blue = Color::Cmyk {
            c: 1.0,
            m: 1.0,
            y: 0.0,
            k: 0.0,
        }
        .to_rgb8();
        assert_eq!([p.red(), p.green(), p.blue()], blue);
        assert_ne!(blue, [0, 0, 255], "not the plain 1 - ink blue");
        let paper = pm.pixels()[1];
        assert_eq!([paper.red(), paper.green(), paper.blue()], [255, 255, 255]);
    }

    /// A one-page PDF whose objects may hold binary streams: each object
    /// is its bytes between `n 0 obj` and `endobj`.
    fn pdf_bin(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// A Flate image stream object of `w` x `h` pixels in `cs`.
    fn flate_image(dict: &str, raw: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(raw).expect("deflate");
        let data = z.finish().expect("deflate");
        let mut o = format!(
            "<< /Type /XObject /Subtype /Image {dict} /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        o.extend_from_slice(&data);
        o.extend_from_slice(b"\nendstream");
        o
    }

    /// Pictures come in at their own size (#1835): the 11160 x 14794
    /// pixel picture of #1804 (165 megapixels) and a 40000 pixel wide one
    /// whole; only past the 1.5 GB memory guard is one shrunk. With
    /// pictures reduced (the browser, Android, or the user's choice) a
    /// picture past 80 megapixels or 20000 pixels a side is shrunk, not
    /// skipped: #1804's by 2, the wide one by 2 as well, one of 20000 x
    /// 20000 by 3.
    #[test]
    fn shrink_factor_brings_pictures_within_the_limits() {
        let full = FULL_PICTURE_PIXELS;
        assert_eq!(shrink_factor(11_160, 14_794, full), 1);
        assert_eq!(shrink_factor(40_000, 2, full), 1);
        assert_eq!(shrink_factor(20_000, 20_000, full), 2);
        let reduced = REDUCED_PICTURE_PIXELS;
        assert_eq!(shrink_factor(11_160, 14_794, reduced), 2);
        assert_eq!(shrink_factor(40_000, 2, reduced), 2);
        assert_eq!(shrink_factor(20_000, 20_000, reduced), 3);
        assert_eq!(shrink_factor(8_000, 10_000, reduced), 1);
        assert_eq!(shrink_factor(1, 1, reduced), 1);
        // No memory for the whole picture: shrunk by 2, then 4, until
        // its result fits (only 100 bytes here: 5 x 5 pixels).
        let (_, f) = shrink_within(20, 20, 1, 100).expect("fits by 4");
        assert_eq!(f, 4);
        assert!(shrink_within(20, 20, 1, 3).is_none());
        let (mut s, _) = shrink_within(3, 3, 2, usize::MAX).expect("memory");
        for _ in 0..3 {
            s.push_row(&[10, 20, 30, 255, 30, 40, 50, 0, 100, 100, 100, 255]);
        }
        // Blocks of 2 x 2, 1 x 2, 2 x 1 and 1 x 1 pixels.
        assert_eq!(
            s.finish(),
            [20, 30, 40, 128, 100, 100, 100, 255, 20, 30, 40, 128, 100, 100, 100, 255]
        );
    }

    /// An RGB picture with a soft mask 40000 pixels wide.
    fn wide_picture_pdf() -> Vec<u8> {
        let (w, h) = (40_000usize, 2usize);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| if i % 2 == 0 { [255, 0, 0] } else { [0, 0, 255] })
            .collect();
        let alpha: Vec<u8> = (0..w * h)
            .map(|i| if i % 2 == 0 { 255 } else { 0 })
            .collect();
        let content = "q 200 0 0 10 0 0 cm /Im1 Do Q";
        pdf_bin(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_vec(),
            stream("", content).into_bytes(),
            flate_image(
                &format!("/Width {w} /Height {h} /ColorSpace /DeviceRGB /SMask 6 0 R"),
                &rgb,
            ),
            flate_image(&format!("/Width {w} /Height {h} /ColorSpace /DeviceGray"), &alpha),
        ])
    }

    /// With pictures reduced (the browser, Android, or the user's choice),
    /// an RGB picture with a soft mask too wide for that (40000 pixels,
    /// over the 20000 pixel side) comes in shrunk by 2: each pixel the
    /// mean of a red and a blue one, its alpha the mean of the mask's
    /// opaque and clear ones, and it is listed as shrunk (once, not again
    /// for its mask). It used to be skipped, leaving only what was drawn
    /// around it (#1804, a 11160 x 14794 picture).
    #[test]
    fn oversized_picture_is_shrunk_with_its_soft_mask() {
        let bytes = wide_picture_pdf();
        let mut ids = IdSource::default();
        let options = ImportOptions {
            max_picture_pixels: REDUCED_PICTURE_PIXELS,
            ..ImportOptions::default()
        };
        let imp = parse_with_options(&bytes, &mut ids, "", options).expect("parse");
        assert_eq!(
            imp.shrunk_pictures,
            [ShrunkPicture {
                page: 0,
                width: 40_000,
                height: 2,
                new_width: 20_000,
                new_height: 1
            }]
        );
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 1, "{:?}", imp.warnings);
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &shapes[0].kind
        else {
            panic!("{:?}", shapes[0].kind);
        };
        assert_eq!((*width_px, *height_px), (20_000, 1));
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        assert_eq!((pm.width(), pm.height()), (20_000, 1));
        for p in [pm.pixels()[0], pm.pixels()[19_999]] {
            let c = p.demultiply();
            assert_eq!(c.alpha(), 128);
            assert!(c.red().abs_diff(128) <= 2 && c.green() == 0, "{c:?}");
            assert!(c.blue().abs_diff(128) <= 2, "{c:?}");
        }
        // It still fills the unit square the content placed it in.
        let b = shapes[0].bounds();
        assert!((b.width() - 200.0 * PT_MM).abs() < 1e-6, "{b:?}");
        assert!(
            imp.warnings
                .iter()
                .any(|w| w.contains("shrunk to 20000 x 1")),
            "{:?}",
            imp.warnings
        );
    }

    /// By default the same picture comes in at its own size, its mask
    /// with it, and nothing is listed as shrunk (#1835). Past a limit (a
    /// small one standing in for the memory guard) it is shrunk by the
    /// smallest whole factor that brings it within, and listed.
    #[test]
    fn pictures_come_in_whole_unless_past_the_limit() {
        let bytes = wide_picture_pdf();
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        assert!(imp.shrunk_pictures.is_empty(), "{:?}", imp.shrunk_pictures);
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &imp.pages[0].shapes[0].kind
        else {
            panic!("{:?}", imp.pages[0].shapes[0].kind);
        };
        assert_eq!((*width_px, *height_px), (40_000, 2));
        let pm = tiny_skia::Pixmap::decode_png(png).expect("png");
        let (red, blue) = (pm.pixels()[0].demultiply(), pm.pixels()[1]);
        assert_eq!((red.red(), red.blue(), red.alpha()), (255, 0, 255));
        assert_eq!(blue.alpha(), 0, "the mask's clear pixel");
        assert!(!imp.warnings.iter().any(|w| w.contains("shrunk")));
        let options = ImportOptions {
            max_picture_pixels: 9_000,
            ..ImportOptions::default()
        };
        let imp = parse_with_options(&bytes, &mut ids, "", options).expect("parse");
        assert_eq!(
            imp.shrunk_pictures,
            [ShrunkPicture {
                page: 0,
                width: 40_000,
                height: 2,
                new_width: 8_000,
                new_height: 1
            }]
        );
    }

    /// The file of #1804 and #1835 (not committed; its path in
    /// `TRACEDRAW_PDF_1804`, run with `--ignored`): its 11160 x 14794
    /// picture comes in at that size, with its soft mask, and nothing is
    /// listed as shrunk. With pictures reduced it comes in at half that.
    #[test]
    #[ignore]
    fn the_picture_of_1804_comes_in_at_its_own_size() {
        let Ok(path) = std::env::var("TRACEDRAW_PDF_1804") else {
            return;
        };
        let bytes = std::fs::read(path).expect("the file");
        let sizes = |options: ImportOptions| {
            let imp =
                parse_with_options(&bytes, &mut IdSource::default(), "", options).expect("parse");
            let mut sizes = Vec::new();
            fn walk(s: &[Shape], out: &mut Vec<(u32, u32)>) {
                for s in s {
                    match &s.kind {
                        ShapeKind::Bitmap {
                            width_px,
                            height_px,
                            ..
                        } => out.push((*width_px, *height_px)),
                        ShapeKind::Group { children } => walk(children, out),
                        ShapeKind::ClipFrame { contents, .. } => walk(contents, out),
                        _ => {}
                    }
                }
            }
            walk(&imp.pages[0].shapes, &mut sizes);
            (sizes, imp.shrunk_pictures)
        };
        let (full, shrunk) = sizes(ImportOptions::default());
        assert_eq!(full, [(11_160, 14_794)]);
        assert!(shrunk.is_empty(), "{shrunk:?}");
        let (reduced, shrunk) = sizes(ImportOptions {
            max_picture_pixels: REDUCED_PICTURE_PIXELS,
            ..ImportOptions::default()
        });
        assert_eq!(reduced, [(5_580, 7_397)]);
        assert_eq!(shrunk.len(), 1);
    }

    #[test]
    fn raw_rgb_image_and_ai_preamble() {
        // 2x1 RGB image: red, green.
        let img = "<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 6 >>\nstream\n\u{ff}\u{0}\u{0}\u{0}\u{ff}\u{0}\nendstream";
        let _ = img;
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".to_string(),
            stream("", "q 50 0 0 25 10 10 cm /Im1 Do Q"),
        ];
        // Binary image data cannot go through format!; build the object by hand.
        let mut doc = pdf(&objs);
        let _ = &mut doc;
        objs.push(String::new());
        let mut bytes = b"%!PS-Adobe-3.0\n%%Creator: test\n".to_vec();
        let mut body = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(body.len());
            if i == 4 {
                body.extend_from_slice(b"5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 6 >>\nstream\n");
                body.extend_from_slice(&[255, 0, 0, 0, 255, 0]);
                body.extend_from_slice(b"\nendstream\nendobj\n");
            } else {
                body.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
            }
        }
        let xref = body.len();
        body.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for o in offsets {
            body.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        body.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(&body);
        assert!(is_pdf(&bytes));
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let s = &imp.pages[0].shapes[0];
        match &s.kind {
            ShapeKind::Bitmap {
                width_px,
                height_px,
                png,
                ..
            } => {
                assert_eq!((*width_px, *height_px), (2, 1));
                let pm = tiny_skia::Pixmap::decode_png(png).unwrap();
                let px = pm.pixels();
                assert_eq!((px[0].red(), px[0].green()), (255, 0));
                assert_eq!((px[1].red(), px[1].green()), (0, 255));
            }
            other => panic!("{other:?}"),
        }
        let b = s.bounds();
        assert!((b.x0 - 10.0 * PT_MM).abs() < 1e-6 && (b.width() - 50.0 * PT_MM).abs() < 1e-6);
    }

    #[test]
    fn tounicode_and_differences_decode_text() {
        let cmap = "/CIDInit /ProcSet findresource begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <41> <00E9> <42> <0041 0042> endbfchar 1 beginbfrange <61> <63> <0078> endbfrange endcmap";
        let map = parse_tounicode(cmap.as_bytes());
        assert_eq!(map.get(&0x41).map(String::as_str), Some("é"));
        assert_eq!(map.get(&0x42).map(String::as_str), Some("AB"));
        assert_eq!(map.get(&0x62).map(String::as_str), Some("y"));
        assert_eq!(glyph_name_to_char(b"eacute"), Some('é'));
        assert_eq!(glyph_name_to_char(b"uni20AC"), Some('€'));
        assert_eq!(
            split_font_name("ABCDEF+TimesNewRomanPS-BoldItalicMT"),
            ("Times New Roman".into(), true, true)
        );
    }

    /// A damaged map with other bytes between the brackets is read past, and
    /// the entries that are whole still count.
    #[test]
    fn a_damaged_tounicode_map_is_read_past() {
        let mut cmap = b"1 beginbfchar <".to_vec();
        cmap.extend_from_slice(&[0x41, 0xEF, 0xBF, 0xBD, 0x31]);
        cmap.extend_from_slice(b"> <0041> <\xE2\x82\xAC> <0042> <43> <0043> endbfchar");
        let map = parse_tounicode(&cmap);
        assert_eq!(map.get(&0x43).map(String::as_str), Some("C"));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn a_numbered_font_keeps_its_number() {
        for (base, family, bold, italic) in [
            ("ABCDEF+Raj-01", "Raj-01", false, false),
            ("Raj-100,Bold", "Raj-100", true, false),
            ("Arial,BoldItalic", "Arial", true, true),
            ("MitraUni-Bold", "MitraUni", true, false),
            ("Wingdings-Regular", "Wingdings", false, false),
            ("Raj01", "Raj01", false, false),
            // A word after the dash is part of the name (#3651).
            ("ABCDEF+Lohit-Devanagari", "Lohit Devanagari", false, false),
            ("Khand-Bold", "Khand", true, false),
            ("NotoSans-Devanagari", "NotoSans Devanagari", false, false),
            ("KrutiDev010", "KrutiDev010", false, false),
            ("Roboto-SemiBoldItalic", "Roboto", true, true),
            ("OpenSans-SemiCondensedBold", "OpenSans", true, false),
        ] {
            let want = (family.to_string(), bold, italic);
            assert_eq!(split_font_name(base), want, "{base}");
        }
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let mut ids = IdSource::default();
        assert!(parse(b"hello", &mut ids).is_err());
        assert!(parse(b"%PDF-1.4 garbage", &mut ids).is_err());
    }

    /// A file nested far deeper than any real one (RUSTSEC-2026-0187: about
    /// 10 000 levels took the whole program down with a stack overflow, which
    /// cannot be caught) opens with an error or a document, never a crash. Each
    /// way in is tried: an array and a dictionary in the catalog, an array in
    /// the page's drawing and a string of nested parentheses.
    #[test]
    fn deeply_nested_objects_do_not_overflow_the_stack() {
        const DEPTH: usize = 50_000;
        let arrays = format!("{}{}", "[".repeat(DEPTH), "]".repeat(DEPTH));
        let dicts = format!("{}{}", "<< /A ".repeat(DEPTH), ">>".repeat(DEPTH));
        let parens = format!("({}{})", "(".repeat(DEPTH), ")".repeat(DEPTH));
        let files = [
            pdf(&[
                format!("<< /Type /Catalog /Pages 2 0 R /X {arrays} >>"),
                "<< /Type /Pages /Kids [] /Count 0 >>".to_string(),
            ]),
            pdf(&[
                format!("<< /Type /Catalog /Pages 2 0 R /X {dicts} >>"),
                "<< /Type /Pages /Kids [] /Count 0 >>".to_string(),
            ]),
            one_page(&format!("BT {arrays} TJ ET"), "<< >>", &[]),
            one_page(&format!("BT {parens} Tj ET"), "<< >>", &[]),
        ];
        for bytes in files {
            let mut ids = IdSource::default();
            // Either answer is fine; reaching the next line is the test.
            let _ = parse(&bytes, &mut ids);
        }
    }

    // ----- Protected files -----

    /// Repeatable bytes in place of randomness.
    fn fixed_random() -> crate::pdf_crypt::Random {
        let mut n: u8 = 7;
        Box::new(move |buf: &mut [u8]| {
            for b in buf.iter_mut() {
                n = n.wrapping_mul(29).wrapping_add(11);
                *b = n;
            }
        })
    }

    /// #3718: a list item's text began with a tab, marked text drawn as
    /// a space glyph, then the letters moved on with `Td`. The text
    /// kept the tab at the start, so in another font it pushed the
    /// letters back over the bullet. A leading tab or space is now left
    /// out and the text starts where its first letter was drawn.
    #[test]
    fn leading_tab_or_space_is_left_out_and_text_starts_at_its_first_letter() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 80 Tm /Span << /ActualText <FEFF0009> >> BDC ( ) Tj EMC \
             30 0 Td (Dr.) Tj ET \
             BT /F1 10 Tf 1 0 0 1 20 50 Tm [( ) -2722.2 (Pro)] TJ ET \
             BT /F1 10 Tf 1 0 0 1 50 20 Tm (Ref) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(String, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some((
                    spans.iter().map(|p| p.text.as_str()).collect(),
                    s.transform.as_coeffs()[4],
                )),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        let x = |t: &str| {
            texts
                .iter()
                .find(|(s, _)| s == t)
                .unwrap_or_else(|| panic!("{t} in {texts:?}"))
                .1
        };
        let refx = x("Ref");
        assert!((x("Dr.") - refx).abs() < 1e-6, "{texts:?}");
        // The space is 278 thousandths of an em wide, so the letters
        // start 30 points on, as the reference does.
        assert!((x("Pro") - refx).abs() < 1e-3, "{texts:?}");
    }

    /// #5679: a justified line whose producer widens each word gap with
    /// a `TJ` step (or by placing the next string further on) and then draws the space itself came
    /// in with two spaces between its words, most visibly after commas
    /// and round brackets and before numbers. The space the string
    /// brings is the gap's space; a gap with no space drawn still makes
    /// one.
    #[test]
    fn a_wide_gap_before_a_drawn_space_is_one_space() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 80 Tm \
             [(Ram,) -600 ( Shyam) -600 ( \\(25/07\\)) -600 (- 3)] TJ ET \
             BT /F1 10 Tf 1 0 0 1 20 50 Tm (Ram,) Tj 1 0 0 1 48 50 Tm ( Shyam) Tj \
             1 0 0 1 86 50 Tm (/ 10) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<String> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some(spans.iter().map(|p| p.text.as_str()).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Ram, Shyam (25/07) - 3", "Ram, Shyam / 10"]);
    }

    /// A word set with letter spacing, each glyph placed by a move of its
    /// own as a browser writes it, comes in as the word with that
    /// spacing: the gaps between its letters were taken for spaces
    /// ("H i  y o u"), and with its spacing gone the line came in short.
    #[test]
    fn letters_placed_apart_come_in_as_letter_spacing() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        // Helvetica at 10 pt: H 7.22, i 2.22, space 2.78, y 5, o 5.56;
        // each move is the glyph's width and 3 (0.3 em) on.
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 80 Tm (H) Tj 10.22 0 Td (i) Tj 5.22 0 Td ( ) Tj \
             5.78 0 Td (y) Tj 8 0 Td (o) Tj 8.56 0 Td (u) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(String, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some((
                    spans.iter().map(|p| p.text.as_str()).collect(),
                    spans[0].tracking_pct,
                )),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert_eq!(texts[0].0, "Hi you");
        assert!((texts[0].1 - 30.0).abs() < 0.5, "{texts:?}");
    }

    /// A dash pattern with a phase starts that far along it: the phase
    /// was dropped, so the dashes started at the start of the pattern.
    #[test]
    fn a_dash_phase_goes_into_the_pattern() {
        let bytes = one_page("3 w [8 4] 5 d 10 50 m 90 50 l S", "<< >>", &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let dash: Vec<f64> = imp.pages[0]
            .shapes
            .iter()
            .find_map(|s| s.stroke.as_ref().map(|st| st.dash.clone()))
            .expect("a dashed line");
        // 3 of the first dash left, the gap, the 5 drawn before, in widths.
        let want = [3.0 / 3.0, 4.0 / 3.0, 5.0 / 3.0, 0.0];
        assert_eq!(dash.len(), want.len(), "{dash:?}");
        for (d, w) in dash.iter().zip(want) {
            assert!((d - w).abs() < 1e-3, "{dash:?}");
        }
    }

    /// A justified line, its word gaps stretched and each word placed by
    /// a move of its own as a browser writes it, comes in with its spaces
    /// that wide, so the line is as long as drawn: it came in with plain
    /// spaces, short of the right edge.
    #[test]
    fn a_justified_lines_wide_spaces_come_in_as_word_spacing() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        // Helvetica at 10 pt: a 5.56, space 2.78, b 5.56, c 5; each space
        // 4 wider.
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 80 Tm (a ) Tj 12.34 0 Td (bc ) Tj 17.34 0 Td (d) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(String, f64, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, para, .. } => Some((
                    spans.iter().map(|p| p.text.as_str()).collect(),
                    spans[0].tracking_pct,
                    para.word_spacing_pct,
                )),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert_eq!(texts[0].0, "a bc d");
        assert_eq!(texts[0].1, 0.0, "{texts:?}");
        let want = (2.78 + 4.0) / 2.78 * 100.0;
        assert!((texts[0].2 - want).abs() < 0.5, "{want}: {texts:?}");
    }

    /// An embedded font's own weight goes before a wide stem width in its
    /// descriptor (#4212: a regular font whose producer wrote /StemV 131
    /// came out bold, and so did its WMF export); without an embedded
    /// font the stem width still tells.
    #[test]
    fn an_embedded_fonts_own_weight_decides_bold() {
        use lopdf::{dictionary, Object, Stream};
        let quicksand: &[u8] = include_bytes!("../../text/testdata/Quicksand-VF.ttf");
        let bold_of = |embed: bool| {
            let mut doc = lopdf::Document::with_version("1.7");
            let mut desc = dictionary! {
                "Type" => "FontDescriptor", "FontName" => "ABCDEF+Sans", "Flags" => 131076,
                "FontBBox" => vec![0.into(), (-15).into(), 875.into(), 750.into()],
                "ItalicAngle" => 0, "Ascent" => 750, "Descent" => -15, "CapHeight" => 742,
                "StemV" => 131,
            };
            if embed {
                let file = doc.add_object(Stream::new(dictionary! {}, quicksand.to_vec()));
                desc.set("FontFile2", file);
            }
            let desc = doc.add_object(desc);
            let font = doc.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ABCDEF+Sans",
                "FirstChar" => 65, "LastChar" => 66,
                "Widths" => vec![600.into(), 600.into()],
                "Encoding" => "WinAnsiEncoding", "FontDescriptor" => desc,
            });
            let contents = doc.add_object(Stream::new(
                dictionary! {},
                b"BT /F1 12 Tf 20 20 Td (AB) Tj ET".to_vec(),
            ));
            let pages_id = doc.new_object_id();
            let page = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 100.into()],
                "Contents" => contents,
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            });
            doc.objects.insert(
                pages_id,
                Object::Dictionary(
                    dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
                ),
            );
            let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog);
            let mut out = Vec::new();
            doc.save_to(&mut out).expect("writes");
            let mut ids = IdSource::default();
            let imp = parse(&out, &mut ids).expect("parse");
            imp.pages[0]
                .shapes
                .iter()
                .find_map(|s| match &s.kind {
                    ShapeKind::Text { spans, .. } => Some(spans[0].bold),
                    _ => None,
                })
                .expect("a text")
        };
        assert!(!bold_of(true));
        assert!(bold_of(false));
    }

    /// Bold and italic a word processor makes up for a font with no such
    /// faces, text filled and outlined and text slanted by its matrix,
    /// come in as bold and italic text, the slant taken out (#2569).
    #[test]
    fn made_up_bold_and_italic_are_bold_and_italic() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 12 Tf 0.3 w 2 Tr 20 60 Td (Bold) Tj 0 Tr ET \
             BT /F1 12 Tf 1 0 0.33 1 20 30 Tm (Slanted) Tj ET \
             BT /F1 12 Tf 20 10 Td (Plain) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(&str, bool, bool, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some((
                    spans[0].text.as_str(),
                    spans[0].bold,
                    spans[0].italic,
                    s.transform.as_coeffs()[2],
                )),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!((texts[0].0, texts[0].1, texts[0].2), ("Bold", true, false));
        assert_eq!(
            (texts[1].0, texts[1].1, texts[1].2),
            ("Slanted", false, true)
        );
        assert!(texts[1].3.abs() < 1e-9, "{texts:?}");
        assert_eq!(
            (texts[2].0, texts[2].1, texts[2].2),
            ("Plain", false, false)
        );
    }

    /// #3508: a drawing program wrote the labels of a column as one
    /// `TJ` array, each label several ems on or back from the last
    /// (`[(GND)-16217.9(GND)20865.4(VDD)]TJ`). They ran on as one text,
    /// so the labels landed in the wrong places; each is a text of its
    /// own at its place. Kerning and small gaps stay in one text.
    #[test]
    fn labels_set_apart_in_one_array_keep_their_places() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 50 Tm [(GND)-10000(VDD)15000(CLK)] TJ ET \
             BT /F1 10 Tf 1 0 0 1 20 80 Tm [(W)120(ide)-250(gap)] TJ ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(String, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some((
                    spans.iter().map(|x| x.text.as_str()).collect(),
                    s.bounds().x0,
                )),
                _ => None,
            })
            .collect();
        let at = |t: &str| {
            texts
                .iter()
                .find(|(s, _)| s == t)
                .map(|(_, x)| *x)
                .unwrap_or_else(|| panic!("{t} in {texts:?}"))
        };
        assert_eq!(texts.len(), 4, "{texts:?}");
        // GND at 20 pt; VDD after GND's width and 10 ems (100 pt) on;
        // CLK 15 ems back from VDD's end.
        let gnd = at("GND");
        let vdd = at("VDD");
        let clk = at("CLK");
        assert!((gnd - 20.0 * PT_MM).abs() < 0.3, "{gnd}");
        assert!(vdd - gnd > 100.0 * PT_MM, "{vdd} {gnd}");
        assert!(clk < vdd - 100.0 * PT_MM, "{clk} {vdd}");
        let wide = at("Wide gap");
        assert!((wide - 20.0 * PT_MM).abs() < 0.3, "{wide}");
    }

    /// #4100: a circuit diagram's pin names set two ems apart in one
    /// `TJ` array (`[(CLKB)-2026(VDD)]TJ`) ran on as one text with a
    /// space, so the second name sat right after the first in the fallback
    /// font, over the drawing; each is a text of its own at its place.
    #[test]
    fn names_two_ems_apart_in_one_array_keep_their_places() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 10 Tf 1 0 0 1 20 50 Tm [(CLKB)-2026(VDD)] TJ ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<(String, f64)> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some((
                    spans.iter().map(|x| x.text.as_str()).collect(),
                    s.bounds().x0,
                )),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        // CLKB is 26.68 pt wide in Helvetica 10 pt; VDD 20.26 pt on.
        let vdd = texts.iter().find(|t| t.0 == "VDD").expect("VDD").1;
        assert!(
            (vdd - (20.0 + 26.68 + 20.26) * PT_MM).abs() < 0.5,
            "{texts:?}"
        );
    }

    /// Text with an outline of its own colour (render mode 2, as the PDF
    /// export writes outlined text) keeps the outline and is not made
    /// bold; text drawn outlined only (mode 1) comes in unfilled. Both
    /// came in filled, without an outline.
    #[test]
    fn outlined_text_keeps_its_outline() {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "BT /F1 12 Tf 1 0 0 rg 0 0 1 RG 0.5 w 2 Tr 20 60 Td (Both) Tj ET \
             BT /F1 12 Tf 0 0 1 RG 0.5 w 1 Tr 20 30 Td (Outline) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string()],
        );
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<&Shape> = imp.pages[0]
            .shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .collect();
        assert_eq!(texts.len(), 2);
        let ShapeKind::Text { spans, .. } = &texts[0].kind else {
            unreachable!()
        };
        assert_eq!(spans[0].text, "Both");
        assert!(!spans[0].bold);
        assert_eq!(texts[0].fill, Fill::Solid(Color::rgb8(255, 0, 0)));
        let st = texts[0].stroke.as_ref().expect("the outline is kept");
        assert_eq!(st.color, Color::rgb8(0, 0, 255));
        assert!((st.width - 0.5 * PT_MM).abs() < 1e-6, "{}", st.width);
        assert_eq!(texts[1].fill, Fill::None);
        let st = texts[1].stroke.as_ref().expect("outline only");
        assert_eq!(st.color, Color::rgb8(0, 0, 255));
    }

    /// A one-page file with a rectangle, a text run and a title, as the
    /// other reader holds it, ready to be protected by it.
    fn plain_for_protection() -> PdfDoc {
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let bytes = one_page(
            "0 0 1 rg 10 10 50 30 re f BT /F1 12 Tf 20 60 Td (Hello) Tj ET",
            "<< /Font << /F1 5 0 R >> >>",
            &[font.to_string(), "<< /Title (Locked) >>".to_string()],
        );
        let mut doc = PdfDoc::load_mem(&bytes).expect("plain");
        doc.trailer.set("Info", Object::Reference((6, 0)));
        let id = Object::string_literal(b"0123456789abcdef".to_vec());
        doc.trailer.set("ID", Object::Array(vec![id.clone(), id]));
        doc
    }

    fn assert_unlocked(bytes: &[u8], title: &str) {
        let mut ids = IdSource::default();
        let imp = parse(bytes, &mut ids).expect("opens without a password");
        assert_eq!(imp.title.as_deref(), Some(title));
        let p = &imp.pages[0];
        assert!(
            p.shapes
                .iter()
                .any(|s| matches!(s.kind, ShapeKind::Path { .. } | ShapeKind::Rect { .. })),
            "{:?}",
            imp.warnings
        );
        let texts: Vec<&str> = p
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Hello"]);
    }

    #[test]
    fn protected_files_of_every_revision_open_without_a_password() {
        use lopdf::encryption::crypt_filters::{
            Aes128CryptFilter, Aes256CryptFilter, CryptFilter, Rc4CryptFilter,
        };
        use lopdf::{EncryptionState, EncryptionVersion, Permissions as P};
        use std::collections::BTreeMap;
        use std::sync::Arc;
        fn filters(f: Arc<dyn CryptFilter>) -> BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> {
            BTreeMap::from([(b"StdCF".to_vec(), f)])
        }
        // Files protected by another implementation of the standard, with
        // an owner password and no user password: RC4 with 40 and 128-bit
        // keys (revisions 2 and 3), RC4 and AES-128 crypt filters
        // (revision 4) and AES-256 (revision 6). (Its revision 5 files
        // lack /OE and /UE, so no reader can open them.)
        fn versions<'a>(doc: &'a PdfDoc, key: &'a [u8]) -> Vec<EncryptionVersion<'a>> {
            vec![
                EncryptionVersion::V1 {
                    document: doc,
                    owner_password: "owner",
                    user_password: "",
                    permissions: P::default(),
                },
                EncryptionVersion::V2 {
                    document: doc,
                    owner_password: "owner",
                    user_password: "",
                    key_length: 128,
                    permissions: P::default(),
                },
                EncryptionVersion::V4 {
                    document: doc,
                    encrypt_metadata: true,
                    crypt_filters: filters(Arc::new(Rc4CryptFilter)),
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: "owner",
                    user_password: "",
                    permissions: P::default(),
                },
                EncryptionVersion::V4 {
                    document: doc,
                    encrypt_metadata: true,
                    crypt_filters: filters(Arc::new(Aes128CryptFilter)),
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: "owner",
                    user_password: "",
                    permissions: P::default(),
                },
                EncryptionVersion::V5 {
                    encrypt_metadata: true,
                    crypt_filters: filters(Arc::new(Aes256CryptFilter)),
                    file_encryption_key: key,
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: "owner",
                    user_password: "",
                    permissions: P::default(),
                },
            ]
        }
        let key = [0x5Au8; 32];
        let base = plain_for_protection();
        let count = versions(&base, &key).len();
        for n in 0..count {
            let mut doc = base.clone();
            let state = {
                let version = versions(&doc, &key).swap_remove(n);
                EncryptionState::try_from(version).expect("state")
            };
            doc.encrypt(&state).expect("encrypt");
            let mut bytes = Vec::new();
            doc.save_to(&mut bytes).expect("save");
            assert!(
                !String::from_utf8_lossy(&bytes).contains("(Locked)"),
                "version {n}"
            );
            assert_unlocked(&bytes, "Locked");
        }
    }

    /// Our own writer's protected file of the same drawing: AES-256,
    /// revision 6, with the given user password.
    fn written_protected(user: &str) -> Vec<u8> {
        let mut doc = plain_for_protection();
        doc.trailer.remove(b"ID");
        let mut plain = Vec::new();
        doc.save_to(&mut plain).expect("save");
        // Protect the objects with the writer's encryptor, as the PDF
        // writer does.
        let security = crate::pdf_crypt::Security {
            user_password: user.into(),
            owner_password: "owner".into(),
            permissions: Default::default(),
        };
        let mut enc = crate::pdf_crypt::Encryptor::new(&security, fixed_random());
        let font =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            stream("", "0 0 1 rg 10 10 50 30 re f BT /F1 12 Tf 20 60 Td (Hello) Tj ET"),
            font.to_string(),
            "<< /Title (Locked) >>".to_string(),
        ];
        let mut bodies: Vec<Vec<u8>> = objects
            .iter()
            .map(|o| enc.encrypt_object(o.as_bytes()))
            .collect();
        bodies.push(enc.dictionary.clone().into_bytes());
        write_objects(&bodies, "/Root 1 0 R /Info 6 0 R /Encrypt 7 0 R")
    }

    /// Objects numbered from 1 with a classic cross-reference table.
    fn write_objects(bodies: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, b) in bodies.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(b);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes(),
        );
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} {trailer} >>\nstartxref\n{xref}\n%%EOF\n",
                bodies.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn our_protected_files_open_unless_they_need_a_password() {
        // Restricted permissions only: it opens.
        assert_unlocked(&written_protected(""), "Locked");
        // A password to open it: a clear error, not garbage.
        let mut ids = IdSource::default();
        let locked = written_protected("secret");
        let err = parse(&locked, &mut ids).expect_err("needs a password");
        assert!(err.contains("password"), "{err}");
        // With either password it opens.
        for password in ["secret", "owner"] {
            let imp = parse_with_password(&locked, &mut ids, password).expect("opens");
            assert_eq!(imp.title.as_deref(), Some("Locked"));
        }
        assert_eq!(
            parse_with_password(&locked, &mut ids, "wrong").map(|_| ()),
            Err(ImportError::NeedsPassword)
        );
    }

    #[test]
    fn damaged_protection_is_an_error_not_a_panic() {
        let good = written_protected("");
        let find = |needle: &[u8]| good.windows(needle.len()).position(|w| w == needle);
        // Same-length edits, so every offset stays right: a hexadecimal
        // string cut to `keep` digits (the rest blanks), or one name or
        // number swapped for another.
        let blank = |entry: &str, keep: usize| -> Vec<u8> {
            let at = find(entry.as_bytes()).expect("entry") + entry.len();
            let end = at + good[at..].iter().position(|b| *b == b'>').expect("end");
            let mut out = good.clone();
            for b in &mut out[at + 1 + keep..end] {
                *b = b' ';
            }
            out
        };
        let swap = |from: &str, to: &str| -> Vec<u8> {
            assert_eq!(from.len(), to.len());
            let at = find(from.as_bytes()).expect("entry");
            let mut out = good.clone();
            out[at..at + to.len()].copy_from_slice(to.as_bytes());
            out
        };
        let cases = [
            blank("/Perms ", 2),
            blank("/UE ", 4),
            blank("/OE ", 0),
            blank("/O ", 6),
            blank("/U ", 6),
            swap("/R 6", "/R 9"),
            swap("/V 5", "/V 7"),
            swap("/CFM /AESV3", "/CFM /AESV9"),
            swap("/Filter /Standard", "/Filter /Standarx"),
        ];
        for (n, bytes) in cases.iter().enumerate() {
            assert_eq!(bytes.len(), good.len(), "case {n}");
            let mut ids = IdSource::default();
            // Each opens or fails; the /Perms check is not needed to open.
            let result = parse(bytes, &mut ids);
            if n == 0 {
                assert!(result.is_ok(), "{result:?}");
            } else {
                assert!(result.is_err(), "case {n}");
            }
        }
    }

    #[test]
    fn object_streams_of_protected_files_are_decrypted() {
        let security = crate::pdf_crypt::Security {
            user_password: String::new(),
            owner_password: "owner".into(),
            permissions: Default::default(),
        };
        let mut enc = crate::pdf_crypt::Encryptor::new(&security, fixed_random());
        // Catalog, page tree and page packed in object stream 4.
        let members = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R /Resources << >> >>",
        ];
        let mut header = String::new();
        let mut body = String::new();
        for (i, m) in members.iter().enumerate() {
            header.push_str(&format!("{} {} ", i + 1, body.len()));
            body.push_str(m);
            body.push('\n');
        }
        let packed = stream(
            &format!("/Type /ObjStm /N 3 /First {}", header.len()),
            &format!("{header}{body}"),
        );
        let bodies = [
            enc.encrypt_object(packed.as_bytes()),
            enc.encrypt_object(stream("", "0 0 1 rg 10 10 50 30 re f").as_bytes()),
            enc.encrypt_object(b"<< /Title (Packed) >>"),
            enc.dictionary.clone().into_bytes(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, b) in bodies.iter().enumerate() {
            offsets.push(out.len() as u32);
            out.extend_from_slice(format!("{} 0 obj\n", i + 4).as_bytes());
            out.extend_from_slice(b);
            out.extend_from_slice(b"\nendobj\n");
        }
        // A cross-reference stream: free 0, objects 1 to 3 in stream 4,
        // 4 to 7 in the file, then itself (8).
        let xref = out.len() as u32;
        let row = |kind: u8, a: u32, b: u16| {
            let mut r = vec![kind];
            r.extend_from_slice(&a.to_be_bytes());
            r.extend_from_slice(&b.to_be_bytes());
            r
        };
        let mut rows = row(0, 0, 65535);
        for i in 0..3 {
            rows.extend(row(2, 4, i));
        }
        for o in &offsets {
            rows.extend(row(1, *o, 0));
        }
        rows.extend(row(1, xref, 0));
        out.extend_from_slice(
            format!(
                "8 0 obj\n<< /Type /XRef /Size 9 /W [1 4 2] /Root 1 0 R /Info 6 0 R /Encrypt 7 0 R /Length {} >>\nstream\n",
                rows.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&rows);
        out.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let mut ids = IdSource::default();
        let imp = parse(&out, &mut ids).expect("opens");
        assert_eq!(imp.title.as_deref(), Some("Packed"));
        assert_eq!(imp.pages.len(), 1);
        assert_eq!(imp.pages[0].shapes.len(), 1, "{:?}", imp.warnings);
    }

    #[test]
    fn only_trailer_encrypt_names_are_hidden() {
        let bytes = b"<< /Encrypt 5 0 R /EncryptMetadata false >> (/Encrypt)/Encrypt";
        let hidden = hide_encryption(bytes).expect("renamed");
        assert_eq!(
            hidden,
            b"<< /TDcrypt 5 0 R /EncryptMetadata false >> (/TDcrypt)/TDcrypt".to_vec()
        );
        assert!(hide_encryption(b"<< /EncryptMetadata true >>").is_none());
    }

    /// A PDF of a word processor's kind: a two-byte TrueType font (the
    /// test font of [`crate::pdf_indic_shapes`]) shows `words` as glyph
    /// numbers, with `map` as its ToUnicode map.
    fn glyph_pdf(words: &[&[u16]], map: &[(u16, &str)]) -> Vec<u8> {
        use crate::pdf_indic_shapes::tests::{deva_glyphs, tiny_font};
        use lopdf::{dictionary, Object, Stream};
        let glyphs = deva_glyphs();
        let data = tiny_font(&glyphs);
        let mut content = String::from("BT /F1 12 Tf\n");
        for (i, w) in words.iter().enumerate() {
            let hex: String = w.iter().map(|g| format!("{g:04X}")).collect();
            let y = 800 - 20 * i as i32;
            content.push_str(&format!("1 0 0 1 20 {y} Tm <{hex}> Tj\n"));
        }
        content.push_str("ET\n");
        let utf16 = |s: &str| -> String { s.encode_utf16().map(|u| format!("{u:04X}")).collect() };
        let entries: String = map
            .iter()
            .map(|(g, t)| format!("<{g:04X}> <{}>\n", utf16(t)))
            .collect();
        let cmap = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
             /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
             1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
             {} beginbfchar\n{entries}endbfchar\n\
             endcmap CMapName currentdict /CMap defineresource pop end end",
            map.len()
        );
        let widths: Vec<Object> = glyphs
            .iter()
            .enumerate()
            .flat_map(|(g, glyph)| {
                [
                    Object::Integer(g as i64),
                    Object::Array(vec![Object::Integer(i64::from(glyph.advance))]),
                ]
            })
            .collect();
        let mut doc = lopdf::Document::with_version("1.7");
        let file = doc.add_object(Stream::new(dictionary! {}, data));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "ABCDEF+Tiny", "Flags" => 32,
            "FontBBox" => vec![0.into(), (-300).into(), 1000.into(), 1000.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 700,
            "StemV" => 80, "FontFile2" => file,
        });
        let cid = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "ABCDEF+Tiny",
            "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
            "FontDescriptor" => descriptor, "CIDToGIDMap" => "Identity", "W" => widths,
        });
        let to_unicode = doc.add_object(Stream::new(dictionary! {}, cmap.into_bytes()));
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "ABCDEF+Tiny",
            "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()],
            "ToUnicode" => to_unicode,
        });
        let contents = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let pages_id = doc.new_object_id();
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => contents,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).expect("writes");
        out
    }

    /// Glyphs the map holds the characters of nowhere, as in the second
    /// file sent with #1806 (स्कूल came in as स्ूल, मुश्किल as मुक्किल,
    /// विश्वास as विविास, उपयुक्त as उपयुति): the glyph of क with the uu
    /// sign, the half form of श and a longer short i sign take their
    /// text from their outlines, and the half form of क, which is drawn
    /// unlike क, follows from the short i sign being known.
    #[test]
    fn glyphs_the_map_holds_nowhere_are_read_off_their_outlines() {
        // Glyphs of the test font: 1 क, 2 श, 3 ू, 4 ि, 6 कू, 7 श्, 8 a long
        // ि, 10 क् (its own shape), 12 स्, 13 ल, 14 म, 15 ु, 16 व, 17 ा,
        // 18 स, 19 उ, 20 प, 21 य, 22 त. The map gives each syllable's
        // characters in typed order to its glyphs in drawn order, the
        // first glyph getting the rest; a glyph keeps its first text.
        let words: [&[u16]; 5] = [
            &[21, 15, 8, 10, 22],      // युक्ति, drawn य ु ि क् त
            &[14, 15, 8, 7, 1, 13],    // मुश्किल, drawn म ु ि श् क ल
            &[12, 6, 13],              // स्कूल, drawn स् कू ल
            &[4, 16, 7, 16, 17, 18],   // विश्वास, drawn ि व श् व ा स
            &[19, 20, 21, 15, 10, 22], // उपयुक्त
        ];
        let map = [
            (21, "\u{092F}"),
            (15, "\u{0941}"),
            (8, "\u{0915}\u{094D}"),
            (10, "\u{0924}"),
            (22, "\u{093F}"),
            (14, "\u{092E}"),
            (7, "\u{0915}"),
            (1, "\u{0915}"),
            (13, "\u{0932}"),
            (12, "\u{0938}\u{094D}\u{0915}"),
            (6, "\u{0942}"),
            (4, "\u{093F}"),
            (16, "\u{0935}"),
            (17, "\u{093E}"),
            (18, "\u{0938}"),
            (19, "\u{0909}"),
            (20, "\u{092A}"),
        ];
        let bytes = glyph_pdf(&words, &map);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let texts: Vec<String> = imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some(spans.iter().map(|s| s.text.as_str()).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["युक्ति", "मुश्किल", "स्कूल", "विश्वास", "उपयुक्त"]);
    }

    /// A map with one entry for each glyph of a single character and
    /// none for the others, as a program that writes words glyph by
    /// glyph gives it (#5603): the glyph of क with the uu sign and the
    /// half form of श were left out of their words. Their outlines tell
    /// what they are; with a glyph nothing can name (a half form drawn
    /// unlike its letter) the font's text is drawn as curves, so that no
    /// letter goes missing.
    #[test]
    fn glyphs_the_map_leaves_out_are_not_dropped() {
        let texts = |words: &[&[u16]]| -> (Vec<String>, usize) {
            let map = [
                (1, "\u{0915}"),
                (2, "\u{0936}"),
                (3, "\u{0942}"),
                (4, "\u{093F}"),
                (13, "\u{0932}"),
                (16, "\u{0935}"),
                (17, "\u{093E}"),
                (18, "\u{0938}"),
            ];
            let bytes = glyph_pdf(words, &map);
            let mut ids = IdSource::default();
            let imp = parse(&bytes, &mut ids).expect("parse");
            let shapes = &imp.pages[0].shapes;
            let texts = shapes
                .iter()
                .filter_map(|s| match &s.kind {
                    ShapeKind::Text { spans, .. } => {
                        Some(spans.iter().map(|s| s.text.as_str()).collect())
                    }
                    _ => None,
                })
                .collect();
            let curves = shapes
                .iter()
                .filter(|s| matches!(s.kind, ShapeKind::Path { .. }))
                .count();
            (texts, curves)
        };
        // कूल drawn कू ल, विश्वास drawn ि व श् व ा स.
        let (text, curves) = texts(&[&[6, 13], &[4, 16, 7, 16, 17, 18]]);
        assert_eq!(text, ["कूल", "विश्वास"]);
        assert_eq!(curves, 0);
        // Glyph 10 (क् in a shape of its own) stays unnamed.
        let (text, curves) = texts(&[&[6, 13], &[10, 16]]);
        assert!(text.is_empty(), "{text:?}");
        assert_eq!(curves, 2);
        // A file that shows only glyphs the map names is left alone.
        let (text, curves) = texts(&[&[1, 13]]);
        assert_eq!((text, curves), (vec!["कल".to_string()], 0));
    }

    /// Bold made up by striking each word twice, the second time half a
    /// unit aside inside marked content with an empty ActualText (#5603):
    /// every word came in twice, one copy on top of the other. The
    /// second strike is no text; the word is bold. Other glyphs inside
    /// such content keep their characters.
    #[test]
    fn a_word_struck_twice_is_one_bold_word() {
        let page = |content: &str| -> Vec<(String, bool)> {
            let cmap = "/CIDInit /ProcSet findresource begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <41> <0915> <43> <0924> endbfchar endcmap";
            let font = "<< /Type /Font /Subtype /TrueType /BaseFont /Mangal /FirstChar 65 /LastChar 67 /Widths [500 500 500] /ToUnicode 6 0 R >>".to_string();
            let bytes = one_page(
                content,
                "<< /Font << /F1 5 0 R >> >>",
                &[font, stream("", cmap)],
            );
            let mut ids = IdSource::default();
            let imp = parse(&bytes, &mut ids).expect("parse");
            imp.pages[0]
                .shapes
                .iter()
                .filter_map(|s| match &s.kind {
                    ShapeKind::Text { spans, .. } => {
                        Some((spans[0].text.clone(), spans[0].bold))
                    }
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            page(
                "BT /F1 16 Tf 1 0 0 1 0 0 Tm 20 50 Td (A) Tj 8 0 Td (C) Tj 1 0 0 1 0 0 Tm \
                 /Span << /ActualText <> >> BDC 19.5 50 Td (A) Tj 8 0 Td (C) Tj EMC ET"
            ),
            [("कत".to_string(), true)]
        );
        // Not a second strike: other letters, or the same ones further on.
        assert_eq!(
            page(
                "BT /F1 16 Tf 1 0 0 1 0 0 Tm 20 50 Td (A) Tj 8 0 Td (C) Tj \
                 /Span << /ActualText <> >> BDC 8 0 Td (A) Tj 8 0 Td (C) Tj EMC ET"
            ),
            [("कतकत".to_string(), false)]
        );
        // Struck once, the word is not bold.
        assert_eq!(
            page("BT /F1 16 Tf 20 50 Td (A) Tj 8 0 Td (C) Tj ET"),
            [("कत".to_string(), false)]
        );
    }

    /// Older fonts cut the words of a style short: "-Regu" is the
    /// regular face (it was taken for part of the family's name, and the
    /// installed font was not found, #5603), "-ReguItal" the italic one.
    #[test]
    fn short_style_words_are_not_the_family() {
        assert_eq!(
            split_font_name("NimbusSanL-Regu"),
            ("NimbusSanL".to_string(), false, false)
        );
        assert_eq!(
            split_font_name("ABCDEF+NimbusSanL-ReguItal"),
            ("NimbusSanL".to_string(), false, true)
        );
        assert_eq!(
            split_font_name("NimbusSanL-BoldItal"),
            ("NimbusSanL".to_string(), true, true)
        );
        // A name that only ends like the short word stays whole.
        assert_eq!(split_font_name("Capital").0, "Capital");
    }

    /// A two-byte font whose file says nothing of what its glyphs stand
    /// for (no ToUnicode map, an identity encoding) came in as empty text,
    /// and Hebrew text of such a PDF was missing (#4645): its glyphs are
    /// drawn as curves from the embedded font, in place.
    #[test]
    fn glyphs_without_characters_come_in_as_curves() {
        let bytes = glyph_pdf(&[&[1, 13, 14]], &[]);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 1, "{shapes:?}");
        let ShapeKind::Path { path, .. } = &shapes[0].kind else {
            panic!("{:?}", shapes[0].kind);
        };
        assert!(path.elements().len() > 3);
        assert_eq!(shapes[0].fill, Fill::Solid(Color::BLACK));
        // With a map the glyphs stay text.
        let bytes = glyph_pdf(&[&[1, 13, 14]], &[(1, "\u{0915}"), (13, "\u{0932}"), (14, "\u{092E}")]);
        let imp = parse(&bytes, &mut ids).expect("parse");
        assert!(matches!(imp.pages[0].shapes[0].kind, ShapeKind::Text { .. }));
    }

    /// A PDF whose text is in an embedded Type 1 font (`FontFile`) with
    /// a built-in encoding of its own, and `encoding` as the font's
    /// `/Encoding` entry (none when `None`): the bytes 0xEC 0xF8 0x9A
    /// 0x41 shown.
    fn type1_pdf(encoding: Option<lopdf::Object>) -> Vec<u8> {
        // The clear-text part of a Type 1 program; the encrypted part
        // (charstrings) is not read for the encoding.
        let program = b"%!PS-AdobeFont-1.0: ABCDEF+Liberec 001.000\n\
            12 dict begin\n/FontName /ABCDEF+Liberec def\n\
            /Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n\
            dup 65 /A put\ndup 154 /scaron put\ndup 236 /ecaron put\n\
            dup 248 /rcaron put\nreadonly def\ncurrentdict end\n\
            currentfile eexec\n\x8a\x1b\x00\xff"
            .to_vec();
        type1_pdf_with(encoding, program)
    }

    fn type1_pdf_with(encoding: Option<lopdf::Object>, program: Vec<u8>) -> Vec<u8> {
        embedded_font_pdf(encoding, program, false, b"<ECF89A41>")
    }

    /// A one-page PDF showing `shown` (a string operand) in a simple font
    /// that embeds `program`: a Type 1 program (`FontFile`), or a bare
    /// CFF one (`FontFile3` of subtype `Type1C`) with `cff`.
    fn embedded_font_pdf(
        encoding: Option<lopdf::Object>,
        program: Vec<u8>,
        cff: bool,
        shown: &[u8],
    ) -> Vec<u8> {
        use lopdf::{dictionary, Object, Stream};
        let mut doc = lopdf::Document::with_version("1.4");
        let file = doc.add_object(Stream::new(
            if cff {
                dictionary! { "Subtype" => "Type1C" }
            } else {
                dictionary! { "Length1" => 300, "Length2" => 4, "Length3" => 0 }
            },
            program,
        ));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "ABCDEF+Liberec", "Flags" => 32,
            "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 900.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 700,
            "StemV" => 80,
        });
        if let Ok(d) = doc.get_object_mut(descriptor).and_then(Object::as_dict_mut) {
            d.set(if cff { "FontFile3" } else { "FontFile" }, file);
        }
        let mut font = dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ABCDEF+Liberec",
            "FirstChar" => 0, "LastChar" => 255, "FontDescriptor" => descriptor,
        };
        if let Some(e) = encoding {
            font.set("Encoding", e);
        }
        let font = doc.add_object(font);
        let mut content = b"BT /F1 12 Tf 1 0 0 1 20 800 Tm ".to_vec();
        content.extend_from_slice(shown);
        content.extend_from_slice(b" Tj ET\n");
        let contents = doc.add_object(Stream::new(dictionary! {}, content));
        let pages_id = doc.new_object_id();
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => contents,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).expect("writes");
        out
    }

    fn page_text(bytes: &[u8]) -> String {
        let mut ids = IdSource::default();
        let imp = parse(bytes, &mut ids).expect("parse");
        imp.pages[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => {
                    Some(spans.iter().map(|s| s.text.as_str()).collect::<String>())
                }
                _ => None,
            })
            .collect()
    }

    /// An embedded Type 1 font with no `/Encoding` in the PDF takes its
    /// codes from the program's own encoding: Czech letters came in as
    /// the Windows code page's (ì ø š for ě ř š) (#3810).
    #[test]
    fn type1_fonts_without_an_encoding_use_their_own() {
        assert_eq!(page_text(&type1_pdf(None)), "ěřšA");
    }

    /// Differences with no base encoding change the program's own
    /// encoding, not the Standard one; a named encoding still wins.
    #[test]
    fn type1_differences_start_from_the_program_s_encoding() {
        use lopdf::{dictionary, Object};
        let diff = dictionary! {
            "Type" => "Encoding",
            "Differences" => vec![Object::Integer(65), Object::Name(b"Aacute".to_vec())],
        };
        assert_eq!(
            page_text(&type1_pdf(Some(Object::Dictionary(diff)))),
            "ěřšÁ"
        );
        let named = Object::Name(b"WinAnsiEncoding".to_vec());
        assert_eq!(page_text(&type1_pdf(Some(named))), "\u{ec}\u{f8}\u{161}A");
    }

    /// Text in an embedded Type 1 font comes in as curves from the
    /// font's own outlines when asked: the accented letters drawn by
    /// `seac` as letter and accent (#3810).
    #[test]
    fn type1_text_comes_in_as_curves_from_the_font() {
        let accent = charstring(&[
            Ok(0),
            Ok(300),
            Err(13),
            Ok(0),
            Ok(700),
            Err(21),
            Ok(100),
            Err(6),
            Ok(100),
            Err(7),
            Ok(-100),
            Err(6),
            Err(9),
            Err(14),
        ]);
        let composite = |base: i32| {
            charstring(&[
                Ok(100),
                Ok(700),
                Err(13),
                Ok(100),
                Ok(150),
                Ok(0),
                Ok(base),
                Ok(207),
                Err(12 * 256 + 6),
            ])
        };
        let font = program(
            &[
                ("A", square()),
                ("e", square()),
                ("r", square()),
                ("s", square()),
                ("caron", accent),
                ("ecaron", composite(101)),
                ("rcaron", composite(114)),
                ("scaron", composite(115)),
            ],
            &[(65, "A"), (154, "scaron"), (236, "ecaron"), (248, "rcaron")],
        );
        let bytes = type1_pdf_with(None, font);
        let mut ids = IdSource::default();
        let options = ImportOptions {
            text_as_curves: true,
            ..ImportOptions::default()
        };
        let imp = parse_with_options(&bytes, &mut ids, "", options).expect("parse");
        let shapes = &imp.pages[0].shapes;
        assert_eq!(shapes.len(), 1, "{:?}", imp.warnings);
        let ShapeKind::Path { path, .. } = &shapes[0].kind else {
            panic!("curves expected: {:?}", shapes[0].kind);
        };
        let moves = path
            .elements()
            .iter()
            .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
            .count();
        // Three letters with an accent each, and the A.
        assert_eq!(moves, 7);
    }

    /// The bare CFF program (the `CFF ` table) of the Type 1 `font`
    /// converted.
    fn cff_program(font: &[u8]) -> Vec<u8> {
        let sfnt = tracedraw_text::type1::convert(font, None).expect("converts");
        let raw = ttf_parser::RawFace::parse(&sfnt, 0).expect("sfnt");
        raw.table(ttf_parser::Tag::from_bytes(b"CFF "))
            .expect("CFF table")
            .to_vec()
    }

    fn curve_moves(bytes: &[u8]) -> usize {
        let mut ids = IdSource::default();
        let options = ImportOptions {
            text_as_curves: true,
            ..ImportOptions::default()
        };
        let imp = parse_with_options(bytes, &mut ids, "", options).expect("parse");
        imp.pages[0]
            .shapes
            .iter()
            .map(|s| match &s.kind {
                ShapeKind::Path { path, .. } => path
                    .elements()
                    .iter()
                    .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
                    .count(),
                other => panic!("curves expected: {other:?}"),
            })
            .sum()
    }

    /// Text in an embedded CFF font whose codes the PDF names in
    /// `Differences` comes in as curves by those glyph names: accented
    /// letters and other glyphs with no code in the program's own
    /// encoding were left out, leaving gaps in the words (#3810).
    #[test]
    fn cff_text_as_curves_follows_the_pdf_s_glyph_names() {
        use lopdf::{dictionary, Object};
        let font = cff_program(&program(
            &[
                ("ecaron", square()),
                ("rcaron", square()),
                ("m.sc", square()),
                ("uni00A0", square()),
            ],
            &[],
        ));
        let name = |n: &str| Object::Name(n.as_bytes().to_vec());
        let diff = dictionary! {
            "Type" => "Encoding",
            "BaseEncoding" => "WinAnsiEncoding",
            "Differences" => vec![
                Object::Integer(1), name("ecaron"), name("m.sc"),
                Object::Integer(127), name("rcaron"),
            ],
        };
        let encoding = Some(Object::Dictionary(diff));
        let bytes = embedded_font_pdf(encoding, font.clone(), true, b"<01027F>");
        assert_eq!(curve_moves(&bytes), 3);
        // A code of the base encoding finds its glyph by the name of its
        // character (0xA0 of the Windows code page).
        let named = Object::Name(b"WinAnsiEncoding".to_vec());
        let bytes = embedded_font_pdf(Some(named), font, true, b"<A0>");
        assert_eq!(curve_moves(&bytes), 1);
    }

    #[test]
    fn a_standard_encoded_type1_program_has_no_encoding_of_its_own() {
        let p = b"%!FontType1-1.0: X\n/FontName /X def /Encoding StandardEncoding def currentfile eexec\n";
        assert!(tracedraw_text::type1::own_encoding(p).is_none());
        let p = b"%!FontType1-1.0: X\n/Encoding 256 array dup 32 /space put dup 200 /Zcaron put readonly def currentfile eexec\n";
        assert_eq!(
            tracedraw_text::type1::own_encoding(p),
            Some(vec![(32, "space".to_string()), (200, "Zcaron".to_string())])
        );
    }

    fn num(v: i32, out: &mut Vec<u8>) {
        match v {
            -107..=107 => out.push((v + 139) as u8),
            108..=1131 => {
                let w = v - 108;
                out.push((w / 256 + 247) as u8);
                out.push((w % 256) as u8);
            }
            -1131..=-108 => {
                let w = -v - 108;
                out.push((w / 256 + 251) as u8);
                out.push((w % 256) as u8);
            }
            _ => {
                out.push(255);
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
    }

    fn encrypt(plain: &[u8], key: u16, lead: usize) -> Vec<u8> {
        let mut r = key;
        let mut out = Vec::new();
        for &p in std::iter::repeat_n(&0u8, lead).chain(plain) {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            out.push(c);
        }
        out
    }

    /// A charstring from numbers and operators (`Err` for an operator,
    /// escape operators as 12 * 256 + n).
    fn charstring(items: &[Result<i32, u16>]) -> Vec<u8> {
        let mut out = Vec::new();
        for it in items {
            match it {
                Ok(v) => num(*v, &mut out),
                Err(op) if *op >= 12 * 256 => out.extend_from_slice(&[12, (*op - 12 * 256) as u8]),
                Err(op) => out.push(*op as u8),
            }
        }
        out
    }

    /// A Type 1 program (#3810 tests) with the charstrings `glyphs` (by name), the
    /// `encoding` entries and one subroutine (0: a plain return), its
    /// private part encrypted as `eexec` writes it.
    fn program(glyphs: &[(&str, Vec<u8>)], encoding: &[(u8, &str)]) -> Vec<u8> {
        let mut clear = String::from(
            "%!PS-AdobeFont-1.0: Test 001.000\n12 dict begin\n/FontName /Test def\n\
             /FontMatrix [0.001 0 0 0.001 0 0] readonly def\n\
             /Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n",
        );
        for (c, n) in encoding {
            clear.push_str(&format!("dup {c} /{n} put\n"));
        }
        clear.push_str("readonly def\ncurrentdict end\ncurrentfile eexec\n");
        let mut private: Vec<u8> =
            b"dup /Private 8 dict dup begin\n/lenIV 4 def\n/Subrs 1 array\n".to_vec();
        let ret = encrypt(&[11], 4330, 4);
        private.extend_from_slice(format!("dup 0 {} RD ", ret.len()).as_bytes());
        private.extend_from_slice(&ret);
        private.extend_from_slice(b" NP\nND\n2 index /CharStrings ");
        private.extend_from_slice(format!("{} dict dup begin\n", glyphs.len()).as_bytes());
        for (name, cs) in glyphs {
            let enc = encrypt(cs, 4330, 4);
            private.extend_from_slice(format!("/{name} {} RD ", enc.len()).as_bytes());
            private.extend_from_slice(&enc);
            private.extend_from_slice(b" ND\n");
        }
        private.extend_from_slice(b"end\nend\nmark currentfile closefile\n");
        let mut out = clear.into_bytes();
        out.extend(encrypt(&private, 55665, 4));
        out
    }

    /// A square glyph 100 to 600 on both axes.
    fn square() -> Vec<u8> {
        charstring(&[
            Ok(100),
            Ok(700),
            Err(13), // hsbw
            Ok(100),
            Err(4), // vmoveto
            Ok(500),
            Err(6), // hlineto
            Ok(500),
            Err(7),
            Ok(-500),
            Err(6),
            Err(9), // closepath
            Err(14),
        ])
    }
}

#[cfg(test)]
mod soft_mask_tests {
    use super::*;
    use tracedraw_core::live::Effect;

    /// A transparency that fades across an object goes out as a luminosity
    /// soft mask (#2615) and comes back as the same fading transparency,
    /// not as a solid object.
    #[test]
    fn a_fading_transparency_comes_back() {
        let mut doc = tracedraw_core::Document::default();
        let mut p = tracedraw_core::BezPath::new();
        p.move_to((20.0, 20.0));
        p.line_to((120.0, 20.0));
        p.line_to((120.0, 80.0));
        p.line_to((20.0, 80.0));
        p.close_path();
        let mut sq = Shape::new(
            ShapeId(1),
            ShapeKind::Path {
                path: p,
                closed: true,
            },
        );
        sq.fill = Fill::Solid(Color::rgb8(200, 30, 30));
        sq.stroke = None;
        let mask = Fill::Fountain(Fountain {
            kind: FountainKind::Linear,
            stops: vec![
                Stop::new(0.0, Color::rgb8(255, 255, 255)),
                Stop::new(1.0, Color::rgb8(0, 0, 0)),
            ],
            angle: 0.0,
            ..Default::default()
        });
        sq.effects.push(Effect::Transparency {
            mask,
            merge: Default::default(),
            target: 2,
        });
        doc.pages[0].layers[0].shapes.push(sq);
        let bytes = crate::pdf::document_to_pdf(&doc);
        let mut ids = IdSource::default();
        let imp = parse(&bytes, &mut ids).expect("parse");
        let mut found = Vec::new();
        fn walk<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
            for s in shapes {
                match &s.kind {
                    ShapeKind::ClipFrame { contents, .. } => walk(contents, out),
                    ShapeKind::Group { children } => walk(children, out),
                    _ => out.push(s),
                }
            }
        }
        walk(&imp.pages[0].shapes, &mut found);
        let red: Vec<_> = found
            .iter()
            .filter(|s| matches!(s.fill, Fill::Solid(c) if c.to_rgb8() == [200, 30, 30]))
            .collect();
        assert_eq!(red.len(), 1, "{found:#?}");
        let Some(Effect::Transparency { mask, .. }) = red[0].effects.first() else {
            panic!("no transparency: {:?} {:?}", red[0].effects, imp.warnings);
        };
        let Fill::Fountain(f) = mask else {
            panic!("{mask:?}");
        };
        assert_eq!(f.kind, FountainKind::Linear);
        assert!(f.angle.abs() < 1.0, "{}", f.angle);
        let first = f.stops.first().unwrap().color.to_rgb8();
        let last = f.stops.last().unwrap().color.to_rgb8();
        assert!(first[0] > 240 && last[0] < 15, "{first:?} {last:?}");
        // Nothing else of the mask's own painting is left on the page.
        assert_eq!(found.len(), 1, "{found:#?}");
    }
}
