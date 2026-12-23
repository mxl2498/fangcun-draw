//! In-place text editing: caret, selection, typing, deleting and
//! character formatting of the text object being edited with the Text
//! tool. Positions are character indices of the concatenated span text
//! (`tracedraw_core::spans_text`); geometry comes from the text layout's
//! line boxes.

use crate::app::App;
use tracedraw_core::document::text_outline::{merge_stretch, TextRequest};
use tracedraw_core::geometry::{Affine, Point, Rect};
use tracedraw_core::{
    merge_equal_spans, spans_apply, spans_char_count, spans_delete, spans_insert, spans_text,
    split_spans_at, Color, Command, Fill, Shape, ShapeId, ShapeKind, Stroke, TextSpan,
};
use tracedraw_text::TextLayout;

/// The text object being edited and where the caret is.
#[derive(Debug, Clone)]
pub struct TextEdit {
    pub shape: ShapeId,
    /// Caret position: a character index of the concatenated spans.
    pub caret: usize,
    /// The other end of the selection; equals `caret` when nothing is
    /// selected.
    pub anchor: usize,
    /// Horizontal position remembered across Up/Down moves (layout space).
    pub goal_x: Option<f64>,
    /// How deep the undo list was right after this editing session's own
    /// step: typing on folds into that step only while it is still the
    /// last one (never into a step of another text, #373).
    pub step: Option<usize>,
    /// The undo steps around this text's creation, when it was started
    /// here (a click with the Text tool): what is done to it before its
    /// first characters and those characters join the step that created
    /// it, so one Undo takes the whole new text back; a text left with
    /// no characters goes with that step (#1481).
    pub created: Option<NewText>,
    /// A font, size or style chosen on the bar with the caret alone (no
    /// characters selected), for the characters typed next at that place
    /// (#4822): the caret's place and the characters' style. Moving the
    /// caret drops it.
    pub typing: Option<(usize, TextSpan)>,
}

/// The step that created a text started here, and the step before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewText {
    /// The last step before the text was created (`None`: none).
    pub before: Option<u64>,
    /// The step that created it (after a join: the joined step).
    pub step: u64,
}

/// The undo step of a change autocorrect makes while typing (#5816).
pub(crate) const AUTOCORRECT_STEP: &str = "Autocorrect";

impl TextEdit {
    pub fn at_end(shape: ShapeId, len: usize) -> Self {
        TextEdit {
            shape,
            caret: len,
            anchor: len,
            goal_x: None,
            step: None,
            created: None,
            typing: None,
        }
    }

    /// The selected range, ordered.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }
}

/// Characters copied while editing a text: their spans, so that a paste
/// into a text keeps their font, size and colours (#1378), and the plain
/// text put on the system clipboard for other applications.
#[derive(Debug, Clone, Default)]
pub struct TextClip {
    /// The text as put on the system clipboard, line ends as `\n`.
    pub plain: String,
    pub spans: Vec<TextSpan>,
    /// The fill and outline of the text copied from, which characters
    /// without their own show.
    pub fill: Fill,
    pub stroke: Option<Stroke>,
}

impl TextClip {
    /// Characters `a..b` of `spans`, the text of an object filled with
    /// `fill` and outlined with `stroke`, as copied here; with the text
    /// to put on the system clipboard for other applications.
    pub(crate) fn of_chars(
        spans: &[TextSpan],
        (a, b): (usize, usize),
        fill: Fill,
        stroke: Option<Stroke>,
    ) -> (TextClip, String) {
        let (_, rest) = split_spans_at(spans, a);
        let (picked, _) = split_spans_at(&rest, b.saturating_sub(a));
        let plain = plain_text_of(&picked);
        (
            TextClip {
                plain: unify_line_ends(&plain),
                spans: picked,
                fill,
                stroke,
            },
            plain,
        )
    }

    /// The copied characters as they look in a text filled with
    /// `to_fill` and outlined with `to_stroke`.
    pub(crate) fn spans_for(&self, to_fill: &Fill, to_stroke: &Option<Stroke>) -> Vec<TextSpan> {
        spans_looking_the_same(&self.spans, &self.fill, &self.stroke, to_fill, to_stroke)
    }
}

/// Text from a clipboard with its line ends as `\n`.
pub(crate) fn unify_line_ends(t: &str) -> String {
    t.replace("\r\n", "\n").replace('\r', "\n")
}

/// Spans as plain text for other applications: line breaks inside a
/// paragraph end lines too, with the system's line end.
fn plain_text_of(spans: &[TextSpan]) -> String {
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    spans_text(spans).replace(['\n', '\u{2028}'], nl)
}

/// `spans` of a text filled with `fill` and outlined with `stroke` as they
/// look in a text filled with `to_fill` and outlined with `to_stroke`:
/// characters that show the object's colours get them as their own where
/// the two differ.
fn spans_looking_the_same(
    spans: &[TextSpan],
    fill: &Fill,
    stroke: &Option<Stroke>,
    to_fill: &Fill,
    to_stroke: &Option<Stroke>,
) -> Vec<TextSpan> {
    spans
        .iter()
        .filter(|sp| !sp.text.is_empty())
        .map(|sp| {
            let mut sp = sp.clone();
            if sp.fill.is_none() && fill != to_fill {
                sp.fill = Some(fill.clone());
            }
            if sp.outline.is_none() && stroke != to_stroke {
                sp.outline = Some(stroke.clone().unwrap_or(Stroke {
                    width: 0.0,
                    ..Stroke::default()
                }));
            }
            sp
        })
        .collect()
}

/// `spans` with `ins` put in at character `at`.
pub(crate) fn spans_insert_spans(spans: &[TextSpan], at: usize, ins: &[TextSpan]) -> Vec<TextSpan> {
    let (head, tail) = split_spans_at(spans, at);
    let mut out = head;
    out.extend(ins.iter().filter(|sp| !sp.text.is_empty()).cloned());
    out.extend(tail);
    if out.is_empty() {
        out.extend(spans.first().cloned());
    }
    merge_equal_spans(out)
}

/// The text objects among `shapes` (and in their groups), each as spans
/// looking as they do in a text filled with `to_fill` and outlined with
/// `to_stroke`, one paragraph each.
fn text_of_objects(
    shapes: &[tracedraw_core::Shape],
    to_fill: &Fill,
    to_stroke: &Option<Stroke>,
) -> Vec<TextSpan> {
    let mut out: Vec<TextSpan> = Vec::new();
    fn walk(s: &tracedraw_core::Shape, to: (&Fill, &Option<Stroke>), out: &mut Vec<TextSpan>) {
        match &s.kind {
            ShapeKind::Text { spans, .. } => {
                let spans = spans_looking_the_same(spans, &s.fill, &s.stroke, to.0, to.1);
                if spans.is_empty() {
                    return;
                }
                if let Some(last) = out.last() {
                    let mut nl = last.clone();
                    nl.text = "\n".into();
                    out.push(nl);
                }
                out.extend(spans);
            }
            ShapeKind::Group { children, .. } => {
                for c in children {
                    walk(c, to, out);
                }
            }
            _ => {}
        }
    }
    for s in shapes {
        walk(s, (to_fill, to_stroke), &mut out);
    }
    out
}

/// Caret and selection move requests from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaretMove {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Up,
    Down,
    TextStart,
    TextEnd,
}

impl App {
    /// Ctrl+6 and Ctrl+4 (the keypad's right and left with Num Lock on):
    /// the selected text, or the text being edited, at the next or the
    /// previous size of the font size list (#5203).
    pub fn step_text_size_list(&mut self, up: bool) {
        use crate::ui::toolbar::TEXT_SIZES;
        let now = self.text_size_pt;
        let next = if up {
            TEXT_SIZES.iter().copied().find(|v| *v > now + 1e-6)
        } else {
            TEXT_SIZES.iter().rev().copied().find(|v| *v < now - 1e-6)
        };
        let Some(size) = next else {
            return;
        };
        self.text_size_pt = size;
        self.apply_text_style();
    }

    /// The spans of the text being edited.
    pub fn edit_spans(&self) -> Option<Vec<TextSpan>> {
        let te = self.text_edit.as_ref()?;
        match self.doc().find_shape(te.shape).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => Some(spans.clone()),
            _ => None,
        }
    }

    /// The text being edited, concatenated.
    pub fn edit_text(&self) -> String {
        self.edit_spans()
            .map(|s| spans_text(&s))
            .unwrap_or_default()
    }

    /// Layout of a text object and the transform from layout space to the
    /// page (the shape's transform after the origin or frame shift).
    pub fn text_layout_of(&self, id: ShapeId) -> Option<(std::sync::Arc<TextLayout>, Affine)> {
        let s = self.doc().find_shape(id)?;
        // A text in a group or a clip frame is laid out where the groups
        // around it show it: with the identity, the caret, the click and
        // the selection of a text in a moved group sat where the group's
        // own space had the letters, far from them (#4015, #4037).
        let parent = self.doc().parent_transform(id).unwrap_or(Affine::IDENTITY);
        layout_of_text_shape(s, parent)
    }

    /// The text objects Vertical Text acts on: the selected ones and the
    /// one being edited.
    fn vertical_text_targets(&self) -> Vec<tracedraw_core::Shape> {
        let mut out: Vec<tracedraw_core::Shape> = self
            .selected_shapes()
            .into_iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .collect();
        if let Some(te) = &self.text_edit {
            if !out.iter().any(|s| s.id == te.shape) {
                if let Some(s) = self.doc().find_shape(te.shape) {
                    out.push(s.clone());
                }
            }
        }
        out
    }

    /// Vertical Text is offered (Text menu, property bar) with a CJK
    /// interface language, and for text that holds letters which stand
    /// upright in columns (ideographs, kana, hangul), whatever the
    /// language.
    pub fn vertical_text_offered(&self) -> bool {
        if vertical_text_language(&crate::i18n::language()) {
            return true;
        }
        self.vertical_text_targets().iter().any(|s| match &s.kind {
            ShapeKind::Text { spans, para, .. } => {
                para.vertical
                    || spans
                        .iter()
                        .any(|sp| sp.text.chars().any(tracedraw_text::upright))
            }
            _ => false,
        })
    }

    /// Any text acted on is vertical (the menu's check, the bar's button).
    pub fn vertical_text_on(&self) -> bool {
        self.vertical_text_targets()
            .iter()
            .any(|s| matches!(&s.kind, ShapeKind::Text { para, .. } if para.vertical))
    }

    /// The text being edited is vertical.
    pub fn editing_vertical(&self) -> bool {
        self.text_edit
            .as_ref()
            .and_then(|te| self.doc().find_shape(te.shape))
            .is_some_and(|s| matches!(&s.kind, ShapeKind::Text { para, .. } if para.vertical))
    }

    /// The text being edited is vertical with its columns going left to
    /// right.
    pub fn editing_columns_left_to_right(&self) -> bool {
        self.text_edit
            .as_ref()
            .and_then(|te| self.doc().find_shape(te.shape))
            .is_some_and(
                |s| matches!(&s.kind, ShapeKind::Text { para, .. } if para.columns_left_to_right()),
            )
    }

    /// The column order of the vertical text acted on (the first one's):
    /// for the property bar and the Text docker.
    pub fn vertical_columns(&self) -> Option<tracedraw_core::VerticalColumns> {
        self.vertical_text_targets()
            .iter()
            .find_map(|s| match &s.kind {
                ShapeKind::Text { para, .. } if para.vertical => Some(para.vertical_columns),
                _ => None,
            })
    }

    /// Set the order of the columns of the vertical text acted on (the
    /// selected texts and the one being edited): right to left or left to
    /// right (#1986). One undo step; texts set in lines keep the setting
    /// for when they turn vertical.
    pub fn set_vertical_columns(&mut self, columns: tracedraw_core::VerticalColumns) {
        let cmds: Vec<Command> = self
            .vertical_text_targets()
            .into_iter()
            .filter_map(|s| {
                let mut kind = s.kind.clone();
                let ShapeKind::Text { para, .. } = &mut kind else {
                    return None;
                };
                if para.vertical_columns == columns {
                    return None;
                }
                para.vertical_columns = columns;
                Some(Command::SetShapeKind { shape: s.id, kind })
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Column Order", &cmds) {
            self.status = e.to_string();
        }
    }

    /// Text > Vertical Text: set the selected text (and the one being
    /// edited) in columns, or back in lines. One undo step.
    pub fn set_vertical_text(&mut self, on: bool) {
        let cmds: Vec<Command> = self
            .vertical_text_targets()
            .into_iter()
            .filter_map(|s| {
                let mut kind = s.kind.clone();
                let ShapeKind::Text { para, .. } = &mut kind else {
                    return None;
                };
                if para.vertical == on {
                    return None;
                }
                para.vertical = on;
                Some(Command::SetShapeKind { shape: s.id, kind })
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Vertical Text", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The text being edited was started here and the step that created
    /// it is still the last one, with nothing done since: typing goes on
    /// in that step (#1481).
    pub(crate) fn fresh_text_step(&self) -> bool {
        self.text_edit
            .as_ref()
            .and_then(|te| te.created)
            .is_some_and(|c| {
                self.engine.at_recorded_step() && self.engine.last_step_id() == Some(c.step)
            })
    }

    /// Join the steps recorded since the text being edited was created
    /// into its creation step, while that step is still in effect: the
    /// styles given to a new text before its first characters, and those
    /// characters, are part of making it (#1481). Returns the joined
    /// step's id; `None` (and nothing joined) when the text was not
    /// started here or its creation is no longer in the history.
    pub(crate) fn join_new_text_steps(&mut self) -> Option<u64> {
        let nt = self.text_edit.as_ref()?.created?;
        if !self.engine.step_in_effect(nt.step) {
            if let Some(te) = self.text_edit.as_mut() {
                te.created = None;
            }
            return None;
        }
        let last = self.engine.last_step_id()?;
        if last != nt.step {
            self.engine.join_group(nt.before, "Create Object");
            // Joined, the creation step takes the newest step's id; still
            // there under its own, the join did not happen.
            if self.engine.step_in_effect(nt.step) || self.engine.last_step_id() != Some(last) {
                return None;
            }
        }
        if let Some(c) = self.text_edit.as_mut().and_then(|te| te.created.as_mut()) {
            c.step = last;
        }
        Some(last)
    }

    /// Replace the spans of the text being edited. Keystrokes collapse
    /// into one undo step per text object.
    pub fn set_edit_spans(&mut self, spans: Vec<TextSpan>) {
        self.set_edit_spans_as(spans, "Edit Text", true);
    }

    /// Replace the spans of the text being edited as an undo step named
    /// `label`; with `merge` it takes the place of a step of that name
    /// just before it.
    pub(crate) fn set_edit_spans_as(
        &mut self,
        spans: Vec<TextSpan>,
        label: &'static str,
        merge: bool,
    ) {
        self.text_flow_prefix = None;
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let Some(s) = self.doc().find_shape(te.shape).cloned() else {
            return;
        };
        let was_empty = matches!(&s.kind, ShapeKind::Text { spans, .. }
            if spans_char_count(spans) == 0);
        let ShapeKind::Text {
            origin,
            frame,
            mut align,
            para,
            on_path,
            ..
        } = s.kind
        else {
            return;
        };
        // A text begun in Hebrew or Arabic runs from right to left: its
        // first letters typed into an empty text left aligned (the
        // default) align it to the right, so artistic text grows to the
        // left of where it was clicked and paragraph text starts at the
        // frame's right edge. It started at the left and pushed the words
        // to the right (discussion #2122).
        if was_empty
            && on_path.is_none()
            && matches!(
                align,
                tracedraw_core::TextAlign::Left | tracedraw_core::TextAlign::None
            )
            && starts_right_to_left(&spans_text(&spans))
        {
            align = tracedraw_core::TextAlign::Right;
        }
        // Options > Text > Frames grow with their text (#5339): the frame
        // takes the height of its lines, its top edge kept.
        let (origin, frame) = match frame {
            Some(f)
                if self.settings.text_frames_grow
                    && !self.is_linked_frame(te.shape) =>
            {
                crate::text_frames::grown_frame(&spans, origin, f, align, &para)
                    .map_or((origin, frame), |(o, f)| (o, Some(f)))
            }
            _ => (origin, frame),
        };
        // The text keeps its own hyphenation: typing took the setting for
        // new text, turning it on or off for the text edited (#470).
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame,
            align,
            para,
            on_path,
        };
        let cmd = Command::SetShapeKind {
            shape: te.shape,
            kind,
        };
        // Typing goes on in the step this session made, while that step
        // is still the last one; otherwise (the first keystroke, another
        // text edited since, any other change) it is a step of its own.
        // A text just started takes its first characters into the step
        // that created it, and the typing after them while nothing else
        // happened: one Undo takes the whole new text back, never leaving
        // an empty one behind (#1481).
        let depth = self.engine.history_labels().0.len();
        let own_step = te.step == Some(depth)
            && (self.engine.undo_label() == Some(label) || self.fresh_text_step());
        let _ = if merge && own_step {
            self.engine.amend(&cmd)
        } else {
            self.engine.run_with_label(&cmd, label)
        };
        if was_empty {
            self.join_new_text_steps();
        }
        let depth = self.engine.history_labels().0.len();
        if let Some(t) = self.text_edit.as_mut() {
            t.step = Some(depth);
        }
        if self.is_linked_frame(te.shape) {
            self.text_flow_prefix = Some(self.chain_chars_before(te.shape));
            self.reflow_chain(te.shape);
        }
        self.sync_text_defaults_from(te.shape);
    }

    /// The characters of the frames before `id` in its chain of linked
    /// frames.
    fn chain_chars_before(&self, id: ShapeId) -> usize {
        let chain = self.chain_of(id);
        chain
            .iter()
            .take_while(|f| **f != id)
            .map(|f| self.frame_chars(*f))
            .sum()
    }

    fn frame_chars(&self, id: ShapeId) -> usize {
        match self.doc().find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => spans_char_count(spans),
            _ => 0,
        }
    }

    /// The caret `caret` of the frame being edited, counted after
    /// `prefix` characters of the frames before it, placed in the frame
    /// of the chain that now holds that character: typing past the end of
    /// a full frame goes on in the next one instead of piling up,
    /// backwards, at the start of the next (#5139). Switches the edit to
    /// that frame and returns the caret in it.
    fn caret_through_chain(&mut self, prefix: usize, caret: usize) -> usize {
        let Some(shape) = self.text_edit.as_ref().map(|t| t.shape) else {
            return caret;
        };
        let chain = self.chain_of(shape);
        let mut left = prefix + caret;
        let mut at = (shape, caret);
        for (i, f) in chain.iter().enumerate() {
            let n = self.frame_chars(*f);
            // A caret at a frame's end stays there, unless that frame is
            // empty and a later one holds the characters before it.
            if left <= n || i + 1 == chain.len() {
                at = (*f, left.min(n));
                break;
            }
            left -= n;
        }
        if at.0 != shape {
            if let Some(te) = self.text_edit.as_mut() {
                te.shape = at.0;
                te.created = None;
                te.goal_x = None;
            }
            self.selection = vec![at.0];
        }
        at.1
    }

    /// Place the caret at a character index (a click); Shift extends.
    pub fn text_set_caret_at(&mut self, idx: usize, extend: bool) {
        self.text_flow_prefix = None;
        self.set_caret(idx, extend);
        if let Some(te) = self.text_edit.as_mut() {
            te.goal_x = None;
        }
        if let Some(id) = self.text_edit.as_ref().map(|t| t.shape) {
            self.sync_text_defaults_from(id);
        }
    }

    /// Keyboard input while a text is being edited.
    pub fn text_keyboard(&mut self, ctx: &egui::Context) {
        use egui::{Event, Key};
        // Ctrl+Space leaves the text for the Pick tool, as in the
        // reference program (Space alone types a space), before any space
        // the key would type (#478).
        if ctx.input(|i| {
            (i.modifiers.command || i.modifiers.ctrl)
                && !altgr(&i.modifiers)
                && i.key_pressed(Key::Space)
        }) {
            self.finish_text();
            self.set_tool(crate::tools::Tool::Pick);
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        // AltGr held: the windowing layer turns its letters into copy,
        // cut and paste (Polish ć, ź), but they are characters (#1271).
        let altgr_held = ctx.input(|i| altgr(&i.modifiers));
        // Alt let go after digits: the character they number (0 first: code
        // page 1252, as the Glyphs docker shows; else the Unicode number).
        if !self.alt_code.is_empty() && !ctx.input(|i| i.modifiers.alt) {
            let code = std::mem::take(&mut self.alt_code);
            if let Some(ch) = alt_code_char(&code) {
                self.text_insert(&ch.to_string());
                self.alt_composed = Some(ch);
            }
        }
        // Ctrl+V (Shift+Insert, the Paste key) that comes as a key press
        // and not as a paste event, as on some Linux desktops (#5526):
        // the text is read from the system clipboard, else the
        // characters copied here. It was lost while the page pasted.
        let key_paste = !altgr_held
            && !events.iter().any(|e| matches!(e, Event::Paste(_)))
            && events.iter().any(|e| {
                matches!(e, Event::Key { key, pressed: true, modifiers, .. }
                    if crate::interaction::is_paste_key(*key, *modifiers))
            });
        if key_paste {
            self.text_paste(None);
        }
        for ev in &events {
            // An input method composing text owns the keys until it
            // commits (Enter, Backspace and the arrows edit the
            // composition, not the text).
            if !self.ime_preedit.is_empty() && matches!(ev, Event::Key { .. }) {
                continue;
            }
            match ev {
                Event::Ime(ime) => {
                    if let Some(commit) = self.ime_event(ime) {
                        self.text_insert(&commit);
                    }
                }
                // The digits of an Alt code also come as text (the keypad
                // with Num Lock on): the code names the character. The
                // character the system composes of the same code, should
                // it come too, is the one typed already (#469).
                Event::Text(t)
                    if !self.alt_code.is_empty() && t.chars().all(|c| c.is_ascii_digit()) => {}
                Event::Text(t) if self.alt_composed.is_some_and(|c| t.chars().eq([c])) => {
                    self.alt_composed = None;
                }
                Event::Text(t) => {
                    self.alt_composed = None;
                    self.text_insert(t);
                }
                Event::Paste(_) | Event::Copy | Event::Cut if altgr_held => {}
                // The selected characters, with their formatting for a
                // paste here and as plain text for other applications
                // (#1377, #1378).
                Event::Paste(t) => self.text_paste(Some(t.clone())),
                Event::Copy => {
                    self.text_copy();
                }
                Event::Cut => self.text_cut(),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    self.alt_composed = None;
                    // In the macOS desktop app Command+Shift+H stands for
                    // Force Justify's Command+H, which hides the
                    // application there (#1409).
                    let mac = crate::shortcuts::mac_key_for(*key, *modifiers);
                    let (key, modifiers) = mac
                        .as_ref()
                        .map(|(m, k)| (k, m))
                        .unwrap_or((key, modifiers));
                    let shift = modifiers.shift;
                    // AltGr types characters (Polish ą ę ł ś ż, German
                    // @ € { }): its keys are neither Ctrl shortcuts (they
                    // selected all, aligned or resized the text instead)
                    // nor the digits of an Alt code (#1271).
                    let ctrl = modifiers.command && !altgr(modifiers);
                    // Alt and digits: a character by its number, typed when
                    // Alt is let go. On Windows too: the windowing layer
                    // drops the character the system makes of them (#469).
                    // The physical key reads the keypad with Num Lock off.
                    if modifiers.alt && !modifiers.command && !modifiers.ctrl {
                        if let Some(d) = physical_key.and_then(digit_of).or_else(|| digit_of(*key))
                        {
                            self.alt_code.push(d);
                            continue;
                        }
                    }
                    // In vertical text the caret goes down the column with
                    // Down and across the columns with Left and Right: to
                    // the next column with Left, or with Right where the
                    // columns go left to right (#1986).
                    let vertical = self.editing_vertical();
                    let (next_col, prev_col) = if self.editing_columns_left_to_right() {
                        (Key::ArrowRight, Key::ArrowLeft)
                    } else {
                        (Key::ArrowLeft, Key::ArrowRight)
                    };
                    match key {
                        Key::Num8 if ctrl => self.step_text_size(true),
                        Key::Num2 if ctrl => self.step_text_size(false),
                        Key::Num6 if ctrl => self.step_text_size_list(true),
                        Key::Num4 if ctrl => self.step_text_size_list(false),
                        Key::Period if ctrl && shift => {
                            self.step_char_spacing(true);
                        }
                        Key::Comma if ctrl && shift => {
                            self.step_char_spacing(false);
                        }
                        Key::Backspace => self.text_delete_backward(),
                        Key::Delete => self.text_delete_forward(),
                        Key::Enter if !shift => self.text_insert("\n"),
                        Key::Enter => self.text_insert("\u{2028}"),
                        Key::Tab => self.text_insert("\t"),
                        Key::ArrowUp if vertical && !ctrl => self.text_move(CaretMove::Left, shift),
                        Key::ArrowDown if vertical && !ctrl => {
                            self.text_move(CaretMove::Right, shift)
                        }
                        k if vertical && !ctrl && *k == next_col => {
                            self.text_move(CaretMove::Down, shift)
                        }
                        k if vertical && !ctrl && *k == prev_col => {
                            self.text_move(CaretMove::Up, shift)
                        }
                        Key::ArrowLeft if ctrl => self.text_move(CaretMove::WordLeft, shift),
                        Key::ArrowRight if ctrl => self.text_move(CaretMove::WordRight, shift),
                        Key::ArrowLeft => self.text_move(CaretMove::Left, shift),
                        Key::ArrowRight => self.text_move(CaretMove::Right, shift),
                        // Ctrl+Up and Ctrl+Down go to the start and the
                        // end of the text; with Shift they select up to
                        // there (#5018, #5021).
                        Key::ArrowUp if ctrl => self.text_move(CaretMove::TextStart, shift),
                        Key::ArrowDown if ctrl => self.text_move(CaretMove::TextEnd, shift),
                        Key::ArrowUp => self.text_move(CaretMove::Up, shift),
                        Key::ArrowDown => self.text_move(CaretMove::Down, shift),
                        Key::Home if ctrl => self.text_move(CaretMove::TextStart, shift),
                        Key::End if ctrl => self.text_move(CaretMove::TextEnd, shift),
                        Key::Home => self.text_move(CaretMove::LineStart, shift),
                        Key::End => self.text_move(CaretMove::LineEnd, shift),
                        Key::A if ctrl => self.text_select_all(),
                        // Alignment of the paragraphs at the caret (the
                        // same keys export, combine and repeat when no
                        // text is being typed).
                        Key::L if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::Left)
                        }
                        Key::E if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::Center)
                        }
                        Key::R if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::Right)
                        }
                        Key::J if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::Justify)
                        }
                        Key::H if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::ForceJustify)
                        }
                        Key::N if ctrl && !shift => {
                            self.apply_text_align(tracedraw_core::TextAlign::None)
                        }
                        Key::B if ctrl => {
                            let on = !self.text_bold;
                            self.text_bold = on;
                            self.text_apply_style(move |s| s.bold = on);
                        }
                        Key::I if ctrl => {
                            let on = !self.text_italic;
                            self.text_italic = on;
                            self.text_apply_style(move |s| s.italic = on);
                        }
                        Key::U if ctrl => {
                            let on = !self.text_underline;
                            self.text_underline = on;
                            self.text_apply_style(move |s| s.underline = on.into());
                        }
                        Key::Escape => {
                            self.finish_text();
                            self.set_tool(crate::tools::Tool::Pick);
                            return;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// A text is being edited: Cut, Copy and Paste act on its characters.
    pub fn editing_text(&self) -> bool {
        self.edit_spans().is_some()
    }

    /// Copy the selected characters: with their formatting for a paste
    /// into a text here, as plain text on the system clipboard for other
    /// applications (#1377, #1378). False (nothing copied) without a
    /// selection.
    pub fn text_copy(&mut self) -> bool {
        let (Some(te), Some(spans)) = (self.text_edit.clone(), self.edit_spans()) else {
            return false;
        };
        if !te.has_selection() {
            return false;
        }
        let (a, b) = te.selection();
        let (_, rest) = split_spans_at(&spans, a);
        let (picked, _) = split_spans_at(&rest, b - a);
        let Some((fill, stroke)) = self
            .doc()
            .find_shape(te.shape)
            .map(|s| (s.fill.clone(), s.stroke.clone()))
        else {
            return false;
        };
        let plain = plain_text_of(&picked);
        // One clipboard: the characters replace the objects copied
        // before, also where the system clipboard cannot be read back.
        self.clipboard = None;
        self.text_clip = Some(TextClip {
            plain: unify_line_ends(&plain),
            spans: picked,
            fill,
            stroke,
        });
        crate::clipboard::write_text(&plain);
        true
    }

    /// Cut the selected characters (see [`App::text_copy`]), one undo
    /// step.
    pub fn text_cut(&mut self) {
        if !self.text_copy() {
            return;
        }
        let (Some(te), Some(mut spans)) = (self.text_edit.clone(), self.edit_spans()) else {
            return;
        };
        let (a, b) = te.selection();
        spans_delete(&mut spans, a, b);
        self.set_edit_spans_as(spans, "Cut", false);
        self.set_caret(a, false);
    }

    /// Paste into the text at the caret, over the selection. `event_text`
    /// is the text of the paste event, when there was one (a browser
    /// gives the clipboard only that way); otherwise the system
    /// clipboard is read where the system allows it. On Android the
    /// windowing layer's paste event holds its own copy, not the
    /// system's, so the system clipboard is read first.
    pub fn text_paste(&mut self, event_text: Option<String>) {
        let event_text = event_text.filter(|t| !t.is_empty());
        let text = if cfg!(target_os = "android") {
            crate::clipboard::system_text().or(event_text)
        } else {
            event_text.or_else(crate::clipboard::system_text)
        };
        self.text_paste_text(text);
    }

    /// [`App::text_paste`] with the clipboard holding `text` (`None`: no
    /// text, or none the system lets be read). The characters copied
    /// here keep their formatting while the clipboard holds them; objects
    /// copied here give their text, never their SVG markup (#1377).
    pub fn text_paste_text(&mut self, text: Option<String>) {
        let Some(shape) = self
            .text_edit
            .as_ref()
            .and_then(|te| self.doc().find_shape(te.shape))
            .cloned()
        else {
            return;
        };
        let (to_fill, to_stroke) = (&shape.fill, &shape.stroke);
        let from_clip = |clip: &TextClip| {
            spans_looking_the_same(&clip.spans, &clip.fill, &clip.stroke, to_fill, to_stroke)
        };
        let ins: Vec<TextSpan> = match text.map(|t| unify_line_ends(&t)) {
            None => match &self.text_clip {
                Some(clip) => from_clip(clip),
                None => return,
            },
            Some(t) => match &self.text_clip {
                Some(clip) if clip.plain == t => from_clip(clip),
                _ if crate::clipboard::ClipboardContent {
                    text: Some(t.clone()),
                    ..Default::default()
                }
                .is_svg() =>
                {
                    match self.objects_text_of_svg(&t, to_fill, to_stroke) {
                        Some(spans) => spans,
                        None => return self.text_insert_plain(&t),
                    }
                }
                _ => return self.text_insert_plain(&t),
            },
        };
        if ins.is_empty() {
            return;
        }
        let (Some(te), Some(mut spans)) = (self.text_edit.clone(), self.edit_spans()) else {
            return;
        };
        let (a, b) = te.selection();
        spans_delete(&mut spans, a, b);
        let spans = spans_insert_spans(&spans, a, &ins);
        self.set_edit_spans_as(spans, "Paste", false);
        self.set_caret(a + spans_char_count(&ins), false);
        if let Some(te) = self.text_edit.as_mut() {
            te.goal_x = None;
        }
    }

    /// The text of the objects an SVG document on the clipboard holds:
    /// those copied here while the clipboard still holds their copy,
    /// else the text objects read from it. `None` when it cannot be
    /// read as SVG (it is then pasted as it is).
    fn objects_text_of_svg(
        &self,
        svg: &str,
        to_fill: &Fill,
        to_stroke: &Option<Stroke>,
    ) -> Option<Vec<TextSpan>> {
        let ours = self.clipboard.as_ref().filter(|cb| {
            cb.system.still_holds(
                crate::clipboard::change_count(),
                &Some(svg.to_string()),
                &[],
                || None,
            )
        });
        if let Some(cb) = ours {
            return Some(text_of_objects(&cb.shapes, to_fill, to_stroke));
        }
        let mut ids = tracedraw_core::id::IdSource::default();
        let doc = tracedraw_io::svg_import::parse(svg, &mut ids).ok()?;
        Some(text_of_objects(&doc.shapes, to_fill, to_stroke))
    }

    /// Paste plain text at the caret, over the selection, in the style
    /// of the character before it, as one undo step.
    fn text_insert_plain(&mut self, s: &str) {
        let (Some(te), Some(mut spans)) = (self.text_edit.clone(), self.edit_spans()) else {
            return;
        };
        if s.is_empty() {
            return;
        }
        let (a, b) = te.selection();
        spans_delete(&mut spans, a, b);
        spans_insert(&mut spans, a, s);
        self.set_edit_spans_as(spans, "Paste", false);
        self.set_caret(a + s.chars().count(), false);
        if let Some(te) = self.text_edit.as_mut() {
            te.goal_x = None;
        }
    }

    /// Follow an input method: its composition is kept to show at the
    /// caret; the committed text is returned to be inserted.
    pub fn ime_event(&mut self, ime: &egui::ImeEvent) -> Option<String> {
        match ime {
            egui::ImeEvent::Preedit { text, .. } => {
                self.ime_preedit = text.clone();
                None
            }
            egui::ImeEvent::Commit(text) => {
                self.ime_preedit.clear();
                (!text.is_empty()).then(|| text.clone())
            }
            _ => None,
        }
    }

    fn set_caret(&mut self, caret: usize, extend: bool) {
        // After an edit of a linked frame, the caret is where its
        // characters flowed (#5139).
        let caret = match self.text_flow_prefix.take() {
            Some(prefix) if !extend => self.caret_through_chain(prefix, caret),
            _ => caret,
        };
        let len = spans_char_count(&self.edit_spans().unwrap_or_default());
        if let Some(te) = self.text_edit.as_mut() {
            te.typing = None;
            te.caret = caret.min(len);
            if !extend {
                te.anchor = te.caret;
            }
        }
    }

    /// Type `s` at the caret, replacing the selection. Autocorrect acts
    /// on the word just finished when the caret is at the end.
    pub fn text_insert(&mut self, s: &str) {
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let Some(mut spans) = self.edit_spans() else {
            return;
        };
        // A text with no run at all (a linked frame left empty) takes the
        // new text's style: there was nothing to type into (#4889).
        if spans.is_empty() {
            spans.push(TextSpan {
                bold: self.text_bold,
                italic: self.text_italic,
                ..TextSpan::new("", self.text_font.clone(), self.text_size_pt)
            });
        }
        let (a, b) = te.selection();
        spans_delete(&mut spans, a, b);
        spans_insert(&mut spans, a, s);
        let mut caret = a + s.chars().count();
        // A style chosen for the caret's place goes to what is typed there.
        if let Some((at, style)) = te.typing.as_ref().filter(|(at, _)| *at == a && b == a) {
            let typed: Vec<usize> = (*at..caret).collect();
            spans = crate::text_nodes::apply_to_chars(&spans, &typed, |sp| {
                sp.font_family = style.font_family.clone();
                sp.size_pt = style.size_pt;
                sp.bold = style.bold;
                sp.italic = style.italic;
                sp.underline = style.underline;
                sp.strikethrough = style.strikethrough;
            });
        }
        let mut web_link = None;
        // What was typed before autocorrect changed it, kept so the
        // change goes as an undo step of its own.
        let mut typed_as = None;
        // Letters typed in a font with another script at the places of
        // Latin ones (older Tamil fonts) are that script's: capitals and
        // quotes would change them into other letters (#1358).
        let legacy_font = {
            let mut seen = 0usize;
            spans
                .iter()
                .find(|sp| {
                    seen += sp.char_count();
                    caret.saturating_sub(1) < seen
                })
                .is_some_and(|sp| {
                    tracedraw_text::fonts().latin_places_hold_another_script(&sp.font_family)
                })
        };
        if self.settings.autocorrect.enabled && !legacy_font {
            // In a linked frame the text before it in the chain counts
            // too: the first word of the second frame is not the start of
            // a sentence (#5139).
            let before: String = if self.is_linked_frame(te.shape) {
                let chain = self.chain_of(te.shape);
                chain
                    .iter()
                    .take_while(|f| **f != te.shape)
                    .filter_map(|f| match self.doc().find_shape(*f).map(|s| &s.kind) {
                        Some(ShapeKind::Text { spans, .. }) => Some(spans_text(spans)),
                        _ => None,
                    })
                    .collect()
            } else {
                String::new()
            };
            let skip = before.chars().count();
            let typed: String = before
                .chars()
                .chain(spans_text(&spans).chars().take(caret))
                .collect();
            if self.settings.autocorrect.auto_hyperlinks {
                web_link = crate::autocorrect::typed_web_address(&typed);
            }
            let style = self.settings.autocorrect.style();
            if let Some(fixed) =
                crate::autocorrect::on_typed(&typed, &self.settings.autocorrect, style)
            {
                // Replace from the first differing character, within this
                // frame.
                let common = typed
                    .chars()
                    .zip(fixed.chars())
                    .take_while(|(x, y)| x == y)
                    .count();
                if common >= skip {
                    typed_as = Some((spans.clone(), caret));
                    let tail: String = fixed.chars().skip(common).collect();
                    let common = common - skip;
                    spans_delete(&mut spans, common, caret);
                    spans_insert(&mut spans, common, &tail);
                    caret = common + tail.chars().count();
                }
            }
        }
        // A correction is a step of its own after the typing, so Undo
        // takes back the correction alone and leaves what was typed (the
        // capital went with the word's letters, #5816).
        if let Some((typed, at)) = typed_as {
            self.set_edit_spans(typed);
            self.set_caret(at, false);
            self.set_edit_spans_as(spans, AUTOCORRECT_STEP, false);
        } else {
            self.set_edit_spans(spans);
        }
        self.set_caret(caret, false);
        if let Some(te) = self.text_edit.as_mut() {
            te.goal_x = None;
        }
        // A web address just typed links the text, unless it has a link.
        if let Some(link) = web_link {
            let unlinked = self
                .doc()
                .find_shape(te.shape)
                .is_some_and(|s| s.link.is_none());
            if unlinked {
                self.run(Command::SetLink {
                    shapes: vec![te.shape],
                    link: Some(link),
                });
            }
        }
    }

    /// Backspace: delete the selection or the character before the caret.
    pub fn text_delete_backward(&mut self) {
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let Some(mut spans) = self.edit_spans() else {
            return;
        };
        let (a, b) = if te.has_selection() {
            te.selection()
        } else if te.caret > 0 {
            (te.caret - 1, te.caret)
        } else {
            // At the start of a linked frame: the character before is the
            // last of the frame before (#5139).
            if let Some(prev) = self.prev_frame(te.shape) {
                let n = self.frame_chars(prev);
                if let Some(t) = self.text_edit.as_mut() {
                    t.shape = prev;
                    t.caret = n;
                    t.anchor = n;
                    t.created = None;
                    t.goal_x = None;
                    t.typing = None;
                }
                self.selection = vec![prev];
                if n > 0 {
                    self.text_delete_backward();
                }
            }
            return;
        };
        spans_delete(&mut spans, a, b);
        self.set_edit_spans(spans);
        self.set_caret(a, false);
    }

    /// Delete: delete the selection or the character after the caret.
    pub fn text_delete_forward(&mut self) {
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let Some(mut spans) = self.edit_spans() else {
            return;
        };
        let len = spans_char_count(&spans);
        let (a, b) = if te.has_selection() {
            te.selection()
        } else if te.caret < len {
            (te.caret, te.caret + 1)
        } else {
            return;
        };
        spans_delete(&mut spans, a, b);
        self.set_edit_spans(spans);
        self.set_caret(a, false);
    }

    /// Move the caret; `extend` keeps the anchor (Shift).
    pub fn text_move(&mut self, m: CaretMove, extend: bool) {
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let text: Vec<char> = self.edit_text().chars().collect();
        let len = text.len();
        let (a, b) = te.selection();
        let mut goal_x = None;
        let caret = match m {
            CaretMove::Left => {
                if te.has_selection() && !extend {
                    a
                } else {
                    te.caret.saturating_sub(1)
                }
            }
            CaretMove::Right => {
                if te.has_selection() && !extend {
                    b
                } else {
                    (te.caret + 1).min(len)
                }
            }
            CaretMove::WordLeft => word_start_before(&text, te.caret),
            CaretMove::WordRight => word_end_after(&text, te.caret),
            CaretMove::TextStart => 0,
            CaretMove::TextEnd => len,
            CaretMove::LineStart | CaretMove::LineEnd => match self.text_layout_of(te.shape) {
                Some((layout, _)) => {
                    let line = layout.line_of(te.caret).and_then(|i| layout.lines.get(i));
                    match (line, m) {
                        (Some(l), CaretMove::LineStart) => l.start_char,
                        (Some(l), _) => l.end_char,
                        (None, CaretMove::LineStart) => 0,
                        (None, _) => len,
                    }
                }
                None => {
                    if m == CaretMove::LineStart {
                        0
                    } else {
                        len
                    }
                }
            },
            CaretMove::Up | CaretMove::Down => match self.text_layout_of(te.shape) {
                Some((layout, _)) => {
                    let Some(li) = layout.line_of(te.caret) else {
                        return;
                    };
                    let x = te
                        .goal_x
                        .or_else(|| layout.caret(te.caret).map(|c| c.0))
                        .unwrap_or(0.0);
                    goal_x = Some(x);
                    // The line above or below: parts of one line split
                    // around a wrap object share a baseline and count as
                    // one.
                    let here = layout.lines.get(li).map_or(0.0, |l| l.baseline);
                    // How high a baseline is: the mirrored lines of
                    // left to right columns go up (#1986).
                    let up = if layout.columns_left_to_right {
                        -1.0
                    } else {
                        1.0
                    };
                    let here = here * up;
                    let target = if m == CaretMove::Up {
                        layout
                            .lines
                            .get(..li)
                            .unwrap_or(&[])
                            .iter()
                            .rposition(|l| l.baseline * up > here + 1e-6)
                    } else {
                        layout
                            .lines
                            .iter()
                            .enumerate()
                            .skip(li + 1)
                            .find(|(_, l)| l.baseline * up < here - 1e-6)
                            .map(|(i, _)| i)
                    };
                    match target.and_then(|t| layout.lines.get(t)) {
                        Some(l) => layout
                            .hit_char(Point::new(x, l.baseline))
                            .unwrap_or(l.start_char),
                        None if m == CaretMove::Up => 0,
                        None => len,
                    }
                }
                None => return,
            },
        };
        self.text_flow_prefix = None;
        self.set_caret(caret, extend);
        if let Some(te) = self.text_edit.as_mut() {
            te.goal_x = goal_x;
        }
    }

    pub fn text_select_all(&mut self) {
        let len = spans_char_count(&self.edit_spans().unwrap_or_default());
        if let Some(te) = self.text_edit.as_mut() {
            te.anchor = 0;
            te.caret = len;
        }
    }

    /// Select the word around the character index `idx` (double-click).
    pub fn text_select_word_at(&mut self, idx: usize) {
        let text: Vec<char> = self.edit_text().chars().collect();
        let idx = idx.min(text.len());
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
        let mut a = idx;
        while a > 0 && text.get(a - 1).is_some_and(|c| is_word(*c)) {
            a -= 1;
        }
        let mut b = idx;
        while text.get(b).is_some_and(|c| is_word(*c)) {
            b += 1;
        }
        if a == b {
            // Not on a word: select the single character.
            b = (idx + 1).min(text.len());
        }
        if let Some(te) = self.text_edit.as_mut() {
            te.anchor = a;
            te.caret = b;
        }
    }

    /// Select the paragraph around the character index `idx` (triple
    /// click); with that paragraph already selected, all the text (the
    /// click after it, which egui also counts as a triple click).
    pub fn text_select_paragraph_at(&mut self, idx: usize) {
        let text: Vec<char> = self.edit_text().chars().collect();
        let idx = idx.min(text.len());
        let breaks = |c: char| c == '\n' || c == '\r' || c == '\u{2029}';
        let mut a = idx;
        while a > 0 && !text.get(a - 1).is_some_and(|c| breaks(*c)) {
            a -= 1;
        }
        let mut b = idx;
        while b < text.len() && !breaks(text[b]) {
            b += 1;
        }
        let Some(te) = self.text_edit.as_mut() else {
            return;
        };
        if (te.anchor.min(te.caret), te.anchor.max(te.caret)) == (a, b) {
            te.anchor = 0;
            te.caret = text.len();
        } else {
            te.anchor = a;
            te.caret = b;
        }
    }

    /// Character index under the page point `p` in the text being edited.
    pub fn text_hit_char(&self, p: Point) -> Option<usize> {
        let te = self.text_edit.as_ref()?;
        let (layout, to_page) = self.text_layout_of(te.shape)?;
        let local = to_page.inverse() * p;
        // On a path: the place along the line nearest the point (#2423).
        let local = layout
            .on_path
            .as_ref()
            .and_then(|pp| pp.unplace(local))
            .unwrap_or(local);
        layout.hit_char(local)
    }

    /// Apply a style change to the selected characters, or to the whole
    /// text when nothing is selected.
    pub fn text_apply_style(&mut self, f: impl Fn(&mut TextSpan)) {
        let Some(te) = self.text_edit.clone() else {
            return;
        };
        let Some(mut spans) = self.edit_spans() else {
            return;
        };
        let (a, b) = if te.has_selection() {
            te.selection()
        } else {
            (0, spans_char_count(&spans))
        };
        if a == b {
            for sp in spans.iter_mut() {
                f(sp);
            }
        } else {
            spans_apply(&mut spans, a, b, f);
        }
        self.set_edit_spans(spans);
    }

    /// Characters are selected in the text being edited: a colour picked
    /// (a palette swatch, the Properties fill, the Color docker) goes to
    /// them instead of the whole object.
    pub fn text_selection_active(&self) -> bool {
        self.text_edit.as_ref().is_some_and(|te| te.has_selection()) && self.edit_spans().is_some()
    }

    /// The selected characters get their own fill, as an undo step of its
    /// own ("Character Fill"). False (nothing done) without a selection.
    pub fn text_apply_fill(&mut self, fill: Fill) -> bool {
        self.text_style_selection("Character Fill", move |sp| sp.fill = Some(fill.clone()))
    }

    /// The selected characters get their own outline in `color` (from
    /// their outline, else the object's, else the default pen); `None`
    /// takes the outline off them. One undo step ("Character Outline").
    pub fn text_apply_outline_color(&mut self, color: Option<Color>) -> bool {
        let base = self
            .text_edit
            .as_ref()
            .and_then(|te| self.doc().find_shape(te.shape))
            .and_then(|s| s.stroke.clone());
        self.text_style_selection("Character Outline", move |sp| {
            sp.outline = Some(match color {
                Some(c) => {
                    let mut st = sp
                        .outline
                        .clone()
                        .filter(|o| o.width > 0.0)
                        .or_else(|| base.clone())
                        .unwrap_or_default();
                    st.color = c;
                    st
                }
                // Width 0: no outline on these characters.
                None => Stroke {
                    width: 0.0,
                    ..Stroke::default()
                },
            });
        })
    }

    /// Apply `f` to the selected characters only, as an undo step named
    /// `label`.
    fn text_style_selection(&mut self, label: &'static str, f: impl Fn(&mut TextSpan)) -> bool {
        if !self.text_selection_active() {
            return false;
        }
        let (Some(te), Some(mut spans)) = (self.text_edit.clone(), self.edit_spans()) else {
            return false;
        };
        let (a, b) = te.selection();
        spans_apply(&mut spans, a, b, f);
        self.set_edit_spans_as(spans, label, false);
        true
    }

    /// The span of the first selected character (the Properties docker
    /// shows the selected characters' own fill and outline); `None`
    /// without a selection.
    pub fn text_selection_span(&self) -> Option<TextSpan> {
        if !self.text_selection_active() {
            return None;
        }
        let te = self.text_edit.as_ref()?;
        let spans = self.edit_spans()?;
        let (a, _) = te.selection();
        let mut seen = 0usize;
        spans
            .iter()
            .find(|sp| {
                let n = sp.char_count();
                let hit = a < seen + n;
                seen += n;
                hit
            })
            .or_else(|| spans.last())
            .cloned()
    }

    /// The fill the selected characters show: their own, else the text
    /// object's. `None` without a selection.
    pub fn text_selection_fill(&self) -> Option<Fill> {
        let sp = self.text_selection_span()?;
        if let Some(f) = sp.fill {
            return Some(f);
        }
        let te = self.text_edit.as_ref()?;
        self.doc().find_shape(te.shape).map(|s| s.fill.clone())
    }

    /// The outline the selected characters show: their own (width 0:
    /// none), else the text object's. `None` without a selection.
    pub fn text_selection_stroke(&self) -> Option<Option<Stroke>> {
        let sp = self.text_selection_span()?;
        if let Some(o) = sp.outline {
            return Some((o.width > 0.0).then_some(o));
        }
        let te = self.text_edit.as_ref()?;
        self.doc().find_shape(te.shape).map(|s| s.stroke.clone())
    }

    /// The selected characters get this outline (`None`: no outline), as
    /// one undo step ("Character Outline"). False without a selection.
    pub fn text_apply_outline(&mut self, stroke: Option<Stroke>) -> bool {
        self.text_style_selection("Character Outline", move |sp| {
            sp.outline = Some(stroke.clone().unwrap_or(Stroke {
                width: 0.0,
                ..Stroke::default()
            }));
        })
    }

    /// The selected characters get their outline's width in mm, keeping
    /// its colour (the object's outline supplies one when the span has
    /// none). Width 0 takes the outline off these characters.
    pub fn text_apply_outline_width(&mut self, width: f64) -> bool {
        let base = self
            .text_edit
            .as_ref()
            .and_then(|te| self.doc().find_shape(te.shape))
            .and_then(|s| s.stroke.clone());
        self.text_style_selection("Character Outline", move |sp| {
            let mut st = sp
                .outline
                .clone()
                .filter(|o| o.width > 0.0)
                .or_else(|| base.clone())
                .unwrap_or_default();
            st.width = width.max(0.0);
            sp.outline = Some(st);
        })
    }

    /// The span the property bar shows while editing: the one of the
    /// character before the caret (the first span at the start), which
    /// is the one the next letter typed takes; with characters selected,
    /// the one of the first of them (#5606).
    pub fn text_span_at_caret(&self) -> Option<TextSpan> {
        let te = self.text_edit.as_ref()?;
        let spans = self.edit_spans()?;
        let at = if te.has_selection() {
            te.selection().0
        } else {
            te.caret.saturating_sub(1)
        };
        let mut seen = 0usize;
        spans
            .iter()
            .find(|sp| {
                let n = sp.char_count();
                let hit = at < seen + n;
                seen += n;
                hit
            })
            .or_else(|| spans.first())
            .cloned()
    }

    /// The selected text (empty without a selection).
    #[cfg(test)]
    pub fn text_selected(&self) -> String {
        let Some(te) = self.text_edit.as_ref() else {
            return String::new();
        };
        let (a, b) = te.selection();
        self.edit_text().chars().skip(a).take(b - a).collect()
    }

    /// The selected characters of the text being edited when a press at
    /// the character place `idx` falls on them and Options > Edit >
    /// "Drag selected characters to move them" is on (#5609).
    pub(crate) fn text_drag_range(&self, idx: usize) -> Option<(usize, usize)> {
        if !self.settings.drag_selected_text {
            return None;
        }
        let te = self.text_edit.as_ref()?;
        let (a, b) = te.selection();
        (a < b && a <= idx && idx <= b).then_some((a, b))
    }

    /// Move the characters `range` of the text being edited, each with
    /// its own font, size and colours, to the place `to` (counted before
    /// the move), as one undo step; they stay selected. Nothing when
    /// `to` lies on them (#5609).
    pub(crate) fn text_move_chars(&mut self, range: (usize, usize), to: usize) {
        let Some(spans) = self.edit_spans() else {
            return;
        };
        let (a, b) = range;
        let len = spans_char_count(&spans);
        let to = to.min(len);
        if a >= b || b > len || (a..=b).contains(&to) {
            return;
        }
        let (left, rest) = split_spans_at(&spans, a);
        let (picked, right) = split_spans_at(&rest, b - a);
        let mut kept = left;
        kept.extend(right);
        let at = if to > b { to - (b - a) } else { to };
        let (mut out, after) = split_spans_at(&kept, at);
        out.extend(picked);
        out.extend(after);
        let out: Vec<TextSpan> = tracedraw_core::merge_equal_spans(
            out.into_iter().filter(|s| !s.text.is_empty()).collect(),
        );
        self.set_edit_spans_as(out, "Move Text", false);
        self.set_caret(at, false);
        self.set_caret(at + (b - a), true);
    }

    /// Screen-independent caret and selection geometry on the page: the
    /// caret segment and one rectangle per selected line.
    pub fn text_caret_geometry(&self) -> Option<(Point, Point, Vec<[Point; 4]>)> {
        let te = self.text_edit.as_ref()?;
        // While the selected characters are dragged the caret shows
        // where they would land (#5609).
        if let crate::app::Drag::TextMove { to, .. } = self.drag {
            let (layout, to_page) = self.text_layout_of(te.shape)?;
            let size_pt = self.edit_spans()?.first().map(|s| s.size_pt).unwrap_or(12.0);
            return caret_geometry_sized(&layout, &to_page, to, te.selection(), size_pt);
        }
        let (layout, to_page) = self.text_layout_of(te.shape)?;
        let size_pt = self
            .edit_spans()?
            .first()
            .map(|s| s.size_pt)
            .unwrap_or(12.0);
        caret_geometry_sized(&layout, &to_page, te.caret, te.selection(), size_pt)
    }
}

/// What a character that prints nothing shows as while its text is
/// edited with Text > Show Non-Printing Characters on (#3271).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonPrinting {
    /// A space (also the no-break and ideographic ones): a dot.
    Space,
    /// A tab: an arrow across its width.
    Tab,
    /// The end of a paragraph (Enter): a pilcrow.
    Paragraph,
    /// A line break inside a paragraph (Shift+Enter): a bent arrow.
    LineBreak,
}

/// A non-printing character of the text being edited, on the page: its
/// left and right edge at half the x-height and the height of its line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NonPrintingMark {
    pub kind: NonPrinting,
    pub from: Point,
    pub to: Point,
    /// The line's ascent plus descent, page units.
    pub height: f64,
}

impl App {
    /// The marks of the spaces, tabs, paragraph ends and line breaks of
    /// the text being edited, with Show Non-Printing Characters on; none
    /// otherwise, or with no text edited (#3271: the option did nothing).
    pub fn non_printing_marks(&self) -> Vec<NonPrintingMark> {
        if !self.show_non_printing {
            return Vec::new();
        }
        let Some(te) = self.text_edit.as_ref() else {
            return Vec::new();
        };
        let Some((layout, to_page)) = self.text_layout_of(te.shape) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, c) in self.edit_text().chars().enumerate() {
            let kind = match c {
                ' ' | '\u{a0}' | '\u{3000}' => NonPrinting::Space,
                '\t' => NonPrinting::Tab,
                '\n' => NonPrinting::Paragraph,
                '\u{2028}' => NonPrinting::LineBreak,
                _ => continue,
            };
            let Some((x0, base, asc, desc)) = layout.caret(i) else {
                continue;
            };
            // A line end has no width of its own: its mark stands after
            // the line's last letter.
            let x1 = match kind {
                NonPrinting::Space | NonPrinting::Tab => layout
                    .caret(i + 1)
                    .filter(|(_, b, _, _)| (*b - base).abs() < 1e-9)
                    .map_or(x0, |(x, _, _, _)| x),
                _ => x0,
            };
            let y = base + asc * 0.35;
            let from = to_page * layout.placed(Point::new(x0, y));
            let to = to_page * layout.placed(Point::new(x1, y));
            let top = to_page * layout.placed(Point::new(x0, base + asc));
            let bottom = to_page * layout.placed(Point::new(x0, base - desc));
            out.push(NonPrintingMark {
                kind,
                from,
                to,
                height: (top - bottom).hypot(),
            });
        }
        out
    }
}

/// A warp that bends the letters of a text out of their lines: an
/// envelope, a perspective or a distortion (#3010).
fn bends_letters(e: &tracedraw_core::live::Effect) -> bool {
    use tracedraw_core::live::Effect;
    matches!(
        e,
        Effect::Envelope { .. }
            | Effect::Perspective { .. }
            | Effect::Distort(_)
            | Effect::MeshEnvelope { .. }
    )
}

impl App {
    /// With Options > Text "Show warped text straight while editing" on
    /// (#3010): the drawing to show while a text drawn through an
    /// envelope, a perspective or a distortion (its own, or one of a
    /// group holding it) is edited, those warps left out so the text
    /// stands straight on its lines where the caret and the letters
    /// clicked are. Nothing else changes and nothing is saved: the warps
    /// come back as editing ends. None with the option off, no text
    /// edited, or a text not warped.
    pub fn straight_text_doc(&self) -> Option<std::rc::Rc<tracedraw_core::Document>> {
        if !self.settings.text_edit_unwarped {
            return None;
        }
        let id = self.text_edit.as_ref()?.shape;
        let doc = self.doc();
        let mut warped: Vec<ShapeId> = doc.ancestors(id);
        warped.push(id);
        warped.retain(|g| {
            doc.find_shape(*g)
                .is_some_and(|s| s.effects.iter().any(bends_letters))
        });
        if warped.is_empty() {
            return None;
        }
        let rev = self.engine.revision();
        if let Some((r, t, d)) = self.straight_text_doc.borrow().as_ref() {
            if *r == rev && *t == id {
                return Some(d.clone());
            }
        }
        let mut doc = doc.clone();
        for g in warped {
            if let Some(s) = doc.find_shape_mut(g) {
                s.effects.retain(|e| !bends_letters(e));
            }
        }
        let doc = std::rc::Rc::new(doc);
        *self.straight_text_doc.borrow_mut() = Some((rev, id, doc.clone()));
        Some(doc)
    }

    /// The underlines of the misspelled words of the text being typed,
    /// with Options > Text > Spelling > Underline misspelled words on
    /// (#4539): for each word, one line per line of text it sits on, a
    /// little under the baseline, with the line's height (page units).
    /// None with the option off or no text edited.
    pub fn misspelled_marks(&self) -> Vec<(Point, Point, f64)> {
        let prefs = &self.settings.spelling;
        if !prefs.underline_misspelled {
            return Vec::new();
        }
        let Some(te) = self.text_edit.as_ref() else {
            return Vec::new();
        };
        self.misspelled_marks_of(te.shape, &self.edit_text())
    }

    /// Options > Text > Spelling > Underline in every text (#5822): the
    /// underlines of the misspelled words of every text on the page in
    /// view, whatever tool is in use, the text being typed left out (it
    /// has its own). Worked out once per drawing revision, page and fonts'
    /// generation; only
    /// drawn on screen, never printed or exported.
    pub fn page_misspelled_marks(&self) -> std::rc::Rc<Vec<(Point, Point, f64)>> {
        let prefs = &self.settings.spelling;
        if !prefs.underline_misspelled || !prefs.underline_every_text {
            return Default::default();
        }
        let editing = self.text_edit.as_ref().map(|t| t.shape);
        // The fonts' generation too: a stand-in chosen for a missing font
        // lays the words out anew without changing the drawing (#6442).
        let key = (
            self.engine.instance(),
            self.engine.revision(),
            self.page,
            editing,
            tracedraw_text::fonts().generation(),
        );
        if let Some((k, marks)) = self.page_spelling_marks.borrow().as_ref() {
            if *k == key {
                return marks.clone();
            }
        }
        fn texts(s: &Shape, out: &mut Vec<(ShapeId, String)>) {
            if !s.visible {
                return;
            }
            match &s.kind {
                ShapeKind::Text { spans, .. } => out.push((s.id, spans_text(spans))),
                ShapeKind::Group { children } => children.iter().for_each(|c| texts(c, out)),
                ShapeKind::ClipFrame { contents, .. } => contents.iter().for_each(|c| texts(c, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for l in self.page_layers().into_iter().filter(|l| l.visible) {
            l.shapes.iter().for_each(|s| texts(s, &mut found));
        }
        let mut marks = Vec::new();
        for (id, text) in found.into_iter().filter(|(id, _)| Some(*id) != editing).take(2000) {
            marks.extend(self.misspelled_marks_of(id, &text));
        }
        let marks = std::rc::Rc::new(marks);
        *self.page_spelling_marks.borrow_mut() = Some((key, marks.clone()));
        marks
    }

    /// The underlines of the misspelled words of the text object `id`
    /// whose characters are `text` (#4539, #5822).
    fn misspelled_marks_of(&self, id: ShapeId, text: &str) -> Vec<(Point, Point, f64)> {
        let prefs = &self.settings.spelling;
        let ranges =
            crate::spell::misspelled_ranges(text, prefs.ignore_digits, prefs.ignore_capitals);
        if ranges.is_empty() {
            return Vec::new();
        }
        let Some((layout, to_page)) = self.text_layout_of(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let on_path = layout.on_path.is_some();
        let mut line = |x0: f64, x1: f64, base: f64, desc: f64, asc: f64| {
            let y = base - desc * 0.45;
            let top = to_page * layout.placed(Point::new(x0, base + asc));
            let bottom = to_page * layout.placed(Point::new(x0, base - desc));
            let height = (top - bottom).hypot();
            // Text on a path: the underline follows the path in short
            // pieces, not a straight line from the word's start to its
            // end (#6717).
            let pieces = if on_path {
                let piece = ((asc + desc).abs() / 4.0).max(0.05);
                (((x1 - x0).abs() / piece).ceil() as usize).clamp(1, 400)
            } else {
                1
            };
            for i in 0..pieces {
                let xa = x0 + (x1 - x0) * i as f64 / pieces as f64;
                let xb = x0 + (x1 - x0) * (i + 1) as f64 / pieces as f64;
                let from = to_page * layout.placed(Point::new(xa, y));
                let to = to_page * layout.placed(Point::new(xb, y));
                out.push((from, to, height));
            }
        };
        for (a, b) in ranges {
            let Some((mut x0, mut base, mut asc, mut desc)) = layout.caret(a) else {
                continue;
            };
            let mut x1 = x0;
            for k in a + 1..=b {
                let Some((x, bk, ak, dk)) = layout.caret(k) else {
                    break;
                };
                if (bk - base).abs() < 1e-9 {
                    x1 = x;
                } else {
                    // The word goes on on the next line.
                    line(x0, x1, base, desc, asc);
                    (x0, x1, base, asc, desc) = (x, x, bk, ak, dk);
                }
            }
            line(x0, x1, base, desc, asc);
        }
        out
    }

    /// The misspelled word of the text being typed under the page point
    /// `p` (else at the caret), with its character range, for the right
    /// click's suggestions (#4539); `None` with the option off.
    pub fn misspelled_word_under(&self, p: Option<Point>) -> Option<(usize, usize, String)> {
        let prefs = &self.settings.spelling;
        if !prefs.underline_misspelled {
            return None;
        }
        let te = self.text_edit.as_ref()?;
        let at = p.and_then(|p| self.text_hit_char(p)).unwrap_or(te.caret);
        crate::spell::misspelled_word_at(
            &self.edit_text(),
            at,
            prefs.ignore_digits,
            prefs.ignore_capitals,
        )
    }

    /// Put `replacement` in place of the characters `[a, b)` of the text
    /// being typed, as typing it over them would (#4539).
    pub fn replace_typed_word(&mut self, a: usize, b: usize, replacement: &str) {
        let Some(te) = self.text_edit.as_mut() else {
            return;
        };
        te.anchor = a;
        te.caret = b;
        te.typing = None;
        self.text_insert(replacement);
    }
}

/// Layout of a text shape (any `ShapeKind::Text`, placed under `parent`)
/// and the transform from layout space to the page. The layout is the
/// font system's shared one: the caret, the marks of non-printing
/// characters and the outline the page draws of the same text in the
/// same state are laid out once (#4172).
pub fn layout_of_text_shape(
    s: &tracedraw_core::Shape,
    parent: Affine,
) -> Option<(std::sync::Arc<TextLayout>, Affine)> {
    let ShapeKind::Text {
        spans,
        origin,
        frame,
        align,
        para,
        on_path,
    } = &s.kind
    else {
        return None;
    };
    let layout = tracedraw_text::fonts().layout_shared(&TextRequest {
        spans,
        frame: *frame,
        align: *align,
        para,
        on_path: on_path.as_ref(),
    });
    let shift = tracedraw_core::document::text_layout_shift(
        *origin,
        *frame,
        on_path.is_some(),
        para.columns_from_right(),
    );
    // The lines of vertical text are reported as written; their frame
    // turns them into the columns.
    let frame = layout.line_frame();
    Some((layout, parent * s.transform * shift * frame))
}

/// The interface languages for which Vertical Text is always offered:
/// the CJK ones.
pub fn vertical_text_language(code: &str) -> bool {
    matches!(code, "ja" | "zh-CN" | "zh-TW" | "ko")
}

/// Caret segment (top, bottom) and one quad per selected line, on the page.
pub fn caret_geometry(
    layout: &TextLayout,
    to_page: &Affine,
    caret: usize,
    selection: (usize, usize),
) -> Option<(Point, Point, Vec<[Point; 4]>)> {
    caret_geometry_sized(layout, to_page, caret, selection, 12.0)
}

fn caret_geometry_sized(
    layout: &TextLayout,
    to_page: &Affine,
    caret: usize,
    (a, b): (usize, usize),
    size_pt: f64,
) -> Option<(Point, Point, Vec<[Point; 4]>)> {
    let (x, base, asc, desc) = layout.caret(caret).unwrap_or_else(|| {
        // Empty text: a caret of the text size at the origin.
        let size_mm = size_pt * 25.4 / 72.0;
        (0.0, 0.0, size_mm * 0.8, size_mm * 0.2)
    });
    // On a path the caret stands where the letters are laid (#2423); it
    // stayed where the straight line would have been.
    let top = *to_page * layout.placed(Point::new(x, base + asc));
    let bottom = *to_page * layout.placed(Point::new(x, base - desc));
    let mut quads = Vec::new();
    if a != b && layout.on_path.is_some() {
        // One quad per selected letter, each standing on the path.
        for line in &layout.lines {
            for i in a.max(line.start_char)..b.min(line.end_char) {
                let k = i - line.start_char;
                if let (Some(&x0), Some(&x1)) = (line.starts.get(k), line.ends.get(k)) {
                    let (y0, y1) = (line.baseline - line.descent, line.baseline + line.ascent);
                    quads.push(
                        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                            .map(|(x, y)| *to_page * layout.placed(Point::new(x, y))),
                    );
                }
            }
        }
    } else if a != b {
        // The stretches the selected characters cover on a line: one for
        // plain text, from the right for right-to-left text (#629),
        // several where the directions mix.
        let mut stretches: Vec<(f64, f64)> = Vec::new();
        for line in &layout.lines {
            let s = a.max(line.start_char);
            let e = b.min(line.end_char);
            if s > e || (s == e && !(a < line.start_char && b > line.end_char)) {
                continue;
            }
            stretches.clear();
            for i in s - line.start_char..e - line.start_char {
                if let (Some(&x0), Some(&x1)) = (line.starts.get(i), line.ends.get(i)) {
                    merge_stretch(&mut stretches, x0.min(x1), x0.max(x1));
                }
            }
            if stretches.is_empty() {
                // A line with nothing on it inside the selection.
                let x0 = line.edges.get(s - line.start_char).copied().unwrap_or(0.0);
                stretches.push((x0, x0));
            }
            for &(x0, x1) in &stretches {
                let r = Rect::new(
                    x0,
                    line.baseline - line.descent,
                    x1.max(x0 + 0.3),
                    line.baseline + line.ascent,
                );
                quads.push([
                    *to_page * Point::new(r.x0, r.y0),
                    *to_page * Point::new(r.x1, r.y0),
                    *to_page * Point::new(r.x1, r.y1),
                    *to_page * Point::new(r.x0, r.y1),
                ]);
            }
        }
    }
    Some((top, bottom, quads))
}

fn word_start_before(text: &[char], from: usize) -> usize {
    let mut i = from.min(text.len());
    while i > 0 && text[i - 1].is_whitespace() {
        i -= 1;
    }
    while i > 0 && !text[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn word_end_after(text: &[char], from: usize) -> usize {
    let mut i = from.min(text.len());
    while i < text.len() && !text[i].is_whitespace() {
        i += 1;
    }
    while i < text.len() && text[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The digit a key types, for Alt codes.
fn digit_of(key: egui::Key) -> Option<char> {
    use egui::Key::*;
    Some(match key {
        Num0 => '0',
        Num1 => '1',
        Num2 => '2',
        Num3 => '3',
        Num4 => '4',
        Num5 => '5',
        Num6 => '6',
        Num7 => '7',
        Num8 => '8',
        Num9 => '9',
        _ => return None,
    })
}

/// AltGr held: Windows reports the key as Ctrl and Alt together. Keys
/// pressed with it type characters (#1271).
pub(crate) fn altgr(m: &egui::Modifiers) -> bool {
    m.ctrl && m.alt
}

/// The character an Alt code names: with a leading zero a code page 1252
/// number (Alt+0169 is ©), else a Unicode number.
pub fn alt_code_char(code: &str) -> Option<char> {
    let n: u32 = code.parse().ok()?;
    if code.starts_with('0') {
        crate::ui::glyphs_docker::from_cp1252(u8::try_from(n).ok()?)
    } else {
        char::from_u32(n).filter(|c| !c.is_control())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5203: Ctrl+6 and Ctrl+4 step the selected text through the font
    /// size list, up and down, and stop at its ends.
    #[test]
    fn ctrl_4_and_6_step_through_the_size_list() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("name", "Latha", 13.0)],
                origin: Point::new(10.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        app.text_size_pt = 13.0;
        let size = |app: &App| match app.doc().find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => spans[0].size_pt,
            _ => 0.0,
        };
        app.step_text_size_list(true);
        assert_eq!(size(&app), 14.0);
        app.step_text_size_list(true);
        assert_eq!(size(&app), 16.0);
        app.step_text_size_list(false);
        app.step_text_size_list(false);
        assert_eq!(size(&app), 12.0);
        app.text_size_pt = 288.0;
        app.step_text_size_list(true);
        assert_eq!(app.text_size_pt, 288.0);
    }

    /// #5606: with characters selected, the bar shows the font of the
    /// first of them, whichever way they were selected, not the font of
    /// the character before the selection; a size set then changes the
    /// size alone and leaves the fonts as they are.
    #[test]
    fn the_bar_shows_the_font_of_the_selected_characters() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![
                    TextSpan::new("ab", "Latha", 24.0),
                    TextSpan::new("cd", "Arial", 24.0),
                ],
                origin: Point::new(10.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.begin_text_edit(id);
        // Selected from the end back to the middle: the caret at "c".
        app.text_set_caret_at(4, false);
        app.text_set_caret_at(2, true);
        assert_eq!(app.text_selected(), "cd");
        assert_eq!(app.text_font, "Arial");
        assert_eq!(app.text_span_at_caret().map(|s| s.font_family), Some("Arial".into()));
        // And forward: the caret after "d".
        app.text_set_caret_at(2, false);
        app.text_set_caret_at(4, true);
        assert_eq!(app.text_font, "Arial");
        // The whole text, either way: its first character's font.
        app.text_set_caret_at(4, false);
        app.text_set_caret_at(0, true);
        assert_eq!(app.text_font, "Latha");
        app.text_set_caret_at(0, false);
        app.text_set_caret_at(4, true);
        assert_eq!(app.text_font, "Latha");
        // A new size for "cd" selected backwards keeps its font.
        app.text_set_caret_at(4, false);
        app.text_set_caret_at(2, true);
        app.text_size_pt = 30.0;
        app.apply_text_style();
        let spans = app.edit_spans().unwrap_or_default();
        let got: Vec<(String, String, f64)> = spans
            .iter()
            .map(|s| (s.text.clone(), s.font_family.clone(), s.size_pt))
            .collect();
        assert_eq!(
            got,
            [
                ("ab".to_string(), "Latha".to_string(), 24.0),
                ("cd".to_string(), "Arial".to_string(), 30.0)
            ]
        );
    }

    /// A font chosen on the bar with the caret alone in a text goes to
    /// what is typed next there, not to the whole text: "S. " typed in
    /// another font before a word (#4822). Moving the caret away drops it.
    #[test]
    fn a_font_chosen_at_the_caret_goes_to_what_is_typed_there() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("name", "Latha", 24.0)],
                origin: Point::new(10.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.begin_text_edit(id);
        app.text_set_caret_at(0, false);
        app.apply_text_font("Arial");
        let fonts = |app: &App| -> Vec<(String, String)> {
            app.edit_spans()
                .unwrap_or_default()
                .iter()
                .map(|s| (s.text.clone(), s.font_family.clone()))
                .collect()
        };
        assert_eq!(fonts(&app), [("name".to_string(), "Latha".to_string())], "nothing typed yet");
        assert_eq!(app.text_font, "Arial", "the bar shows the font chosen");
        app.text_insert("S. ");
        assert_eq!(
            fonts(&app),
            [
                ("S. ".to_string(), "Arial".to_string()),
                ("name".to_string(), "Latha".to_string())
            ]
        );
        // Chosen, then the caret moved: nothing typed takes it.
        app.text_set_caret_at(7, false);
        app.apply_text_font("Courier New");
        app.text_set_caret_at(3, false);
        app.text_insert("x");
        assert!(fonts(&app).iter().all(|(_, f)| f != "Courier New"), "{:?}", fonts(&app));
    }

    /// #3271: with Show Non-Printing Characters on, the text being edited
    /// shows a mark for each space, tab, paragraph end and line break, in
    /// text order and where the character is; off, or with no text being
    /// edited, none.
    #[test]
    fn non_printing_characters_show_while_editing() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("ab cd\tef\ngh\u{2028}ij", "Sans", 24.0)],
                origin: Point::new(10.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.show_non_printing = true;
        assert!(app.non_printing_marks().is_empty(), "nothing edited");
        app.begin_text_edit(id);
        let marks = app.non_printing_marks();
        let kinds: Vec<NonPrinting> = marks.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                NonPrinting::Space,
                NonPrinting::Tab,
                NonPrinting::Paragraph,
                NonPrinting::LineBreak
            ]
        );
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        // The space and the tab have a width, left to right; the
        // paragraph's mark and the line break's are on different lines.
        assert!(marks[0].to.x > marks[0].from.x, "{:?}", marks[0]);
        assert!(marks[1].to.x > marks[1].from.x, "{:?}", marks[1]);
        assert!(marks[1].from.x > marks[0].to.x);
        assert!((marks[2].from.y - marks[3].from.y).abs() > 1.0, "{marks:?}");
        assert!(marks.iter().all(|m| m.height > 0.0));
        app.show_non_printing = false;
        assert!(app.non_printing_marks().is_empty(), "off");
    }

    /// Two texts blended, grouped and given a perspective on the group:
    /// the Text tool reaches each text where it is drawn, through the
    /// perspective, and edits it (#2169). Plain grouped texts too.
    #[test]
    fn the_text_tool_reaches_texts_in_a_warped_grouped_blend() {
        use tracedraw_core::Command;
        let mut app = App::headless();
        let text = |app: &mut App, x: f64, t: &str| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(t, "Sans", 36.0)],
                origin: Point::new(x, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text")
        };
        let a = text(&mut app, 0.0, "AB");
        let b = text(&mut app, 150.0, "CD");
        app.select(vec![a, b]);
        app.blend_selection(3, 0.0, 0.0, 0.0);
        app.refresh_blends();
        app.select(vec![a, b]);
        app.group_selection();
        app.refresh_blends();
        let g = app.selection[0];
        // A point on the outline of `id` as the group draws it.
        let on = |app: &App, id| {
            let gs = app.doc().find_shape(g).expect("group").clone();
            let drawn = tracedraw_core::live::evaluate(&gs).main;
            let ShapeKind::Group { children } = &drawn.kind else {
                panic!("a group");
            };
            let mut c = children.iter().find(|c| c.id == id).expect("part").clone();
            c.transform_by(drawn.transform);
            let path = c.page_path();
            let Some(kurbo::PathEl::MoveTo(p)) = path.elements().first().copied() else {
                panic!("a path");
            };
            p
        };
        // Grouped, no warp: each text, and the caret by the point.
        let p = on(&app, b);
        assert_eq!(app.hit_test(p), Some(g));
        assert_eq!(app.text_inside_at(g, p), Some((b, false)));
        let bb = app.doc().find_shape(g).expect("group").bounds();
        let corners = [
            Point::new(bb.x0, bb.y1 + 30.0),
            Point::new(bb.x0 + 20.0, bb.y0),
            Point::new(bb.x1 - 20.0, bb.y0),
            Point::new(bb.x1, bb.y1 + 30.0),
        ];
        app.run(Command::SetEffects {
            shape: g,
            effects: vec![tracedraw_core::live::Effect::Perspective { corners }],
        });
        app.refresh_blends();
        for id in [a, b] {
            let p = on(&app, id);
            assert_eq!(app.hit_test(p), Some(g));
            assert_eq!(app.text_inside_at(g, p), Some((id, true)), "{id:?}");
        }
        // Away from the drawing: no text.
        assert_eq!(app.text_inside_at(g, Point::new(-500.0, -500.0)), None);
        app.begin_text_edit(b);
        assert_eq!(app.text_edit.as_ref().map(|t| t.shape), Some(b));
        app.text_insert("E");
        let ShapeKind::Text { spans, .. } = &app.doc().find_shape(b).expect("b").kind else {
            panic!("text");
        };
        assert_eq!(spans_text(spans), "CDE");
    }

    /// #3010: with Options > Text "Show warped text straight while
    /// editing" on, a text edited inside a group given a perspective
    /// shows with the group's warp left out, the drawing itself keeping
    /// it; off, or once editing ends, the drawing shows as it is.
    #[test]
    fn a_warped_text_shows_straight_while_edited_with_the_option() {
        use tracedraw_core::Command;
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("AB", "Sans", 36.0)],
                origin: Point::new(0.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![a, r]);
        app.group_selection();
        let g = app.selection[0];
        let bb = app.doc().find_shape(g).expect("group").bounds();
        let corners = [
            Point::new(bb.x0, bb.y1 + 30.0),
            Point::new(bb.x0 + 20.0, bb.y0),
            Point::new(bb.x1 - 20.0, bb.y0),
            Point::new(bb.x1, bb.y1 + 30.0),
        ];
        app.run(Command::SetEffects {
            shape: g,
            effects: vec![tracedraw_core::live::Effect::Perspective { corners }],
        });
        app.begin_text_edit(a);
        assert!(app.straight_text_doc().is_none(), "off at first");
        app.settings.text_edit_unwarped = true;
        let shown = app.straight_text_doc().expect("straight");
        assert!(shown.find_shape(g).expect("group").effects.is_empty());
        assert_eq!(app.doc().find_shape(g).expect("group").effects.len(), 1);
        app.text_insert("C");
        let again = app.straight_text_doc().expect("straight");
        let ShapeKind::Text { spans, .. } = &again.find_shape(a).expect("a").kind else {
            panic!("text");
        };
        assert_eq!(spans_text(spans), "ABC");
        app.finish_text();
        assert!(app.straight_text_doc().is_none());
    }

    /// A text in a group given an envelope: a Text tool click on one of
    /// its middle letters as the envelope draws it puts the caret there,
    /// not at the end of the text (#3010).
    #[test]
    fn a_click_in_an_enveloped_grouped_text_puts_the_caret_by_the_letter() {
        use tracedraw_core::geometry::{BezPath, Shape as _, Vec2};
        use tracedraw_core::Command;
        let mut app = App::headless();
        let text = |app: &mut App, x: f64, t: &str| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(t, "Sans", 36.0)],
                origin: Point::new(x, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text")
        };
        let a = text(&mut app, 0.0, "ABCDEFGHIJ");
        let b = text(&mut app, 0.0, "KL");
        let ab = app.doc().find_shape(a).expect("a").bounds();
        app.run(Command::TransformShapes {
            shapes: vec![b],
            transform: Affine::translate((0.0, ab.height() * 3.0)),
        });
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        let gb = app.doc().find_shape(g).expect("group").bounds();
        let mut nodes = tracedraw_core::envelope::default_nodes(gb);
        // An arch: the middles of the top and bottom sides pulled up.
        let lift = gb.height() * 0.6;
        nodes[1].y += lift;
        nodes[5].y += lift;
        app.run(Command::SetEffects {
            shape: g,
            effects: vec![tracedraw_core::live::Effect::Envelope {
                nodes,
                keep_lines: false,
                handles: vec![],
                corners: vec![],
                mapping: Default::default(),
                reference: None,
            }],
        });
        // The place of the sixth letter as laid out, and where the
        // envelope draws it (a small square there, beside the text).
        app.begin_text_edit(a);
        let laid = Point::new(ab.x0 + ab.width() * 0.55, ab.center().y);
        let want = app.text_hit_char(laid).expect("a letter");
        app.finish_text();
        assert!(want > 2 && want < 8, "{want}");
        let mut square = BezPath::new();
        square.move_to(laid + Vec2::new(-0.5, -0.5));
        square.line_to(laid + Vec2::new(0.5, -0.5));
        square.line_to(laid + Vec2::new(0.5, 0.5));
        square.close_path();
        let mut gs = app.doc().find_shape(g).expect("group").clone();
        let ShapeKind::Group { children } = &mut gs.kind else {
            panic!("a group");
        };
        let mark = tracedraw_core::ShapeId(u64::MAX - 1);
        children.insert(
            1,
            tracedraw_core::Shape::new(
                mark,
                ShapeKind::Path {
                    path: square,
                    closed: true,
                },
            ),
        );
        let drawn = tracedraw_core::live::evaluate(&gs).main;
        let ShapeKind::Group { children } = &drawn.kind else {
            panic!("a group");
        };
        let mut m = children
            .iter()
            .find(|c| c.id == mark)
            .expect("square")
            .clone();
        m.transform_by(drawn.transform);
        let p = m.page_path().bounding_box().center();
        assert!(
            (p.y - laid.y).abs() > ab.height() * 0.3,
            "the envelope moves it"
        );
        assert_eq!(app.text_inside_at(g, p), Some((a, true)));
        // A Text tool click there.
        assert!(app.edit_text_inside(g, p));
        let te = app.text_edit.as_ref().expect("editing");
        assert_eq!(te.shape, a);
        assert!(
            te.caret.abs_diff(want) <= 1,
            "caret {} wanted {want}",
            te.caret
        );
    }

    fn texts(app: &App) -> Vec<String> {
        app.page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans_text(spans)),
                _ => None,
            })
            .collect()
    }

    /// A text begun in Hebrew runs from right to left (discussion
    /// #2122): typed after a click, it aligns to the right, so it grows
    /// to the left of the click instead of pushing its words to the
    /// right; a frame's Hebrew starts at its right edge. A text begun in
    /// Latin letters stays left aligned, and so does Hebrew typed into a
    /// text that already holds letters.
    #[test]
    fn a_text_begun_in_hebrew_runs_from_the_right() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let align_of = |app: &App| match app
            .text_edit
            .as_ref()
            .and_then(|te| app.doc().find_shape(te.shape).map(|s| s.kind.clone()))
        {
            Some(ShapeKind::Text { align, .. }) => align,
            other => panic!("{other:?}"),
        };
        assert_eq!(app.text_align, tracedraw_core::TextAlign::Left);
        // A digit and a space first: the first letter decides.
        app.start_text(Point::new(100.0, 10.0), None);
        app.text_insert("1 ");
        app.text_insert("\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
        assert_eq!(align_of(&app), tracedraw_core::TextAlign::Left);
        app.finish_text();
        app.start_text(Point::new(100.0, 30.0), None);
        app.text_insert("\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
        assert_eq!(align_of(&app), tracedraw_core::TextAlign::Right);
        assert_eq!(app.text_align, tracedraw_core::TextAlign::Right);
        // The next word goes on to the left of the click.
        app.text_insert(" \u{5E2}\u{5D5}\u{5DC}\u{5DD}");
        let id = app.text_edit.as_ref().expect("editing").shape;
        if let Some((layout, to_page)) = app.text_layout_of(id) {
            if layout.glyphs > 0 {
                let b = to_page * layout.path.clone();
                let b = tracedraw_core::geometry::Shape::bounding_box(&b);
                assert!(b.x1 <= 100.0 + 1.0 && b.x0 < 99.0, "{b:?}");
            }
        }
        app.finish_text();
        // Latin first: left aligned as before.
        app.start_text(Point::new(10.0, 50.0), None);
        app.text_insert("Shalom ");
        app.text_insert("\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
        assert_eq!(align_of(&app), tracedraw_core::TextAlign::Left);
        app.finish_text();
        // Paragraph text: right aligned too.
        app.start_text(
            Point::new(10.0, 100.0),
            Some(tracedraw_core::geometry::Size::new(80.0, 40.0)),
        );
        app.text_insert("\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
        assert_eq!(align_of(&app), tracedraw_core::TextAlign::Right);
    }

    /// A text typed after a click with the Text tool is one step: Undo
    /// takes the whole text back, never leaving an empty text object
    /// behind, and Redo brings it back whole (#1481).
    #[test]
    fn undoing_a_new_text_leaves_no_empty_text() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        for c in ["H", "e", "l", "l", "o"] {
            app.text_insert(c);
        }
        app.finish_text();
        assert_eq!(texts(&app), vec!["Hello".to_string()]);
        assert_eq!(app.engine.history_labels().0, vec!["Create Object"]);
        app.undo();
        assert!(texts(&app).is_empty(), "{:?}", texts(&app));
        app.redo();
        assert_eq!(texts(&app), vec!["Hello".to_string()]);
        // Undone while still being typed: the text goes too.
        app.undo();
        app.start_text(Point::new(10.0, 30.0), None);
        app.text_insert("Hi");
        app.undo();
        assert!(texts(&app).is_empty(), "{:?}", texts(&app));
        assert!(app.text_edit.is_none());
    }

    /// A size or font picked for a new text before its first character
    /// is part of making it: one Undo takes text and style back (#1481).
    #[test]
    fn a_style_given_before_typing_joins_the_new_text() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_size_pt = 72.0;
        app.apply_text_style();
        app.text_insert("Big");
        app.text_insert("ger");
        let id = *app.selection.first().expect("text selected");
        app.finish_text();
        assert_eq!(texts(&app), vec!["Bigger".to_string()]);
        assert_eq!(app.engine.history_labels().0, vec!["Create Object"]);
        app.undo();
        assert!(texts(&app).is_empty(), "{:?}", texts(&app));
        // Typing in it later is a step of its own.
        app.redo();
        app.begin_text_edit(id);
        app.text_insert("!");
        app.finish_text();
        assert_eq!(
            app.engine.history_labels().0,
            vec!["Create Object", "Edit Text"]
        );
        app.undo();
        assert_eq!(texts(&app), vec!["Bigger".to_string()]);
    }

    /// A text started and left with no characters leaves nothing: no
    /// object, no undo step, nothing for Undo or Redo to bring back,
    /// even with a style picked for it (#1481).
    #[test]
    fn a_new_text_left_empty_leaves_no_step() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_size_pt = 48.0;
        app.apply_text_style();
        app.text_insert("x");
        app.text_delete_backward();
        app.finish_text();
        assert!(texts(&app).is_empty());
        assert!(app.engine.history_labels().0.is_empty());
        app.start_text(Point::new(10.0, 10.0), None);
        app.finish_text();
        assert!(texts(&app).is_empty());
        assert!(app.engine.history_labels().0.is_empty());
        app.redo();
        app.undo();
        assert!(texts(&app).is_empty());
    }

    /// A paragraph text frame left empty stays, as a frame to type or
    /// flow into later, in the one step that made it; only an artistic
    /// text left empty goes (#1822).
    #[test]
    fn an_empty_text_frame_stays() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let size = tracedraw_core::geometry::Size::new(40.0, 60.0);
        app.start_text(Point::new(10.0, 10.0), Some(size));
        app.finish_text();
        app.start_text(Point::new(60.0, 10.0), Some(size));
        app.finish_text();
        assert_eq!(texts(&app), vec![String::new(), String::new()]);
        assert_eq!(app.engine.history_labels().0.len(), 2);
        app.undo();
        assert_eq!(texts(&app), vec![String::new()]);
        // Esc on an empty artistic text still leaves nothing.
        app.start_text(Point::new(10.0, 100.0), None);
        app.finish_text();
        assert_eq!(texts(&app), vec![String::new()]);
    }

    /// A text emptied by deleting its characters goes; Undo gives it
    /// back with its characters, not as an empty object (#1481).
    #[test]
    fn a_text_emptied_comes_back_with_its_characters() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_insert("Hi");
        app.finish_text();
        let id = *app.selection.first().expect("text selected");
        app.begin_text_edit(id);
        app.text_delete_backward();
        app.text_delete_backward();
        app.finish_text();
        assert!(texts(&app).is_empty());
        app.undo();
        assert_eq!(texts(&app), vec!["Hi".to_string()]);
    }

    /// Alt codes as the Glyphs docker shows them: a leading zero reads
    /// code page 1252, else the Unicode number (#447).
    #[test]
    fn alt_codes_name_characters() {
        assert_eq!(alt_code_char("0169"), Some('©'));
        assert_eq!(alt_code_char("0128"), Some('€'));
        assert_eq!(alt_code_char("8364"), Some('€'));
        assert_eq!(alt_code_char("65"), Some('A'));
        // A place the page leaves empty: the control character of that
        // number, which older fonts with a script at Latin places draw.
        assert_eq!(alt_code_char("0129"), Some('\u{81}'));
        assert_eq!(alt_code_char("7"), None, "a control character");
        assert_eq!(alt_code_char(""), None);
    }

    fn fonts_available() -> bool {
        !tracedraw_text::fonts().families().is_empty()
    }

    #[test]
    fn a_scaled_text_shows_and_takes_its_size_as_seen() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.text_size_pt = 24.0;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_insert("Size");
        app.finish_text();
        let id = *app.selection.first().expect("text selected");
        let sizes = |app: &App| match app.doc().find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text { spans, .. }) => {
                spans.iter().map(|s| s.size_pt).collect::<Vec<_>>()
            }
            other => panic!("not a text: {other:?}"),
        };
        // Twice as large with the Pick tool: the bar reads 48 pt.
        app.transform_selection(Affine::scale(2.0));
        app.sync_text_defaults_from(id);
        assert!(
            (app.text_size_pt - 48.0).abs() < 1e-9,
            "{}",
            app.text_size_pt
        );
        // 36 pt typed: it shows 36 pt (18 pt before its scale).
        app.text_size_pt = 36.0;
        app.apply_text_style();
        assert!(sizes(&app).iter().all(|s| (s - 18.0).abs() < 1e-9));
        app.sync_text_defaults_from(id);
        assert!((app.text_size_pt - 36.0).abs() < 1e-9);
        // Another field changed: the size stays as it is, with no drift.
        app.text_bold = !app.text_bold;
        app.apply_text_style();
        assert!(sizes(&app).iter().all(|s| (s - 18.0).abs() < 1e-12));
        // Stretched sideways only: the size follows the height.
        app.transform_selection(Affine::scale_non_uniform(3.0, 1.0));
        app.sync_text_defaults_from(id);
        assert!((app.text_size_pt - 36.0).abs() < 1e-9);
    }

    /// A new font for several text objects of different sizes, weights
    /// and fonts changes only their font: each keeps its own size and
    /// weight (#1304). A size picked from the list goes to all of them.
    #[test]
    fn a_font_for_several_texts_keeps_each_ones_size() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let mut ids = Vec::new();
        for (x, size, bold, font) in [(10.0, 11.0, false, "Calibri"), (60.0, 9.0, true, "Arial")] {
            app.text_size_pt = size;
            app.text_default_bold = bold;
            app.text_font = font.into();
            app.start_text(Point::new(x, 10.0), None);
            app.text_insert("Text");
            app.finish_text();
            ids.push(*app.selection.first().expect("text selected"));
        }
        let looks = |app: &App| -> Vec<(String, f64, bool)> {
            ids.iter()
                .flat_map(|id| match app.doc().find_shape(*id).map(|s| &s.kind) {
                    Some(ShapeKind::Text { spans, .. }) => spans
                        .iter()
                        .map(|s| (s.font_family.clone(), s.size_pt, s.bold))
                        .collect::<Vec<_>>(),
                    other => panic!("not a text: {other:?}"),
                })
                .collect()
        };
        app.select(ids.clone());
        // The bar reads the first text (Calibri, 11 pt), as the property
        // bar does every frame, then a font is picked.
        app.sync_text_defaults_from(ids[0]);
        app.text_font = "Times New Roman".into();
        app.apply_text_style();
        let after = looks(&app);
        assert!(
            after.iter().all(|(f, _, _)| f == "Times New Roman"),
            "{after:?}"
        );
        assert!(
            after
                .iter()
                .any(|(_, s, b)| (*s - 11.0).abs() < 1e-9 && !*b),
            "{after:?}"
        );
        assert!(
            after.iter().any(|(_, s, b)| (*s - 9.0).abs() < 1e-9 && *b),
            "{after:?}"
        );
        // The font the bar shows (the first text's) picked again from the
        // list goes to all, also to the one with another font.
        app.select(vec![ids[1]]);
        app.sync_text_defaults_from(ids[1]);
        app.text_font = "Arial".into();
        app.apply_text_style();
        app.select(ids.clone());
        app.sync_text_defaults_from(ids[0]);
        if let Some(t) = app.text_shown.as_mut() {
            t.font = None;
        }
        app.apply_text_style();
        assert!(looks(&app).iter().all(|(f, _, _)| f == "Times New Roman"));
        // A size changed: every text takes it, the font stays.
        app.sync_text_defaults_from(ids[0]);
        app.text_size_pt = 14.0;
        app.apply_text_style();
        let after = looks(&app);
        assert!(
            after
                .iter()
                .all(|(f, s, _)| f == "Times New Roman" && (*s - 14.0).abs() < 1e-9),
            "{after:?}"
        );
    }

    /// Letters typed in a font with another script at the places of
    /// Latin ones (a symbol font, older Tamil fonts) are not changed by
    /// Autocorrect: a capital or a curly quote would be another letter
    /// there (#1358). Other fonts are corrected as before.
    #[test]
    fn autocorrect_leaves_fonts_with_a_script_at_latin_places_alone() {
        for (font, kept) in [("Symbol", true), ("Selawik", false)] {
            let mut app = App::headless();
            app.text_font = font.into();
            app.start_text(Point::new(0.0, 0.0), None);
            for c in "kd'f kd ".chars() {
                app.text_insert(&c.to_string());
            }
            assert_eq!(
                app.edit_text() == "kd'f kd ",
                kept,
                "{font}: {}",
                app.edit_text()
            );
        }
    }

    /// Options > Text > Autocorrect > Automatically create hyperlinks: a
    /// web address typed and finished with a space links the text,
    /// keeping a link it already has; off, nothing is linked.
    #[test]
    fn a_typed_web_address_links_the_text() {
        let mut app = App::headless();
        app.start_text(Point::new(10.0, 10.0), None);
        for c in "see www.tracedraw.org ".chars() {
            app.text_insert(&c.to_string());
        }
        let id = app.text_edit.as_ref().map(|t| t.shape).expect("editing");
        assert_eq!(app.doc().find_shape(id).and_then(|s| s.link.clone()), None);
        app.settings.autocorrect.auto_hyperlinks = true;
        for c in "or www.tracedraw.org ".chars() {
            app.text_insert(&c.to_string());
        }
        assert_eq!(
            app.doc()
                .find_shape(id)
                .and_then(|s| s.link.clone())
                .as_deref(),
            Some("http://www.tracedraw.org")
        );
        assert!(app.edit_text().ends_with("www.tracedraw.org "));
        for c in "https://example.com ".chars() {
            app.text_insert(&c.to_string());
        }
        assert_eq!(
            app.doc()
                .find_shape(id)
                .and_then(|s| s.link.clone())
                .as_deref(),
            Some("http://www.tracedraw.org"),
            "a link the text has stays"
        );
    }

    #[test]
    fn typing_moves_the_caret_and_edits_at_it() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_insert("Hello world");
        assert_eq!(app.edit_text(), "Hello world");
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(11));
        // Shift+Left five times selects "world"; typing replaces it.
        for _ in 0..5 {
            app.text_move(CaretMove::Left, true);
        }
        assert_eq!(app.text_selected(), "world");
        app.text_insert("there");
        assert_eq!(app.edit_text(), "Hello there");
        // Home, then Delete removes the first character; End, Backspace the last.
        app.text_move(CaretMove::LineStart, false);
        app.text_delete_forward();
        app.text_move(CaretMove::LineEnd, false);
        app.text_delete_backward();
        assert_eq!(app.edit_text(), "ello ther");
        // Word moves.
        app.text_move(CaretMove::WordLeft, false);
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(5));
        app.text_move(CaretMove::WordLeft, false);
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(0));
        app.text_move(CaretMove::WordRight, false);
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(5));
        // Typing at the caret inserts in the middle.
        app.text_insert("X");
        assert_eq!(app.edit_text(), "ello Xther");
        // One undo step undoes the whole typing session; a new text's
        // typing is part of making it (#1481).
        app.finish_text();
        assert_eq!(app.engine.undo_label(), Some("Create Object"));
    }

    /// Editing a second text keeps the edit of the first: each text's
    /// typing is a step of its own (#373).
    #[test]
    fn editing_a_second_text_keeps_the_edit_of_the_first() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(10.0, 10.0), None);
        app.text_insert("First");
        let first = app.text_edit.as_ref().map(|t| t.shape).expect("first");
        app.finish_text();
        app.start_text(Point::new(10.0, 60.0), None);
        app.text_insert("Second");
        let second = app.text_edit.as_ref().map(|t| t.shape).expect("second");
        app.finish_text();
        let text_of = |app: &App, id| match app.doc().find_shape(id).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans_text(&spans),
            other => panic!("{other:?}"),
        };
        // Edit the first, finish, then edit the second.
        app.begin_text_edit(first);
        app.text_insert(" edited");
        app.text_insert("!");
        app.finish_text();
        assert_eq!(text_of(&app, first), "First edited!");
        app.begin_text_edit(second);
        app.text_insert(" edited");
        assert_eq!(text_of(&app, first), "First edited!");
        assert_eq!(text_of(&app, second), "Second edited");
        // Straight from one text to the other, without finishing first.
        app.text_insert("?");
        app.begin_text_edit(first);
        app.text_insert("#");
        assert_eq!(text_of(&app, second), "Second edited?");
        assert_eq!(text_of(&app, first), "First edited!#");
        app.finish_text();
        // Undo takes back one text's typing at a time.
        app.undo();
        assert_eq!(text_of(&app, first), "First edited!");
        assert_eq!(text_of(&app, second), "Second edited?");
        app.undo();
        assert_eq!(text_of(&app, second), "Second");
        assert_eq!(text_of(&app, first), "First edited!");
        app.undo();
        assert_eq!(text_of(&app, first), "First");
    }

    #[test]
    fn selection_formatting_splits_spans() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(0.0, 0.0), None);
        app.text_insert("abcdef");
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, true);
        app.text_move(CaretMove::Right, true);
        assert_eq!(app.text_selected(), "bc");
        app.text_apply_style(|s| s.bold = true);
        let spans = app.edit_spans().unwrap();
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].text, "bc");
        assert!(spans[1].bold && !spans[0].bold && !spans[2].bold);
        // Deleting the bold run merges the plain neighbours back.
        app.text_delete_backward();
        let spans = app.edit_spans().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "adef");
        // Select all and the double-click word selection.
        app.text_select_all();
        assert_eq!(app.text_selected(), "adef");
        app.text_select_word_at(2);
        assert_eq!(app.text_selected(), "adef");
    }

    /// Text "abcdef" with "cd" selected, typed in one step.
    fn text_with_cd_selected() -> App {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(0.0, 0.0), None);
        app.text_insert("abcdef");
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, true);
        app.text_move(CaretMove::Right, true);
        assert_eq!(app.text_selected(), "cd");
        app
    }

    fn edited_shape(app: &App) -> tracedraw_core::Shape {
        let id = app.text_edit.as_ref().map(|t| t.shape).expect("editing");
        app.doc().find_shape(id).cloned().expect("text")
    }

    /// The Properties docker shows the selected characters' own fill and
    /// outline (the object's where they have none) and its edits go to
    /// them alone (#304).
    #[test]
    fn the_selected_characters_show_their_own_fill_and_outline() {
        let mut app = text_with_cd_selected();
        let object_fill = edited_shape(&app).fill.clone();
        // Unstyled characters show the object's.
        assert_eq!(app.text_selection_fill(), Some(object_fill.clone()));
        assert_eq!(
            app.text_selection_stroke(),
            Some(edited_shape(&app).stroke.clone())
        );
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        assert!(app.text_apply_fill(red.clone()));
        let stroke = Stroke::new(Color::rgb8(0, 0, 200), 0.5);
        assert!(app.text_apply_outline(Some(stroke.clone())));
        // Selected again later: their own fill and outline show.
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, true);
        assert_eq!(app.text_selected(), "c");
        assert_eq!(app.text_selection_fill(), Some(red.clone()));
        assert_eq!(app.text_selection_stroke(), Some(Some(stroke.clone())));
        assert_eq!(
            app.text_selection_span().map(|sp| sp.text),
            Some("cd".to_string())
        );
        // The object itself kept its fill.
        assert_eq!(edited_shape(&app).fill, object_fill);
        // No outline on the characters: shows as none, kept as width 0.
        assert!(app.text_apply_outline(None));
        assert_eq!(app.text_selection_stroke(), Some(None));
        // Without a selection there is nothing to show.
        app.text_move(CaretMove::LineEnd, false);
        assert_eq!(app.text_selection_fill(), None);
        assert_eq!(app.text_selection_span(), None);
    }

    /// The status bar shows the colour of characters that have their own
    /// (#5317): the selected ones while editing, and a whole text whose
    /// characters were all coloured once it is picked.
    #[test]
    fn the_status_bar_shows_the_characters_own_colour() {
        let mut app = text_with_cd_selected();
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        assert!(app.text_apply_fill(red.clone()));
        assert_eq!(app.status_paint().map(|p| p.0), Some(red.clone()));
        // All characters coloured, the text picked as an object.
        app.text_select_all();
        let green = Fill::Solid(Color::rgb8(0, 160, 0));
        let stroke = Stroke::new(Color::rgb8(0, 0, 200), 0.5);
        assert!(app.text_apply_fill(green.clone()));
        assert!(app.text_apply_outline(Some(stroke.clone())));
        let id = edited_shape(&app).id;
        app.finish_text();
        app.select(vec![id]);
        assert_ne!(app.doc().find_shape(id).map(|s| s.fill.clone()), Some(green.clone()));
        assert_eq!(app.status_paint(), Some((green, Some(stroke))));
        // Characters of different colours: the object's own shows.
        let mut app = text_with_cd_selected();
        assert!(app.text_apply_fill(red));
        let object_fill = edited_shape(&app).fill.clone();
        let id = edited_shape(&app).id;
        app.finish_text();
        app.select(vec![id]);
        assert_eq!(app.status_paint().map(|p| p.0), Some(object_fill));
    }

    #[test]
    fn an_outline_width_picked_with_characters_selected_keeps_their_colour() {
        let mut app = text_with_cd_selected();
        let blue = Color::rgb8(0, 0, 255);
        app.apply_outline_color(Some(blue));
        assert!(app.text_apply_outline_width(0.5));
        let spans = app.edit_spans().expect("spans");
        let outline = spans[1].outline.clone().expect("outline");
        assert!((outline.width - 0.5).abs() < 1e-6, "{:?}", outline);
        assert_eq!(outline.color, blue);
        assert!(spans[0].outline.is_none() && spans[2].outline.is_none());
        assert_eq!(app.engine.undo_label(), Some("Character Outline"));
        // Width zero takes the outline off the selected characters.
        assert!(app.text_apply_outline_width(0.0));
        let spans = app.edit_spans().expect("spans");
        assert_eq!(spans[1].outline.as_ref().map(|o| o.width), Some(0.0));
    }

    #[test]
    fn apply_outline_width_routes_to_text_selection_when_active() {
        let mut app = text_with_cd_selected();
        assert!(app.text_selection_active());
        let blue = Color::rgb8(0, 0, 255);
        app.apply_outline_color(Some(blue));
        app.apply_outline_width(0.75);
        let spans = app.edit_spans().expect("spans");
        let outline = spans[1].outline.clone().expect("outline");
        assert!((outline.width - 0.75).abs() < 1e-6, "{:?}", outline);
        assert_eq!(outline.color, blue);
        assert!(spans[0].outline.is_none() && spans[2].outline.is_none());
        assert_eq!(app.engine.undo_label(), Some("Character Outline"));
        app.apply_outline_width(0.0);
        let spans = app.edit_spans().expect("spans");
        assert_eq!(spans[1].outline.as_ref().map(|o| o.width), Some(0.0));
    }

    #[test]
    fn a_colour_picked_with_characters_selected_colours_only_them() {
        let mut app = text_with_cd_selected();
        let object_fill = edited_shape(&app).fill.clone();
        let red = Color::rgb8(255, 0, 0);
        // A palette swatch (left click): the fill of "cd" only.
        app.apply_fill(Fill::Solid(red));
        let spans = app.edit_spans().expect("spans");
        let texts: Vec<&str> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["ab", "cd", "ef"]);
        assert_eq!(spans[1].fill, Some(Fill::Solid(red)));
        assert!(spans[0].fill.is_none() && spans[2].fill.is_none());
        assert_eq!(edited_shape(&app).fill, object_fill);
        // Its own step, not merged into the typing, and the colour is in
        // the document palette.
        assert_eq!(app.engine.undo_label(), Some("Character Fill"));
        assert!(app.doc().palette.contains(&red));
        // A right click: the outline of "cd" only, from the default pen.
        let blue = Color::rgb8(0, 0, 255);
        app.apply_outline_color(Some(blue));
        let spans = app.edit_spans().expect("spans");
        let o = spans[1].outline.clone().expect("outline");
        assert_eq!(o.color, blue);
        assert!(o.width > 0.0);
        assert!(spans[0].outline.is_none() && spans[2].outline.is_none());
        assert_eq!(app.engine.undo_label(), Some("Character Outline"));
        // The no-colour swatch takes the outline off them.
        app.apply_outline_color(None);
        let spans = app.edit_spans().expect("spans");
        assert!(spans[1].outline.as_ref().is_some_and(|o| o.width <= 0.0));
        // Each colour is one undo step; undoing them leaves the typing,
        // part of making the text (#1481).
        for _ in 0..3 {
            let _ = app.engine.undo();
        }
        assert_eq!(app.engine.undo_label(), Some("Create Object"));
        let spans = app.edit_spans().expect("spans");
        assert!(spans
            .iter()
            .all(|s| s.fill.is_none() && s.outline.is_none()));
        assert_eq!(spans_text(&spans), "abcdef");
    }

    #[test]
    fn without_a_character_selection_the_colour_goes_to_the_object() {
        let mut app = text_with_cd_selected();
        app.text_move(CaretMove::LineEnd, false);
        let red = Color::rgb8(255, 0, 0);
        app.apply_fill(Fill::Solid(red));
        assert_eq!(edited_shape(&app).fill, Fill::Solid(red));
        let spans = app.edit_spans().expect("spans");
        assert!(spans.iter().all(|s| s.fill.is_none()));
    }

    #[test]
    fn the_bar_changes_only_what_it_changed_on_the_selection() {
        let mut app = text_with_cd_selected();
        // "d" in another font first.
        app.text_move(CaretMove::LineStart, false);
        for _ in 0..3 {
            app.text_move(CaretMove::Right, false);
        }
        app.text_move(CaretMove::Right, true);
        assert_eq!(app.text_selected(), "d");
        app.text_apply_style(|s| s.font_family = "Other".into());
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, false);
        app.text_move(CaretMove::Right, true);
        app.text_move(CaretMove::Right, true);
        let id = app.text_edit.as_ref().map(|t| t.shape).expect("editing");
        app.sync_text_defaults_from(id);
        // A new size keeps both fonts; it reaches the selection only.
        app.text_size_pt = 40.0;
        app.apply_text_style();
        let spans = app.edit_spans().expect("spans");
        let by_text = |t: &str| spans.iter().find(|s| s.text == t).cloned().expect(t);
        assert!((by_text("c").size_pt - 40.0).abs() < 1e-9, "{spans:?}");
        assert!((by_text("d").size_pt - 40.0).abs() < 1e-9);
        assert_eq!(by_text("d").font_family, "Other");
        assert_ne!(by_text("c").font_family, "Other");
        assert!((by_text("ab").size_pt - 40.0).abs() > 1e-9);
        assert!((by_text("ef").size_pt - 40.0).abs() > 1e-9);
    }

    /// The column order of vertical text (#1986): set for the selection
    /// in one undo step, only where it changes, and kept by a text set
    /// back in lines.
    #[test]
    fn vertical_columns_are_set_in_one_undo_step() {
        use tracedraw_core::VerticalColumns as C;
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("\u{65E5}\u{672C}", "Selawik", 24.0)],
                origin: Point::new(50.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a layer");
        app.select(vec![id]);
        assert_eq!(app.vertical_columns(), None, "not vertical");
        app.set_vertical_text(true);
        assert_eq!(app.vertical_columns(), Some(C::RightToLeft));
        let depth = app.engine.history_labels().0.len();
        app.set_vertical_columns(C::LeftToRight);
        assert_eq!(app.vertical_columns(), Some(C::LeftToRight));
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        app.set_vertical_columns(C::LeftToRight);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1, "no change");
        app.undo();
        assert_eq!(app.vertical_columns(), Some(C::RightToLeft));
        app.redo();
        app.set_vertical_text(false);
        assert_eq!(app.vertical_columns(), None);
        app.set_vertical_text(true);
        assert_eq!(app.vertical_columns(), Some(C::LeftToRight));
    }

    /// A text in a moved group (#4015, #4037): the caret sits on its
    /// letters where the group shows them, and a click on a letter puts
    /// the caret there.
    #[test]
    fn a_text_in_a_moved_group_takes_the_caret_on_its_letters() {
        use tracedraw_core::geometry::{Shape as _, Vec2};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("abcdef", "Selawik", 24.0)],
                origin: Point::new(50.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a layer");
        let other = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a layer");
        app.select(vec![id, other]);
        app.group_selection();
        app.nudge(Vec2::new(200.0, 150.0));
        app.begin_text_edit(id);
        let Some((layout, to_page)) = app.text_layout_of(id) else {
            panic!("a layout");
        };
        if layout.glyphs == 0 {
            return;
        }
        let ink = to_page.transform_rect_bbox(layout.path.bounding_box());
        let shown = app
            .doc()
            .shape_on_page(id)
            .expect("on the page")
            .page_path()
            .bounding_box();
        assert!(
            (ink.center() - shown.center()).hypot() < 20.0,
            "{ink:?} {shown:?}"
        );
        // The caret after "abc" by a click between the third and fourth
        // letters, as they show.
        let line = &layout.lines[0];
        let x = (line.ends[2] + line.starts[3]) / 2.0;
        let y = (layout.path.bounding_box().y0 + layout.path.bounding_box().y1) / 2.0;
        let click = to_page * Point::new(x, y);
        assert!(shown.inflate(2.0, 2.0).contains(click), "{click:?} {shown:?}");
        assert_eq!(app.text_hit_char(click), Some(3));
        let (top, _, _) = app.text_caret_geometry().expect("caret");
        assert!(shown.inflate(30.0, 30.0).contains(top), "{top:?} {shown:?}");
    }

    /// Vertical text (#257): the caret is a bar across the column, the
    /// selection a box down it, and a click down the column finds the
    /// character there; Text > Vertical Text switches the selected text
    /// in one undo step; the command is offered for CJK languages and
    /// for text in those scripts.
    #[test]
    fn vertical_text_has_carets_across_its_columns_and_a_switch() {
        assert!(vertical_text_language("ja") && vertical_text_language("zh-TW"));
        assert!(!vertical_text_language("en") && !vertical_text_language("pt-BR"));
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("abcd", "Selawik", 24.0)],
                origin: Point::new(50.0, 100.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a layer");
        app.select(vec![id]);
        assert!(
            !app.vertical_text_offered(),
            "Latin text, English interface"
        );
        assert!(!app.vertical_text_on());
        let depth = app.engine.history_labels().0.len();
        app.set_vertical_text(true);
        assert!(app.vertical_text_on());
        assert!(
            app.vertical_text_offered(),
            "once vertical, the switch stays offered"
        );
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let Some((layout, to_page)) = app.text_layout_of(id) else {
            panic!("a layout");
        };
        if layout.glyphs == 0 {
            return;
        }
        assert!(layout.vertical);
        // The caret after "ab": a horizontal bar, below the origin, to
        // the right of the column's axis (x = 50) by the letters' height.
        let (top, bottom, quads) = caret_geometry(&layout, &to_page, 2, (1, 3)).expect("caret");
        assert!((top.y - bottom.y).abs() < 1e-6, "{top:?} {bottom:?}");
        assert!(top.y < 100.0, "{top:?}");
        assert!(
            top.x > 50.0 && bottom.x <= 50.0 + 1e-6,
            "{top:?} {bottom:?}"
        );
        // The selection "bc": one box down the column, as deep as the
        // two letters' advances and as wide as the line's height.
        assert_eq!(quads.len(), 1);
        let q = quads[0];
        let (w, h) = (
            q.iter().map(|p| p.x).fold(f64::MIN, f64::max)
                - q.iter().map(|p| p.x).fold(f64::MAX, f64::min),
            q.iter().map(|p| p.y).fold(f64::MIN, f64::max)
                - q.iter().map(|p| p.y).fold(f64::MAX, f64::min),
        );
        let line = &layout.lines[0];
        assert!((h - (line.edges[3] - line.edges[1])).abs() < 1e-6, "{q:?}");
        assert!((w - (line.ascent + line.descent)).abs() < 1e-6, "{q:?}");
        // A point down the column, just past the second letter, hits the
        // caret place before the third.
        let edges = &layout.lines[0].edges;
        let down = to_page * Point::new(edges[2] * 0.75 + edges[3] * 0.25, 0.0);
        let local = to_page.inverse() * down;
        assert_eq!(layout.hit_char(local), Some(2));
        // Back to lines.
        app.set_vertical_text(false);
        assert!(!app.vertical_text_on());
        // Text in a CJK script offers the switch whatever the language.
        let cjk = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("\u{65E5}\u{672C}", "Selawik", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a layer");
        app.select(vec![cjk]);
        assert!(app.vertical_text_offered());
    }

    #[test]
    fn caret_geometry_and_hits_follow_the_layout() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.start_text(Point::new(20.0, 30.0), None);
        app.text_insert("ab\ncd");
        let (top, bottom, quads) = app.text_caret_geometry().unwrap();
        assert!(top.y > bottom.y);
        assert!(quads.is_empty());
        // The caret after "cd" is on the second line, below the origin.
        assert!(top.y < 30.0);
        // Up moves to the first line keeping the x; Down comes back.
        app.text_move(CaretMove::Up, false);
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(2));
        app.text_move(CaretMove::Down, false);
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(5));
        // Clicking left of the first character puts the caret at 0.
        let hit = app.text_hit_char(Point::new(19.0, 30.5));
        assert_eq!(hit, Some(0));
        // A selection across both lines gives two quads.
        app.text_select_all();
        let (_, _, quads) = app.text_caret_geometry().unwrap();
        assert_eq!(quads.len(), 2);
    }

    /// The fill each character of the edited text shows (`None`: the
    /// object's).
    fn char_fills(app: &App) -> Vec<(char, Option<Fill>)> {
        let ShapeKind::Text { spans, .. } = edited_shape(app).kind else {
            panic!("text");
        };
        spans
            .iter()
            .flat_map(|sp| sp.text.chars().map(|c| (c, sp.fill.clone())))
            .collect()
    }

    /// "abcdef" with "cd" red and "bcde" selected.
    fn text_with_red_cd_and_bcde_selected() -> App {
        let mut app = text_with_cd_selected();
        assert!(app.text_apply_fill(Fill::Solid(Color::rgb8(255, 0, 0))));
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, false);
        for _ in 0..4 {
            app.text_move(CaretMove::Right, true);
        }
        assert_eq!(app.text_selected(), "bcde");
        app
    }

    /// Characters of several colours copied while editing and pasted
    /// into the text keep their colours (#1378), whether the paste comes
    /// from the shortcut, the Edit menu or the context menu; the system
    /// clipboard gets their plain text.
    #[test]
    fn copied_characters_keep_their_colours_when_pasted() {
        let red = Some(Fill::Solid(Color::rgb8(255, 0, 0)));
        let mut app = text_with_red_cd_and_bcde_selected();
        // Edit > Copy while editing copies the characters, not the
        // object (#1377).
        app.copy_with_system();
        assert!(app.clipboard.is_none(), "no object copied");
        assert_eq!(
            app.text_clip.as_ref().map(|c| c.plain.as_str()),
            Some("bcde")
        );
        app.text_move(CaretMove::TextEnd, false);
        // Ctrl+V: the paste event holds the system clipboard's text.
        app.paste_with_event_text(Some("bcde".into()));
        assert_eq!(app.edit_text(), "abcdefbcde");
        let fills = char_fills(&app);
        let pasted: Vec<_> = fills.iter().skip(6).cloned().collect();
        assert_eq!(
            pasted,
            vec![
                ('b', None),
                ('c', red.clone()),
                ('d', red.clone()),
                ('e', None)
            ]
        );
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(10));
        assert_eq!(app.engine.undo_label(), Some("Paste"));
        // The browser's Edit > Paste has no text to read: the characters
        // copied here.
        app.text_paste_text(None);
        assert_eq!(app.edit_text(), "abcdefbcdebcde");
        assert_eq!(char_fills(&app).get(12).cloned(), Some(('d', red)));
    }

    /// Text copied in another application is pasted as it is, in the
    /// style at the caret, with its line ends made the text's.
    #[test]
    fn text_from_elsewhere_is_pasted_plain() {
        let mut app = text_with_red_cd_and_bcde_selected();
        assert!(app.text_copy());
        app.text_move(CaretMove::TextEnd, false);
        app.paste_with_event_text(Some("x\r\ny".into()));
        assert_eq!(app.edit_text(), "abcdefx\ny");
        assert!(char_fills(&app).iter().skip(6).all(|(_, f)| f.is_none()));
    }

    /// Cut takes the selected characters out as one step and keeps them
    /// for a paste with their colours; the menu's Cut does the same.
    #[test]
    fn cut_characters_go_and_come_back_with_their_colours() {
        let mut app = text_with_red_cd_and_bcde_selected();
        app.cut();
        assert!(app.clipboard.is_none(), "no object cut");
        assert_eq!(app.edit_text(), "af");
        assert_eq!(app.engine.undo_label(), Some("Cut"));
        assert_eq!(app.text_edit.as_ref().map(|t| t.caret), Some(1));
        app.paste_with_event_text(Some("bcde".into()));
        assert_eq!(app.edit_text(), "abcdef");
        assert_eq!(
            char_fills(&app).get(2).cloned(),
            Some(('c', Some(Fill::Solid(Color::rgb8(255, 0, 0)))))
        );
    }

    /// Objects copied with Edit > Copy go on the system clipboard as SVG:
    /// pasted into a text being edited they give their text with its
    /// formatting, never the SVG markup (#1377). The same markup from
    /// elsewhere has its text outlined: nothing is typed.
    #[test]
    fn copied_objects_paste_their_text_not_their_markup() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let mut red = TextSpan::new("lo", "Arial", 24.0);
        red.fill = Some(Fill::Solid(Color::rgb8(255, 0, 0)));
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Hel", "Arial", 24.0), red.clone()],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let svg = app.selection_svg().expect("svg");
        // What Edit > Copy does, the system clipboard holding the SVG.
        app.copy();
        app.mark_system_clipboard(Some(&svg));
        app.start_text(Point::new(0.0, 80.0), None);
        app.text_insert("x");
        app.paste_with_event_text(Some(svg.clone()));
        assert_eq!(app.edit_text(), "xHello");
        assert_eq!(char_fills(&app).get(4).cloned(), Some(('l', red.fill)));
        // The same markup once something else was copied here.
        app.clipboard = None;
        app.text_paste_text(Some(svg));
        assert_eq!(app.edit_text(), "xHello");
        // Text that only looks like markup is text.
        app.text_paste_text(Some("<b>".into()));
        assert_eq!(app.edit_text(), "xHello<b>");
    }

    /// #5018, #5021: Ctrl+Up and Ctrl+Down take the caret to the start and
    /// the end of the whole text; with Shift they select up to there.
    #[test]
    fn ctrl_up_and_down_go_to_the_start_and_end_of_the_text() {
        let mut app = App::headless();
        app.start_text(Point::new(0.0, 80.0), None);
        app.text_insert("one two\nthree four\nfive");
        let ctx = crate::theme::ui_context();
        let press = |app: &mut App, key: egui::Key, shift: bool| {
            let modifiers = egui::Modifiers {
                shift,
                ..egui::Modifiers::COMMAND
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.text_keyboard(ui.ctx()));
            out.textures_delta.clear();
        };
        let len = app.edit_text().chars().count();
        let caret = |app: &App| app.text_edit.as_ref().map(|t| (t.caret, t.anchor));
        app.text_move(CaretMove::Left, false);
        app.text_move(CaretMove::Up, false);
        press(&mut app, egui::Key::ArrowUp, false);
        assert_eq!(caret(&app), Some((0, 0)));
        press(&mut app, egui::Key::ArrowDown, false);
        assert_eq!(caret(&app), Some((len, len)));
        app.text_move(CaretMove::WordLeft, false);
        let from = caret(&app).expect("editing").0;
        press(&mut app, egui::Key::ArrowUp, true);
        assert_eq!(caret(&app), Some((0, from)));
        assert_eq!(app.text_selected(), "one two\nthree four\n");
        app.text_move(CaretMove::Right, false);
        let from = caret(&app).expect("editing").0;
        press(&mut app, egui::Key::ArrowDown, true);
        assert_eq!(caret(&app), Some((len, from)));
    }

    /// Ctrl+C and Ctrl+V as the windowing layer gives them while editing:
    /// copy and paste events.
    #[test]
    fn copy_and_paste_events_keep_the_colours() {
        let mut app = text_with_red_cd_and_bcde_selected();
        let ctx = crate::theme::ui_context();
        let send = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.text_keyboard(ui.ctx()));
            out.textures_delta.clear();
        };
        send(&mut app, vec![egui::Event::Copy]);
        app.text_move(CaretMove::LineStart, false);
        send(&mut app, vec![egui::Event::Paste("bcde".into())]);
        assert_eq!(app.edit_text(), "bcdeabcdef");
        // #5526: Ctrl+V as a key press with no paste event pastes too,
        // once (the characters copied here, as no system clipboard
        // answers in a test).
        app.text_move(CaretMove::LineStart, false);
        send(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::V,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert_eq!(app.edit_text(), "bcdebcdeabcdef");
        assert_eq!(
            char_fills(&app).get(1).cloned(),
            Some(('c', Some(Fill::Solid(Color::rgb8(255, 0, 0)))))
        );
    }

    /// #6306: Shift+Delete cuts the selected characters off Windows too
    /// (the windowing layer gives it as a cut only there); it deleted
    /// them and nothing could be pasted. Ctrl+Insert copies.
    #[test]
    fn shift_delete_cuts_and_ctrl_insert_copies_everywhere() {
        let mut app = text_with_red_cd_and_bcde_selected();
        let ctx = crate::theme::ui_context();
        let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let send = |app: &mut App, events: Vec<egui::Event>| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            crate::interaction::clipboard_keys(&mut input, false);
            let mut out = ctx.run_ui(input, |ui| app.text_keyboard(ui.ctx()));
            out.textures_delta.clear();
        };
        send(&mut app, vec![key(egui::Key::Delete, egui::Modifiers::SHIFT)]);
        assert_eq!(app.edit_text(), "af", "cut");
        send(&mut app, vec![key(egui::Key::V, egui::Modifiers::COMMAND)]);
        assert_eq!(app.edit_text(), "abcdef", "the cut characters paste back");
        assert_eq!(
            char_fills(&app).get(2).cloned(),
            Some(('c', Some(Fill::Solid(Color::rgb8(255, 0, 0))))),
            "with their colour"
        );
        // Ctrl+Insert copies the selection; Delete alone still deletes.
        app.text_move(CaretMove::LineStart, false);
        app.text_move(CaretMove::Right, true);
        send(&mut app, vec![key(egui::Key::Insert, egui::Modifiers::COMMAND)]);
        send(&mut app, vec![key(egui::Key::Delete, egui::Modifiers::NONE)]);
        assert_eq!(app.edit_text(), "bcdef");
        send(&mut app, vec![key(egui::Key::V, egui::Modifiers::COMMAND)]);
        assert_eq!(app.edit_text(), "abcdef", "copied before");
        // On Windows the layer already turned them into requests.
        let mut raw = egui::RawInput {
            events: vec![key(egui::Key::Delete, egui::Modifiers::SHIFT)],
            ..Default::default()
        };
        crate::interaction::clipboard_keys(&mut raw, true);
        assert!(matches!(raw.events[0], egui::Event::Key { .. }));
    }

    /// Characters copied while editing and pasted with the Pick tool
    /// make a text of them with their colours (#1378); they replace the
    /// objects copied before, also where the clipboard cannot be read
    /// back (a browser's menu Paste).
    #[test]
    fn copied_characters_pasted_outside_a_text_keep_their_colours() {
        let red = Some(Fill::Solid(Color::rgb8(255, 0, 0)));
        let mut app = text_with_red_cd_and_bcde_selected();
        let first = edited_shape(&app);
        app.select(vec![first.id]);
        app.copy();
        assert!(app.clipboard.is_some());
        app.text_copy();
        assert!(app.clipboard.is_none(), "the characters are the last copy");
        app.finish_text();
        let spans_of_selection = |app: &App| -> (String, Vec<Option<Fill>>, Fill) {
            let s = app.selected_shapes().first().cloned().expect("pasted");
            let ShapeKind::Text { spans, .. } = &s.kind else {
                panic!("not a text");
            };
            (
                spans_text(spans),
                spans.iter().map(|sp| sp.fill.clone()).collect(),
                s.fill.clone(),
            )
        };
        app.paste_from(crate::clipboard::ClipboardContent {
            text: Some("bcde".into()),
            ..Default::default()
        });
        let (text, fills, fill) = spans_of_selection(&app);
        assert_eq!(text, "bcde");
        assert!(fills.contains(&red), "{fills:?}");
        assert_eq!(fill, first.fill);
        // Nothing to read: the characters copied here.
        app.paste_from(Default::default());
        let (text, fills, _) = spans_of_selection(&app);
        assert_eq!(text, "bcde");
        assert!(fills.contains(&red), "{fills:?}");
        // Other text on the clipboard: as it is.
        app.paste_from(crate::clipboard::ClipboardContent {
            text: Some("other".into()),
            ..Default::default()
        });
        let (text, fills, _) = spans_of_selection(&app);
        assert_eq!(text, "other");
        assert!(!fills.contains(&red), "{fills:?}");
    }

    /// #4636: the clipboard's text read off the window's thread goes in at
    /// the caret when it comes, and not into a text no longer edited.
    #[test]
    fn text_read_off_the_window_thread_goes_in_at_the_caret() {
        let mut app = App::headless();
        app.start_text(Point::new(0.0, 80.0), None);
        app.text_insert("a");
        let (go, wait) = std::sync::mpsc::channel::<()>();
        app.start_text_paste_read(move || {
            let _ = wait.recv();
            Some("bc".into())
        });
        assert!(app.clipboard_paste_busy());
        assert!(app.poll_text_paste_read(), "still reading");
        assert_eq!(app.edit_text(), "a");
        go.send(()).expect("reader");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.poll_text_paste_read() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        assert_eq!(app.edit_text(), "abc");
        assert!(!app.clipboard_paste_busy());
        // The text left before the read comes: nothing goes anywhere.
        app.start_text_paste_read(|| Some("zz".into()));
        app.finish_text();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.poll_text_paste_read() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        assert!(app.text_edit.is_none());
    }

    /// Characters copied from one text into another keep the colour they
    /// showed, also where it was their text's own.
    #[test]
    fn characters_keep_their_look_in_another_text() {
        let mut app = text_with_red_cd_and_bcde_selected();
        let green = Fill::Solid(Color::rgb8(0, 160, 0));
        let first = edited_shape(&app);
        assert!(app.text_copy());
        app.finish_text();
        app.start_text(Point::new(0.0, 80.0), None);
        app.text_insert("z");
        let id = app.text_edit.as_ref().map(|t| t.shape).expect("editing");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: green.clone(),
        });
        app.text_paste_text(Some("bcde".into()));
        assert_eq!(app.edit_text(), "zbcde");
        let fills = char_fills(&app);
        assert_eq!(fills.get(0).cloned(), Some(('z', None)));
        assert_eq!(fills.get(1).cloned(), Some(('b', Some(first.fill.clone()))));
        assert_eq!(
            fills.get(2).cloned(),
            Some(('c', Some(Fill::Solid(Color::rgb8(255, 0, 0)))))
        );
    }

    /// #3904: typing into a new text on the canvas keeps the already-rendered
    /// page texture untouched across keystrokes (zero full-page renders) while
    /// updating only the edited text overlay, and falls back to full-page
    /// rendering when another visible object lies over the text.
    #[test]
    fn typing_renders_text_overlay_without_rerendering_the_page() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let bg = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(5.0, 5.0, 180.0, 180.0),
                radius: 0.0,
                corners: None,
            })
            .expect("backdrop shape");
        app.run(Command::SetFill {
            shapes: vec![bg],
            fill: Fill::Solid(Color::rgb8(220, 230, 240)),
        });
        let ctx = crate::theme::ui_context();
        let draw_frame = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 700.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        app.zoom_to_page();
        draw_frame(&mut app);
        let page_renders_before = app.raster.borrow().render_count();
        assert!(page_renders_before >= 1);

        app.start_text(Point::new(30.0, 100.0), None);
        for ch in ["H", "e", "l", "l", "o"] {
            app.text_insert(ch);
            draw_frame(&mut app);
            assert_eq!(
                app.raster.borrow().render_count(),
                page_renders_before,
                "typing '{ch}' must not re-render the full page"
            );
        }
        let overlay_renders = app.text_edit_overlay.borrow().overlay_renders;
        assert!(overlay_renders >= 1, "the text overlay rendered");

        // Caret-only movement reuses the cached text overlay without rendering again.
        app.text_move(CaretMove::Left, false);
        draw_frame(&mut app);
        assert_eq!(
            app.text_edit_overlay.borrow().overlay_renders,
            overlay_renders
        );
        let text_id = app.text_edit.as_ref().expect("editing").shape;
        app.finish_text();

        // Placing a visible shape over the text disables the overlay fast path.
        let text_box = app.doc().find_shape(text_id).expect("text").bounds();
        app.new_shape(ShapeKind::Rect {
            rect: text_box.inflate(2.0, 2.0),
            radius: 0.0,
            corners: None,
        })
        .expect("cover");
        draw_frame(&mut app);
        app.begin_text_edit(text_id);
        app.text_insert("!");
        draw_frame(&mut app);
        assert!(
            app.text_edit_overlay.borrow().session.is_none(),
            "covered text falls back to full-page rendering"
        );
    }

    /// #6066: typing new lines in a paragraph frame that grows with its
    /// text (Options > Text > Frames grow with their text) keeps the
    /// overlay's background: the page is not drawn again for each line,
    /// the frame's height and origin changing as it grows.
    #[test]
    fn typing_lines_in_a_growing_frame_keeps_the_overlay() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        tracedraw_text::install();
        app.settings.autocorrect.enabled = false;
        app.settings.text_frames_grow = true;
        let bg = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(5.0, 5.0, 180.0, 180.0),
                radius: 0.0,
                corners: None,
            })
            .expect("backdrop shape");
        app.run(Command::SetFill {
            shapes: vec![bg],
            fill: Fill::Solid(Color::rgb8(220, 230, 240)),
        });
        let ctx = crate::theme::ui_context();
        app.zoom_to_page();
        overlay_frame(&ctx, &mut app);
        app.start_text(
            Point::new(30.0, 100.0),
            Some(tracedraw_core::geometry::Size::new(60.0, 8.0)),
        );
        app.text_insert("First");
        overlay_frame(&ctx, &mut app);
        let id = app.text_edit.as_ref().expect("editing").shape;
        let height = |app: &App| match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { frame: Some(f), .. } => f.height,
            _ => panic!("a frame"),
        };
        let renders = app.raster.borrow().render_count();
        let bg_rev = app
            .text_edit_overlay
            .borrow()
            .session
            .as_ref()
            .expect("overlay")
            .bg_revision;
        let h0 = height(&app);
        for line in ["\nSecond", "\nThird", "\nFourth", "\nFifth"] {
            app.text_insert(line);
            overlay_frame(&ctx, &mut app);
            let ov = app.text_edit_overlay.borrow();
            let sess = ov.session.as_ref().expect("overlay kept");
            assert_eq!(sess.bg_revision, bg_rev, "{line:?}");
        }
        assert!(height(&app) > h0 + 1.0, "the frame grew");
        assert_eq!(app.raster.borrow().render_count(), renders, "no page drawn again");
    }

    /// #6079: typing or erasing a letter in a long paragraph uploads only
    /// the part of the overlay that changed, and the texture, patched
    /// that way, holds the same pixels as a full render.
    #[test]
    fn typing_uploads_only_the_changed_part_of_the_overlay() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        tracedraw_text::install();
        app.settings.autocorrect.enabled = false;
        let ctx = crate::theme::ui_context();
        app.zoom_to_page();
        overlay_frame(&ctx, &mut app);
        app.start_text(
            Point::new(20.0, 200.0),
            Some(tracedraw_core::geometry::Size::new(150.0, 80.0)),
        );
        app.text_insert("Lines of words to fill the frame.\nA second line here.\nAnd a third one");
        let frame = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| crate::ui::root(app, ui)).textures_delta
        };
        frame(&mut app).clear();
        frame(&mut app).clear();
        let cached = |app: &App| {
            let ov = app.text_edit_overlay.borrow();
            let c = ov.cached.as_ref().expect("overlay");
            (c.texture.id(), std::sync::Arc::clone(&c.image))
        };
        let (id, first) = cached(&app);
        let mut mirror = (*first).clone();
        let [w, h] = mirror.size;
        let mut partial = 0;
        for step in 0..4 {
            if step < 2 {
                app.text_insert("x");
            } else {
                app.text_delete_backward();
            }
            let mut delta = frame(&mut app);
            for (tid, deltas) in &delta.set {
                if *tid != id {
                    continue;
                }
                for d in deltas {
                    let egui::ImageData::Color(img) = &d.image;
                    match d.pos {
                        None => mirror = (**img).clone(),
                        Some([x, y]) => {
                            partial += 1;
                            let [sw, sh] = img.size;
                            assert!(sw * sh < w * h / 4, "a small part: {sw}x{sh} of {w}x{h}");
                            for row in 0..sh {
                                let at = (y + row) * w + x;
                                mirror.pixels[at..at + sw].copy_from_slice(&img.pixels[row * sw..(row + 1) * sw]);
                            }
                        }
                    }
                }
            }
            delta.clear();
            let (now_id, now) = cached(&app);
            assert_eq!(now_id, id);
            assert_eq!(mirror.size, now.size);
            assert!(mirror.pixels == now.pixels, "step {step}: the patched texture matches the render");
        }
        assert!(partial >= 3, "typing and erasing sent parts, not whole images ({partial})");
        // Two letters typed, two erased: back to the first picture.
        assert!(mirror.pixels == first.pixels);
    }

    #[test]
    fn changed_box_bounds_every_changed_pixel() {
        let img = |px: &[(usize, usize)]| {
            let mut i = egui::ColorImage::new([8, 6], vec![egui::Color32::TRANSPARENT; 48]);
            for &(x, y) in px {
                i.pixels[y * 8 + x] = egui::Color32::RED;
            }
            i
        };
        let a = img(&[]);
        assert_eq!(changed_box(&a, &a), None);
        assert_eq!(changed_box(&a, &img(&[(3, 2)])), Some([3, 2, 4, 3]));
        assert_eq!(changed_box(&img(&[(1, 4)]), &img(&[(6, 1)])), Some([1, 1, 7, 5]));
        assert_eq!(changed_box(&a, &img(&[(0, 0), (7, 5)])), Some([0, 0, 8, 6]));
    }

    /// A window frame for the overlay tests.
    fn overlay_frame(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
    }

    /// A text typed on the page and finished, over a coloured backdrop.
    fn finished_text_over_backdrop(app: &mut App, ctx: &egui::Context) -> (ShapeId, ShapeId) {
        app.settings.autocorrect.enabled = false;
        let bg = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(5.0, 5.0, 180.0, 180.0),
                radius: 0.0,
                corners: None,
            })
            .expect("backdrop shape");
        app.run(Command::SetFill {
            shapes: vec![bg],
            fill: Fill::Solid(Color::rgb8(220, 230, 240)),
        });
        app.zoom_to_page();
        overlay_frame(ctx, app);
        app.start_text(Point::new(30.0, 100.0), None);
        app.text_insert("Hello");
        let text = app.text_edit.as_ref().expect("editing").shape;
        app.finish_text();
        overlay_frame(ctx, app);
        (bg, text)
    }

    /// #4156: a text inside a group (a button, a card) is typed in with
    /// the overlay too, placed where its group puts it; the page is not
    /// drawn again for each letter.
    #[test]
    fn grouped_text_is_typed_with_the_overlay() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let (bg, text) = finished_text_over_backdrop(&mut app, &ctx);
        app.select(vec![bg, text]);
        app.group_selection();
        let group = app.selection.first().copied().expect("group");
        assert_ne!(group, text);
        // The group moved: the text is drawn and padded where it shows.
        app.run(Command::TransformShapes {
            shapes: vec![group],
            transform: Affine::translate((7.0, -4.0)),
        });
        overlay_frame(&ctx, &mut app);
        app.begin_text_edit(text);
        overlay_frame(&ctx, &mut app);
        // The page without the text, once.
        overlay_frame(&ctx, &mut app);
        let renders = app.raster.borrow().render_count();
        for ch in ["!", "?"] {
            app.text_insert(ch);
            overlay_frame(&ctx, &mut app);
            assert!(
                app.text_edit_overlay.borrow().session.is_some(),
                "typing '{ch}' in a grouped text keeps the overlay"
            );
            assert_eq!(
                app.raster.borrow().render_count(),
                renders,
                "typing '{ch}' must not re-render the full page"
            );
        }
        assert!(app.text_edit_overlay.borrow().overlay_renders >= 1);
        let ov = app.text_edit_overlay.borrow();
        let region = ov
            .session
            .as_ref()
            .and_then(|s| s.checked_rev)
            .and_then(|(_, r)| r)
            .expect("the text's box");
        let placed = app.doc().shape_on_page(text).expect("text").bounds();
        assert!(
            region.contains(placed.center()),
            "the box is where the group puts the text: {region:?} {placed:?}"
        );
        drop(ov);
        // Inside a group that is see-through, the overlay steps aside.
        app.finish_text();
        app.run(Command::SetOpacity {
            shapes: vec![group],
            opacity: 0.5,
        });
        overlay_frame(&ctx, &mut app);
        app.begin_text_edit(text);
        app.text_insert("x");
        overlay_frame(&ctx, &mut app);
        assert!(app.text_edit_overlay.borrow().session.is_none());
    }

    /// #4156: typing in a text already on the page shows the letters at
    /// once, while the page without the text is still being drawn: the
    /// overlay is drawn with what lies in its box, over the old letters.
    #[test]
    fn existing_text_shows_typing_before_the_page_without_it_is_drawn() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let (_, text) = finished_text_over_backdrop(&mut app, &ctx);
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        app.raster.borrow_mut().hold_renders(hold.clone());
        let held = hold.lock().expect("hold");
        app.begin_text_edit(text);
        overlay_frame(&ctx, &mut app);
        app.text_insert("!");
        overlay_frame(&ctx, &mut app);
        {
            let ov = app.text_edit_overlay.borrow();
            let sess = ov.session.as_ref().expect("an overlay session");
            assert_ne!(
                app.raster.borrow().shown_revision(),
                Some(sess.bg_revision),
                "the page without the text is still on its way"
            );
            let c = ov.cached.as_ref().expect("the typed text is drawn at once");
            assert!(c.key.interim, "drawn with all in its box");
        }
        drop(held);
    }

    /// #5814: typed on until its box reaches an object above it, the text
    /// is drawn with the whole page again; until that picture is drawn
    /// (a while on a full page) the last letters drawn stay over the page
    /// without the text, so the text does not vanish and come back.
    #[test]
    fn a_text_grown_under_an_object_above_stays_until_the_page_is_drawn() {
        if !fonts_available() {
            return;
        }
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let (_, text) = finished_text_over_backdrop(&mut app, &ctx);
        let b = app.doc().find_shape(text).expect("text").bounds();
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(b.x1 + 20.0, b.y0, b.x1 + 40.0, b.y1),
            radius: 0.0,
            corners: None,
        })
        .expect("an object beside the text, above it");
        overlay_frame(&ctx, &mut app);
        app.begin_text_edit(text);
        let bg = |app: &App| {
            app.text_edit_overlay
                .borrow()
                .session
                .as_ref()
                .map(|s| s.bg_revision)
        };
        for _ in 0..200 {
            overlay_frame(&ctx, &mut app);
            if bg(&app).is_some() && app.raster.borrow().shown_revision() == bg(&app) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let bg_rev = bg(&app).expect("typed with the overlay");
        assert_eq!(app.raster.borrow().shown_revision(), Some(bg_rev));
        app.text_insert("W");
        overlay_frame(&ctx, &mut app);
        assert!(app.text_edit_overlay.borrow().session.is_some());
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        app.raster.borrow_mut().hold_renders(hold.clone());
        let held = hold.lock().expect("hold");
        for _ in 0..30 {
            app.text_insert("W");
            overlay_frame(&ctx, &mut app);
        }
        assert!(
            app.text_edit_overlay.borrow().session.is_none(),
            "the text's box reached the object above"
        );
        assert_eq!(
            app.raster.borrow().shown_revision(),
            Some(bg_rev),
            "the page with the text is still on its way"
        );
        assert!(
            app.text_edit_overlay.borrow().cached.is_some(),
            "the text drawn last still shows"
        );
        drop(held);
        for _ in 0..400 {
            overlay_frame(&ctx, &mut app);
            if app.raster.borrow().shown_revision() == Some(app.engine.revision()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            app.raster.borrow().shown_revision(),
            Some(app.engine.revision())
        );
        overlay_frame(&ctx, &mut app);
        assert!(
            app.text_edit_overlay.borrow().cached.is_none(),
            "the page with the text drawn, the old letters go"
        );
    }
}

/// The first letter of `text` is of a script written from right to left
/// (Hebrew, Arabic, Syriac, Thaana, N'Ko and their presentation forms):
/// the direction the text's paragraph takes.
pub fn starts_right_to_left(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| {
        matches!(
            c as u32,
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
        )
    })
}

/// Tag bit XORed into the revision given to `app.raster` when rendering a
/// background copy of the page with an edited existing text hidden (#3904).
const TEXT_EDIT_BG_TAG: u64 = 1u64 << 59;

/// Keeps the rest of the page cached in `app.raster` while a plain text
/// object is edited on the canvas, rendering only the edited text shape
/// (`focus` at `0.0` visibility) into a small transparent overlay texture in
/// the same frame as the caret (#3904).
#[derive(Default)]
pub struct TextEditOverlay {
    session: Option<OverlaySession>,
    cached: Option<CachedOverlay>,
    #[cfg(test)]
    overlay_renders: u64,
}

struct OverlaySession {
    instance: u64,
    page: tracedraw_core::PageId,
    shape: ShapeId,
    initial_rev: u64,
    bg_revision: u64,
    fresh: bool,
    above_boxes: Vec<Rect>,
    hidden_doc: Option<std::sync::Arc<tracedraw_core::Document>>,
    checked_rev: Option<(u64, Option<Rect>)>,
    /// Where the text stood when the session began (`None` once known
    /// to be empty or not known yet): the picture shown until the page
    /// without the text is drawn still has its letters there (#4156).
    first_region: Option<Option<Rect>>,
}

#[derive(PartialEq, Clone)]
struct OverlayKey {
    instance: u64,
    shape: ShapeId,
    revision: u64,
    page: tracedraw_core::PageId,
    zoom_bits: u64,
    origin_bits: (u64, u64),
    size: (u32, u32),
    complex_effects: bool,
    /// Drawn with everything else in its box, over the paper, while the
    /// page without the text is not drawn yet (#4156).
    interim: bool,
}

/// The smallest box `[x0, y0, x1, y1)` holding every pixel that differs
/// between two images of the same size, `None` when none does (#6079).
fn changed_box(old: &egui::ColorImage, new: &egui::ColorImage) -> Option<[usize; 4]> {
    let [w, h] = new.size;
    if old.size != new.size || w == 0 {
        return (w > 0 && h > 0).then_some([0, 0, w, h]);
    }
    let rows = |y: usize| (&old.pixels[y * w..(y + 1) * w], &new.pixels[y * w..(y + 1) * w]);
    let y0 = (0..h).find(|&y| rows(y).0 != rows(y).1)?;
    let y1 = (y0..h).rev().find(|&y| rows(y).0 != rows(y).1)? + 1;
    let (mut x0, mut x1) = (w, 0);
    for y in y0..y1 {
        let (a, b) = rows(y);
        if let Some(first) = (0..x0).find(|&x| a[x] != b[x]) {
            x0 = first;
        }
        if let Some(last) = (x1..w).rev().find(|&x| a[x] != b[x]) {
            x1 = last + 1;
        }
    }
    Some([x0, y0, x1.max(x0 + 1), y1])
}

/// The overlay's pixels kept to compare the next render with, up to
/// 16 MiB; a larger overlay keeps none and is sent whole each time.
fn kept_snapshot(image: std::sync::Arc<egui::ColorImage>) -> std::sync::Arc<egui::ColorImage> {
    if image.pixels.len() * 4 <= 16 << 20 {
        image
    } else {
        std::sync::Arc::new(egui::ColorImage::new([0, 0], Vec::new()))
    }
}

struct CachedOverlay {
    key: OverlayKey,
    texture: egui::TextureHandle,
    /// The pixels last sent to `texture`, so a new render uploads only
    /// the part that changed (#6079).
    image: std::sync::Arc<egui::ColorImage>,
    page_rect: Rect,
    bg_revision: u64,
}

impl TextEditOverlay {
    /// Drop the active typing session, keeping `cached` so the finished text
    /// stays visible over `bg_revision` until the final background render of
    /// the page catches up.
    pub fn suspend(&mut self) {
        self.session = None;
    }
}

fn shape_links_blend_to(s: &tracedraw_core::Shape, id: ShapeId) -> bool {
    if s.effects.iter().any(|e| {
        matches!(
            e,
            tracedraw_core::live::Effect::Blend {
                end_id: Some(end),
                ..
            } if *end == id
        )
    }) {
        return true;
    }
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(|c| shape_links_blend_to(c, id)),
        ShapeKind::ClipFrame { frame, contents } => {
            shape_links_blend_to(frame, id) || contents.iter().any(|c| shape_links_blend_to(c, id))
        }
        _ => false,
    }
}

/// Check that `id` is a shape on a visible layer of `app.page`, at the
/// top or inside plain groups (#4156), with no blend targeting it,
/// returning the visual bounds on the page of every visible shape drawn
/// above `id`: the later objects of each group holding it, then the later
/// objects of the page.
fn scan_page_for_text_overlay(app: &App, id: ShapeId) -> Option<Vec<Rect>> {
    let layers = app.doc().layers_for_page(app.page).ok()?;
    let mut seen = false;
    let mut above = Vec::new();
    for layer in layers {
        if !layer.visible {
            continue;
        }
        for s in &layer.shapes {
            if shape_links_blend_to(s, id) {
                return None;
            }
            scan_shape_for_text_overlay(s, Affine::IDENTITY, id, &mut seen, &mut above)?;
        }
    }
    seen.then_some(above)
}

/// One object of [`scan_page_for_text_overlay`] inside `parent`: the
/// edited text, an object above it, or a group holding it, whose objects
/// are looked at in turn. `None` when the text is inside something the
/// overlay cannot draw it in: a clip frame, or a group whose look (its
/// transparency, effects, shadow, mask) goes over the text too.
fn scan_shape_for_text_overlay(
    s: &tracedraw_core::Shape,
    parent: Affine,
    id: ShapeId,
    seen: &mut bool,
    above: &mut Vec<Rect>,
) -> Option<()> {
    if s.id == id {
        *seen = true;
        return Some(());
    }
    if *seen {
        if s.visible {
            let b = s.visual_bounds();
            let b = if parent == Affine::IDENTITY {
                b
            } else {
                parent.transform_rect_bbox(b)
            };
            if b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite() {
                above.push(b);
            }
        }
        return Some(());
    }
    match &s.kind {
        ShapeKind::Group { children } if holds_shape(s, id) => {
            let plain = s.visible
                && s.opacity >= 1.0
                && s.effects.is_empty()
                && s.shadow.is_none()
                && s.raster_fx.is_none()
                && s.opacity_mask.is_none()
                && s.group_look.is_none()
                && s.scale_grid.is_none()
                && s.fill_looks.is_none();
            if !plain {
                return None;
            }
            let inner = parent * s.transform;
            for c in children {
                scan_shape_for_text_overlay(c, inner, id, seen, above)?;
            }
            Some(())
        }
        ShapeKind::ClipFrame { .. } if holds_shape(s, id) => None,
        _ => Some(()),
    }
}

/// `s` holds the object `id`, at any depth.
fn holds_shape(s: &tracedraw_core::Shape, id: ShapeId) -> bool {
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(|c| c.id == id || holds_shape(c, id)),
        ShapeKind::ClipFrame { frame, contents } => {
            frame.id == id
                || holds_shape(frame, id)
                || contents.iter().any(|c| c.id == id || holds_shape(c, id))
        }
        _ => false,
    }
}

fn text_overlay_bounds(s: &tracedraw_core::Shape) -> Option<Rect> {
    let ShapeKind::Text { spans, .. } = &s.kind else {
        return None;
    };
    let b = s.bounds();
    if !b.x0.is_finite() || !b.y0.is_finite() || !b.x1.is_finite() || !b.y1.is_finite() {
        return None;
    }
    let c = s.transform.as_coeffs();
    let scale = c[0].hypot(c[1]).max(c[2].hypot(c[3])).max(1.0);
    let max_pt = spans
        .iter()
        .map(|sp| sp.size_pt)
        .fold(12.0_f64, f64::max)
        .clamp(1.0, 2000.0);
    let font_pad = (max_pt * 25.4 / 72.0) * scale * 0.5;
    let base_stroke = s.stroke.as_ref().map_or(0.0, |st| st.width);
    let extra_stroke = s
        .extra_strokes
        .iter()
        .map(|st| st.width)
        .fold(0.0_f64, f64::max);
    let span_stroke = spans
        .iter()
        .filter_map(|sp| sp.outline.as_ref().map(|st| st.width))
        .fold(0.0_f64, f64::max);
    let stroke_pad = base_stroke.max(extra_stroke).max(span_stroke) * scale * 3.0;
    let pad = (font_pad + stroke_pad + 1.0).clamp(1.0, 500.0);
    Some(b.inflate(pad, pad))
}

/// Validate `id`'s own properties for the overlay fast path and compute its
/// padded bounds (`Some(None)` when empty, `None` when ineligible or covered
/// by an object in `above_boxes`).
fn shape_bounds_for_overlay(
    doc: &tracedraw_core::Document,
    id: ShapeId,
    above_boxes: &[Rect],
) -> Option<Option<Rect>> {
    // As placed on the page: a text in a group is padded and tested
    // where the groups around it put it (#4156).
    let s = &doc.shape_on_page(id)?;
    let ShapeKind::Text { spans, .. } = &s.kind else {
        return None;
    };
    if !s.visible
        || !s.effects.is_empty()
        || s.shadow.is_some()
        || s.raster_fx.is_some()
        || s.fill_looks.is_some()
        || s.opacity_mask.is_some()
        || s.content_link.is_some()
        || s.wrap_text
        || s.toc_level.is_some()
        || s.toc.is_some()
        || s.page_number.is_some()
    {
        return None;
    }
    if spans_char_count(spans) == 0 || s.is_empty_path() {
        return Some(None);
    }
    let padded = text_overlay_bounds(s)?;
    if above_boxes.iter().any(|b| b.overlaps(padded)) {
        return None;
    }
    Some(Some(padded))
}

impl App {
    /// Record a freshly created empty text shape so the canvas reuses the
    /// already-rendered `clean_rev` page texture beneath it (#3904).
    pub(crate) fn note_fresh_text_edit(&mut self, id: ShapeId, clean_rev: u64) {
        let Some(above_boxes) = scan_page_for_text_overlay(self, id) else {
            self.text_edit_overlay.borrow_mut().suspend();
            return;
        };
        let rev = self.engine.revision();
        let mut ov = self.text_edit_overlay.borrow_mut();
        ov.session = Some(OverlaySession {
            instance: self.engine.instance(),
            page: self.page,
            shape: id,
            initial_rev: rev,
            bg_revision: clean_rev,
            fresh: true,
            above_boxes,
            hidden_doc: None,
            checked_rev: Some((rev, None)),
            first_region: Some(None),
        });
        ov.cached = None;
    }

    /// Prepare the background revision (and lazily a hidden-text document
    /// snapshot when `app.raster` does not already hold that revision at the
    /// current view) while an eligible text object is being edited (#3904).
    pub(crate) fn prepare_edited_text_bg(
        &self,
        ctx: &egui::Context,
        rect: egui::Rect,
    ) -> Option<(Option<std::sync::Arc<tracedraw_core::Document>>, u64)> {
        let Some(te) = &self.text_edit else {
            self.text_edit_overlay.borrow_mut().suspend();
            return None;
        };
        if self.wireframe
            || self.simulate_overprints
            || self.proof_colors
            || self.view_mode == crate::app::ViewMode::Pixels
            || self.render_focus().is_some()
            || self.is_linked_frame(te.shape)
        {
            self.text_edit_overlay.borrow_mut().suspend();
            return None;
        }
        let instance = self.engine.instance();
        let rev = self.engine.revision();
        let need_init = {
            let ov = self.text_edit_overlay.borrow();
            !ov.session.as_ref().is_some_and(|s| {
                s.instance == instance
                    && s.page == self.page
                    && s.shape == te.shape
                    && self.engine.unchanged_except(te.shape, s.initial_rev)
            })
        };
        if need_init {
            let Some(above_boxes) = scan_page_for_text_overlay(self, te.shape) else {
                self.text_edit_overlay.borrow_mut().suspend();
                return None;
            };
            let mut ov = self.text_edit_overlay.borrow_mut();
            ov.session = Some(OverlaySession {
                instance,
                page: self.page,
                shape: te.shape,
                initial_rev: rev,
                bg_revision: rev ^ TEXT_EDIT_BG_TAG,
                fresh: false,
                above_boxes,
                hidden_doc: None,
                checked_rev: None,
                first_region: None,
            });
        }
        let bg_rev = {
            let mut ov = self.text_edit_overlay.borrow_mut();
            let sess = ov.session.as_mut()?;
            if sess.checked_rev.map(|(r, _)| r) != Some(rev) {
                match shape_bounds_for_overlay(self.doc(), te.shape, &sess.above_boxes) {
                    Some(bounds) => {
                        sess.checked_rev = Some((rev, bounds));
                        sess.first_region.get_or_insert(bounds);
                    }
                    None => {
                        ov.suspend();
                        return None;
                    }
                }
            }
            sess.bg_revision
        };
        let ppp = ctx.pixels_per_point();
        let exact_hit = self.raster.borrow().has_exact_plain_picture(
            bg_rev,
            self.page,
            &self.view,
            rect,
            ppp,
            self.rasterize_complex_effects,
        );
        if exact_hit {
            return Some((None, bg_rev));
        }
        let mut ov = self.text_edit_overlay.borrow_mut();
        let sess = ov.session.as_mut()?;
        if sess.hidden_doc.is_none() {
            let mut d = self.doc().clone();
            let Some(s) = d.find_shape_mut(te.shape) else {
                ov.suspend();
                return None;
            };
            s.visible = false;
            sess.hidden_doc = Some(std::sync::Arc::new(d));
        }
        Some((sess.hidden_doc.clone(), bg_rev))
    }

    /// Paint an overlay picture where it belongs. One drawn with all in
    /// its box goes over the window's background and the paper first,
    /// covering the letters the page's picture still shows (#4156).
    fn paint_overlay_texture(
        &self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
        c: &CachedOverlay,
    ) {
        let uv_full = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0));
        let at = self.view.rect_to_screen(c.page_rect);
        let p = painter.with_clip_rect(canvas_rect);
        if c.key.interim {
            if self.symbol_edit_index().is_some() {
                p.rect_filled(at, 0.0, crate::theme::Tokens::PAGE);
            } else {
                p.rect_filled(at, 0.0, self.desktop_color());
                let paper = at.intersect(self.view.rect_to_screen(self.page_rect()));
                if paper.is_positive() {
                    p.rect_filled(paper, 0.0, crate::theme::Tokens::PAGE);
                }
            }
        }
        p.image(c.texture.id(), at, uv_full, egui::Color32::WHITE);
    }

    /// Paint the small transparent overlay of the edited text shape over the
    /// cached page picture, and keep it visible right after editing ends
    /// until the full-page background render catches up (#3904).
    pub(crate) fn paint_edited_text_overlay(
        &self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
    ) {
        let shown_rev = self.raster.borrow().shown_revision();
        let mut ov = self.text_edit_overlay.borrow_mut();
        let Some(sess) = ov.session.as_ref() else {
            let keep = !self.wireframe
                && !self.simulate_overprints
                && !self.proof_colors
                && self.view_mode != crate::app::ViewMode::Pixels
                && self.render_focus().is_none()
                && ov.cached.as_ref().is_some_and(|c| {
                    // Typed on while the overlay stepped aside (the
                    // text's box reached an object above it): the page
                    // shown is still the one without the text, so the
                    // letters drawn last stay over it until the page
                    // with the text is drawn, or the text vanished
                    // meanwhile, a flicker at each step aside on a full
                    // page (#5814).
                    let typed_on = self.text_edit.as_ref().is_some_and(|te| {
                        te.shape == c.key.shape
                            && self.engine.unchanged_except(c.key.shape, c.key.revision)
                    });
                    c.key.instance == self.engine.instance()
                        && c.key.page == self.page
                        && (c.key.revision == self.engine.revision() || typed_on)
                        && shown_rev == Some(c.bg_revision)
                });
            if keep {
                if let Some(c) = &ov.cached {
                    self.paint_overlay_texture(painter, canvas_rect, c);
                }
            } else {
                ov.cached = None;
            }
            return;
        };
        // The page without the text is not drawn yet (it is started when
        // the editing starts and takes a while on a full page): the text
        // still shows at once, drawn with what lies under and over it in
        // its box over the paper, its old letters covered, so typing never
        // waits for the whole page (#4156).
        let interim = !sess.fresh && shown_rev != Some(sess.bg_revision);
        let Some((_, now)) = sess.checked_rev else {
            ov.cached = None;
            return;
        };
        let first = if interim {
            sess.first_region.flatten()
        } else {
            None
        };
        let region = match (now, first) {
            (Some(a), Some(b)) => a.union(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => {
                ov.cached = None;
                return;
            }
        };
        let shape = sess.shape;
        let bg_revision = sess.bg_revision;
        let instance = sess.instance;
        let ppp = painter.ctx().pixels_per_point();
        let canvas_w = (canvas_rect.width() * ppp).round().max(1.0) as u32;
        let canvas_h = (canvas_rect.height() * ppp).round().max(1.0) as u32;
        let vt = tracedraw_render::ViewTransform {
            zoom: (self.view.zoom * ppp) as f64,
            origin_x: ((self.view.origin.x - canvas_rect.min.x) * ppp) as f64,
            origin_y: ((self.view.origin.y - canvas_rect.min.y) * ppp) as f64,
            stretch_y: 1.0,
        };
        if !vt.zoom.is_finite() || vt.zoom <= 0.0 {
            return;
        }
        let x0 =
            ((vt.zoom * region.x0 + vt.origin_x).floor() - 2.0).clamp(0.0, canvas_w as f64) as u32;
        let x1 =
            ((vt.zoom * region.x1 + vt.origin_x).ceil() + 2.0).clamp(0.0, canvas_w as f64) as u32;
        let y0 =
            ((vt.origin_y - vt.zoom * region.y1).floor() - 2.0).clamp(0.0, canvas_h as f64) as u32;
        let y1 =
            ((vt.origin_y - vt.zoom * region.y0).ceil() + 2.0).clamp(0.0, canvas_h as f64) as u32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (sub_w, sub_h) = (x1 - x0, y1 - y0);
        let sub_vt = tracedraw_render::ViewTransform {
            zoom: vt.zoom,
            origin_x: vt.origin_x - x0 as f64,
            origin_y: vt.origin_y - y0 as f64,
            stretch_y: 1.0,
        };
        let sub_page_rect = Rect::new(
            (x0 as f64 - vt.origin_x) / vt.zoom,
            (vt.origin_y - y1 as f64) / vt.zoom,
            (x1 as f64 - vt.origin_x) / vt.zoom,
            (vt.origin_y - y0 as f64) / vt.zoom,
        );
        let okey = OverlayKey {
            instance,
            shape,
            revision: self.engine.revision(),
            page: self.page,
            zoom_bits: vt.zoom.to_bits(),
            origin_bits: (sub_vt.origin_x.to_bits(), sub_vt.origin_y.to_bits()),
            size: (sub_w, sub_h),
            complex_effects: self.rasterize_complex_effects,
            interim,
        };
        if let Some(c) = ov.cached.as_mut() {
            if c.key == okey {
                c.bg_revision = bg_revision;
                let c = &*c;
                self.paint_overlay_texture(painter, canvas_rect, c);
                return;
            }
        }
        let opts = tracedraw_render::RenderOptions {
            width: sub_w,
            height: sub_h,
            view: sub_vt,
            preview: None,
            wireframe: false,
            simulate_overprints: false,
            complex_effects: self.rasterize_complex_effects,
            anti_alias: true,
            draft: true,
            focus: (!interim).then(|| (vec![shape], 0.0)),
            paper: false,
            smooth_bitmaps: tracedraw_render::smooth_bitmaps(),
        };
        let Some(pixmap) = tracedraw_render::render_page(self.doc(), self.page, &opts) else {
            return;
        };
        let (pw, ph) = (pixmap.width() as usize, pixmap.height() as usize);
        let pixels: Vec<egui::Color32> = pixmap
            .pixels()
            .iter()
            .map(|p| {
                egui::Color32::from_rgba_premultiplied(p.red(), p.green(), p.blue(), p.alpha())
            })
            .collect();
        let image = egui::ColorImage {
            size: [pw, ph],
            source_size: egui::vec2(pw as f32, ph as f32),
            pixels,
        };
        #[cfg(test)]
        {
            ov.overlay_renders += 1;
        }
        let image = std::sync::Arc::new(image);
        match &mut ov.cached {
            Some(c) => {
                if c.image.size == image.size {
                    // The same size: only the pixels that changed go up,
                    // erased letters included; none when nothing did.
                    if let Some([x0, y0, x1, y1]) = changed_box(&c.image, &image) {
                        if [x1 - x0, y1 - y0] == image.size {
                            c.texture.set(std::sync::Arc::clone(&image), egui::TextureOptions::LINEAR);
                        } else {
                            c.texture.set_partial(
                                [x0, y0],
                                image.region_by_pixels([x0, y0], [x1 - x0, y1 - y0]),
                                egui::TextureOptions::LINEAR,
                            );
                        }
                    }
                } else {
                    c.texture.set(std::sync::Arc::clone(&image), egui::TextureOptions::LINEAR);
                }
                c.image = kept_snapshot(image);
                c.key = okey;
                c.page_rect = sub_page_rect;
                c.bg_revision = bg_revision;
            }
            None => {
                let texture =
                    painter
                        .ctx()
                        .load_texture("edited-text", std::sync::Arc::clone(&image), egui::TextureOptions::LINEAR);
                ov.cached = Some(CachedOverlay {
                    key: okey,
                    texture,
                    image: kept_snapshot(image),
                    page_rect: sub_page_rect,
                    bg_revision,
                });
            }
        }
        if let Some(c) = &ov.cached {
            self.paint_overlay_texture(painter, canvas_rect, c);
        }
    }
}
