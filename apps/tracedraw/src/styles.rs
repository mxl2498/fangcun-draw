//! Object styles: named sets of fill, outline and transparency that
//! objects stay linked to (Object Styles panel, the context menu's Object
//! Styles). The links and their updates are the engine's
//! (`Command::SetObjectStyles`, `Command::LinkObjectStyle`).

use crate::app::App;
use crate::i18n::{tr, trf};
use std::collections::HashMap;
use tracedraw_core::{document::ShapeKind, Command, Document, ObjectStyle, Shape};

/// A new drawing starts with the styles kept for every drawing (#4416),
/// each with an id of its own; one that has styles keeps them.
pub fn start_with_library(doc: &mut Document, library: &[ObjectStyle]) {
    if !doc.object_styles.is_empty() || library.is_empty() {
        return;
    }
    doc.object_styles = with_ids(
        library
            .iter()
            .cloned()
            .map(|mut st| {
                st.id = 0;
                st
            })
            .collect(),
    );
}

impl App {
    /// Keep the drawing's style `i` for every drawing (#4416): added to
    /// the library, or replacing the one of the same name there.
    pub fn keep_style_for_all(&mut self, i: usize) {
        let Some(mut st) = self.doc().object_styles.get(i).cloned() else {
            return;
        };
        st.id = 0;
        let name = st.name.clone();
        let lib = &mut self.settings.object_style_library;
        match lib.iter_mut().find(|s| s.name == st.name) {
            Some(old) => *old = st,
            None => lib.push(st),
        }
        self.status = trf("docker.style_kept_for_all", &[("name", &name)]);
    }

    /// The library styles this drawing has no style of the same name for.
    pub fn library_styles_missing(&self) -> Vec<usize> {
        let doc = self.doc();
        self.settings
            .object_style_library
            .iter()
            .enumerate()
            .filter(|(_, st)| !doc.object_styles.iter().any(|d| d.name == st.name))
            .map(|(i, _)| i)
            .collect()
    }

    /// Add the library styles `which` to this drawing, one undo step.
    pub fn add_library_styles(&mut self, which: &[usize]) {
        let mut styles = self.doc().object_styles.clone();
        for &i in which {
            if let Some(mut st) = self.settings.object_style_library.get(i).cloned() {
                if styles.iter().any(|d| d.name == st.name) {
                    continue;
                }
                st.id = 0;
                styles.push(st);
            }
        }
        if styles.len() != self.doc().object_styles.len() {
            self.run(Command::SetObjectStyles {
                styles: with_ids(styles),
            });
        }
    }
}

/// `styles` with a free id for each style that has none, as the engine
/// gives them.
pub fn with_ids(mut styles: Vec<ObjectStyle>) -> Vec<ObjectStyle> {
    let mut next = styles.iter().map(|s| s.id).max().unwrap_or(0);
    for st in styles.iter_mut().filter(|s| s.id == 0) {
        next += 1;
        st.id = next;
    }
    styles
}

/// How many objects each style has linked, groups and clip frames
/// included.
pub fn linked_counts(doc: &Document) -> HashMap<u32, usize> {
    fn walk(s: &Shape, out: &mut HashMap<u32, usize>) {
        if let Some(id) = s.style {
            *out.entry(id).or_default() += 1;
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
    let mut out = HashMap::new();
    for s in doc.all_layers().flat_map(|l| &l.shapes) {
        walk(s, &mut out);
    }
    out
}

/// Unlink `shape` (and what it holds) from styles that are not the same
/// in `here` as they were in `from`, the drawing it was copied from; the
/// properties stay.
pub fn keep_links_to(shape: &mut Shape, from: &[ObjectStyle], here: &[ObjectStyle]) {
    if let Some(id) = shape.style {
        let same = match (
            from.iter().find(|s| s.id == id),
            here.iter().find(|s| s.id == id),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if !same {
            shape.style = None;
        }
    }
    match &mut shape.kind {
        ShapeKind::Group { children } => children
            .iter_mut()
            .for_each(|c| keep_links_to(c, from, here)),
        ShapeKind::ClipFrame { frame, contents } => {
            keep_links_to(frame, from, here);
            contents
                .iter_mut()
                .for_each(|c| keep_links_to(c, from, here));
        }
        _ => {}
    }
}

impl App {
    /// A new style from the first selected object, linked to the whole
    /// selection, as one undo step.
    pub fn new_style_from_selection(&mut self) {
        let Some(first) = self.selected_shapes().first().cloned() else {
            return;
        };
        let mut styles = with_ids(self.doc().object_styles.clone());
        let mut style = ObjectStyle::from_shape(
            trf("docker.style_n", &[("n", &(styles.len() + 1).to_string())]),
            &first,
        );
        style.id = styles.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let id = style.id;
        styles.push(style);
        let cmds = vec![
            Command::SetObjectStyles { styles },
            Command::LinkObjectStyle {
                shapes: self.selection.clone(),
                style: Some(id),
            },
        ];
        if let Err(e) = self.engine.run_batch("New Style", &cmds) {
            self.status = e.to_string();
        } else {
            self.status = tr("status.style_created");
        }
    }

    /// Link the selection to the style at `index` of the list and give it
    /// the style's parts.
    pub fn apply_style(&mut self, index: usize) {
        if self.apply_style_to_text_range(index) {
            return;
        }
        if self.selection.is_empty() {
            return;
        }
        let styles = self.doc().object_styles.clone();
        let Some(style) = styles.get(index) else {
            return;
        };
        let mut cmds = Vec::new();
        let id = if style.id == 0 {
            // A style from an older file: number the styles first.
            let numbered = with_ids(styles.clone());
            let id = numbered[index].id;
            cmds.push(Command::SetObjectStyles { styles: numbered });
            id
        } else {
            style.id
        };
        cmds.push(Command::LinkObjectStyle {
            shapes: self.selection.clone(),
            style: Some(id),
        });
        if let Err(e) = self.engine.run_batch("Apply Style", &cmds) {
            self.status = e.to_string();
        }
    }

    /// With Options > Text > "Styles apply to the characters and
    /// paragraphs being edited" on (#5050), a style with text parts given
    /// while a text is being edited works as a character and paragraph
    /// style: its character part goes to the selected characters (with
    /// none selected, to the characters typed next at the caret), its
    /// paragraph part to the paragraphs the caret or the selection is
    /// in, the rest of the text as it is. The text is not linked to the
    /// style. With no text being edited, characters picked out with the
    /// Shape tool take its character part (#5418). One undo step. False
    /// (nothing done) otherwise.
    pub fn apply_style_to_text_range(&mut self, index: usize) -> bool {
        if !self.settings.styles_on_text_ranges {
            return false;
        }
        let Some(style) = self.doc().object_styles.get(index).cloned() else {
            return false;
        };
        let Some(text) = style.text.as_deref() else {
            return false;
        };
        let (character, paragraph) = (style.parts.character, style.parts.paragraph);
        if !character && !paragraph {
            return false;
        }
        let Some(te) = self.text_edit.clone() else {
            // Characters picked out with the Shape tool take the style's
            // character part, the rest of the text as it is (#5418).
            if character && self.chosen_chars_active() {
                let text = text.clone();
                self.set_char_attrs("Apply Style", move |sp| {
                    text.apply_character(std::slice::from_mut(sp))
                });
                return true;
            }
            return false;
        };
        let Some(shape) = self.doc().find_shape(te.shape).cloned() else {
            return false;
        };
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            return false;
        };
        let mut kind = shape.kind.clone();
        let (a, b) = te.selection();
        if character {
            if a < b {
                if let ShapeKind::Text { spans, .. } = &mut kind {
                    tracedraw_core::spans_apply(spans, a, b, |sp| {
                        text.apply_character(std::slice::from_mut(sp))
                    });
                }
            } else {
                // The caret alone: the characters typed next take it.
                if let Some(mut typed) = self
                    .text_span_at_caret()
                    .or_else(|| spans.first().cloned())
                {
                    text.apply_character(std::slice::from_mut(&mut typed));
                    if let Some(te) = self.text_edit.as_mut() {
                        te.typing = Some((te.caret, typed));
                    }
                }
            }
        }
        if paragraph {
            let fmt = tracedraw_core::ParagraphFormat::of(text.align, &text.para);
            tracedraw_core::paragraphs::edit_paragraph_formats(&mut kind, Some((a, b)), |f| {
                *f = fmt.clone()
            });
        }
        if kind != shape.kind {
            let cmd = Command::SetShapeKind {
                shape: te.shape,
                kind,
            };
            if let Err(e) = self.engine.run_batch("Apply Style", &[cmd]) {
                self.status = e.to_string();
            }
        }
        true
    }

    /// The selected objects that are linked to a style.
    pub fn styled_selection(&self) -> Vec<tracedraw_core::ShapeId> {
        self.selected_shapes()
            .iter()
            .filter(|s| s.style.is_some())
            .map(|s| s.id)
            .collect()
    }

    /// Break the selection's links to styles; its properties stay.
    pub fn break_style_links(&mut self) {
        let shapes = self.styled_selection();
        if !shapes.is_empty() {
            self.run(Command::LinkObjectStyle {
                shapes,
                style: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, Color, Fill};

    /// #5050: with the option on, a style given while a text is being
    /// edited works as a character style on the selected characters and
    /// as a paragraph style on the paragraph they are in; the rest of the
    /// text keeps its look, the text is not linked to the style, and one
    /// undo takes it back. Off at first, and then the whole object takes it.
    #[test]
    fn a_style_goes_to_the_characters_and_paragraph_being_edited() {
        use tracedraw_core::{geometry::Point, ObjectStyle, TextAlign, TextSpan};
        let mut app = App::headless();
        assert!(!app.settings.styles_on_text_ranges);
        app.settings.autocorrect.enabled = false;
        let text = |t: &str, font: &str, align| ShapeKind::Text {
            spans: vec![TextSpan::new(t, font, 24.0)],
            origin: Point::new(10.0, 100.0),
            frame: None,
            align,
            para: Default::default(),
            on_path: None,
        };
        // The style's model: bold Courier New, centred.
        let model = app
            .new_shape(text("x", "Courier New", TextAlign::Center))
            .expect("model");
        let mut model = app.doc().find_shape(model).unwrap().clone();
        if let ShapeKind::Text { spans, .. } = &mut model.kind {
            spans[0].bold = true;
        }
        let mut style = ObjectStyle::from_shape("Heading", &model);
        style.id = 1;
        style.parts.fill = false;
        style.parts.outline = false;
        app.run(Command::SetObjectStyles {
            styles: vec![style],
        });
        let id = app
            .new_shape(text("one two\nthree", "Latha", TextAlign::Left))
            .expect("text");
        app.settings.styles_on_text_ranges = true;
        app.begin_text_edit(id);
        app.text_set_caret_at(4, false);
        app.text_set_caret_at(7, true);
        app.apply_style(0);
        let shape = app.doc().find_shape(id).unwrap().clone();
        assert_eq!(shape.style, None, "not linked");
        let ShapeKind::Text { spans, align, para, .. } = &shape.kind else {
            panic!("a text");
        };
        let looks: Vec<(String, String, bool)> = spans
            .iter()
            .map(|s| (s.text.clone(), s.font_family.clone(), s.bold))
            .collect();
        assert!(looks.contains(&("two".into(), "Courier New".into(), true)), "{looks:?}");
        assert!(looks.iter().any(|l| l.0.starts_with("one") && l.1 == "Latha" && !l.2));
        assert!(looks.iter().any(|l| l.0.ends_with("three") && l.1 == "Latha"));
        let first = tracedraw_core::paragraphs::paragraph_format(spans, *align, para, 0);
        let second = tracedraw_core::paragraphs::paragraph_format(spans, *align, para, 1);
        assert_eq!(first.align, TextAlign::Center);
        assert_eq!(second.align, TextAlign::Left);
        app.undo();
        let ShapeKind::Text { spans, .. } = &app.doc().find_shape(id).unwrap().kind else {
            panic!("a text");
        };
        assert!(spans.iter().all(|s| s.font_family == "Latha" && s.paragraph.is_none()));
        // #5418: characters picked out with the Shape tool take it too.
        app.finish_text();
        app.select(vec![id]);
        app.set_tool(crate::tools::Tool::Shape);
        app.node_selection = vec![(id, 4), (id, 5), (id, 6)];
        app.apply_style(0);
        let shape = app.doc().find_shape(id).unwrap().clone();
        assert_eq!(shape.style, None, "not linked");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("a text");
        };
        let looks: Vec<(String, String, bool)> = spans
            .iter()
            .map(|s| (s.text.clone(), s.font_family.clone(), s.bold))
            .collect();
        assert!(looks.contains(&("two".into(), "Courier New".into(), true)), "{looks:?}");
        assert!(looks.iter().any(|l| l.0.starts_with("one") && l.1 == "Latha" && !l.2));
    }

    #[test]
    fn a_style_kept_for_all_drawings_comes_with_new_ones() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![a]);
        app.apply_fill(Fill::Solid(Color::rgb8(255, 0, 0)));
        app.new_style_from_selection();
        app.keep_style_for_all(0);
        assert_eq!(app.settings.object_style_library.len(), 1);
        assert_eq!(app.settings.object_style_library[0].id, 0);
        // A new drawing starts with it, numbered.
        let mut doc = Document::default();
        start_with_library(&mut doc, &app.settings.object_style_library);
        assert_eq!(doc.object_styles.len(), 1);
        assert_eq!(doc.object_styles[0].id, 1);
        // A drawing without it can add it, once.
        app.open_document(Document::default(), None);
        assert_eq!(app.library_styles_missing(), vec![0]);
        app.add_library_styles(&[0]);
        assert!(app.library_styles_missing().is_empty());
        assert_eq!(app.doc().object_styles.len(), 1);
        assert_ne!(app.doc().object_styles[0].id, 0);
        app.add_library_styles(&[0]);
        assert_eq!(app.doc().object_styles.len(), 1);
    }

    #[test]
    fn a_style_from_the_selection_links_it_and_follows_edits() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape")
        };
        let a = rect(&mut app, 0.0);
        let b = rect(&mut app, 20.0);
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        app.select(vec![a]);
        app.apply_fill(red.clone());
        app.new_style_from_selection();
        let styles = app.doc().object_styles.clone();
        assert_eq!(styles.len(), 1);
        assert_eq!(styles[0].fill, red);
        assert_eq!(linked_counts(app.doc()).get(&styles[0].id), Some(&1));
        // Applied to the other one, which takes the red fill.
        app.select(vec![b]);
        app.apply_style(0);
        assert_eq!(
            app.doc().shape(b).map(|(_, s)| s.fill.clone()).ok(),
            Some(red)
        );
        assert_eq!(linked_counts(app.doc()).get(&styles[0].id), Some(&2));
        // A style edit reaches both.
        let mut edited = app.doc().object_styles.clone();
        edited[0].fill = Fill::Solid(Color::rgb8(0, 0, 255));
        app.run(Command::SetObjectStyles { styles: edited });
        for id in [a, b] {
            assert_eq!(
                app.doc().shape(id).map(|(_, s)| s.fill.clone()).ok(),
                Some(Fill::Solid(Color::rgb8(0, 0, 255)))
            );
        }
        // Breaking the link of one leaves one linked.
        app.select(vec![a]);
        assert_eq!(app.styled_selection(), vec![a]);
        app.break_style_links();
        assert!(app.styled_selection().is_empty());
        assert_eq!(linked_counts(app.doc()).values().sum::<usize>(), 1);
        // Styles of older files get numbered when applied.
        let mut doc = app.doc().clone();
        let plain = ObjectStyle::from_shape("Plain", doc.shape(a).map(|(_, s)| s).expect("a"));
        doc.object_styles[0].id = 0;
        doc.object_styles.push(plain);
        app.open_document(doc, None);
        app.select(vec![a]);
        app.apply_style(1);
        let ids: Vec<u32> = app.doc().object_styles.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(app.doc().shape(a).map(|(_, s)| s.style).ok(), Some(Some(2)));
        // Copied into a drawing without that style, the link goes; within
        // the drawing it stays.
        app.copy();
        app.paste();
        let pasted = app.selection[0];
        assert_eq!(
            app.doc().shape(pasted).map(|(_, s)| s.style).ok(),
            Some(Some(2))
        );
        app.new_document();
        app.paste();
        let pasted = app.selection[0];
        assert_eq!(
            app.doc().shape(pasted).map(|(_, s)| s.style).ok(),
            Some(None)
        );
    }
}
