//! Linked paragraph text frames (Text > Paragraph Text Frame > Link / Unlink).
//!
//! A chain is a list of paragraph frames; the text of the whole chain lives
//! in the frames in order and overflow flows from one frame into the next.
//! Links are kept in the object data of each frame (`text.next`,
//! `text.prev`, shape ids), so they survive save and load without a model
//! change. Re-flow runs after typing, linking and resizing a frame.
//!
//! Not the linked text content of `content_link.rs` (texts that hold the
//! same characters); a frame takes part in one or the other.

use crate::app::App;
use crate::i18n::tr;
use std::collections::HashMap;
use tracedraw_core::{
    document::text_outline::TextRequest,
    document::{Shape, ShapeKind, TextSpan},
    geometry::Point,
    Command, ShapeId,
};

const NEXT: &str = "text.next";
const PREV: &str = "text.prev";

fn data_id(data: &[(String, String)], key: &str) -> Option<ShapeId> {
    data.iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .map(ShapeId)
}

fn with_key(
    mut data: Vec<(String, String)>,
    key: &str,
    value: Option<ShapeId>,
) -> Vec<(String, String)> {
    data.retain(|(k, _)| k != key);
    if let Some(v) = value {
        data.push((key.to_string(), v.raw().to_string()));
    }
    data
}

/// Take the chain links out of a copied object's data: a copy is not in
/// its original's chain (see [`relink_copies`] for chains copied whole).
pub fn without_links(data: &mut Vec<(String, String)>) {
    data.retain(|(k, _)| k != NEXT && k != PREV);
}

/// Copies whose links were taken out, `copies[i]` made of `originals[i]`
/// with the same structure (groups and clip frames copied member by
/// member, in order): a link to a frame copied along points to its copy,
/// so a chain copied whole stays a chain of the copies; a link to any
/// other frame stays out. A blend whose end object was copied along ends
/// at that copy: it still named the original's end, so a pasted or
/// duplicated blend drew its steps back to the original, and in another
/// drawing to whatever object had that number there.
pub fn relink_copies(originals: &[Shape], copies: &mut [Shape]) {
    fn map_ids(o: &Shape, c: &Shape, map: &mut HashMap<ShapeId, ShapeId>) {
        map.insert(o.id, c.id);
        match (&o.kind, &c.kind) {
            (ShapeKind::Group { children: a }, ShapeKind::Group { children: b }) => {
                for (x, y) in a.iter().zip(b) {
                    map_ids(x, y, map);
                }
            }
            (
                ShapeKind::ClipFrame {
                    frame: fa,
                    contents: a,
                },
                ShapeKind::ClipFrame {
                    frame: fb,
                    contents: b,
                },
            ) => {
                map_ids(fa, fb, map);
                for (x, y) in a.iter().zip(b) {
                    map_ids(x, y, map);
                }
            }
            _ => {}
        }
    }
    fn relink(o: &Shape, c: &mut Shape, map: &HashMap<ShapeId, ShapeId>) {
        for key in [NEXT, PREV] {
            if let Some(to) = data_id(&o.data, key).and_then(|id| map.get(&id)) {
                c.data = with_key(std::mem::take(&mut c.data), key, Some(*to));
            }
        }
        // A text put inside a shape copied along is inside that copy; a
        // copy made without the shape is a plain frame.
        if let ShapeKind::Text { para, .. } = &mut c.kind {
            if let Some(was) = para.inside {
                para.inside = map.get(&was).copied();
            }
        }
        // A dimension copied with the object it measures measures the
        // copy: its anchors named the original, so the copied dimension
        // followed the original rectangle and not its own (#3345).
        if let Some(mut d) = crate::dimensions::Dimension::of(o) {
            let mut moved = false;
            for a in &mut d.anchors {
                if let Some(to) = map.get(&a.shape) {
                    a.shape = *to;
                    moved = true;
                }
            }
            if moved {
                c.data = crate::dimensions::with_data(std::mem::take(&mut c.data), &d);
            }
        }
        for e in &mut c.effects {
            if let tracedraw_core::live::Effect::Blend {
                end_id: Some(end), ..
            } = e
            {
                if let Some(to) = map.get(end) {
                    *end = *to;
                }
            }
        }
        match (&o.kind, &mut c.kind) {
            (ShapeKind::Group { children: a }, ShapeKind::Group { children: b }) => {
                for (x, y) in a.iter().zip(b) {
                    relink(x, y, map);
                }
            }
            (
                ShapeKind::ClipFrame {
                    frame: fa,
                    contents: a,
                },
                ShapeKind::ClipFrame {
                    frame: fb,
                    contents: b,
                },
            ) => {
                relink(fa, fb, map);
                for (x, y) in a.iter().zip(b) {
                    relink(x, y, map);
                }
            }
            _ => {}
        }
    }
    let mut map = HashMap::new();
    for (o, c) in originals.iter().zip(copies.iter()) {
        map_ids(o, c, &mut map);
    }
    for (o, c) in originals.iter().zip(copies.iter_mut()) {
        relink(o, c, &map);
    }
}

/// The paragraph frames among `shapes` (inside groups and clip frames
/// too) that a PDF import marked as one chain
/// ([`tracedraw_io::pdf_paragraphs::FLOW_KEY`], #2323), now that they
/// have the ids they keep: the object data each is to get, the mark taken
/// out and the links to the frames before and after it put in. A frame
/// whose partner did not come along (a page left out) just loses the mark.
pub fn imported_flow_links(shapes: &[&Shape]) -> Vec<(ShapeId, Vec<(String, String)>)> {
    use tracedraw_io::pdf_paragraphs::FLOW_KEY;
    fn walk<'a>(s: &'a Shape, out: &mut Vec<(&'a Shape, usize, usize)>) {
        if let Some((_, v)) = s.data.iter().find(|(k, _)| k == FLOW_KEY) {
            let mut parts = v.split(':').map(|p| p.parse::<usize>().ok());
            if let (Some(Some(chain)), Some(Some(place))) = (parts.next(), parts.next()) {
                out.push((s, chain, place));
            } else {
                out.push((s, usize::MAX, 0));
            }
        }
        match &s.kind {
            ShapeKind::Group { children } => {
                for c in children {
                    walk(c, out);
                }
            }
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, out);
                for c in contents {
                    walk(c, out);
                }
            }
            _ => {}
        }
    }
    let mut marked = Vec::new();
    for s in shapes {
        walk(s, &mut marked);
    }
    marked.sort_by_key(|(_, chain, place)| (*chain, *place));
    let mut out = Vec::with_capacity(marked.len());
    for (i, (s, chain, _)) in marked.iter().enumerate() {
        let linked = |j: Option<usize>| {
            j.and_then(|j| marked.get(j))
                .filter(|(o, c, _)| c == chain && *c != usize::MAX && o.id != s.id)
                .map(|(o, _, _)| o.id)
        };
        let prev = linked(i.checked_sub(1));
        let next = linked(Some(i + 1));
        let mut data: Vec<(String, String)> = s
            .data
            .iter()
            .filter(|(k, _)| k != FLOW_KEY)
            .cloned()
            .collect();
        without_links(&mut data);
        let data = with_key(with_key(data, PREV, prev), NEXT, next);
        out.push((s.id, data));
    }
    out
}

impl App {
    /// Link the paragraph frames a PDF import marked as one chain among
    /// the objects `ids` just brought in (see [`imported_flow_links`]).
    pub fn link_imported_flows(&mut self, ids: &[ShapeId]) {
        let links = {
            let shapes: Vec<&Shape> = ids
                .iter()
                .filter_map(|id| self.doc().find_shape(*id))
                .collect();
            imported_flow_links(&shapes)
        };
        if links.is_empty() {
            return;
        }
        let cmds: Vec<Command> = links
            .into_iter()
            .map(|(shape, data)| Command::SetObjectData { shape, data })
            .collect();
        let _ = self.engine.run_batch("Import", &cmds);
    }

    fn frame_data(&self, id: ShapeId) -> Option<Vec<(String, String)>> {
        let s = self.doc().find_shape(id)?;
        matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }).then(|| s.data.clone())
    }

    /// Next frame in the chain, if any and still present.
    pub fn next_frame(&self, id: ShapeId) -> Option<ShapeId> {
        let next = data_id(&self.frame_data(id)?, NEXT)?;
        self.frame_data(next).map(|_| next)
    }

    /// Previous frame in the chain, if any and still present.
    pub fn prev_frame(&self, id: ShapeId) -> Option<ShapeId> {
        let prev = data_id(&self.frame_data(id)?, PREV)?;
        self.frame_data(prev).map(|_| prev)
    }

    /// First frame of the chain containing `id`.
    pub fn chain_head(&self, id: ShapeId) -> ShapeId {
        let mut cur = id;
        let mut guard = 0;
        while let Some(p) = self.prev_frame(cur) {
            cur = p;
            guard += 1;
            if guard > 1000 {
                break;
            }
        }
        cur
    }

    /// All frames of the chain starting at its head, in flow order.
    pub fn chain_of(&self, id: ShapeId) -> Vec<ShapeId> {
        let mut out = vec![self.chain_head(id)];
        let mut guard = 0;
        while let Some(n) = self.next_frame(*out.last().unwrap_or(&id)) {
            if out.contains(&n) {
                break;
            }
            out.push(n);
            guard += 1;
            if guard > 1000 {
                break;
            }
        }
        out
    }

    pub fn is_linked_frame(&self, id: ShapeId) -> bool {
        self.next_frame(id).is_some() || self.prev_frame(id).is_some()
    }

    /// Link the two selected paragraph frames: the first selected flows into
    /// the second. The second frame's own text is appended to the chain.
    /// An empty frame of no chain always takes the overflow of the other
    /// one, whichever was picked first: the text stays in the frame it
    /// starts in (picked first, the empty frame took all of it).
    pub fn link_text_frames(&mut self) {
        let [a, b] = self.selection.as_slice() else {
            self.status = tr("status.link_needs_two_frames");
            return;
        };
        let (a, b) = (*a, *b);
        let (a, b) = if self.lone_empty_frame(a) && !self.lone_empty_frame(b) {
            (b, a)
        } else {
            (a, b)
        };
        self.link_frames(a, b);
    }

    /// Text > Paragraph Text Frame > Put Text Inside Shape: with one text
    /// and one closed shape selected, the text becomes a frame as large
    /// as the shape and its lines stay inside the shape's outline, also
    /// after the shape is moved or edited (discussion #3238). The text
    /// goes over the shape when it was under it.
    pub fn put_text_inside_shape(&mut self) {
        use tracedraw_core::geometry::Shape as _;
        let picked = self.selected_shapes();
        let text = picked
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::Text { on_path: None, .. }));
        let shape = picked.iter().find(|s| {
            !matches!(s.kind, ShapeKind::Text { .. })
                && s.page_path()
                    .elements()
                    .iter()
                    .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
        });
        let (Some(text), Some(shape), 2) = (text, shape, picked.len()) else {
            self.status = tr("status.inside_needs_text_and_shape");
            return;
        };
        let ShapeKind::Text {
            spans, align, para, ..
        } = text.kind.clone()
        else {
            return;
        };
        // The shape's box in the text's own space: the frame the lines
        // are laid in before the outline narrows them.
        let room = (text.transform.inverse() * shape.page_path()).bounding_box();
        if !(room.width() > 0.0 && room.height() > 0.0) {
            self.status = tr("status.inside_needs_text_and_shape");
            return;
        }
        let mut para = para;
        para.inside = Some(shape.id);
        let mut cmds = vec![Command::SetShapeKind {
            shape: text.id,
            kind: ShapeKind::Text {
                spans,
                origin: Point::new(room.x0, room.y0),
                frame: Some(tracedraw_core::geometry::Size::new(
                    room.width(),
                    room.height(),
                )),
                align,
                para,
                on_path: None,
            },
        }];
        if let (Ok((lt, it)), Ok((ls, is))) =
            (self.doc().locate(text.id), self.doc().locate(shape.id))
        {
            if lt == ls && it < is {
                cmds.push(Command::Reorder {
                    shape: text.id,
                    layer: ls,
                    index: is,
                });
            }
        }
        let id = text.id;
        if self.engine.run_batch("Put Text Inside Shape", &cmds).is_ok() {
            self.select(vec![id]);
            self.status = tr("status.text_put_inside");
        }
    }

    /// `id` is a paragraph frame with no characters, in no chain.
    fn lone_empty_frame(&self, id: ShapeId) -> bool {
        let empty = matches!(
            self.doc().find_shape(id).map(|s| &s.kind),
            Some(ShapeKind::Text { spans, frame: Some(_), .. })
                if tracedraw_core::spans_char_count(spans) == 0
        );
        empty && !self.is_linked_frame(id)
    }

    /// Link frame `a` to flow into `b` (on any page): false, with the
    /// reason on the status bar, when they cannot be linked.
    pub fn link_frames(&mut self, a: ShapeId, b: ShapeId) -> bool {
        let (Some(da), Some(db)) = (self.frame_data(a), self.frame_data(b)) else {
            self.status = tr("status.link_needs_two_frames");
            return false;
        };
        if a == b
            || self.chain_of(a).contains(&b)
            || self.next_frame(a).is_some()
            || self.prev_frame(b).is_some()
        {
            self.status = tr("status.link_already");
            return false;
        }
        // A frame whose text content is linked (Link Text Content) keeps
        // all of its text: it flows into no other frame (#1568).
        let content_linked = |id| {
            self.doc()
                .find_shape(id)
                .and_then(tracedraw_core::linked_text::link_of)
                .is_some()
        };
        if content_linked(a) || content_linked(b) {
            self.status = tr("status.flow_not_content_linked");
            return false;
        }
        let cmds = vec![
            Command::SetObjectData {
                shape: a,
                data: with_key(da, NEXT, Some(b)),
            },
            Command::SetObjectData {
                shape: b,
                data: with_key(db, PREV, Some(a)),
            },
        ];
        let _ = self.engine.run_batch("Link Frames", &cmds);
        self.reflow_chain(a);
        self.status = tr("status.frames_linked");
        true
    }

    /// The frame whose flow tab is under the screen point `at` (Pick
    /// tool): a frame shown with a tab that flows into no other frame.
    pub fn flow_tab_at(&self, at: egui::Pos2) -> Option<ShapeId> {
        self.shown_text_frames(None)
            .into_iter()
            .filter(|f| (f.overflow || f.chosen) && !f.linked)
            .find(|f| {
                let a = self.view.to_screen(f.corners[0]);
                let b = self.view.to_screen(f.corners[1]);
                crate::canvas::flow_tab_rect(a, b, self.handle_size())
                    .expand(2.0)
                    .contains(at)
            })
            .map(|f| f.id)
    }

    /// The frame whose top tab is under the screen point `at` (Pick
    /// tool): a picked frame that no other frame flows into yet.
    pub fn flow_in_tab_at(&self, at: egui::Pos2) -> Option<ShapeId> {
        self.shown_text_frames(None)
            .into_iter()
            .filter(|f| f.chosen && !f.receives)
            .find(|f| {
                let a = self.view.to_screen(f.corners[3]);
                let b = self.view.to_screen(f.corners[2]);
                crate::canvas::flow_in_tab_rect(a, b, self.handle_size())
                    .expand(2.0)
                    .contains(at)
            })
            .map(|f| f.id)
    }

    /// The flow tab under the screen point `at` whatever the tool, with
    /// whether it is a frame's top tab (`true`: text flows into it) or
    /// its bottom one. Nothing is looked up while no frame can show (no
    /// Show Text Frames, nothing selected or edited): the pointer asks
    /// at every frame.
    pub fn any_flow_tab_at(&self, at: egui::Pos2) -> Option<(ShapeId, bool)> {
        if !self.settings.show_text_frames && self.selection.is_empty() && self.text_edit.is_none()
        {
            return None;
        }
        // The frames are looked up once for both kinds of tab: as
        // `flow_tab_at`, then as `flow_in_tab_at`.
        let frames = self.shown_text_frames(None);
        let hs = self.handle_size();
        let screen = |p| self.view.to_screen(p);
        frames
            .iter()
            .find(|f| {
                (f.overflow || f.chosen)
                    && !f.linked
                    && crate::canvas::flow_tab_rect(screen(f.corners[0]), screen(f.corners[1]), hs)
                        .expand(2.0)
                        .contains(at)
            })
            .map(|f| (f.id, false))
            .or_else(|| {
                frames
                    .iter()
                    .find(|f| {
                        f.chosen
                            && !f.receives
                            && crate::canvas::flow_in_tab_rect(
                                screen(f.corners[3]),
                                screen(f.corners[2]),
                                hs,
                            )
                            .expand(2.0)
                            .contains(at)
                    })
                    .map(|f| (f.id, true))
            })
    }

    /// A press on a flow tab at the screen point `at` with any tool
    /// (#1914, #1986): the text being edited is finished and the link
    /// starts, the next click (or the end of the drag, `drag`) saying
    /// where the text flows. `false` off the tabs.
    pub fn press_flow_tab(&mut self, at: egui::Pos2, drag: bool) -> bool {
        let Some((id, incoming)) = self.any_flow_tab_at(at) else {
            return false;
        };
        self.finish_text();
        if incoming {
            self.start_text_link_in(id);
        } else {
            self.start_text_link(id);
        }
        self.text_link_from_tab = drag;
        true
    }

    /// A click on a frame's flow tab: the next click says where its text
    /// flows on (#371).
    pub fn start_text_link(&mut self, from: ShapeId) {
        self.pending_text_link = Some(from);
        self.text_link_incoming = false;
        self.status = tr("status.flow_text_where");
    }

    /// A click on a frame's top tab: the next click says which frame's
    /// text flows into it (a new frame on empty space).
    pub fn start_text_link_in(&mut self, to: ShapeId) {
        self.pending_text_link = Some(to);
        self.text_link_incoming = true;
        self.status = tr("status.flow_text_from");
    }

    /// Let go of a pending link (Esc, a right click).
    pub fn cancel_text_link(&mut self) {
        self.pending_text_link = None;
        self.text_link_drag = None;
        self.text_link_incoming = false;
        self.text_link_from_tab = false;
    }

    /// The screen point the pending link's line starts from: the middle of
    /// the tab it came from.
    pub fn text_link_origin(&self) -> Option<egui::Pos2> {
        let id = self.pending_text_link?;
        let s = self.doc().find_shape(id)?;
        let c = s.text_frame_corners()?;
        let (a, b) = if self.text_link_incoming {
            (c[3], c[2])
        } else {
            (c[0], c[1])
        };
        let (a, b) = (self.view.to_screen(a), self.view.to_screen(b));
        Some(if self.text_link_incoming {
            crate::canvas::flow_in_tab_rect(a, b, self.handle_size()).center()
        } else {
            crate::canvas::flow_tab_rect(a, b, self.handle_size()).center()
        })
    }

    /// The click after a flow tab, at page point `p` (a drag: the frame
    /// `rect`): on another paragraph frame (on any page) the text flows
    /// into it; elsewhere a new frame takes it, the size of the first one
    /// with its top left corner at `p`, or the dragged rectangle.
    pub fn finish_text_link(&mut self, p: Point, rect: Option<tracedraw_core::geometry::Rect>) {
        let incoming = std::mem::take(&mut self.text_link_incoming);
        self.text_link_from_tab = false;
        let Some(from) = self.pending_text_link.take() else {
            return;
        };
        if rect.is_none() {
            if let Some(other) = self.hit_test(p).filter(|id| self.frame_data(*id).is_some()) {
                if other != from {
                    // From a top tab the frame clicked flows into the
                    // frame of the tab.
                    let (a, b) = if incoming {
                        (other, from)
                    } else {
                        (from, other)
                    };
                    self.link_frames(a, b);
                    self.select(vec![other]);
                    return;
                }
            }
        }
        let Some(src) = self.doc().find_shape(from).cloned() else {
            return;
        };
        let ShapeKind::Text {
            spans,
            frame: Some(size),
            align,
            para,
            ..
        } = &src.kind
        else {
            return;
        };
        let (origin, size) = match rect {
            Some(r) if r.width() > 1.0 && r.height() > 1.0 => (
                Point::new(r.x0, r.y0),
                tracedraw_core::geometry::Size::new(r.width(), r.height()),
            ),
            _ => (Point::new(p.x, p.y - size.height), *size),
        };
        let style = spans.last().cloned().map(|mut s| {
            s.text.clear();
            s
        });
        let Some(span) = style else {
            return;
        };
        let kind = ShapeKind::Text {
            spans: vec![span],
            origin,
            frame: Some(size),
            align: *align,
            para: para.clone(),
            on_path: None,
        };
        let Some(to) = self.new_shape(kind) else {
            return;
        };
        if incoming {
            // The new frame comes first: the text starts in it.
            self.link_frames(to, from);
        } else {
            self.link_frames(from, to);
        }
        self.select(vec![to]);
    }

    /// Unlink the selected frames from their neighbours; each keeps the text
    /// it currently shows.
    pub fn unlink_text_frames(&mut self) {
        let mut cmds = Vec::new();
        for id in self.selection.clone() {
            let Some(d) = self.frame_data(id) else {
                continue;
            };
            let next = data_id(&d, NEXT);
            let prev = data_id(&d, PREV);
            if next.is_none() && prev.is_none() {
                continue;
            }
            cmds.push(Command::SetObjectData {
                shape: id,
                data: with_key(with_key(d, NEXT, None), PREV, None),
            });
            if let Some(n) = next {
                if let Some(dn) = self.frame_data(n) {
                    cmds.push(Command::SetObjectData {
                        shape: n,
                        data: with_key(dn, PREV, None),
                    });
                }
            }
            if let Some(p) = prev {
                if let Some(dp) = self.frame_data(p) {
                    cmds.push(Command::SetObjectData {
                        shape: p,
                        data: with_key(dp, NEXT, None),
                    });
                }
            }
        }
        if !cmds.is_empty() {
            let _ = self.engine.run_batch("Unlink Frames", &cmds);
        }
    }

    /// Distribute the chain's text over its frames: each frame keeps what
    /// fits, the rest flows on; the last frame takes whatever is left.
    pub fn reflow_chain(&mut self, any: ShapeId) {
        let chain = self.chain_of(any);
        if chain.len() < 2 {
            return;
        }
        let Some(all) = self.chain_text(&chain) else {
            return;
        };
        let cmds = self.flow_commands(&chain, all);
        if !cmds.is_empty() {
            // The flow is part of the change that made it (a link, an
            // edit, a resize): one Undo takes both back. It is a step of
            // its own only when something else happened in between.
            let _ = self.engine.amend_batch("Text Flow", &cmds);
        }
    }

    /// The whole text of the chain of linked frames `any` is in, for the
    /// Edit Text box (#5497, Options > Text `edit_text_whole_chain`):
    /// its first frame and every frame's characters in flow order. `None`
    /// for a frame of no chain.
    pub fn whole_chain_text(&self, any: ShapeId) -> Option<(ShapeId, Vec<TextSpan>)> {
        if !self.is_linked_frame(any) {
            return None;
        }
        let chain = self.chain_of(any);
        Some((chain[0], self.chain_text(&chain)?))
    }

    /// OK in the Edit Text box opened on a whole chain (#5497): the
    /// characters `all` flow anew over every frame of the chain, all of
    /// them with the alignment `align`, in one undo step "Edit Text".
    pub fn set_chain_text(
        &mut self,
        any: ShapeId,
        all: Vec<TextSpan>,
        align: tracedraw_core::TextAlign,
    ) {
        let chain = self.chain_of(any);
        let all = tracedraw_core::document::merge_equal_spans(all);
        if all.is_empty() {
            return;
        }
        let mut kinds = Vec::new();
        for id in &chain {
            let Some(mut kind) = self.doc().find_shape(*id).map(|s| s.kind.clone()) else {
                return;
            };
            if let ShapeKind::Text { align: a, .. } = &mut kind {
                *a = align;
            }
            kinds.push(kind);
        }
        let mut changed: Vec<(ShapeId, ShapeKind)> = flow_kinds(&chain, kinds.clone(), all);
        // Frames whose characters stay but whose alignment changed.
        for (id, kind) in chain.iter().zip(kinds) {
            if changed.iter().any(|(c, _)| c == id) {
                continue;
            }
            if self.doc().find_shape(*id).map(|s| &s.kind) != Some(&kind) {
                changed.push((*id, kind));
            }
        }
        let cmds: Vec<Command> = changed
            .into_iter()
            .map(|(shape, kind)| Command::SetShapeKind { shape, kind })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Edit Text", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The whole text of the frames `chain`, in that order; `None` when
    /// one of them is missing.
    fn chain_text(&self, chain: &[ShapeId]) -> Option<Vec<TextSpan>> {
        let mut all: Vec<TextSpan> = Vec::new();
        for id in chain {
            let s = self.doc().find_shape(*id)?;
            if let ShapeKind::Text { spans, .. } = &s.kind {
                all.extend(spans.iter().cloned());
            }
        }
        Some(all)
    }

    /// The commands that lay the text `all` over the frames `chain` in
    /// order: each frame keeps what fits, the rest flows on and the last
    /// frame takes whatever is left. Only frames whose text changes get a
    /// command.
    fn flow_commands(&self, chain: &[ShapeId], all: Vec<TextSpan>) -> Vec<Command> {
        let kinds: Vec<ShapeKind> = chain
            .iter()
            .filter_map(|id| self.doc().find_shape(*id).map(|s| s.kind.clone()))
            .collect();
        if kinds.len() != chain.len() {
            return Vec::new();
        }
        flow_kinds(chain, kinds, all)
            .into_iter()
            .map(|(shape, kind)| Command::SetShapeKind { shape, kind })
            .collect()
    }

    /// The commands that keep the text of a chain when the objects
    /// `shapes` are deleted (#1986): a frame of a chain among them, or
    /// inside a group or clip frame among them, leaves its text to the
    /// chain. The frames left are linked to one another in their order,
    /// skipping the deleted ones, and the chain's whole text flows anew
    /// over them: the frame after a deleted one shows what it showed, and
    /// the last frame takes the rest, with the overflow mark when it does
    /// not fit. A chain of two left with one frame leaves an ordinary
    /// paragraph frame holding all the text. The commands are meant to
    /// run after the deletion, in its step, so one Undo brings the frame
    /// and the flow back together. Empty when no frame of a chain goes.
    pub fn flow_around_deleted(&self, shapes: &[ShapeId]) -> Vec<Command> {
        fn frames_in(s: &Shape, out: &mut Vec<ShapeId>) {
            match &s.kind {
                ShapeKind::Text { frame: Some(_), .. } => out.push(s.id),
                ShapeKind::Group { children } => {
                    for c in children {
                        frames_in(c, out);
                    }
                }
                ShapeKind::ClipFrame { frame, contents } => {
                    frames_in(frame, out);
                    for c in contents {
                        frames_in(c, out);
                    }
                }
                _ => {}
            }
        }
        let mut gone = Vec::new();
        for id in shapes {
            if let Some(s) = self.doc().find_shape(*id) {
                frames_in(s, &mut gone);
            }
        }
        gone.retain(|id| self.is_linked_frame(*id));
        let mut heads: Vec<ShapeId> = Vec::new();
        for id in &gone {
            let head = self.chain_head(*id);
            if !heads.contains(&head) {
                heads.push(head);
            }
        }
        let mut cmds = Vec::new();
        for head in heads {
            let chain = self.chain_of(head);
            let Some(all) = self.chain_text(&chain) else {
                continue;
            };
            let left: Vec<ShapeId> = chain
                .iter()
                .copied()
                .filter(|id| !gone.contains(id))
                .collect();
            if left.is_empty() {
                continue;
            }
            // The frames left are linked in order, the first with nothing
            // before it and the last with nothing after it.
            for (i, id) in left.iter().enumerate() {
                let Some(data) = self.frame_data(*id) else {
                    continue;
                };
                let prev = i.checked_sub(1).and_then(|j| left.get(j).copied());
                let next = left.get(i + 1).copied();
                if data_id(&data, PREV) == prev && data_id(&data, NEXT) == next {
                    continue;
                }
                cmds.push(Command::SetObjectData {
                    shape: *id,
                    data: with_key(with_key(data, PREV, prev), NEXT, next),
                });
            }
            cmds.extend(self.flow_commands(&left, all));
        }
        cmds
    }

    /// Re-flow every chain that touches the given shapes (after a resize).
    pub fn reflow_chains_of(&mut self, ids: &[ShapeId]) {
        let mut done: Vec<ShapeId> = Vec::new();
        for id in ids {
            if !self.is_linked_frame(*id) {
                continue;
            }
            let head = self.chain_head(*id);
            if done.contains(&head) {
                continue;
            }
            done.push(head);
            self.reflow_chain(head);
        }
    }
}

/// The text `all` laid over the frames `chain` (their kinds `kinds`) in
/// order: each frame keeps what fits, the rest flows on and the last
/// frame takes whatever is left. Only frames whose text changes are
/// returned, with their new kinds.
fn flow_kinds(
    chain: &[ShapeId],
    kinds: Vec<ShapeKind>,
    all: Vec<TextSpan>,
) -> Vec<(ShapeId, ShapeKind)> {
    let fonts = tracedraw_text::fonts();
    let mut out = Vec::new();
    let style = all.first().cloned();
    let mut rest = all;
    let n = chain.len();
    for (i, (id, kind)) in chain.iter().zip(kinds).enumerate() {
        let ShapeKind::Text {
            origin,
            frame,
            align,
            para,
            on_path,
            spans: old,
        } = kind
        else {
            continue;
        };
        let mut mine = if i + 1 == n {
            std::mem::take(&mut rest)
        } else {
            let layout = fonts.layout(&TextRequest {
                spans: &rest,
                frame,
                align,
                para: &para,
                on_path: on_path.as_ref(),
            });
            let (head, tail) = tracedraw_core::split_spans_at(&rest, layout.fitted_chars);
            rest = tail;
            head
        };
        // A frame left with no text keeps an empty run in its own style
        // (else the chain's): with no run at all, typing into it put
        // nothing in, so two empty frames linked took no text (#4889).
        if mine.is_empty() {
            if let Some(style) = old.first().or(style.as_ref()) {
                let mut empty = style.clone();
                empty.text.clear();
                mine.push(empty);
            }
        }
        if mine == old {
            continue;
        }
        out.push((
            *id,
            ShapeKind::Text {
                spans: mine,
                origin,
                frame,
                align,
                para,
                on_path,
            },
        ));
    }
    out
}

/// Link the paragraph frames a file marked as runs of one text
/// ([`tracedraw_io::pdf_paragraphs::FLOW_KEY`]; a `.cdr` whose text
/// continues in other frames keeps it all in the first, #4104, #2018) and
/// let each run's text flow from its first frame over the others, as it
/// does once frames are linked by hand. A frame that opened empty takes
/// the alignment and paragraph settings of the first frame, its own
/// columns kept.
pub fn link_and_flow_marked_frames(doc: &mut tracedraw_core::Document) {
    let links = {
        let shapes: Vec<&Shape> = doc
            .pages
            .iter()
            .flat_map(|p| &p.layers)
            .flat_map(|l| &l.shapes)
            .collect();
        imported_flow_links(&shapes)
    };
    if links.is_empty() {
        return;
    }
    let mut heads = Vec::new();
    for (id, data) in links {
        if data_id(&data, PREV).is_none() && data_id(&data, NEXT).is_some() {
            heads.push(id);
        }
        if let Some(s) = doc.find_shape_mut(id) {
            s.data = data;
        }
    }
    for head in heads {
        let mut chain = vec![head];
        while let Some(next) = chain
            .last()
            .and_then(|id| doc.find_shape(*id))
            .and_then(|s| data_id(&s.data, NEXT))
        {
            if chain.contains(&next) || chain.len() > 1000 {
                break;
            }
            chain.push(next);
        }
        let Some(mut kinds) = chain
            .iter()
            .map(|id| doc.find_shape(*id).map(|s| s.kind.clone()))
            .collect::<Option<Vec<ShapeKind>>>()
        else {
            continue;
        };
        let first = match kinds.first() {
            Some(ShapeKind::Text { align, para, .. }) => Some((*align, para.clone())),
            _ => None,
        };
        let mut all: Vec<TextSpan> = Vec::new();
        for (i, kind) in kinds.iter_mut().enumerate() {
            let ShapeKind::Text {
                spans, align, para, ..
            } = kind
            else {
                continue;
            };
            if i > 0 && spans.iter().all(|s| s.text.is_empty()) {
                if let Some((a, p)) = &first {
                    let own = para.clone();
                    *align = *a;
                    *para = tracedraw_core::document::ParagraphStyle {
                        columns: own.columns,
                        gutter: own.gutter,
                        column_widths: own.column_widths,
                        column_gutters: own.column_gutters,
                        drop_cap_lines: 0,
                        ..p.clone()
                    };
                }
            }
            all.extend(spans.iter().cloned());
        }
        let laid = kinds.clone();
        for (id, kind) in chain.iter().zip(laid) {
            if let Some(s) = doc.find_shape_mut(*id) {
                s.kind = kind;
            }
        }
        for (id, kind) in flow_kinds(&chain, kinds, all) {
            if let Some(s) = doc.find_shape_mut(id) {
                s.kind = kind;
            }
        }
    }
}

/// A word-processor text laid out page by page (#4780): one paragraph
/// frame at `place` for each page the text fills, the text that does not
/// fit a frame going on in the next. The file's page breaks start a new
/// frame; the frames between two breaks are linked, so editing flows the
/// text over them as in any linked chain. `id` gives each frame its
/// identity. In page order, at least one.
pub fn paginate_text(
    imported: tracedraw_io::text_import::ImportedText,
    place: tracedraw_io::text_import::Placement,
    mut id: impl FnMut() -> ShapeId,
) -> Vec<Shape> {
    use tracedraw_core::document::ParagraphStyle;
    let align = imported.align;
    let size = place.size;
    let origin = Point::new(
        place.origin_top_left.x,
        place.origin_top_left.y - place.size.height,
    );
    let frame_of = |spans: Vec<TextSpan>| ShapeKind::Text {
        spans,
        origin,
        frame: Some(size),
        align,
        para: ParagraphStyle::default(),
        on_path: None,
    };
    // The sections between page breaks, each without the newline that
    // ended its last paragraph.
    let mut sections: Vec<Vec<TextSpan>> = Vec::new();
    let mut rest = tracedraw_core::merge_equal_spans(imported.spans);
    let mut taken = 0usize;
    for b in imported.page_breaks {
        let Some(at) = b.checked_sub(taken).filter(|at| *at > 0) else {
            continue;
        };
        let (mut head, tail) = tracedraw_core::split_spans_at(&rest, at);
        if let Some(last) = head.last_mut() {
            if last.text.ends_with('\n') {
                last.text.pop();
            }
        }
        sections.push(head);
        rest = tail;
        taken = b;
    }
    sections.push(rest);
    let fonts = tracedraw_text::fonts();
    let mut out: Vec<Shape> = Vec::new();
    for section in sections {
        let mut chain: Vec<Shape> = Vec::new();
        let mut rest = section;
        loop {
            let total = tracedraw_core::spans_char_count(&rest);
            let fitted = fonts
                .layout(&TextRequest {
                    spans: &rest,
                    frame: Some(size),
                    align,
                    para: &ParagraphStyle::default(),
                    on_path: None,
                })
                .fitted_chars;
            // Everything fits, or nothing does (a letter larger than the
            // frame): the frame takes the rest. At most 2000 pages.
            if fitted == 0 || fitted >= total || out.len() + chain.len() >= 2000 {
                chain.push(Shape::new(id(), frame_of(std::mem::take(&mut rest))));
                break;
            }
            let (head, tail) = tracedraw_core::split_spans_at(&rest, fitted);
            chain.push(Shape::new(id(), frame_of(head)));
            rest = tail;
        }
        let ids: Vec<ShapeId> = chain.iter().map(|s| s.id).collect();
        for (i, s) in chain.iter_mut().enumerate() {
            let prev = i.checked_sub(1).map(|j| ids[j]);
            let next = ids.get(i + 1).copied();
            let data = with_key(std::mem::take(&mut s.data), PREV, prev);
            s.data = with_key(data, NEXT, next);
        }
        out.extend(chain);
    }
    for s in &mut out {
        s.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
        s.stroke = None;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{Affine, Point, Size};
    use tracedraw_core::TextAlign;

    /// #4780: a text longer than one page is laid over as many frames as
    /// it fills, linked one to the next, all of it kept; a page break of
    /// the file starts a frame of its own, not linked to the one before.
    #[test]
    fn a_long_text_is_laid_over_linked_frames_page_by_page() {
        use tracedraw_io::text_import::{ImportedText, Placement};
        let para = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(6);
        let text = vec![para.as_str(); 40].join("\n");
        let total = text.chars().count();
        let imported = ImportedText {
            spans: vec![TextSpan::new(text.clone(), "DejaVu Sans", 12.0)],
            ..Default::default()
        };
        let place = Placement {
            origin_top_left: Point::new(10.0, 140.0),
            size: Size::new(100.0, 130.0),
        };
        let mut n = 0u64;
        let frames = paginate_text(imported, place, || {
            n += 1;
            ShapeId(1000 + n)
        });
        assert!(frames.len() >= 3, "{} frames", frames.len());
        let kept: usize = frames
            .iter()
            .map(|f| match &f.kind {
                ShapeKind::Text { spans, .. } => tracedraw_core::spans_char_count(spans),
                _ => 0,
            })
            .sum();
        assert_eq!(kept, total, "no letter lost");
        assert_eq!(data_id(&frames[0].data, NEXT), Some(frames[1].id));
        assert_eq!(data_id(&frames[1].data, PREV), Some(frames[0].id));
        assert_eq!(data_id(&frames.last().unwrap().data, NEXT), None);

        // A break after the first paragraph: that paragraph alone, then
        // the rest in a chain of its own.
        let imported = ImportedText {
            spans: vec![TextSpan::new("One\nTwo", "DejaVu Sans", 12.0)],
            page_breaks: vec![4],
            ..Default::default()
        };
        let frames = paginate_text(imported, place, || {
            n += 1;
            ShapeId(1000 + n)
        });
        assert_eq!(frames.len(), 2);
        let text_of = |s: &Shape| match &s.kind {
            ShapeKind::Text { spans, .. } => tracedraw_core::spans_text(spans),
            _ => String::new(),
        };
        assert_eq!(text_of(&frames[0]), "One");
        assert_eq!(text_of(&frames[1]), "Two");
        assert_eq!(data_id(&frames[0].data, NEXT), None);
    }

    fn frame(app: &mut App, text: &str, w: f64, h: f64) -> ShapeId {
        let kind = ShapeKind::Text {
            spans: vec![TextSpan::new(text, "DejaVu Sans", 12.0)],
            origin: Point::new(10.0, 10.0),
            frame: Some(Size::new(w, h)),
            align: TextAlign::Left,
            para: Default::default(),
            on_path: None,
        };
        app.new_shape(kind).unwrap()
    }

    #[test]
    fn typing_past_a_full_frame_goes_on_in_the_next_in_order() {
        // #5139: once the first frame was full, each letter typed went to
        // the start of the next frame, so the words came out backwards.
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, "", 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        app.select(vec![a, b]);
        app.link_text_frames();
        assert_eq!(app.next_frame(a), Some(b));
        app.begin_text_edit(a);
        let typed = "I am the egg man. I am the walrus. I am a number of other things";
        for ch in typed.chars() {
            app.text_insert(&ch.to_string());
        }
        let text_of = |app: &App, id: ShapeId| -> String {
            match &app.doc().find_shape(id).unwrap().kind {
                ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
                _ => String::new(),
            }
        };
        let (ta, tb) = (text_of(&app, a), text_of(&app, b));
        assert!(!tb.is_empty(), "nothing flowed: {ta:?}");
        assert_eq!(format!("{ta}{tb}"), typed);
        // The caret went along: it is at the end, in the second frame.
        let te = app.text_edit.clone().expect("editing");
        assert_eq!(te.shape, b);
        assert_eq!(te.caret, tb.chars().count());
        // Backspace at the start of the second frame takes the last
        // character of the first.
        let n = tb.chars().count();
        for _ in 0..n {
            app.text_delete_backward();
        }
        app.text_delete_backward();
        let all = format!("{}{}", text_of(&app, a), text_of(&app, b));
        assert_eq!(all, &typed[..typed.len() - n - 1]);
    }

    #[test]
    fn linking_flows_overflow_into_the_second_frame() {
        tracedraw_text::install();
        let mut app = App::headless();
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";
        let a = frame(&mut app, long, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        app.select(vec![a, b]);
        app.link_text_frames();
        assert_eq!(app.next_frame(a), Some(b));
        let text_of = |app: &App, id: ShapeId| -> String {
            match &app.doc().find_shape(id).unwrap().kind {
                ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
                _ => String::new(),
            }
        };
        let ta = text_of(&app, a);
        let tb = text_of(&app, b);
        assert!(!ta.is_empty() && !tb.is_empty(), "a={ta:?} b={tb:?}");
        assert_eq!(format!("{ta}{tb}"), long);
        // Unlinking keeps the split text in place.
        app.select(vec![a]);
        app.unlink_text_frames();
        assert_eq!(app.next_frame(a), None);
        assert_eq!(text_of(&app, a), ta);
    }

    /// Linking a frame of text to an EMPTY frame flows the overflow into
    /// the empty one, whichever of the two was picked first: the text
    /// stays where it starts, in its own frame. Picked empty frame first,
    /// the whole text went into it and its own frame was left empty.
    #[test]
    fn linking_to_an_empty_frame_keeps_the_source_text_whatever_the_order() {
        tracedraw_text::install();
        let mut app = App::headless();
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";
        let a = frame(&mut app, long, 30.0, 8.0);
        let fits = text_of(&app, a);
        let b = frame(&mut app, "", 80.0, 80.0);
        // The empty frame picked first, then the frame with the text.
        app.select(vec![b, a]);
        app.link_text_frames();
        assert_eq!(app.next_frame(a), Some(b), "{}", app.status);
        let (ta, tb) = (text_of(&app, a), text_of(&app, b));
        assert!(long.starts_with(&ta) && !ta.is_empty(), "a={ta:?}");
        assert!(!tb.is_empty(), "the overflow flows on: b={tb:?}");
        assert_eq!(format!("{ta}{tb}"), long);
        assert_eq!(fits, long, "the frame had all of the text");
        // Back in the source frame: typing at its start keeps the text,
        // which flows on into the second frame.
        app.begin_text_edit(a);
        app.text_set_caret_at(0, false);
        app.text_insert("X");
        assert_eq!(
            format!("{}{}", text_of(&app, a), text_of(&app, b)),
            format!("X{long}")
        );
        assert!(text_of(&app, a).starts_with("Xone"));
        app.finish_text();
        assert_eq!(
            format!("{}{}", text_of(&app, a), text_of(&app, b)),
            format!("X{long}")
        );
        // Two frames with text keep the order they were picked in.
        let c = frame(&mut app, "first", 60.0, 60.0);
        let d = frame(&mut app, "second", 60.0, 60.0);
        app.select(vec![d, c]);
        app.link_text_frames();
        assert_eq!(app.next_frame(d), Some(c));
    }

    /// Two empty frames linked take typing (#4889): in the first one the
    /// text shows there; in the second one it shows too, at the start of
    /// the chain since nothing comes before it.
    #[test]
    fn typing_in_linked_empty_frames_shows_the_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, "", 60.0, 30.0);
        let b = frame(&mut app, "", 60.0, 30.0);
        app.select(vec![a, b]);
        app.link_text_frames();
        assert_eq!(app.next_frame(a), Some(b), "{}", app.status);
        app.begin_text_edit(b);
        app.text_insert("Hello");
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, b)), "Hello");
        app.text_insert(" world");
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, b)), "Hello world");
        app.finish_text();
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, b)), "Hello world");
        app.begin_text_edit(a);
        app.text_set_caret_at(0, false);
        app.text_insert("X");
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, b)), "XHello world");
        // Frames with no run at all take typing too.
        let bare = |app: &mut App| {
            app.new_shape(ShapeKind::Text {
                spans: Vec::new(),
                origin: Point::new(10.0, 10.0),
                frame: Some(Size::new(60.0, 30.0)),
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .unwrap()
        };
        let (c, d) = (bare(&mut app), bare(&mut app));
        app.select(vec![c, d]);
        app.link_text_frames();
        app.begin_text_edit(d);
        app.text_insert("Hi");
        assert_eq!(format!("{}{}", text_of(&app, c), text_of(&app, d)), "Hi");
    }

    /// The flow tab (#371): a click on it, then a click on another page's
    /// empty space makes a frame there that the text flows into; a click
    /// on a frame links to that frame.
    #[test]
    fn the_flow_tab_links_to_a_new_frame_on_another_page() {
        tracedraw_text::install();
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let page = app.page_rect();
        app.view.fit(page, app.canvas_rect);
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";
        let a = frame(&mut app, long, 30.0, 8.0);
        app.select(vec![a]);
        // The tab hangs under the bottom edge's middle (10 to 40 at y 10).
        let edge = app.view.to_screen(Point::new(25.0, 10.0));
        let tab = crate::canvas::flow_tab_rect(
            app.view.to_screen(Point::new(10.0, 10.0)),
            app.view.to_screen(Point::new(40.0, 10.0)),
            app.handle_size(),
        );
        assert!(tab.top() > edge.y);
        assert_eq!(app.flow_tab_at(tab.center()), Some(a));
        app.start_text_link(a);
        assert_eq!(app.pending_text_link, Some(a));
        // On to page 2, a click on its empty space.
        let first_page = app.page;
        app.add_page();
        assert_ne!(app.page, first_page);
        app.finish_text_link(Point::new(50.0, 150.0), None);
        assert!(app.pending_text_link.is_none());
        let b = app.next_frame(a).expect("a new frame");
        let s = app.doc().find_shape(b).cloned().expect("frame");
        let corners = s.text_frame_corners().expect("a frame");
        // Its top left at the click, the first frame's size.
        assert!((corners[3].x - 50.0).abs() < 1e-9 && (corners[3].y - 150.0).abs() < 1e-9);
        let text = |id: ShapeId| match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Text { spans, .. } => {
                spans.iter().map(|s| s.text.as_str()).collect::<String>()
            }
            _ => String::new(),
        };
        assert!(!text(b).is_empty());
        assert_eq!(format!("{}{}", text(a), text(b)), long);
        // A frame that flows on has no tab to click.
        app.page = first_page;
        app.select(vec![a]);
        assert_eq!(app.flow_tab_at(tab.center()), None);
    }

    fn text_of(app: &App, id: ShapeId) -> String {
        match app.doc().find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => spans.iter().map(|s| s.text.as_str()).collect(),
            _ => String::new(),
        }
    }

    const LONG: &str = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";

    /// A `.cdr` text that continues in other frames keeps all of it in
    /// its first frame, the others opening empty and marked as its run
    /// (#4104, #2018): on opening they are linked in order and the text
    /// flows over them, the empty ones taking the first frame's alignment.
    #[test]
    fn frames_marked_as_one_run_are_linked_and_the_text_flows_on() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, LONG, 30.0, 8.0);
        let c = frame(&mut app, "", 60.0, 60.0);
        let b = frame(&mut app, "", 30.0, 8.0);
        let mut doc = app.doc().clone();
        for (id, place) in [(a, 0), (b, 1), (c, 2)] {
            let s = doc.find_shape_mut(id).unwrap();
            s.data.push((
                tracedraw_io::pdf_paragraphs::FLOW_KEY.to_string(),
                format!("7:{place}"),
            ));
            if place == 0 {
                if let ShapeKind::Text { ref mut align, .. } = s.kind {
                    *align = TextAlign::Center;
                }
            }
        }
        link_and_flow_marked_frames(&mut doc);
        let text = |id: ShapeId| match doc.find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => spans.iter().map(|s| s.text.as_str()).collect(),
            _ => String::new(),
        };
        let texts = [text(a), text(b), text(c)];
        assert!(texts.iter().all(|t| !t.is_empty()), "{texts:?}");
        assert_eq!(texts.concat(), LONG);
        let shape = |id: ShapeId| doc.find_shape(id).unwrap();
        assert_eq!(data_id(&shape(a).data, NEXT), Some(b));
        assert_eq!(data_id(&shape(b).data, NEXT), Some(c));
        assert_eq!(data_id(&shape(c).data, PREV), Some(b));
        assert!(matches!(
            shape(c).kind,
            ShapeKind::Text {
                align: TextAlign::Center,
                ..
            }
        ));
    }

    /// Linking two frames, editing the text of a linked frame and
    /// resizing one are one Undo each, the text flow with them: the flow
    /// was a step of its own, so one Undo left the frames linked or
    /// resized with their text flowed as before.
    #[test]
    fn a_change_to_linked_frames_and_its_flow_are_one_undo() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, LONG, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        let unlinked = app.doc().to_json().unwrap();
        assert!(app.link_frames(a, b));
        assert_eq!(app.engine.undo_label(), Some("Link Frames"));
        let linked = app.doc().to_json().unwrap();
        app.undo();
        assert_eq!(app.doc().to_json().unwrap(), unlinked, "one Undo unlinks");
        app.redo();
        assert_eq!(app.doc().to_json().unwrap(), linked);

        // Editing the text.
        let other = LONG.replace("one", "zero");
        app.set_text_spans(a, vec![TextSpan::new(&other, "DejaVu Sans", 12.0)]);
        assert!(text_of(&app, b).ends_with("twenty"), "the text flowed on");
        app.undo();
        assert_eq!(
            app.doc().to_json().unwrap(),
            linked,
            "one Undo: the old text"
        );

        // Resizing the first frame: it shows less, the second more.
        let tb = text_of(&app, b);
        app.select(vec![a]);
        app.transform_selection(Affine::scale_non_uniform(0.5, 1.0));
        assert_ne!(text_of(&app, b), tb, "the text flowed again");
        app.undo();
        assert_eq!(
            app.doc().to_json().unwrap(),
            linked,
            "one Undo: the old size and the old flow"
        );
    }

    /// #5497: with the option on, Edit Text on any frame of a chain
    /// holds the whole chain's text; OK flows the edited text over every
    /// frame in one undo step.
    #[test]
    fn edit_text_takes_the_whole_chain_when_asked() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, LONG, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        assert!(app.link_frames(a, b));
        let whole = format!("{}{}", text_of(&app, a), text_of(&app, b));
        // Off: the frame's own part.
        app.select(vec![b]);
        app.open_edit_text_dialog();
        let crate::ui::dialogs::Dialog::EditText { text, .. } = &app.dialog else {
            panic!("the box");
        };
        assert_eq!(*text, text_of(&app, b));
        // On: all of it, from the second frame too.
        app.settings.edit_text_whole_chain = true;
        app.open_edit_text_dialog();
        let crate::ui::dialogs::Dialog::EditText { shape, text, spans, align, .. } = app.dialog.clone()
        else {
            panic!("the box");
        };
        assert_eq!(shape, a);
        assert_eq!(text, whole);
        let before = app.doc().to_json().unwrap();
        let mut edited = spans.clone();
        for sp in &mut edited {
            sp.bold = true;
        }
        app.set_edit_text(shape, edited, align);
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, b)), whole);
        for id in [a, b] {
            let s = app.doc().find_shape(id).unwrap();
            let ShapeKind::Text { spans, .. } = &s.kind else { panic!() };
            assert!(spans.iter().filter(|sp| !sp.text.is_empty()).all(|sp| sp.bold), "every frame is bold");
        }
        app.undo();
        assert_eq!(app.doc().to_json().unwrap(), before, "one Undo");
    }

    /// Copies made by the Transformations docker of a whole chain are a
    /// chain of their own, as Step and Repeat makes them: they came out
    /// unlinked, each holding the piece of text it showed.
    #[test]
    fn transformation_copies_of_a_chain_are_linked() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, LONG, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        assert!(app.link_frames(a, b));
        app.select(vec![a, b]);
        app.transform.tab = crate::app::TransformTab::Position;
        app.transform.position = [0.0, 80.0];
        app.transform.copies = 2;
        crate::ui::transform_docker::apply(&mut app);
        let copies = app.selection.clone();
        assert_eq!(copies.len(), 2);
        assert_eq!(app.next_frame(copies[0]), Some(copies[1]));
        assert_eq!(app.prev_frame(copies[1]), Some(copies[0]));
        assert_eq!(app.chain_of(a), vec![a, b], "the original chain as it was");
        // The first round of copies is a chain too, of its own.
        let all: Vec<ShapeId> = app.doc().pages[0].layers[0]
            .shapes
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(all.len(), 6);
        assert_eq!(app.chain_of(all[2]), vec![all[2], all[3]]);
        app.undo();
        assert_eq!(app.doc().pages[0].layers[0].shapes.len(), 2);
    }

    /// A chain of three frames, the first two a line high, the third
    /// large enough for the rest; with the text each shows.
    fn chain_of_three(app: &mut App) -> ([ShapeId; 3], [String; 3]) {
        let a = frame(app, LONG, 30.0, 8.0);
        let b = frame(app, "", 30.0, 8.0);
        let c = frame(app, "", 60.0, 60.0);
        assert!(app.link_frames(a, b));
        assert!(app.link_frames(b, c));
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        let texts = [text_of(app, a), text_of(app, b), text_of(app, c)];
        assert!(
            texts.iter().all(|t| !t.is_empty()),
            "every frame shows some of the text: {texts:?}"
        );
        assert_eq!(texts.concat(), LONG);
        ([a, b, c], texts)
    }

    /// Deleting the middle frame of a chain (#1986): the frame goes, its
    /// text does not. The frames left are a chain of two, the text flows
    /// on into the last one (which shows what the deleted one had), and
    /// one Undo brings the frame and the flow back.
    #[test]
    fn deleting_the_middle_frame_of_a_chain_keeps_its_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        app.select(vec![b]);
        app.delete_selection();
        assert!(app.doc().find_shape(b).is_none(), "the frame is deleted");
        assert_eq!(app.chain_of(a), vec![a, c], "a chain of two is left");
        assert_eq!(app.next_frame(a), Some(c));
        assert_eq!(app.prev_frame(c), Some(a));
        assert_eq!(text_of(&app, a), ta, "the first frame shows the same");
        assert_eq!(
            text_of(&app, c),
            format!("{tb}{tc}"),
            "the last frame takes what the deleted one had"
        );
        assert_eq!(format!("{}{}", text_of(&app, a), text_of(&app, c)), LONG);
        assert!(app.selection.is_empty());
        // One Undo: the three frames and their flow as before.
        assert_eq!(app.engine.undo_label(), Some("Delete"));
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        assert_eq!(text_of(&app, a), ta);
        assert_eq!(text_of(&app, b), tb);
        assert_eq!(text_of(&app, c), tc);
        // Redo deletes it again, with the flow.
        app.redo();
        assert_eq!(app.chain_of(a), vec![a, c]);
        assert_eq!(text_of(&app, c), format!("{tb}{tc}"));
    }

    /// Deleting the first frame: the text starts in the second, which
    /// shows the start of it, and flows on as before.
    #[test]
    fn deleting_the_first_frame_of_a_chain_keeps_its_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        app.select(vec![a]);
        app.delete_selection();
        assert!(app.doc().find_shape(a).is_none());
        assert_eq!(app.chain_of(c), vec![b, c]);
        assert_eq!(app.prev_frame(b), None, "the second frame is now the head");
        assert_eq!(app.next_frame(b), Some(c));
        // The second frame is the first one's size: it shows the same
        // start of the text.
        assert_eq!(text_of(&app, b), ta);
        assert_eq!(format!("{}{}", text_of(&app, b), text_of(&app, c)), LONG);
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        assert_eq!(
            [text_of(&app, a), text_of(&app, b), text_of(&app, c)],
            [ta, tb, tc]
        );
    }

    /// Deleting the last frame: the frame before it takes the rest of
    /// the text and shows the overflow mark, since it does not fit.
    #[test]
    fn deleting_the_last_frame_of_a_chain_keeps_its_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        app.select(vec![c]);
        app.delete_selection();
        assert!(app.doc().find_shape(c).is_none());
        assert_eq!(app.chain_of(a), vec![a, b]);
        assert_eq!(app.next_frame(b), None, "the second frame is now the end");
        assert_eq!(text_of(&app, a), ta);
        assert_eq!(text_of(&app, b), format!("{tb}{tc}"));
        let shape = app.doc().find_shape(b).cloned().expect("frame");
        assert!(app.text_overflows(&shape), "the rest does not fit");
        app.select(vec![b]);
        let shown = app
            .shown_text_frames(None)
            .into_iter()
            .find(|f| f.id == b)
            .expect("the frame is shown");
        assert!(shown.overflow && !shown.linked && shown.receives);
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        assert_eq!(
            [text_of(&app, a), text_of(&app, b), text_of(&app, c)],
            [ta, tb, tc]
        );
        let shape = app.doc().find_shape(b).cloned().expect("frame");
        assert!(!app.text_overflows(&shape), "the text flows on again");
    }

    /// Deleting a frame of a chain of two leaves one ordinary paragraph
    /// frame with all the text: the small one overflows, the large one
    /// holds it.
    #[test]
    fn deleting_a_frame_of_a_chain_of_two_leaves_one_frame_with_all_the_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let a = frame(&mut app, LONG, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        assert!(app.link_frames(a, b));
        let (ta, tb) = (text_of(&app, a), text_of(&app, b));
        assert!(!ta.is_empty() && !tb.is_empty());
        // The large frame deleted: the small one holds all the text and
        // overflows, linked to nothing.
        app.select(vec![b]);
        app.delete_selection();
        assert!(app.doc().find_shape(b).is_none());
        assert!(!app.is_linked_frame(a));
        assert_eq!(app.chain_of(a), vec![a]);
        assert_eq!(text_of(&app, a), LONG);
        let shape = app.doc().find_shape(a).cloned().expect("frame");
        assert!(app.text_overflows(&shape));
        assert_eq!(
            app.doc().find_shape(a).map(|s| s.data.clone()),
            Some(Vec::new()),
            "no link is left in the frame's data"
        );
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b]);
        assert_eq!((text_of(&app, a), text_of(&app, b)), (ta, tb));
        // The small frame deleted: the large one holds all the text.
        app.select(vec![a]);
        app.delete_selection();
        assert!(app.doc().find_shape(a).is_none());
        assert!(!app.is_linked_frame(b));
        assert_eq!(text_of(&app, b), LONG);
        let shape = app.doc().find_shape(b).cloned().expect("frame");
        assert!(!app.text_overflows(&shape));
    }

    /// A page or a layer deleted with a frame of a chain on it leaves
    /// the frame's text to the chain, as a deleted frame does: the text
    /// the frame showed was lost with the page or the layer.
    #[test]
    fn deleting_a_page_or_layer_holding_a_frame_of_a_chain_keeps_its_text() {
        use crate::ui::objects_docker::{delete_current, move_to_layer, new_layer};
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        app.add_page();
        let second = app.doc().pages[1].layers[0].id;
        move_to_layer(&mut app, &[b], second);
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        let kept = |app: &App| {
            assert!(app.doc().find_shape(b).is_none());
            assert_eq!(app.chain_of(a), vec![a, c]);
            assert_eq!(text_of(app, a), ta);
            assert_eq!(text_of(app, c), format!("{tb}{tc}"));
        };
        let back = |app: &mut App| {
            app.undo();
            assert_eq!(app.chain_of(a), vec![a, b, c]);
            assert_eq!(text_of(app, b), tb);
            assert_eq!(text_of(app, c), tc);
        };
        // The page tab's Delete, on the second page.
        app.goto_page(1);
        app.delete_page();
        kept(&app);
        back(&mut app);
        // Page > Delete Page.
        app.delete_pages(1, 1);
        kept(&app);
        back(&mut app);
        // The frame's layer deleted in the Objects docker.
        app.goto_page(0);
        new_layer(&mut app);
        let layer = app.doc().pages[0]
            .layers
            .last()
            .map(|l| l.id)
            .expect("layer");
        move_to_layer(&mut app, &[b], layer);
        app.select(vec![]);
        app.picked_layer = Some(layer);
        delete_current(&mut app);
        assert!(app.doc().layer(layer).is_err(), "the layer is gone");
        kept(&app);
        back(&mut app);
    }

    /// A page duplicated with its contents: its copied chain of frames is
    /// a chain of the copies, the original chain as it was. The copied
    /// frames named the original frames, so the copies ran on into the
    /// original chain.
    #[test]
    fn a_duplicated_page_keeps_its_copied_chain_to_itself() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], texts) = chain_of_three(&mut app);
        let steps = app.engine.history_labels().0.len();
        app.duplicate_page(false, true);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        assert_eq!(app.chain_of(a), vec![a, b, c], "the original chain");
        let copies: Vec<ShapeId> = app.doc().pages[1].layers[0]
            .shapes
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(copies.len(), 3);
        assert_eq!(app.chain_of(copies[0]), copies, "a chain of the copies");
        let copied: Vec<String> = copies.iter().map(|id| text_of(&app, *id)).collect();
        assert_eq!(copied, texts.to_vec());
        for id in &copies {
            assert_eq!(app.chain_head(*id), copies[0]);
        }
        app.undo();
        assert_eq!(app.doc().pages.len(), 1);
        assert_eq!(app.chain_of(a), vec![a, b, c]);
    }

    /// Cut takes a frame of a chain out the same way: the text stays
    /// with the chain (the clipboard has the frame as it showed).
    #[test]
    fn cutting_a_frame_of_a_chain_keeps_its_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        app.select(vec![b]);
        app.cut();
        assert!(app.doc().find_shape(b).is_none());
        assert_eq!(app.chain_of(a), vec![a, c]);
        assert_eq!(text_of(&app, a), ta);
        assert_eq!(text_of(&app, c), format!("{tb}{tc}"));
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        assert_eq!(text_of(&app, b), tb);
    }

    /// A frame of a chain deleted inside a group goes the same way: the
    /// chain keeps its text.
    #[test]
    fn deleting_a_group_holding_a_frame_of_a_chain_keeps_its_text() {
        tracedraw_text::install();
        let mut app = App::headless();
        let ([a, b, c], [ta, tb, tc]) = chain_of_three(&mut app);
        let other = frame(&mut app, "aside", 20.0, 20.0);
        app.select(vec![b, other]);
        app.group_selection();
        let group = app.selection[0];
        assert_ne!(group, b);
        assert_eq!(
            app.chain_of(a),
            vec![a, b, c],
            "a grouped frame stays in its chain"
        );
        app.select(vec![group]);
        app.delete_selection();
        assert!(app.doc().find_shape(b).is_none());
        assert_eq!(app.chain_of(a), vec![a, c]);
        assert_eq!(text_of(&app, a), ta);
        assert_eq!(text_of(&app, c), format!("{tb}{tc}"));
        app.undo();
        assert_eq!(app.chain_of(a), vec![a, b, c]);
        assert_eq!(text_of(&app, b), tb);
        assert_eq!(text_of(&app, c), tc);
    }

    /// A copy of one frame of a chain is a frame of its own: editing it
    /// does not flow into the original's next frame. A chain copied whole
    /// is a chain of the copies.
    #[test]
    fn copies_leave_the_chain_unless_copied_whole() {
        tracedraw_text::install();
        let mut app = App::headless();
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";
        let a = frame(&mut app, long, 30.0, 8.0);
        let b = frame(&mut app, "", 60.0, 60.0);
        app.select(vec![a, b]);
        app.link_text_frames();
        let text_of = |app: &App, id: ShapeId| -> String {
            match &app.doc().find_shape(id).unwrap().kind {
                ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
                _ => String::new(),
            }
        };
        let tb = text_of(&app, b);
        // One frame copied: the copy is linked to nothing, and typing in
        // it leaves the original's chain alone.
        app.select(vec![a]);
        app.duplicate();
        let a2 = app.selection[0];
        assert_ne!(a2, a);
        assert!(!app.is_linked_frame(a2));
        app.begin_text_edit(a2);
        app.text_insert("more words here and there ");
        assert_eq!(
            text_of(&app, b),
            tb,
            "the original's next frame is untouched"
        );
        assert_eq!(app.next_frame(a), Some(b));
        // The copy pasted: the same.
        app.select(vec![b]);
        app.copy();
        app.paste();
        let b2 = app.selection[0];
        assert!(!app.is_linked_frame(b2));
        // The whole chain copied: the copies are a chain of their own.
        app.select(vec![a, b]);
        app.duplicate();
        let (a3, b3) = (app.selection[0], app.selection[1]);
        assert_eq!(app.next_frame(a3), Some(b3));
        assert_eq!(app.chain_of(b3), vec![a3, b3]);
        assert_eq!(app.next_frame(a), Some(b), "the original chain stays");
        // Copies of a copied chain are made with every other copy (reid):
        // nothing links back to the originals.
        app.select(vec![a3]);
        app.duplicate();
        assert!(!app.is_linked_frame(app.selection[0]));
    }

    /// A published text that flows from the end of one page into the top
    /// of the next, opened or imported as new pages: two paragraph frames
    /// linked as one chain, so text typed in the first flows on into the
    /// second (#2323).
    #[test]
    fn a_pdf_with_text_running_over_a_page_opens_as_linked_frames() {
        use tracedraw_core::document::{Layer, Page};
        tracedraw_text::install();
        let long = "TraceDraw reads the lines of a PDF back into paragraph text, so that a \
            word typed in the middle of a page pushes the words after it along the lines and on \
            into the next frame, as it does in the drawing the file was published from. Every \
            frame is laid out again before it replaces its lines.";
        let spans = [TextSpan::new(long, "DejaVu Sans", 11.0)];
        let size_a = Size::new(100.0, 22.0);
        let fitted = tracedraw_text::fonts()
            .layout(&TextRequest {
                spans: &spans,
                frame: Some(size_a),
                align: TextAlign::Left,
                para: &Default::default(),
                on_path: None,
            })
            .fitted_chars;
        let head: String = long.chars().take(fitted).collect();
        let tail: String = long.chars().skip(fitted).collect();
        let page = Size::new(150.0, 120.0);
        let mut src = tracedraw_core::Document::new("flow", page);
        let mut ids = src.ids().clone();
        let mut shape = |text: &str, y: f64, size: Size| {
            let mut s = Shape::new(
                ids.shape(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new(text, "DejaVu Sans", 11.0)],
                    origin: Point::new(20.0, y),
                    frame: Some(size),
                    align: TextAlign::Left,
                    para: Default::default(),
                    on_path: None,
                },
            );
            s.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
            s.stroke = None;
            s
        };
        let a = shape(&head, 10.0, size_a);
        let b = shape(&tail, 40.0, Size::new(100.0, 70.0));
        src.pages[0].layers[0].shapes.push(a);
        let mut layer = Layer::new(ids.layer(), "Layer 1");
        layer.shapes.push(b);
        src.pages.push(Page {
            id: ids.page(),
            name: "Page 2".into(),
            size: page,
            layers: vec![layer],
            guides: Vec::new(),
            background: None,
        });
        src.set_ids(ids);
        let dir = std::env::temp_dir().join(format!("tracedraw-pdfflow-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("flow.pdf");
        std::fs::write(&path, tracedraw_io::pdf::document_to_pdf(&src)).expect("written");

        let frames = |app: &App, pages: std::ops::Range<usize>| -> Vec<ShapeId> {
            app.doc().pages[pages]
                .iter()
                .flat_map(|p| &p.layers)
                .flat_map(|l| &l.shapes)
                .filter(|s| matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }))
                .map(|s| s.id)
                .collect()
        };
        let mut app = App::headless();
        app.settings.formats.pdf_ask_text = false;
        app.open_path(path.clone());
        let found = frames(&app, 0..2);
        assert_eq!(found.len(), 2, "{}", app.status);
        let (fa, fb) = (found[0], found[1]);
        assert_eq!(app.next_frame(fa), Some(fb));
        assert_eq!(app.prev_frame(fb), Some(fa));
        assert!(app.doc().find_shape(fa).is_some_and(|s| s
            .data
            .iter()
            .all(|(k, _)| k != tracedraw_io::pdf_paragraphs::FLOW_KEY)));
        assert_eq!(
            format!("{}{}", text_of(&app, fa), text_of(&app, fb)).trim_end(),
            long
        );
        // Typing at the start of the first frame pushes words on into
        // the second; nothing is lost.
        app.begin_text_edit(fa);
        app.text_set_caret_at(0, false);
        app.text_insert("New words at the start. ");
        assert_eq!(
            format!("{}{}", text_of(&app, fa), text_of(&app, fb)).trim_end(),
            format!("New words at the start. {long}")
        );
        assert!(text_of(&app, fb).len() > tail.len());

        // Imported as new pages: linked too, in one undo step.
        let mut app = App::headless();
        app.settings.formats.pdf_ask_text = false;
        let steps = app.engine.history_labels().0.len();
        app.import_pdf(&path);
        if let crate::ui::dialogs::Dialog::PdfPages(st) =
            std::mem::replace(&mut app.dialog, crate::ui::dialogs::Dialog::None)
        {
            app.import_pdf_pages(&path, &st.pdf, &[0, 1], true);
        }
        let found = frames(&app, 1..3);
        assert_eq!(found.len(), 2, "{}", app.status);
        assert_eq!(app.next_frame(found[0]), Some(found[1]));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
    }

    /// Put Text Inside Shape (discussion #3238): the text's lines follow
    /// the outline of the shape it was put into, a triangle here, so
    /// they grow wider towards its base; the shape moved, they go along.
    #[test]
    fn text_put_inside_a_shape_stays_inside_its_outline() {
        use tracedraw_core::geometry::{BezPath, Shape as _};
        tracedraw_text::install();
        let mut app = App::headless();
        let words = "aa ".repeat(400);
        let t = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(words.trim(), "DejaVu Sans", 8.0)],
                origin: Point::new(300.0, 300.0),
                frame: None,
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .unwrap();
        let mut tri = BezPath::new();
        tri.move_to((50.0, 20.0));
        tri.line_to((90.0, 100.0));
        tri.line_to((10.0, 100.0));
        tri.close_path();
        let s = app
            .new_shape(ShapeKind::Path {
                path: tri.clone(),
                closed: true,
            })
            .unwrap();
        // One object alone is not enough.
        app.select(vec![t]);
        app.put_text_inside_shape();
        assert_eq!(app.status, tr("status.inside_needs_text_and_shape"));
        app.select(vec![t, s]);
        app.put_text_inside_shape();
        assert_eq!(app.status, tr("status.text_put_inside"));
        let inside = |app: &App| {
            let text = app.doc().find_shape(t).unwrap().clone();
            let outline = app.doc().find_shape(s).unwrap().page_path();
            let ink = text.page_path();
            let b = ink.bounding_box();
            assert!(b.width() > 20.0 && b.height() > 20.0, "{b:?}");
            // Every corner of every letter is in the triangle.
            let mut n = 0;
            for el in ink.elements() {
                let p = match el {
                    tracedraw_core::geometry::PathEl::MoveTo(p)
                    | tracedraw_core::geometry::PathEl::LineTo(p) => *p,
                    _ => continue,
                };
                n += 1;
                assert!(outline.winding(p) != 0, "{p:?} is outside");
            }
            assert!(n > 50);
            b
        };
        let b = inside(&app);
        assert!(matches!(
            &app.doc().find_shape(t).unwrap().kind,
            ShapeKind::Text { frame: Some(_), para, .. } if para.inside == Some(s)
        ));
        // The text is over the shape.
        let (_, it) = app.doc().locate(t).unwrap();
        let (_, is) = app.doc().locate(s).unwrap();
        assert!(it > is);
        // The shape alone moved a little: the lines follow its outline.
        app.select(vec![s]);
        app.run(Command::TransformShapes {
            shapes: vec![s],
            transform: Affine::translate((6.0, 0.0)),
        });
        let moved = inside(&app);
        assert!(moved.x0 > b.x0 + 1.0, "{b:?} {moved:?}");
        // Both duplicated: the copy of the text is inside the copy of
        // the shape, not the original.
        let originals = vec![
            app.doc().find_shape(t).unwrap().clone(),
            app.doc().find_shape(s).unwrap().clone(),
        ];
        let mut n = 9000;
        let mut copies: Vec<Shape> = originals
            .iter()
            .map(|o| {
                o.with_fresh_ids(&mut || {
                    n += 1;
                    ShapeId(n)
                })
            })
            .collect();
        relink_copies(&originals, &mut copies);
        assert!(matches!(
            &copies[0].kind,
            ShapeKind::Text { para, .. } if para.inside == Some(copies[1].id)
        ));
        let mut alone = vec![copies[0].clone()];
        relink_copies(&originals[..1], &mut alone);
        assert!(matches!(
            &alone[0].kind,
            ShapeKind::Text { para, .. } if para.inside.is_none()
        ));
        // One step back takes the whole command back.
        app.undo();
        app.undo();
        assert!(matches!(
            &app.doc().find_shape(t).unwrap().kind,
            ShapeKind::Text { frame: None, para, .. } if para.inside.is_none()
        ));
    }
}
