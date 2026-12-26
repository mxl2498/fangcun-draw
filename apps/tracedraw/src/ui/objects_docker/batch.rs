//! Explicit batches in the Objects panel. Never silently widen a pick to the
//! active layer, a master, a blend endpoint or the rest of a page.
use super::{tr, trf, App, Command, LayerId, PageId, RichTip, ShapeId, ShapeKind, Ui};
use crate::assistant::guard::{self, GuardPolicy, GuardReason};
use crate::ui::btn_icons::{self, Ib};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Lock,
    Unlock,
    Hide,
    Show,
    Up,
    Down,
    Group,
    Ungroup,
}

impl Op {
    fn key(self) -> &'static str {
        match self {
            Self::Lock => "guides.lock",
            Self::Unlock => "guides.unlock",
            Self::Hide => "menu.object.hide",
            Self::Show => "guides.show",
            Self::Up => "docker.move_up",
            Self::Down => "docker.move_down",
            Self::Group => "menu.object.group_group",
            Self::Ungroup => "menu.object.group_ungroup",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Lock | Self::Unlock => "docker.batch_unlock_desc",
            Self::Hide | Self::Show => "docker.batch_visible_desc",
            Self::Up | Self::Down => "docker.batch_order_desc",
            Self::Group => "docker.batch_group_desc",
            Self::Ungroup => "docker.batch_ungroup_desc",
        }
    }
}

// Locked objects cannot enter the canvas selection. Keep separate unlock-only
// marks, including for drawings opened with objects already locked.
#[derive(Clone)]
struct Marks {
    context: (u64, PageId, u64),
    ids: Arc<HashSet<ShapeId>>,
    result: String,
}

impl Marks {
    fn new(app: &App) -> Self {
        Self {
            context: (app.engine.instance(), app.page, app.engine.revision()),
            ids: Arc::default(),
            result: String::new(),
        }
    }

    fn load(app: &App, ui: &Ui) -> Self {
        let key = egui::Id::new("objects_batch_marks");
        ui.data(|d| d.get_temp::<Self>(key))
            .filter(|s| s.context == (app.engine.instance(), app.page, app.engine.revision()))
            .unwrap_or_else(|| Self::new(app))
    }

    fn save(self, ui: &Ui) {
        ui.data_mut(|d| d.insert_temp(egui::Id::new("objects_batch_marks"), self));
    }
}

pub(super) fn marked(app: &App, ui: &Ui, id: ShapeId) -> bool {
    Marks::load(app, ui).ids.contains(&id)
}

pub(super) fn pick_locked(app: &mut App, ui: &Ui, id: ShapeId) -> bool {
    if !ui.input(|i| (i.modifiers.command || i.modifiers.ctrl) && !i.modifiers.shift)
        || !app.doc().shape(id).is_ok_and(|(_, s)| s.locked)
    {
        return false;
    }
    let mut marks = Marks::load(app, ui);
    let ids = Arc::make_mut(&mut marks.ids);
    if !ids.remove(&id) {
        ids.insert(id);
    }
    app.select(Vec::new());
    app.selected_layers.clear();
    marks.result.clear();
    marks.save(ui);
    true
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    use Op::*;
    let mut marks = Marks::load(app, ui);
    if !marks.ids.is_empty() && (!app.selection.is_empty() || !app.selected_layers.is_empty()) {
        marks = Marks::new(app);
    }
    let layers = !app.selected_layers.is_empty();
    let (key, count) = if layers {
        ("docker.batch_layers", app.selected_layers.len())
    } else if !marks.ids.is_empty() {
        ("docker.batch_locked", marks.ids.len())
    } else {
        ("docker.batch_objects", app.selection.len())
    };
    let mut clicked = None;
    let id = egui::Id::new((marks.context, &app.selection, &app.selected_layers));
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 2.;
            ui.spacing_mut().item_spacing.x = 3.;
            btn_icons::with_icons_only(true, || {
                for op in [Lock, Unlock, Hide, Show, Up, Down, Group, Ungroup] {
                    let enabled = count > 0
                        && match op {
                            Unlock => layers || !marks.ids.is_empty(),
                            Group => !layers && marks.ids.is_empty() && count >= 2,
                            Ungroup => !layers && marks.ids.is_empty(),
                            _ => marks.ids.is_empty(),
                        };
                    let icon = if op == Hide { Show.key() } else { op.key() };
                    let tip = crate::ui::tips::pair(op.key(), op.description());
                    let r = ui
                        .add_enabled(enabled, Ib::with_text(icon, ""))
                        .rich_tip_always(tip);
                    if op == Hide {
                        let p = r.rect.center();
                        let v = egui::vec2(7., -7.);
                        ui.painter().line_segment(
                            [p - v, p + v],
                            (1.5, crate::ui::propbar::icon_color(r.enabled())),
                        );
                    }
                    if r.clicked() {
                        clicked = Some(op);
                    }
                }
            });
            if let Some(op) = clicked {
                let result = apply(app, op, &marks.ids);
                match result {
                    Ok((n, locked)) => {
                        marks = Marks::new(app);
                        marks.ids = Arc::new(locked);
                        marks.result = trf("docker.batch_changed", &[("n", &n.to_string())]);
                    }
                    Err(msg) => marks.result = msg,
                }
                app.status = marks.result.clone();
            }
            // Keep the wheel target at the top of the list on wide panels.
            if ui.available_size_before_wrap().x < 206.0 {
                ui.end_row();
            } else {
                ui.add_space(5.0);
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            let label = trf(key, &[("n", &count.to_string())]);
            ui.strong(&label)
                .rich_tip_with(|| format!("{label}\n{}", tr("docker.batch_scope")));
            if !marks.result.is_empty() {
                ui.label(&marks.result);
            }
        })
    });
    marks.save(ui);
}

fn apply(
    app: &mut App,
    op: Op,
    marks: &HashSet<ShapeId>,
) -> Result<(usize, HashSet<ShapeId>), String> {
    if app.engine.in_preview()
        || app.clip_frame_edit.is_some()
        || app.text_edit.is_some()
        || app.table_edit.is_some()
        || app.symmetry_edit.is_some()
        || app.curve.is_some()
        || app.crop_area.is_some()
        || !app.focus.is_empty()
    {
        return Err(tr("docker.batch_scope"));
    }
    if !app.selected_layers.is_empty() {
        if !app.selection.is_empty() || !marks.is_empty() {
            return Err(tr("docker.batch_scope"));
        }
        if guard::source_file_read_only(app.file.as_deref()) {
            return Err(tr(GuardReason::ReadOnly.key()));
        }
        let commands = layer_commands(app, op)?;
        run(app, &commands)?;
        return Ok((commands.len(), HashSet::new()));
    }
    let ids = if marks.is_empty() {
        app.selection.clone()
    } else if op == Op::Unlock && app.selection.is_empty() {
        marks.iter().copied().collect()
    } else {
        return Err(tr("docker.batch_scope"));
    };
    let n = objects(app, &ids, op)?;
    let mut locked = HashSet::new();
    if op == Op::Lock {
        locked.extend(ids);
        app.select(Vec::new());
    } else if op == Op::Unlock {
        app.select(ids);
    }
    Ok((n, locked))
}

fn run(app: &mut App, commands: &[Command]) -> Result<(), String> {
    if let Some(first) = commands.first() {
        app.engine
            .run_batch(first.label(), commands)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn layer_commands(app: &App, op: Op) -> Result<Vec<Command>, String> {
    use Op::*;
    let page = app
        .doc()
        .page(app.page)
        .map_err(|_| tr("docker.batch_scope"))?;
    let picked: HashSet<LayerId> = app.selected_layers.iter().copied().collect();
    let selected: Vec<_> = page
        .layers
        .iter()
        .filter(|l| picked.contains(&l.id))
        .collect();
    if selected.len() != app.selected_layers.len() || matches!(op, Group | Ungroup) {
        return Err(tr("docker.batch_scope"));
    }
    if !matches!(op, Unlock | Show) {
        for layer in &selected {
            if (layer.locked && op != Lock) || (!layer.visible && op != Hide) {
                let reason = if layer.locked && op != Lock {
                    GuardReason::LayerLocked
                } else {
                    GuardReason::LayerHidden
                };
                return Err(trf(reason.key(), &[("layer", &layer.name)]));
            }
        }
    }
    let mut commands = Vec::new();
    if matches!(op, Up | Down) {
        // Move each run by one, starting at its leading edge. A run already
        // against the outside stays in place and does not count as changed.
        let len = page.layers.len();
        let mut space = false;
        for n in 0..len {
            let i = if op == Up { len - 1 - n } else { n };
            let layer = page.layers[i].id;
            if !picked.contains(&layer) {
                space = true;
            } else if space {
                let index = if op == Up { i + 1 } else { i - 1 };
                commands.push(Command::ReorderLayer { layer, index });
            }
        }
    } else {
        for l in selected {
            let layer = l.id;
            match op {
                Lock | Unlock if l.locked != (op == Lock) => {
                    commands.push(Command::SetLayerLocked {
                        layer,
                        locked: op == Lock,
                    })
                }
                Hide | Show if l.visible != (op == Show) => {
                    commands.push(Command::SetLayerVisible {
                        layer,
                        visible: op == Show,
                    })
                }
                _ => {}
            }
        }
    }
    Ok(commands)
}

fn objects(app: &mut App, ids: &[ShapeId], op: Op) -> Result<usize, String> {
    use Op::*;
    let report = guard::check_ids(app, ids, &GuardPolicy::default());
    if ids.is_empty()
        || report.total != ids.len()
        || ids.iter().collect::<HashSet<_>>().len() != ids.len()
    {
        return Err(tr("docker.batch_scope"));
    }
    if report.read_only {
        return Err(tr(GuardReason::ReadOnly.key()));
    }
    let page = app
        .doc()
        .page(app.page)
        .map_err(|_| tr("docker.batch_scope"))?;
    let locked = app.locked_ids();
    let mut group_layer = None;
    let mut changes = Vec::new();
    for target in report.objects {
        for issue in target.issues {
            match (op, issue.reason) {
                (Unlock, GuardReason::ObjectLocked | GuardReason::Hidden)
                | (Show | Hide, GuardReason::Hidden) => (),
                _ => return Err(issue.message()),
            }
        }
        let id = target.id;
        let (owner, shape) = app.doc().shape(id).map_err(|_| tr("docker.batch_scope"))?;
        let layer = owner.id;
        if !page.layers.iter().any(|l| l.id == layer) || !app.layer_in_reach(layer) {
            return Err(tr("docker.batch_scope"));
        }
        if locked.contains(&id) && !(op == Unlock && shape.locked) {
            return Err(tr(GuardReason::ObjectLocked.key()));
        }
        if op == Group && group_layer.replace(layer).is_some_and(|l| l != layer) {
            return Err(tr(op.description()));
        }
        if op == Ungroup && !matches!(shape.kind, ShapeKind::Group { .. }) {
            return Err(tr(op.description()));
        }
        match op {
            Show | Hide if shape.visible == (op == Show) => {}
            Unlock if !shape.locked => {}
            _ => changes.push(id),
        }
    }
    let n = changes.len();
    match op {
        Group | Ungroup => {
            if op == Group && (n < 2 || app.group_members().len() != n) {
                return Err(tr(op.description()));
            }
            let revision = app.engine.revision();
            if op == Group {
                app.group_selection();
            } else {
                app.ungroup_selected(true);
            }
            if app.engine.revision() == revision {
                app.select(ids.to_vec());
                return Err(app.status.clone());
            }
        }
        Up | Down => {
            let commands = app.order_commands(if op == Up { 1 } else { 2 });
            run(app, &commands)?;
            return Ok(commands.len());
        }
        Lock | Unlock if n > 0 => run(
            app,
            &[Command::SetLocked {
                shapes: changes,
                locked: op == Lock,
            }],
        )?,
        Hide | Show if n > 0 => run(
            app,
            &[Command::SetVisible {
                shapes: changes,
                visible: op == Show,
            }],
        )?,
        _ => {}
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::{Op::*, *};

    fn draw(app: &mut App, count: usize) -> Vec<ShapeId> {
        (0..count)
            .map(|i| {
                let x = 10. * (i as f64);
                app.new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::Rect::new(x, 0., x + 8., 8.),
                    radius: 0.,
                    corners: None,
                })
                .expect("rectangle")
            })
            .collect()
    }
    fn stack(app: &App) -> Vec<ShapeId> {
        app.doc().pages[0].layers[0]
            .shapes
            .iter()
            .map(|s| s.id)
            .collect()
    }
    fn layers(app: &App) -> Vec<LayerId> {
        app.doc().pages[0].layers.iter().map(|l| l.id).collect()
    }
    fn change(app: &mut App, op: Op, n: usize) -> HashSet<ShapeId> {
        let before = app.engine.undo_len();
        let (changed, marks) = apply(app, op, &HashSet::new()).expect("batch");
        assert_eq!(changed, n);
        assert_eq!(app.engine.undo_len(), before + usize::from(n > 0));
        marks
    }

    #[test]
    fn batch_layers_keep_stack_order_and_count_only_changes() {
        let mut app = App::headless();
        for i in 1..5 {
            app.run(Command::AddLayer {
                page: app.page,
                name: format!("Layer {i}"),
            });
        }
        let ids = layers(&app);
        app.selected_layers = vec![ids[4], ids[2], ids[1]];
        let picked = app.selected_layers.clone();
        change(&mut app, Up, 2);
        assert_eq!(layers(&app), [ids[0], ids[3], ids[1], ids[2], ids[4]]);
        change(&mut app, Up, 0);
        app.undo();
        assert_eq!(layers(&app), ids);
        app.redo();
        change(&mut app, Down, 3);
        assert_eq!(layers(&app), [ids[0], ids[1], ids[2], ids[4], ids[3]]);
        assert_eq!(app.selected_layers, picked);
        change(&mut app, Lock, 3);
        assert!(picked.iter().all(|id| app.doc().layer(*id).unwrap().locked));
        assert!(apply(&mut app, Up, &HashSet::new()).is_err());
        change(&mut app, Unlock, 3);
        change(&mut app, Hide, 3);
        change(&mut app, Hide, 0);
        assert!(picked
            .iter()
            .all(|id| !app.doc().layer(*id).unwrap().visible));
        app.undo();
        assert!(picked
            .iter()
            .all(|id| app.doc().layer(*id).unwrap().visible));
        app.redo();
        change(&mut app, Show, 3);
        assert!(apply(&mut app, Group, &HashSet::new()).is_err());
    }

    #[test]
    fn batch_objects_unlock_without_selecting_locked_objects() {
        let mut app = App::headless();
        let ids = draw(&mut app, 4);
        let picked = vec![ids[2], ids[1]];
        app.select(picked.clone());
        let marked = change(&mut app, Lock, 2);
        assert!(app.selection.is_empty());
        assert!(picked
            .iter()
            .all(|id| marked.contains(id) && app.doc().shape(*id).unwrap().1.locked));
        assert!(apply(&mut app, Hide, &marked).is_err());
        let n = app.engine.undo_len();
        assert_eq!(apply(&mut app, Unlock, &marked).unwrap().0, 2);
        assert_eq!(app.engine.undo_len(), n + 1);
        assert!(ids.iter().all(|id| !app.doc().shape(*id).unwrap().1.locked));
        app.undo();
        assert!(picked
            .iter()
            .all(|id| app.doc().shape(*id).unwrap().1.locked));
        assert!(
            app.selection.is_empty(),
            "undo unlock left locked targets selected"
        );
        app.redo();
        app.select(picked.clone());
        change(&mut app, Lock, 2);
        app.undo();
        app.select(picked.clone());
        app.redo();
        assert!(
            app.selection.is_empty(),
            "redo lock left locked targets selected"
        );
        app.undo();
        app.select(picked.clone());
        change(&mut app, Up, 2);
        assert_eq!(stack(&app), [ids[0], ids[3], ids[1], ids[2]]);
        change(&mut app, Down, 2);
        assert_eq!(stack(&app), ids);
        change(&mut app, Hide, 2);
        assert!(picked
            .iter()
            .all(|id| !app.doc().shape(*id).unwrap().1.visible));
        assert!(apply(&mut app, Group, &HashSet::new()).is_err());
        app.select(ids.clone());
        change(&mut app, Show, 2);
        assert!(ids.iter().all(|id| app.doc().shape(*id).unwrap().1.visible));
        app.undo();
        assert!(picked
            .iter()
            .all(|id| !app.doc().shape(*id).unwrap().1.visible));
    }

    #[test]
    fn batch_ungroup_restores_all_groups_with_one_undo() {
        let mut app = App::headless();
        let ids = draw(&mut app, 4);
        for pair in ids.chunks(2) {
            app.select(pair.to_vec());
            change(&mut app, Group, 2);
        }
        let groups = stack(&app);
        assert_eq!(groups.len(), 2);
        app.select(groups.clone());
        change(&mut app, Ungroup, 2);
        assert_eq!(stack(&app), ids);
        assert_eq!(app.selection, ids);
        app.undo();
        assert_eq!(stack(&app), groups);
        app.redo();
        assert_eq!(stack(&app), ids);
    }

    fn rejected(app: &mut App, op: Op) {
        let before = app.engine.shared_document();
        let picks = app.selection.clone();
        let steps = app.engine.undo_len();
        assert!(apply(app, op, &HashSet::new()).is_err());
        assert_eq!(app.engine.undo_len(), steps);
        assert_eq!(app.doc(), &*before);
        assert_eq!(app.selection, picks);
    }

    #[test]
    fn batch_rejects_mixed_pages_nested_picks_and_blocked_members() {
        let mut app = App::headless();
        let ids = draw(&mut app, 3);
        app.select(ids[..2].to_vec());
        change(&mut app, Group, 2);
        let group = app.selection[0];
        app.select(vec![ids[2], ids[0]]);
        rejected(&mut app, Hide);
        app.select(vec![ids[2], group]);
        rejected(&mut app, Ungroup);
        app.run(Command::SetLocked {
            shapes: vec![ids[0]],
            locked: true,
        });
        app.selection = vec![ids[2], group];
        rejected(&mut app, Hide);
        app.run(Command::AddPage {
            name: None,
            size: app.doc().pages[0].size,
            layer: None,
        });
        let other = app.doc().pages[1].layers[0].id;
        let local = layers(&app)[0];
        app.select(Vec::new());
        app.selected_layers = vec![local, other];
        rejected(&mut app, Lock);
        app.selected_layers.clear();
        app.page = app.doc().pages[1].id;
        app.selection = vec![ids[2]];
        rejected(&mut app, Hide);
        app.page = app.doc().pages[0].id;
        app.run(Command::SetLayerVisible {
            layer: local,
            visible: false,
        });
        app.selection = vec![ids[2]];
        rejected(&mut app, Show);
    }

    #[test]
    fn batch_read_only_file_rejects_objects_and_layers() {
        let path = std::env::temp_dir().join(format!("fc-e21-{}.tdraw", std::process::id()));
        let file = std::fs::File::create_new(&path).expect("new temporary file");
        let original = file.metadata().unwrap().permissions();
        let mut permissions = original.clone();
        permissions.set_readonly(true);
        file.set_permissions(permissions).unwrap();
        let mut app = App::headless();
        let ids = draw(&mut app, 2);
        app.file = Some(path.clone());
        app.select(ids);
        rejected(&mut app, Group);
        app.select(Vec::new());
        app.selected_layers = layers(&app);
        rejected(&mut app, Hide);
        file.set_permissions(original).unwrap();
        drop(file);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn batch_marks_stay_out_of_canvas_and_expire_with_the_drawing() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let ids = draw(&mut app, 2);
        app.run(Command::SetLocked {
            shapes: ids.clone(),
            locked: true,
        });
        app.select(Vec::new());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(238., 360.),
            )),
            events: vec![egui::Event::ModifiersChanged(egui::Modifiers::COMMAND)],
            ..Default::default()
        };
        let mut done = false;
        let mut out = ctx.run_ui(input, |ui| {
            if done {
                return;
            }
            done = true;
            for &id in &ids {
                assert!(pick_locked(&mut app, ui, id));
            }
            assert!(app.selection.is_empty());
            crate::ui::tips::start_recording();
            show(&mut app, ui);
            let tips = crate::ui::tips::recorded();
            for op in [Lock, Unlock, Hide, Show, Up, Down, Group, Ungroup] {
                assert!(tips.contains(&crate::ui::tips::pair(op.key(), op.description())));
            }
            assert!(ids.iter().all(|&id| marked(&app, ui, id)));
            assert!(pick_locked(&mut app, ui, ids[1]));
            assert!(marked(&app, ui, ids[0]) && !marked(&app, ui, ids[1]));
            assert!(!marked(&App::headless(), ui, ids[0]));
            app.undo();
            assert!(!marked(&app, ui, ids[0]));
        });
        out.textures_delta.clear();
        assert!(done);
    }

    #[test]
    fn batch_rejects_masters_cross_layer_groups_and_active_edits() {
        let mut app = App::headless();
        let ids = draw(&mut app, 2);
        app.select(ids.clone());
        app.engine.begin_preview();
        rejected(&mut app, Hide);
        app.engine.withdraw_preview();
        app.focus.push(ids[0]);
        rejected(&mut app, Group);
        app.focus.clear();
        app.run(Command::AddLayer {
            page: app.page,
            name: "Top".into(),
        });
        let top = layers(&app)[1];
        app.run(Command::Reorder {
            shape: ids[1],
            layer: top,
            index: 0,
        });
        app.settings.edit_across_layers = true;
        app.select(ids);
        rejected(&mut app, Group);
        app.select(Vec::new());
        app.run(Command::AddMasterLayer {
            name: "Shared".into(),
            scope: tracedraw_core::MasterScope::All,
        });
        let master = app.doc().master.last().unwrap().id;
        app.selected_layers = vec![top, master];
        rejected(&mut app, Hide);
    }

    fn toolbar_switch(app: &mut App, op: Op) {
        change(app, op, 2);
    }

    // Use the row action itself: its multi-layer labels differ from the toolbar.
    fn row_switch(app: &mut App, op: Op) {
        use super::super::{apply as apply_row, Actions};
        let layer = app.selected_layers[0];
        let mut action = Actions::default();
        match op {
            Hide | Show => action.visible = Some((layer, op == Show)),
            Lock | Unlock => action.locked = Some((layer, op == Lock)),
            _ => unreachable!(),
        }
        let before = app.engine.undo_len();
        let mut once = Some(action);
        let mut out = crate::theme::ui_context().run_ui(Default::default(), |ui| {
            if let Some(act) = once.take() {
                apply_row(app, ui, act);
            }
        });
        out.textures_delta.clear();
        assert_eq!(app.engine.undo_len(), before + 1);
    }

    fn restored_layer_blocks_nudge(undo: bool, hide: bool, switch: fn(&mut App, Op)) {
        let mut app = App::headless();
        app.settings.edit_across_layers = true;
        app.settings.undo_selects_changed = !undo;
        let ids = draw(&mut app, 5);
        let [child, sibling, plain, first, last] = ids[..] else {
            panic!("five shapes")
        };
        app.run(Command::Group {
            shapes: vec![child, sibling],
        });
        for name in ["Protected", "Editable"] {
            app.run(Command::AddLayer {
                page: app.page,
                name: name.into(),
            });
        }
        let layer = layers(&app);
        app.run(Command::Reorder {
            shape: plain,
            layer: layer[1],
            index: 0,
        });
        for (index, shape) in [first, last].into_iter().enumerate() {
            app.run(Command::Reorder {
                shape,
                layer: layer[2],
                index,
            });
        }
        app.select(Vec::new());
        app.selected_layers = layer[..2].to_vec();
        switch(&mut app, if hide { Hide } else { Lock });
        if undo {
            switch(&mut app, if hide { Show } else { Unlock });
        } else {
            app.undo();
        }
        app.select(vec![last, child, plain, first]);
        assert_eq!(app.selection, [last, child, plain, first]);
        if undo {
            app.undo()
        } else {
            app.redo()
        }
        for id in &layer[..2] {
            let l = app.doc().layer(*id).unwrap();
            assert!(if hide { !l.visible } else { l.locked });
        }
        let before = app.engine.shared_document();
        app.nudge(tracedraw_core::geometry::Vec2::new(3., 0.));
        for id in [plain, child] {
            assert_eq!(
                before.find_shape(id).unwrap().transform,
                app.doc().find_shape(id).unwrap().transform,
                "nudge reached protected object {id:?} after undo={undo}, hide={hide}"
            );
        }
        assert_eq!(app.selection, [last, first]);
        for id in [last, first] {
            assert_ne!(
                before.find_shape(id).unwrap().transform,
                app.doc().find_shape(id).unwrap().transform
            );
        }
    }

    #[test]
    fn batch_layer_history_undo_unlock_keeps_only_free_objects() {
        restored_layer_blocks_nudge(true, false, toolbar_switch);
    }

    #[test]
    fn batch_layer_history_redo_lock_keeps_only_free_objects() {
        restored_layer_blocks_nudge(false, false, toolbar_switch);
    }

    #[test]
    fn batch_layer_history_hidden_layers_drop_picks_but_hidden_objects_keep_them() {
        let mut app = App::headless();
        let ids = draw(&mut app, 2);
        app.select(ids.clone());
        change(&mut app, Hide, 2);
        app.undo();
        app.redo();
        assert_eq!(app.selection, ids);
        restored_layer_blocks_nudge(true, true, toolbar_switch);
        restored_layer_blocks_nudge(false, true, toolbar_switch);
    }

    #[test]
    fn batch_layer_row_lock_history_keeps_only_free_objects() {
        restored_layer_blocks_nudge(true, false, row_switch);
        restored_layer_blocks_nudge(false, false, row_switch);
    }

    #[test]
    fn batch_layer_row_visibility_history_keeps_only_free_objects() {
        restored_layer_blocks_nudge(true, true, row_switch);
        restored_layer_blocks_nudge(false, true, row_switch);
    }
}
