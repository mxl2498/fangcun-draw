//! Q01 Quick Start home: four ways to begin a job and a local,
//! non-sensitive order draft that comes back on the next start.
//!
//! The draft keeps only the entry, a short title, the current stage, the
//! open questions and the drawing it works on. It holds no keys, tokens,
//! prices or personal data, and resuming it only reopens a local file:
//! nothing is sent and nothing is charged.

use crate::app::{App, DockerTab};
use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The draft file kept in the settings folder.
pub const DRAFT_FILE: &str = "order-draft.json";
/// The only draft layout this build reads; another version is refused.
pub const DRAFT_VERSION: u32 = 1;

/// The four ways into a job on the Quick Start home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    /// 描述需求: say what to make in a sentence.
    #[default]
    Describe,
    /// 导入表格: read names and numbers from a table.
    ImportTable,
    /// 处理现有稿: open an old drawing and keep working on it.
    ExistingDrawing,
    /// 继续上次任务: return to the last order draft.
    ResumeLast,
}

impl Entry {
    pub fn label(self) -> String {
        match self {
            Entry::Describe => tr("quick_start.describe"),
            Entry::ImportTable => tr("quick_start.import_table"),
            Entry::ExistingDrawing => tr("quick_start.existing"),
            Entry::ResumeLast => tr("quick_start.resume"),
        }
    }

    pub fn hint(self) -> String {
        match self {
            Entry::Describe => tr("quick_start.describe_hint"),
            Entry::ImportTable => tr("quick_start.import_table_hint"),
            Entry::ExistingDrawing => tr("quick_start.existing_hint"),
            Entry::ResumeLast => tr("quick_start.resume_hint"),
        }
    }
}

/// What the Quick Start home should do after an entry is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryAction {
    /// A blank drawing is open; the assistant panel is ready for a request.
    BlankDrawing,
    /// Ask the user for a file with the open dialog.
    ChooseFile,
    /// Nothing more to open: the draft card stays on the home.
    None,
}

/// A local, non-sensitive order draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderDraft {
    pub version: u32,
    pub entry: Entry,
    pub title: String,
    pub stage: String,
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
}

impl OrderDraft {
    /// A fresh draft for `entry`: its title, its first stage and the one
    /// question that entry starts with.
    pub fn new(entry: Entry) -> Self {
        let label = entry.label();
        Self {
            version: DRAFT_VERSION,
            entry,
            title: trf("quick_start.draft_name", &[("entry", &label)]),
            stage: label,
            open_questions: vec![entry.hint()],
            source: None,
        }
    }
}

/// Where the draft lives inside the settings folder.
pub fn draft_path(dir: &Path) -> PathBuf {
    dir.join(DRAFT_FILE)
}

/// Read the draft saved in `dir`. A missing, unreadable or differently
/// versioned file gives `None` and is left untouched.
pub fn load(dir: &Path) -> Option<OrderDraft> {
    let text = std::fs::read_to_string(draft_path(dir)).ok()?;
    let draft: OrderDraft = serde_json::from_str(&text).ok()?;
    (draft.version == DRAFT_VERSION).then_some(draft)
}

/// Write the draft to `dir`, replacing the old one in one step.
pub fn save(dir: &Path, draft: &OrderDraft) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(draft).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!("{DRAFT_FILE}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, draft_path(dir))
}

/// Forget the draft in `dir`.
pub fn clear(dir: &Path) {
    let _ = std::fs::remove_file(draft_path(dir));
}

/// Check the draft again when it is resumed: the version must be one
/// this build reads and the source drawing, when recorded, must still be
/// there. A missing source becomes an open question rather than a silent
/// failure. True when everything needed is still present.
pub fn revalidate(draft: &mut OrderDraft) -> bool {
    if draft.version != DRAFT_VERSION {
        return false;
    }
    let Some(source) = draft.source.clone() else {
        return true;
    };
    if Path::new(&source).is_file() {
        return true;
    }
    let question = trf("quick_start.source_missing", &[("path", &source)]);
    if !draft.open_questions.contains(&question) {
        draft.open_questions.push(question);
    }
    false
}

impl App {
    /// Where the order draft lives: the folder a test chose, else the
    /// app's settings folder.
    pub fn draft_dir(&self) -> Option<PathBuf> {
        self.order_draft_dir
            .clone()
            .or_else(crate::settings::config_dir)
    }

    /// Read the draft from disk into the home page's state.
    pub fn reload_order_draft(&mut self) {
        self.order_draft = self.draft_dir().and_then(|dir| load(&dir));
    }

    fn store_order_draft(&mut self, draft: OrderDraft) {
        if let Some(dir) = self.draft_dir() {
            let _ = save(&dir, &draft);
        }
        self.order_draft = Some(draft);
    }

    /// Forget the order draft on disk and on the home page.
    pub fn clear_order_draft(&mut self) {
        if let Some(dir) = self.draft_dir() {
            clear(&dir);
        }
        self.order_draft = None;
    }

    /// Start from one of the four Quick Start entries (Q01).
    pub fn begin_order_entry(&mut self, entry: Entry) -> EntryAction {
        match entry {
            Entry::ResumeLast => {
                self.resume_last_order();
                EntryAction::None
            }
            Entry::Describe => {
                let mut draft = OrderDraft::new(entry);
                self.new_document();
                if self.settings.assistant_panel {
                    self.open_docker(DockerTab::Assistant);
                }
                draft.source = self.file.as_ref().map(|p| p.to_string_lossy().into_owned());
                self.store_order_draft(draft);
                EntryAction::BlankDrawing
            }
            Entry::ImportTable | Entry::ExistingDrawing => {
                self.store_order_draft(OrderDraft::new(entry));
                EntryAction::ChooseFile
            }
        }
    }

    /// Remember the drawing the user picked for a draft that has none yet.
    pub fn attach_chosen_source(&mut self) {
        let Some(path) = self.file.clone() else {
            return;
        };
        let Some(mut draft) = self.order_draft.clone() else {
            return;
        };
        let source = path.to_string_lossy().into_owned();
        if draft.source.as_deref() == Some(source.as_str()) {
            return;
        }
        draft.source = Some(source);
        self.store_order_draft(draft);
    }

    /// Resume the last order: check its version and source again, reopen
    /// the drawing when it is still there, and keep the draft on the home
    /// page. True when the drawing was reopened.
    pub fn resume_last_order(&mut self) -> bool {
        let Some(dir) = self.draft_dir() else {
            self.order_draft = None;
            return false;
        };
        let Some(mut draft) = load(&dir) else {
            self.order_draft = None;
            return false;
        };
        revalidate(&mut draft);
        let _ = save(&dir, &draft);
        let source = draft.source.clone();
        self.order_draft = Some(draft);
        if let Some(source) = source {
            let path = PathBuf::from(source);
            if path.is_file() {
                self.open_path(path);
                self.status = tr("quick_start.resumed");
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, DockerTab};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tracedraw-quick-start-{tag}-{}-{}",
            std::process::id(),
            crate::recovery::new_id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_draft_round_trips_through_the_settings_folder() {
        let dir = scratch("roundtrip");
        let mut draft = OrderDraft::new(Entry::ImportTable);
        draft.source = Some("C:/work/names.csv".into());
        save(&dir, &draft).expect("saved");
        assert!(draft_path(&dir).is_file());
        assert_eq!(load(&dir), Some(draft.clone()));
        // The stored JSON is plain text and carries no secret fields.
        let text = std::fs::read_to_string(draft_path(&dir)).unwrap();
        for word in ["key", "token", "secret", "password", "authorization"] {
            assert!(
                !text.to_ascii_lowercase().contains(word),
                "{word} in {text}"
            );
        }
        clear(&dir);
        assert_eq!(load(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_draft_of_another_version_is_refused_and_left_alone() {
        let dir = scratch("version");
        std::fs::write(
            draft_path(&dir),
            r#"{"version": 99, "entry": "describe", "title": "x", "stage": "s", "open_questions": []}"#,
        )
        .unwrap();
        assert_eq!(load(&dir), None);
        assert!(draft_path(&dir).is_file(), "the file was not touched");
        let mut draft = OrderDraft::new(Entry::Describe);
        draft.version = 99;
        assert!(!revalidate(&mut draft));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resuming_checks_the_source_and_turns_a_missing_one_into_a_question() {
        let dir = scratch("missing");
        let mut draft = OrderDraft::new(Entry::ExistingDrawing);
        draft.source = Some(dir.join("gone.tdraw").to_string_lossy().into_owned());
        save(&dir, &draft).unwrap();
        let mut app = App::headless();
        app.order_draft_dir = Some(dir.clone());
        app.reload_order_draft();
        assert_eq!(app.order_draft.as_ref(), Some(&draft));
        assert!(!app.resume_last_order(), "nothing to reopen");
        let back = app.order_draft.clone().expect("draft kept");
        assert!(
            back.open_questions.iter().any(|q| q.contains("gone.tdraw")),
            "{:?}",
            back.open_questions
        );
        // A second resume does not add the same question twice.
        app.resume_last_order();
        assert_eq!(
            app.order_draft.as_ref().unwrap().open_questions.len(),
            back.open_questions.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_describe_entry_opens_a_blank_drawing_and_keeps_a_draft() {
        let dir = scratch("describe");
        let mut app = App::headless();
        app.order_draft_dir = Some(dir.clone());
        app.settings.assistant_panel = true;
        assert_eq!(
            app.begin_order_entry(Entry::Describe),
            EntryAction::BlankDrawing
        );
        assert!(!app.show_welcome, "the blank drawing is in sight");
        assert!(app.docker_open(DockerTab::Assistant), "the panel is ready");
        let draft = app.order_draft.clone().expect("draft kept");
        assert_eq!(draft.entry, Entry::Describe);
        assert_eq!(load(&dir), Some(draft));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picked_file_is_recorded_on_the_draft_and_resume_reopens_it() {
        let dir = scratch("resume");
        let drawing = dir.join("old.tdraw");
        let mut old = App::headless();
        old.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(1.0, 2.0, 11.0, 12.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape");
        old.save_to(drawing.clone());

        let mut app = App::headless();
        app.order_draft_dir = Some(dir.clone());
        assert_eq!(
            app.begin_order_entry(Entry::ExistingDrawing),
            EntryAction::ChooseFile
        );
        app.file = Some(drawing.clone());
        app.attach_chosen_source();
        let draft = app.order_draft.clone().expect("draft");
        assert_eq!(
            draft.source.as_deref(),
            Some(drawing.to_string_lossy().as_ref())
        );

        // A fresh start reads the draft back and reopens the drawing.
        let mut again = App::headless();
        again.order_draft_dir = Some(dir.clone());
        again.reload_order_draft();
        assert_eq!(
            again.order_draft.as_ref().map(|d| d.entry),
            Some(Entry::ExistingDrawing)
        );
        assert!(again.resume_last_order(), "the source drawing reopened");
        assert_eq!(again.file, Some(drawing));
        assert!(!again.show_welcome);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_the_draft_removes_it_from_disk_and_the_home() {
        let dir = scratch("clear");
        let mut app = App::headless();
        app.order_draft_dir = Some(dir.clone());
        app.begin_order_entry(Entry::ImportTable);
        assert!(draft_path(&dir).is_file());
        app.clear_order_draft();
        assert!(app.order_draft.is_none());
        assert!(!draft_path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
