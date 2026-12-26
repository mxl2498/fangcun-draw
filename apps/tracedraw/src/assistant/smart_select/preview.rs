//! Keep the existing selection and add eligible matches only after confirmation.
use super::{selectable_objects, App, ObjectKind, ShapeId, SmartSelectCondition};
use std::collections::{HashMap, HashSet};
use tracedraw_core::PageId;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Preview {
    pub by: SmartSelectCondition,
    document: u64,
    revision: u64,
    page: PageId,
    selection: Vec<ShapeId>,
    pub additions: Vec<ShapeId>,
    pub all: bool,
    pub available: bool,
}

impl Preview {
    pub fn current(&self, app: &App) -> bool {
        app.has_document()
            && self.document == app.engine.instance()
            && self.revision == app.engine.revision()
            && self.page == app.page
            && self.selection == app.selection
    }

    pub fn apply(&self, app: &mut App) -> bool {
        // Layer scope, focus and clip editing can change without a document revision.
        if !self.current(app) || self.additions.is_empty() || Self::new(app, self.by) != *self {
            return false;
        }
        let mut next = self.selection.clone();
        next.extend_from_slice(&self.additions);
        app.select(next);
        true
    }

    pub fn new(app: &App, by: SmartSelectCondition) -> Self {
        let focus = app.focus_target();
        let active = app.active_layer();
        let scope: Vec<_> = selectable_objects(app)
            .into_iter()
            .filter(|c| {
                (app.settings.edit_across_layers || Some(c.layer) == active)
                    && focus.is_none_or(|f| c.ancestors.contains(&f))
                    && !app.outside_clip_edit(c.shape.id)
                    && c.ancestors.iter().all(|id| !app.outside_clip_edit(*id))
            })
            .collect();
        let mut selected: HashSet<_> = app.selection.iter().copied().collect();
        let mut parents = HashSet::new();
        let mut in_scope = 0;
        for c in &scope {
            if selected.contains(&c.shape.id) {
                parents.extend(c.ancestors.iter().copied());
                in_scope += 1;
            }
        }
        let matches: HashSet<_> = app
            .selection
            .first()
            .filter(|_| in_scope == selected.len())
            .into_iter()
            .flat_map(|id| by.matching(app, *id))
            .collect();
        let mut additions = Vec::new();
        let mut all = !scope.is_empty();
        let mut opened = HashMap::new();
        // Matching already excludes overlapping hits. Also exclude parents and
        // descendants of *other* selected objects when extending a multi-selection.
        for c in &scope {
            let id = c.shape.id;
            if selected.contains(&id) || c.ancestors.iter().any(|p| selected.contains(p)) {
                continue;
            }
            if parents.contains(&id) {
                // The query returned this container in place of its contents.
                // Keep the selected child and consider its eligible siblings.
                if matches.contains(&id) {
                    opened.insert(id, ObjectKind::of(&c.shape.kind));
                }
                continue;
            }
            let sibling = c
                .ancestors
                .iter()
                .filter_map(|id| opened.get(id))
                .any(|kind| {
                    by == SmartSelectCondition::Layer || *kind == ObjectKind::of(&c.shape.kind)
                });
            if matches.contains(&id) || sibling {
                selected.insert(id);
                additions.push(id);
            } else {
                all = false;
            }
        }
        Self {
            by,
            document: app.engine.instance(),
            revision: app.engine.revision(),
            page: app.page,
            selection: app.selection.clone(),
            additions,
            all,
            available: !matches.is_empty(),
        }
    }
}
