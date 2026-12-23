//! Insert Object > Embed File (#4491): any file (a spreadsheet, a text,
//! a document of another program) kept inside the drawing. An object
//! shows it, a box with the file's name; a double click on it (or Open
//! Embedded File) writes the file out and opens it with the system's
//! program for its kind, and saving it there puts the new file back in
//! the drawing. The drawing keeps the file as it was last saved; what the
//! other program shows is not drawn on the page.

use std::path::{Path, PathBuf};

use tracedraw_core::{
    Color, Command, EmbeddedFile, Fill, Point, Rect, Shape, ShapeId, ShapeKind,
};

use crate::app::App;
use crate::i18n::{tr, trf};

/// The largest file kept inside a drawing, bytes.
pub const MAX_EMBEDDED: usize = 64 * 1024 * 1024;

/// The size of the object that shows an embedded file, mm.
const BOX_W: f64 = 50.0;
const BOX_H: f64 = 20.0;

/// An embedded file out for editing: where it was written and when it
/// last changed, watched until the object or the file is gone.
#[derive(Debug, Clone)]
pub struct EmbeddedOut {
    pub shape: ShapeId,
    pub path: PathBuf,
    pub modified: Option<std::time::SystemTime>,
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// A file name that is safe to write: the last part of `name` with the
/// characters file systems refuse left out.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let s: String = base
        .chars()
        .filter(|c| !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

impl App {
    /// Insert Object > Embed File: pick any file and keep it inside the
    /// drawing.
    pub fn embed_file(&mut self) {
        crate::files::Dialog::new().pick_file(self, |app, path| {
            match crate::files::read(&path) {
                Ok(bytes) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "file".into());
                    app.embed_file_bytes(&name, bytes);
                }
                Err(e) => app.status = e.to_string(),
            }
        });
    }

    /// Keep the file `name` with bytes `bytes` inside the drawing, shown
    /// by a new object at the middle of the view (one undo step); the
    /// object comes selected.
    pub fn embed_file_bytes(&mut self, name: &str, bytes: Vec<u8>) -> Option<ShapeId> {
        if bytes.len() > MAX_EMBEDDED {
            self.status = trf("status.embed_too_big", &[("name", name)]);
            return None;
        }
        let layer = self.active_layer()?;
        let c = self.view_center();
        let id = self.engine.new_shape_id();
        let rect_id = self.engine.new_shape_id();
        let text_id = self.engine.new_shape_id();
        let mut frame = Shape::new(
            rect_id,
            ShapeKind::Rect {
                rect: Rect::new(c.x - BOX_W / 2.0, c.y - BOX_H / 2.0, c.x + BOX_W / 2.0, c.y + BOX_H / 2.0),
                radius: 2.0,
                corners: None,
            },
        );
        frame.fill = Fill::Solid(Color::rgb8(237, 242, 250));
        let size_pt = 11.0;
        let mut label = Shape::new(
            text_id,
            ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new(name, "Inter", size_pt)],
                origin: Point::new(c.x, c.y - size_pt / 72.0 * 25.4 * 0.35),
                frame: None,
                align: tracedraw_core::TextAlign::Center,
                para: Default::default(),
                on_path: None,
            },
        );
        label.fill = Fill::Solid(Color::BLACK);
        label.stroke = None;
        let mut group = Shape::new(
            id,
            ShapeKind::Group {
                children: vec![frame, label],
            },
        );
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(name.to_string());
        let mut metadata = self.doc().metadata.clone();
        metadata.embedded_files.push(EmbeddedFile {
            shape: id,
            name: name.to_string(),
            data: bytes.into(),
        });
        let cmds = [Command::AddShape { layer, shape: group }, Command::SetMetadata { metadata }];
        match self.engine.run_batch("Embed File", &cmds) {
            Ok(_) => {
                self.select(vec![id]);
                self.status = trf("status.embedded_file", &[("name", name)]);
                Some(id)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }

    /// The embedded file object `id` shows, when it shows one.
    pub fn embedded_file(&self, id: ShapeId) -> Option<&EmbeddedFile> {
        self.doc().metadata.embedded_file(id)
    }

    /// The selected object that shows an embedded file.
    pub fn selected_embedded(&self) -> Option<ShapeId> {
        match self.selection.as_slice() {
            [id] if self.embedded_file(*id).is_some() => Some(*id),
            _ => None,
        }
    }

    /// Open the file object `id` keeps with the system's program for its
    /// kind; false when it keeps none. Saving it there brings the new
    /// file in (`watch_embedded_files`).
    pub fn open_embedded(&mut self, id: ShapeId) -> bool {
        let Some(f) = self.embedded_file(id).cloned() else {
            return false;
        };
        if crate::files::WEB {
            self.status = tr("status.not_in_browser");
            return true;
        }
        let path = match self.write_embedded(&f) {
            Ok(p) => p,
            Err(e) => {
                self.status = e;
                return true;
            }
        };
        self.embedded_out.retain(|o| o.shape != id);
        self.embedded_out.push(EmbeddedOut {
            shape: id,
            path: path.clone(),
            modified: modified(&path),
        });
        self.status = match open(&path) {
            Ok(()) => trf("status.embedded_opened", &[("name", &f.name)]),
            Err(e) => e,
        };
        true
    }

    fn write_embedded(&self, f: &EmbeddedFile) -> Result<PathBuf, String> {
        #[cfg(not(target_arch = "wasm32"))]
        let dir = crate::settings::work_dir("tracedraw-embedded");
        #[cfg(target_arch = "wasm32")]
        let dir = PathBuf::from("tracedraw-embedded");
        let dir = dir.join(f.shape.0.to_string());
        let path = dir.join(safe_name(&f.name));
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, &f.data[..]))
            .map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Embedded File > Save As: write the file object `id` keeps where
    /// the user picks.
    pub fn save_embedded_as(&mut self, id: ShapeId) {
        let Some(f) = self.embedded_file(id).cloned() else {
            return;
        };
        let data: Vec<u8> = f.data.clone().into();
        crate::files::Dialog::new()
            .set_file_name(safe_name(&f.name))
            .save_bytes(self, data);
    }

    /// Each second (with the linked pictures): an embedded file saved in
    /// its program goes back into the drawing, one undo step. A file still
    /// being written is tried again the next time; the watch ends when the
    /// object or the file is gone.
    pub fn watch_embedded_files(&mut self) {
        if self.embedded_out.is_empty() {
            return;
        }
        let mut out = std::mem::take(&mut self.embedded_out);
        out.retain(|o| self.embedded_file(o.shape).is_some() && o.path.exists());
        for o in &mut out {
            let now = modified(&o.path);
            if now.is_none() || now == o.modified {
                continue;
            }
            let Ok(bytes) = std::fs::read(&o.path) else {
                continue;
            };
            o.modified = now;
            self.update_embedded(o.shape, bytes);
        }
        self.embedded_out = out;
    }

    /// Object `id` keeps `bytes` as its file from now on (one undo step);
    /// false when it keeps no file or the bytes are the same.
    pub fn update_embedded(&mut self, id: ShapeId, bytes: Vec<u8>) -> bool {
        let mut metadata = self.doc().metadata.clone();
        let Some(f) = metadata.embedded_files.iter_mut().find(|f| f.shape == id) else {
            return false;
        };
        if f.data == bytes {
            return false;
        }
        f.data = bytes.into();
        let name = f.name.clone();
        match self
            .engine
            .run_with_label(&Command::SetMetadata { metadata }, "Update Embedded File")
        {
            Ok(_) => {
                self.status = trf("status.embedded_updated", &[("name", &name)]);
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }
}

#[cfg(not(test))]
fn open(path: &Path) -> Result<(), String> {
    crate::export::open_with_system(path)
}

/// Tests open nothing.
#[cfg(test)]
fn open(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_embedded_file_is_kept_opened_and_saved_back() {
        let mut app = App::headless();
        let id = app.embed_file_bytes("notes.txt", b"first".to_vec()).expect("embedded");
        assert_eq!(app.selection, vec![id]);
        assert_eq!(app.selected_embedded(), Some(id));
        assert_eq!(&app.embedded_file(id).expect("file").data[..], b"first");
        assert!(app.open_embedded(id));
        let path = app.embedded_out[0].path.clone();
        assert_eq!(std::fs::read(&path).expect("written"), b"first");
        assert!(app.update_embedded(id, b"second".to_vec()));
        assert_eq!(&app.embedded_file(id).expect("file").data[..], b"second");
        app.undo();
        assert_eq!(&app.embedded_file(id).expect("file").data[..], b"first");
        app.undo();
        assert!(app.embedded_file(id).is_none());
        assert!(app.doc().find_shape(id).is_none());
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }

    #[test]
    fn embedded_files_are_written_under_a_safe_name() {
        assert_eq!(safe_name("../a:b?.xlsx"), "ab.xlsx");
        assert_eq!(safe_name("C:\\x\\Report.docx"), "Report.docx");
        assert_eq!(safe_name("..."), "file");
    }
}
