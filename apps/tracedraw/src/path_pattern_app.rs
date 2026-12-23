//! Effects > Pattern Along Path (#4586): the app's side of the live
//! effect (see `tracedraw_core::path_pattern`). The effect sits on the
//! path object and holds a copy of the pattern; while the pattern object
//! exists the copy follows it, so editing the pattern (its nodes, colour,
//! size) shows on the path at once, as editing the path does.
//!
//! Two ways to apply it: with the pattern and the path selected
//! together (an open line is the path; of two closed objects, the larger
//! one), or with the path alone selected and the pattern copied to the
//! clipboard. Swap turns the roles round. Every change is one undo step.
//! See `docs/behavior/pattern-along-path.md`.

use crate::app::App;
use crate::i18n::tr;
use tracedraw_core::geometry::Affine;
use tracedraw_core::live::Effect;
use tracedraw_core::path_pattern::PathPatternOptions;
use tracedraw_core::{Command, Shape, ShapeId, ShapeKind};

/// The undo label of the effect's changes.
pub const LABEL: &str = "Pattern Along Path";

fn is_pattern(e: &Effect) -> bool {
    matches!(e, Effect::PathPattern { .. })
}

/// The effects of `s` with its Pattern Along Path replaced by `next`
/// (added at the end when it has none; taken away when `next` is None).
fn with_pattern(effects: &[Effect], next: Option<Effect>) -> Vec<Effect> {
    let mut out: Vec<Effect> = Vec::with_capacity(effects.len() + 1);
    let mut placed = false;
    for e in effects {
        if is_pattern(e) {
            if !placed {
                if let Some(n) = next.clone() {
                    out.push(n);
                }
                placed = true;
            }
        } else {
            out.push(e.clone());
        }
    }
    if !placed {
        if let Some(n) = next {
            out.push(n);
        }
    }
    out
}

/// The outline length of `s` on the page.
fn outline_length(s: &Shape) -> f64 {
    use tracedraw_core::geometry::ParamCurveArclen as _;
    s.page_path().segments().map(|seg| seg.arclen(1e-3)).sum()
}

/// `s` is an open line.
fn is_open_line(s: &Shape) -> bool {
    matches!(s.kind, ShapeKind::Path { closed: false, .. })
}

impl App {
    /// The first selected object with a Pattern Along Path, and the
    /// effect.
    pub fn selected_path_pattern(&self) -> Option<(ShapeId, Effect)> {
        self.selection.iter().find_map(|id| {
            let s = self.doc().find_shape(*id)?;
            let e = s.effects.iter().find(|e| is_pattern(e))?.clone();
            Some((*id, e))
        })
    }

    /// The pattern copy of object `pattern` for a path object `path`:
    /// the pattern as it lies on the page, in the space the path's
    /// effects live in (the group holding it, the page on a layer), its
    /// own path patterns left out.
    fn pattern_copy(&self, path: ShapeId, pattern: &Shape) -> Shape {
        let mut copy = pattern.clone();
        copy.effects.retain(|e| !is_pattern(e));
        copy.parked_effects.clear();
        let parent = self.doc().parent_transform(path).unwrap_or(Affine::IDENTITY);
        let det = parent.determinant();
        if det.is_finite() && det.abs() > 1e-12 && parent != Affine::IDENTITY {
            copy.transform = parent.inverse() * copy.transform;
        }
        copy
    }

    /// The path and pattern of the selection for Apply: two objects (an
    /// open line is the path; else the longer outline), or one object
    /// and the clipboard's objects as the pattern (grouped when more
    /// than one). None when neither way fits.
    pub fn path_pattern_roles(&self) -> Option<(ShapeId, Shape, Option<ShapeId>)> {
        match self.selection.as_slice() {
            [a, b] => {
                let sa = self.doc().shape_on_page(*a)?;
                let sb = self.doc().shape_on_page(*b)?;
                let a_path = match (is_open_line(&sa), is_open_line(&sb)) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => outline_length(&sa) >= outline_length(&sb),
                };
                let (path, pat) = if a_path { (*a, sb) } else { (*b, sa) };
                let copy = self.pattern_copy(path, &pat);
                Some((path, copy, Some(pat.id)))
            }
            [one] => {
                let clip = self.clipboard.as_ref()?;
                let pattern = match clip.shapes.as_slice() {
                    [] => return None,
                    [s] => s.clone(),
                    many => {
                        let mut g = Shape::new(
                            ShapeId(0),
                            ShapeKind::Group {
                                children: many.to_vec(),
                            },
                        );
                        g.stroke = None;
                        g.fill = tracedraw_core::Fill::None;
                        g
                    }
                };
                let copy = self.pattern_copy(*one, &pattern);
                Some((*one, copy, None))
            }
            _ => None,
        }
    }

    /// Effects > Pattern Along Path: lay the pattern along the path
    /// (see [`App::path_pattern_roles`]), one undo step; the path stays
    /// selected and the panel opens on it.
    pub fn apply_path_pattern(&mut self) -> bool {
        let Some((path, pattern, pattern_id)) = self.path_pattern_roles() else {
            self.status = tr("status.path_pattern_select");
            return false;
        };
        let Some(s) = self.doc().find_shape(path) else {
            return false;
        };
        let options = match s.effects.iter().find(|e| is_pattern(e)) {
            Some(Effect::PathPattern { options, .. }) => *options,
            _ => PathPatternOptions::default(),
        };
        let effect = Effect::PathPattern {
            pattern: Box::new(pattern),
            pattern_id,
            options,
        };
        let cmd = Command::SetEffects {
            shape: path,
            effects: with_pattern(&s.effects, Some(effect)),
        };
        if let Err(e) = self.engine.run_with_label(&cmd, LABEL) {
            self.status = e.to_string();
            return false;
        }
        self.select(vec![path]);
        self.open_docker(crate::app::DockerTab::PathPattern);
        self.path_patterns_checked = self.engine.revision();
        true
    }

    /// Change the settings of the selected object's Pattern Along Path.
    /// `continuing` (a field being dragged): joins the step the last
    /// change made, so one drag is one undo step.
    pub fn set_path_pattern(&mut self, id: ShapeId, effect: Effect, continuing: bool) {
        let Some(s) = self.doc().find_shape(id) else {
            return;
        };
        let effects = with_pattern(&s.effects, Some(effect));
        if effects == s.effects {
            return;
        }
        let cmd = Command::SetEffects { shape: id, effects };
        let join = continuing
            && self.engine.undo_label() == Some(LABEL)
            && self.path_pattern_step == Some((id, self.engine.revision()));
        let r = if join {
            self.engine.amend(&cmd)
        } else {
            self.engine.run_with_label(&cmd, LABEL)
        };
        match r {
            Ok(()) => self.path_pattern_step = Some((id, self.engine.revision())),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Take the Pattern Along Path off object `id`: the path is drawn as
    /// itself again.
    pub fn remove_path_pattern(&mut self, id: ShapeId) {
        let Some(s) = self.doc().find_shape(id) else {
            return;
        };
        let cmd = Command::SetEffects {
            shape: id,
            effects: with_pattern(&s.effects, None),
        };
        if let Err(e) = self.engine.run_with_label(&cmd, LABEL) {
            self.status = e.to_string();
        }
    }

    /// The pattern is the effect's own from now on: it no longer follows
    /// the pattern object, which can then be deleted.
    pub fn embed_path_pattern(&mut self, id: ShapeId) {
        if let Some((_, Effect::PathPattern { pattern, options, .. })) = self.selected_path_pattern_of(id) {
            let e = Effect::PathPattern {
                pattern,
                pattern_id: None,
                options,
            };
            self.set_path_pattern(id, e, false);
        }
    }

    fn selected_path_pattern_of(&self, id: ShapeId) -> Option<(ShapeId, Effect)> {
        let s = self.doc().find_shape(id)?;
        Some((id, s.effects.iter().find(|e| is_pattern(e))?.clone()))
    }

    /// Paste: the clipboard's objects become the pattern of object
    /// `id`'s Pattern Along Path (not linked).
    pub fn paste_path_pattern(&mut self, id: ShapeId) {
        let keep = std::mem::replace(&mut self.selection, vec![id]);
        let roles = self.path_pattern_roles();
        self.selection = keep;
        let (Some((_, pattern, _)), Some((_, Effect::PathPattern { options, .. }))) =
            (roles, self.selected_path_pattern_of(id))
        else {
            return;
        };
        let e = Effect::PathPattern {
            pattern: Box::new(pattern),
            pattern_id: None,
            options,
        };
        self.set_path_pattern(id, e, false);
    }

    /// Swap: the pattern object becomes the path and the path the
    /// pattern (only while the pattern object exists), one undo step.
    pub fn swap_path_pattern(&mut self, id: ShapeId) -> bool {
        let Some((_, Effect::PathPattern {
            pattern_id: Some(pid),
            options,
            ..
        })) = self.selected_path_pattern_of(id)
        else {
            return false;
        };
        let (Some(path_now), Some(pat_obj)) = (
            self.doc().shape_on_page(id),
            self.doc().find_shape(pid).cloned(),
        ) else {
            return false;
        };
        let Some(path_obj) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        let copy = self.pattern_copy(pid, &path_now);
        let cmds = vec![
            Command::SetEffects {
                shape: id,
                effects: with_pattern(&path_obj.effects, None),
            },
            Command::SetEffects {
                shape: pid,
                effects: with_pattern(
                    &pat_obj.effects,
                    Some(Effect::PathPattern {
                        pattern: Box::new(copy),
                        pattern_id: Some(id),
                        options,
                    }),
                ),
            },
        ];
        if let Err(e) = self.engine.run_batch(LABEL, &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.select(vec![pid]);
        self.path_patterns_checked = self.engine.revision();
        true
    }

    /// Whether the path of object `id` bends tighter than half the laid
    /// pattern's height somewhere (the panel warns).
    pub fn path_pattern_too_tight(&self, id: ShapeId) -> bool {
        let Some(s) = self.doc().find_shape(id) else {
            return false;
        };
        match s.effects.iter().find(|e| is_pattern(e)) {
            Some(Effect::PathPattern { pattern, options, .. }) => {
                let mut plain = s.clone();
                plain.effects.clear();
                tracedraw_core::path_pattern::bends_too_tight(&plain, pattern, options)
            }
            _ => false,
        }
    }

    /// Path patterns follow their pattern objects. Runs once per change
    /// of the drawing; the changes join the step that made it. A pattern
    /// object deleted leaves the copy as the effect's own.
    pub fn refresh_path_patterns(&mut self) {
        let revision = self.engine.revision();
        if revision == self.path_patterns_checked {
            return;
        }
        let mut all: Vec<(ShapeId, Effect)> = Vec::new();
        fn walk(s: &Shape, out: &mut Vec<(ShapeId, Effect)>) {
            for e in &s.effects {
                if matches!(e, Effect::PathPattern { pattern_id: Some(_), .. }) {
                    out.push((s.id, e.clone()));
                }
            }
            match &s.kind {
                ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
                ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, out);
                    contents.iter().for_each(|c| walk(c, out));
                }
                _ => {}
            }
        }
        for l in self.doc().all_layers() {
            for s in &l.shapes {
                walk(s, &mut all);
            }
        }
        let mut cmds = Vec::new();
        for (id, e) in all {
            let Effect::PathPattern {
                pattern,
                pattern_id: Some(pid),
                options,
            } = &e
            else {
                continue;
            };
            let Some(path) = self.doc().find_shape(id) else {
                continue;
            };
            let next = match self.doc().shape_on_page(*pid) {
                None => Effect::PathPattern {
                    pattern: pattern.clone(),
                    pattern_id: None,
                    options: *options,
                },
                Some(now) => {
                    let copy = self.pattern_copy(id, &now);
                    if copy == **pattern {
                        continue;
                    }
                    Effect::PathPattern {
                        pattern: Box::new(copy),
                        pattern_id: Some(*pid),
                        options: *options,
                    }
                }
            };
            cmds.push(Command::SetEffects {
                shape: id,
                effects: with_pattern(&path.effects, Some(next)),
            });
        }
        for cmd in &cmds {
            if let Err(e) = self.engine.amend(cmd) {
                self.status = e.to_string();
                break;
            }
        }
        self.path_patterns_checked = self.engine.revision();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{BezPath, Rect};
    use tracedraw_core::{Color, Fill};

    fn add(app: &mut App, kind: ShapeKind) -> ShapeId {
        let layer = app.active_layer().expect("layer");
        let id = app.engine.new_shape_id();
        let shape = Shape::new(id, kind);
        app.run(Command::AddShape { layer, shape });
        id
    }

    fn line(app: &mut App, len: f64) -> ShapeId {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((len, 0.0));
        add(app, ShapeKind::Path { path: p, closed: false })
    }

    fn rect(app: &mut App, w: f64, h: f64) -> ShapeId {
        add(
            app,
            ShapeKind::Rect {
                rect: Rect::new(100.0, 100.0, 100.0 + w, 100.0 + h),
                radius: 0.0,
                corners: None,
            },
        )
    }

    fn copies(app: &App, id: ShapeId) -> usize {
        let s = app.doc().find_shape(id).expect("path");
        match tracedraw_core::live::evaluate(s).main.kind {
            ShapeKind::Group { children } => children.len(),
            _ => 0,
        }
    }

    /// Pattern and path selected together: the open line is the path,
    /// whatever the order; the copies follow the pattern object as it
    /// changes; undo takes the effect off in one step.
    #[test]
    fn a_pattern_applied_to_a_line_follows_its_object() {
        let mut app = App::headless();
        let pat = rect(&mut app, 10.0, 4.0);
        let path = line(&mut app, 45.0);
        app.select(vec![pat, path]);
        assert!(app.apply_path_pattern());
        assert_eq!(app.selection, vec![path]);
        assert_eq!(copies(&app, path), 4);
        // The pattern object made narrower: more copies fit.
        app.run(Command::SetShapeKind {
            shape: pat,
            kind: ShapeKind::Rect {
                rect: Rect::new(100.0, 100.0, 105.0, 104.0),
                radius: 0.0,
                corners: None,
            },
        });
        app.refresh_path_patterns();
        assert_eq!(copies(&app, path), 9);
        // Recoloured: the copies take the colour.
        app.run(Command::SetFill {
            shapes: vec![pat],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        app.refresh_path_patterns();
        let s = app.doc().find_shape(path).expect("path");
        let ev = tracedraw_core::live::evaluate(s);
        let ShapeKind::Group { children } = &ev.main.kind else {
            panic!("group");
        };
        assert_eq!(children[0].fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        // The pattern object deleted: the copy stays, unlinked.
        app.run(Command::DeleteShapes { shapes: vec![pat] });
        app.refresh_path_patterns();
        assert!(matches!(
            app.selected_path_pattern(),
            Some((_, Effect::PathPattern { pattern_id: None, .. }))
        ));
        assert_eq!(copies(&app, path), 9);
    }

    /// The settings change the copies; a drag of a field is one undo
    /// step; Swap turns the roles round; Remove takes it off.
    #[test]
    fn settings_swap_and_remove() {
        let mut app = App::headless();
        let pat = rect(&mut app, 10.0, 4.0);
        let path = line(&mut app, 45.0);
        app.select(vec![path, pat]);
        assert!(app.apply_path_pattern());
        let (_, e) = app.selected_path_pattern().expect("effect");
        let with = |e: &Effect, f: &dyn Fn(&mut PathPatternOptions)| {
            let mut e = e.clone();
            if let Effect::PathPattern { options, .. } = &mut e {
                f(options);
            }
            e
        };
        let before = app.engine.history_labels().0.len();
        app.set_path_pattern(path, with(&e, &|o| o.spacing = 1.0), true);
        app.set_path_pattern(path, with(&e, &|o| o.spacing = 5.0), true);
        assert_eq!(app.engine.history_labels().0.len(), before + 1, "one drag, one step");
        assert_eq!(copies(&app, path), 3);
        assert!(app.swap_path_pattern(path));
        assert_eq!(app.selection, vec![pat]);
        assert!(app.doc().find_shape(path).expect("p").effects.is_empty());
        assert!(app.selected_path_pattern().is_some());
        app.remove_path_pattern(pat);
        assert!(app.selected_path_pattern().is_none());
    }

    /// The path alone selected and the pattern on the clipboard.
    #[test]
    fn the_pattern_comes_from_the_clipboard() {
        let mut app = App::headless();
        let pat = rect(&mut app, 10.0, 4.0);
        let path = line(&mut app, 25.0);
        let copied = app.doc().find_shape(pat).cloned().expect("pattern");
        app.clipboard = Some(crate::app::Clipboard {
            shapes: vec![copied],
            ..Default::default()
        });
        app.select(vec![path]);
        assert!(app.apply_path_pattern());
        assert_eq!(copies(&app, path), 2);
        assert!(matches!(
            app.selected_path_pattern(),
            Some((_, Effect::PathPattern { pattern_id: None, .. }))
        ));
        // Nothing selected and nothing to lay: a hint, no change.
        app.clipboard = None;
        app.select(vec![]);
        assert!(!app.apply_path_pattern());
    }

    /// Brush settings (#5233): off in Options, the panel shows none of
    /// them; on, it shows them, and kept ends and scattered copies change
    /// what is laid. Documents saved before them load with all off.
    #[test]
    fn brush_settings_show_with_the_option_and_shape_the_copies() {
        assert!(!crate::settings::Settings::default().pattern_brush);
        let old: PathPatternOptions =
            serde_json::from_str(r#"{"copies":"single_stretched","width":100.0}"#).expect("old");
        assert_eq!(old.end_length, 0.0);
        assert!(!old.scatters() && !old.fit_sides);
        let mut app = App::headless();
        let pat = rect(&mut app, 10.0, 4.0);
        let path = line(&mut app, 60.0);
        app.select(vec![pat, path]);
        assert!(app.apply_path_pattern());
        let ctx = crate::theme::ui_context();
        let texts = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::path_pattern_docker::path_pattern(app, ui));
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            let mut v = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut v));
            v
        };
        let seed = crate::i18n::tr("path_pattern.seed");
        assert!(!texts(&mut app).contains(&seed));
        app.settings.pattern_brush = true;
        assert!(texts(&mut app).contains(&seed));
        // Scattered sizes: the copies no longer all as tall.
        let (_, e) = app.selected_path_pattern().expect("effect");
        let mut e2 = e.clone();
        if let Effect::PathPattern { options, .. } = &mut e2 {
            options.size_jitter = 60.0;
            options.seed = 4;
        }
        app.set_path_pattern(path, e2, false);
        let s = app.doc().find_shape(path).expect("path");
        let ShapeKind::Group { children } = tracedraw_core::live::evaluate(s).main.kind else {
            panic!("group");
        };
        let h: Vec<f64> = children
            .iter()
            .map(|c| tracedraw_core::geometry::Shape::bounding_box(&c.page_path()).height())
            .collect();
        assert!(h.iter().any(|v| (v - h[0]).abs() > 0.2), "{h:?}");
    }
}
