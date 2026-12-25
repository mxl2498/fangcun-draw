//! Proof copy (B09): save the current page as a PDF at a new path.
//!
//! The drawing's own file is never written to: the proof goes to the new
//! path chosen, the original file's SHA-256 is read before and after,
//! and the document, its history and its save state stay as they were.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::dialogs::{ExportState, EXPORT_FORMATS};

/// What a saved proof copy reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedProof {
    /// The file written (the chosen path with `.pdf`).
    pub path: PathBuf,
    /// The page saved, counted from 1.
    pub page: usize,
    /// How many pages the drawing has.
    pub pages: usize,
    /// The size of the file written.
    pub bytes: u64,
    /// The drawing's own file, when it had one on disk.
    pub original: Option<PathBuf>,
    /// The original file's SHA-256 before and after the export.
    pub before: Option<String>,
    pub after: Option<String>,
}

impl SavedProof {
    /// Whether the original drawing file is byte for byte what it was.
    pub fn original_unchanged(&self) -> bool {
        self.before == self.after
    }
}

/// Why a proof copy was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofError {
    /// No drawing is open (the welcome screen).
    NoDrawing,
    /// The chosen path is the drawing's own file.
    SameAsOriginal,
    /// A file is already there: a proof copy never overwrites one.
    Exists(PathBuf),
    /// The export or the write failed; the message says why.
    Failed(String),
}

impl ProofError {
    /// The words the panel and the status line show.
    pub fn message(&self) -> String {
        match self {
            ProofError::NoDrawing => tr("assistant.proof_err_no_drawing"),
            ProofError::SameAsOriginal => tr("assistant.proof_err_same_file"),
            ProofError::Exists(path) => trf(
                "assistant.proof_err_exists",
                &[("path", &path.display().to_string())],
            ),
            ProofError::Failed(error) => trf("assistant.proof_err_failed", &[("error", error)]),
        }
    }
}

/// The last proof copy saved or refused, shown in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofOutcome {
    Saved(SavedProof),
    Failed(ProofError),
}

/// The PDF format's place in [`EXPORT_FORMATS`].
pub fn pdf_format() -> usize {
    EXPORT_FORMATS
        .iter()
        .position(|(_, ext)| *ext == "pdf")
        .unwrap_or(1)
}

/// The export choices a proof copy uses: PDF, the current page alone.
pub fn proof_state() -> ExportState {
    ExportState {
        format: pdf_format(),
        all_pages: false,
        selection_only: false,
        all_objects: false,
        spreads: false,
        bleed_mm: 0.0,
        ..Default::default()
    }
}

/// The chosen path as a PDF: `.pdf` added when it has another extension
/// (`name.txt` becomes `name.txt.pdf`) or none.
pub fn pdf_path(chosen: &Path) -> PathBuf {
    match chosen.extension().filter(|e| !e.is_empty()) {
        Some(ext) if ext.eq_ignore_ascii_case("pdf") => chosen.to_path_buf(),
        Some(_) => {
            let mut name = chosen.as_os_str().to_os_string();
            name.push(".pdf");
            PathBuf::from(name)
        }
        None => chosen.with_extension("pdf"),
    }
}

/// A name to offer for the proof copy in `dir`: the drawing's stem with
/// the proof suffix, numbered when that name is taken.
pub fn suggested_name(app: &App, dir: Option<&Path>) -> String {
    let stem = app.export_stem();
    let base = trf("assistant.proof_default_name", &[("stem", &stem)]);
    let taken = |name: &str| {
        dir.map(|d| d.join(name))
            .map(|p| crate::files::exists(&p))
            .unwrap_or(false)
    };
    if !taken(&base) {
        return base;
    }
    let (head, tail) = match base.rsplit_once(".pdf") {
        Some((head, _)) => (head.to_string(), ".pdf".to_string()),
        None => (base.clone(), String::new()),
    };
    for number in 2..1000 {
        let name = format!("{head}-{number}{tail}");
        if !taken(&name) {
            return name;
        }
    }
    base
}

/// The SHA-256 of a file, in lower-case hex; `None` when it cannot be read.
pub fn file_hash(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut hash = Sha256::new();
    hash.update(&bytes);
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Save the current page as a PDF proof copy at `chosen`, a new path.
///
/// Refuses the drawing's own file, a path already holding a file (T09)
/// and any write that fails; the original file is hashed before and
/// after so the caller can show that it did not change.
pub fn save_proof(app: &mut App, chosen: &Path) -> Result<SavedProof, ProofError> {
    if !app.drawing_shown() || app.doc().pages.is_empty() {
        return Err(ProofError::NoDrawing);
    }
    let path = pdf_path(chosen);
    let original = app.file.clone();
    if let Some(file) = original.as_deref() {
        let source = crate::files::canonical(file);
        if crate::files::same_path(&source, &crate::files::canonical(chosen))
            || crate::files::same_path(&source, &crate::files::canonical(&path))
        {
            return Err(ProofError::SameAsOriginal);
        }
    }
    if crate::files::exists(&path) {
        return Err(ProofError::Exists(path));
    }
    let before = original
        .as_deref()
        .filter(|p| p.exists())
        .and_then(file_hash);
    let st = proof_state();
    let (doc, _) = crate::export::export_document(app, &st);
    let work = crate::export::prepare_export_document(app, &path, &st, doc);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        app.settings.last_export_dir = Some(dir.to_path_buf());
    }
    work.run(&std::sync::atomic::AtomicUsize::new(0))
        .map_err(ProofError::Failed)?;
    let after = original
        .as_deref()
        .filter(|p| p.exists())
        .and_then(file_hash);
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(SavedProof {
        path,
        page: app.page_index() + 1,
        pages: app.doc().pages.len(),
        bytes,
        original,
        before,
        after,
    })
}

/// The sentence the panel and the status line show for a saved proof.
pub fn saved_message(saved: &SavedProof) -> String {
    trf(
        "assistant.proof_saved",
        &[
            ("path", &saved.path.display().to_string()),
            ("page", &saved.page.to_string()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeKind;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tracedraw-proof-{tag}-{}-{}",
            std::process::id(),
            crate::recovery::new_id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn rect(app: &mut App) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    #[test]
    fn u08_offline_edit_imposition_and_pdf_stay_local() {
        let mut app = App::headless();
        app.set_ai_enabled(false);
        let id = rect(&mut app);
        app.select(vec![id]);
        let before = app.selection_bounds().expect("selected");
        app.nudge(tracedraw_core::geometry::Vec2::new(3.0, 0.0));
        assert!(app.selection_bounds().expect("moved").x0 > before.x0);
        app.add_page();
        rect(&mut app);
        let state = crate::ui::dialogs::PrintState {
            all_pages: true,
            range: 0,
            layout_kind: 1,
            cols: 2,
            rows: 1,
            ..Default::default()
        };
        assert_eq!(app.doc().pages.len(), 2);
        let sheets = crate::export::print_sheets(&app, &state);
        assert_eq!(sheets.pages.len(), 1);
        let dir = temp_dir("offline");
        let saved = save_proof(&mut app, &dir.join("sample.pdf")).expect("local PDF");
        assert!(std::fs::read(saved.path).expect("PDF").starts_with(b"%PDF-"));
        assert!(app.ai.sent.is_empty() && app.ai_image.sent.is_empty());
        assert!(app.ai_vectorize.sent.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_proof_copy_is_the_current_page_pdf_and_leaves_the_original_untouched() {
        let dir = temp_dir("save");
        let original = dir.join("poster.tdraw");
        let original_bytes = b"original drawing bytes, never rewritten".to_vec();
        std::fs::write(&original, &original_bytes).expect("write original");

        let mut app = App::headless();
        app.file = Some(original.clone());
        rect(&mut app);
        app.add_page();
        rect(&mut app);
        assert_eq!(app.page_index(), 1, "the second page is current");
        let revision = app.engine.revision();
        let dirty = app.engine.is_dirty();

        let target = dir.join("poster-proof");
        let saved = save_proof(&mut app, &target).expect("proof saved");
        assert_eq!(saved.path, dir.join("poster-proof.pdf"));
        assert_eq!(saved.page, 2);
        assert_eq!(saved.pages, 2);
        assert!(saved.bytes > 0);
        assert!(saved.original_unchanged(), "original hash must not change");
        assert_eq!(saved.before, file_hash(&original));
        assert_eq!(saved.after, saved.before);
        assert_eq!(std::fs::read(&original).expect("original"), original_bytes);
        assert_eq!(file_hash(&original), Some(hash_bytes(&original_bytes)));
        // The PDF holds the current page alone.
        let bytes = std::fs::read(&saved.path).expect("proof file");
        assert!(bytes.starts_with(b"%PDF"));
        let mut ids = tracedraw_core::id::IdSource::default();
        let imported = tracedraw_io::pdf_import::parse(&bytes, &mut ids).expect("parse proof");
        assert_eq!(imported.pages.len(), 1);
        // The document, its history and its save state stay as they were.
        assert_eq!(app.file, Some(original));
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.is_dirty(), dirty);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_proof_copy_refuses_an_existing_file_and_the_original_file() {
        let dir = temp_dir("refuse");
        let original = dir.join("drawing.tdraw");
        std::fs::write(&original, b"the drawing").expect("write original");
        let mut app = App::headless();
        app.file = Some(original.clone());
        rect(&mut app);

        // The drawing's own path: refused, the original stays.
        assert_eq!(
            save_proof(&mut app, &original),
            Err(ProofError::SameAsOriginal)
        );
        assert_eq!(std::fs::read(&original).expect("original"), b"the drawing");

        // A file already there: refused, nothing overwritten (T09).
        let taken = dir.join("taken.pdf");
        std::fs::write(&taken, b"old proof").expect("write taken");
        assert_eq!(
            save_proof(&mut app, &taken),
            Err(ProofError::Exists(taken.clone()))
        );
        assert_eq!(std::fs::read(&taken).expect("taken"), b"old proof");
        assert_eq!(std::fs::read(&original).expect("original"), b"the drawing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_proof_copy_fails_cleanly_when_the_folder_cannot_be_written() {
        let dir = temp_dir("nowrite");
        let original = dir.join("drawing.tdraw");
        std::fs::write(&original, b"the drawing").expect("write original");
        let mut app = App::headless();
        app.file = Some(original.clone());
        rect(&mut app);
        let revision = app.engine.revision();

        // A folder that does not exist: the write fails, no false success.
        let missing = dir.join("no-such-folder").join("proof.pdf");
        match save_proof(&mut app, &missing) {
            Err(ProofError::Failed(message)) => assert!(!message.is_empty()),
            other => panic!("expected a write failure, got {other:?}"),
        }
        assert!(!missing.exists(), "no file was written");
        assert_eq!(std::fs::read(&original).expect("original"), b"the drawing");
        assert_eq!(app.engine.revision(), revision);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_suggested_proof_name_avoids_taken_names() {
        let dir = temp_dir("name");
        let mut app = App::headless();
        rect(&mut app);
        let first = suggested_name(&app, Some(&dir));
        assert!(first.ends_with(".pdf"), "{first}");
        std::fs::write(dir.join(&first), b"taken").expect("write first");
        let second = suggested_name(&app, Some(&dir));
        assert_ne!(second, first);
        assert!(second.ends_with(".pdf"), "{second}");
        assert!(!dir.join(&second).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_chosen_path_always_ends_in_pdf() {
        assert_eq!(pdf_path(Path::new("poster")), PathBuf::from("poster.pdf"));
        assert_eq!(
            pdf_path(Path::new("poster.txt")),
            PathBuf::from("poster.txt.pdf")
        );
        assert_eq!(
            pdf_path(Path::new("poster.PDF")),
            PathBuf::from("poster.PDF")
        );
        assert_eq!(
            pdf_path(Path::new("poster.pdf")),
            PathBuf::from("poster.pdf")
        );
    }

    #[test]
    fn no_proof_copy_is_made_on_the_welcome_screen() {
        let dir = temp_dir("welcome");
        let mut app = App::headless();
        app.show_welcome = true;
        let target = dir.join("proof.pdf");
        assert_eq!(save_proof(&mut app, &target), Err(ProofError::NoDrawing));
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn hash_bytes(bytes: &[u8]) -> String {
        let mut hash = Sha256::new();
        hash.update(bytes);
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}
