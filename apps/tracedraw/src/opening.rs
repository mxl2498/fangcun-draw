//! A large `.tdraw` file read on a worker thread, with a window that
//! shows how far it got and can cancel it. A packed drawing of hundreds
//! of megabytes takes seconds to decompress and read, and the interface
//! froze meanwhile (#2849). A `.cdr` or `.cmx` goes to the worker the
//! same way.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

/// Files from this size on are read on a worker thread.
pub const BACKGROUND_FROM: u64 = 8 * 1024 * 1024;

/// How long the reading goes on before the window shows: a file read
/// sooner opens without it flashing up.
pub const WINDOW_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// What a finished read gives.
pub enum OpenedFile {
    /// A `.tdraw` drawing and its format version.
    Tdraw(tracedraw_core::Document, u32),
    /// A `.cdr` or `.cmx` drawing and what the reader reported.
    Cdr(tracedraw_core::Document, Box<tracedraw_cdr::ParseReport>),
    /// A `.cdr` the reader refused as damaged: the error, and why, for
    /// the window that offers to open it anyway (#4332).
    Damaged { message: String, why: String },
    /// A PDF (or PDF-based AI file) read with the options given; `None`
    /// when it needs a password the one given does not open (#5126).
    Pdf(Option<Box<tracedraw_io::pdf_import::ImportedPdf>>),
}

/// What a finished read gives.
pub type OpenRead = Result<OpenedFile, String>;

/// Whether the file is read by the `.cdr` reader (a `.cdr`, `.cmx`,
/// `.cdt`, `.cdrt` or `.csl` file).
fn is_cdr(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case("cdr")
            || e.eq_ignore_ascii_case("cmx")
            || e.eq_ignore_ascii_case("cdt")
            || e.eq_ignore_ascii_case("cdrt")
            || e.eq_ignore_ascii_case("csl")
    })
}

/// A drawing being read on a worker thread.
pub struct Opening {
    pub path: PathBuf,
    pub password: String,
    /// The file's size and the bytes of it read so far.
    pub size: u64,
    pub done_bytes: Arc<AtomicU64>,
    /// The file is read: the drawing is being built from it.
    pub building: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    pub started: web_time::Instant,
    rx: mpsc::Receiver<OpenRead>,
}

/// Whether `path` is a file to read on a worker thread: a large one, on
/// a desktop or phone (never in a browser, whose files are in memory,
/// nor in the tests, which open files at once).
pub fn wants_background(path: &Path) -> Option<u64> {
    wants_background_from(path, BACKGROUND_FROM)
}

/// [`wants_background`] with an explicit byte threshold `from`.
pub fn wants_background_from(path: &Path, from: u64) -> Option<u64> {
    if crate::files::WEB || cfg!(test) {
        return None;
    }
    let size = std::fs::metadata(path).ok()?.len();
    (size >= from).then_some(size)
}

impl Opening {
    /// A large PDF read on a worker thread with `options`: a file of tens
    /// of megabytes held the window long enough for the system to call
    /// the program not responding (#5126).
    pub fn start_pdf(
        path: PathBuf,
        password: String,
        size: u64,
        options: tracedraw_io::pdf_import::ImportOptions,
    ) -> Opening {
        let done_bytes = Arc::new(AtomicU64::new(0));
        let building = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (p, d, b, c, pw) = (
            path.clone(),
            done_bytes.clone(),
            building.clone(),
            cancel.clone(),
            password.clone(),
        );
        std::thread::spawn(move || {
            let _ = tx.send(read_pdf(&p, &pw, options, &d, &b, &c));
        });
        Opening {
            path,
            password,
            size,
            done_bytes,
            building,
            cancel,
            started: web_time::Instant::now(),
            rx,
        }
    }

    pub fn start(path: PathBuf, password: String, size: u64) -> Opening {
        let done_bytes = Arc::new(AtomicU64::new(0));
        let building = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (p, d, b, c) = (
            path.clone(),
            done_bytes.clone(),
            building.clone(),
            cancel.clone(),
        );
        let cdr = is_cdr(&path);
        std::thread::spawn(move || {
            let read = if cdr {
                read_cdr(&p, &d, &b, &c)
            } else {
                read_tdraw(&p, &d, &b, &c)
            };
            let _ = tx.send(read);
        });
        Opening {
            path,
            password,
            size,
            done_bytes,
            building,
            cancel,
            started: web_time::Instant::now(),
            rx,
        }
    }

    /// The read's result once it is done.
    pub fn poll(&self) -> Option<OpenRead> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("the reading stopped".into())),
        }
    }

    /// Stop reading: the worker gives up at its next block (a drawing
    /// being built finishes and is dropped).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// How much of the file is read, 0 to 1.
    pub fn fraction(&self) -> f32 {
        if self.building.load(Ordering::Relaxed) {
            return 1.0;
        }
        let done = self.done_bytes.load(Ordering::Relaxed) as f64;
        (done / self.size.max(1) as f64).clamp(0.0, 1.0) as f32
    }
}

/// The window of a large drawing being opened, once it has taken
/// [`WINDOW_AFTER`]: its name, a bar that fills as the file is read (and
/// moves on its own while the drawing is built from it), and Cancel.
pub fn window(app: &mut crate::app::App, ctx: &egui::Context) {
    use crate::i18n::{tr, trf};
    let Some(job) = &app.opening else {
        return;
    };
    let waited = job.started.elapsed();
    // Options > General > "Progress bar for every save and open" (#5781):
    // the window shows at once, for a small file too.
    let after = if app.settings.progress_every_file {
        std::time::Duration::ZERO
    } else {
        WINDOW_AFTER
    };
    if waited < after {
        ctx.request_repaint_after(after - waited);
        return;
    }
    let name = job
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let building = job.building.load(Ordering::Relaxed);
    let fraction = job.fraction();
    let mut cancel = false;
    egui::Window::new(trf("opening.title", &[("name", &name)]))
        .id(egui::Id::new("opening_large_drawing"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(360.0);
            if building {
                ui.label(tr("opening.building"));
                ui.add(egui::ProgressBar::new(1.0).animate(true));
            } else {
                let mb = |b: u64| format!("{:.0}", b as f64 / (1024.0 * 1024.0));
                // Seeking may read the same ZIP header more than once.
                let done = job.done_bytes.load(Ordering::Relaxed).min(job.size);
                ui.label(trf(
                    "opening.reading",
                    &[
                        ("done", &mb(done)),
                        ("size", &mb(job.size)),
                    ],
                ));
                ui.add(egui::ProgressBar::new(fraction).show_percentage());
            }
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                if ui.button(tr("dialog.cancel")).clicked() {
                    cancel = true;
                }
            });
        });
    if cancel {
        app.cancel_opening();
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
}

/// Counts the bytes read through it, and stops when cancelled.
struct Counting<R> {
    inner: R,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        check_cancelled(&self.cancel)?;
        let n = self.inner.read(buf)?;
        self.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for Counting<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        check_cancelled(&self.cancel)?;
        self.inner.seek(pos)
    }
}

fn check_cancelled(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        // Read::read_to_end and read_exact retry Interrupted errors.
        return Err(io::Error::other("cancelled"));
    }
    Ok(())
}

/// Read a `.tdraw` file, packed or plain, counting its bytes in `done`.
fn read_tdraw(
    path: &Path,
    done: &Arc<AtomicU64>,
    building: &AtomicBool,
    cancel: &Arc<AtomicBool>,
) -> OpenRead {
    let text = read_text(path, done, cancel).map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    building.store(true, Ordering::Relaxed);
    let version = tracedraw_core::document::tdraw_text_version(&text)
        .min(tracedraw_core::document::TDRAW_FORMAT_VERSION);
    let doc = tracedraw_core::Document::from_json(&text).map_err(|e| e.to_string())?;
    Ok(OpenedFile::Tdraw(doc, version))
}

/// Read a PDF, counting its bytes in `done`, then parsing it with
/// `options` (#5126).
fn read_pdf(
    path: &Path,
    password: &str,
    options: tracedraw_io::pdf_import::ImportOptions,
    done: &Arc<AtomicU64>,
    building: &AtomicBool,
    cancel: &Arc<AtomicBool>,
) -> OpenRead {
    use tracedraw_io::pdf_import::ImportError;
    let bytes = read_bytes(path, done, cancel).map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    building.store(true, Ordering::Relaxed);
    match tracedraw_io::pdf_import::parse_with_options(
        &bytes,
        &mut tracedraw_core::id::IdSource::default(),
        password,
        options,
    ) {
        Ok(pdf) => Ok(OpenedFile::Pdf(Some(Box::new(pdf)))),
        Err(ImportError::NeedsPassword) => Ok(OpenedFile::Pdf(None)),
        Err(e) => Err(e.to_string()),
    }
}

/// The editor shows the required and available memory in the user's language.
pub(crate) fn cdr_error_message(error: &tracedraw_cdr::Error) -> String {
    if let tracedraw_cdr::Error::NeedsMemory { need, free } = error {
        let gib = |bytes: u64| format!("{:.2}", bytes as f64 / (1u64 << 30) as f64);
        crate::i18n::trf(
            "status.cdr_memory",
            &[("need", &gib(*need)), ("free", &gib(*free))],
        )
    } else {
        error.to_string()
    }
}

/// Open a `.cdr` or `.cmx` on a cancellable, seekable reader. Report
/// available RAM before the CDR reader starts inflating any streams.
fn read_cdr(
    path: &Path,
    done: &Arc<AtomicU64>,
    building: &AtomicBool,
    cancel: &Arc<AtomicBool>,
) -> OpenRead {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let source = Counting {
        inner: io::BufReader::with_capacity(64 * 1024, file),
        done: done.clone(),
        cancel: cancel.clone(),
    };
    tracedraw_cdr::set_open_ram(free_ram());
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .to_string();
    let opened = tracedraw_cdr::open_reader_with_storage(
        source,
        &title,
        || {
            check_cancelled(cancel)?;
            building.store(true, Ordering::Relaxed);
            Ok(())
        },
        crate::files::cdr_store(),
    );
    check_cancelled(cancel).map_err(|e| e.to_string())?;
    opened
        .map(|(mut doc, report)| {
            // Clones saved by TraceDraw follow their masters again (#2879).
            crate::object_clone::rebase_clone_links(&mut doc);
            OpenedFile::Cdr(doc, Box::new(report))
        })
        .or_else(|e| match e {
            tracedraw_cdr::Error::Damaged(ref why) => Ok(OpenedFile::Damaged {
                message: e.to_string(),
                why: why.clone(),
            }),
            e => Err(cdr_error_message(&e)),
        })
}

/// The machine's physical RAM in bytes; 0 when the OS will not say.
#[cfg_attr(any(target_arch = "wasm32", target_pointer_width = "32"), allow(dead_code))]
pub(crate) fn total_ram() -> u64 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalMemoryStatusEx(lpBuffer: *mut MEMORYSTATUSEX) -> i32;
        }
        #[repr(C)]
        struct MEMORYSTATUSEX {
            dw_length: u32,
            dw_memory_load: u32,
            ull_total_phys: u64,
            ull_avail_phys: u64,
            ull_total_page_file: u64,
            ull_avail_page_file: u64,
            ull_total_virtual: u64,
            ull_avail_virtual: u64,
            ull_avail_extended_virtual: u64,
        }
        let mut s: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        s.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 {
            s.ull_total_phys
        } else {
            0
        }
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        text.lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map_or(0, |kib| kib.saturating_mul(1024))
    }
    #[cfg(target_os = "macos")]
    {
        // `sysctl -n hw.memsize`: the machine's memory in bytes.
        std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        0
    }
}

/// Free physical RAM in bytes; 0 when the OS will not say.
pub(crate) fn free_ram() -> u64 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalMemoryStatusEx(lpBuffer: *mut MEMORYSTATUSEX) -> i32;
        }
        #[repr(C)]
        struct MEMORYSTATUSEX {
            dw_length: u32,
            dw_memory_load: u32,
            ull_total_phys: u64,
            ull_avail_phys: u64,
            ull_total_page_file: u64,
            ull_avail_page_file: u64,
            ull_total_virtual: u64,
            ull_avail_virtual: u64,
            ull_avail_extended_virtual: u64,
        }
        let mut s: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        s.dw_length = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 {
            s.ull_avail_phys
        } else {
            0
        }
    }
    #[cfg(not(windows))]
    {
        // Linux: MemAvailable of /proc/meminfo, in KiB.
        #[cfg(target_os = "linux")]
        {
            let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("MemAvailable:") {
                    let kib: u64 = rest
                        .trim()
                        .trim_end_matches("kB")
                        .trim()
                        .parse()
                        .unwrap_or(0);
                    return kib.saturating_mul(1024);
                }
            }
            0
        }
        // macOS: the pages `vm_stat` counts free, inactive, speculative
        // or purgeable, all of which the system hands out on demand. It
        // said nothing before, so the pictures of a large .cdr were read
        // for a 2 GB machine and came in at three quarters of their
        // pixels (#6875).
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("vm_stat")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map_or(0, |t| vm_stat_available(&t))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            0
        }
    }
}

/// Bytes the system can hand out at once, from the text `vm_stat`
/// prints: its page size and the free, inactive, speculative and
/// purgeable pages. 0 when the text says none of it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn vm_stat_available(text: &str) -> u64 {
    let page = text
        .lines()
        .next()
        .and_then(|l| l.split("page size of ").nth(1))
        .and_then(|r| r.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(4096);
    let pages: u64 = text
        .lines()
        .filter_map(|l| {
            let (name, n) = l.split_once(':')?;
            let counted = matches!(
                name.trim(),
                "Pages free" | "Pages inactive" | "Pages speculative" | "Pages purgeable"
            );
            counted.then(|| n.trim().trim_end_matches('.').parse::<u64>().ok())?
        })
        .sum();
    pages.saturating_mul(page)
}

/// The bytes of `path`, counted in `done` and stopped when cancelled.
fn read_bytes(
    path: &Path,
    done: &Arc<AtomicU64>,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let cap = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
    let mut r = std::io::BufReader::with_capacity(
        1 << 20,
        Counting {
            inner: file,
            done: done.clone(),
            cancel: cancel.clone(),
        },
    );
    let mut out = Vec::with_capacity(cap.min(512 << 20));
    r.read_to_end(&mut out)?;
    Ok(out)
}

/// The JSON text of a `.tdraw` file (decompressed when packed).
fn read_text(
    path: &Path,
    done: &Arc<AtomicU64>,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    let mut r = std::io::BufReader::with_capacity(
        1 << 20,
        Counting {
            inner: file,
            done: done.clone(),
            cancel: cancel.clone(),
        },
    );
    // Packed or plain, decoded as it is read.
    tracedraw_core::document::read_tdraw_text(&mut r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cancelled_reader_stops_reads_and_seeks() {
        let mut source = Counting {
            inner: io::Cursor::new(b"test"),
            done: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(true)),
        };
        // An Interrupted error would make read_exact retry indefinitely.
        let mut bytes = [0; 4];
        assert!(source.read_exact(&mut bytes).is_err());
        assert!(source.rewind().is_err());
    }

    /// #6875: the memory free on macOS is read from `vm_stat`: free,
    /// inactive, speculative and purgeable pages at its page size.
    #[test]
    fn free_memory_is_read_from_vm_stat() {
        let text = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
Pages free:                               10000.\n\
Pages active:                            200000.\n\
Pages inactive:                           30000.\n\
Pages speculative:                         1000.\n\
Pages throttled:                              0.\n\
Pages wired down:                         90000.\n\
Pages purgeable:                           2000.\n\
\"Translation faults\":                 123456789.\n";
        assert_eq!(super::vm_stat_available(text), 43_000 * 16_384);
        assert_eq!(super::vm_stat_available(""), 0);
    }

    /// #4845: Undo keeps room for a third of the machine's memory, at
    /// least 1 GB: with 1 GB only, a drawing of half a million objects
    /// kept its newest step alone, and Undo went back once.
    #[test]
    fn undo_has_room_for_a_third_of_the_memory() {
        let room = crate::app::undo_memory();
        assert!(room >= crate::app::UNDO_MEMORY);
        let total = super::total_ram();
        if cfg!(target_pointer_width = "64") && total > 0 {
            assert!(room as u64 >= total / 3, "{room} of {total}");
        }
    }

    use super::*;

    /// A file read on the worker thread gives the drawing and its version,
    /// packed or plain, and counts every byte; a cancelled read gives up.
    #[test]
    fn a_large_file_is_read_on_a_worker_and_can_be_cancelled() {
        let dir = std::env::temp_dir().join(format!("td-opening-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let doc =
            tracedraw_core::Document::new("big", tracedraw_core::geometry::Size::new(100.0, 100.0));
        for (name, version) in [("packed.tdraw", 2), ("plain.tdraw", 0)] {
            let path = dir.join(name);
            let mut out = Vec::new();
            doc.write_tdraw_version(&mut out, version).expect("write");
            std::fs::write(&path, &out).expect("write");
            let job = Opening::start(path, String::new(), out.len() as u64);
            let read = loop {
                if let Some(r) = job.poll() {
                    break r;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            let OpenedFile::Tdraw(back, v) = read.expect("reads") else {
                panic!("a .tdraw read gives a .tdraw drawing");
            };
            assert_eq!(v, version);
            assert_eq!(back.pages.len(), doc.pages.len());
            assert_eq!(job.fraction(), 1.0, "{name}");
            assert!(job.building.load(Ordering::Relaxed));
        }
        // Cancelled before it starts reading: it gives up.
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(true));
        let building = AtomicBool::new(false);
        assert!(read_tdraw(&dir.join("packed.tdraw"), &done, &building, &cancel).is_err());
        assert!(!building.load(Ordering::Relaxed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `.cdr` file is read on the worker as well: the drawing comes
    /// back with the reader's report and reaches the building stage.
    #[test]
    fn a_cdr_file_is_read_on_a_worker() {
        let dir = std::env::temp_dir().join(format!("td-opening-cdr-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut doc = tracedraw_core::Document::new(
            "from cdr",
            tracedraw_core::geometry::Size::new(80.0, 60.0),
        );
        let id = doc.ids_mut().shape();
        let mut r = tracedraw_core::Shape::new(
            id,
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        );
        r.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(200, 40, 40));
        doc.pages[0].layers[0].shapes.push(r);
        let path = dir.join("drawing.cdr");
        let bytes = tracedraw_cdr::write::document_to_cdr(&doc);
        std::fs::write(&path, &bytes).expect("write");
        let job = Opening::start(path, String::new(), bytes.len() as u64);
        let read = loop {
            if let Some(r) = job.poll() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let OpenedFile::Cdr(back, report) = read.expect("reads") else {
            panic!("a .cdr read gives a .cdr drawing");
        };
        assert_eq!(back.pages.len(), 1);
        assert_eq!(report.shapes, 1);
        assert_eq!(report.pages, 1);
        assert_eq!(job.fraction(), 1.0);
        assert!(job.building.load(Ordering::Relaxed));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
