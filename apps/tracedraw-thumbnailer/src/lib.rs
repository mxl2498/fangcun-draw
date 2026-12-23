//! Thumbnails of `.tdraw` and `.cdr` drawings in the Windows Explorer: a
//! thumbnail provider (`IThumbnailProvider` with `IInitializeWithStream`)
//! the installer registers for the `.tdraw` extension, and for `.cdr`
//! where no other program gives those files thumbnails (#3239). Explorer
//! hands it the file as a stream; it draws the drawing's first page on white paper,
//! with what lies beside it on the desktop (#2357), at the size asked and returns it as a 32-bit bitmap with alpha.
//!
//! The same DLL holds a preview handler (`IPreviewHandler`) for the
//! Explorer's Preview Pane (#4455): every page of the drawing, one under
//! another at the width of the pane, scrolled with the scroll bar, the
//! mouse wheel or the keys.
//!
//! It also holds a property handler (`IPropertyStore`, #5344), registered
//! only when the setup's "Show drawing tags in Explorer" task is ticked:
//! Explorer's Tags, Authors, Subject, Comments, Copyright and Rating
//! columns and Details pane show what File > Document Properties keeps in
//! a `.tdraw` file ([`file_properties`]). Read only.
//!
//! On macOS the same pictures reach Finder and Quick Look (#5501): the
//! app bundle carries a Quick Look thumbnail extension
//! (`packaging/macos/quicklook`) linked with this crate built as a static
//! library, which calls [`quicklook::tracedraw_ql_thumbnail`].
//!
//! The pictures are made by [`thumbnail_rgba`], [`preview_layout`] and
//! [`page_bgra`], which every platform builds and tests; only the COM glue
//! and the pane's window are Windows code.

use tracedraw_core::Document;

/// The class id the installer registers (`packaging/windows/tracedraw.iss`)
/// under `.tdraw\ShellEx\{e357fccd-a995-4576-b01f-234630154e96}`.
pub const CLSID_TEXT: &str = "{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}";

/// The preview handler's class id (Preview Pane, #4455), registered under
/// `.tdraw\ShellEx\{8895b1c6-b41f-4c1c-a562-0d564250836f}`.
pub const PREVIEW_CLSID_TEXT: &str = "{3C9B0727-3F4F-4DFB-9993-68CAF8283667}";

/// The property handler's class id (#5344), registered under
/// `PropertySystem\PropertyHandlers\.tdraw` when the setup task asks.
pub const PROPERTIES_CLSID_TEXT: &str = "{5AD640E7-E716-4FF3-9671-85DC6BF28EA6}";

/// What File > Document Properties keeps in a drawing, as Explorer's
/// columns show it (#5344): the keywords as tags, one per entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileProperties {
    pub keywords: Vec<String>,
    pub author: String,
    pub subject: String,
    pub notes: String,
    pub copyright: String,
    /// Explorer's 1 to 99 scale (1, 25, 50, 75, 99 for one to five
    /// stars); 0 when the drawing has no rating.
    pub rating: u32,
}

impl FileProperties {
    /// The properties of `doc`: the keywords split at semicolons and
    /// commas, each trimmed, empty ones left out.
    pub fn of(doc: &Document) -> Self {
        Self::of_metadata(&doc.metadata)
    }

    /// The properties kept in `md`, as [`FileProperties::of`].
    pub fn of_metadata(md: &tracedraw_core::document::Metadata) -> Self {
        FileProperties {
            keywords: md
                .keywords
                .split([';', ','])
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_string)
                .collect(),
            author: md.author.trim().to_string(),
            subject: md.subject.trim().to_string(),
            notes: md.notes.trim().to_string(),
            copyright: md.copyright.trim().to_string(),
            rating: match md.rating {
                0 => 0,
                1 => 1,
                2 => 25,
                3 => 50,
                4 => 75,
                _ => 99,
            },
        }
    }
}

/// The document properties of the `.tdraw` file in `bytes` (#5344);
/// `None` when it is not one. Never panics on what the file holds.
///
/// Only the file's properties are read, not the drawing: a drawing
/// opened whole lays out its text, which waits for the installed fonts
/// to be read, and the window that asked (a file dialog, the file
/// manager) waited with it (#5959).
pub fn file_properties(bytes: &[u8]) -> Option<FileProperties> {
    std::panic::catch_unwind(|| properties_of_text(&tracedraw_core::document::tdraw_text(bytes).ok()?))
        .ok()
        .flatten()
}

/// [`file_properties`] of a drawing's JSON text.
fn properties_of_text(text: &str) -> Option<FileProperties> {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Head {
        metadata: serde_json::Value,
        pages: Option<serde::de::IgnoredAny>,
    }
    let head: Head = serde_json::from_str(text).ok()?;
    // A drawing has pages; other JSON is not one.
    head.pages?;
    let md = &head.metadata;
    let text_of = |key: &str| md.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut doc_md = tracedraw_core::document::Metadata {
        author: text_of("author"),
        subject: text_of("subject"),
        keywords: text_of("keywords"),
        copyright: text_of("copyright"),
        notes: text_of("notes"),
        ..Default::default()
    };
    doc_md.rating = md
        .get("rating")
        .and_then(|v| v.as_u64())
        .map_or(0, |r| r.min(255) as u8);
    Some(FileProperties::of_metadata(&doc_md))
}

/// How long a file's properties may take to read before the window that
/// asked is answered without them ([`file_properties_within`]).
pub const PROPERTIES_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// [`file_properties`] read on a thread of its own, given up after
/// `wait` (#5959): a file dialog or the file manager asking is never held
/// up by a large drawing. `keep` is dropped when the reading ends.
pub fn file_properties_within<K: Send + 'static>(
    bytes: Vec<u8>,
    wait: std::time::Duration,
    keep: K,
) -> Option<FileProperties> {
    within(wait, keep, move || file_properties(&bytes)).flatten()
}

/// Whether a file's name (as its stream gives it) is on another machine:
/// a `\\server\share` path, also as `\\?\UNC\…`. A drawing there is not
/// read whole for a thumbnail or the Preview Pane while a window waits
/// (#5959): its small picture, or as much as comes in time, is enough.
pub fn is_network_name(name: &str) -> bool {
    let n = name.replace('/', "\\");
    let lower = n.to_ascii_lowercase();
    if lower.starts_with("\\\\?\\unc\\") {
        return true;
    }
    if lower.starts_with("\\\\?\\") || lower.starts_with("\\\\.\\") {
        return false;
    }
    n.starts_with("\\\\")
}

/// How long reading a file's stream may take before giving up, so that a
/// slow network drive never holds the window that asked (#5959).
pub const STREAM_WAIT: std::time::Duration = std::time::Duration::from_millis(3000);

/// Read a stream in pieces with `read` (bytes read into the buffer, 0 at
/// the end) until its end, `stop(read so far)` says enough, more than
/// `max` bytes come, or `wait` has passed: `None` for the last two.
pub fn read_in_time(
    mut read: impl FnMut(&mut [u8]) -> Option<usize>,
    capacity: usize,
    max: u64,
    wait: std::time::Duration,
    mut stop: impl FnMut(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    let started = std::time::Instant::now();
    let mut out = Vec::with_capacity(capacity.min(max as usize));
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n.min(buf.len())]);
        if stop(&out) {
            break;
        }
        if out.len() as u64 > max || started.elapsed() > wait {
            return None;
        }
    }
    Some(out)
}

/// Pixels round and between the pages in the Preview Pane.
pub const PREVIEW_GAP: i32 = 12;
/// The most pages the Preview Pane shows.
pub const PREVIEW_MAX_PAGES: usize = 500;
/// The widest a page is drawn in the Preview Pane, in pixels.
pub const PREVIEW_MAX_WIDTH: i32 = 2400;

/// Where a page sits in the Preview Pane: pixels from the left and from
/// the top of the first page's gap, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The pages of `sizes` (width and height in mm) one under another in a
/// pane `width` pixels wide, the widest filling it but for the gaps and
/// the others to the same scale, centred: each page's place and the
/// height of them all with their gaps.
pub fn preview_layout(sizes: &[(f64, f64)], width: i32) -> (Vec<Slot>, i32) {
    let widest = sizes
        .iter()
        .map(|s| s.0)
        .filter(|w| w.is_finite() && *w > 0.0)
        .fold(0.0, f64::max);
    let room = (width - 2 * PREVIEW_GAP).clamp(16, PREVIEW_MAX_WIDTH);
    let scale = if widest > 0.0 {
        f64::from(room) / widest
    } else {
        0.0
    };
    let mut y = PREVIEW_GAP;
    let mut slots = Vec::with_capacity(sizes.len());
    for &(w, h) in sizes {
        let px = |mm: f64| {
            if mm.is_finite() && mm > 0.0 {
                ((mm * scale).round() as i32).clamp(1, PREVIEW_MAX_WIDTH * 8)
            } else {
                1
            }
        };
        let (pw, ph) = (px(w).min(room), px(h));
        slots.push(Slot {
            x: ((width - pw) / 2).max(0),
            y,
            w: pw,
            h: ph,
        });
        y += ph + PREVIEW_GAP;
    }
    (slots, y)
}

/// The sizes (mm) of the drawing's pages the Preview Pane shows.
pub fn page_sizes(doc: &Document) -> Vec<(f64, f64)> {
    doc.pages
        .iter()
        .take(PREVIEW_MAX_PAGES)
        .map(|p| (p.size.width, p.size.height))
        .collect()
}

/// Page `index` of `doc` on white paper, `width` pixels across: width,
/// height and pixels as blue, green, red and alpha, as the Windows
/// drawing calls take them. `None` when there is no such page.
pub fn page_bgra(doc: &Document, index: usize, width: u32) -> Option<(u32, u32, Vec<u8>)> {
    let page = doc.pages.get(index)?;
    let mm = page.size.width;
    if !(mm.is_finite() && mm > 0.0) || width == 0 {
        return None;
    }
    let width = width.min(PREVIEW_MAX_WIDTH as u32);
    let pm = tracedraw_render::render_page_image(doc, page.id, f64::from(width) * 25.4 / mm)?;
    let mut out = Vec::with_capacity(pm.data().len());
    for px in pm.pixels() {
        // On white: the paper shows through what is see-through.
        let a = u32::from(px.alpha());
        let on_white = |c: u8| (u32::from(c) + 255 - a).min(255) as u8;
        out.extend_from_slice(&[
            on_white(px.blue()),
            on_white(px.green()),
            on_white(px.red()),
            255,
        ]);
    }
    Some((pm.width(), pm.height(), out))
}

/// The drawing in `bytes` for the Preview Pane, as for the thumbnail.
pub fn preview_document(bytes: &[u8]) -> Option<Document> {
    read_drawing(bytes)
}

/// What the Preview Pane's worker has to tell ([`PreviewWork::take`]).
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewNews {
    /// The drawing is read: the sizes (mm) of its pages.
    Read(Vec<(f64, f64)>),
    /// The file is not a drawing that can be read.
    Unreadable,
    /// A page asked with [`PreviewWork::draw`] is drawn (`None` when it
    /// could not be), with the layout it was asked for.
    Page {
        index: usize,
        layout: u32,
        picture: Option<(u32, u32, Vec<u8>)>,
    },
}

/// The Preview Pane's reading and drawing, on a thread of its own
/// (#5735): the file manager waits on the pane's window, so a large
/// drawing read or drawn on the window's thread held the whole file
/// manager up each time the file was saved again. The window asks and
/// goes on; what is made is collected with [`PreviewWork::take`] when
/// the worker tells. Dropping this ends the worker after the page it is
/// drawing.
pub struct PreviewWork {
    jobs: std::sync::mpsc::Sender<(usize, u32, u32)>,
    news: std::sync::Arc<std::sync::Mutex<Vec<PreviewNews>>>,
    /// The layout pages are wanted for; 0 once nobody wants any.
    layout: std::sync::Arc<std::sync::atomic::AtomicU32>,
    read: std::sync::mpsc::Receiver<bool>,
}

impl PreviewWork {
    /// Start reading the drawing in `bytes`. `tell` is called on the
    /// worker's thread each time there is news; `keep` is dropped when
    /// the worker ends. `None` when no thread could be made.
    pub fn start<K: Send + 'static>(
        bytes: Vec<u8>,
        keep: K,
        tell: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        Self::start_with(bytes, keep, tell, preview_document)
    }

    fn start_with<K: Send + 'static>(
        bytes: Vec<u8>,
        keep: K,
        tell: impl Fn() + Send + 'static,
        read: impl FnOnce(&[u8]) -> Option<Document> + Send + 'static,
    ) -> Option<Self> {
        use std::sync::atomic::Ordering;
        let (jobs, asked) = std::sync::mpsc::channel::<(usize, u32, u32)>();
        let (first, read_done) = std::sync::mpsc::channel();
        let news = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let layout = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(1));
        let (out, wanted) = (news.clone(), layout.clone());
        std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || {
                let _keep = keep;
                let say = |n: PreviewNews| {
                    out.lock().unwrap_or_else(|e| e.into_inner()).push(n);
                    if wanted.load(Ordering::SeqCst) != 0 {
                        tell();
                    }
                };
                let doc = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&bytes)))
                    .ok()
                    .flatten();
                // The file's bytes are not needed once the drawing is read.
                drop(bytes);
                let _ = first.send(doc.is_some());
                let Some(doc) = doc else {
                    say(PreviewNews::Unreadable);
                    return;
                };
                say(PreviewNews::Read(page_sizes(&doc)));
                for (index, width, layout) in asked {
                    // Asked for a width the pane no longer has, or by a
                    // pane that is gone: not drawn.
                    if wanted.load(Ordering::SeqCst) != layout {
                        continue;
                    }
                    let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        page_bgra(&doc, index, width)
                    }))
                    .ok()
                    .flatten();
                    say(PreviewNews::Page {
                        index,
                        layout,
                        picture,
                    });
                }
            })
            .ok()?;
        Some(PreviewWork {
            jobs,
            news,
            layout,
            read: read_done,
        })
    }

    /// Whether the drawing could be read, when that is known within
    /// `wait`; `None` while it is still being read.
    pub fn read_within(&self, wait: std::time::Duration) -> Option<bool> {
        self.read.recv_timeout(wait).ok()
    }

    /// Pages are wanted for layout `layout` (not 0) from now: those asked
    /// for another and not yet begun are not drawn.
    pub fn lay_out(&self, layout: u32) {
        self.layout
            .store(layout.max(1), std::sync::atomic::Ordering::SeqCst);
    }

    /// Ask for page `index`, `width` pixels across, for layout `layout`.
    /// Comes back at once; the picture is told of later.
    pub fn draw(&self, index: usize, width: u32, layout: u32) {
        let _ = self.jobs.send((index, width, layout));
    }

    /// What was made since the last call, oldest first.
    pub fn take(&self) -> Vec<PreviewNews> {
        std::mem::take(&mut *self.news.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for PreviewWork {
    fn drop(&mut self) {
        self.layout.store(0, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The first page of the drawing in `bytes` (a `.tdraw` file), with what
/// lies beside it on the desktop (#2357), drawn with its long side `size` pixels on white paper: width, height and RGBA
/// pixels (straight, not premultiplied). `None` when the file cannot be
/// read or has no page; never panics on what the file holds.
pub fn thumbnail_rgba(bytes: &[u8], size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let size = size.clamp(16, 2048);
    // The small picture a saved drawing carries at its start (#1740): a
    // drawing of hundreds of megabytes is not taken apart for it, and its
    // first bytes are enough.
    let stored = tracedraw_core::file_preview::stored_picture(bytes);
    if let Some(picture) = stored.as_ref().filter(|(w, h, _)| size <= *w.max(h)) {
        return Some(tracedraw_core::file_preview::fitted(picture, size));
    }
    drawn_rgba(bytes, size).or(stored)
}

/// How long a thumbnail may take to draw before the picture the file
/// carries is given instead ([`thumbnail_rgba_within`]).
pub const DRAW_WAIT: std::time::Duration = std::time::Duration::from_millis(2500);

/// [`thumbnail_rgba`] that answers within `wait` (#5716): the drawing is
/// read and drawn on a thread of its own, and when that takes longer
/// (a very large `.cdr`, or the first drawing with text in a process
/// that has yet to read thousands of installed fonts), the small picture
/// the file itself carries is given, or nothing, so the file manager
/// that asked is never held up. The thread goes on to its end unseen;
/// `keep` is dropped when it ends.
pub fn thumbnail_rgba_within<K: Send + 'static>(
    bytes: std::sync::Arc<Vec<u8>>,
    size: u32,
    wait: std::time::Duration,
    keep: K,
) -> Option<(u32, u32, Vec<u8>)> {
    let size = size.clamp(16, 2048);
    let stored = tracedraw_core::file_preview::stored_picture(&bytes);
    if let Some(picture) = stored.as_ref().filter(|(w, h, _)| size <= *w.max(h)) {
        return Some(tracedraw_core::file_preview::fitted(picture, size));
    }
    let drawn = {
        let bytes = bytes.clone();
        within(wait, keep, move || drawn_rgba(&bytes, size))
    };
    match drawn {
        Some(drawn) => drawn.or(stored),
        None => stored
            .or_else(|| tracedraw_cdr::carried_preview(&bytes))
            .map(|p| tracedraw_core::file_preview::fitted(&p, size)),
    }
}

/// What `work` gives, run on a thread of its own, when it comes within
/// `wait`; `None` when it takes longer (it then runs on to its end
/// unseen), and when no thread could be made for it. A panic in it
/// counts as nothing made. `keep` is dropped when the work ends.
pub fn within<T: Send + 'static, K: Send + 'static>(
    wait: std::time::Duration,
    keep: K,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<Option<T>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("thumbnail".into())
        .spawn(move || {
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .ok()
                .flatten();
            let _ = tx.send(made);
            drop(keep);
        });
    if spawned.is_err() {
        return None;
    }
    rx.recv_timeout(wait).ok()
}

/// [`thumbnail_rgba`] drawn from the drawing itself.
fn drawn_rgba(bytes: &[u8], size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let doc = read_drawing(bytes)?;
    let page = doc.pages.first()?;
    let pm = tracedraw_render::render_whole_page_image(&doc, page.id, f64::from(size))?;
    let mut rgba = Vec::with_capacity(pm.data().len());
    for px in pm.pixels() {
        let c = px.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some((pm.width(), pm.height(), rgba))
}

/// Files past this size are not read whole for a thumbnail (Explorer
/// shows the icon, unless the file carries its small picture).
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Files up to this size are read whole even when they carry a small
/// picture, so a thumbnail larger than it can be drawn from the drawing.
pub const WHOLE_UP_TO: u64 = 16 * 1024 * 1024;

/// Whether the start of a file of `size` bytes (`head`, its first
/// `PREVIEW_HEAD_BYTES` or all of it) is all a thumbnail reads of it
/// (#1740): a large drawing that carries its small picture, and any file
/// too large to read whole, whose thumbnail is that picture or none.
pub fn start_is_enough(size: u64, head: &[u8]) -> bool {
    size > MAX_BYTES
        || size > WHOLE_UP_TO && tracedraw_core::document::tdraw_preview(head).is_some()
}

/// The drawing in `bytes`: a `.tdraw` file, packed (gzip) or plain JSON
/// as every version saved it (#2849), or a `.cdr` (or CMX) file, the RIFF
/// or zip container of any version the reader takes (#3239).
fn read_drawing(bytes: &[u8]) -> Option<Document> {
    if bytes.starts_with(b"RIFF") || bytes.starts_with(b"PK") || bytes.starts_with(b"WL") {
        return tracedraw_cdr::open_bytes(bytes, "")
            .ok()
            .map(|(doc, _)| doc);
    }
    Document::from_tdraw_bytes(bytes).ok()
}

#[cfg(windows)]
mod com {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Once;
    use windows::core::{implement, Interface, Ref, BOOL, GUID, HRESULT};
    use windows::Win32::Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, S_FALSE, S_OK,
    };
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::Win32::Graphics::Gdi::{
        CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::System::Com::{
        CoTaskMemFree, IClassFactory, IClassFactory_Impl, IStream, STATFLAG_DEFAULT, STATFLAG_NONAME,
        STATSTG,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IInitializeWithStream, IInitializeWithStream_Impl,
    };
    use windows::Win32::UI::Shell::{
        IThumbnailProvider, IThumbnailProvider_Impl, WTSAT_ARGB, WTS_ALPHATYPE,
    };

    /// The provider's class id, the same as [`super::CLSID_TEXT`].
    const CLSID: GUID = GUID::from_u128(0x6B1E5D3A_2F41_4C8E_9B7A_1D2C3E4F5A60);
    /// The preview handler's, the same as [`super::PREVIEW_CLSID_TEXT`].
    const PREVIEW_CLSID: GUID = GUID::from_u128(0x3C9B0727_3F4F_4DFB_9993_68CAF8283667);
    /// The property handler's, the same as [`super::PROPERTIES_CLSID_TEXT`].
    const PROPERTIES_CLSID: GUID = GUID::from_u128(0x5AD640E7_E716_4FF3_9671_85DC6BF28EA6);

    /// Objects alive, for `DllCanUnloadNow`.
    pub(crate) static LIVE: AtomicI32 = AtomicI32::new(0);
    pub(crate) static FONTS: Once = Once::new();

    use super::MAX_BYTES;

    #[implement(IThumbnailProvider, IInitializeWithStream)]
    struct Provider {
        data: RefCell<Option<std::sync::Arc<Vec<u8>>>>,
    }

    impl Provider {
        fn new() -> Self {
            LIVE.fetch_add(1, Ordering::SeqCst);
            // The installed fonts are read off this thread from now, so
            // that the first drawing with text finds them read or nearly
            // so (#5716: thousands of fonts take a while).
            tracedraw_text::load_in_background();
            Provider {
                data: RefCell::new(None),
            }
        }
    }

    /// Counted as a live object while a thumbnail is still being drawn
    /// after its answer was given, so the library is not unloaded under
    /// the thread.
    pub(crate) struct Busy;

    impl Busy {
        pub(crate) fn new() -> Self {
            LIVE.fetch_add(1, Ordering::SeqCst);
            Busy
        }
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Drop for Provider {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl IInitializeWithStream_Impl for Provider_Impl {
        fn Initialize(
            &self,
            pstream: Ref<'_, IStream>,
            _grfmode: u32,
        ) -> windows::core::Result<()> {
            *self.data.borrow_mut() =
                Some(std::sync::Arc::new(read_for_thumbnail(pstream.ok()?)?));
            Ok(())
        }
    }

    /// The file Explorer hands over as a stream, as far as its thumbnail
    /// needs it: all of it, or its start alone
    /// ([`super::start_is_enough`]).
    fn read_for_thumbnail(stream: &IStream) -> windows::core::Result<Vec<u8>> {
        let size = stream_size(stream)?;
        let head = tracedraw_core::document::PREVIEW_HEAD_BYTES;
        // On another machine the start alone is read (#5959): the small
        // picture a drawing carries is its thumbnail there.
        let remote = on_network(stream);
        let mut judged = false;
        // A stream slower than the wait gives what came of it: the small
        // picture at a drawing's start is still its thumbnail.
        let started = std::time::Instant::now();
        let soon = super::STREAM_WAIT.saturating_sub(std::time::Duration::from_millis(250));
        read_stream_until(stream, size, |out| {
            if started.elapsed() > soon {
                return true;
            }
            if judged || out.len() < head {
                return false;
            }
            judged = true;
            remote || super::start_is_enough(size, out)
        })
    }

    /// The stream's size in bytes.
    fn stream_size(stream: &IStream) -> windows::core::Result<u64> {
        let mut stat = STATSTG::default();
        unsafe { stream.Stat(&mut stat, STATFLAG_NONAME)? };
        Ok(stat.cbSize)
    }

    /// GetDriveTypeW's answer for a drive on another machine.
    const DRIVE_REMOTE: u32 = 4;

    /// Whether the stream's file is on another machine: a network path,
    /// or a drive letter mapped to one ([`super::is_network_name`]).
    pub(crate) fn on_network(stream: &IStream) -> bool {
        let mut stat = STATSTG::default();
        if unsafe { stream.Stat(&mut stat, STATFLAG_DEFAULT) }.is_err() || stat.pwcsName.is_null()
        {
            return false;
        }
        let name = unsafe { stat.pwcsName.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(stat.pwcsName.0 as *const c_void)) };
        if super::is_network_name(&name) {
            return true;
        }
        let bytes = name.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            let root: Vec<u16> = format!("{}:\\", bytes[0] as char)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            return unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) } == DRIVE_REMOTE;
        }
        false
    }

    /// The stream read until its end or until `stop` says enough, given
    /// up after [`super::STREAM_WAIT`] so that a slow network drive does
    /// not hold the window that asked (#5959).
    fn read_stream_until(
        stream: &IStream,
        size: u64,
        stop: impl FnMut(&[u8]) -> bool,
    ) -> windows::core::Result<Vec<u8>> {
        let mut failed = None;
        let read = |buf: &mut [u8]| {
            let mut n = 0u32;
            let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut n)) };
            if hr.is_err() {
                failed = Some(hr);
                return None;
            }
            Some(n as usize)
        };
        let out = super::read_in_time(read, size as usize, MAX_BYTES, super::STREAM_WAIT, stop);
        if let Some(hr) = failed {
            return Err(hr.into());
        }
        out.ok_or(windows::core::Error::from(E_FAIL))
    }

    /// The whole file Explorer hands over as a stream, within
    /// [`super::STREAM_WAIT`].
    pub(crate) fn read_stream(stream: &IStream) -> windows::core::Result<Vec<u8>> {
        let size = stream_size(stream)?;
        if size > MAX_BYTES {
            return Err(E_FAIL.into());
        }
        read_stream_until(stream, size, |_| false)
    }

    impl IThumbnailProvider_Impl for Provider_Impl {
        fn GetThumbnail(
            &self,
            cx: u32,
            phbmp: *mut HBITMAP,
            pdwalpha: *mut WTS_ALPHATYPE,
        ) -> windows::core::Result<()> {
            if phbmp.is_null() || pdwalpha.is_null() {
                return Err(E_POINTER.into());
            }
            FONTS.call_once(tracedraw_text::install);
            let bytes = self
                .data
                .borrow()
                .clone()
                .ok_or(windows::core::Error::from(E_FAIL))?;
            // Explorer is answered within a moment whatever the file
            // (#5716); the library stays loaded while a drawing that
            // took longer is still being made.
            let (w, h, rgba) = std::panic::catch_unwind(|| {
                super::thumbnail_rgba_within(bytes, cx, super::DRAW_WAIT, Busy::new())
            })
            .ok()
            .flatten()
            .ok_or(windows::core::Error::from(E_FAIL))?;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    // Negative: rows top-down, as the pixels are.
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let hbmp =
                unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
            if bits.is_null() {
                return Err(E_FAIL.into());
            }
            // BGRA, premultiplied, as WTSAT_ARGB asks.
            let dst = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len()) };
            for (d, s) in dst.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                let a = u32::from(s[3]);
                let pm = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
                d[0] = pm(s[2]);
                d[1] = pm(s[1]);
                d[2] = pm(s[0]);
                d[3] = s[3];
            }
            unsafe {
                *phbmp = hbmp;
                *pdwalpha = WTSAT_ARGB;
            }
            Ok(())
        }
    }

    /// What a factory makes.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Made {
        Thumbnails,
        Preview,
        Properties,
    }

    #[implement(IClassFactory)]
    struct Factory {
        made: Made,
    }

    impl IClassFactory_Impl for Factory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Ref<'_, windows::core::IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut c_void,
        ) -> windows::core::Result<()> {
            if ppvobject.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *ppvobject = std::ptr::null_mut() };
            if !punkouter.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let unknown: windows::core::IUnknown = match self.made {
                Made::Preview => super::pane::Previewer::new().into(),
                Made::Properties => super::props::Properties::new().into(),
                Made::Thumbnails => Provider::new().into(),
            };
            unsafe { unknown.query(&*riid, ppvobject).ok() }
        }

        fn LockServer(&self, _flock: BOOL) -> windows::core::Result<()> {
            Ok(())
        }
    }

    /// # Safety
    /// Called by COM with valid pointers.
    #[no_mangle]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_POINTER;
        }
        *ppv = std::ptr::null_mut();
        let made = if *rclsid == PREVIEW_CLSID {
            Made::Preview
        } else if *rclsid == PROPERTIES_CLSID {
            Made::Properties
        } else if *rclsid == CLSID {
            Made::Thumbnails
        } else {
            return CLASS_E_CLASSNOTAVAILABLE;
        };
        let factory: IClassFactory = Factory { made }.into();
        factory.query(&*riid, ppv)
    }

    #[no_mangle]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        if LIVE.load(Ordering::SeqCst) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    }

    #[allow(dead_code)]
    fn _assert_interfaces() {
        let _ = IThumbnailProvider::IID;
        let _ = IInitializeWithStream::IID;
    }
}

#[cfg(windows)]
mod pane;

/// The C entry points of the macOS Quick Look thumbnail extension
/// (#5501, `packaging/macos/quicklook/ThumbnailProvider.swift`). Built on
/// every platform so the tests reach them; only the macOS bundle links
/// them.
pub mod quicklook {
    /// The first page of the drawing in `bytes[..len]` with its long side
    /// `size` pixels, as straight RGBA rows; its width and height go to
    /// `width` and `height`. Null when the file cannot be drawn. The
    /// pixels are freed with [`tracedraw_ql_free`] and `width * height *
    /// 4` long.
    ///
    /// # Safety
    /// `bytes` points at `len` readable bytes (or is null), and `width`
    /// and `height` are null or writable.
    #[no_mangle]
    pub unsafe extern "C" fn tracedraw_ql_thumbnail(
        bytes: *const u8,
        len: usize,
        size: u32,
        width: *mut u32,
        height: *mut u32,
    ) -> *mut u8 {
        if bytes.is_null() || len == 0 || width.is_null() || height.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller hands `len` readable bytes.
        let data = unsafe { std::slice::from_raw_parts(bytes, len) };
        let drawn = std::panic::catch_unwind(|| super::thumbnail_rgba(data, size));
        let Ok(Some((w, h, rgba))) = drawn else {
            return std::ptr::null_mut();
        };
        // SAFETY: checked non-null above; the caller gives writable places.
        unsafe {
            *width = w;
            *height = h;
        }
        Box::into_raw(rgba.into_boxed_slice()) as *mut u8
    }

    /// Free pixels from [`tracedraw_ql_thumbnail`].
    ///
    /// # Safety
    /// `pixels` came from [`tracedraw_ql_thumbnail`] with that `width`
    /// and `height`, and is freed once.
    #[no_mangle]
    pub unsafe extern "C" fn tracedraw_ql_free(pixels: *mut u8, width: u32, height: u32) {
        if pixels.is_null() {
            return;
        }
        let len = width as usize * height as usize * 4;
        // SAFETY: the box was made from a slice of this length.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pixels, len)) });
    }
}

#[cfg(windows)]
mod props;

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample drawing gives a picture with its long side as asked,
    /// white where the page is empty; anything else gives none.
    #[test]
    fn the_first_page_is_drawn_at_the_size_asked() {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
            .expect("sample");
        let (w, h, rgba) = thumbnail_rgba(&bytes, 256).expect("drawn");
        assert_eq!(w.max(h), 256);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert_eq!(&rgba[..4], &[255, 255, 255, 255]);
        assert!(thumbnail_rgba(b"not a drawing", 256).is_none());
        assert!(thumbnail_rgba(&[0xff, 0xfe, 0x00], 256).is_none());
    }

    /// #1740: a drawing saved with its small picture gets that picture,
    /// from the first bytes of the file alone and made smaller when a
    /// smaller one is asked; a larger one is drawn from the drawing, and
    /// when the drawing cannot be read the small picture still shows.
    #[test]
    fn a_saved_drawings_own_small_picture_is_its_thumbnail() {
        use tracedraw_core::document::{PREVIEW_HEAD_BYTES, TDRAW_FORMAT_VERSION};
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
            .expect("sample");
        let doc = tracedraw_core::Document::from_tdraw_bytes(&bytes).expect("reads");
        // A picture no drawing of the sample gives: 64 by 32, red on the
        // left half and blue on the right.
        let mut px = Vec::with_capacity(64 * 32 * 4);
        for i in 0..64 * 32 {
            px.extend_from_slice(if i % 64 < 32 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
        let png = tracedraw_core::bitmap_warp::encode_rgba(64, 32, &px).expect("png");
        let mut file = Vec::new();
        doc.write_tdraw_version_with_preview(&mut file, TDRAW_FORMAT_VERSION, Some(&png))
            .expect("write");
        assert_eq!(tracedraw_core::file_preview::stored_picture(&file).map(|(w, h, _)| (w, h)), Some((64, 32)));
        let (w, h, rgba) = thumbnail_rgba(&file, 64).expect("stored");
        assert_eq!((w, h), (64, 32));
        assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[rgba.len() - 4..], &[0, 0, 255, 255]);
        // Smaller: averaged down.
        let (w, h, rgba) = thumbnail_rgba(&file, 32).expect("smaller");
        assert_eq!((w, h), (32, 16));
        assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[rgba.len() - 4..], &[0, 0, 255, 255]);
        // The start of the file alone, as a file too large to read gives.
        let head = &file[..PREVIEW_HEAD_BYTES.min(file.len() - 1)];
        assert_eq!(thumbnail_rgba(head, 64).map(|(w, h, _)| (w, h)), Some((64, 32)));
        // Larger than the picture kept: drawn from the drawing, and from
        // the picture when the drawing is not all there.
        let (w, h, rgba) = thumbnail_rgba(&file, 256).expect("drawn");
        assert_eq!(w.max(h), 256);
        assert_eq!(&rgba[..4], &[255, 255, 255, 255]);
        assert_eq!(thumbnail_rgba(head, 256).map(|(w, h, _)| (w, h)), Some((64, 32)));
        // A large file with its picture, and any file past the limit, is
        // read at its start only.
        assert!(!start_is_enough(file.len() as u64, head));
        assert!(start_is_enough(WHOLE_UP_TO + 1, head));
        assert!(!start_is_enough(WHOLE_UP_TO + 1, &bytes));
        assert!(start_is_enough(MAX_BYTES + 1, &bytes));
        // A file without one is drawn as before.
        assert!(tracedraw_core::file_preview::stored_picture(&bytes).is_none());
    }

    /// #5501: the Quick Look entry points hand the same picture over and
    /// take nothing for a file that is not a drawing.
    #[test]
    fn quick_look_gets_the_first_page_through_the_c_entry() {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
            .expect("sample");
        let (mut w, mut h) = (0u32, 0u32);
        // SAFETY: valid buffer and places.
        let px = unsafe {
            quicklook::tracedraw_ql_thumbnail(bytes.as_ptr(), bytes.len(), 128, &mut w, &mut h)
        };
        assert!(!px.is_null());
        assert_eq!(w.max(h), 128);
        // SAFETY: the pixels just made, freed once.
        unsafe { quicklook::tracedraw_ql_free(px, w, h) };
        let junk = b"junk";
        // SAFETY: valid buffer and places.
        let none = unsafe {
            quicklook::tracedraw_ql_thumbnail(junk.as_ptr(), junk.len(), 128, &mut w, &mut h)
        };
        assert!(none.is_null());
        // SAFETY: null pointers are refused.
        let none = unsafe {
            quicklook::tracedraw_ql_thumbnail(std::ptr::null(), 0, 128, &mut w, &mut h)
        };
        assert!(none.is_null());
    }

    /// A `.cdr` file gets its first page drawn too; a broken one never
    /// panics (#3239).
    #[test]
    fn a_cdr_file_gets_its_first_page_drawn() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/cdr/tests/fixtures/gaussian-blur.cdr"),
        )
        .expect("fixture");
        let (w, h, rgba) = thumbnail_rgba(&bytes, 128).expect("a picture");
        assert_eq!(w.max(h), 128, "{w}x{h}");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // Cut short or not a drawing at all: no panic, whatever comes.
        let _ = thumbnail_rgba(&bytes[..bytes.len() / 3], 128);
        let _ = thumbnail_rgba(b"RIFF\0\0\0\0junk", 128);
        assert!(thumbnail_rgba(b"PK\x03\x04", 128).is_none());
    }

    /// #5716: a thumbnail that takes long to draw does not hold up who
    /// asked. The picture the file carries is given instead, and a
    /// drawing that comes in time is given as before.
    #[test]
    fn a_slow_thumbnail_gives_way_to_the_picture_the_file_carries() {
        use std::time::{Duration, Instant};
        // In time: what was made. Too slow: nothing, at the wait's end.
        assert_eq!(within(Duration::from_secs(5), (), || Some(7)), Some(Some(7)));
        assert_eq!(within(Duration::from_secs(5), (), || None::<u8>), Some(None));
        let start = Instant::now();
        let slow = within(Duration::from_millis(50), (), || {
            std::thread::sleep(Duration::from_secs(2));
            Some(7)
        });
        assert_eq!(slow, None);
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        // A panic is nothing made, not a wait to the end.
        let start = Instant::now();
        let none: Option<Option<u8>> = within(Duration::from_secs(5), (), || panic!("no"));
        assert_eq!(none, Some(None));
        assert!(start.elapsed() < Duration::from_secs(2));
        // What is kept goes when the work ends, not when the wait does.
        let kept = std::sync::Arc::new(());
        let _ = within(Duration::from_millis(20), kept.clone(), || {
            std::thread::sleep(Duration::from_millis(300));
            Some(1)
        });
        assert_eq!(std::sync::Arc::strong_count(&kept), 2);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(std::sync::Arc::strong_count(&kept), 1);

        // A `.cdr` saved with its previews: with no time to draw, the
        // carried picture; with time, the drawing at the size asked.
        let doc = tracedraw_core::Document::from_tdraw_bytes(
            &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
                .expect("sample"),
        )
        .expect("drawing");
        let mut pm = tiny_skia::Pixmap::new(96, 64).expect("pixmap");
        pm.fill(tiny_skia::Color::from_rgba8(200, 40, 40, 255));
        let png = tracedraw_cdr::write::Png {
            data: pm.encode_png().expect("png"),
            width: 96,
            height: 64,
        };
        let previews = tracedraw_cdr::write::Previews {
            thumbnail: Some(png.clone()),
            pages: vec![png],
            ..Default::default()
        };
        for version in [12u16, 20] {
            let cdr = std::sync::Arc::new(tracedraw_cdr::write::document_to_cdr_version_with(
                &doc, version, &previews,
            ));
            let (w, h, rgba) = thumbnail_rgba_within(cdr.clone(), 512, Duration::ZERO, ())
                .expect("the carried picture");
            assert!(w.max(h) <= 128, "{version}: {w}x{h}");
            assert_eq!(rgba.len(), (w * h * 4) as usize);
            let red = rgba.chunks_exact(4).filter(|p| p[0] > 150 && p[1] < 90).count();
            assert!(red * 4 > rgba.len() / 4, "{version}: {red} red pixels");
            let (w, h, _) = thumbnail_rgba_within(cdr, 512, Duration::from_secs(120), ())
                .expect("the drawing");
            assert_eq!(w.max(h), 512, "{version}");
        }
        // A file that carries none and is not drawn in time: nothing.
        let fixture = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/cdr/tests/fixtures/gaussian-blur.cdr"),
        )
        .expect("fixture");
        assert!(tracedraw_cdr::carried_preview(&fixture).is_none());
        assert!(tracedraw_cdr::carried_preview(b"RIFF\0\0\0\0junk").is_none());
        assert!(tracedraw_cdr::carried_preview(b"PK\x03\x04").is_none());
    }

    /// #4455: the Preview Pane lays the pages out one under another, the
    /// widest filling the pane but for the gaps, the others to its scale
    /// and centred, and draws each on white at the width asked.
    #[test]
    fn the_preview_pane_shows_every_page_one_under_another() {
        let (slots, total) = preview_layout(&[(200.0, 100.0), (100.0, 100.0)], 224);
        assert_eq!(
            slots[0],
            Slot {
                x: 12,
                y: 12,
                w: 200,
                h: 100
            }
        );
        assert_eq!(
            slots[1],
            Slot {
                x: 62,
                y: 124,
                w: 100,
                h: 100
            }
        );
        assert_eq!(total, 236);
        // No page, or a pane too narrow: never a panic or a nonsense size.
        assert_eq!(preview_layout(&[], 300), (Vec::new(), PREVIEW_GAP));
        let (s, _) = preview_layout(&[(210.0, 297.0), (f64::NAN, 0.0)], 0);
        assert!(s.iter().all(|s| s.w >= 1 && s.h >= 1), "{s:?}");

        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
            .expect("sample");
        let doc = preview_document(&bytes).expect("read");
        let sizes = page_sizes(&doc);
        assert_eq!(sizes.len(), doc.pages.len().min(PREVIEW_MAX_PAGES));
        let (w, h, px) = page_bgra(&doc, 0, 300).expect("drawn");
        assert_eq!(w, 300);
        let want_h = (300.0 * sizes[0].1 / sizes[0].0).round() as u32;
        assert!(h.abs_diff(want_h) <= 1, "{h} vs {want_h}");
        assert_eq!(px.len(), (w * h * 4) as usize);
        // Opaque everywhere, white where the page is empty.
        assert!(px.chunks_exact(4).all(|p| p[3] == 255));
        assert_eq!(&px[..4], &[255, 255, 255, 255]);
        assert!(page_bgra(&doc, doc.pages.len(), 300).is_none());
        assert!(preview_document(b"not a drawing").is_none());
    }

    /// #5735: the Preview Pane's drawing is read and drawn off the
    /// thread that asks, which is never held up: a slow file is not
    /// waited for, pages come later with the layout they were asked for,
    /// those of a layout the pane left are not drawn, and the worker ends
    /// with the pane.
    #[test]
    fn the_preview_pane_reads_and_draws_off_the_thread_that_asks() {
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};
        let long = Duration::from_secs(120);
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample.tdraw"))
            .expect("sample");
        let want = page_sizes(&preview_document(&bytes).expect("read"));

        // A drawing that takes long to read: started and asked about in
        // no time, and told of once it is read.
        let (tx, told) = channel();
        let kept = std::sync::Arc::new(());
        let start = Instant::now();
        let work = PreviewWork::start_with(
            bytes.clone(),
            kept.clone(),
            move || {
                let _ = tx.send(());
            },
            |b| {
                std::thread::sleep(Duration::from_millis(1500));
                preview_document(b)
            },
        )
        .expect("a worker");
        assert_eq!(work.read_within(Duration::from_millis(50)), None);
        work.draw(0, 300, 1);
        assert!(work.take().is_empty());
        assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
        told.recv_timeout(long).expect("told of the reading");
        assert_eq!(work.read_within(long), Some(true));
        assert_eq!(work.take(), vec![PreviewNews::Read(want.clone())]);
        told.recv_timeout(long).expect("told of the page");
        match work.take().as_slice() {
            [PreviewNews::Page {
                index: 0,
                layout: 1,
                picture: Some((w, h, px)),
            }] => {
                assert_eq!(*w, 300);
                assert_eq!(px.len(), (w * h * 4) as usize);
                assert_eq!(&px[..4], &[255, 255, 255, 255]);
            }
            other => panic!("{other:?}"),
        }
        // A page of a layout the pane has left is not drawn; one of the
        // layout it has now is, and a page that is not there gives none.
        work.lay_out(2);
        work.draw(0, 300, 1);
        work.draw(0, 200, 2);
        work.draw(want.len(), 200, 2);
        told.recv_timeout(long).expect("told");
        told.recv_timeout(long).expect("told");
        let news = work.take();
        assert_eq!(news.len(), 2, "{news:?}");
        assert!(matches!(
            &news[0],
            PreviewNews::Page { index: 0, layout: 2, picture: Some((200, _, _)) }
        ));
        assert_eq!(
            news[1],
            PreviewNews::Page {
                index: want.len(),
                layout: 2,
                picture: None
            }
        );
        // The worker ends with the pane, and what it kept goes with it.
        assert_eq!(std::sync::Arc::strong_count(&kept), 2);
        drop(work);
        let end = Instant::now();
        while std::sync::Arc::strong_count(&kept) > 1 && end.elapsed() < long {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::sync::Arc::strong_count(&kept), 1);
        assert!(told.try_recv().is_err());

        // Not a drawing: known at once, and told.
        let (tx, told) = channel();
        let work = PreviewWork::start(b"not a drawing".to_vec(), (), move || {
            let _ = tx.send(());
        })
        .expect("a worker");
        assert_eq!(work.read_within(long), Some(false));
        told.recv_timeout(long).expect("told");
        assert_eq!(work.take(), vec![PreviewNews::Unreadable]);
    }

    /// #4455: the setup and the Store package register the preview handler
    /// where Explorer looks for the Preview Pane's handler of `.tdraw`
    /// (and, in the fallback key alone, `.cdr`), run in the preview host.
    #[test]
    fn the_setup_and_the_store_package_register_the_preview_handler() {
        const PREVIEW_IID: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";
        let iss = repo_file("packaging/windows/tracedraw.iss");
        let clsid = PREVIEW_CLSID_TEXT.replacen('{', "{{", 1);
        let iid = PREVIEW_IID.replacen('{', "{{", 1);
        let lines: Vec<&str> = iss.lines().map(str::trim).collect();
        let has = |want: &[&str]| lines.iter().any(|l| want.iter().all(|w| l.contains(w)));
        let class = format!("Software\\Classes\\CLSID\\{clsid}");
        assert!(has(&[
            &format!("Subkey: \"{class}\\InprocServer32\""),
            "ValueData: \"{app}\\tracedraw_thumbnailer.dll\""
        ]));
        assert!(has(&[
            &format!("Subkey: \"{class}\""),
            "ValueName: \"AppID\"",
            "ValueData: \"{{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}\""
        ]));
        assert!(has(&[
            "Subkey: \"Software\\Microsoft\\Windows\\CurrentVersion\\PreviewHandlers\"",
            &format!("ValueName: \"{clsid}\""),
            "uninsdeletevalue"
        ]));
        for owner in [
            "Software\\Classes\\.tdraw",
            "Software\\Classes\\TraceDraw.Document",
            "Software\\Classes\\SystemFileAssociations\\.tdraw",
            "Software\\Classes\\SystemFileAssociations\\.cdr",
        ] {
            assert!(
                has(&[
                    &format!("Subkey: \"{owner}\\ShellEx\\{iid}\""),
                    &format!("ValueData: \"{clsid}\""),
                    "uninsdeletekey"
                ]),
                "{owner} names the preview handler"
            );
        }
        // Inno Setup writes a literal brace as "{{": a lone one would be
        // read as one of its constants.
        for l in lines.iter().filter(|l| l.contains("3C9B0727")) {
            assert!(!l.contains("\"{3C9B0727"), "{l}");
        }
        let src = repo_file("apps/tracedraw-thumbnailer/src/lib.rs");
        let hex = PREVIEW_CLSID_TEXT
            .trim_matches(['{', '}'])
            .replace('-', "_");
        assert!(src.contains(&format!("GUID::from_u128(0x{hex})")), "{hex}");

        let manifest = repo_file("packaging/windows/msix/AppxManifest.xml");
        let bare = PREVIEW_CLSID_TEXT.trim_matches(['{', '}']);
        let tdraw = manifest
            .split("<uap:FileTypeAssociation Name=\"tdraw\">")
            .nth(1)
            .and_then(|s| s.split("</uap:FileTypeAssociation>").next())
            .expect("the .tdraw association");
        assert!(tdraw.contains(&format!("<desktop2:DesktopPreviewHandler Clsid=\"{bare}\"")));
        assert!(manifest.contains(&format!(
            "<com:Class Id=\"{bare}\" Path=\"tracedraw_thumbnailer.dll\" ThreadingModel=\"STA\""
        )));
    }

    fn repo_file(path: &str) -> String {
        let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{full}: {e}"))
    }

    /// The setup copies the provider and registers it where Explorer looks
    /// for the thumbnail handler of `.tdraw` files (the extension, its
    /// ProgID and the system's per-extension key), under the class id the
    /// DLL serves, as an in-process server in an apartment; the release
    /// build makes, signs and hands the DLL to the setup and to the Store
    /// package, whose manifest declares it too (#1740, live test of 0.41).
    #[test]
    fn the_setup_and_the_release_build_ship_and_register_the_provider() {
        // IThumbnailProvider's interface id: the ShellEx key Explorer reads.
        const THUMB_IID: &str = "{e357fccd-a995-4576-b01f-234630154e96}";
        let iss = repo_file("packaging/windows/tracedraw.iss");
        // Inno Setup writes "{{" for a literal brace.
        let clsid = CLSID_TEXT.replacen('{', "{{", 1);
        let iid = THUMB_IID.replacen('{', "{{", 1);
        let lines: Vec<&str> = iss.lines().map(str::trim).collect();
        let has = |want: &[&str]| lines.iter().any(|l| want.iter().all(|w| l.contains(w)));
        assert!(
            has(&[
                "Source: \"{#SrcDir}\\tracedraw_thumbnailer.dll\"",
                "DestDir: \"{app}\""
            ]),
            "the setup copies the DLL"
        );
        let class = format!("Software\\Classes\\CLSID\\{clsid}");
        assert!(has(&["Root: HKA", &format!("Subkey: \"{class}\"")]));
        assert!(has(&[
            "Root: HKA",
            &format!("Subkey: \"{class}\\InprocServer32\""),
            "ValueName: \"\"",
            "ValueData: \"{app}\\tracedraw_thumbnailer.dll\""
        ]));
        assert!(has(&[
            &format!("Subkey: \"{class}\\InprocServer32\""),
            "ValueName: \"ThreadingModel\"",
            "ValueData: \"Apartment\""
        ]));
        for owner in [
            "Software\\Classes\\.tdraw",
            "Software\\Classes\\TraceDraw.Document",
            "Software\\Classes\\SystemFileAssociations\\.tdraw",
            "Software\\Classes\\SystemFileAssociations\\.cdr",
        ] {
            assert!(
                has(&[
                    "Root: HKA",
                    &format!("Subkey: \"{owner}\\ShellEx\\{iid}\""),
                    "ValueName: \"\"",
                    &format!("ValueData: \"{clsid}\""),
                    "uninsdeletekey"
                ]),
                "{owner} names the provider"
            );
        }
        // HKA: the current user's keys for an install for that user alone,
        // the machine's for one for everybody; both are read by Explorer.
        assert!(iss.contains("PrivilegesRequiredOverridesAllowed=dialog"));
        assert!(iss.contains("ChangesAssociations=yes"));
        // The class id the DLL answers to is the one registered.
        let src = repo_file("apps/tracedraw-thumbnailer/src/lib.rs");
        let hex = CLSID_TEXT.trim_matches(['{', '}']).replace('-', "_");
        assert!(src.contains(&format!("GUID::from_u128(0x{hex})")), "{hex}");

        // The release build makes the DLL, signs it with the programs and
        // the setup is built from the folder it lies in.
        let ci = repo_file(".github/workflows/build.yml");
        let build = ci
            .lines()
            .find(|l| l.contains("cargo build --release") && l.contains("-p tracedraw "))
            .expect("the release build");
        assert!(build.contains("-p tracedraw-thumbnailer"), "{build}");
        assert!(
            ci.matches("release\\tracedraw_thumbnailer.dll").count()
                + ci.matches("release/tracedraw_thumbnailer.dll").count()
                >= 2,
            "both signing providers sign the DLL"
        );
        assert!(ci.contains("signed-programs\\*.dll"));
        assert!(ci.contains("/DSrcDir=\"$PWD\\$src\" packaging\\windows\\tracedraw.iss"));

        // The Store package: staged and declared, the same class id.
        let msix = repo_file("packaging/windows/build-msix.ps1");
        assert!(msix.contains("Copy-Item (Join-Path $SrcDir 'tracedraw_thumbnailer.dll') $stage"));
        let manifest = repo_file("packaging/windows/msix/AppxManifest.xml");
        let bare = CLSID_TEXT.trim_matches(['{', '}']);
        assert!(manifest.contains(&format!("<desktop2:ThumbnailHandler Clsid=\"{bare}\"")));
        assert!(manifest.contains(&format!(
            "<com:Class Id=\"{bare}\" Path=\"tracedraw_thumbnailer.dll\" ThreadingModel=\"STA\""
        )));
        // The handler sits in the .tdraw association, not the .cdr one.
        let tdraw = manifest
            .split("<uap:FileTypeAssociation Name=\"tdraw\">")
            .nth(1)
            .and_then(|s| s.split("</uap:FileTypeAssociation>").next())
            .expect("the .tdraw association");
        assert!(tdraw.contains("desktop2:ThumbnailHandler"));
    }

    /// #5344: Document Properties come out as Explorer shows them: the
    /// keywords as one tag each, the stars on its 1 to 99 scale; a file
    /// that is not a drawing gives none, without a panic.
    #[test]
    fn document_properties_come_out_as_explorer_shows_them() {
        let mut doc = Document::new("t", tracedraw_core::geometry::Size::new(100.0, 100.0));
        doc.metadata.keywords = " logo; red ,, final ".into();
        doc.metadata.author = "Ana".into();
        doc.metadata.rating = 4;
        let bytes = doc.to_json().expect("saved").into_bytes();
        let p = file_properties(&bytes).expect("read");
        assert_eq!(p.keywords, vec!["logo", "red", "final"]);
        assert_eq!(p.author, "Ana");
        assert_eq!(p.rating, 75);
        assert!(p.subject.is_empty());
        doc.metadata.rating = 0;
        assert_eq!(FileProperties::of(&doc).rating, 0);
        assert!(file_properties(b"not a drawing").is_none());
        for cut in (0..bytes.len()).step_by(97) {
            let _ = file_properties(&bytes[..cut]);
        }
    }

    /// #5959: a file dialog or the file manager asking for a drawing's
    /// properties is answered from its properties alone, not by opening
    /// the drawing (which lays out its text and waits for the installed
    /// fonts); a file that is no drawing gives none.
    #[test]
    fn properties_are_read_without_opening_the_drawing() {
        use std::time::Duration;
        let text = r#"{"pages":[{"bad":"not a page at all"}],"metadata":{"author":"Hywel","keywords":"glass; lamp","rating":5}}"#;
        let p = file_properties(text.as_bytes()).expect("read");
        assert_eq!(p.author, "Hywel");
        assert_eq!(p.keywords, vec!["glass", "lamp"]);
        assert_eq!(p.rating, 99);
        assert!(Document::from_tdraw_bytes(text.as_bytes()).is_err());
        assert!(file_properties(br#"{"metadata":{"author":"x"}}"#).is_none());
        let slow = file_properties_within(text.as_bytes().to_vec(), Duration::from_secs(5), ());
        assert_eq!(slow, Some(p));
    }

    /// #5959: files on another machine are known by their names, and a
    /// stream that is slower than the wait is given up (or what came of
    /// it kept, when the reader says so).
    #[test]
    fn network_files_and_slow_streams_never_hold_the_window() {
        use std::time::Duration;
        assert!(is_network_name(r"\\nas1\TraceDraw\Test 06.tdraw"));
        assert!(is_network_name(r"\\?\UNC\nas1\share\a.tdraw"));
        assert!(!is_network_name(r"\\?\C:\Users\a.tdraw"));
        assert!(!is_network_name(r"C:\Users\a.tdraw"));
        assert!(!is_network_name("a.tdraw"));
        let mut left = 3;
        let quick = read_in_time(
            |b: &mut [u8]| {
                if left == 0 {
                    return Some(0);
                }
                left -= 1;
                b[0] = 7;
                Some(1)
            },
            0,
            100,
            Duration::from_secs(5),
            |_| false,
        );
        assert_eq!(quick, Some(vec![7, 7, 7]));
        let slow = |b: &mut [u8]| {
            std::thread::sleep(Duration::from_millis(30));
            b[0] = 1;
            Some(1)
        };
        let t = std::time::Instant::now();
        assert_eq!(read_in_time(slow, 0, 1 << 20, Duration::from_millis(100), |_| false), None);
        assert!(t.elapsed() < Duration::from_secs(1));
        let kept = read_in_time(slow, 0, 1 << 20, Duration::from_secs(5), |o| o.len() == 2);
        assert_eq!(kept, Some(vec![1, 1]));
        assert_eq!(read_in_time(|_| None, 0, 10, Duration::from_secs(1), |_| false), None);
    }

    /// #5344: the setup registers the property handler only when its task
    /// is ticked (unticked at first), in the machine's keys Explorer
    /// reads, under the class id the DLL answers to.
    #[test]
    fn the_setup_registers_the_property_handler_only_when_asked() {
        let iss = repo_file("packaging/windows/tracedraw.iss");
        let lines: Vec<&str> = iss.lines().map(str::trim).collect();
        let task = lines
            .iter()
            .find(|l| l.starts_with("Name: \"explorertags\""))
            .expect("the task");
        assert!(task.contains("Flags: unchecked"), "{task}");
        let clsid = PROPERTIES_CLSID_TEXT.replacen('{', "{{", 1);
        let handler = lines
            .iter()
            .find(|l| l.contains("PropertySystem\\PropertyHandlers\\.tdraw"))
            .expect("the handler key");
        assert!(handler.starts_with("Root: HKLM;"), "{handler}");
        assert!(handler.contains(&format!("ValueData: \"{clsid}\"")), "{handler}");
        let class = format!("Software\\Classes\\CLSID\\{clsid}\\InprocServer32");
        assert!(lines.iter().any(|l| l.contains(&class)
            && l.contains("ValueData: \"{app}\\tracedraw_thumbnailer.dll\"")));
        for l in lines.iter().filter(|l| l.contains(&clsid) || l.contains("System.Keywords")) {
            assert!(l.contains("Tasks: explorertags"), "{l}");
        }
        let src = repo_file("apps/tracedraw-thumbnailer/src/lib.rs");
        let hex = PROPERTIES_CLSID_TEXT.trim_matches(['{', '}']).replace('-', "_");
        assert!(src.contains(&format!("GUID::from_u128(0x{hex})")), "{hex}");
    }
}
