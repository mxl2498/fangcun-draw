//! System clipboard and external bitmap editing.
//!
//! Copy puts the selection on the system clipboard next to the internal
//! clipboard, so other applications can paste it: as SVG text, and on X11
//! and Wayland desktops also as an SVG image and a PNG picture (#2288). Paste Special
//! offers the system clipboard's content as text, as a bitmap or as vector
//! objects (SVG). Image > Edit Bitmap hands a PNG to the system's image
//! editor and Update from Link reads it back.

use crate::app::App;
use crate::i18n::{tr, trf};
use tracedraw_core::{
    document::{ShapeKind, TextSpan},
    geometry::Point,
    Command, ShapeId,
};

/// One native paste in flight. Keeping a single receiver bounds bitmap memory.
pub struct PendingPaste {
    ready: std::sync::mpsc::Receiver<Result<PreparedPaste, String>>,
    instance: u64,
    page: tracedraw_core::PageId,
    layer: Option<tracedraw_core::LayerId>,
    at: Option<Point>,
    center: Point,
    mark: Option<Mark>,
    above: Option<ShapeId>,
}

#[cfg_attr(any(target_arch = "wasm32", target_os = "android"), allow(dead_code))]
enum PreparedPaste {
    Internal,
    Vector(Vec<tracedraw_core::Shape>),
    External {
        content: ClipboardContent,
        image: Result<Option<crate::ops::PreparedImage>, String>,
    },
}

/// Retry only temporary clipboard contention, away from the UI thread.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn retry_clipboard<T>(
    mut read: impl FnMut() -> Result<T, arboard::Error>,
    mut wait: impl FnMut(std::time::Duration),
) -> Result<Option<T>, String> {
    for attempt in 0..8 {
        match read() {
            Ok(value) => return Ok(Some(value)),
            Err(arboard::Error::ContentNotAvailable) => return Ok(None),
            Err(arboard::Error::ClipboardOccupied) if attempt < 7 => {
                wait(std::time::Duration::from_millis(50));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(None)
}

#[cfg(windows)]
fn read_windows_picture() -> Result<Option<image::RgbaImage>, String> {
    for attempt in 0..8 {
        match crate::win_clipboard::read_picture_result() {
            Ok(Some(bytes)) => {
                return crate::files::decode_picture(&bytes)
                    .map_err(|error| error.to_string())
                    .and_then(crate::files::rgba8_of)
                    .map(Some);
            }
            Ok(None) => return Ok(None),
            Err(_) if attempt < 7 => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(error) => return Err(error),
        }
    }
    Err("the copied picture could not be read after retrying the clipboard".into())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_native_paste(mark: Option<Mark>) -> Result<PreparedPaste, String> {
    read_stable_snapshot(|seq| read_native_paste_once(seq, mark), change_count)
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_stable_snapshot<T>(
    mut read: impl FnMut(Option<u32>) -> Result<T, String>,
    mut sequence: impl FnMut() -> Option<u32>,
) -> Result<T, String> {
    for _ in 0..3 {
        let before = sequence();
        let result = read(before);
        let after = sequence();
        // A delayed-rendering owner can advance the sequence while a large
        // image is first read. Repeat the entire snapshot on the worker so
        // this normal first read is not mistaken for a failed paste.
        if before.is_none() || before == after {
            return result;
        }
    }
    Err("the clipboard kept changing while the paste was being read; paste again".into())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_native_paste_once(seq: Option<u32>, mark: Option<Mark>) -> Result<PreparedPaste, String> {
    let (text_offered, files_offered) = x11_offers_text_and_files().unwrap_or((true, true));
    let mut content = with_clipboard(|cb| {
        let text = if text_offered {
            retry_clipboard(|| cb.get_text(), std::thread::sleep)?.filter(|t| !t.is_empty())
        } else {
            None
        };
        let files = if files_offered {
            retry_clipboard(|| cb.get().file_list(), std::thread::sleep)?
                .unwrap_or_default()
                .into_iter()
                .map(without_line_end)
                .collect()
        } else {
            Vec::new()
        };
        // Cells copied in a spreadsheet: their HTML too, for their look
        // (#5600).
        let html = text
            .as_deref()
            .filter(|t| crate::table_clipboard::spreadsheet_cells(t))
            .and_then(|_| cb.get().html().ok())
            .filter(|h| h.to_ascii_lowercase().contains("<table"));
        Ok::<_, String>(ClipboardContent {
            text,
            files,
            html,
            ..Default::default()
        })
    })
    .ok_or_else(|| "the system clipboard is unavailable".to_string())??;
    content.vector = read_vector();
    with_mathml(&mut content);
    prepare_paste_content(content, seq, mark, read_native_image)
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn prepare_paste_content(
    mut content: ClipboardContent,
    seq: Option<u32>,
    mark: Option<Mark>,
    read_image: impl FnOnce() -> Result<Option<image::RgbaImage>, String>,
) -> Result<PreparedPaste, String> {
    if mark.is_some_and(|m| m.still_holds(seq, &content.text, &content.files, || None))
        && (seq.is_some() || content.text.is_some() || !content.files.is_empty())
    {
        return Ok(PreparedPaste::Internal);
    }
    // Cells a spreadsheet copied come with a metafile of them: the cells
    // make a table, not the metafile's drawing (#4633: the desktop paste
    // read here took the metafile, so spreadsheet cells never pasted as
    // a table on Windows).
    let cells = pasted_cells(&content) || pasted_math(&content);
    if content.files.is_empty() && !cells {
        if let Some(bytes) = content.vector.take() {
            if let Some(shapes) = parse_vector_shapes(&bytes) {
                return Ok(PreparedPaste::Vector(shapes));
            }
        }
    }
    // The picture of the cells is not read either: it was placed in
    // their stead before the table was ever looked at (#4633: on macOS,
    // where no metafile comes, the cells still pasted as a picture).
    let image_read = (|| {
        if content.files.is_empty() && !content.is_svg() && !cells {
            content.image = read_image()?;
        }
        Ok::<(), String>(())
    })();
    if image_read.is_ok()
        && mark.is_some_and(|m| {
            m.still_holds(seq, &content.text, &content.files, || {
                content.image.as_ref().map(image_sample)
            })
        })
    {
        return Ok(PreparedPaste::Internal);
    }
    let image = image_read.and_then(|()| {
        content
            .image
            .take()
            .map(crate::ops::PreparedImage::encode)
            .transpose()
    });
    Ok(PreparedPaste::External { content, image })
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_native_image() -> Result<Option<image::RgbaImage>, String> {
    #[cfg(windows)]
    {
        read_windows_picture()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Ok(read_image())
    }
    #[cfg(all(not(windows), not(all(unix, not(target_os = "macos")))))]
    {
        let image = with_clipboard(|cb| retry_clipboard(|| cb.get_image(), std::thread::sleep))
            .ok_or_else(|| "the system clipboard is unavailable".to_string())??;
        image
            .map(|img| {
                let width = u32::try_from(img.width).map_err(|e| e.to_string())?;
                let height = u32::try_from(img.height).map_err(|e| e.to_string())?;
                image::RgbaImage::from_raw(width, height, img.bytes.into_owned())
                    .ok_or_else(|| "the clipboard image dimensions are invalid".to_string())
            })
            .transpose()
    }
}

/// Whether the clipboard's text is cells a spreadsheet copied (with the
/// vector picture it puts beside them, one row or column counts too), so
/// the paste makes a table of them, not the picture (#4633, #4555).
fn pasted_cells(content: &ClipboardContent) -> bool {
    let had_vector = content.vector.is_some();
    content.text.as_deref().is_some_and(|t| {
        crate::table_clipboard::looks_tabular(t)
            || t.contains('\t')
            || (had_vector && crate::table_clipboard::spreadsheet_cells(t))
    })
}

/// What the system clipboard currently offers.
#[derive(Debug, Clone, Default)]
pub struct ClipboardContent {
    pub text: Option<String>,
    pub image: Option<image::RgbaImage>,
    /// Files copied in a file manager.
    pub files: Vec<std::path::PathBuf>,
    /// Vector data another drawing program copied: SVG, PDF or EMF bytes
    /// (#2514). Pasted as objects before the picture the same copy holds.
    pub vector: Option<Vec<u8>>,
    /// The HTML a spreadsheet copies its cells as too, read only when the
    /// text is cells: the table pasted keeps their look (#5600).
    pub html: Option<String>,
}

impl ClipboardContent {
    pub fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.image.is_none()
            && self.files.is_empty()
            && self.vector.is_none()
    }

    /// What a [`Mark`] keeps of this content.
    pub fn mark(&self, seq: Option<u32>) -> Mark {
        Mark {
            seq,
            text: hash_of(&self.text),
            files: hash_of(&self.files),
            image: self.image.as_ref().map(image_sample),
        }
    }

    pub fn is_svg(&self) -> bool {
        self.text
            .as_deref()
            .map(|t| t.trim_start().starts_with('<') && t.contains("<svg"))
            .unwrap_or(false)
    }
}

/// Text that is a DXF drawing: its first two lines, group code 0 and
/// `SECTION`, as every DXF file starts.
fn is_dxf_text(t: &str) -> bool {
    let mut lines = t
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    lines.next() == Some("0") && lines.next() == Some("SECTION")
}

/// What the system clipboard held when TraceDraw copied, so that a paste
/// can tell whether something was copied elsewhere since (#183). Where
/// the system counts clipboard changes (Windows) the count decides and
/// nothing is read; elsewhere the text and the files decide, and a
/// picture is decoded and sampled only when there is neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark {
    /// The system's change count (Windows), `None` where there is none.
    pub seq: Option<u32>,
    text: u64,
    files: u64,
    image: Option<u64>,
}

impl Mark {
    /// Whether the clipboard, now at change count `seq` with `text` and
    /// `files`, still holds what was marked; `image` decodes and samples
    /// its picture, called only when the rest cannot tell.
    pub fn still_holds(
        &self,
        seq: Option<u32>,
        text: &Option<String>,
        files: &[std::path::PathBuf],
        image: impl FnOnce() -> Option<u64>,
    ) -> bool {
        if let (Some(then), Some(now)) = (self.seq, seq) {
            return then == now;
        }
        if hash_of(text) != self.text || hash_of(&files) != self.files {
            return false;
        }
        // Equal text or files: the same copy (a picture copied elsewhere
        // replaces them).
        if text.is_some() || !files.is_empty() {
            return true;
        }
        image() == self.image
    }
}

fn hash_of<T: std::hash::Hash + ?Sized>(v: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// A picture's size and about 4096 of its bytes spread over it: enough to
/// tell two copied pictures apart without hashing 48 MB.
fn image_sample(img: &image::RgbaImage) -> u64 {
    use std::hash::{Hash, Hasher};
    let raw = img.as_raw();
    let step = (raw.len() / 4096).max(1);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (img.width(), img.height()).hash(&mut h);
    for b in raw.iter().step_by(step) {
        b.hash(&mut h);
    }
    h.finish()
}

/// Whether a copy on Windows puts its SVG source on the clipboard as
/// text beside the picture formats: only when there is no picture
/// (`picture` false). A spreadsheet takes text before a metafile, so a
/// copy pasted in a sheet came in as SVG source in its cells, where the
/// drawing was meant (#3461); the SVG itself stays under `image/svg+xml`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn svg_text_beside(picture: bool) -> bool {
    !picture
}

/// The system's clipboard change count: Windows counts every change, so
/// a paste can tell nothing changed without reading the clipboard.
#[cfg(windows)]
pub fn change_count() -> Option<u32> {
    // 32-bit Windows: the DLL exports the plain name, not the stdcall
    // decorated one raw-dylib imports by default (#1975).
    #[cfg_attr(
        target_arch = "x86",
        link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
    )]
    #[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
    unsafe extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    // SAFETY: no arguments, it only returns a number (0 without access to
    // the window station).
    let n = unsafe { GetClipboardSequenceNumber() };
    (n != 0).then_some(n)
}

#[cfg(not(windows))]
pub fn change_count() -> Option<u32> {
    None
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_system_text_and_files() -> ClipboardContent {
    read_text_and_files()
}

#[cfg(target_arch = "wasm32")]
fn read_system_text_and_files() -> ClipboardContent {
    ClipboardContent::default()
}

/// The system clipboard's text and files on Android, through the
/// activity's clipboard service: documents other applications copied
/// (content URIs) are named like the ones the document picker returns,
/// so pasting imports them; a lone picture is the clipboard's picture
/// ([`read_system_image`]), placed as a bitmap (#1403).
#[cfg(target_os = "android")]
fn read_system_text_and_files() -> ClipboardContent {
    let (files, _) = split_documents(crate::android::clipboard::documents());
    ClipboardContent {
        text: crate::android::clipboard::text(),
        image: None,
        files,
        vector: None,
        html: None,
    }
}

/// A document on the clipboard (Android): its content URI, MIME type and
/// shown name.
#[cfg(any(target_os = "android", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipDocument {
    pub uri: String,
    pub mime: String,
    pub name: String,
}

/// The documents `getClipboardDocuments` lists (Android): one per line,
/// "uri TAB mime TAB name".
#[cfg(any(target_os = "android", test))]
pub fn parse_clip_documents(lines: &str) -> Vec<ClipDocument> {
    lines
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let uri = parts.next()?.trim();
            if uri.is_empty() {
                return None;
            }
            Some(ClipDocument {
                uri: uri.to_string(),
                mime: parts.next().unwrap_or("").trim().to_string(),
                name: parts.next().unwrap_or("").trim().to_string(),
            })
        })
        .collect()
}

/// The clipboard's documents as files to import, or the URI of its
/// picture when it holds one picture alone (copied from a gallery, a
/// browser or a chat: placed as a bitmap like a picture copied on the
/// desktop). Several documents are all imported.
#[cfg(any(target_os = "android", test))]
fn split_documents(docs: Vec<ClipDocument>) -> (Vec<std::path::PathBuf>, Option<String>) {
    if let [doc] = docs.as_slice() {
        if doc.mime.starts_with("image/") {
            return (Vec::new(), Some(doc.uri.clone()));
        }
    }
    let files = docs
        .iter()
        .map(|d| crate::files::document_path(&d.uri, &d.name))
        .collect();
    (files, None)
}

/// The system clipboard's text, read where the system lets an
/// application read it (not in a browser, which hands it only to paste
/// events).
pub fn system_text() -> Option<String> {
    read_system_text_and_files().text
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_system_image() -> Option<image::RgbaImage> {
    read_image()
}

#[cfg(target_arch = "wasm32")]
fn read_system_image() -> Option<image::RgbaImage> {
    None
}

/// The picture another application copied (Android): one image document
/// alone on the clipboard, decoded.
#[cfg(target_os = "android")]
fn read_system_image() -> Option<image::RgbaImage> {
    let (_, uri) = split_documents(crate::android::clipboard::documents());
    let bytes = crate::android::documents::read(&uri?).ok()?;
    match crate::files::decode_picture(&bytes)
        .map_err(|e| e.to_string())
        .and_then(crate::files::rgba8_of)
    {
        Ok(img) => Some(img),
        Err(e) => {
            log::warn!("the copied picture cannot be read: {e}");
            None
        }
    }
}

/// The system clipboard as seen by the browser build: empty, because
/// browsers hand clipboard contents only to paste events and, in the
/// background, to a clipboard read ([`Handed`]).
#[cfg(target_arch = "wasm32")]
pub fn read_system() -> ClipboardContent {
    ClipboardContent::default()
}

/// The system clipboard on Android: its text, documents and picture
/// (`android.rs`).
#[cfg(target_os = "android")]
pub fn read_system() -> ClipboardContent {
    let mut content = read_system_text_and_files();
    content.image = read_system_image();
    content
}

/// Read text, files and image from the system clipboard; failures yield
/// `None` fields (headless sessions have no clipboard).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn read_system() -> ClipboardContent {
    let mut content = read_text_and_files();
    content.image = read_image();
    content
}

thread_local! {
    /// The one connection to the system clipboard, kept for the session
    /// (#1488): a new one for each read cost a new connection to the X
    /// server each time.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    static SYSTEM_CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with the system clipboard, opened on first use; `None` when it
/// cannot be opened (headless sessions have no clipboard).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn with_clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> T) -> Option<T> {
    SYSTEM_CLIPBOARD.with(|cell| {
        let mut cb = cell.try_borrow_mut().ok()?;
        if cb.is_none() {
            *cb = arboard::Clipboard::new().ok();
        }
        cb.as_mut().map(f)
    })
}

/// [`with_clipboard`] for the other parts of the app (a table's cells as
/// HTML, #4146).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(crate) fn with_system_clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> T) -> Option<T> {
    with_clipboard(f)
}

/// Whether the clipboard offers text and a list of files, where
/// TraceDraw reads its list of types before the clipboard library reads
/// it (an X11 desktop: no `WAYLAND_DISPLAY`); `None` elsewhere, where the
/// library is asked for both.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn x11_offers_text_and_files() -> Option<(bool, bool)> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return crate::x11_clipboard::offer().map(|o| (o.has_text(), o.has_files()));
    }
    None
}

/// Whether a paste shortcut may read the clipboard's text: asked by the
/// windowing layer before each one (`eframe::set_paste_text_gate`). On an
/// X11 desktop only when the clipboard offers text: a program that holds
/// a picture alone may answer a text request with the picture sent in
/// parts, which the text read stops after the first part, and then wait
/// for the rest and answer nobody, so the picture never pasted and the
/// window froze for the reads that waited (#1488).
///
/// On Linux the windowing layer reads the text only for a field that
/// has the keyboard or an active table cell (see
/// [`note_paste_reads_text_now`]): elsewhere the paste reads the
/// clipboard off the window's thread, so a program that is slow to hand
/// over its text (a chat message copied in a browser, #4636) no longer
/// holds the window until the desktop calls it not responding.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn paste_may_read_text() -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    if !PASTE_READS_TEXT_NOW.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    #[cfg(windows)]
    {
        #[cfg_attr(
            target_arch = "x86",
            link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
        )]
        #[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
        unsafe extern "system" {
            fn IsClipboardFormatAvailable(format: u32) -> i32;
        }
        // SAFETY: this only inspects the available formats and does not open
        // the clipboard or request delayed image rendering from its owner.
        unsafe { IsClipboardFormatAvailable(13) != 0 }
    }
    #[cfg(not(windows))]
    x11_offers_text_and_files().is_none_or(|(text, _)| text)
}

/// Whether a paste shortcut now goes to a field or a table cell, which
/// take the text the windowing layer reads with the key; set each frame.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
static PASTE_READS_TEXT_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Set each frame: whether a field or an active table cell has the
/// keyboard (see [`paste_may_read_text`], #4636).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn note_paste_reads_text_now(now: bool) {
    PASTE_READS_TEXT_NOW.store(now, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a paste into the text being edited reads the clipboard on a
/// thread of its own (Linux, where the windowing layer no longer reads
/// it with the key, #4636).
fn text_read_off_thread() -> bool {
    cfg!(all(unix, not(target_os = "macos"), not(target_os = "android"), not(test)))
}

/// The clipboard's text and files, not its picture (decoding one costs
/// far more). On an X11 desktop each is asked for only when the
/// clipboard offers it (#1488, [`paste_may_read_text`]).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_text_and_files() -> ClipboardContent {
    let (text_offered, files_offered) = x11_offers_text_and_files().unwrap_or((true, true));
    if !text_offered && !files_offered {
        return ClipboardContent::default();
    }
    with_clipboard(|cb| {
        let text = text_offered
            .then(|| cb.get_text().ok())
            .flatten()
            .filter(|t| !t.is_empty());
        let files = if files_offered {
            cb.get()
                .file_list()
                .unwrap_or_default()
                .into_iter()
                .map(without_line_end)
                .collect()
        } else {
            Vec::new()
        };
        ClipboardContent {
            text,
            image: None,
            files,
            vector: None,
            html: None,
        }
    })
    .map(|mut content| {
        content.vector = read_vector();
        with_mathml(&mut content);
        content
    })
    .unwrap_or_default()
}

/// The MathML an equation editor copied, in the content's text, when
/// pasted equations become formulas (#5573) and the text is not already
/// an equation (Windows keeps the MathML in a format of its own).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn with_mathml(content: &mut ClipboardContent) {
    if !crate::math_paste::enabled() || pasted_math(content) {
        return;
    }
    #[cfg(windows)]
    if let Some(m) = crate::win_clipboard::read_mathml() {
        content.text = Some(m);
    }
    #[cfg(not(windows))]
    let _ = content;
}

/// Whether the clipboard's text is an equation that pastes as a formula
/// (#5573, with the option on): it wins over the picture beside it.
fn pasted_math(content: &ClipboardContent) -> bool {
    crate::math_paste::enabled()
        && content
            .text
            .as_deref()
            .is_some_and(|t| crate::math_paste::formula_source(t).is_some())
}

/// Vector data on the clipboard, as another drawing program copies it
/// beside a picture of it (#2514): SVG, PDF or an enhanced metafile.
/// The first of these offered is read, in that order.
#[cfg(windows)]
fn read_vector() -> Option<Vec<u8>> {
    crate::win_clipboard::read_vector()
}

/// Vector data on the clipboard of an X11 desktop (also beside a Wayland
/// one): SVG, PDF or EMF, the first offered (#2514).
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn read_vector() -> Option<Vec<u8>> {
    crate::x11_clipboard::read_vector()
}

#[cfg(not(any(
    windows,
    all(unix, not(any(target_os = "macos", target_os = "android")))
)))]
#[allow(dead_code)]
fn read_vector() -> Option<Vec<u8>> {
    None
}

/// Whether a registered format's name is one of CorelDRAW's: it names
/// Corel, CMX or CDR.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_corel_format_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("corel") || n.contains("cmx") || n.contains("cdr")
}

/// A CMX or CDR file in a memory block, cut to the length its RIFF
/// header gives (a block may be larger than what was put in it).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn corel_file(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let riff = matches!(bytes.get(0..4), Some(b"RIFF") | Some(b"RIFX"));
    if riff {
        let form = bytes.get(8..11)?;
        if form != b"CMX" && form != b"CDR" && form != b"cdr" {
            return None;
        }
        let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
        let end = size.saturating_add(8);
        if end <= bytes.len() {
            bytes.truncate(end);
        }
        return Some(bytes);
    }
    // CorelDRAW X4 and later: a ZIP package.
    bytes.starts_with(b"PK\x03\x04").then_some(bytes)
}

/// The objects of the CMX or CDR file CorelDRAW copied (#1539), as they
/// lie on its first page; `None` when `bytes` is not such a file or holds
/// no objects.
fn corel_shapes(bytes: &[u8]) -> Option<Vec<tracedraw_core::Shape>> {
    let riff = matches!(bytes.get(0..4), Some(b"RIFF") | Some(b"RIFX"))
        && matches!(bytes.get(8..11), Some(b"CMX") | Some(b"CDR") | Some(b"cdr"));
    if !riff && !bytes.starts_with(b"PK\x03\x04") {
        return None;
    }
    let (doc, _) = tracedraw_cdr::open_bytes(bytes, "clipboard").ok()?;
    let page = doc.pages.into_iter().next()?;
    let shapes: Vec<_> = page.layers.into_iter().flat_map(|l| l.shapes).collect();
    (!shapes.is_empty()).then_some(shapes)
}

/// Decode copied vector data without reading or mutating an application.
fn parse_vector_shapes(bytes: &[u8]) -> Option<Vec<tracedraw_core::Shape>> {
    let mut ids = tracedraw_core::id::IdSource::default();
    let shapes = if let Some(shapes) = corel_shapes(bytes) {
        Some(shapes)
    } else if let Some(svg) = std::str::from_utf8(bytes)
        .ok()
        .map(|t| t.trim_start_matches('\u{feff}').trim_start())
        .filter(|t| t.starts_with('<') && t.contains("<svg"))
    {
        tracedraw_io::svg_import::parse(svg, &mut ids)
            .map(|i| i.shapes)
            .ok()
    } else if let Some(dxf) = std::str::from_utf8(bytes).ok().filter(|t| is_dxf_text(t)) {
        tracedraw_io::dxf::parse(dxf, &mut ids)
            .map(|i| i.shapes)
            .ok()
    } else if tracedraw_io::pdf_import::is_pdf(bytes) {
        tracedraw_io::pdf_import::parse(bytes, &mut ids)
            .ok()
            .and_then(|p| p.pages.into_iter().next())
            .map(|page| page.shapes)
    } else if tracedraw_io::emf::is_emf(bytes) || tracedraw_io::emf::is_wmf(bytes) {
        tracedraw_io::emf::parse(bytes, &mut ids)
            .map(|i| i.shapes)
            .ok()
    } else {
        None
    };
    shapes.filter(|shapes| !shapes.is_empty())
}

/// The clipboard's picture, decoded. On an X11 desktop the clipboard's
/// types are read and its best picture type is asked for, with time for
/// a busy program that sends a large picture in parts (#1488, see
/// `x11_clipboard.rs`); on Windows its PNG or bitmap is read
/// (`win_clipboard::read_picture`, #2349); elsewhere (macOS, a Wayland
/// desktop), and when that finds nothing, the clipboard library reads it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn read_image() -> Option<image::RgbaImage> {
    #[cfg(all(unix, not(target_os = "macos")))]
    let x11_first = std::env::var_os("WAYLAND_DISPLAY").is_none();
    #[cfg(all(unix, not(target_os = "macos")))]
    if x11_first {
        if let Some(img) = crate::x11_clipboard::read_image() {
            return Some(img);
        }
    }
    // Windows: PNG, then the bitmap of any depth and layout (#2349).
    #[cfg(windows)]
    if let Some(img) = crate::win_clipboard::read_picture()
        .and_then(|bytes| crate::files::decode_picture(&bytes).ok())
        .and_then(|img| crate::files::rgba8_of(img).ok())
    {
        return Some(img);
    }
    let from_library = with_clipboard(|cb| cb.get_image().ok())
        .flatten()
        .and_then(|img| {
            image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
        });
    // A Wayland desktop whose clipboard the library cannot read: the
    // X11 one the desktop keeps beside it.
    #[cfg(all(unix, not(target_os = "macos")))]
    if from_library.is_none() && !x11_first {
        return crate::x11_clipboard::read_image();
    }
    from_library
}

/// A path from a copied file list without the carriage return its line
/// may keep: the list's lines end in CR LF and the clipboard library
/// splits it at LF only.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn without_line_end(path: std::path::PathBuf) -> std::path::PathBuf {
    match path.to_str() {
        Some(s) if s.ends_with(['\r', '\n']) => s.trim_end_matches(['\r', '\n']).into(),
        _ => path,
    }
}

/// The resolution of the picture a copy offers (#2288): 150 dpi, less
/// for a selection so large that its longer side would pass 4000 pixels.
#[cfg_attr(
    not(all(unix, not(target_os = "android"))),
    allow(dead_code)
)]
fn copy_picture_dpi(width_mm: f64, height_mm: f64) -> f64 {
    const DPI: f64 = 150.0;
    const MOST_PX: f64 = 4000.0;
    let side = width_mm.max(height_mm);
    if !side.is_finite() || side <= 0.0 {
        return DPI;
    }
    DPI.min(MOST_PX * 25.4 / side).max(1.0)
}

/// `img` as a device-independent bitmap (`CF_DIB`): a 40-byte
/// `BITMAPINFOHEADER`, then its rows bottom up, 32 bits a pixel (blue,
/// green, red, unused), the see-through parts on white, as programs that
/// paste such bitmaps draw them opaque (#5552).
#[cfg_attr(not(windows), allow(dead_code))]
fn dib_on_white(img: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let mut out = Vec::with_capacity(40 + (w as usize) * (h as usize) * 4);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits a pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(w * h * 4).to_le_bytes());
    out.extend_from_slice(&3780i32.to_le_bytes()); // 96 dpi in pixels a metre
    out.extend_from_slice(&3780i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            let a = u32::from(p[3]);
            let on_white = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
            out.extend_from_slice(&[on_white(p[2]), on_white(p[1]), on_white(p[0]), 255]);
        }
    }
    out
}

/// `s` and the objects inside it (groups, clip frames) without effects:
/// live effects, the ones switched off in the effect stack, and the drop
/// shadow (#6628).
pub fn strip_effects(s: &mut tracedraw_core::Shape) {
    s.effects.clear();
    s.parked_effects.clear();
    s.shadow = None;
    match &mut s.kind {
        tracedraw_core::ShapeKind::Group { children } => {
            children.iter_mut().for_each(strip_effects);
        }
        tracedraw_core::ShapeKind::ClipFrame { frame, contents } => {
            strip_effects(frame);
            contents.iter_mut().for_each(strip_effects);
        }
        _ => {}
    }
}

/// Put text on the system clipboard (best effort); whether it went there.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn write_text(text: &str) -> bool {
    with_clipboard(|cb| cb.set_text(text.to_string()).is_ok()).unwrap_or(false)
}

/// Put text on the system clipboard through the activity's clipboard
/// service (Android); whether it went there.
#[cfg(target_os = "android")]
pub fn write_text(text: &str) -> bool {
    crate::android::clipboard::set_text(text)
}

/// Put text on the system clipboard through egui (browser build).
#[cfg(target_arch = "wasm32")]
pub fn write_text(text: &str) -> bool {
    crate::web::copy_text(text);
    true
}

/// Put a picture on the system clipboard (best effort); whether it went
/// there.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn write_image(img: image::RgbaImage) -> bool {
    let (w, h) = img.dimensions();
    with_clipboard(|cb| {
        cb.set_image(arboard::ImageData {
            width: w as usize,
            height: h as usize,
            bytes: img.into_raw().into(),
        })
        .is_ok()
    })
    .unwrap_or(false)
}

/// No picture goes on the clipboard from the browser or Android builds.
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
pub fn write_image(_img: image::RgbaImage) -> bool {
    false
}

/// A file a browser handed over for a paste: a picture or a file copied
/// in another application (#1403).
#[derive(Debug, Clone, Default)]
pub struct PastedFile {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// What a browser handed over for one paste, read in the background: the
/// files of a paste event (Ctrl+V), or what the clipboard API read for
/// Edit > Paste (#1403).
#[derive(Debug, Clone, Default)]
pub struct Handed {
    pub text: Option<String>,
    pub files: Vec<PastedFile>,
    /// From Edit > Paste (a clipboard read), not from a paste event: its
    /// text may be the copy made here, which then pastes as objects.
    pub from_menu: bool,
    /// The browser did not let the clipboard be read (Edit > Paste).
    pub refused: bool,
    /// Where the pasted objects go (the page's context menu), page space.
    pub at: Option<Point>,
}

thread_local! {
    /// Pastes handed over since the last frame.
    static HANDED: std::cell::RefCell<Vec<Handed>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Pastes being read in the background.
    static AWAITED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Destination captured by the shortcut before a browser's files arrive.
    static AWAITED_AT: std::cell::Cell<Option<Option<Point>>> = const { std::cell::Cell::new(None) };
}

/// A paste is being read in the background: the paste shortcut of this
/// frame must not paste the copy here as well (`App::paste_with_event_text`).
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub fn expect_handed() {
    if !handed_awaited() {
        AWAITED_AT.with(|at| at.set(None));
    }
    AWAITED.with(|a| a.set(a.get() + 1));
}

/// A paste read in the background is ready for the next frame. Only the
/// files of a paste event were awaited ([`expect_handed`]): Edit > Paste
/// never holds the paste shortcut back, as the browser may wait for the
/// user to allow the clipboard to be read.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub fn hand_over(handed: Handed) {
    if !handed.from_menu {
        AWAITED.with(|a| a.set(a.get().saturating_sub(1)));
    }
    HANDED.with(|h| h.borrow_mut().push(handed));
}

/// Whether a paste is still being read in the background.
pub fn handed_awaited() -> bool {
    AWAITED.with(|a| a.get() > 0) || HANDED.with(|h| h.borrow().iter().any(|h| !h.from_menu))
}

/// The image file among `files` when it is the only file and decodes: a
/// picture copied in another application, placed as a bitmap.
fn lone_picture(files: &[PastedFile]) -> Option<image::RgbaImage> {
    let [file] = files else {
        return None;
    };
    if !file.mime.starts_with("image/") {
        return None;
    }
    match crate::files::decode_picture(&file.bytes)
        .map_err(|e| e.to_string())
        .and_then(crate::files::rgba8_of)
    {
        Ok(img) => Some(img),
        Err(e) => {
            log::warn!("the pasted picture cannot be read: {e}");
            None
        }
    }
}

impl App {
    /// The selection as a standalone SVG document (page-sized viewport so
    /// positions survive a round trip).
    pub fn selection_svg(&self) -> Option<String> {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return None;
        }
        let mut tmp = tracedraw_core::Document::new("clipboard", self.page_size());
        tmp.symbols = self.doc().symbols.clone();
        let layer = tmp.pages[0].layers[0].id;
        if let Ok(l) = tmp.layer_mut(layer) {
            l.shapes = shapes;
        }
        Some(tracedraw_io::svg::page_to_svg(&tmp, 0))
    }

    /// Edit > Copy Without Effects (#6628): copy the selected objects as
    /// Copy does, but without the effects applied to them (live effects
    /// such as bevel, contour, extrude, envelope or blend, those switched
    /// off in the effect stack, and drop shadows), also on the objects
    /// inside groups and clip frames: a paste gives the plain text or
    /// shape. The objects in the drawing keep their effects; fill,
    /// outline and transparency are copied as they are. Other programs
    /// get the plain objects as SVG text.
    pub fn copy_without_effects(&mut self) {
        if self.editing_text() || self.selection.is_empty() {
            return;
        }
        self.copy();
        let mut tmp = tracedraw_core::Document::new("clipboard", self.page_size());
        tmp.symbols = self.doc().symbols.clone();
        let Some(cb) = self.clipboard.as_mut() else {
            return;
        };
        for s in cb.shapes.iter_mut() {
            strip_effects(s);
        }
        let layer = tmp.pages[0].layers[0].id;
        if let Ok(l) = tmp.layer_mut(layer) {
            l.shapes = cb.shapes.clone();
        }
        let svg = tracedraw_io::svg::page_to_svg(&tmp, 0);
        let written = write_text(&svg);
        self.mark_system_clipboard(written.then_some(svg.as_str()));
    }

    /// Copy to the internal clipboard and, as SVG, to the system clipboard.
    pub fn copy_with_system(&mut self) {
        // While a text is being edited: its selected characters (#1377).
        if self.editing_text() {
            self.text_copy();
            return;
        }
        // Guidelines selected and no objects: they are copied (#376).
        if self.selection.is_empty() && self.copy_selected_guides() {
            return;
        }
        // Nothing selected: the last copy stays as it was.
        let Some(svg) = self.selection_svg() else {
            return;
        };
        self.copy();
        // A table alone: its cells as tab-separated text and an HTML
        // table, for spreadsheet apps (#4146).
        if let Some(id) = self.lone_selected_table() {
            if let Some(tsv) = self.copy_table_cells_to_system(id, &[]) {
                self.mark_system_clipboard(Some(tsv.as_str()));
                return;
            }
        }
        // macOS: the drawing as a picture, which other programs paste as
        // the drawing; its SVG source went as text alone, and a mail, a
        // chat or a note pasted that markup (#4170). The copy kept here
        // still pastes here as objects.
        #[cfg(target_os = "macos")]
        if self.offer_picture_copy() {
            self.mark_system_clipboard(None);
            return;
        }
        let written = self.offer_copy(&svg) || write_text(&svg);
        self.mark_system_clipboard(written.then_some(svg.as_str()));
    }

    /// The selection drawn as a picture on the system clipboard, on a
    /// transparent ground at [`copy_picture_dpi`]; whether it went there.
    #[cfg(target_os = "macos")]
    fn offer_picture_copy(&self) -> bool {
        let Some(bounds) = self.selection_bounds() else {
            return false;
        };
        let Some(alone) = self.selection_alone(bounds) else {
            return false;
        };
        let dpi = copy_picture_dpi(bounds.width(), bounds.height());
        let Some((png, _, _)) = crate::ops2::render_alone_png(&alone, dpi, true, true) else {
            return false;
        };
        let Ok(img) = image::load_from_memory(&png) else {
            return false;
        };
        write_image(img.to_rgba8())
    }

    /// Offer the copy `svg` to other programs as SVG, as a picture and as
    /// text, where TraceDraw owns the clipboard itself (an X11 clipboard,
    /// #2288; a Wayland one, `wayland_copy.rs`): a program that takes
    /// pictures pastes the drawing, not its SVG source as text. On X11 the
    /// picture is drawn only when a program asks for it; on Wayland on a
    /// thread of its own, right after the copy. False elsewhere, where the
    /// text goes there alone.
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    fn offer_copy(&self, svg: &str) -> bool {
        let Some(bounds) = self.selection_bounds() else {
            return false;
        };
        let Some(alone) = self.selection_alone(bounds) else {
            return false;
        };
        let dpi = copy_picture_dpi(bounds.width(), bounds.height());
        let draw: crate::x11_copy::DrawPng = Box::new(move || {
            crate::ops2::render_alone_png(&alone, dpi, true, true).map(|(png, _, _)| png)
        });
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return crate::x11_copy::offer(svg.to_string(), draw);
        }
        // A Wayland desktop: its clipboard, else the X11 programs' one,
        // which the desktop shares.
        match crate::wayland_copy::offer(svg.to_string(), draw) {
            Ok(()) => true,
            Err(draw) => crate::x11_copy::offer_through_xwayland(svg.to_string(), draw),
        }
    }

    /// Windows (#1539): the copy as an enhanced metafile, a PDF and SVG,
    /// then a picture (#5552), all at once: CorelDRAW and office programs
    /// paste the metafile (or the PDF) as objects, with their colours,
    /// outlines and text. The metafile and the PDF are the size of the
    /// selection. The SVG text
    /// goes too only when there is no metafile ([`svg_text_beside`]).
    #[cfg(windows)]
    fn offer_copy(&self, svg: &str) -> bool {
        use crate::win_clipboard::Item;
        let mut items = vec![Item::Named("image/svg+xml", svg.as_bytes().to_vec())];
        let alone = self
            .selection_bounds()
            .and_then(|b| self.selection_alone(b));
        let picture = alone.is_some();
        if let Some(alone) = alone {
            items.push(Item::Metafile(tracedraw_io::emf::page_to_emf(&alone, 0)));
            // An old metafile of our own, fine-grained: the one Windows
            // would make from the enhanced one is at the screen's pixels,
            // and programs that paste it drew curves as steps (#4835).
            if let Some(page) = alone.pages.first() {
                items.push(Item::OldMetafile(
                    tracedraw_io::emf::page_to_wmf(&alone, 0),
                    page.size.width,
                    page.size.height,
                ));
            }
            items.push(Item::Named(
                "Portable Document Format",
                tracedraw_io::pdf::document_to_pdf(&alone),
            ));
            // A picture too, PNG and a bitmap, after the vector formats
            // (programs take the first they read): the programs that
            // paste pictures only found nothing to paste (#5552).
            if let Some(page) = alone.pages.first() {
                let dpi = copy_picture_dpi(page.size.width, page.size.height);
                if let Some((png, _, _)) = crate::ops2::render_alone_png(&alone, dpi, true, true) {
                    if let Ok(img) = image::load_from_memory(&png) {
                        items.push(Item::Dib(dib_on_white(&img.to_rgba8())));
                    }
                    items.push(Item::Named("PNG", png));
                }
            }
        }
        if svg_text_beside(picture) {
            items.push(Item::Text(svg.to_string()));
        }
        crate::win_clipboard::write(items)
    }

    #[cfg(not(any(
        windows,
        all(unix, not(any(target_os = "macos", target_os = "android")))
    )))]
    fn offer_copy(&self, _svg: &str) -> bool {
        false
    }

    /// What the drawing window shows of the current page and the desktop
    /// around it, as a picture at the screen's size (one pixel a screen
    /// point): the page white as paper and the desktop in the colour the
    /// window shows round it, a dark theme's grey too (#4027), for Edit >
    /// Copy Visible Area (#3527). `None` before the window has a size.
    pub fn visible_area_image(&self) -> Option<image::RgbaImage> {
        let r = self.canvas_rect;
        if !(r.width() >= 1.0 && r.height() >= 1.0) || !r.is_finite() {
            return None;
        }
        let area = self.view.visible_page_rect(r);
        let dpi = r.width() as f64 / area.width().max(1e-9) * 25.4;
        // Options > Edit > "Copy Visible Area takes only the selection"
        // (#5411): the selected objects' box, at the window's zoom.
        let area = match self.settings.copy_area_selection {
            true => self
                .selection_bounds()
                .filter(|b| b.width() > 0.0 && b.height() > 0.0 && b.is_finite())
                .unwrap_or(area),
            false => area,
        };
        let [r, g, b, _] = self.desktop_color().to_array();
        let pm = tracedraw_render::render_area_image_on_desk(self.doc(), self.page, area, dpi, Some([r, g, b]))?;
        let mut img = image::RgbaImage::new(pm.width(), pm.height());
        for (px, out) in pm.pixels().iter().zip(img.pixels_mut()) {
            let c = px.demultiply();
            *out = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
        }
        Some(img)
    }

    /// Edit > Copy Visible Area (#3527): what the drawing window shows,
    /// as a picture on the system clipboard, for a chat or a mail; the
    /// copy kept here for Paste stays as it was.
    pub fn copy_visible_area(&mut self) {
        self.note_view_step(crate::view_steps::ViewStep::CopyVisibleArea);
        let Some(img) = self.visible_area_image() else {
            return;
        };
        let (w, h) = img.dimensions();
        if write_image(img) {
            self.status = trf(
                "status.visible_area_copied",
                &[("w", &w.to_string()), ("h", &h.to_string())],
            );
            // The system clipboard no longer holds the last copy made here.
            self.mark_system_clipboard(None);
        } else {
            self.status = tr("status.visible_area_not_copied");
        }
    }

    /// Remember what the system clipboard holds right after a copy here
    /// (`written`: the text the copy put there), so that a paste can tell
    /// whether something was copied elsewhere since. What was written is
    /// what the clipboard holds (writing text replaces everything there),
    /// so it is not read back; a copy that wrote nothing (nodes, guides)
    /// reads it, its picture only where the system keeps no change count
    /// and there is no text or file (#183).
    pub fn mark_system_clipboard(&mut self, written: Option<&str>) {
        let seq = change_count();
        let mark = match written {
            Some(text) => ClipboardContent {
                text: Some(text.to_string()),
                ..Default::default()
            }
            .mark(seq),
            None if seq.is_some() => Mark {
                seq,
                ..Default::default()
            },
            None => {
                let mut now = read_system_text_and_files();
                if now.text.is_none() && now.files.is_empty() {
                    now.image = read_system_image();
                }
                now.mark(seq)
            }
        };
        if let Some(cb) = self.clipboard.as_mut() {
            cb.system = mark;
        }
    }

    /// Paste the system clipboard's text as artistic text at the page
    /// centre. Characters copied while editing a text, while the
    /// clipboard still holds them, keep their formatting and their
    /// text's fill and outline (#1378).
    pub fn paste_as_text(&mut self, text: &str) {
        let c = self.page_rect().center();
        let clip = self
            .text_clip
            .as_ref()
            .filter(|clip| clip.plain == crate::text_editing::unify_line_ends(text))
            .cloned();
        let (spans, fill, stroke) = match clip {
            Some(clip) => (
                clip.spans
                    .into_iter()
                    .filter(|sp| !sp.text.is_empty())
                    .collect(),
                clip.fill,
                clip.stroke,
            ),
            None => (
                vec![TextSpan {
                    bold: self.text_bold,
                    italic: self.text_italic,
                    ..TextSpan::new(text, self.text_font.clone(), self.text_size_pt)
                }],
                tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK),
                None,
            ),
        };
        let kind = ShapeKind::Text {
            spans,
            origin: Point::new(c.x, c.y),
            frame: None,
            align: tracedraw_core::TextAlign::Left,
            para: Default::default(),
            on_path: None,
        };
        // One step to undo: the text, its fill and its outline were three.
        if let Some(id) = self.new_shape_styled(kind, |s| {
            s.fill = fill;
            s.stroke = stroke;
        }) {
            self.bring_pasted_into_edited_frame(&[id]);
            self.select(vec![id]);
        }
    }

    /// Paste SVG text from the system clipboard as objects.
    pub fn paste_as_svg(&mut self, svg: &str) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        match tracedraw_io::svg_import::parse(svg, &mut tracedraw_core::id::IdSource::default()) {
            Ok(imported) => {
                let mut ids = Vec::new();
                let mut shapes = Vec::new();
                for s in imported.shapes {
                    let id = self.engine.new_shape_id();
                    ids.push(id);
                    shapes.push(crate::app::reid_pub(s, id, &mut self.engine));
                }
                self.bring_into_edited_frame(&mut shapes);
                let cmds: Vec<Command> = shapes
                    .into_iter()
                    .map(|shape| Command::AddShape { layer, shape })
                    .collect();
                if let Err(e) = self.engine.run_batch("Paste", &cmds) {
                    self.status = e.to_string();
                }
                self.select(ids);
            }
            Err(e) => self.status = trf("status.import_failed", &[("e", &e)]),
        }
    }

    /// Paste vector data another program copied (CorelDRAW's CMX or CDR
    /// data, #1539; SVG, PDF or EMF, told apart by their own signatures)
    /// as objects, one undo step, selected (#2514). False when it holds nothing this reads, so the picture
    /// copied with it is pasted instead.
    pub fn paste_vector(&mut self, bytes: &[u8]) -> bool {
        let Some(shapes) = parse_vector_shapes(bytes) else {
            return false;
        };
        self.paste_vector_shapes(shapes)
    }

    fn paste_vector_shapes(&mut self, shapes: Vec<tracedraw_core::Shape>) -> bool {
        let Some(layer) = self.active_layer() else {
            return false;
        };
        let mut new_ids = Vec::new();
        let mut copies = Vec::new();
        for s in shapes {
            let id = self.engine.new_shape_id();
            new_ids.push(id);
            copies.push(crate::app::reid_pub(s, id, &mut self.engine));
        }
        // While a clip frame's contents are edited: where the frame shows
        // them (#2044).
        self.bring_into_edited_frame(&mut copies);
        let cmds: Vec<Command> = copies
            .into_iter()
            .map(|shape| Command::AddShape { layer, shape })
            .collect();
        if let Err(e) = self.engine.run_batch("Paste", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.select(new_ids);
        true
    }

    /// Paste the system clipboard's image as a bitmap object.
    pub fn paste_as_bitmap(&mut self, img: image::RgbaImage) {
        if let Some(id) = self.place_image(img, Some(tr("kind.bitmap_short"))) {
            self.bring_pasted_into_edited_frame(&[id]);
            self.select(vec![id]);
        }
    }

    /// Edit > Paste: what was copied last, here or in another
    /// application.
    pub fn paste_any(&mut self) {
        self.paste_any_at(None);
    }

    /// Edit > Paste with the pasted objects centred on `at` (the page's
    /// context menu), when given. In a browser the clipboard is read in
    /// the background (its API asks the user the first time) and the
    /// paste happens on a later frame ([`App::take_handed_pastes`]);
    /// where it cannot be read, the copy here is pasted (#1403).
    pub fn paste_any_at(&mut self, at: Option<Point>) {
        #[cfg(target_arch = "wasm32")]
        if crate::web::read_clipboard(Handed {
            from_menu: true,
            at,
            ..Default::default()
        }) {
            return;
        }
        self.paste_with_event_text_at(None, at);
    }

    /// Edit > Paste Above Selection: paste, then lay what came just in
    /// front of the topmost selected object, in its layer or group,
    /// instead of at the top of the active layer (#3673). One Undo takes
    /// the paste back. With nothing selected it pastes as Paste does.
    pub fn paste_above_selection(&mut self) {
        let reference = self.topmost_selected();
        let before = self.selection.clone();
        let was_pending = self.clipboard_paste.is_some();
        self.paste_with_event_text(None);
        let Some(reference) = reference else {
            return;
        };
        if !was_pending {
            if let Some(pending) = self.clipboard_paste.as_mut() {
                pending.above = Some(reference);
                return;
            }
        }
        self.place_pasted_above(&before, reference);
    }

    fn place_pasted_above(&mut self, before: &[ShapeId], reference: ShapeId) {
        if self.selection.is_empty() || self.selection == before {
            return;
        }
        if self.doc().find_shape(reference).is_none() {
            return;
        }
        let shapes: Vec<ShapeId> = self
            .selection
            .iter()
            .copied()
            .filter(|s| *s != reference)
            .collect();
        let cmd = Command::PlaceBeside {
            shapes,
            reference,
            in_front: true,
        };
        if let Err(e) = self.engine.amend_batch("Paste", &[cmd]) {
            self.status = e.to_string();
        }
    }

    /// The selected object drawn on top of the others: on the highest
    /// layer, then the latest in it; an object inside a group or clip
    /// frame counts where it is drawn in it. Only objects lying on a
    /// layer were found, so with one inside a group selected the paste
    /// went over the whole group (#5058).
    fn topmost_selected(&self) -> Option<ShapeId> {
        /// Where `id` is drawn within `s` (0 for `s` itself), depth first.
        fn order_in(s: &tracedraw_core::Shape, id: ShapeId, n: &mut usize) -> Option<usize> {
            let at = *n;
            *n += 1;
            if s.id == id {
                return Some(at);
            }
            let inner: Vec<&tracedraw_core::Shape> = match &s.kind {
                ShapeKind::Group { children } => children.iter().collect(),
                ShapeKind::ClipFrame { frame, contents } => {
                    std::iter::once(frame.as_ref()).chain(contents).collect()
                }
                _ => Vec::new(),
            };
            inner.into_iter().find_map(|c| order_in(c, id, n))
        }
        let doc = self.doc();
        let layers: Vec<_> = doc.all_layers().map(|l| l.id).collect();
        self.selection
            .iter()
            .filter_map(|&id| {
                let top = doc.top_level_of(id)?;
                let (layer, i) = doc.locate(top).ok()?;
                let deep = order_in(doc.find_shape(top)?, id, &mut 0)?;
                Some((layers.iter().position(|l| *l == layer)?, i, deep, id))
            })
            .max_by_key(|&(l, i, d, _)| (l, i, d))
            .map(|(_, _, _, id)| id)
    }

    /// Centre what a paste selected on `at`, when given and the paste
    /// selected something new.
    fn move_pasted_to(&mut self, before: &[ShapeId], at: Option<Point>) {
        let Some(at) = at else {
            return;
        };
        if self.selection.is_empty() || self.selection == before {
            return;
        }
        if let Some(b) = self.selection_bounds() {
            let shapes = self.selection.clone();
            self.run(Command::TransformShapes {
                shapes,
                transform: tracedraw_core::Affine::translate(at - b.center()),
            });
        }
    }

    /// The pastes a browser handed over since the last frame (#1403):
    /// pictures and files of a paste event, and what Edit > Paste read
    /// from the clipboard. Called once per frame.
    pub fn take_handed_pastes(&mut self) {
        let handed: Vec<Handed> = HANDED.with(|h| std::mem::take(&mut *h.borrow_mut()));
        for h in handed {
            self.paste_handed(h);
        }
    }

    /// Paste what a browser handed over: a picture alone as a bitmap,
    /// other files imported, text as for a paste here.
    pub fn paste_handed(&mut self, mut h: Handed) {
        if !h.from_menu {
            let awaited_at = AWAITED_AT.with(|at| at.take()).flatten();
            h.at = h.at.or(awaited_at);
        }
        let before = self.selection.clone();
        if self.editing_text() {
            // Into the text at the caret; pictures do not go into text.
            if h.from_menu {
                self.text_paste_text(h.text.filter(|t| !t.is_empty()));
            }
            return;
        }
        if h.refused {
            self.status = tr("status.clipboard_refused");
        }
        let image = lone_picture(&h.files);
        let mut stored = Vec::new();
        if image.is_none() {
            for (i, f) in h.files.iter().enumerate() {
                let name = if f.name.trim().is_empty() {
                    format!("pasted-{i}")
                } else {
                    f.name.replace(['/', '\\'], "_")
                };
                let path = std::path::PathBuf::from("/upload/pasted").join(name);
                crate::files::store(&path, f.bytes.clone());
                stored.push(path);
            }
        }
        let text = h.text.filter(|t| !t.is_empty());
        if h.from_menu {
            // The clipboard may still hold the copy made here.
            self.paste_with(
                None,
                || ClipboardContent {
                    text,
                    image: None,
                    files: stored.clone(),
                    vector: None,
                    html: None,
                },
                || image,
            );
        } else {
            self.paste_from_unmarked(ClipboardContent {
                text,
                image,
                files: stored.clone(),
                vector: None,
                html: None,
            });
        }
        for path in &stored {
            crate::files::forget(path);
        }
        self.move_pasted_to(&before, h.at);
    }

    /// Ctrl+V, with the text of the paste event when there was one (a
    /// browser offers the clipboard's text only that way).
    pub fn paste_with_event_text(&mut self, text: Option<String>) {
        self.paste_with_event_text_at(text, None);
    }

    /// Paste at a destination captured when the shortcut or menu was used.
    pub fn paste_with_event_text_at(&mut self, text: Option<String>, at: Option<Point>) {
        // While a text is being edited: into the text at the caret
        // (#1377).
        if self.editing_text() {
            if text.as_deref().is_none_or(str::is_empty) && text_read_off_thread() {
                self.start_text_paste_read(system_text);
                return;
            }
            self.text_paste(text);
            return;
        }
        // Pictures or files of the paste event are being read (browser):
        // they are pasted when they arrive, not the copy here (#1403).
        if handed_awaited() {
            AWAITED_AT.with(|pending| {
                if pending.get().is_none() {
                    pending.set(Some(at));
                }
            });
            return;
        }
        if self.clipboard_paste_busy() {
            return;
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        {
            let _ = text;
            let seq = change_count();
            if self
                .clipboard
                .as_ref()
                .is_some_and(|cb| seq.is_some() && cb.system.seq == seq)
            {
                let before = self.selection.clone();
                self.paste();
                self.move_pasted_to(&before, at);
                self.place_pasted_in_focus(&before);
                return;
            }
            let mark = self.clipboard.as_ref().map(|cb| cb.system);
            self.start_clipboard_paste(at, move || read_native_paste(mark));
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        {
            let before = self.selection.clone();
            if crate::files::WEB {
                let content = ClipboardContent {
                    text: text.filter(|t| !t.is_empty()),
                    ..Default::default()
                };
                self.paste_with(None, || content, || None);
            } else {
                self.paste_with(
                    change_count(),
                    read_system_text_and_files,
                    read_system_image,
                );
            }
            self.move_pasted_to(&before, at);
            self.place_pasted_in_focus(&before);
        }
    }

    /// The object a paste goes just in front of while a group is in
    /// focus: the group's topmost object, so what is pasted joins the
    /// group being edited (#6856). It went on the layer, outside the
    /// group, faded behind it and out of reach until focus mode was
    /// left, as copies made with Duplicate did before #5105.
    fn focus_paste_reference(&self) -> Option<ShapeId> {
        let id = self.focus_target()?;
        match &self.doc().find_shape(id)?.kind {
            ShapeKind::Group { children } => children.last().map(|c| c.id),
            _ => None,
        }
    }

    /// [`App::focus_paste_reference`] applied to what a paste selected.
    fn place_pasted_in_focus(&mut self, before: &[ShapeId]) {
        if let Some(reference) = self.focus_paste_reference() {
            self.place_pasted_above(before, reference);
        }
    }

    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn start_clipboard_paste(
        &mut self,
        at: Option<Point>,
        read: impl FnOnce() -> Result<PreparedPaste, String> + Send + 'static,
    ) {
        if self.clipboard_paste_busy() {
            return;
        }
        let (send, ready) = std::sync::mpsc::channel();
        let pending = PendingPaste {
            ready,
            instance: self.engine.instance(),
            page: self.page,
            layer: self.active_layer(),
            at,
            center: at.unwrap_or_else(|| self.page_rect().center()),
            mark: self.clipboard.as_ref().map(|cb| cb.system),
            above: self.focus_paste_reference(),
        };
        match std::thread::Builder::new()
            .name("clipboard-paste".into())
            .spawn(move || {
                let _ = send.send(read());
            }) {
            Ok(_) => {
                self.clipboard_paste = Some(pending);
                self.status = tr("status.pasting");
            }
            Err(error) => self.clipboard_paste_failed(&error.to_string()),
        }
    }

    pub fn clipboard_paste_busy(&self) -> bool {
        self.clipboard_paste.is_some() || self.text_paste_read.is_some() || handed_awaited()
    }

    /// Read the clipboard's text with `read` on a thread of its own for
    /// the text being edited; [`App::poll_text_paste_read`] puts it in at
    /// the caret when it comes (#4636).
    pub(crate) fn start_text_paste_read(
        &mut self,
        read: impl FnOnce() -> Option<String> + Send + 'static,
    ) {
        if self.text_paste_read.is_some() {
            return;
        }
        let Some(shape) = self.text_edit.as_ref().map(|te| te.shape) else {
            return;
        };
        let (send, ready) = std::sync::mpsc::channel();
        match std::thread::Builder::new()
            .name("clipboard-text".into())
            .spawn(move || {
                let _ = send.send(read());
            }) {
            Ok(_) => {
                self.text_paste_read = Some((ready, shape));
                self.status = tr("status.pasting");
            }
            Err(_) => self.text_paste(None),
        }
    }

    /// The text read for the text being edited, put in at the caret if
    /// that text is still being edited. Whether the read still runs.
    pub fn poll_text_paste_read(&mut self) -> bool {
        let Some((ready, shape)) = self.text_paste_read.as_ref() else {
            return false;
        };
        let shape = *shape;
        let text = match ready.try_recv() {
            Ok(text) => text,
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        self.text_paste_read = None;
        if self.status == tr("status.pasting") {
            self.status.clear();
        }
        if self.text_edit.as_ref().is_some_and(|te| te.shape == shape) && self.editing_text() {
            self.text_paste_text(text.filter(|t| !t.is_empty()));
        }
        false
    }

    #[cfg(test)]
    pub(crate) fn complete_internal_paste_for_test(&mut self) {
        if let Some(pending) = self.clipboard_paste.as_mut() {
            // Keep the request's destination, but make the result independent
            // of the desktop clipboard available to a test runner.
            let (send, ready) = std::sync::mpsc::channel();
            pending.ready = ready;
            send.send(Ok(PreparedPaste::Internal)).expect("paste result");
            self.poll_clipboard_paste();
        }
    }

    fn clipboard_paste_failed(&mut self, error: &str) {
        self.status = trf("status.clipboard_failed", &[("e", error)]);
    }

    /// Polling never waits: reading, decoding and PNG encoding happen on the worker.
    pub fn poll_clipboard_paste(&mut self) -> bool {
        let Some(pending) = self.clipboard_paste.as_ref() else {
            return false;
        };
        let result = match pending.ready.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the clipboard worker stopped before completing the paste".into())
            }
        };
        let Some(pending) = self.clipboard_paste.take() else {
            return false;
        };
        if self.status == tr("status.pasting") {
            self.status.clear();
        }
        if pending.instance != self.engine.instance()
            || pending.page != self.page
            || self.editing_text()
        {
            return false;
        }
        let Some(layer) = pending.layer else {
            return false;
        };
        if self.active_layer() != Some(layer)
            || !self
                .page_layers()
                .iter()
                .any(|l| l.id == layer && !l.locked)
        {
            return false;
        }
        let before = self.selection.clone();
        match result {
            Err(error) => self.clipboard_paste_failed(&error),
            Ok(PreparedPaste::Vector(shapes)) => {
                if self.paste_vector_shapes(shapes) {
                    self.move_pasted_to(&before, pending.at);
                }
            }
            Ok(PreparedPaste::Internal) => {
                // A copy made while the worker was reading must not replace the
                // snapshot that this request decided to paste.
                if self.clipboard.as_ref().map(|cb| cb.system) == pending.mark {
                    self.paste();
                    self.move_pasted_to(&before, pending.at);
                }
            }
            Ok(PreparedPaste::External { content, image }) => {
                let image = match image {
                    Ok(image) => image,
                    Err(error) => {
                        self.clipboard_paste_failed(&error);
                        return false;
                    }
                };
                if let Some(image) = image {
                    self.place_prepared_image(
                        image,
                        Some(tr("kind.bitmap_short")),
                        None,
                        pending.center,
                        layer,
                    );
                } else if !content.is_empty() {
                    self.paste_from_unmarked(content);
                    self.move_pasted_to(&before, pending.at);
                }
            }
        }
        if let Some(reference) = pending.above {
            self.place_pasted_above(&before, reference);
        }
        false
    }

    /// Paste with the clipboard at change count `seq`: `read` gives its
    /// text and files, `read_image` decodes its picture, called only when
    /// the change check needs it or it is what gets pasted (no files, no
    /// SVG), and at most once (#183).
    fn paste_with(
        &mut self,
        seq: Option<u32>,
        read: impl FnOnce() -> ClipboardContent,
        read_image: impl FnOnce() -> Option<image::RgbaImage>,
    ) {
        // Nothing copied anywhere since the copy here: nothing to read.
        if self
            .clipboard
            .as_ref()
            .is_some_and(|cb| seq.is_some() && cb.system.seq == seq)
        {
            self.paste();
            return;
        }
        let mut content = read();
        let mut read_image = Some(read_image);
        let mut take_image = || read_image.take().and_then(|f| f());
        if let Some(cb) = &self.clipboard {
            let held = cb
                .system
                .still_holds(seq, &content.text, &content.files, || {
                    content.image = take_image();
                    content.image.as_ref().map(image_sample)
                });
            if held {
                self.paste();
                return;
            }
        }
        // Vector data a drawing program copied with a picture of it:
        // objects, not the picture; the picture when the data cannot be
        // read (#2514).
        // Cells a spreadsheet copied come with a metafile or PDF of them
        // too: the cells make a table, not that picture of them (#4633).
        // One column of cells has no tab: with the metafile beside it, its
        // lines each ended make cells too, in their own characters (#4555:
        // Cyrillic cells came in as the metafile's question marks).
        let cells = pasted_cells(&content);
        let math = pasted_math(&content);
        if content.files.is_empty() && !cells && !math {
            if let Some(bytes) = content.vector.take() {
                if self.paste_vector(&bytes) {
                    return;
                }
            }
        }
        if content.image.is_none() && content.files.is_empty() && !content.is_svg() && !math {
            content.image = take_image();
        }
        self.paste_from_unmarked(content);
    }

    /// [`App::paste_with`] on `content` (the tests' clipboard).
    #[cfg(test)]
    pub fn paste_from(&mut self, content: ClipboardContent) {
        let ClipboardContent {
            text,
            image,
            files,
            vector,
            html,
        } = content;
        self.paste_with(
            None,
            || ClipboardContent {
                text,
                image: None,
                files,
                vector,
                html,
            },
            || image,
        );
    }

    /// [`App::paste_in_view`] with `content` on the system clipboard (the
    /// tests' clipboard).
    #[cfg(test)]
    pub fn paste_in_view_from(&mut self, content: ClipboardContent) {
        let before = self.selection.clone();
        let at = self.view_center();
        self.paste_from(content);
        self.move_pasted_to(&before, Some(at));
    }

    /// What the system clipboard offers, or the copy here when it offers
    /// nothing.
    fn paste_from_unmarked(&mut self, content: ClipboardContent) {
        if content.is_empty() && self.clipboard.is_some() {
            self.paste();
            return;
        }
        // Characters copied while editing a text, where the clipboard
        // cannot be read (a browser's menu Paste): a text of them.
        if content.is_empty() {
            if let Some(plain) = self.text_clip.as_ref().map(|c| c.plain.clone()) {
                self.paste_as_text(&plain);
            }
            return;
        }
        if !content.files.is_empty() {
            for path in &content.files {
                self.import_path(path);
            }
            return;
        }
        // An equation an equation editor copied (MathML or the backslash
        // syntax): a formula object, with the option on (#5573).
        if pasted_math(&content) {
            if let Some(src) = content.text.as_deref().and_then(crate::math_paste::formula_source) {
                if self.paste_formula(src).is_some() {
                    return;
                }
            }
        }
        // A drawing a CAD program copied as DXF text (Cadcraft, #3544):
        // its objects, not a text of its codes.
        let dxf = content.text.as_deref().filter(|t| is_dxf_text(t));
        if dxf.is_some_and(|t| self.paste_vector(t.as_bytes())) {
            return;
        }
        // Cells copied in a spreadsheet come with a picture of them too:
        // the cells make a table, which the picture had always won over
        // (#4336).
        // With the picture, one row or one column of cells counts too
        // (cells, each line ended): a spreadsheet offers both, a picture
        // copied with a caption does not end its lines so (#4422).
        let with_picture = content.image.is_some() || content.vector.is_some();
        let cells = content.text.as_deref().is_some_and(|t| {
            crate::table_clipboard::looks_tabular(t)
                || (with_picture && crate::table_clipboard::spreadsheet_cells(t))
        });
        if content.is_svg() {
            if let Some(t) = content.text {
                self.paste_as_svg(&t);
            }
        } else if let (true, Some(t)) = (cells, content.text.as_deref()) {
            // With the cells' look when the copy holds it (#5600).
            let styled = content
                .html
                .as_deref()
                .and_then(crate::html_table::parse)
                .filter(|h| h.rows.len() == crate::table_clipboard::parse_tsv(t).len());
            match styled {
                Some(h) => self.paste_table(h.to_table()),
                None => {
                    let rows = crate::table_clipboard::parse_tsv(t);
                    self.paste_rows_as_table(&rows);
                }
            }
        } else if let Some(img) = content.image {
            self.paste_as_bitmap(img);
        } else if let Some(t) = content.text {
            self.paste_as_text_or_table(&t);
        }
    }

    /// Text pasted on the page: cells copied in a spreadsheet app (rows
    /// of tab-separated cells) come as a table (#4146), other text as a
    /// text.
    pub fn paste_as_text_or_table(&mut self, text: &str) {
        if crate::table_clipboard::looks_tabular(text) {
            let rows = crate::table_clipboard::parse_tsv(text);
            self.paste_rows_as_table(&rows);
        } else {
            self.paste_as_text(text);
        }
    }

    // ----- external bitmap editing -------------------------------------------------

    pub(crate) fn bitmap_link(&self, id: ShapeId) -> Option<String> {
        self.doc()
            .find_shape(id)?
            .data
            .iter()
            .find(|(k, _)| k == "bitmap.link")
            .map(|(_, v)| v.clone())
    }

    pub fn selected_bitmap(&self) -> Option<ShapeId> {
        let id = *self.selection.first()?;
        let s = self.doc().find_shape(id)?;
        matches!(s.kind, ShapeKind::Bitmap { .. }).then_some(id)
    }

    pub fn selected_bitmap_is_linked(&self) -> bool {
        self.selected_bitmap()
            .and_then(|id| self.bitmap_link(id))
            .is_some()
    }

    /// The selected bitmap's PNG, its effects included.
    #[cfg(test)]
    pub fn selected_bitmap_png(&self) -> Option<tracedraw_core::SharedBytes> {
        let id = self.selected_bitmap()?;
        match &self.doc().find_shape(id)?.kind {
            ShapeKind::Bitmap { png, .. } => Some(png.clone()),
            _ => None,
        }
    }

    /// Save Bitmap As (the bitmap's context menu): the picture as PNG,
    /// JPEG or TIFF (#1834), the kind of the file it came from offered
    /// first. A CMYK picture saved as JPEG or TIFF keeps its inks; see
    /// [`crate::bitmap_file`].
    pub fn save_bitmap_as(&mut self) {
        let Some(id) = self.selected_bitmap() else {
            return;
        };
        let Some(own) = self.doc().find_shape(id).map(crate::bitmap_file::own_kind) else {
            return;
        };
        let name = format!("{}.{}", self.document_name(), own.ext());
        let mut dialog = crate::files::Dialog::new();
        let others = crate::bitmap_file::BitmapFile::ALL
            .into_iter()
            .filter(|k| *k != own);
        for kind in std::iter::once(own).chain(others) {
            dialog = dialog.add_filter(kind.filter_name(), kind.exts());
        }
        dialog
            .set_file_name(name)
            .save_file(self, move |app, path| {
                app.status = match app.save_bitmap_to(id, &path, own) {
                    Ok(()) => crate::i18n::trf(
                        "status.exported",
                        &[("path", &path.display().to_string())],
                    ),
                    Err(e) => crate::i18n::trf("status.export_failed", &[("e", &e)]),
                };
            });
    }

    /// Write picture `id` to `path` as the kind its extension names, else
    /// as `fallback`.
    pub fn save_bitmap_to(
        &self,
        id: ShapeId,
        path: &std::path::Path,
        fallback: crate::bitmap_file::BitmapFile,
    ) -> Result<(), String> {
        let s = self.doc().find_shape(id).ok_or("no picture")?;
        let kind = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(crate::bitmap_file::BitmapFile::from_name)
            .unwrap_or(fallback);
        let icc = crate::bitmap_file::is_cmyk(s)
            .then(|| self.bitmap_cmyk_profile())
            .flatten();
        let bytes = crate::bitmap_file::write(self.doc(), s, kind, icc.as_deref())?;
        crate::files::write(path, &bytes).map_err(|e| e.to_string())
    }

    /// The CMYK profile a CMYK picture's file carries: the one its inks
    /// are converted with, the drawing's own while it is used, else the
    /// one picked under Colour Management; none with the built-in
    /// conversions.
    fn bitmap_cmyk_profile(&self) -> Option<Vec<u8>> {
        let c = &self.settings.color;
        if c.builtin_engine {
            return None;
        }
        if c.open_cmyk == 0 && crate::app::carried_cmyk_profile(self.doc()).is_some() {
            return self.doc().cmyk_profile.as_ref().map(|p| p.data.to_vec());
        }
        self.settings_cmyk_profile().map(|p| p.data.to_vec())
    }

    /// Edit Bitmap's file of picture `id` in `dir`: a CMYK TIFF for a
    /// CMYK picture, so the other program gets its inks (#1834), else a
    /// PNG. The path written.
    pub fn write_bitmap_for_editing(
        &self,
        id: ShapeId,
        dir: &std::path::Path,
    ) -> Result<std::path::PathBuf, String> {
        use crate::bitmap_file::BitmapFile;
        let s = self.doc().find_shape(id).ok_or("no picture")?;
        // A CMYK or Lab Color picture goes as a TIFF, which keeps its
        // inks or its Lab (#3539); PNG holds neither.
        let kind = if crate::bitmap_file::is_cmyk(s) || crate::bitmap_file::is_lab(s) {
            BitmapFile::Tiff
        } else {
            BitmapFile::Png
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("bitmap-{}.{}", id.raw(), kind.ext()));
        self.save_bitmap_to(id, &path, kind)?;
        Ok(path)
    }

    /// Image > Edit Bitmap: write the picture to a file next to the
    /// system's temporary files, or in a portable copy's own folder (a
    /// CMYK TIFF for a CMYK picture, a Lab
    /// TIFF for a Lab one, else a PNG), link the object to it and open the system editor (on
    /// Android, an editing app through "open with").
    pub fn edit_bitmap_externally(&mut self) {
        if crate::files::WEB {
            // A browser cannot hand a file to another program.
            self.status = tr("status.not_in_browser");
            return;
        }
        let Some(id) = self.selected_bitmap() else {
            return;
        };
        // On macOS the system's program for pictures is a viewer, where
        // the picture cannot be edited (#4169): with no editor chosen yet,
        // the editor is picked first (Edit Bitmap With), and kept.
        if cfg!(target_os = "macos") && self.settings.bitmap_editor.trim().is_empty() {
            self.edit_bitmap_with();
            return;
        }
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return;
        };
        // A portable copy keeps them in its own folder (#3908).
        #[cfg(not(target_arch = "wasm32"))]
        let dir = crate::settings::work_dir("tracedraw-edit");
        #[cfg(target_arch = "wasm32")]
        let dir = std::path::PathBuf::from("tracedraw-edit");
        let path = match self.write_bitmap_for_editing(id, &dir) {
            Ok(p) => p,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let mut data = s.data.clone();
        data.retain(|(k, _)| k != "bitmap.link");
        data.push(("bitmap.link".into(), path.display().to_string()));
        self.run(Command::SetObjectData { shape: id, data });
        // Android hands the picture to an editing app the user picks, with
        // the right to write it back (#1398); the file's watch reads it
        // again when it does.
        #[cfg(target_os = "android")]
        {
            let mime = if path.extension().is_some_and(|e| e == "tif") {
                "image/tiff"
            } else {
                "image/png"
            };
            self.status = if crate::android::outside::edit(&path, mime) {
                tr("status.bitmap_sent_to_app")
            } else {
                tr("status.no_app_edits_pictures")
            };
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        match crate::export::open_in_editor(&self.settings.bitmap_editor, &path) {
            Ok(()) => self.status = tr("status.bitmap_sent_to_editor"),
            Err(e) => self.status = e,
        }
    }

    /// Image > Edit Bitmap With (#4273): pick the image editor's program
    /// file, keep it as the program Edit Bitmap uses (Options > Global
    /// shows it), and open the picture in it. Saving there updates the
    /// picture here (see [`App::watch_linked_bitmaps`]).
    pub fn edit_bitmap_with(&mut self) {
        if crate::files::WEB || cfg!(target_os = "android") || self.selected_bitmap().is_none() {
            return;
        }
        let mut dialog = crate::files::Dialog::new().set_title(tr("menu.bitmaps.edit_bitmap_with"));
        // The programs, as Finder lists them (an app is picked as a file).
        if cfg!(target_os = "macos") {
            dialog = dialog.set_directory("/Applications");
        }
        dialog.pick_file(self, |app, path| app.edit_bitmap_in(&path));
    }

    /// Keep `program` as the image editor and open the selected picture
    /// in it (Edit Bitmap With, once the program is picked).
    pub fn edit_bitmap_in(&mut self, program: &std::path::Path) {
        self.settings.bitmap_editor = program.display().to_string();
        self.edit_bitmap_externally();
    }

    /// Image > Replace Image (#2598): a picture file picked takes the place
    /// of the selected bitmap (see [`App::replace_image_with`]).
    pub fn replace_image(&mut self) {
        let Some(id) = self.selected_bitmap() else {
            return;
        };
        crate::files::Dialog::new()
            .add_filter(tr("file.images"), crate::app::PICTURE_EXTENSIONS)
            .pick_file(self, move |app, path| {
                app.replace_image_with(id, &path);
            });
    }

    /// Put the picture of the file `path` in the place of bitmap `id`: the
    /// same place, turn and size on the page; a picture of other
    /// proportions fits inside that box, centred, uncut and undistorted.
    /// Its effects go (they were made for the old pixels) and its link
    /// now names the new file. One undo step. False when `id` is not a
    /// bitmap or the file cannot be read (the status bar says so).
    pub fn replace_image_with(&mut self, id: ShapeId, path: &std::path::Path) -> bool {
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        let ShapeKind::Bitmap { rect: old, .. } = s.kind else {
            return false;
        };
        let read = crate::files::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::bitmap_file::read(&b));
        let picture = match read {
            Ok(p) => p,
            Err(e) => {
                self.status = trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &e)],
                );
                return false;
            }
        };
        let (w, h) = picture.rgba.dimensions();
        if w == 0 || h == 0 {
            return false;
        }
        let rect = replaced_rect(old, w, h);
        let Some((png, inks)) = picture.into_png() else {
            return false;
        };
        let mut data = s.data.clone();
        data.retain(|(k, _)| k != crate::package::LINK_KEY);
        data.push((crate::package::LINK_KEY.into(), path.display().to_string()));
        let cmds = vec![
            Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Bitmap {
                    rect,
                    width_px: w,
                    height_px: h,
                    png: png.into(),
                    fx: None,
                },
            },
            Command::SetPictureInks {
                shape: id,
                cmyk: inks.is_some(),
                inks,
            },
            Command::SetObjectData { shape: id, data },
        ];
        if let Err(e) = self.engine.run_batch("Replace Image", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.status = tr("status.bitmap_replaced");
        true
    }

    /// Image > Update from Link: re-read the linked file into the object.
    pub fn update_bitmap_from_link(&mut self) {
        let Some(id) = self.selected_bitmap() else {
            return;
        };
        self.reload_linked_bitmap(id);
    }

    /// Re-read the file bitmap `id` is linked to into the object (Update
    /// from Link, or the file changed on disk). False when it is not
    /// linked or the file cannot be read (the status bar says so).
    pub fn reload_linked_bitmap(&mut self, id: ShapeId) -> bool {
        let Some(path) = self.bitmap_link(id) else {
            return false;
        };
        // A package's links are relative to its drawing (#852).
        let path = crate::package::resolve_link(&path, self.link_base().as_deref())
            .display()
            .to_string();
        // A CMYK TIFF keeps its inks (#1834).
        let read = crate::files::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::bitmap_file::read(&b));
        let picture = match read {
            Ok(p) => p,
            Err(e) => {
                self.status = trf("status.could_not_read", &[("p", &path), ("e", &e)]);
                return false;
            }
        };
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        let ShapeKind::Bitmap {
            rect,
            width_px: old_w,
            height_px: old_h,
            ..
        } = s.kind
        else {
            return false;
        };
        let (w, h) = picture.rgba.dimensions();
        // A picture cropped or resized in the other program keeps the size
        // of its pixels about the same centre, instead of being stretched
        // over the old frame (#4552).
        let rect = if (w, h) != (old_w, old_h) && old_w > 0 && old_h > 0 {
            let c = rect.center();
            let nw = rect.width() * f64::from(w) / f64::from(old_w);
            let nh = rect.height() * f64::from(h) / f64::from(old_h);
            tracedraw_core::geometry::Rect::new(c.x - nw / 2.0, c.y - nh / 2.0, c.x + nw / 2.0, c.y + nh / 2.0)
        } else {
            rect
        };
        let Some((png, inks)) = picture.into_png() else {
            return false;
        };
        let mut cmds = vec![Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Bitmap {
                rect,
                width_px: w,
                height_px: h,
                png: png.into(),
                fx: None,
            },
        }];
        // A CMYK file makes it a CMYK picture with those inks; other
        // pixels leave the mode as it was and drop inks that no longer
        // fit.
        if inks.is_some() || s.picture_inks.is_some() {
            cmds.push(Command::SetPictureInks {
                shape: id,
                cmyk: s.cmyk_bitmap || inks.is_some(),
                inks,
            });
        }
        if cmds.len() == 1 {
            if let Some(cmd) = cmds.pop() {
                self.run(cmd);
            }
        } else if let Err(e) = self.engine.run_batch("Update from Link", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.status = tr("status.bitmap_updated");
        true
    }

    /// Linked bitmaps (Edit Bitmap, an imported file) follow their file:
    /// once a second the files' modification times are read, and a
    /// bitmap whose file changed since it was last seen is read again, so
    /// a save in the outside editor shows here at once. Desktop only.
    /// `now` is the frame's time; `ctx` keeps a frame coming while the
    /// watch is on.
    pub fn watch_linked_bitmaps(&mut self, ctx: Option<&egui::Context>, now: web_time::Instant) {
        if crate::files::WEB {
            return;
        }
        let gap = std::time::Duration::from_secs(1);
        if let Some(last) = self.linked_checked {
            let since = now.duration_since(last);
            if since < gap {
                if let Some(ctx) = ctx {
                    if !self.linked_mtimes.is_empty()
                        || !self.object_files.is_empty()
                        || !self.table_files.is_empty()
                        || !self.embedded_out.is_empty()
                    {
                        ctx.request_repaint_after(gap - since);
                    }
                }
                return;
            }
        }
        self.linked_checked = Some(now);
        // Insert What It Saves (#3391): a picture saved for the first
        // time comes in, linked, and follows its file from then on.
        self.watch_object_files();
        // A table's workbook saved in the spreadsheet program (#4145).
        self.watch_table_files();
        // An embedded file saved in its program (#4491).
        self.watch_embedded_files();
        let linked: Vec<(ShapeId, String)> = self
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter())
            .filter_map(|s| {
                s.data
                    .iter()
                    .find(|(k, _)| k == "bitmap.link")
                    .map(|(_, v)| (s.id, v.clone()))
            })
            .collect();
        self.linked_mtimes
            .retain(|id, _| linked.iter().any(|(l, _)| l == id));
        let base = self.link_base();
        for (id, path) in linked {
            let path = crate::package::resolve_link(&path, base.as_deref());
            let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            match self.linked_mtimes.insert(id, modified) {
                Some(seen) if seen != modified => {
                    self.reload_linked_bitmap(id);
                }
                _ => {}
            }
        }
        if let Some(ctx) = ctx {
            if !self.linked_mtimes.is_empty()
                || !self.object_files.is_empty()
                || !self.embedded_out.is_empty()
            {
                ctx.request_repaint_after(gap);
            }
        }
    }

    /// Image > Break Link: forget the file; the pixels stay embedded.
    pub fn break_bitmap_link(&mut self) {
        let Some(id) = self.selected_bitmap() else {
            return;
        };
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return;
        };
        let mut data = s.data;
        data.retain(|(k, _)| k != "bitmap.link");
        self.run(Command::SetObjectData { shape: id, data });
    }
}

/// The box a replacing picture of `w` x `h` pixels takes in the bitmap
/// box `old` (#2598): `old` itself when the proportions match (within a
/// pixel's worth), else the largest box of the picture's proportions
/// inside it, centred.
fn replaced_rect(old: tracedraw_core::Rect, w: u32, h: u32) -> tracedraw_core::Rect {
    let (ow, oh) = (old.width(), old.height());
    if !(ow > 0.0 && oh > 0.0) {
        return old;
    }
    let aspect = w as f64 / h as f64;
    let fit_w = ow.min(oh * aspect);
    let fit_h = fit_w / aspect;
    if (fit_w - ow).abs() <= ow / w as f64 && (fit_h - oh).abs() <= oh / h as f64 {
        return old;
    }
    let c = old.center();
    tracedraw_core::Rect::new(
        c.x - fit_w / 2.0,
        c.y - fit_h / 2.0,
        c.x + fit_w / 2.0,
        c.y + fit_h / 2.0,
    )
}

/// The paste key test of the windowing layer's gate (vendor/README.md,
/// #1488).
#[cfg(all(test, not(any(target_arch = "wasm32", target_os = "android"))))]
#[path = "../../../vendor/eframe/src/native/paste_gate.rs"]
mod eframe_paste_gate;

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy with its picture formats leaves the SVG text off the
    /// clipboard, so a spreadsheet pastes the picture, not SVG source in
    /// its cells; without a picture the text is all there is (#3461).
    #[test]
    fn svg_text_goes_only_without_a_picture() {
        assert!(!svg_text_beside(true));
        assert!(svg_text_beside(false));
    }

    /// Copy Without Effects (#6628): the copy, and what pastes from it,
    /// has no live effect, effect switched off or drop shadow, also on an
    /// object inside a group; the originals keep theirs, and the fill and
    /// transparency are copied.
    #[test]
    fn copy_without_effects_leaves_the_effects_behind() {
        use tracedraw_core::document::{Shadow, ShapeKind};
        use tracedraw_core::live::Effect;
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a layer");
        app.select(vec![id]);
        app.apply_fill(tracedraw_core::style::Fill::Solid(tracedraw_core::color::Color::BLACK));
        app.run(tracedraw_core::Command::SetEffects {
            shape: id,
            effects: vec![Effect::Feather { radius: 2.0 }],
        });
        app.run(tracedraw_core::Command::SetShadow {
            shapes: vec![id],
            shadow: Some(Shadow::default()),
        });
        app.run(tracedraw_core::Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.5,
        });
        let plain = |s: &tracedraw_core::Shape| {
            s.effects.is_empty() && s.parked_effects.is_empty() && s.shadow.is_none()
        };
        app.copy_without_effects();
        let cb = app.clipboard.clone().expect("copied");
        assert_eq!(cb.shapes.len(), 1);
        assert!(plain(&cb.shapes[0]));
        assert!((cb.shapes[0].opacity - 0.5).abs() < 1e-9, "transparency kept");
        assert!(matches!(cb.shapes[0].fill, tracedraw_core::style::Fill::Solid(_)));
        let original = app.doc().find_shape(id).expect("kept").clone();
        assert!(!original.effects.is_empty() && original.shadow.is_some());
        let before: Vec<_> = app.doc().all_layers().flat_map(|l| l.shapes.iter().map(|s| s.id)).collect();
        app.paste();
        let pasted: Vec<_> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| !before.contains(&s.id))
            .cloned()
            .collect();
        assert_eq!(pasted.len(), 1);
        assert!(plain(&pasted[0]));
        // Inside a group too; plain Copy still takes the effects.
        let mut group = original.clone();
        group.kind = ShapeKind::Group {
            children: vec![original.clone()],
        };
        strip_effects(&mut group);
        let ShapeKind::Group { children } = &group.kind else {
            panic!("a group");
        };
        assert!(plain(&group) && plain(&children[0]));
        app.select(vec![id]);
        app.copy();
        assert!(!app.clipboard.expect("copied").shapes[0].effects.is_empty());
    }

    /// Copy Visible Area (#3527) takes the picture the drawing window
    /// shows, at the window's size, with the shapes in it drawn.
    #[test]
    fn the_visible_area_is_a_picture_the_size_of_the_window() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::style::Fill;
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let page = app.page_rect();
        app.view.fit(page, app.canvas_rect);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: page,
                radius: 0.0,
                corners: None,
            })
            .expect("a layer");
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(tracedraw_core::color::Color::BLACK));
        let img = app.visible_area_image().expect("a picture");
        let (w, h) = img.dimensions();
        assert!((399..=401).contains(&w) && (299..=301).contains(&h), "{w}x{h}");
        assert!(img.pixels().any(|p| p.0[3] == 255 && p.0[0] < 20), "the rectangle shows");
        app.canvas_rect = egui::Rect::NOTHING;
        assert!(app.visible_area_image().is_none());
    }

    /// #5411: with its option on and objects selected, Copy Visible Area
    /// takes the selection's box only, at the window's zoom.
    #[test]
    fn the_visible_area_can_take_only_the_selection() {
        use tracedraw_core::document::ShapeKind;
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let page = app.page_rect();
        app.view.fit(page, app.canvas_rect);
        let small = tracedraw_core::geometry::Rect::new(
            page.x0,
            page.y0,
            page.x0 + page.width() / 4.0,
            page.y0 + page.height() / 4.0,
        );
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: small,
                radius: 0.0,
                corners: None,
            })
            .expect("a layer");
        app.select(vec![id]);
        let whole = app.visible_area_image().expect("a picture").dimensions();
        app.settings.copy_area_selection = true;
        let part = app.visible_area_image().expect("a picture").dimensions();
        assert!(part.0 < whole.0 / 2 && part.1 < whole.1 / 2, "{part:?} {whole:?}");
        app.select(Vec::new());
        assert_eq!(app.visible_area_image().expect("a picture").dimensions(), whole);
    }

    /// Copy Visible Area keeps the colour round the page (#4027): a dark
    /// desktop stays dark in the picture, the page white as paper.
    #[test]
    fn the_visible_area_keeps_the_desktop_colour() {
        let mut app = App::headless();
        app.settings.desktop_rgb = [61, 61, 61];
        app.settings.desktop_custom = true;
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let page = app.page_rect();
        // The page in the middle, small: desktop all round it.
        app.view.fit(page.inflate(page.width(), page.height()), app.canvas_rect);
        let img = app.visible_area_image().expect("a picture");
        let (w, h) = img.dimensions();
        assert_eq!(img.get_pixel(1, 1).0, [61, 61, 61, 255], "the desktop");
        assert_eq!(img.get_pixel(w - 2, h - 2).0, [61, 61, 61, 255], "the desktop");
        assert_eq!(img.get_pixel(w / 2, h / 2).0, [255, 255, 255, 255], "the paper");
    }

    /// Text another program copied pastes as one step to undo: the text,
    /// its fill and its outline were three, so the first two Undos took
    /// off only colours.
    #[test]
    fn pasted_text_is_one_step() {
        let mut app = App::headless();
        let steps = app.engine.history_labels().0.len();
        app.paste_from(ClipboardContent {
            text: Some("hello".into()),
            ..Default::default()
        });
        assert_eq!(app.selection.len(), 1);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let id = app.selection[0];
        app.undo();
        assert!(app.doc().find_shape(id).is_none(), "one Undo takes it off");
    }

    /// SVG, a picture or text from another program, pasted while a clip
    /// frame's contents are edited, goes where the frame shows it, in one
    /// step, as a copy made here does (#2044). The SVG came in where the
    /// other program had it, the picture and the text at the page centre:
    /// away from the frame, Finish put them in it and it cut them away.
    #[test]
    fn pastes_from_other_programs_land_inside_an_edited_clip_frame() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><rect x="0" y="0" width="5" height="5" fill="red"/></svg>"#;
        let picture = image::RgbaImage::from_pixel(10, 10, image::Rgba([255, 0, 0, 255]));
        for (what, content) in [
            (
                "svg",
                ClipboardContent {
                    text: Some(svg.into()),
                    ..Default::default()
                },
            ),
            (
                "vector",
                ClipboardContent {
                    vector: Some(svg.as_bytes().to_vec()),
                    image: Some(picture.clone()),
                    ..Default::default()
                },
            ),
            (
                "picture",
                ClipboardContent {
                    image: Some(picture.clone()),
                    ..Default::default()
                },
            ),
            (
                "text",
                ClipboardContent {
                    text: Some("abc".into()),
                    ..Default::default()
                },
            ),
        ] {
            let mut app = App::headless();
            let rect = |app: &mut App, r: tracedraw_core::geometry::Rect| {
                app.new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect")
            };
            use tracedraw_core::geometry::Rect;
            // Well away from the page centre and from the pasted SVG.
            let frame = rect(&mut app, Rect::new(150.0, 230.0, 190.0, 270.0));
            let inner = rect(&mut app, Rect::new(160.0, 240.0, 170.0, 250.0));
            app.place_inside(vec![inner], frame);
            app.select(vec![frame]);
            app.edit_clip_frame();
            assert!(app.editing_clip_contents());
            let steps = app.engine.history_labels().0.len();
            app.paste_from(content);
            assert_eq!(
                app.engine.history_labels().0.len(),
                steps + 1,
                "{what}: one step"
            );
            let pasted = app.selection.clone();
            assert!(!pasted.is_empty(), "{what}");
            let b = app.selection_bounds().expect("bounds");
            let frame_box = Rect::new(150.0, 230.0, 190.0, 270.0);
            assert!(
                (b.center() - frame_box.center()).hypot() < 1e-6,
                "{what}: {b:?}"
            );
            app.finish_clip_frame_edit();
            match &app.doc().find_shape(frame).expect("frame").kind {
                ShapeKind::ClipFrame { contents, .. } => {
                    assert!(
                        pasted.iter().all(|id| contents.iter().any(|c| c.id == *id)),
                        "{what}"
                    );
                }
                other => panic!("{other:?}"),
            }
        }
    }

    /// The picture a copy offers (#2288) is 150 dpi, and smaller for a
    /// selection whose longer side would pass 4000 pixels; the copied
    /// objects drawn alone fill it.
    #[test]
    fn the_picture_a_copy_offers_is_the_selection_drawn() {
        assert_eq!(copy_picture_dpi(100.0, 50.0), 150.0);
        let big = copy_picture_dpi(2000.0, 100.0);
        assert!((2000.0 * big / 25.4 - 4000.0).abs() < 1.0, "{big}");
        assert_eq!(copy_picture_dpi(0.0, 0.0), 150.0);
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.8, 35.4),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        let bounds = app.selection_bounds().expect("bounds");
        let alone = app.selection_alone(bounds).expect("alone");
        let (png, w, h) = crate::ops2::render_alone_png(&alone, 100.0, true, true).expect("png");
        // 2 by 1 inches, and the outline's width round it.
        assert!(w.abs_diff(200) <= 6 && h.abs_diff(100) <= 6, "{w} x {h}");
        let img = image::load_from_memory(&png).expect("decodes").to_rgba8();
        // A new rectangle has an outline and no fill: its edges are drawn.
        assert!(img.pixels().any(|p| p[3] > 0), "the rectangle is drawn");
    }

    fn shape_count(app: &App) -> usize {
        app.doc().all_layers().map(|l| l.shapes.len()).sum()
    }

    /// A drawing with one rectangle, copied here; the system clipboard
    /// then held `system`.
    fn copied(system: &ClipboardContent) -> App {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.copy();
        if let Some(cb) = app.clipboard.as_mut() {
            cb.system = system.mark(None);
        }
        app
    }

    /// #3544: a drawing a CAD program copied as DXF text (as Cadcraft
    /// does, lines ended by CR LF and codes indented) pastes as its
    /// objects, not as a text of its codes.
    #[test]
    fn dxf_text_pastes_as_objects() {
        let mut app = App::headless();
        let dxf = "  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n  8\r\n0\r\n 10\r\n0.0\r\n 20\r\n0.0\r\n 11\r\n10.0\r\n 21\r\n5.0\r\n  0\r\nENDSEC\r\n  0\r\nEOF\r\n";
        assert!(is_dxf_text(dxf));
        assert!(!is_dxf_text("0 SECTION is not a drawing"));
        app.paste_from(ClipboardContent {
            text: Some(dxf.into()),
            ..Default::default()
        });
        let shapes: Vec<&tracedraw_core::Shape> =
            app.doc().all_layers().flat_map(|l| &l.shapes).collect();
        assert_eq!(shapes.len(), 1);
        assert!(
            !matches!(shapes[0].kind, ShapeKind::Text { .. }),
            "{:?}",
            shapes[0].kind
        );
    }

    fn svg_text() -> ClipboardContent {
        ClipboardContent {
            text: Some("<svg xmlns=\"http://www.w3.org/2000/svg\"/>".into()),
            ..Default::default()
        }
    }

    fn picture() -> ClipboardContent {
        ClipboardContent {
            image: Some(image::RgbaImage::from_pixel(
                3,
                2,
                image::Rgba([1, 2, 3, 255]),
            )),
            ..Default::default()
        }
    }

    fn is_bitmap(app: &App) -> bool {
        app.selected_shapes()
            .first()
            .is_some_and(|s| matches!(s.kind, ShapeKind::Bitmap { .. }))
    }

    #[test]
    fn the_copy_here_is_pasted_while_the_system_clipboard_still_holds_it() {
        let mut app = copied(&svg_text());
        app.paste_from(svg_text());
        assert_eq!(shape_count(&app), 2);
        assert!(matches!(
            app.selected_shapes().first().map(|s| &s.kind),
            Some(ShapeKind::Rect { .. })
        ));
        // No system clipboard (a session without one): the copy here.
        app.paste_from(ClipboardContent::default());
        assert_eq!(shape_count(&app), 3);
    }

    #[test]
    fn a_picture_copied_elsewhere_afterwards_wins_over_the_copy_here() {
        let mut app = copied(&svg_text());
        app.paste_from(picture());
        assert_eq!(shape_count(&app), 2);
        assert!(is_bitmap(&app), "the picture, not the rectangle");
        // Text copied elsewhere becomes text.
        app.paste_from(ClipboardContent {
            text: Some("Hello".into()),
            ..Default::default()
        });
        assert!(matches!(
            app.selected_shapes().first().map(|s| &s.kind),
            Some(ShapeKind::Text { .. })
        ));
    }

    /// #2514: objects copied in another vector drawing program paste as
    /// objects with their fills and outlines, read from the vector data
    /// the copy holds beside its picture (SVG, PDF or an enhanced
    /// metafile); the picture only when there is no data this reads.
    /// They pasted as one bitmap.
    #[test]
    fn vectors_another_program_copied_paste_as_objects() {
        use tracedraw_core::{Color, Fill};
        // Two red rectangles in a drawing of their own, for the PDF and
        // the metafile another program would put on the clipboard.
        let mut other = App::headless();
        for x in [10.0, 60.0] {
            let id = other
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 30.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            other.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(Color::rgb8(255, 0, 0)),
            });
        }
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50"><rect x="10" y="10" width="30" height="30" fill="#ff0000"/><rect x="60" y="10" width="30" height="30" fill="#ff0000"/></svg>"##.to_vec();
        let pdf = tracedraw_io::pdf::document_to_pdf(other.doc());
        let emf = tracedraw_io::emf::page_to_emf(other.doc(), 0);
        for (name, bytes) in [("svg", svg), ("pdf", pdf), ("emf", emf)] {
            let mut app = App::headless();
            app.paste_from(ClipboardContent {
                vector: Some(bytes),
                ..picture()
            });
            assert!(!is_bitmap(&app), "{name}: objects, not the picture");
            // The rectangles, at whatever depth the reader put them.
            fn walk(s: &tracedraw_core::document::Shape, out: &mut Vec<Fill>) {
                match &s.kind {
                    ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
                    ShapeKind::ClipFrame { contents, .. } => {
                        contents.iter().for_each(|c| walk(c, out))
                    }
                    _ => out.push(s.fill.clone()),
                }
            }
            let mut fills = Vec::new();
            for s in app.doc().all_layers().flat_map(|l| &l.shapes) {
                walk(s, &mut fills);
            }
            let red = fills
                .iter()
                .filter(
                    |f| matches!(f, Fill::Solid(c) if c.to_rgb8()[0] > 200 && c.to_rgb8()[1] < 60),
                )
                .count();
            assert!(red >= 2, "{name}: two red rectangles, got {fills:?}");
            assert!(!app.selection.is_empty(), "{name}: selected");
            // One undo step takes the paste back.
            app.undo();
            assert_eq!(shape_count(&app), 0, "{name}");
        }
        // Vector data this cannot read: the picture.
        let mut app = App::headless();
        app.paste_from(ClipboardContent {
            vector: Some(b"not a drawing".to_vec()),
            ..picture()
        });
        assert!(is_bitmap(&app));
    }

    /// #3104: a copy in AutoCAD puts a metafile of the drawing on the
    /// clipboard beside text (its settings), and no picture. The metafile
    /// is level and plumb lines drawn under a clip rectangle; those were
    /// dropped as outside the clip, the metafile read as empty and the
    /// paste gave the text. The drawing's lines are pasted, not the text.
    #[test]
    fn a_metafile_copied_with_text_pastes_the_drawing_not_the_text() {
        fn le(v: &mut Vec<u8>, xs: &[i32]) {
            for x in xs {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
        fn rec(ty: i32, body: &[i32]) -> Vec<u8> {
            let mut r = Vec::new();
            le(&mut r, &[ty, 8 + 4 * body.len() as i32]);
            le(&mut r, body);
            r
        }
        fn line16(a: (i16, i16), b: (i16, i16)) -> Vec<u8> {
            let mut r = Vec::new();
            le(&mut r, &[87, 8 + 16 + 4 + 8, 0, 0, 0, 0, 2]);
            for v in [a.0, a.1, b.0, b.1] {
                r.extend_from_slice(&v.to_le_bytes());
            }
            r
        }
        // Header: bounds 1000 x 500 px, frame 100 x 50 mm, 1000 x 500 px
        // for 100 x 50 mm of device.
        let mut emf = Vec::new();
        le(&mut emf, &[1, 108, 0, 0, 999, 499, 0, 0, 10_000, 5_000]);
        emf.extend_from_slice(b" EMF");
        le(
            &mut emf,
            &[0x10000, 0, 0, 0x0001_0010, 0, 0, 0, 1000, 500, 100, 50],
        );
        emf.resize(108, 0);
        let records = [
            rec(17, &[8]),
            rec(9, &[10_000, -5_000]),
            rec(10, &[0, 5_000]),
            rec(11, &[1000, 500]),
            rec(30, &[0, 0, 10_000, 5_000]),
            rec(95, &[1, 0, 0, 0, 0, 0x10000, 0, 0, 0, 0]),
            rec(37, &[1]),
            line16((1000, 1000), (9000, 1000)),
            line16((9000, 1000), (9000, 4000)),
            line16((9000, 4000), (1000, 4000)),
            line16((1000, 4000), (1000, 1000)),
            rec(14, &[0, 0, 0]),
        ];
        for r in &records {
            emf.extend_from_slice(r);
        }
        let n = emf.len() as i32;
        emf[48..52].copy_from_slice(&n.to_le_bytes());
        let mut app = App::headless();
        app.paste_from(ClipboardContent {
            text: Some("LTSCALE 1.0000 DIMSCALE 1.0000 UNITS Millimeters".into()),
            vector: Some(emf),
            ..Default::default()
        });
        fn lines(s: &tracedraw_core::document::Shape) -> usize {
            match &s.kind {
                ShapeKind::Group { children } => children.iter().map(lines).sum(),
                ShapeKind::ClipFrame { contents, .. } => contents.iter().map(lines).sum(),
                ShapeKind::Text { .. } => 0,
                _ => usize::from(s.stroke.is_some()),
            }
        }
        let shapes: Vec<_> = app.doc().all_layers().flat_map(|l| &l.shapes).collect();
        assert!(
            !shapes
                .iter()
                .any(|s| matches!(s.kind, ShapeKind::Text { .. })),
            "the drawing, not the settings text"
        );
        assert_eq!(
            shapes.iter().copied().map(lines).sum::<usize>(),
            4,
            "the four lines"
        );
        assert!(!app.selection.is_empty(), "selected");
    }

    /// Paste in View with nothing copied here pastes what another program
    /// copied (a picture), centred on the visible area, as Edit > Paste
    /// does; before, it pasted only a copy made here.
    #[test]
    fn paste_in_view_pastes_what_another_program_copied() {
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        assert!(app.clipboard.is_none());
        app.paste_in_view_from(picture());
        assert_eq!(shape_count(&app), 1);
        assert!(is_bitmap(&app), "the picture from the other program");
        let b = app.selection_bounds().expect("pasted");
        let c = app.view_center();
        assert!((b.center() - c).hypot() < 1e-6, "{:?} at {c:?}", b.center());
    }

    /// Paste Above Selection lays the copy just in front of the topmost
    /// selected object, not at the top of the layer, in one Undo step
    /// (#3673).
    #[test]
    fn paste_above_selection_lands_in_front_of_the_selection() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 20.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let (a, b, c) = (
            rect(&mut app, 0.0),
            rect(&mut app, 30.0),
            rect(&mut app, 60.0),
        );
        app.select(vec![c]);
        app.copy();
        // Pasted with A and B selected: between B and C.
        app.select(vec![b, a]);
        let steps = app.engine.history_labels().0.len();
        app.paste_above_selection();
        app.complete_internal_paste_for_test();
        let pasted = app.selection.clone();
        assert_eq!(pasted.len(), 1);
        assert!(pasted[0] != c);
        let order: Vec<ShapeId> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        let at = |id| order.iter().position(|x| *x == id).expect("on a layer");
        assert_eq!(at(pasted[0]), at(b) + 1, "just in front of B");
        assert!(at(pasted[0]) < at(c), "behind C, which was on top");
        assert_eq!(app.engine.history_labels().0.len(), steps + 1, "one step");
        // With nothing selected it pastes as Paste does: on top.
        app.select(vec![]);
        app.paste_above_selection();
        app.complete_internal_paste_for_test();
        let top = app.selection[0];
        let order: Vec<ShapeId> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        assert_eq!(order.last(), Some(&top));
    }

    /// Paste Above Selection with an object inside a group selected puts
    /// the copy in that group, just in front of the object, not over the
    /// whole group (#5058).
    #[test]
    fn paste_above_selection_inside_a_group_lands_beside_the_object() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 20.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let (a, b, c) = (
            rect(&mut app, 0.0),
            rect(&mut app, 30.0),
            rect(&mut app, 60.0),
        );
        app.run(Command::Group {
            shapes: vec![a, b, c],
        });
        let group = app.doc().top_level_of(a).expect("grouped");
        app.select(vec![c]);
        app.copy();
        app.select(vec![a]);
        app.paste_above_selection();
        app.complete_internal_paste_for_test();
        let pasted = app.selection.clone();
        assert_eq!(pasted.len(), 1);
        let children: Vec<ShapeId> = match &app.doc().find_shape(group).expect("group").kind {
            ShapeKind::Group { children } => children.iter().map(|s| s.id).collect(),
            other => panic!("not a group: {other:?}"),
        };
        assert_eq!(children, vec![a, pasted[0], b, c], "just in front of A");
    }

    fn png_file(name: &str) -> PastedFile {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(5, 4, image::Rgba([200, 30, 30, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("png");
        PastedFile {
            name: name.into(),
            mime: "image/png".into(),
            bytes,
        }
    }

    fn is_rect(app: &App) -> bool {
        matches!(
            app.selected_shapes().first().map(|s| &s.kind),
            Some(ShapeKind::Rect { .. })
        )
    }

    /// #1403: a picture copied in another application comes with the
    /// browser's paste event as a file, read in the background; the
    /// paste shortcut's frame pastes nothing meanwhile (not the copy
    /// here), and the picture is placed as a bitmap when it arrives.
    #[test]
    fn a_picture_pasted_in_a_browser_is_placed_as_a_bitmap() {
        let mut app = copied(&svg_text());
        expect_handed();
        app.paste_with_event_text(None);
        assert_eq!(shape_count(&app), 1, "the copy here waits");
        hand_over(Handed {
            files: vec![png_file("image.png")],
            ..Default::default()
        });
        assert!(
            handed_awaited(),
            "the decoded files still wait for the shortcut's destination"
        );
        app.take_handed_pastes();
        assert!(!handed_awaited());
        assert_eq!(shape_count(&app), 2);
        assert!(is_bitmap(&app), "the picture, not the rectangle");
        // Taken once.
        app.take_handed_pastes();
        assert_eq!(shape_count(&app), 2);
        // A file that is no picture it can read pastes nothing.
        hand_over(Handed {
            files: vec![PastedFile {
                name: "broken.png".into(),
                mime: "image/png".into(),
                bytes: vec![1, 2, 3],
            }],
            ..Default::default()
        });
        app.take_handed_pastes();
        assert_eq!(shape_count(&app), 2);
        // The next paste is no longer held back.
        assert!(!handed_awaited());
        app.paste_from(svg_text());
        assert_eq!(shape_count(&app), 3);
    }

    /// #1403: Edit > Paste in a browser reads the clipboard with its API:
    /// the copy made here while the clipboard still holds it, text and
    /// pictures copied elsewhere otherwise, and the copy here (with a
    /// word in the status bar) when the browser refuses.
    #[test]
    fn edit_paste_in_a_browser_takes_what_the_clipboard_api_read() {
        let mut app = copied(&svg_text());
        let menu = |text: Option<&str>, files: Vec<PastedFile>| Handed {
            text: text.map(String::from),
            files,
            from_menu: true,
            ..Default::default()
        };
        app.paste_handed(menu(svg_text().text.as_deref(), Vec::new()));
        assert_eq!(shape_count(&app), 2);
        assert!(is_rect(&app), "the copy here, as objects");
        app.paste_handed(menu(Some("Hello"), Vec::new()));
        assert!(matches!(
            app.selected_shapes().first().map(|s| &s.kind),
            Some(ShapeKind::Text { .. })
        ));
        app.paste_handed(menu(None, vec![png_file("clipboard.png")]));
        assert!(is_bitmap(&app));
        let n = shape_count(&app);
        app.paste_handed(Handed {
            refused: true,
            from_menu: true,
            ..Default::default()
        });
        assert_eq!(shape_count(&app), n + 1);
        assert!(is_rect(&app), "refused: the copy here");
        assert_eq!(app.status, tr("status.clipboard_refused"));
    }

    /// Edit > Paste waits for the browser (which may ask the user first)
    /// without holding back the paste shortcut; a paste event's files do.
    #[test]
    fn only_a_paste_events_files_hold_back_the_shortcut() {
        expect_handed();
        hand_over(Handed {
            from_menu: true,
            ..Default::default()
        });
        assert!(handed_awaited(), "the paste event's files still come");
        hand_over(Handed::default());
        assert!(
            handed_awaited(),
            "the received paste still waits to be applied"
        );
        HANDED.with(|h| h.borrow_mut().clear());
        assert!(!handed_awaited());
    }

    /// The page's context menu pastes where it was opened, and moves
    /// nothing when nothing was pasted (#1403: the browser pastes on a
    /// later frame, with the place kept for then).
    #[test]
    fn a_paste_from_the_context_menu_lands_where_it_was_opened() {
        let mut app = copied(&svg_text());
        let at = Point::new(150.0, 120.0);
        app.paste_handed(Handed {
            files: vec![png_file("image.png")],
            at: Some(at),
            ..Default::default()
        });
        let b = app.selection_bounds().expect("pasted");
        assert!((b.center().x - at.x).abs() < 1e-6 && (b.center().y - at.y).abs() < 1e-6);
        // Nothing pasted (nothing copied anywhere): the selected
        // objects stay where they are.
        let mut app = copied(&svg_text());
        app.clipboard = None;
        let before = app.selection_bounds().expect("selected");
        app.paste_handed(Handed {
            at: Some(Point::new(0.0, 0.0)),
            ..Default::default()
        });
        assert_eq!(app.selection_bounds(), Some(before));
    }

    /// While a text is being edited, a picture pasted from elsewhere
    /// does not go into it, and Edit > Paste's text does.
    #[test]
    fn a_picture_pasted_while_editing_text_is_left_out() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("ab", "Sans", 24.0)],
                origin: Point::new(20.0, 20.0),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        app.begin_text_edit(id);
        assert!(app.editing_text());
        app.paste_handed(Handed {
            files: vec![png_file("image.png")],
            ..Default::default()
        });
        assert_eq!(shape_count(&app), 1);
        app.paste_handed(Handed {
            text: Some("cd".into()),
            from_menu: true,
            ..Default::default()
        });
        let text: String = match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
            _ => String::new(),
        };
        assert!(text.contains("cd"), "{text}");
    }

    /// #1403 (Android): the clipboard's documents as the activity lists
    /// them; one picture alone is the clipboard's picture, anything else
    /// is imported as files.
    #[test]
    fn android_clipboard_documents_become_a_picture_or_files() {
        let docs = parse_clip_documents(
            "content://media/external/images/1\timage/jpeg\tIMG_1.jpg\n\ncontent://x/doc\t\tplan.svg",
        );
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].mime, "image/jpeg");
        assert_eq!(docs[1].name, "plan.svg");
        let (files, picture) = split_documents(docs[..1].to_vec());
        assert!(files.is_empty());
        assert_eq!(
            picture.as_deref(),
            Some("content://media/external/images/1")
        );
        let (files, picture) = split_documents(docs.clone());
        assert!(picture.is_none());
        assert_eq!(files.len(), 2);
        assert_eq!(
            crate::files::document_uri(&files[1]).as_deref(),
            Some("content://x/doc")
        );
        assert_eq!(
            files[1].file_name().and_then(|n| n.to_str()),
            Some("plan.svg")
        );
        assert!(parse_clip_documents("").is_empty());
    }

    #[test]
    fn files_copied_in_a_file_manager_are_imported() {
        let dir = std::env::temp_dir().join(format!("tracedraw-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("dot.png");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 120, 215, 255]))
            .save(&path)
            .expect("png");
        let mut app = copied(&svg_text());
        app.paste_from(ClipboardContent {
            files: vec![path],
            ..Default::default()
        });
        assert_eq!(shape_count(&app), 2);
        assert!(is_bitmap(&app));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn copied_file_paths_lose_the_line_end() {
        use std::path::PathBuf;
        assert_eq!(
            without_line_end(PathBuf::from("/home/a/b c.psd\r")),
            PathBuf::from("/home/a/b c.psd")
        );
        assert_eq!(
            without_line_end(PathBuf::from("/home/a.png")),
            PathBuf::from("/home/a.png")
        );
    }

    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn pending_paste(
        app: &mut App,
        at: Option<Point>,
    ) -> std::sync::mpsc::Sender<Result<PreparedPaste, String>> {
        let (send, ready) = std::sync::mpsc::channel();
        app.clipboard_paste = Some(PendingPaste {
            ready,
            instance: app.engine.instance(),
            page: app.page,
            layer: app.active_layer(),
            at,
            center: at.unwrap_or_else(|| app.page_rect().center()),
            mark: app.clipboard.as_ref().map(|cb| cb.system),
            above: None,
        });
        send
    }

    /// #6856: with a group in focus a paste joins the group, in front of
    /// its other objects, as one undo step with the paste; out of focus
    /// mode it goes on the layer as before.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    #[test]
    fn a_paste_while_a_group_is_in_focus_joins_the_group() {
        let mut app = App::headless();
        let mut rect = |x| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle")
        };
        let (a, b, outside) = (rect(0.0), rect(20.0), rect(40.0));
        app.select(vec![a, b]);
        app.group_selection();
        let group = app.selection[0];
        let shape = app.doc().find_shape(outside).expect("source").clone();
        app.select(vec![group]);
        app.bring_into_focus();
        assert_eq!(app.focus_paste_reference(), Some(b));
        let send = pending_paste(&mut app, None);
        app.clipboard_paste.as_mut().expect("pending").above = app.focus_paste_reference();
        let steps = app.engine.history_labels().0.len();
        send.send(Ok(PreparedPaste::Vector(vec![shape.clone()])))
            .expect("finished paste");
        assert!(!app.poll_clipboard_paste());
        let pasted = app.selection[0];
        assert_eq!(app.doc().ancestors(pasted), vec![group]);
        let ShapeKind::Group { children } = &app.doc().find_shape(group).expect("group").kind else {
            panic!("a group");
        };
        let order: Vec<_> = children.iter().map(|c| c.id).collect();
        assert_eq!(order, vec![a, b, pasted]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1, "one step");
        // Out of focus mode: nothing to go in front of.
        app.exit_focus();
        assert_eq!(app.focus_paste_reference(), None);
    }

    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    #[test]
    fn paste_above_selection_places_a_prepared_vector_above_the_captured_object() {
        let mut app = App::headless();
        let mut rect = |x| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle")
        };
        let reference = rect(0.0);
        let top = rect(20.0);
        let shape = app.doc().find_shape(top).expect("source").clone();
        let send = pending_paste(&mut app, None);
        app.clipboard_paste.as_mut().expect("pending").above = Some(reference);
        app.select(vec![top]);
        let steps = app.engine.history_labels().0.len();
        send.send(Ok(PreparedPaste::Vector(vec![shape])))
            .expect("finished paste");
        assert!(!app.poll_clipboard_paste());
        let pasted = app.selection[0];
        let order: Vec<_> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        assert_eq!(order, vec![reference, pasted, top]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn a_pending_picture_never_waits_and_lands_at_the_captured_point_in_one_step() {
        let mut app = App::headless();
        let at = Point::new(37.0, 82.0);
        let send = pending_paste(&mut app, Some(at));
        assert!(app.clipboard_paste_busy());
        assert!(
            app.poll_clipboard_paste(),
            "poll returns while the worker still owns its result"
        );
        app.start_clipboard_paste(None, || {
            panic!("an overlapping request must not start");
        });
        // A second request keeps the original receiver, and cannot consume its result.
        assert!(app.poll_clipboard_paste());
        let image =
            crate::ops::PreparedImage::encode(picture().image.expect("picture")).expect("png");
        send.send(Ok(PreparedPaste::External {
            content: ClipboardContent::default(),
            image: Ok(Some(image)),
        }))
        .unwrap_or_else(|_| panic!("the original receiver was replaced"));
        app.pointer_page = Some(Point::new(900.0, 700.0));
        let revision = app.engine.revision();
        assert!(!app.poll_clipboard_paste());
        assert!(!app.clipboard_paste_busy());
        assert!((app.selection_bounds().expect("bitmap").center() - at).hypot() < 1e-6);
        assert_eq!(
            app.engine.revision(),
            revision + 1,
            "placement is part of AddShape"
        );
        assert!(is_bitmap(&app));
        app.undo();
        assert_eq!(shape_count(&app), 0);
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn failed_and_disconnected_pastes_clear_busy_without_pasting_an_old_copy() {
        let mut app = copied(&svg_text());
        let before = shape_count(&app);
        let send = pending_paste(&mut app, None);
        send.send(Err("clipboard busy".into()))
            .unwrap_or_else(|_| panic!("receiver"));
        assert!(!app.poll_clipboard_paste());
        assert_eq!(shape_count(&app), before);
        assert!(!app.clipboard_paste_busy());
        assert!(app.status.contains("clipboard busy"));
        let send = pending_paste(&mut app, None);
        drop(send);
        assert!(!app.poll_clipboard_paste());
        assert!(!app.clipboard_paste_busy());
        assert_eq!(shape_count(&app), before);
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn a_late_paste_cannot_enter_a_different_document_or_page() {
        let mut app = App::headless();
        let send = pending_paste(&mut app, None);
        send.send(Ok(PreparedPaste::External {
            content: ClipboardContent {
                text: Some("late".into()),
                ..Default::default()
            },
            image: Ok(None),
        }))
        .unwrap_or_else(|_| panic!("receiver"));
        app.engine = tracedraw_core::Engine::new(app.doc().clone());
        assert!(!app.poll_clipboard_paste());
        assert_eq!(shape_count(&app), 0);
        let send = pending_paste(&mut app, None);
        send.send(Ok(PreparedPaste::External {
            content: ClipboardContent {
                text: Some("late".into()),
                ..Default::default()
            },
            image: Ok(None),
        }))
        .unwrap_or_else(|_| panic!("receiver"));
        app.page = tracedraw_core::PageId(u64::MAX);
        assert!(!app.poll_clipboard_paste());
        assert_eq!(shape_count(&app), 0);
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn a_late_paste_does_not_interrupt_text_editing_or_enter_an_old_layer() {
        let mut app = App::headless();
        let send = pending_paste(&mut app, None);
        send.send(Ok(PreparedPaste::External {
            content: ClipboardContent {
                text: Some("late".into()),
                ..Default::default()
            },
            image: Ok(None),
        }))
        .unwrap_or_else(|_| panic!("receiver"));
        app.start_text(Point::new(10.0, 10.0), None);
        let edited = app.text_edit.as_ref().expect("caret").shape;
        let before = shape_count(&app);
        assert!(!app.poll_clipboard_paste());
        assert_eq!(shape_count(&app), before);
        assert_eq!(app.text_edit.as_ref().expect("caret").shape, edited);
        app.finish_text();
        let send = pending_paste(&mut app, None);
        send.send(Ok(PreparedPaste::External {
            content: ClipboardContent {
                text: Some("late".into()),
                ..Default::default()
            },
            image: Ok(None),
        }))
        .unwrap_or_else(|_| panic!("receiver"));
        app.run(Command::AddLayer {
            page: app.page,
            name: "Second".into(),
        });
        let before = shape_count(&app);
        assert!(!app.poll_clipboard_paste());
        assert_eq!(shape_count(&app), before);
        assert!(!app.clipboard_paste_busy());
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn valid_vector_data_still_pastes_when_its_bitmap_fallback_is_unreadable() {
        let mut app = App::headless();
        let send = pending_paste(&mut app, None);
        let prepared = prepare_paste_content(
            ClipboardContent {
                vector: Some(br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect x="10" y="10" width="30" height="20"/></svg>"#.to_vec()),
                ..Default::default()
            },
            None,
            None,
            || panic!("valid vector data never reads its bitmap fallback"),
        );
        assert!(matches!(prepared, Ok(PreparedPaste::Vector(_))));
        send.send(prepared).unwrap_or_else(|_| panic!("receiver"));
        app.status = tr("status.pasting");
        assert!(!app.poll_clipboard_paste());
        assert!(!app.clipboard_paste_busy());
        assert_eq!(shape_count(&app), 1);
        assert!(!is_bitmap(&app));
        assert_ne!(app.status, tr("status.pasting"));
    }

    /// #4633: cells a spreadsheet copied, with the metafile of them it
    /// puts beside them, paste as a table on the desktop too; the paste
    /// read there took the metafile's drawing.
    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn spreadsheet_cells_with_their_metafile_paste_as_a_table_on_the_desktop() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect x="10" y="10" width="30" height="20"/></svg>"#;
        // The last: cells with a picture of them and no metafile, as a
        // spreadsheet copies them on macOS.
        for (text, vector) in [
            ("Name\tQty\r\nPen\t3\r\n", true),
            ("Pen\r\nInk\r\nPaper\r\n", true),
            ("Name\tQty\nPen\t3\n", false),
        ] {
            let mut app = App::headless();
            let send = pending_paste(&mut app, None);
            let prepared = prepare_paste_content(
                ClipboardContent {
                    text: Some(text.into()),
                    vector: vector.then(|| svg.to_vec()),
                    ..Default::default()
                },
                None,
                None,
                || Ok(picture().image),
            );
            assert!(matches!(prepared, Ok(PreparedPaste::External { .. })), "{text:?}");
            send.send(prepared).unwrap_or_else(|_| panic!("receiver"));
            app.poll_clipboard_paste();
            let kinds: Vec<bool> = app
                .doc()
                .all_layers()
                .flat_map(|l| l.shapes.iter())
                .map(|s| matches!(s.kind, ShapeKind::Table { .. }))
                .collect();
            assert_eq!(kinds, vec![true], "{text:?}: one table");
        }
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn malformed_vector_data_uses_its_picture_and_encodes_it_before_handoff() {
        let prepared = prepare_paste_content(
            ClipboardContent {
                vector: Some(b"not a drawing".to_vec()),
                ..Default::default()
            },
            None,
            None,
            || Ok(picture().image),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        match prepared {
            PreparedPaste::External {
                content,
                image: Ok(Some(image)),
            } => {
                assert!(content.vector.is_none());
                assert!(
                    content.image.is_none(),
                    "RGBA data does not cross the handoff"
                );
                assert!(image.png.starts_with(b"\x89PNG"));
            }
            _ => panic!("the malformed vector's picture was lost"),
        }
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn a_temporary_clipboard_lock_is_retried_with_a_bounded_wait() {
        let mut attempts = 0;
        let mut waits = Vec::new();
        let result = retry_clipboard(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(arboard::Error::ClipboardOccupied)
                } else {
                    Ok(42)
                }
            },
            |duration| waits.push(duration),
        );
        assert_eq!(result, Ok(Some(42)));
        assert_eq!(attempts, 3);
        assert_eq!(waits, vec![std::time::Duration::from_millis(50); 2]);
        let mut attempts = 0;
        assert!(retry_clipboard::<()>(
            || {
                attempts += 1;
                Err(arboard::Error::ClipboardOccupied)
            },
            |_| {}
        )
        .is_err());
        assert_eq!(attempts, 8);
        let mut waits = 0;
        assert_eq!(
            retry_clipboard::<()>(|| Err(arboard::Error::ContentNotAvailable), |_| waits += 1),
            Ok(None)
        );
        assert_eq!(waits, 0);
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn a_delayed_rendering_sequence_change_retries_the_snapshot_before_succeeding() {
        let mut sequences = [Some(7), Some(8), Some(8), Some(8)].into_iter();
        let mut reads = Vec::new();
        let result = read_stable_snapshot(
            |seq| {
                reads.push(seq);
                Ok(seq)
            },
            || sequences.next().expect("sequence"),
        );
        assert_eq!(result, Ok(Some(8)));
        assert_eq!(reads, vec![Some(7), Some(8)]);
        let mut sequence = 0;
        let mut reads = 0;
        assert!(read_stable_snapshot(
            |_| {
                reads += 1;
                Ok(())
            },
            || {
                sequence += 1;
                Some(sequence)
            }
        )
        .is_err());
        assert_eq!(reads, 3, "a changing owner cannot cause an unbounded retry");
    }

    #[test]
    fn a_waiting_browser_picture_keeps_the_first_shortcuts_destination() {
        let mut app = App::headless();
        let at = Point::new(45.0, 73.0);
        expect_handed();
        app.paste_with_event_text_at(None, Some(at));
        app.paste_with_event_text_at(None, Some(Point::new(900.0, 700.0)));
        hand_over(Handed {
            files: vec![png_file("image.png")],
            ..Default::default()
        });
        app.take_handed_pastes();
        assert!((app.selection_bounds().expect("bitmap").center() - at).hypot() < 1e-6);
        assert!(!app.clipboard_paste_busy());
    }

    #[test]
    fn the_mark_follows_the_content() {
        let empty = ClipboardContent::default();
        assert!(empty.is_empty());
        assert_eq!(empty.mark(None), ClipboardContent::default().mark(None));
        assert_ne!(empty.mark(None), svg_text().mark(None));
        assert_ne!(svg_text().mark(None), picture().mark(None));
        assert!(!picture().is_empty());
        // Pictures of one size told apart by their pixels.
        let mut other = picture();
        if let Some(img) = other.image.as_mut() {
            img.put_pixel(2, 1, image::Rgba([9, 9, 9, 255]));
        }
        assert_ne!(picture().mark(None), other.mark(None));
    }

    /// The change check reads as little as it can (#183): the system's
    /// change count decides alone; else equal text or files say the same
    /// copy without looking at the picture, and the picture is sampled
    /// only on a clipboard with neither.
    #[test]
    fn the_change_check_decodes_a_picture_only_when_it_must() {
        let no_image = || -> Option<u64> { panic!("the picture was decoded") };
        let counted = svg_text().mark(Some(7));
        assert!(counted.still_holds(Some(7), &None, &[], no_image));
        assert!(!counted.still_holds(Some(8), &svg_text().text, &[], no_image));
        let text = svg_text().mark(None);
        assert!(text.still_holds(None, &svg_text().text, &[], no_image));
        assert!(!text.still_holds(None, &Some("other".into()), &[], no_image));
        assert!(!text.still_holds(None, &None, &[], no_image));
        let pic = picture().mark(None);
        let sample = picture().image.as_ref().map(image_sample);
        let mut decoded = 0;
        assert!(pic.still_holds(None, &None, &[], || {
            decoded += 1;
            sample
        }));
        assert!(!pic.still_holds(None, &None, &[], || {
            decoded += 1;
            None
        }));
        assert_eq!(decoded, 2);
    }

    /// Pasting the copy here never decodes the picture of a clipboard that
    /// still holds the copy's text; a picture copied elsewhere is decoded
    /// once and pasted, files are imported without decoding one (#183).
    #[test]
    fn a_paste_decodes_the_picture_only_when_it_needs_it() {
        let mut app = copied(&svg_text());
        let no_image = || -> Option<image::RgbaImage> { panic!("the picture was decoded") };
        app.paste_with(None, svg_text, no_image);
        assert_eq!(shape_count(&app), 2);
        // The system's change count unchanged: nothing is read at all.
        if let Some(cb) = app.clipboard.as_mut() {
            cb.system.seq = Some(3);
        }
        app.paste_with(Some(3), || panic!("the clipboard was read"), no_image);
        assert_eq!(shape_count(&app), 3);
        // A picture copied elsewhere since: decoded once, pasted.
        let mut decoded = 0;
        app.paste_with(Some(4), ClipboardContent::default, || {
            decoded += 1;
            picture().image
        });
        assert_eq!(decoded, 1);
        assert!(is_bitmap(&app));
        // Text written by the copy here is what a paste reads back.
        let mut app = copied(&ClipboardContent::default());
        app.mark_system_clipboard(svg_text().text.as_deref());
        app.paste_with(None, svg_text, no_image);
        assert!(matches!(
            app.selected_shapes().first().map(|s| &s.kind),
            Some(ShapeKind::Rect { .. })
        ));
    }
}

/// What copy and paste cost with a 4000 x 3000 picture on the system
/// clipboard: run in a session with a clipboard (on Linux an X server,
/// such as `Xvfb :99` with `DISPLAY=:99`) with
/// `cargo test --release -p tracedraw -- --ignored clipboard_costs --nocapture`.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod clipboard_bench {
    use super::*;

    fn picture_elsewhere(cb: &mut arboard::Clipboard, shade: u8) {
        let (w, h) = (4000usize, 3000usize);
        let bytes: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8 ^ shade).collect();
        cb.set_image(arboard::ImageData {
            width: w,
            height: h,
            bytes: bytes.into(),
        })
        .expect("a clipboard");
    }

    fn time(label: &str, f: impl FnOnce()) {
        let t = std::time::Instant::now();
        f();
        eprintln!("{label}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    }

    #[test]
    #[ignore]
    fn clipboard_costs() {
        fn paste_and_wait(app: &mut App) {
            let start = web_time::Instant::now();
            app.paste_with_event_text(None);
            eprintln!("paste request returned in {:?}", start.elapsed());
            let deadline = start + std::time::Duration::from_secs(60);
            while app.poll_clipboard_paste() {
                assert!(
                    web_time::Instant::now() < deadline,
                    "paste completion timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let Ok(mut cb) = arboard::Clipboard::new() else {
            eprintln!("no clipboard");
            return;
        };
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        picture_elsewhere(&mut cb, 0);
        time("Ctrl+C over a picture copied elsewhere", || {
            app.copy_with_system()
        });
        time("Ctrl+V of that copy", || paste_and_wait(&mut app));
        picture_elsewhere(&mut cb, 1);
        app.select(vec![id]);
        app.copy();
        time("a copy of nodes or guides (mark, picture kept)", || {
            app.mark_system_clipboard(None)
        });
        time("Ctrl+V of that copy, picture still there", || {
            paste_and_wait(&mut app)
        });
        time("reading and decoding the picture alone", || {
            let _ = read_system_image();
        });
        time("the change count (Windows; none elsewhere)", || {
            let _ = change_count();
        });
        picture_elsewhere(&mut cb, 2);
        let before = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        time("Ctrl+V of a picture copied elsewhere since", || {
            paste_and_wait(&mut app)
        });
        let after = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        assert_eq!(after, before + 1);
    }
}

#[cfg(test)]
mod linked_watch_tests {
    use crate::app::App;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Command, ShapeKind};

    fn png(w: u32, h: u32) -> Vec<u8> {
        tiny_skia::Pixmap::new(w, h)
            .and_then(|p| p.encode_png().ok())
            .unwrap_or_default()
    }

    /// Replace Image (#2598): the new picture takes the old one's box (a
    /// picture of the same proportions) or fits inside it, centred (other
    /// proportions); the link names the new file; one undo step; a file
    /// that cannot be read changes nothing.
    #[test]
    fn replace_image_keeps_the_place_and_size() {
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tracedraw-replace-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let square = dir.join("square.png");
        let wide = dir.join("wide.png");
        std::fs::write(&square, png(4, 4)).expect("png");
        std::fs::write(&wide, png(8, 4)).expect("png");
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 30.0, 30.0),
                width_px: 2,
                height_px: 2,
                png: png(2, 2).into(),
                fx: None,
            })
            .expect("bitmap");
        let kind = |app: &App| match &app.doc().find_shape(id).expect("bitmap").kind {
            ShapeKind::Bitmap { rect, width_px, .. } => (*rect, *width_px),
            _ => unreachable!(),
        };
        let link = |app: &App| app.bitmap_link(id);
        assert!(app.replace_image_with(id, &square));
        assert_eq!(kind(&app), (Rect::new(10.0, 10.0, 30.0, 30.0), 4));
        assert_eq!(link(&app), Some(square.display().to_string()));
        assert!(app.replace_image_with(id, &wide));
        assert_eq!(kind(&app), (Rect::new(10.0, 15.0, 30.0, 25.0), 8));
        app.undo();
        assert_eq!(kind(&app).1, 4, "one undo step");
        assert!(!app.replace_image_with(id, &dir.join("missing.png")));
        assert_eq!(kind(&app).1, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bitmap of the Windows clipboard or of a drag (#2349), with an
    /// info header, bit field masks and alpha, reads as the picture it
    /// is once it is a BMP file.
    #[test]
    fn a_device_independent_bitmap_reads_as_a_picture() {
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&3u32.to_le_bytes());
        dib.extend_from_slice(&8u32.to_le_bytes());
        dib.extend_from_slice(&[0; 16]);
        for m in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff] {
            dib.extend_from_slice(&m.to_le_bytes());
        }
        // Blue, green, red, unused: a red pixel then a blue one.
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        let bmp = crate::winit_picture_drop::bmp_from_dib(&dib).expect("bmp");
        let img = crate::files::decode_picture(&bmp)
            .expect("decoded")
            .into_rgba8();
        assert_eq!(img.dimensions(), (2, 1));
        assert_eq!(&img.get_pixel(0, 0).0[..3], &[255, 0, 0]);
        assert_eq!(&img.get_pixel(1, 0).0[..3], &[0, 0, 255]);
    }

    /// A picture dragged in from another program (#2349) is imported
    /// like a picture file, but without a name or a link to the file the
    /// drag wrote.
    #[test]
    fn a_picture_dragged_in_from_another_program_has_no_link() {
        if crate::files::WEB {
            return;
        }
        let path = crate::winit_picture_drop::save(&png(3, 2), "png").expect("saved");
        let mut app = App::headless();
        app.import_bitmap(&path);
        let id = *app.selection.first().expect("imported");
        let s = app.doc().find_shape(id).expect("bitmap");
        assert!(matches!(s.kind, ShapeKind::Bitmap { width_px: 3, .. }));
        assert!(s.name.is_none());
        assert!(app.bitmap_link(id).is_none());
        let _ = std::fs::remove_file(path);
    }

    /// File > Import links a picture to its file; with Options > Global >
    /// File Formats > Link imported pictures off it is embedded only, the
    /// link menu items pale (#3089).
    #[test]
    fn imported_pictures_are_linked_unless_the_option_is_off() {
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tracedraw-link3089-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("scan.png");
        std::fs::write(&path, png(4, 3)).expect("png");
        let mut app = App::headless();
        assert!(!app.settings.formats.import_link_pictures, "off by default");
        app.settings.formats.import_link_pictures = true;
        app.import_bitmap(&path);
        let linked = *app.selection.first().expect("imported");
        assert_eq!(app.bitmap_link(linked), Some(path.display().to_string()));
        assert!(app.selected_bitmap_is_linked());
        app.settings.formats.import_link_pictures = false;
        app.import_bitmap(&path);
        let embedded = *app.selection.first().expect("imported");
        assert_ne!(embedded, linked);
        assert!(app.bitmap_link(embedded).is_none());
        assert!(!app.selected_bitmap_is_linked());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A picture file opened (Open With from the file manager, #2600): a
    /// new untitled drawing named after it, the page the picture's size,
    /// the picture on it, nothing to undo or save; a file that cannot be
    /// read opens nothing.
    #[test]
    fn an_opened_picture_becomes_a_new_drawing() {
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tracedraw-openpic-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("Holiday.png");
        std::fs::write(&path, png(96, 48)).expect("png");
        let mut app = App::headless();
        let tabs = app.docs.len();
        app.open_path(path.clone());
        assert_eq!(app.docs.len(), tabs + 1);
        assert_eq!(app.doc().title, "Holiday");
        assert!(app.file.is_none(), "untitled: Save asks where");
        let size = app.page_size();
        // 96 x 48 pixels at 96 dpi: 25.4 x 12.7 mm.
        assert!((size.width - 25.4).abs() < 0.01 && (size.height - 12.7).abs() < 0.01);
        let shapes = &app.doc().pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 1);
        let b = shapes[0].bounds();
        assert!(b.x0.abs() < 1e-6 && b.y0.abs() < 1e-6);
        assert!(!app.engine.is_dirty());
        assert!(app.engine.undo_label().is_none());
        let tabs = app.docs.len();
        std::fs::write(dir.join("broken.png"), b"not a picture").expect("file");
        app.open_path(dir.join("broken.png"));
        assert_eq!(app.docs.len(), tabs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// File > Open offers pictures (#2924): among all the files it reads
    /// and in a filter of their own. Chosen from the start screen, with no
    /// drawing open, a JPG becomes a drawing holding it.
    #[test]
    fn file_open_offers_pictures_and_opens_one_from_the_start_screen() {
        crate::i18n::set_language("en");
        let dialog = App::open_file_dialog();
        let filters = dialog.filters();
        for ext in ["png", "jpg", "jpeg", "tif", "webp"] {
            assert!(
                filters[0].1.iter().any(|e| e == ext),
                "{ext} in {:?}",
                filters[0]
            );
        }
        assert!(filters[0].1.iter().any(|e| e == "cdr"));
        assert!(filters
            .iter()
            .any(|(name, exts)| name == &crate::i18n::tr("file.images")
                && exts.iter().any(|e| e == "png")));
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tracedraw-open2924-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("Logo.JPG");
        let mut jpg = Vec::new();
        image::DynamicImage::new_rgb8(30, 20)
            .write_to(
                &mut std::io::Cursor::new(&mut jpg),
                image::ImageFormat::Jpeg,
            )
            .expect("jpg");
        std::fs::write(&path, jpg).expect("write");
        let mut app = App::headless();
        while app.has_document() {
            app.close_active_document();
        }
        app.show_welcome = true;
        app.open_path(path);
        assert!(app.has_document(), "a drawing opened");
        assert!(!app.show_welcome, "off the start screen");
        assert_eq!(app.doc().title, "Logo");
        let shapes = &app.doc().pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 1);
        assert!(matches!(
            shapes[0].kind,
            ShapeKind::Bitmap {
                width_px: 30,
                height_px: 20,
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A linked bitmap follows its file: a change on disk is read in on
    /// the next check (once a second), as Update from Link does; a file
    /// seen for the first time is only remembered (#284).
    #[test]
    fn a_linked_bitmap_is_read_again_when_its_file_changes() {
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tracedraw-link-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("picture.png");
        std::fs::write(&path, png(2, 2)).expect("png");
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 30.0, 30.0),
                width_px: 2,
                height_px: 2,
                png: png(2, 2).into(),
                fx: None,
            })
            .expect("bitmap");
        app.run(Command::SetObjectData {
            shape: id,
            data: vec![("bitmap.link".into(), path.display().to_string())],
        });
        let width = |app: &App| match &app.doc().find_shape(id).expect("bitmap").kind {
            ShapeKind::Bitmap { width_px, .. } => *width_px,
            _ => 0,
        };
        let t0 = web_time::Instant::now();
        app.watch_linked_bitmaps(None, t0);
        assert_eq!(width(&app), 2, "first sight: remembered, not read");
        // The file changes (its time stamp moved on by two seconds).
        std::fs::write(&path, png(3, 3)).expect("png");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_modified(later))
            .expect("mtime");
        // Within the second: not looked at yet.
        app.watch_linked_bitmaps(None, t0 + std::time::Duration::from_millis(500));
        assert_eq!(width(&app), 2);
        app.watch_linked_bitmaps(None, t0 + std::time::Duration::from_millis(1100));
        assert_eq!(width(&app), 3, "read again");
        // Unchanged since: left alone (no new undo step).
        let depth = app.engine.history_labels().0.len();
        app.watch_linked_bitmaps(None, t0 + std::time::Duration::from_millis(2200));
        assert_eq!(app.engine.history_labels().0.len(), depth);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod corel_tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Color, Fill, Shape, ShapeKind};

    /// A .cdr file of one red rectangle, 30 x 20 mm, as CorelDRAW's copy
    /// data would hold it.
    fn cdr_of_a_rectangle() -> Vec<u8> {
        let mut doc =
            tracedraw_core::Document::new("copy", tracedraw_core::Size::new(100.0, 100.0));
        let layer = doc.pages[0].layers[0].id;
        let id = doc.ids_mut().shape();
        let mut s = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        );
        s.fill = Fill::Solid(Color::rgb8(255, 0, 0));
        doc.layer_mut(layer).expect("layer").shapes.push(s);
        tracedraw_cdr::write::document_to_cdr(&doc)
    }

    #[test]
    fn corel_format_names_and_files_are_told_apart() {
        assert!(is_corel_format_name("CorelDRAW 2024"));
        assert!(is_corel_format_name("Corel Presentation Exchange"));
        assert!(is_corel_format_name("CMX data"));
        assert!(!is_corel_format_name("image/svg+xml"));
        assert!(!is_corel_format_name("Portable Document Format"));
        // A RIFF file is cut to its header's length.
        let mut riff = b"RIFF".to_vec();
        riff.extend(8u32.to_le_bytes());
        riff.extend(b"CMX1abcd");
        riff.extend([0u8; 16]);
        assert_eq!(corel_file(riff).map(|b| b.len()), Some(16));
        assert!(corel_file(b"%PDF-1.7".to_vec()).is_none());
        assert!(corel_file(b"PK\x03\x04rest".to_vec()).is_some());
    }

    #[test]
    fn coreldraw_copy_data_pastes_as_objects() {
        let bytes = cdr_of_a_rectangle();
        let shapes = corel_shapes(&bytes).expect("objects");
        assert_eq!(shapes.len(), 1);
        assert!(corel_shapes(b"<svg/>").is_none());
        let mut app = App::headless();
        assert!(app.paste_vector(&bytes));
        let sel = app.selected_shapes();
        assert_eq!(sel.len(), 1);
        assert!(
            matches!(&sel[0].fill, Fill::Solid(c) if *c != Color::BLACK),
            "{:?}",
            sel[0].fill
        );
        let b = sel[0].bounds();
        assert!(
            (b.width() - 30.0).abs() < 0.1 && (b.height() - 20.0).abs() < 0.1,
            "{b:?}"
        );
    }
}

#[cfg(test)]
mod dib_tests {
    use super::*;

    /// #5552: the bitmap put beside the vector formats on the Windows
    /// clipboard reads as the picture: rows the right way up, colours in
    /// place, the see-through parts white.
    #[test]
    fn the_copied_bitmap_reads_as_the_picture() {
        let mut img = image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(2, 1, image::Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 0, 0, 128]));
        let dib = dib_on_white(&img);
        assert_eq!(dib.len(), 40 + 3 * 2 * 4);
        // As a BMP file: the 14-byte file header, then the DIB.
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&(14u32 + 40).to_le_bytes());
        bmp.extend_from_slice(&dib);
        let back = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
            .expect("a bitmap")
            .to_rgb8();
        assert_eq!(back.dimensions(), (3, 2));
        assert_eq!(back.get_pixel(0, 0).0, [255, 0, 0]);
        assert_eq!(back.get_pixel(2, 1).0, [0, 0, 255]);
        assert_eq!(back.get_pixel(2, 0).0, [255, 255, 255]);
        let half = back.get_pixel(1, 0).0;
        assert!(half.iter().all(|v| (126..=128).contains(v)), "{half:?}");
    }
}
