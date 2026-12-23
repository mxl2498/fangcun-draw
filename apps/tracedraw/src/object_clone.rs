//! Edit > Clone: a copy linked to its master. Until the clone's own value
//! of a property is edited, it follows the master's fill, outline and
//! shape (for a group or a frame: everything it holds). The clone keeps
//! its own place, size and turn.
//!
//! The link lives in the clone's object data, so it survives save and
//! load: `clone.master` holds the master's id and `clone.state` one entry
//! per followed property, `name:<master hash>/<clone hash>` with the hashes
//! of both values at the last update, or `name:own` once the clone took
//! its own value. After each recorded step [`App::sync_object_clones`]
//! compares the hashes: a clone whose value changed has overridden it; a
//! master whose value changed passes the new value on. The update is
//! added to that same undo step, so one Undo takes both back.

use crate::app::App;
use crate::i18n::tr;
use tracedraw_core::{
    document::{Shape, ShapeKind},
    Command, ShapeId,
};

const MASTER: &str = "clone.master";
const STATE: &str = "clone.state";

/// A property a clone follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    Fill,
    Outline,
    Shape,
}

impl Prop {
    fn name(self) -> &'static str {
        match self {
            Prop::Fill => "fill",
            Prop::Outline => "outline",
            Prop::Shape => "shape",
        }
    }

    fn parse(s: &str) -> Option<Prop> {
        match s {
            "fill" => Some(Prop::Fill),
            "outline" => Some(Prop::Outline),
            "shape" => Some(Prop::Shape),
            _ => None,
        }
    }
}

/// Where a followed property stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// Hashes of the master's and the clone's value at the last update.
    Linked(u64, u64),
    /// The clone was given its own value.
    Own,
}

/// The properties an object of this kind follows: a group or a frame as
/// a whole (its contents carry their own fills), anything else its fill,
/// outline and shape.
fn props_of(s: &Shape) -> &'static [Prop] {
    match s.kind {
        ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. } => &[Prop::Shape],
        _ => &[Prop::Fill, Prop::Outline, Prop::Shape],
    }
}

/// FNV-1a over the JSON form: stable across runs, unlike the std hasher.
fn hash_json<T: serde::Serialize>(v: &T) -> u64 {
    let text = serde_json::to_string(v).unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A kind with the ids of the objects inside it cleared, so a copy with
/// new ids hashes the same.
fn canonical(kind: &ShapeKind) -> ShapeKind {
    fn clear(s: &mut Shape) {
        s.id = ShapeId(0);
        s.uid = None;
        match &mut s.kind {
            ShapeKind::Group { children } => children.iter_mut().for_each(clear),
            ShapeKind::ClipFrame { frame, contents } => {
                clear(frame);
                contents.iter_mut().for_each(clear);
            }
            _ => {}
        }
    }
    let mut k = kind.clone();
    match &mut k {
        ShapeKind::Group { children } => children.iter_mut().for_each(clear),
        ShapeKind::ClipFrame { frame, contents } => {
            clear(frame);
            contents.iter_mut().for_each(clear);
        }
        _ => {}
    }
    k
}

fn hash_prop(s: &Shape, p: Prop) -> u64 {
    match p {
        Prop::Fill => hash_json(&s.fill),
        Prop::Outline => hash_json(&s.stroke),
        Prop::Shape => hash_json(&canonical(&s.kind)),
    }
}

/// The master and the state of each property, from object data.
pub fn clone_link(data: &[(String, String)]) -> Option<(ShapeId, Vec<(Prop, Follow)>)> {
    let master = data.iter().find(|(k, _)| k == MASTER)?;
    let master = ShapeId(master.1.parse().ok()?);
    let state = data
        .iter()
        .find(|(k, _)| k == STATE)
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    let mut out = Vec::new();
    for part in state.split(';').filter(|p| !p.is_empty()) {
        let Some((name, v)) = part.split_once(':') else {
            continue;
        };
        let Some(p) = Prop::parse(name) else {
            continue;
        };
        let f = if v == "own" {
            Follow::Own
        } else {
            let Some((m, c)) = v.split_once('/') else {
                continue;
            };
            match (u64::from_str_radix(m, 16), u64::from_str_radix(c, 16)) {
                (Ok(m), Ok(c)) => Follow::Linked(m, c),
                _ => continue,
            }
        };
        out.push((p, f));
    }
    Some((master, out))
}

fn link_data(
    data: &[(String, String)],
    master: ShapeId,
    state: &[(Prop, Follow)],
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = data
        .iter()
        .filter(|(k, _)| k != MASTER && k != STATE)
        .cloned()
        .collect();
    let text: Vec<String> = state
        .iter()
        .map(|(p, f)| match f {
            Follow::Own => format!("{}:own", p.name()),
            Follow::Linked(m, c) => format!("{}:{m:x}/{c:x}", p.name()),
        })
        .collect();
    out.push((MASTER.into(), master.raw().to_string()));
    out.push((STATE.into(), text.join(";")));
    out
}

fn unlinked_data(data: &[(String, String)]) -> Vec<(String, String)> {
    data.iter()
        .filter(|(k, _)| k != MASTER && k != STATE)
        .cloned()
        .collect()
}

fn walk<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
    out.push(s);
    match &s.kind {
        ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
        ShapeKind::ClipFrame { frame, contents } => {
            walk(frame, out);
            contents.iter().for_each(|c| walk(c, out));
        }
        _ => {}
    }
}

/// Take the values a drawing read from another format holds as where
/// each clone's link stands (#2879): the file keeps the link, but the
/// fills and shapes come back written its way, so the hashes saved with
/// the link no longer match and the first edit would have taken every
/// followed property for the clone's own. A property the clone had made
/// its own stays its own.
pub fn rebase_clone_links(doc: &mut tracedraw_core::Document) {
    let mut all = Vec::new();
    for l in doc.all_layers() {
        for s in &l.shapes {
            walk(s, &mut all);
        }
    }
    let updates: Vec<(ShapeId, Vec<(String, String)>)> = all
        .iter()
        .filter_map(|clone| {
            let (master_id, state) = clone_link(&clone.data)?;
            let master = all.iter().find(|s| s.id == master_id)?;
            let state: Vec<(Prop, Follow)> = state
                .into_iter()
                .map(|(p, f)| match f {
                    Follow::Own => (p, Follow::Own),
                    Follow::Linked(..) => {
                        (p, Follow::Linked(hash_prop(master, p), hash_prop(clone, p)))
                    }
                })
                .collect();
            Some((clone.id, link_data(&clone.data, master_id, &state)))
        })
        .collect();
    for (id, data) in updates {
        if let Some(s) = doc.find_shape_mut(id) {
            s.data = data;
        }
    }
}

/// A copy of a container's kind with new ids for everything inside.
fn fresh_kind(kind: &ShapeKind, engine: &mut tracedraw_core::Engine) -> ShapeKind {
    let mut tmp = Shape::new(ShapeId(0), kind.clone());
    tmp = crate::app::reid_pub(tmp, ShapeId(0), engine);
    tmp.kind
}

impl App {
    /// Every (clone, master) pair in the drawing.
    pub fn object_clones(&self) -> Vec<(ShapeId, ShapeId)> {
        let mut all = Vec::new();
        for l in self.doc().all_layers() {
            for s in &l.shapes {
                walk(s, &mut all);
            }
        }
        all.iter()
            .filter_map(|s| clone_link(&s.data).map(|(m, _)| (s.id, m)))
            .collect()
    }

    /// The master of a clone.
    pub fn clone_master_of(&self, id: ShapeId) -> Option<ShapeId> {
        let s = self.doc().find_shape(id)?;
        clone_link(&s.data).map(|(m, _)| m)
    }

    /// Edit > Clone: a linked copy of each selected object, at the
    /// duplicate offset, selected. Clones of clones are not made (a
    /// selected clone is left out, with a note).
    pub fn clone_selection(&mut self) {
        let shapes = self.selected_shapes();
        let Some(layer) = self.active_layer() else {
            return;
        };
        let mut ids = Vec::new();
        let mut cmds = Vec::new();
        let mut skipped = false;
        for s in shapes {
            if clone_link(&s.data).is_some() {
                skipped = true;
                continue;
            }
            let id = self.engine.new_shape_id();
            let mut shape = crate::app::reid_pub(s.clone(), id, &mut self.engine);
            shape.transform =
                tracedraw_core::Affine::translate(self.duplicate_offset) * shape.transform;
            let state: Vec<(Prop, Follow)> = props_of(&s)
                .iter()
                .map(|p| (*p, Follow::Linked(hash_prop(&s, *p), hash_prop(&shape, *p))))
                .collect();
            shape.data = link_data(&shape.data, s.id, &state);
            shape.uid = None;
            ids.push(id);
            cmds.push(Command::AddShape { layer, shape });
        }
        if skipped {
            self.status = tr("status.clone_of_clone");
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Clone", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.clone_sync_revision = self.engine.revision();
        self.select(ids);
    }

    /// Edit > Clone is offered: something selected that is not a clone.
    pub fn can_clone(&self) -> bool {
        self.selected_shapes()
            .iter()
            .any(|s| clone_link(&s.data).is_none())
    }

    /// Context menu > Select Master: the masters of the selected clones.
    pub fn select_clone_masters(&mut self) {
        let doc = self.doc();
        let mut masters: Vec<ShapeId> = Vec::new();
        for id in &self.selection {
            if let Some(m) = self.clone_master_of(*id) {
                if doc.find_shape(m).is_some() && !masters.contains(&m) {
                    masters.push(m);
                }
            }
        }
        if !masters.is_empty() {
            self.select(masters);
        }
    }

    /// Context menu > Select Clones: the clones of the selected masters.
    pub fn select_clones_of_selection(&mut self) {
        let clones: Vec<ShapeId> = self
            .object_clones()
            .into_iter()
            .filter(|(_, m)| self.selection.contains(m))
            .map(|(c, _)| c)
            .collect();
        if !clones.is_empty() {
            self.select(clones);
        }
    }

    /// Something selected is a clone whose master still exists.
    pub fn selection_has_clone(&self) -> bool {
        let doc = self.doc();
        self.selection.iter().any(|id| {
            self.clone_master_of(*id)
                .is_some_and(|m| doc.find_shape(m).is_some())
        })
    }

    /// Something selected has clones.
    pub fn selection_has_clones(&self) -> bool {
        self.object_clones()
            .iter()
            .any(|(_, m)| self.selection.contains(m))
    }

    /// Context menu > Revert to Master: the selected clones take the
    /// master's fill, outline and shape again and follow them from now on.
    pub fn revert_clones_to_master(&mut self) {
        let mut cmds = Vec::new();
        for id in self.selection.clone() {
            let Some(clone) = self.doc().find_shape(id).cloned() else {
                continue;
            };
            let Some((master_id, _)) = clone_link(&clone.data) else {
                continue;
            };
            let Some(master) = self.doc().find_shape(master_id).cloned() else {
                continue;
            };
            let mut after = clone.clone();
            for p in props_of(&master) {
                self.push_prop(&master, &mut after, *p, &mut cmds);
            }
            let state: Vec<(Prop, Follow)> = props_of(&master)
                .iter()
                .map(|p| {
                    (
                        *p,
                        Follow::Linked(hash_prop(&master, *p), hash_prop(&after, *p)),
                    )
                })
                .collect();
            cmds.push(Command::SetObjectData {
                shape: id,
                data: link_data(&clone.data, master_id, &state),
            });
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Revert to Master", &cmds) {
            self.status = e.to_string();
        }
        self.clone_sync_revision = self.engine.revision();
    }

    /// The command that gives `clone` the master's value of `p`; `clone`
    /// is updated to match.
    fn push_prop(&mut self, master: &Shape, clone: &mut Shape, p: Prop, cmds: &mut Vec<Command>) {
        match p {
            Prop::Fill => {
                clone.fill = master.fill.clone();
                cmds.push(Command::SetFill {
                    shapes: vec![clone.id],
                    fill: master.fill.clone(),
                });
            }
            Prop::Outline => {
                clone.stroke = master.stroke.clone();
                cmds.push(Command::SetStroke {
                    shapes: vec![clone.id],
                    stroke: master.stroke.clone(),
                });
            }
            Prop::Shape => {
                let kind = match master.kind {
                    ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. } => {
                        fresh_kind(&master.kind, &mut self.engine)
                    }
                    _ => master.kind.clone(),
                };
                clone.kind = kind.clone();
                cmds.push(Command::SetShapeKind {
                    shape: clone.id,
                    kind,
                });
                if clone.node_types != master.node_types {
                    clone.node_types = master.node_types.clone();
                    cmds.push(Command::SetNodeTypes {
                        shape: clone.id,
                        types: master.node_types.clone(),
                    });
                }
            }
        }
    }

    /// The clone of `master` rebuilt when the master turned from a plain
    /// object into a clip frame or back (#6454): a clone follows a clip
    /// frame as a whole, in the frame's place, so its own place moves
    /// from the object to the frame (`C F^-1`) or back (`C F`). An outline
    /// or fill the clone had of its own stays on its object. `None` when
    /// the two are still of the same sort.
    fn rewrap_clone(
        &mut self,
        master: &Shape,
        clone: &Shape,
        state: &[(Prop, Follow)],
    ) -> Option<Shape> {
        let is_clip = |s: &Shape| matches!(s.kind, ShapeKind::ClipFrame { .. });
        let is_group = |s: &Shape| matches!(s.kind, ShapeKind::Group { .. });
        if is_clip(master) == is_clip(clone) || is_group(master) || is_group(clone) {
            return None;
        }
        let own = |p: Prop| state.iter().any(|(q, f)| *q == p && *f == Follow::Own);
        let mut out = clone.clone();
        if let ShapeKind::ClipFrame { frame, .. } = &master.kind {
            let f = frame.transform;
            if f.determinant().abs() < 1e-12 {
                return None;
            }
            let mut kind = fresh_kind(&master.kind, &mut self.engine);
            if let ShapeKind::ClipFrame { frame, .. } = &mut kind {
                if own(Prop::Fill) {
                    frame.fill = clone.fill.clone();
                }
                if own(Prop::Outline) {
                    frame.stroke = clone.stroke.clone();
                }
            }
            out.kind = kind;
            out.transform = clone.transform * f.inverse();
            out.fill = master.fill.clone();
            out.stroke = master.stroke.clone();
            out.node_types = master.node_types.clone();
        } else {
            let ShapeKind::ClipFrame { frame, .. } = &clone.kind else {
                return None;
            };
            let f = frame.transform;
            out.kind = master.kind.clone();
            out.transform = clone.transform * f;
            out.fill = if own(Prop::Fill) {
                frame.fill.clone()
            } else {
                master.fill.clone()
            };
            out.stroke = if own(Prop::Outline) {
                frame.stroke.clone()
            } else {
                master.stroke.clone()
            };
            out.node_types = master.node_types.clone();
        }
        let next: Vec<(Prop, Follow)> = props_of(master)
            .iter()
            .map(|p| {
                let f = if own(*p) && *p != Prop::Shape {
                    Follow::Own
                } else {
                    Follow::Linked(hash_prop(master, *p), hash_prop(&out, *p))
                };
                (*p, f)
            })
            .collect();
        out.data = link_data(&clone.data, master.id, &next);
        Some(out)
    }

    /// After a recorded step: clones whose own value changed keep it from
    /// now on; masters whose value changed pass it on to their clones. The
    /// changes join the step just recorded. Nothing happens after an undo
    /// or a redo (the snapshot already holds clones and masters together).
    pub fn sync_object_clones(&mut self) {
        let revision = self.engine.revision();
        if revision == self.clone_sync_revision {
            return;
        }
        self.clone_sync_revision = revision;
        if !self.engine.at_recorded_step() {
            return;
        }
        let pairs = self.object_clones();
        if pairs.is_empty() {
            return;
        }
        let mut cmds = Vec::new();
        for (clone_id, master_id) in pairs {
            let Some(clone) = self.doc().find_shape(clone_id).cloned() else {
                continue;
            };
            let Some((_, state)) = clone_link(&clone.data) else {
                continue;
            };
            let Some(master) = self.doc().find_shape(master_id).cloned() else {
                continue;
            };
            // The master became a clip frame (Place Inside Frame) or a
            // plain object again (Extract Contents): the clone does the
            // same where it stands, holding what the master holds.
            if let Some(rewrapped) = self.rewrap_clone(&master, &clone, &state) {
                cmds.push(Command::ReplaceShapes {
                    replacements: vec![(clone_id, rewrapped)],
                });
                continue;
            }
            let mut after = clone.clone();
            let mut new_state = Vec::with_capacity(state.len());
            let mut changed = false;
            for (p, f) in state {
                let next = match f {
                    Follow::Own => Follow::Own,
                    Follow::Linked(m, c) => {
                        if hash_prop(&clone, p) != c {
                            changed = true;
                            Follow::Own
                        } else if hash_prop(&master, p) != m {
                            changed = true;
                            self.push_prop(&master, &mut after, p, &mut cmds);
                            Follow::Linked(hash_prop(&master, p), hash_prop(&after, p))
                        } else {
                            f
                        }
                    }
                };
                new_state.push((p, next));
            }
            if changed {
                cmds.push(Command::SetObjectData {
                    shape: clone_id,
                    data: link_data(&clone.data, master_id, &new_state),
                });
            }
        }
        for c in &cmds {
            if let Err(e) = self.engine.amend(c) {
                log::warn!("clone update: {e}");
            }
        }
        self.clone_sync_revision = self.engine.revision();
    }

    /// Break the link of the selected clones: they become plain objects.
    pub fn unlink_clones(&mut self) {
        let mut cmds = Vec::new();
        for id in &self.selection {
            if let Some(s) = self.doc().find_shape(*id) {
                if clone_link(&s.data).is_some() {
                    cmds.push(Command::SetObjectData {
                        shape: *id,
                        data: unlinked_data(&s.data),
                    });
                }
            }
        }
        if !cmds.is_empty() {
            let _ = self.engine.run_batch("Break Clone Link", &cmds);
            self.clone_sync_revision = self.engine.revision();
        }
    }

    /// Replace with Object / Replace with Clones (#4220): the next click
    /// picks the object the selected ones are replaced by.
    pub fn start_replace_objects(&mut self, clones: bool) {
        if self.selection.is_empty() {
            return;
        }
        self.pending_replace = Some(clones);
        self.status = tr("status.click_replacement");
    }

    /// Replace every selected object by a copy of `source`, or a clone of
    /// it, each centred where the object was and in its place in the
    /// stacking order (#4220); `fit` scales each to fit the object's box,
    /// keeping its proportions. The source itself, when selected, stays.
    /// One undo step; the replacements are selected.
    pub fn replace_selection_with(&mut self, source: ShapeId, clones: bool, fit: bool) {
        let Some(src) = self.doc().find_shape(source).cloned() else {
            return;
        };
        // A clone's own master: clones of clones are not made.
        let (master, src) = match clone_link(&src.data) {
            Some((m, _)) if clones => match self.doc().find_shape(m).cloned() {
                Some(ms) => (m, ms),
                None => (source, src),
            },
            _ => (source, src),
        };
        let sb = src.bounds();
        if !(sb.width().is_finite() && sb.height().is_finite()) {
            return;
        }
        let targets: Vec<Shape> = self
            .selected_shapes()
            .into_iter()
            .filter(|s| s.id != source && s.id != master)
            .collect();
        let mut replacements = Vec::new();
        let mut ids = Vec::new();
        for t in &targets {
            let tb = t.bounds();
            if !(tb.width().is_finite() && tb.height().is_finite()) {
                continue;
            }
            let scale = if fit && sb.width() > 1e-9 && sb.height() > 1e-9 {
                (tb.width() / sb.width()).min(tb.height() / sb.height())
            } else {
                1.0
            };
            let scale = if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            };
            let id = self.engine.new_shape_id();
            let mut shape = crate::app::reid_pub(src.clone(), id, &mut self.engine);
            shape.transform = tracedraw_core::Affine::translate(tb.center().to_vec2())
                * tracedraw_core::Affine::scale(scale)
                * tracedraw_core::Affine::translate(-sb.center().to_vec2())
                * shape.transform;
            shape.uid = None;
            if clones {
                let state: Vec<(Prop, Follow)> = props_of(&src)
                    .iter()
                    .map(|p| (*p, Follow::Linked(hash_prop(&src, *p), hash_prop(&shape, *p))))
                    .collect();
                shape.data = link_data(&shape.data, master, &state);
            } else {
                shape.data = unlinked_data(&shape.data);
            }
            ids.push(id);
            replacements.push((t.id, shape));
        }
        if replacements.is_empty() {
            self.status = tr("status.cancelled");
            return;
        }
        let label = if clones {
            "Replace with Clones"
        } else {
            "Replace with Object"
        };
        if let Err(e) = self
            .engine
            .run_batch(label, &[Command::ReplaceShapes { replacements }])
        {
            self.status = e.to_string();
            return;
        }
        self.clone_sync_revision = self.engine.revision();
        self.select(ids);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, Color, Fill, Stroke};

    fn rect(app: &mut App, x: f64) -> ShapeId {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.sync_object_clones();
        id
    }

    fn fill_of(app: &App, id: ShapeId) -> Fill {
        app.doc().find_shape(id).expect("shape").fill.clone()
    }

    fn red() -> Fill {
        Fill::Solid(Color::rgb8(255, 0, 0))
    }

    fn blue() -> Fill {
        Fill::Solid(Color::rgb8(0, 0, 255))
    }

    /// Replace with Object and Replace with Clones (#4220): each selected
    /// object gives way to the picked one, centred where it was and in
    /// its place in the order; clones follow the source's fill; fitted,
    /// they take the object's size.
    #[test]
    fn selected_objects_are_replaced_by_copies_or_clones() {
        let mut app = App::headless();
        let a = rect(&mut app, 0.0);
        let b = rect(&mut app, 100.0);
        let star = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(200.0, 0.0, 210.0, 10.0),
                arc: None,
            })
            .expect("ellipse");
        let c = rect(&mut app, 300.0);
        app.sync_object_clones();
        app.select(vec![a, b, star]);
        app.start_replace_objects(true);
        assert_eq!(app.pending_replace, Some(true));
        app.pending_replace = None;
        app.replace_selection_with(star, true, false);
        assert!(app.doc().find_shape(a).is_none());
        assert!(app.doc().find_shape(b).is_none());
        assert!(app.doc().find_shape(star).is_some(), "the source stays");
        let new = app.selection.clone();
        assert_eq!(new.len(), 2);
        for (id, cx) in new.iter().zip([10.0, 110.0]) {
            let s = app.doc().find_shape(*id).expect("replacement");
            let bb = s.bounds();
            assert!((bb.center().x - cx).abs() < 1e-6, "{bb:?}");
            assert!((bb.center().y - 20.0).abs() < 1e-6, "{bb:?}");
            assert!((bb.width() - 10.0).abs() < 1e-6, "kept its size");
            assert_eq!(app.clone_master_of(*id), Some(star));
        }
        // In the order of the ones they replaced: below the source and c.
        let order: Vec<ShapeId> = app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        let pos = |id: ShapeId| order.iter().position(|x| *x == id).unwrap_or(99);
        assert!(pos(new[0]) < pos(star) && pos(new[1]) < pos(c));
        // The clones follow the source.
        app.select(vec![star]);
        app.run(Command::SetFill {
            shapes: vec![star],
            fill: red(),
        });
        app.sync_object_clones();
        assert_eq!(fill_of(&app, new[0]), red());
        // Plain copies, fitted to the object (20 x 20 from 10 x 10).
        app.select(vec![c]);
        app.replace_selection_with(star, false, true);
        let r = app.selection[0];
        assert_eq!(app.clone_master_of(r), None);
        let bb = app.doc().find_shape(r).expect("copy").bounds();
        assert!((bb.width() - 20.0).abs() < 1e-6, "{bb:?}");
        assert!((bb.center().x - 310.0).abs() < 1e-6);
    }

    fn cloned(app: &mut App, master: ShapeId) -> ShapeId {
        app.select(vec![master]);
        app.clone_selection();
        let clone = app.selection[0];
        assert_ne!(clone, master);
        assert_eq!(app.clone_master_of(clone), Some(master));
        clone
    }

    /// A clone saved in a CorelDRAW 2018 file and opened again still
    /// follows its master (#2879): the link came back without its data,
    /// and with it hashes of values the file writes its own way.
    #[test]
    fn a_clone_saved_as_cdr_still_follows_its_master() {
        if crate::files::WEB {
            return;
        }
        let mut app = App::headless();
        let master = rect(&mut app, 10.0);
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: red(),
        });
        let clone = cloned(&mut app, master);
        // The clone's own outline: it stays its own after the file.
        let own = Some(Stroke::hairline(Color::rgb8(0, 128, 0)));
        app.run(Command::SetStroke {
            shapes: vec![clone],
            stroke: own.clone(),
        });
        let dir = std::env::temp_dir().join(format!("tracedraw-clone2879-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("clones.cdr");
        let bytes = tracedraw_cdr::write::document_to_cdr_version(app.doc(), 20);
        std::fs::write(&path, bytes).expect("write");
        let mut back = App::headless();
        back.open_path(path);
        let pairs = back.object_clones();
        assert_eq!(pairs.len(), 1, "one clone, linked");
        let (clone, master) = pairs[0];
        back.run(Command::SetFill {
            shapes: vec![master],
            fill: blue(),
        });
        assert_eq!(fill_of(&back, clone), blue(), "follows the master's fill");
        let outline = |app: &App| app.doc().find_shape(clone).expect("clone").stroke.clone();
        let before = outline(&back);
        back.run(Command::SetStroke {
            shapes: vec![master],
            stroke: Some(Stroke::hairline(Color::rgb8(9, 9, 9))),
        });
        assert_eq!(outline(&back), before, "its own outline stays");
        assert_eq!(back.clone_master_of(clone), Some(master));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clone_follows_its_master_until_it_is_edited() {
        let mut app = App::headless();
        let master = rect(&mut app, 10.0);
        let clone = cloned(&mut app, master);
        // The master's fill, outline and shape pass on.
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: red(),
        });
        assert_eq!(fill_of(&app, clone), red());
        let thick = Some(Stroke::hairline(Color::rgb8(0, 128, 0)));
        app.run(Command::SetStroke {
            shapes: vec![master],
            stroke: thick.clone(),
        });
        assert_eq!(app.doc().find_shape(clone).expect("clone").stroke, thick);
        app.run(Command::SetShapeKind {
            shape: master,
            kind: ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 30.0, 40.0),
                arc: None,
            },
        });
        assert!(matches!(
            app.doc().find_shape(clone).map(|s| &s.kind),
            Some(ShapeKind::Ellipse { .. })
        ));
        // One Undo takes the master's change and the clone's back.
        app.undo();
        assert!(matches!(
            app.doc().find_shape(clone).map(|s| &s.kind),
            Some(ShapeKind::Rect { .. })
        ));
        assert!(matches!(
            app.doc().find_shape(master).map(|s| &s.kind),
            Some(ShapeKind::Rect { .. })
        ));
        // The clone's own fill stops it following the master's fill only.
        app.run(Command::SetFill {
            shapes: vec![clone],
            fill: blue(),
        });
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: red(),
        });
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: Fill::None,
        });
        assert_eq!(fill_of(&app, clone), blue());
        let other = Some(Stroke::hairline(Color::BLACK));
        app.run(Command::SetStroke {
            shapes: vec![master],
            stroke: other.clone(),
        });
        assert_eq!(app.doc().find_shape(clone).expect("clone").stroke, other);
        // Moving the master leaves the clone where it is.
        let before = app.doc().find_shape(clone).expect("clone").bounds();
        app.run(Command::TransformShapes {
            shapes: vec![master],
            transform: tracedraw_core::Affine::translate((50.0, 0.0)),
        });
        assert_eq!(app.doc().find_shape(clone).expect("clone").bounds(), before);
        // Revert to Master: the master's fill again, and following again.
        app.select(vec![clone]);
        assert!(app.selection_has_clone());
        app.revert_clones_to_master();
        assert_eq!(fill_of(&app, clone), Fill::None);
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: red(),
        });
        assert_eq!(fill_of(&app, clone), red());
    }

    /// Objects placed inside a master show inside its clones too
    /// (#6454), where each clone stands, also once the master was moved.
    #[test]
    fn objects_placed_inside_a_master_show_inside_its_clones() {
        let mut app = App::headless();
        let master = rect(&mut app, 10.0);
        app.run(Command::TransformShapes {
            shapes: vec![master],
            transform: tracedraw_core::Affine::translate((5.0, 0.0)),
        });
        let clone = cloned(&mut app, master);
        let dot = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(18.0, 18.0, 22.0, 22.0),
                arc: None,
            })
            .expect("ellipse");
        app.sync_object_clones();
        let mb = app.doc().find_shape(master).expect("master").bounds();
        let cb = app.doc().find_shape(clone).expect("clone").bounds();
        app.place_inside(vec![dot], master);
        app.sync_object_clones();
        let m = app.doc().find_shape(master).expect("master");
        let c = app.doc().find_shape(clone).expect("clone");
        let ShapeKind::ClipFrame { contents, .. } = &c.kind else {
            panic!("the clone holds what the master holds: {:?}", c.kind);
        };
        assert_eq!(contents.len(), 1);
        assert!((m.bounds().center().x - mb.center().x).abs() < 1e-6);
        let cb2 = c.bounds();
        assert!(
            (cb2.center().x - cb.center().x).abs() < 1e-6,
            "{cb:?} {cb2:?}"
        );
        assert!((cb2.width() - cb.width()).abs() < 1e-6, "{cb:?} {cb2:?}");
        assert_eq!(app.clone_master_of(clone), Some(master));
        // What it holds lies in the clone as in the master, shifted alike.
        let inner = |s: &Shape| match &s.kind {
            ShapeKind::ClipFrame { contents, .. } => (s.transform * contents[0].transform)
                .transform_rect_bbox(match &contents[0].kind {
                    ShapeKind::Ellipse { rect, .. } => *rect,
                    _ => panic!("ellipse"),
                }),
            _ => panic!("clip frame"),
        };
        let shift = cb.center() - mb.center();
        let (mi, ci) = (inner(m), inner(c));
        assert!(
            ((ci.center() - mi.center()) - shift).hypot() < 1e-6,
            "{mi:?} {ci:?}"
        );
        // More objects placed inside follow too.
        let more = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(20.0, 20.0, 24.0, 24.0),
                arc: None,
            })
            .expect("ellipse");
        app.sync_object_clones();
        app.place_inside(vec![more], master);
        app.sync_object_clones();
        let c = app.doc().find_shape(clone).expect("clone");
        let ShapeKind::ClipFrame { contents, .. } = &c.kind else {
            panic!("clip frame");
        };
        assert_eq!(contents.len(), 2);
        // Extract Contents: the clone is its plain self again, in place.
        app.run(Command::ExtractContents { clip: master });
        app.sync_object_clones();
        let c = app.doc().find_shape(clone).expect("clone");
        assert!(matches!(c.kind, ShapeKind::Rect { .. }), "{:?}", c.kind);
        let cb3 = c.bounds();
        assert!(
            (cb3.center().x - cb.center().x).abs() < 1e-6,
            "{cb:?} {cb3:?}"
        );
        // And still follows the master's fill.
        app.run(Command::SetFill {
            shapes: vec![master],
            fill: red(),
        });
        app.sync_object_clones();
        assert_eq!(fill_of(&app, clone), red());
        // One Undo takes the fill back from both.
        app.undo();
        assert_eq!(fill_of(&app, clone), Fill::None);
    }

    #[test]
    fn select_master_and_clones() {
        let mut app = App::headless();
        let master = rect(&mut app, 10.0);
        let a = cloned(&mut app, master);
        let b = cloned(&mut app, master);
        app.select(vec![a]);
        app.select_clone_masters();
        assert_eq!(app.selection, vec![master]);
        assert!(app.selection_has_clones());
        app.select_clones_of_selection();
        let mut got = app.selection.clone();
        got.sort();
        assert_eq!(got, vec![a, b]);
        // No clone of a clone.
        app.select(vec![a]);
        assert!(!app.can_clone());
        app.clone_selection();
        assert_eq!(app.selection, vec![a]);
        assert_eq!(app.status, tr("status.clone_of_clone"));
    }

    /// The status bar and the Objects docker say what a clone, its master
    /// and a symmetry are (#2877, #2997): before, each read as the plain
    /// object it is made of.
    #[test]
    fn clones_masters_and_symmetries_say_what_they_are() {
        use crate::i18n::trf;
        let mut app = App::headless();
        let master = rect(&mut app, 10.0);
        let kind = crate::ui::dockers::kind_name(&app.doc().find_shape(master).expect("m").kind);
        let a = cloned(&mut app, master);
        let _b = cloned(&mut app, master);
        app.select(vec![a]);
        let info = crate::ui::status::object_info(&app);
        assert!(
            info.contains(&trf("status.clone_kind", &[("k", &kind)])),
            "{info}"
        );
        let clone = app.doc().find_shape(a).expect("clone").clone();
        assert_eq!(
            crate::ui::objects_docker::object_label(&clone),
            trf("status.clone_kind", &[("k", &kind)])
        );
        app.select(vec![master]);
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains("(2"), "two clones follow the master: {info}");
        // A symmetry.
        let other = rect(&mut app, 80.0);
        app.run(Command::SetEffects {
            shape: other,
            effects: vec![tracedraw_core::live::Effect::Symmetry {
                center: tracedraw_core::geometry::Point::new(100.0, 20.0),
                angle: 90.0,
                lines: 1,
                rotate: false,
            }],
        });
        app.select(vec![other]);
        let info = crate::ui::status::object_info(&app);
        assert!(
            info.contains(&trf("status.symmetry_kind", &[("k", &kind)])),
            "{info}"
        );
        let sym = app.doc().find_shape(other).expect("sym").clone();
        assert_eq!(
            crate::ui::objects_docker::object_label(&sym),
            trf("status.symmetry_kind", &[("k", &kind)])
        );
    }

    #[test]
    fn a_group_clone_follows_the_group_with_ids_of_its_own() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0);
        let b = rect(&mut app, 40.0);
        app.select(vec![a, b]);
        app.group_selection();
        let group = app.selection[0];
        app.sync_object_clones();
        let clone = cloned(&mut app, group);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: red(),
        });
        let doc = app.doc();
        let ShapeKind::Group { children } = &doc.find_shape(clone).expect("clone").kind else {
            panic!("a group");
        };
        assert_eq!(children.len(), 2);
        assert!(children.iter().any(|c| c.fill == red()));
        assert!(children.iter().all(|c| c.id != a && c.id != b));
    }

    #[test]
    fn broken_link_data_is_ignored() {
        let data = vec![
            (MASTER.to_string(), "x".to_string()),
            (STATE.to_string(), "fill:zz".to_string()),
        ];
        assert!(clone_link(&data).is_none());
        let data = vec![
            (MASTER.to_string(), "7".to_string()),
            (
                STATE.to_string(),
                "fill:zz/1;bogus:own;outline;shape:own".to_string(),
            ),
        ];
        let (m, st) = clone_link(&data).expect("a link");
        assert_eq!(m, ShapeId(7));
        assert_eq!(st, vec![(Prop::Shape, Follow::Own)]);
    }
}
