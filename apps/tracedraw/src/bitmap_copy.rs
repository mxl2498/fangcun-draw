//! Manual round trip: never register the working file with the link watcher.
use crate::app::App;
use crate::assistant::snapshot::SelectionSnapshot;
use crate::i18n::{tr, trf};
use std::path::{Path, PathBuf};

pub(crate) fn available(app: &App) -> bool {
    app.selection.len() == 1 && app.selected_bitmap().is_some()
}

pub(crate) fn start(app: &mut App) {
    if !available(app) {
        return;
    }
    let target = SelectionSnapshot::take(app);
    let editor = app.settings.bitmap_editor.clone();
    if editor.trim().is_empty() {
        let mut dialog = crate::files::Dialog::new().set_title(tr("menu.bitmaps.edit_bitmap_with"));
        if cfg!(target_os = "macos") {
            dialog = dialog.set_directory("/Applications");
        }
        dialog.pick_file(app, move |app, path| {
            launch(app, target, path.display().to_string());
        });
    } else {
        launch(app, target, editor);
    }
}

fn launch(app: &mut App, target: SelectionSnapshot, editor: String) {
    if !target.still_holds(app) {
        app.status = tr("assistant.notice_stale");
        return;
    }
    let Some(id) = app.selected_bitmap() else {
        return;
    };
    let base = crate::settings::work_dir("tracedraw-edit");
    match send(
        &base,
        &editor,
        |dir| app.write_bitmap_for_editing(id, dir),
        crate::export::open_in_editor,
    ) {
        Ok(path) => {
            app.bitmap_work = Some(crate::bitmap_return::Work::new(target, path.clone()));
            app.settings.bitmap_editor = editor;
            app.status = trf("status.exported", &[("path", &path.display().to_string())]);
        }
        Err(error) => app.status = error,
    }
}

// Shape ids repeat across documents. Reserve a private directory atomically
// rather than reusing a path which a running editor may still have open.
fn send(
    base: &Path,
    editor: &str,
    write: impl FnOnce(&Path) -> Result<PathBuf, String>,
    open: impl FnOnce(&str, &Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    if editor.trim().trim_matches('"').trim().is_empty() {
        return Err(tr("menu.bitmaps.edit_bitmap_with"));
    }
    std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let mut attempt = 0u64;
    let dir = loop {
        let candidate = base.join(format!("copy-{}-{attempt}", std::process::id()));
        match builder.create(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
            Err(e) => return Err(e.to_string()),
        }
    };
    let path = write(&dir).inspect_err(|_| {
        let _ = std::fs::remove_dir(&dir);
    })?;
    if let Err(error) = open(editor, &path) {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
        return Err(error);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_unique_and_launch_failure_preserves_earlier_work() {
        let base = std::env::temp_dir().join(format!("p01 test {}", std::process::id()));
        let write = |dir: &Path| {
            let path = dir.join("sample one.png");
            std::fs::write(&path, b"mock").map_err(|e| e.to_string())?;
            Ok(path)
        };
        let editor = "my editor";
        let open = |name: &str, path: &Path| {
            assert_eq!(name, editor);
            assert!(path.ends_with("sample one.png"));
            assert_eq!(
                crate::export::editor_command(name, path),
                (name.to_owned(), vec![path.display().to_string()])
            );
            Ok(())
        };
        assert!(send(&base, " ", write, open).is_err());
        let first = send(&base, editor, write, open).unwrap();
        std::fs::write(&first, b"edited").unwrap();
        let second = send(&base, editor, write, open).unwrap();
        assert_ne!(first, second);
        let mut failed = PathBuf::new();
        assert!(send(&base, editor, write, |_, path| {
            failed = path.to_owned();
            Err("mock launch failure".into())
        })
        .is_err());
        assert!(!failed.exists());
        assert_eq!(std::fs::read(&first).unwrap(), b"edited");
        for path in [first, second] {
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
        }
        let _ = std::fs::remove_dir(base);
    }
}
