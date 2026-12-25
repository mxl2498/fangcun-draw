//! Files dropped on the window from the desktop or a file manager (or
//! from the computer onto the page, in a browser). Let go over the
//! drawing window of an open drawing, what File > Import reads goes into
//! it, centred at the pointer. Let go over the title, menus, toolbars
//! or document tabs, the file opens in a tab of its own like File >
//! Open (#1142). Without a drawing each file opens like File > Open,
//! and a picture gets a new drawing. The place is known on every
//! platform: Windows is asked for the cursor; on Linux (X11 and
//! Wayland), macOS and in the browser the windowing layer reports the
//! pointer during the drag as a pointer move (`vendor/README.md`).
//! Should it ever be missing, a file that could go either way is asked
//! about. See `docs/behavior/drop-files.md`.

use crate::app::{App, IMPORT_EXTENSIONS, OPEN_EXTENSIONS};
use crate::import_place::Placement;
use std::path::{Path, PathBuf};
use tracedraw_core::geometry::Point;

/// The room left between files dropped together side by side, mm
/// (#5261).
const DROP_ROW_GAP: f64 = 5.0;

/// What a dropped file does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// Into the open drawing, like File > Import.
    Import,
    /// In a tab of its own, like File > Open.
    Open,
    /// A new drawing, with the file imported into it (pictures).
    NewWithImport,
    /// The place is not known and the file could go into the drawing or
    /// open in a tab of its own: the user is asked (#1142).
    Ask,
    /// Neither File > Open nor File > Import reads it.
    Unsupported,
}

/// Where files are let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropOn {
    /// The drawing window of the drawing shown.
    Drawing,
    /// Elsewhere on the window while a drawing is shown: its title,
    /// menus, toolbars, document tabs, dockers.
    Frame,
    /// A drawing is shown but the windowing layer did not say where
    /// the pointer is (none of the supported platforms leaves it out).
    Unknown,
    /// No drawing is shown (Welcome Screen, or no drawing open).
    NoDrawing,
}

impl App {
    /// Files dropped on the window this frame; where they were let go
    /// decides for all of them.
    pub fn take_dropped_files(&mut self, ctx: &egui::Context) {
        if let crate::ui::dialogs::Dialog::QrMerge(st) = &self.dialog {
            if let Some(index) = drop_pointer(ctx).and_then(|p| st.target(p)) {
                crate::files::take_dropped(ctx, self, move |app, path| {
                    if let crate::ui::dialogs::Dialog::QrMerge(st) = &mut app.dialog {
                        st.load(index, &path);
                    }
                });
            }
            return;
        }
        let now = ctx.input(|i| i.time);
        let hovered: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        let lost = self
            .file_drag
            .step(&hovered, !dropped.is_empty(), drag_held(), now);
        if self.file_drag.waiting() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(LOST_DROP_WAIT + 0.05));
        }
        if !lost.is_empty() {
            self.drop_lost(ctx, &lost);
        }
        if dropped.is_empty() || self.file_drag.late_drop(&dropped, now) {
            return;
        }
        let (on, at) = self.drop_target(drop_pointer(ctx));
        crate::files::take_dropped(ctx, self, move |app, path| app.drop_file(&path, on, at));
    }

    /// Files let go over the window whose drop never reached the program
    /// (#2686): what a drop at the cursor would do, done. Let go outside
    /// the window, they were taken away and nothing happens.
    fn drop_lost(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        let Some(p) = drop_pointer(ctx).filter(|p| ctx.content_rect().contains(*p)) else {
            return;
        };
        let (on, at) = self.drop_target(Some(p));
        for path in files {
            self.drop_file(path, on, at);
        }
    }

    /// A drawing is open and shown (not the Welcome Screen); without one
    /// the property bar and the toolbox are pale too.
    pub(crate) fn drawing_shown(&self) -> bool {
        self.has_document() && !self.show_welcome
    }

    /// Where files let go with the pointer at `pointer` (window points,
    /// when known) land.
    pub fn drop_on(&self, pointer: Option<egui::Pos2>) -> DropOn {
        if !self.drawing_shown() {
            return DropOn::NoDrawing;
        }
        match pointer {
            Some(p) if self.canvas_rect.contains(p) => DropOn::Drawing,
            Some(_) => DropOn::Frame,
            None => DropOn::Unknown,
        }
    }

    /// Keep the point in page space in case the file is read on a later frame.
    fn drop_target(&self, pointer: Option<egui::Pos2>) -> (DropOn, Option<Point>) {
        let on = self.drop_on(pointer);
        let at = pointer
            .filter(|_| on == DropOn::Drawing)
            .map(|p| self.view.to_page(p));
        (on, at)
    }

    /// What dropping `path` on `on` does.
    pub fn dropped_kind(&self, path: &Path, on: DropOn) -> Dropped {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let importable =
            IMPORT_EXTENSIONS.contains(&ext.as_str()) || self.import_filter_for(&ext).is_some();
        let openable = OPEN_EXTENSIONS.contains(&ext.as_str());
        match on {
            DropOn::Drawing if importable => Dropped::Import,
            // Where the pointer is not known, a drawing, which goes either
            // way (.cdr, .svg, .tdraw...), is asked about; a picture goes
            // into the drawing (#1142).
            DropOn::Unknown if importable && openable => Dropped::Ask,
            DropOn::Unknown if importable => Dropped::Import,
            _ if openable => Dropped::Open,
            DropOn::Frame | DropOn::NoDrawing if importable => Dropped::NewWithImport,
            _ => Dropped::Unsupported,
        }
    }

    /// Open or import one dropped file. A .zip holding drawings or
    /// pictures (a .cdr a messaging app sent as `name.cdr.zip`) has them
    /// unpacked and each dropped in its turn (#3853).
    pub fn drop_file(&mut self, path: &Path, on: DropOn, at: Option<Point>) {
        let inside = unpack_drawings(path);
        if !inside.is_empty() {
            for p in &inside {
                self.drop_file(p, on, at);
            }
            return;
        }
        let kind = self.dropped_kind(path, on);
        // A file dropped with one that is still asking how to read it
        // waits for the answer, in its turn (#5883: two PDFs dropped
        // together each asked, the second question took the first's
        // place, and only one came in).
        if kind == Dropped::Import && (self.import_busy() || !self.drop_queue.is_empty()) {
            self.drop_queue.push_back((path.to_path_buf(), on, at));
            return;
        }
        match kind {
            Dropped::Import => {
                if let Some(at) = at {
                    let before = self.selection.clone();
                    self.import_at_placement(path, Placement::Center(at));
                    if self.settings.formats.drop_files_grouped {
                        if let Some(w) = self.import_place_waiting.as_mut() {
                            // Grouped once the question is answered.
                            w.group_at = Some(at);
                        } else if self.selection != before && !self.selection.is_empty() {
                            self.group_and_line_up_drop(at);
                        }
                    }
                } else {
                    self.import_path_placed(path, Some(self.view_center()));
                }
            }
            Dropped::Open => self.open_path(PathBuf::from(path)),
            Dropped::NewWithImport => {
                self.new_document();
                let at = self.page_rect().center();
                self.import_path_placed(path, Some(at));
                self.fit_pending = true;
            }
            Dropped::Ask => self.drop_question.push(path.to_path_buf()),
            Dropped::Unsupported => {
                self.status = crate::i18n::trf(
                    "status.drop_unsupported",
                    &[("p", &path.display().to_string())],
                );
            }
        }
    }

    /// An import is asking a question (or waits for its place after one):
    /// another file dropped now waits its turn.
    fn import_busy(&self) -> bool {
        self.import_question_path().is_some() || self.import_place_waiting.is_some()
    }

    /// Each frame: the next file dropped while an import was asking comes
    /// in once nothing asks any more (#5883).
    pub fn advance_drop_queue(&mut self) {
        while !self.import_busy() && matches!(self.dialog, crate::ui::dialogs::Dialog::None) {
            let Some((path, on, at)) = self.drop_queue.pop_front() else {
                return;
            };
            self.drop_file(&path, on, at);
        }
    }

    /// A file just dropped at `at` and imported, when Options asks
    /// (#5261): its objects become one group, and a file dropped with
    /// others goes right of the one before, level with the pointer. Part
    /// of the import's own undo step.
    pub(crate) fn group_and_line_up_drop(&mut self, at: Point) {
        if self.selection.len() > 1 {
            let shapes = self.selection.clone();
            if self.engine.amend(&tracedraw_core::Command::Group { shapes: shapes.clone() }).is_ok() {
                if let Some(g) = self.doc().top_level_of(shapes[0]) {
                    self.selection = vec![g];
                }
            }
        }
        let Some(mut b) = self.selection_bounds() else {
            return;
        };
        if let Some((from, next_x)) = self.drop_row.filter(|(p, _)| (*p - at).hypot() < 1e-9) {
            let _ = from;
            let d = tracedraw_core::geometry::Vec2::new(next_x - b.x0, at.y - b.center().y);
            let cmd = tracedraw_core::Command::TransformShapes {
                shapes: self.selection.clone(),
                transform: tracedraw_core::geometry::Affine::translate(d),
            };
            if self.engine.amend(&cmd).is_ok() {
                b = b + d;
            }
        }
        self.drop_row = Some((at, b.x1 + DROP_ROW_GAP));
    }

    /// Answer the question about files dropped with no known place:
    /// `Some(true)` imports them into the drawing, `Some(false)` opens
    /// each in a tab of its own, `None` drops them (#1142).
    pub fn answer_drop_question(&mut self, import: Option<bool>) {
        let paths = std::mem::take(&mut self.drop_question);
        let on = match import {
            Some(true) => DropOn::Drawing,
            Some(false) => DropOn::Frame,
            None => return,
        };
        for path in paths {
            self.drop_file(&path, on, None);
        }
    }

    /// The question about files dropped with no known place, in the
    /// middle of the window: import them, open them, or Cancel (Esc).
    pub fn drop_question_window(&mut self, ctx: &egui::Context) {
        if self.drop_question.is_empty() {
            return;
        }
        let mut answer = None;
        let mut answered = false;
        egui::Window::new(crate::i18n::tr("hint.drop_ask"))
            .id(egui::Id::new("drop_question"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                for path in &self.drop_question {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.label(name);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(crate::ui::btn_icons::Ib::new("hint.drop_ask_import")).clicked() {
                        (answer, answered) = (Some(true), true);
                    }
                    if ui.add(crate::ui::btn_icons::Ib::new("hint.drop_ask_open")).clicked() {
                        (answer, answered) = (Some(false), true);
                    }
                    if ui.button(crate::i18n::tr("dialog.cancel")).clicked() {
                        answered = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answered = true;
        }
        if answered {
            self.answer_drop_question(answer);
        }
    }

    /// Would files held at `on` (their paths, where known) be imported
    /// into the drawing? Without paths (the browser) the place alone
    /// decides; with them, a file no import reads says "open" (#1142).
    pub fn drop_imports(&self, hovered: &[Option<PathBuf>], on: DropOn) -> bool {
        match on {
            DropOn::Drawing => hovered.iter().all(|p| {
                p.as_deref()
                    .is_none_or(|p| self.dropped_kind(p, on) == Dropped::Import)
            }),
            DropOn::Unknown => hovered.iter().all(|p| {
                p.as_deref()
                    .is_some_and(|p| self.dropped_kind(p, on) == Dropped::Import)
            }),
            DropOn::Frame | DropOn::NoDrawing => false,
        }
    }

    /// While files are dragged over the window: a frame round where they
    /// would go (the drawing window, or the whole window) and what a drop
    /// there would do.
    pub fn draw_drop_hint(&self, ctx: &egui::Context) {
        let listed: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        // Without the files of a lost drop still listed (#2940).
        let stale = listed.len() - self.file_drag.fresh(&listed).len();
        let hovered: Vec<Option<PathBuf>> = ctx.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .skip(stale)
                .map(|f| f.path.clone())
                .collect()
        });
        if hovered.is_empty() || !drag_held() || !self.file_drag.showing() {
            return;
        }
        let on = self.drop_on(drop_pointer(ctx));
        let imports = self.drop_imports(&hovered, on);
        let hint = crate::i18n::tr(if imports {
            "hint.drop_import"
        } else {
            "hint.drop_open"
        });
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("drop_files_hint"),
        ));
        let area = if on == DropOn::Drawing && imports {
            self.canvas_rect
        } else {
            ctx.content_rect()
        };
        let accent = crate::theme::Tokens::ACCENT;
        painter.rect(
            area.shrink(2.0),
            4.0,
            accent.gamma_multiply(0.12),
            egui::Stroke::new(3.0, accent),
            egui::StrokeKind::Inside,
        );
        let font = egui::FontId::proportional(18.0);
        let galley = painter.layout_no_wrap(hint, font, egui::Color32::WHITE);
        let label = egui::Rect::from_center_size(area.center(), galley.size())
            .expand2(egui::vec2(16.0, 10.0));
        painter.rect_filled(label, 6.0, accent);
        painter.galley(
            label.shrink2(egui::vec2(16.0, 10.0)).min,
            galley,
            egui::Color32::WHITE,
        );
        ctx.request_repaint();
    }
}

/// How long, seconds, the buttons are up over files still listed as
/// hovered before their drop counts as lost (#2686).
pub const LOST_DROP_WAIT: f64 = 0.5;

/// A file drag over the window (#2686). On Windows the drop, or the drag
/// leaving, can fail to reach the program: the files then stayed listed
/// as hovered, nothing was imported, and the drop frame came back over
/// the window at every later click or drag, as if TraceDraw were still
/// waiting for the drop. A file drag is made with a mouse button held, so
/// once every button has been up for [`LOST_DROP_WAIT`] with the same
/// files still hovered, the drag is over: the files count as let go
/// where the cursor is (inside the window; outside it nothing happens),
/// and the frame stays away until another drag. A drop that comes in
/// after all is not taken twice. Elsewhere the buttons count as held
/// while files hover (the windowing layer's leave and drop are trusted),
/// so nothing changes there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileDrag {
    /// The files of the drag going on.
    files: Vec<PathBuf>,
    /// When every button was found up during it, seconds.
    released: Option<f64>,
    /// The drag is over: its drop came, or counts as lost.
    over: bool,
    /// The files last let go for a lost drop, and when.
    lost: Option<(Vec<PathBuf>, f64)>,
    /// The files listed as hovered when a drop was lost: the windowing
    /// layer keeps listing them, ahead of a later drag's own, until a drop
    /// or a leave does reach the program. They belong to a drag that is
    /// over and are not let go again (#2940).
    stale: Vec<PathBuf>,
}

impl FileDrag {
    /// One frame: the files hovered (with their paths), whether files were
    /// dropped, whether a mouse button is held, the time. Gives the files
    /// whose drop is lost, once.
    pub fn step(
        &mut self,
        hovered: &[PathBuf],
        dropped: bool,
        held: bool,
        now: f64,
    ) -> Vec<PathBuf> {
        if dropped || hovered.is_empty() {
            self.files.clear();
            self.released = None;
            self.over = false;
            self.stale.clear();
            return Vec::new();
        }
        if !hovered.starts_with(&self.stale) {
            self.stale.clear();
        }
        if hovered != self.files.as_slice() {
            self.files = hovered.to_vec();
            self.released = None;
            self.over = false;
        }
        if self.over {
            return Vec::new();
        }
        if held {
            self.released = None;
            return Vec::new();
        }
        let at = *self.released.get_or_insert(now);
        if now - at < LOST_DROP_WAIT {
            return Vec::new();
        }
        self.over = true;
        let files = self.fresh(hovered).to_vec();
        self.stale = hovered.to_vec();
        if files.is_empty() {
            return files;
        }
        self.lost = Some((files.clone(), now));
        files
    }

    /// The files of `hovered` that belong to the drag going on: without
    /// those of an earlier lost drop still listed ahead of them. Before,
    /// they counted again, and a file dropped, then deleted, came back
    /// with every later drop until TraceDraw was restarted (#2940).
    pub fn fresh<'a>(&self, hovered: &'a [PathBuf]) -> &'a [PathBuf] {
        hovered.strip_prefix(self.stale.as_slice()).unwrap_or(hovered)
    }

    /// The drop frame shows: a drag goes on with a button held.
    pub fn showing(&self) -> bool {
        !self.over && self.released.is_none()
    }

    /// The buttons are up and the drop is awaited a moment longer.
    pub fn waiting(&self) -> bool {
        !self.over && self.released.is_some()
    }

    /// `dropped` are the files of a lost drop, coming in late: not taken
    /// again.
    pub fn late_drop(&mut self, dropped: &[PathBuf], now: f64) -> bool {
        match &self.lost {
            Some((files, at)) if files.as_slice() == dropped && now - at < 10.0 => {
                self.lost = None;
                true
            }
            _ => false,
        }
    }
}

/// The drawings (files TraceDraw opens) a .zip at `path` holds, unpacked into a
/// folder of their own under the temporary folder; none when `path` is
/// not a readable .zip or holds none (folders and other files are left).
pub fn unpack_drawings(path: &Path) -> Vec<PathBuf> {
    let is_zip = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !is_zip {
        return Vec::new();
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
        return Vec::new();
    };
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "tracedraw-zip-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    // A .cdr is itself a ZIP archive: one renamed `name.cdr.zip` to be
    // sent (sites take no .cdr) is the drawing, opened as a .cdr; it held
    // no drawing inside and did not open (#4435).
    let is_cdr = ["content/root.dat", "content/riffData.cdr"]
        .iter()
        .any(|m| archive.index_for_name(m).is_some());
    if is_cdr {
        drop(archive);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("drawing")
            .to_string();
        let name = if Path::new(&stem)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "cdr" | "cdt" | "cdrt"))
        {
            stem
        } else {
            format!("{stem}.cdr")
        };
        let to = dir.join(name);
        return match std::fs::create_dir_all(&dir).and_then(|_| std::fs::copy(path, &to)) {
            Ok(_) => vec![to],
            Err(_) => Vec::new(),
        };
    }
    let wanted = |name: &str| {
        let p = Path::new(name);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        !name.starts_with("__MACOSX")
            && !p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("._"))
            && OPEN_EXTENSIONS.contains(&ext.as_str())
            // Texts and tables beside a drawing are notes, not drawings.
            && !matches!(
                ext.as_str(),
                "txt" | "rtf" | "docx" | "xlsx" | "csv" | "tsv" | "zip"
            )
    };
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(entry_name) = entry.name().map(|n| n.to_string()) else {
            continue;
        };
        if !entry.is_file() || !wanted(&entry_name) {
            continue;
        }
        // Only the file's own name: no folder of the archive is made, and
        // no name can climb out of the folder.
        let Some(name) = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n.to_owned()))
        else {
            continue;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return Vec::new();
        }
        let to = dir.join(name);
        let Ok(mut f) = std::fs::File::create(&to) else {
            continue;
        };
        if std::io::copy(&mut entry, &mut f).is_ok() {
            out.push(to);
        }
    }
    out
}

/// The pointer over the window, in points, while files are dragged over
/// it or let go. On Windows the system drag sends the window no pointer
/// moves, so the cursor is asked for; on Linux (X11) and macOS the
/// vendored windowing layer turns the drag's place into pointer moves,
/// and in the browser the vendored eframe does (`vendor/README.md`),
/// so it is what egui last saw (#1142).
fn drop_pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let inner = ctx.input(|i| i.viewport().inner_rect);
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos writes the cursor's screen position, in
        // physical pixels, into `p`.
        if let Some(inner) = inner {
            if unsafe { GetCursorPos(&mut p) } != 0 {
                let ppp = ctx.pixels_per_point();
                let at = egui::pos2(p.x as f32 / ppp, p.y as f32 / ppp);
                return Some(at - inner.min.to_vec2());
            }
        }
    }
    ctx.input(|i| i.pointer.hover_pos())
}

/// Whether the drag that brought the hovered files is still going on.
/// On Windows the files a drag left without a drop could stay listed as
/// hovered, and the drop frame then covered the window until TraceDraw
/// was closed (#2350). A file drag is made with a mouse button held, so
/// with none held it is over and the frame goes. Elsewhere the windowing
/// layer's leave is trusted.
fn drag_held() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
        };
        // SAFETY: GetAsyncKeyState only reads the key's state; the high
        // bit (a negative value) says the key is down now.
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .into_iter()
            .any(|k| unsafe { GetAsyncKeyState(i32::from(k)) } < 0)
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A file dropped by the windowing layer, as egui hands it over.
    #[derive(Debug)]
    struct File(PathBuf);

    impl egui::DroppedFile for File {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    fn frame(ctx: &egui::Context, app: &mut App, dropped: Vec<PathBuf>, hovered: bool) {
        frame_at(ctx, app, dropped, hovered, None);
    }

    /// A frame with the pointer at `pointer` (none: not known, as in a
    /// desktop drag on Linux).
    fn frame_at(
        ctx: &egui::Context,
        app: &mut App,
        dropped: Vec<PathBuf>,
        hovered: bool,
        pointer: Option<egui::Pos2>,
    ) {
        let input = egui::RawInput {
            events: pointer
                .map(|p| vec![egui::Event::PointerMoved(p)])
                .unwrap_or_default(),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            dropped_files: dropped
                .into_iter()
                .map(|p| Arc::new(File(p)) as egui::DroppedFileHandle)
                .collect(),
            hovered_files: if hovered {
                vec![egui::HoveredFile::default()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
    }

    fn setup() -> (egui::Context, App) {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for _ in 0..3 {
            frame(&ctx, &mut app, Vec::new(), false);
        }
        app.zoom_to_page();
        frame(&ctx, &mut app, Vec::new(), false);
        (ctx, app)
    }

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tracedraw-drop-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn svg(dir: &Path) -> PathBuf {
        let path = dir.join("square.svg");
        std::fs::write(
            &path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><rect x="150" y="150" width="20" height="20" fill="red"/></svg>"#,
        )
        .expect("svg");
        path
    }

    fn png(dir: &Path) -> PathBuf {
        let path = dir.join("dot.png");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 120, 215, 255]))
            .save(&path)
            .expect("png");
        path
    }

    fn shape_count(app: &App) -> usize {
        app.doc().all_layers().map(|l| l.shapes.len()).sum()
    }

    fn close(a: tracedraw_core::geometry::Point, b: tracedraw_core::geometry::Point) -> bool {
        (a - b).hypot() < 0.01
    }

    /// #5261: with Options asking, each file dropped on the drawing is
    /// one group, and files dropped together line up side by side from
    /// the pointer, level with it; off, each is centred on the pointer.
    #[test]
    fn files_dropped_together_come_in_as_groups_side_by_side() {
        let dir = dir("grouped");
        let two = |name: &str, w: f64| {
            let path = dir.join(name);
            std::fs::write(
                &path,
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><rect x="10" y="10" width="{w}" height="10" fill="red"/><rect x="10" y="30" width="10" height="10" fill="blue"/></svg>"#
                ),
            )
            .expect("svg");
            path
        };
        let (a, b) = (two("one.svg", 30.0), two("two.svg", 50.0));
        let at = tracedraw_core::geometry::Point::new(60.0, 80.0);
        let mut app = App::headless();
        assert!(!app.settings.formats.drop_files_grouped);
        app.drop_file(&a, DropOn::Drawing, Some(at));
        app.drop_file(&b, DropOn::Drawing, Some(at));
        // Off, both come in centred on the pointer, over each other.
        let sel = app.selection_bounds().expect("second file");
        assert!(close(sel.center(), at), "{sel:?}");

        let mut app = App::headless();
        app.settings.formats.drop_files_grouped = true;
        app.drop_file(&a, DropOn::Drawing, Some(at));
        app.drop_file(&b, DropOn::Drawing, Some(at));
        let shapes: Vec<tracedraw_core::Shape> =
            app.doc().all_layers().flat_map(|l| l.shapes.clone()).collect();
        assert_eq!(shapes.len(), 2, "one group per file");
        assert!(shapes.iter().all(|s| matches!(s.kind, tracedraw_core::ShapeKind::Group { .. })));
        let (ba, bb) = (shapes[0].bounds(), shapes[1].bounds());
        assert!(close(ba.center(), at), "{ba:?}");
        assert!((bb.x0 - (ba.x1 + DROP_ROW_GAP)).abs() < 0.01, "{ba:?} {bb:?}");
        assert!((bb.center().y - at.y).abs() < 0.01);
        // One undo takes the second file away whole.
        app.undo();
        assert_eq!(shape_count(&app), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PDFs dropped together each ask how to read their text: the second
    /// waits for the first answer and asks in its turn, and with Options
    /// grouping dropped files both come in as groups side by side (#5883:
    /// the second question took the first's place, only one file came in,
    /// and it was not grouped).
    #[test]
    fn pdfs_dropped_together_each_ask_in_turn_and_come_in_grouped() {
        use crate::ui::dialogs::Dialog;
        let dir = dir("grouped-pdf");
        let pdf = |name: &str, w: f64| {
            let svg = dir.join(format!("{name}.svg"));
            std::fs::write(
                &svg,
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><rect x="10" y="10" width="{w}" height="10" fill="red"/><rect x="10" y="30" width="10" height="10" fill="blue"/></svg>"#
                ),
            )
            .expect("svg");
            let mut source = App::headless();
            source.import_path(&svg);
            let path = dir.join(format!("{name}.pdf"));
            std::fs::write(&path, tracedraw_io::pdf::document_to_pdf(source.doc())).expect("pdf");
            path
        };
        let (a, b) = (pdf("one", 30.0), pdf("two", 50.0));
        let at = tracedraw_core::geometry::Point::new(60.0, 80.0);
        let mut app = App::headless();
        app.settings.formats.drop_files_grouped = true;
        app.settings.formats.pdf_ask_text = true;
        app.drop_file(&a, DropOn::Drawing, Some(at));
        app.drop_file(&b, DropOn::Drawing, Some(at));
        let answer = |app: &mut App, path: &Path| {
            let Dialog::PdfText(st) = &app.dialog else {
                panic!("asks: {:?}", app.dialog);
            };
            assert_eq!(st.path, path);
            app.pdf_text_chosen = true;
            app.dialog = Dialog::None;
            app.import_pdf(path);
            app.finish_waiting_import_placement();
            app.advance_drop_queue();
        };
        answer(&mut app, &a);
        answer(&mut app, &b);
        assert!(app.drop_queue.is_empty());
        let shapes: Vec<tracedraw_core::Shape> =
            app.doc().all_layers().flat_map(|l| l.shapes.clone()).collect();
        assert_eq!(shapes.len(), 2, "one group per file");
        assert!(shapes.iter().all(|s| matches!(s.kind, tracedraw_core::ShapeKind::Group { .. })));
        let (ba, bb) = (shapes[0].bounds(), shapes[1].bounds());
        assert!(close(ba.center(), at), "{ba:?}");
        assert!((bb.x0 - (ba.x1 + DROP_ROW_GAP)).abs() < 0.01, "{ba:?} {bb:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_drop_does_by_kind_and_place() {
        use DropOn::*;
        let app = App::headless();
        let kind = |p: &str, on| app.dropped_kind(Path::new(p), on);
        assert_eq!(kind("a.svg", Drawing), Dropped::Import);
        assert_eq!(kind("a.cdr", Drawing), Dropped::Import);
        assert_eq!(kind("a.PSD", Drawing), Dropped::Import);
        assert_eq!(kind("a.png", Drawing), Dropped::Import);
        // TraceDraw's own drawings are imported like any other (#1142).
        assert_eq!(kind("a.tdraw", Drawing), Dropped::Import);
        // On the title, menus or tabs a drawing opens in its own tab and
        // a picture gets a drawing of its own (#1142).
        assert_eq!(kind("a.cdr", Frame), Dropped::Open);
        assert_eq!(kind("a.svg", Frame), Dropped::Open);
        assert_eq!(kind("a.tdraw", Frame), Dropped::Open);
        assert_eq!(kind("a.png", Frame), Dropped::NewWithImport);
        // Where the pointer is not known, a drawing, which goes either
        // way, is asked about and a picture goes into the drawing.
        assert_eq!(kind("a.cdr", Unknown), Dropped::Ask);
        assert_eq!(kind("a.svg", Unknown), Dropped::Ask);
        assert_eq!(kind("a.tdraw", Unknown), Dropped::Ask);
        assert_eq!(kind("a.png", Unknown), Dropped::Import);
        assert_eq!(kind("a.svg", NoDrawing), Dropped::Open);
        assert_eq!(kind("a.cdr", NoDrawing), Dropped::Open);
        assert_eq!(kind("a.psd", NoDrawing), Dropped::Open);
        assert_eq!(kind("a.jpg", NoDrawing), Dropped::NewWithImport);
        assert_eq!(kind("a.zip", Drawing), Dropped::Unsupported);
        assert_eq!(kind("a.zip", Frame), Dropped::Unsupported);
        assert_eq!(kind("noextension", NoDrawing), Dropped::Unsupported);
    }

    #[test]
    fn the_pointer_decides_between_the_drawing_window_and_the_rest() {
        let (_ctx, mut app) = setup();
        let inside = app.canvas_rect.center();
        assert_eq!(app.drop_on(Some(inside)), DropOn::Drawing);
        assert_eq!(app.drop_on(Some(egui::pos2(5.0, 5.0))), DropOn::Frame);
        assert_eq!(app.drop_on(None), DropOn::Unknown);
        app.show_welcome = true;
        assert_eq!(app.drop_on(Some(inside)), DropOn::NoDrawing);
    }

    #[test]
    fn a_drawing_dropped_on_the_menus_opens_in_a_tab_of_its_own() {
        let (ctx, mut app) = setup();
        let dir = dir("frame");
        let docs = app.docs.len();
        frame_at(
            &ctx,
            &mut app,
            vec![svg(&dir)],
            false,
            Some(egui::pos2(5.0, 5.0)),
        );
        assert_eq!(app.docs.len(), docs + 1, "opened in a tab of its own");
        assert_eq!(shape_count(&app), 1);
        // A picture there gets a drawing of its own too.
        frame_at(
            &ctx,
            &mut app,
            vec![png(&dir)],
            false,
            Some(egui::pos2(5.0, 5.0)),
        );
        assert_eq!(app.docs.len(), docs + 2, "a new drawing");
        assert_eq!(shape_count(&app), 1);
    }

    /// Should the place ever be missing, a picture goes into the drawing
    /// and a drawing that could go either way is asked about: imported
    /// or opened as answered, or nothing on Cancel (#1142).
    #[test]
    fn where_the_pointer_is_unknown_a_drawing_is_asked_about() {
        let (ctx, mut app) = setup();
        let dir = dir("unknown-place");
        let docs = app.docs.len();
        frame(&ctx, &mut app, vec![png(&dir)], false);
        assert_eq!(app.docs.len(), docs, "imported, no new tab");
        assert_eq!(shape_count(&app), 1);
        let bounds = app.selection_bounds().expect("picture bounds");
        assert!(close(bounds.center(), app.view_center()), "{bounds:?}");
        frame(&ctx, &mut app, vec![svg(&dir)], false);
        assert_eq!(app.docs.len(), docs, "asked first");
        assert_eq!(app.drop_question.len(), 1);
        frame(&ctx, &mut app, Vec::new(), false);
        app.answer_drop_question(Some(true));
        assert_eq!(app.docs.len(), docs, "imported");
        assert_eq!(shape_count(&app), 2);
        frame(&ctx, &mut app, vec![svg(&dir)], false);
        app.answer_drop_question(Some(false));
        assert_eq!(app.docs.len(), docs + 1, "opened in a tab of its own");
        frame(&ctx, &mut app, vec![svg(&dir)], false);
        app.answer_drop_question(None);
        assert!(app.drop_question.is_empty());
        assert_eq!(app.docs.len(), docs + 1, "cancelled");
    }

    /// A drag over the window reports its place as pointer moves on
    /// every platform (on Linux and macOS from the vendored windowing
    /// layer, in the browser from the vendored eframe): a .cdr or .svg
    /// let go over the drawing is imported, over the menus it opens, and
    /// the hint follows the place (#1142).
    #[test]
    fn the_place_of_a_drag_decides_on_every_platform() {
        let (ctx, mut app) = setup();
        let dir = dir("drag-place");
        let docs = app.docs.len();
        let center = app.canvas_rect.center();
        app.view.zoom_at(center, 2.0);
        app.view.pan(egui::vec2(40.0, -30.0));
        // Dragged over the drawing, then let go at a different point.
        frame_at(&ctx, &mut app, Vec::new(), true, Some(center));
        assert_eq!(app.drop_on(drop_pointer(&ctx)), DropOn::Drawing);
        let inside = center + egui::vec2(130.0, -75.0);
        frame_at(&ctx, &mut app, vec![svg(&dir)], false, Some(inside));
        assert_eq!(app.docs.len(), docs, "imported");
        assert_eq!(shape_count(&app), 1);
        let bounds = app.selection_bounds().expect("import bounds");
        assert!(app.view.to_screen(bounds.center()).distance(inside) < 0.1);
        assert!((bounds.width() - 20.0).abs() < 0.01, "{bounds:?}");
        assert!((bounds.height() - 20.0).abs() < 0.01, "{bounds:?}");
        app.undo();
        assert_eq!(shape_count(&app), 0, "one undo step");
        // Dragged over the menus, then let go there.
        frame_at(&ctx, &mut app, Vec::new(), true, Some(egui::pos2(5.0, 5.0)));
        assert_eq!(app.drop_on(drop_pointer(&ctx)), DropOn::Frame);
        frame_at(
            &ctx,
            &mut app,
            vec![svg(&dir)],
            false,
            Some(egui::pos2(5.0, 5.0)),
        );
        assert_eq!(app.docs.len(), docs + 1, "opened");
    }

    /// The hint over the drawing says "import" unless a file held there
    /// would not be imported (one no import reads); without paths, as in
    /// the browser, the place alone decides (#1142).
    #[test]
    fn the_hint_says_what_a_drop_there_does() {
        let (_ctx, app) = setup();
        let p = |n: &str| Some(PathBuf::from(n));
        assert!(app.drop_imports(&[p("a.svg")], DropOn::Drawing));
        assert!(app.drop_imports(&[p("a.cdr"), p("b.png")], DropOn::Drawing));
        assert!(app.drop_imports(&[p("a.tdraw")], DropOn::Drawing));
        assert!(!app.drop_imports(&[p("a.zip")], DropOn::Drawing));
        assert!(!app.drop_imports(&[p("a.svg")], DropOn::Frame));
        // The browser hands over no paths.
        assert!(app.drop_imports(&[None], DropOn::Drawing));
        assert!(!app.drop_imports(&[None], DropOn::Frame));
        assert!(!app.drop_imports(&[None], DropOn::Unknown));
        assert!(app.drop_imports(&[p("a.png")], DropOn::Unknown));
    }

    #[test]
    fn a_file_dropped_on_a_drawing_is_imported_in_the_middle_of_the_view() {
        let (ctx, mut app) = setup();
        let path = svg(&dir("import"));
        let docs = app.docs.len();
        let inside = app.canvas_rect.center();
        frame_at(&ctx, &mut app, vec![path], false, Some(inside));
        assert_eq!(app.docs.len(), docs, "no new tab");
        assert_eq!(shape_count(&app), 1);
        assert_eq!(app.selection.len(), 1, "what came is selected");
        let b = app.selection_bounds().expect("bounds");
        assert!(close(b.center(), app.view_center()), "{b:?}");
        // One undo step takes it all back.
        app.undo();
        assert_eq!(shape_count(&app), 0);
    }

    #[test]
    fn a_dropped_pdf_keeps_its_drop_point_while_asking_how_to_read_it() {
        use crate::ui::dialogs::Dialog;

        let (ctx, mut app) = setup();
        let dir = dir("pdf");
        let mut source = App::headless();
        source.import_path(&svg(&dir));
        let path = dir.join("square.pdf");
        std::fs::write(&path, tracedraw_io::pdf::document_to_pdf(source.doc())).expect("pdf");
        app.settings.formats.pdf_ask_text = true;
        let inside = app.canvas_rect.center() + egui::vec2(110.0, -70.0);
        let at = app.view.to_page(inside);
        frame_at(&ctx, &mut app, vec![path.clone()], false, Some(inside));
        assert!(matches!(app.dialog, Dialog::PdfText(_)), "{:?}", app.dialog);
        assert_eq!(shape_count(&app), 0, "waiting for the answer");

        app.view.pan(egui::vec2(35.0, 25.0));
        app.pdf_text_chosen = true;
        app.dialog = Dialog::None;
        app.import_pdf(&path);
        frame(&ctx, &mut app, Vec::new(), false);
        assert_eq!(shape_count(&app), 1, "{}", app.status);
        let bounds = app.selection_bounds().expect("import bounds");
        assert!(close(bounds.center(), at), "{bounds:?}");
        app.undo();
        assert_eq!(shape_count(&app), 0, "one undo step");
    }

    /// A `.tdraw` let go over the drawing window is imported into it like
    /// a `.cdr`, not opened in a tab of its own; over the menus it opens
    /// (#1142).
    #[test]
    fn a_tdraw_dropped_on_a_drawing_is_imported_into_it() {
        let (ctx, mut app) = setup();
        let dir = dir("tdraw");
        // A drawing of one square, saved as TraceDraw's own format.
        let mut other = App::headless();
        other.import_path(&svg(&dir));
        assert_eq!(shape_count(&other), 1);
        let tdraw = dir.join("square.tdraw");
        other.save_to(tdraw.clone());
        assert!(tdraw.is_file(), "{}", other.status);

        let docs = app.docs.len();
        let inside = app.canvas_rect.center();
        frame_at(&ctx, &mut app, vec![tdraw.clone()], false, Some(inside));
        assert_eq!(app.docs.len(), docs, "imported, no new tab");
        assert_eq!(shape_count(&app), 1, "{}", app.status);
        assert_eq!(app.selection.len(), 1, "what came is selected");
        let b = app.selection_bounds().expect("bounds");
        assert!(close(b.center(), app.view_center()), "{b:?}");
        app.undo();
        assert_eq!(shape_count(&app), 0, "one undo step");
        // Over the menus it still opens in a tab of its own.
        frame_at(
            &ctx,
            &mut app,
            vec![tdraw],
            false,
            Some(egui::pos2(5.0, 5.0)),
        );
        assert_eq!(app.docs.len(), docs + 1, "opened in a tab of its own");
    }

    #[test]
    fn without_a_drawing_a_drop_opens_the_file_and_a_picture_gets_a_new_drawing() {
        let (ctx, mut app) = setup();
        let dir = dir("open");
        app.show_welcome = true;
        let docs = app.docs.len();
        frame(&ctx, &mut app, vec![svg(&dir)], false);
        assert_eq!(app.docs.len(), docs + 1, "opened in a tab of its own");
        assert!(!app.show_welcome);
        assert_eq!(shape_count(&app), 1);

        app.show_welcome = true;
        frame(&ctx, &mut app, vec![png(&dir)], false);
        assert_eq!(app.docs.len(), docs + 2, "a new drawing");
        assert!(!app.show_welcome);
        assert_eq!(shape_count(&app), 1);
        let b = app.selection_bounds().expect("bounds");
        assert!(close(b.center(), app.page_rect().center()), "{b:?}");
    }

    #[test]
    fn several_files_dropped_on_the_welcome_screen_open_side_by_side() {
        let (ctx, mut app) = setup();
        let dir = dir("several");
        app.show_welcome = true;
        let docs = app.docs.len();
        frame(&ctx, &mut app, vec![svg(&dir), png(&dir)], false);
        assert_eq!(app.docs.len(), docs + 2, "each file in its own tab");
    }

    #[test]
    fn an_unknown_file_only_says_so_and_dragging_files_over_draws_the_hint() {
        let (ctx, mut app) = setup();
        let path = dir("unknown").join("notes.zip");
        std::fs::write(&path, b"PK").expect("zip");
        frame(&ctx, &mut app, vec![path], true);
        assert_eq!(shape_count(&app), 0);
        assert!(app.status.contains("notes.zip"), "{}", app.status);
        // Files held over the window keep it painting the hint.
        assert!(ctx.has_requested_repaint());
    }

    /// #3853: a drawing sent zipped (`sample.svg.zip`) and dropped opens
    /// as the drawing inside; the archive's other files are left.
    #[test]
    fn a_zipped_drawing_dropped_opens_as_the_drawing_inside() {
        let (ctx, mut app) = setup();
        let dir = dir("zipped");
        let svg = std::fs::read(svg(&dir)).expect("svg");
        let path = dir.join("sample.svg.zip");
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        zip.start_file("notes.txt", o).expect("txt");
        std::io::Write::write_all(&mut zip, b"hello").expect("write");
        zip.start_file("art/sample.svg", o).expect("svg");
        std::io::Write::write_all(&mut zip, &svg).expect("write");
        std::fs::write(&path, zip.finish().expect("zip").into_inner()).expect("zip file");
        let inside = super::unpack_drawings(&path);
        assert_eq!(inside.len(), 1, "{inside:?}");
        assert_eq!(
            inside[0].file_name().and_then(|n| n.to_str()),
            Some("sample.svg")
        );
        app.show_welcome = true;
        let docs = app.docs.len();
        frame(&ctx, &mut app, vec![path], false);
        assert_eq!(app.docs.len(), docs + 1, "{}", app.status);
        assert!(shape_count(&app) > 0);
    }

    /// #4435: a .cdr renamed `name.cdr.zip` to be sent is the drawing
    /// itself (a .cdr is a ZIP archive), opened as a .cdr; it held no
    /// drawing inside and did not open.
    #[test]
    fn a_cdr_sent_as_a_zip_opens_as_the_cdr() {
        let dir = dir("cdr-zip");
        let mut doc =
            tracedraw_core::Document::new("icons", tracedraw_core::geometry::Size::new(100.0, 100.0));
        let id = doc.ids_mut().shape();
        doc.pages[0].layers[0].shapes.push(tracedraw_core::Shape::new(
            id,
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        ));
        let bytes = tracedraw_cdr::write::document_to_cdr(&doc);
        for (name, inside) in [("icons.cdr.zip", "icons.cdr"), ("icons.zip", "icons.cdr")] {
            let path = dir.join(name);
            std::fs::write(&path, &bytes).expect("zip");
            let got = super::unpack_drawings(&path);
            assert_eq!(got.len(), 1, "{name}: {got:?}");
            assert_eq!(got[0].file_name().and_then(|n| n.to_str()), Some(inside));
            assert_eq!(std::fs::read(&got[0]).expect("copy"), bytes);
        }
        // File > Open of it opens the drawing.
        let mut app = App::headless();
        let docs = app.docs.len();
        app.open_path(dir.join("icons.cdr.zip"));
        for _ in 0..400 {
            if app.docs.len() > docs {
                break;
            }
            app.poll_opening();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.docs.len(), docs + 1, "{}", app.status);
    }

    /// #4496: several .cdr files opened at once (File > Open with Ctrl or
    /// Shift) each open in a tab; the second one dropped the first, read
    /// off the interface's thread.
    #[test]
    fn several_cdr_files_opened_at_once_all_open() {
        let dir = dir("cdr-many");
        let doc =
            tracedraw_core::Document::new("one", tracedraw_core::geometry::Size::new(100.0, 100.0));
        let bytes = tracedraw_cdr::write::document_to_cdr(&doc);
        let paths: Vec<PathBuf> = ["a.cdr", "b.cdr", "c.cdr"]
            .iter()
            .map(|n| {
                let p = dir.join(n);
                std::fs::write(&p, &bytes).expect("cdr");
                p
            })
            .collect();
        let mut app = App::headless();
        let docs = app.docs.len();
        for p in &paths {
            app.open_path(p.clone());
        }
        for _ in 0..1200 {
            if app.docs.len() >= docs + 3 {
                break;
            }
            app.poll_opening();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.docs.len(), docs + 3, "{}", app.status);
    }

    /// #2686: on Windows a drop (or the drag leaving) could fail to reach
    /// the program; the files stayed listed as hovered and the drop frame
    /// came back at every later click. Once the buttons have been up a
    /// moment with the same files hovered, the drag is over: its files
    /// count as let go, once, and the frame stays away; a drop coming in
    /// late is not taken again.
    #[test]
    fn a_file_drag_whose_drop_is_lost_ends_once_the_buttons_are_up() {
        let a = vec![PathBuf::from("a.svg")];
        let mut d = FileDrag::default();
        // Dragged over with the button held: the frame shows.
        assert!(d.step(&a, false, true, 0.0).is_empty());
        assert!(d.showing() && !d.waiting());
        // Let go: the frame goes at once, the drop is awaited a moment.
        assert!(d.step(&a, false, false, 1.0).is_empty());
        assert!(!d.showing() && d.waiting());
        assert!(d
            .step(&a, false, false, 1.0 + LOST_DROP_WAIT / 2.0)
            .is_empty());
        // No drop came: the files count as let go, once.
        assert_eq!(d.step(&a, false, false, 1.0 + LOST_DROP_WAIT), a);
        assert!(d.step(&a, false, false, 3.0).is_empty());
        // A later click or drag with the stale files listed shows no frame.
        assert!(d.step(&a, false, true, 4.0).is_empty());
        assert!(!d.showing() && !d.waiting());
        // The real drop coming in late is not taken twice.
        assert!(d.late_drop(&a, 4.5));
        assert!(!d.late_drop(&a, 4.6));
        // A drop that does come in time ends the drag as before.
        let mut d = FileDrag::default();
        d.step(&a, false, true, 0.0);
        d.step(&a, false, false, 0.1);
        assert!(d.step(&a, true, false, 0.2).is_empty());
        assert!(d.step(&[], false, false, 5.0).is_empty());
        // A button pressed again before the wait is out keeps it a drag.
        let mut d = FileDrag::default();
        d.step(&a, false, false, 0.0);
        d.step(&a, false, true, 0.3);
        assert!(d.step(&a, false, false, 0.6).is_empty());
        assert!(d.waiting());
        // Other files: a new drag.
        let b = vec![PathBuf::from("b.png")];
        assert!(d.step(&b, false, true, 0.7).is_empty());
        assert!(d.showing());
    }

    /// #2940: after a lost drop its files stay listed as hovered, ahead of
    /// the next drag's own, until a drop or a leave reaches the program.
    /// They are not let go again: a file dropped and then deleted came
    /// back with every later drop until TraceDraw was restarted.
    #[test]
    fn a_lost_drops_files_still_listed_do_not_come_back_with_the_next() {
        let a = PathBuf::from("a.svg");
        let b = PathBuf::from("b.png");
        let mut d = FileDrag::default();
        d.step(&[a.clone()], false, true, 0.0);
        d.step(&[a.clone()], false, false, 0.1);
        assert_eq!(d.step(&[a.clone()], false, false, 1.0), [a.clone()]);
        // Still listed alone: no frame, nothing let go.
        assert!(d.step(&[a.clone()], false, true, 2.0).is_empty());
        assert!(!d.showing());
        // The next drag lists its file after the old one.
        let both = vec![a.clone(), b.clone()];
        assert!(d.step(&both, false, true, 3.0).is_empty());
        assert!(d.showing());
        assert_eq!(d.fresh(&both), [b.clone()]);
        d.step(&both, false, false, 3.1);
        assert_eq!(d.step(&both, false, false, 4.0), [b.clone()]);
        // A third drag, of the first file again, lets that go.
        let again = vec![a.clone(), b.clone(), a.clone()];
        d.step(&again, false, true, 5.0);
        assert!(d.showing());
        d.step(&again, false, false, 5.1);
        assert_eq!(d.step(&again, false, false, 6.0), [a.clone()]);
        // A drop that reaches the program ends it all.
        assert!(d.step(&again, true, false, 7.0).is_empty());
        assert_eq!(d.fresh(&again), again.as_slice());
    }

    /// #2686: the files of a lost drop let go over the drawing window are
    /// imported there; let go outside the window nothing happens.
    #[test]
    fn a_lost_drop_over_the_drawing_imports_and_outside_does_nothing() {
        let (ctx, mut app) = setup();
        let dir = dir("lost");
        let file = svg(&dir);
        let inside = app.canvas_rect.center() + egui::vec2(93.0, -54.0);
        frame_at(&ctx, &mut app, Vec::new(), false, Some(inside));
        let before = shape_count(&app);
        app.drop_lost(&ctx, std::slice::from_ref(&file));
        assert_eq!(shape_count(&app), before + 1, "imported into the drawing");
        let bounds = app.selection_bounds().expect("import bounds");
        assert!(app.view.to_screen(bounds.center()).distance(inside) < 0.1);
        frame_at(
            &ctx,
            &mut app,
            Vec::new(),
            false,
            Some(egui::pos2(-50.0, -50.0)),
        );
        app.drop_lost(&ctx, std::slice::from_ref(&file));
        assert_eq!(shape_count(&app), before + 1, "nothing outside the window");
    }
}
