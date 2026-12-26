//! Recent assistant edits. Keep only metadata, never the prompt, a file
//! name or a second copy of the drawing. The engine owns undo and redo.
use crate::app::{App, Drag};
use std::collections::VecDeque;

const LIMIT: usize = 12;

#[derive(Default)]
pub(crate) struct History {
    entries: VecDeque<Entry>,
    notice: Option<(u64, u64, &'static str)>,
}

pub(crate) struct Entry {
    drawing: u64,
    pub step: u64,
    version: u64,
    pub name: &'static str,
    pub count: usize,
    pub time: String,
}

/// A button press may span frames, document switches or even an undo/redo.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Target {
    drawing: u64,
    step: u64,
    revision: u64,
}

pub(crate) fn recent(app: &App) -> impl Iterator<Item = &Entry> {
    let drawing = app.engine.instance();
    app.assistant_history
        .entries
        .iter()
        .filter(move |entry| entry.drawing == drawing && app.has_document())
}

fn notice(app: &mut App, key: &'static str) {
    app.assistant_history.notice = Some((app.engine.instance(), app.engine.revision(), key));
}

pub(super) fn failed(app: &mut App) {
    notice(app, "assistant.history_failed");
}

/// Observe only the commit sites. A preview delegates to the same move
/// or batch as a direct action, so one transaction cannot be logged twice.
pub(super) fn track<E>(
    app: &mut App,
    name: &'static str,
    execute: impl FnOnce(&mut App) -> Result<usize, E>,
) -> Result<usize, E> {
    let previous = app.engine.last_step_id();
    let result = execute(app);
    match (result.as_ref(), app.engine.last_step_version()) {
        (Ok(&count), Some((step, version))) if count > 0 && Some(step) != previous => {
            let entry = Entry {
                drawing: app.engine.instance(),
                step,
                version,
                name,
                count,
                time: jiff::Timestamp::now()
                    .to_zoned(crate::time_tracker::local_zone())
                    .strftime("%H:%M:%S")
                    .to_string(),
            };
            let history = &mut app.assistant_history;
            history.entries.push_front(entry);
            history.entries.truncate(LIMIT);
            history.notice = None;
        }
        (Err(_), _) => failed(app),
        _ => notice(app, "assistant.history_no_change"),
    }
    result
}

/// Do not consume a selection-only undo, a curve node or an open edit.
/// Equal labels, equal depths and equal object ids are not step identities.
pub(crate) fn target(app: &App) -> Option<Target> {
    let (step, version) = app.engine.last_step_version()?;
    let entry = recent(app).find(|e| e.step == step && e.version == version)?;
    let revision = app.engine.revision();
    if app.engine.in_preview()
        || app.undoable_selection_step().is_some()
        || app
            .forgotten_duplicate
            .as_ref()
            .is_some_and(|(_, r, _)| *r == revision)
        || app.curve.is_some()
        || app.text_edit.is_some()
        || app.table_edit.is_some()
        || app.pixel_edit.is_some()
        || !matches!(app.drag, Drag::None)
    {
        return None;
    }
    Some(Target {
        drawing: entry.drawing,
        step,
        revision,
    })
}

pub(crate) fn status(app: &App) -> &'static str {
    if let Some((drawing, revision, key)) = app.assistant_history.notice {
        if app.has_document()
            && drawing == app.engine.instance()
            && revision == app.engine.revision()
        {
            return key;
        }
    }
    if target(app).is_some() {
        "assistant.applied"
    } else if recent(app).next().is_none() {
        "assistant.history_empty"
    } else {
        "assistant.history_blocked"
    }
}

/// Use one normal Undo so the application also settles pages, selection,
/// save state and redo. Never walk past another edit to find an older one.
pub(crate) fn undo(app: &mut App, expected: Target) -> bool {
    if target(app) != Some(expected) {
        return false;
    }
    let below = app.engine.step_below(expected.step);
    app.undo();
    let undone = app.engine.last_step_id() == below;
    if undone
        && matches!(
            app.assistant_panel.notice,
            Some(super::panel_input::Notice::Applied { .. })
        )
    {
        app.assistant_panel.notice = None;
    }
    notice(
        app,
        if undone {
            "assistant.history_undone"
        } else {
            "assistant.history_blocked"
        },
    );
    undone
}

#[cfg(test)]
mod tests;
