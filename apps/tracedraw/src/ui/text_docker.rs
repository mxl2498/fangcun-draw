//! The Text docker (Ctrl+T): Character, Paragraph and Frame sections,
//! each under a header bar with a triangle that opens or closes it.
//!
//! - The three buttons at the top show the docker from that section on
//!   (Character shows all three, Frame only the Frame section).
//! - The two buttons at the right: "Apply to default text" gives new text
//!   the settings of the selected text (the rows ticked, when the boxes
//!   are shown), and the eye shows or hides the boxes at the right of the
//!   rows.
//! - Character: font, style and size; range kerning and the underline
//!   style; the text fill, the characters' background and the text
//!   outline, each a kind, a colour and "..." for its full settings; the
//!   expander shows the characters' offsets and angle, the strikethrough
//!   style, All caps, Enclosed, the overprints (#1209), the OpenType
//!   features and, for a variable font, a slider for each of its axes.
//! - Paragraph: the six alignments (none, left, centre, right, full and
//!   forced justification), line spacing in % of the character height,
//!   points or % of the font size, left, first-line and right indents,
//!   space before and after paragraphs; the expander shows character and
//!   word spacing. The gear opens the hyphenation settings.
//! - Frame (paragraph text): background colour, vertical alignment, fit
//!   text to frame, columns and the gap between them; the expander shows
//!   bullets, drop caps and hyphenation.
//!
//! Every field edits the selected text: while editing with characters
//! selected, those characters; otherwise every selected text object. With
//! no text selected the font, style, size, underline and alignment become
//! those of new text.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::field::NumField;
use crate::ui::propbar::{pic_button, Pic};
use crate::ui::tips::RichTip;
use egui::{Color32, Rect, Sense, Stroke, Ui, Vec2};
use tracedraw_core::{
    Color, Fill, LeadingUnit, LineStyle, ParagraphStyle, Shape, ShapeKind, TextAlign, TextSpan,
    VerticalAlign,
};

/// The sections, by the names kept in the preferences.
const SECTIONS: [(&str, &str); 3] = [
    ("character", "docker.character"),
    ("paragraph", "docker.paragraph"),
    ("frame", "docker.frame"),
];

/// Width of the row boxes column.
const CHECK_W: f32 = 18.0;

fn is_open(app: &App, id: &str) -> bool {
    !app.settings.text_sections_closed.iter().any(|c| c == id)
}

fn toggle(app: &mut App, id: &str) {
    let closed = &mut app.settings.text_sections_closed;
    if closed.iter().any(|c| c == id) {
        closed.retain(|c| c != id);
    } else {
        closed.push(id.to_string());
    }
}

/// Show the docker from section `i` on (and open it).
fn show_from(app: &mut App, i: usize) {
    app.settings.text_docker_from = i.min(SECTIONS.len() - 1) as u8;
    let id = SECTIONS[i.min(SECTIONS.len() - 1)].0;
    app.settings.text_sections_closed.retain(|c| c != id);
}

fn ticked(app: &App, key: &str) -> bool {
    app.settings.text_docker_ticked.iter().any(|k| k == key)
}

/// The box at the right of a row (when shown): ticked rows are what
/// "Apply to default text" takes.
fn row_check_when(app: &mut App, ui: &mut Ui, key: &str, show_checks: bool) {
    if !show_checks || !app.settings.text_docker_checks {
        return;
    }
    let mut on = ticked(app, key);
    if ui
        .add_sized([CHECK_W, 18.0], egui::Checkbox::without_text(&mut on))
        .rich_tip(tr("docker.text_tick_tip"))
        .changed()
    {
        let list = &mut app.settings.text_docker_ticked;
        list.retain(|k| k != key);
        if on {
            list.push(key.to_string());
        }
    }
}

/// The picture of a section's button.
fn section_picture(p: &egui::Painter, r: Rect, id: &str) {
    match id {
        "character" => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::proportional(19.0),
                Tokens::icon(),
            );
        }
        "paragraph" => {
            for k in 0..4 {
                let y = r.top() + 3.0 + k as f32 * 4.0;
                p.line_segment(
                    [
                        egui::pos2(r.left() + 2.0, y),
                        egui::pos2(r.right() - 2.0, y),
                    ],
                    Stroke::new(1.4, Tokens::icon()),
                );
            }
        }
        _ => {
            let f = r.shrink(2.5);
            p.rect_stroke(
                f,
                0.0,
                Stroke::new(1.2, Tokens::icon()),
                egui::StrokeKind::Inside,
            );
            for c in [
                f.left_top(),
                f.right_top(),
                f.left_bottom(),
                f.right_bottom(),
            ] {
                p.rect_filled(
                    Rect::from_center_size(c, Vec2::splat(3.5)),
                    0.0,
                    Tokens::icon(),
                );
            }
        }
    }
}

/// The "Apply to default text" picture: a box with an arrow into it.
fn apply_picture(p: &egui::Painter, r: Rect) {
    let s = Stroke::new(1.3, Tokens::icon());
    let b = Rect::from_min_max(
        egui::pos2(r.left() + 2.0, r.top() + 7.0),
        r.right_bottom() - Vec2::new(2.0, 1.0),
    );
    p.rect_stroke(b, 0.0, s, egui::StrokeKind::Inside);
    let x = r.center().x;
    p.line_segment(
        [egui::pos2(x, r.top() + 1.0), egui::pos2(x, r.top() + 11.0)],
        s,
    );
    p.line_segment(
        [
            egui::pos2(x - 3.0, r.top() + 8.0),
            egui::pos2(x, r.top() + 11.0),
        ],
        s,
    );
    p.line_segment(
        [
            egui::pos2(x + 3.0, r.top() + 8.0),
            egui::pos2(x, r.top() + 11.0),
        ],
        s,
    );
}

/// The eye picture of the boxes button.
fn eye_picture(p: &egui::Painter, r: Rect) {
    let s = Stroke::new(1.2, Tokens::icon());
    let page = r.shrink(1.5);
    p.rect_stroke(page, 0.0, s, egui::StrokeKind::Inside);
    let c = egui::pos2(page.right() - 4.0, page.top() + 4.0);
    p.circle_stroke(c, 3.0, s);
    p.circle_filled(c, 1.2, Tokens::icon());
}

/// A small square button with a picture; true when clicked.
fn picture_button(
    ui: &mut Ui,
    pressed: bool,
    tip: &str,
    draw: impl FnOnce(&egui::Painter, Rect),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 26.0), Sense::click());
    if pressed {
        ui.painter().rect_filled(rect, 2.0, Tokens::tool_active());
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
    }
    draw(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
    );
    resp.rich_tip(tip).clicked()
}

/// A section's header bar; a click opens or closes it. True when open.
/// `gear` draws a gear at the right that returns its click through the
/// second value.
fn header(app: &mut App, ui: &mut Ui, id: &str, title: &str, gear: bool) -> (bool, bool) {
    let open = is_open(app, id);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    let resp = resp.rich_tip_with(|| format!("{title}\n{}", tr("docker.section_desc")));
    let fill = if resp.hovered() {
        Tokens::tool_hover()
    } else {
        crate::theme::Tokens::control_fill()
    };
    ui.painter().rect_filled(rect, 2.0, fill);
    let c = egui::pos2(rect.left() + 10.0, rect.center().y);
    let pts = if open {
        vec![
            c + Vec2::new(-4.0, 2.0),
            c + Vec2::new(4.0, 2.0),
            c + Vec2::new(0.0, -3.0),
        ]
    } else {
        vec![
            c + Vec2::new(-4.0, -2.0),
            c + Vec2::new(4.0, -2.0),
            c + Vec2::new(0.0, 3.0),
        ]
    };
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        pts,
        Tokens::icon(),
        Stroke::NONE,
    ));
    ui.painter().text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        crate::theme::bold(12.5),
        Tokens::text(),
    );
    let mut gear_clicked = false;
    if gear {
        let g = Rect::from_center_size(
            egui::pos2(rect.right() - 14.0, rect.center().y),
            Vec2::splat(18.0),
        );
        let gr = ui.interact(g, ui.id().with((id, "gear")), Sense::click());
        if gr.hovered() {
            ui.painter().rect_filled(g, 2.0, Tokens::tool_active());
        }
        gear_picture(ui.painter(), g.shrink(2.0));
        gear_clicked = gr.rich_tip(tr("docker.paragraph_settings")).clicked();
    }
    if resp.clicked() && !gear_clicked {
        toggle(app, id);
        return (!open, false);
    }
    (open, gear_clicked)
}

fn gear_picture(p: &egui::Painter, r: Rect) {
    let c = r.center();
    let s = Stroke::new(1.3, Tokens::icon());
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let d = Vec2::new(a.cos(), a.sin());
        p.line_segment([c + d * 4.5, c + d * 7.0], Stroke::new(2.2, Tokens::icon()));
    }
    p.circle_stroke(c, 4.5, s);
    p.circle_stroke(c, 1.8, s);
}

/// The "more" bar under a section: a triangle that shows or hides its
/// further settings (kept per section for the session).
fn expander(ui: &mut Ui, id: &str) -> bool {
    let key = egui::Id::new(("text_docker_more", id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, Tokens::tool_hover());
    } else {
        ui.painter()
            .rect_filled(rect, 0.0, crate::theme::Tokens::control_fill());
    }
    let c = rect.center();
    let pts = if open {
        vec![
            c + Vec2::new(-4.0, 2.0),
            c + Vec2::new(4.0, 2.0),
            c + Vec2::new(0.0, -2.5),
        ]
    } else {
        vec![
            c + Vec2::new(-4.0, -2.0),
            c + Vec2::new(4.0, -2.0),
            c + Vec2::new(0.0, 2.5),
        ]
    };
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        pts,
        Tokens::icon(),
        Stroke::NONE,
    ));
    if resp
        .rich_tip(tr(if open {
            "docker.show_less"
        } else {
            "docker.show_more"
        }))
        .clicked()
    {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    open
}

/// A field's label in the grids, without the colon some texts end with,
/// so every label of a section reads alike.
fn label(ui: &mut Ui, key: &str) {
    let text = tr(key);
    ui.label(text.trim_end_matches([':', '\u{FF1A}', ' ']));
}

/// A distance field in the ruler unit, 90 points wide; true when changed.
pub(crate) fn length(ui: &mut Ui, app: &App, mm: &mut f64) -> bool {
    let u = app.units;
    let unit = u.mm();
    let mut v = *mm / unit;
    let d = app.settings.precision.min(6) as usize;
    let r = ui.add_sized(
        [90.0, 22.0],
        NumField::new(&mut v)
            .length_decimals(d)
            .suffix(format!(" {}", u.short()))
            .unit_mm(u.mm()),
    );
    if r.changed() && (v * unit - *mm).abs() > 1e-12 {
        *mm = v * unit;
        true
    } else {
        false
    }
}

/// A number field 90 points wide with a suffix, kept in `range`; true when
/// changed.
fn number(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
) -> bool {
    let before = *value;
    ui.add_sized(
        [90.0, 22.0],
        NumField::new(value)
            .range(range)
            .max_decimals(1)
            .suffix(suffix.to_string()),
    );
    (*value - before).abs() > 1e-12
}

/// The picture of a vertical alignment: a frame with three lines at its
/// top, middle or bottom.
pub(crate) fn paint_vertical_align(p: &egui::Painter, r: Rect, v: VerticalAlign, color: Color32) {
    let f = r.shrink(1.0);
    p.rect_stroke(f, 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    let block = 7.0;
    let top = match v {
        VerticalAlign::Top => f.top() + 2.5,
        VerticalAlign::Center => f.center().y - block / 2.0,
        VerticalAlign::Bottom => f.bottom() - 2.5 - block,
    };
    for k in 0..3 {
        let y = top + k as f32 * 3.0 + 0.5;
        p.line_segment(
            [
                egui::pos2(f.left() + 3.0, y),
                egui::pos2(f.right() - 3.0, y),
            ],
            Stroke::new(1.3, color),
        );
    }
}

/// The picture of Fit Text to Frame: a frame with a letter scaled up to
/// it, arrows from the letter to the frame's top and bottom.
fn paint_fit_to_frame(p: &egui::Painter, r: Rect, color: Color32) {
    let f = r.shrink(1.0);
    let thin = Stroke::new(1.0, color);
    p.rect_stroke(f, 0.0, thin, egui::StrokeKind::Inside);
    // An "A" from the frame's bottom to below its top.
    let (base, apex) = (f.bottom() - 2.5, f.top() + 2.5);
    let cx = f.left() + 6.5;
    let st = Stroke::new(1.3, color);
    p.line_segment([egui::pos2(cx - 4.0, base), egui::pos2(cx, apex)], st);
    p.line_segment([egui::pos2(cx, apex), egui::pos2(cx + 4.0, base)], st);
    let bar = base - (base - apex) * 0.38;
    p.line_segment([egui::pos2(cx - 2.5, bar), egui::pos2(cx + 2.5, bar)], thin);
    // A double arrow from top to bottom beside it.
    let x = f.right() - 3.5;
    let (t, b) = (f.top() + 2.0, f.bottom() - 2.0);
    p.line_segment([egui::pos2(x, t), egui::pos2(x, b)], thin);
    for (tip, d) in [(t, 2.5), (b, -2.5)] {
        p.line_segment([egui::pos2(x, tip), egui::pos2(x - 2.0, tip + d)], thin);
        p.line_segment([egui::pos2(x, tip), egui::pos2(x + 2.0, tip + d)], thin);
    }
}

/// The style list's entries: regular, italic, bold, bold italic.
const STYLES: [(bool, bool, &str); 4] = [
    (false, false, "docker.style_normal"),
    (false, true, "docker.style_italic"),
    (true, false, "docker.style_bold"),
    (true, true, "docker.style_bold_italic"),
];

/// Outline widths offered, points; 0 = none, the smallest = hairline.
const OUTLINE_WIDTHS_PT: [f64; 9] = [0.0, 0.216, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];

fn width_name(pt: f64) -> String {
    if pt <= 0.0 {
        tr("docker.no_outline")
    } else if (pt - 0.216).abs() < 1e-3 {
        tr("docker.hairline")
    } else {
        format!("{pt} pt")
    }
}

/// Edit the selected text's spans with `f`: the characters selected while
/// editing, else every span of every selected text object (one undo step).
pub(crate) fn edit_spans(app: &mut App, f: impl Fn(&mut TextSpan) + Clone) {
    // Table cells being edited take the change.
    if app.table_edit.is_some() {
        app.cells_apply_style(f);
        return;
    }
    if app.text_edit.as_ref().is_some_and(|te| te.has_selection()) {
        app.text_apply_style(f);
        return;
    }
    let cmds: Vec<tracedraw_core::Command> = app
        .selected_shapes()
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path,
            } => {
                // The characters chosen with the Shape tool, else all of
                // them (#1662).
                let chosen = app.chosen_chars(s.id);
                let spans = crate::text_nodes::apply_to_chars(spans, &chosen, f.clone());
                Some(tracedraw_core::Command::SetShapeKind {
                    shape: s.id,
                    kind: ShapeKind::Text {
                        spans,
                        origin: *origin,
                        frame: *frame,
                        align: *align,
                        para: para.clone(),
                        on_path: on_path.clone(),
                    },
                })
            }
            _ => None,
        })
        .collect();
    if !cmds.is_empty() {
        match app.engine.run_batch("Text", &cmds) {
            // A macro being recorded makes the change again (#3518).
            Ok(_) => app.note_recorded(&cmds),
            Err(e) => app.status = e.to_string(),
        }
    }
}

/// Edit the paragraph style of every selected text object with `f`: the
/// paragraphs of the selection while a text is edited, else every
/// paragraph (only the settings `f` changes).
pub(crate) fn edit_paragraphs(app: &mut App, f: impl Fn(&mut ParagraphStyle)) {
    let ids: Vec<_> = app
        .selected_shapes()
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
        .map(|s| s.id)
        .collect();
    for id in ids {
        app.edit_paragraph_style(id, &f);
    }
}

/// A letter of the Arabic script (Arabic, Persian, Urdu and the other
/// languages written in it).
fn arabic_script(c: char) -> bool {
    // As code points: the panel's icon check reads every character
    // written in this file as one it draws.
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF)
}

/// Set the alignment of the selected text.
fn set_align(app: &mut App, a: TextAlign) {
    app.apply_text_align(a);
}

/// Set the direction of the selected paragraphs (#2670). Text left at
/// the start edge follows it there: left-aligned text turned right to
/// left is aligned right, and right-aligned text turned back left.
fn set_direction(app: &mut App, d: tracedraw_core::TextDirection, align: Option<TextAlign>) {
    edit_paragraphs(app, move |q| q.direction = d);
    match (d.is_right_to_left(), align) {
        (true, Some(TextAlign::Left | TextAlign::None)) => set_align(app, TextAlign::Right),
        (false, Some(TextAlign::Right)) => set_align(app, TextAlign::Left),
        _ => {}
    }
}

/// "Apply to default text": new text takes the selected text's font,
/// style, size, underline and alignment (only the ticked rows while the
/// boxes are shown), and its fill and outline through the usual question
/// about new objects' defaults.
pub(crate) fn apply_to_default(app: &mut App) {
    let Some(t) = app
        .selected_shapes()
        .into_iter()
        .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
    else {
        return;
    };
    let ShapeKind::Text { spans, .. } = &t.kind else {
        return;
    };
    let Some(sp) = spans.first() else {
        return;
    };
    let align = app
        .paragraph_style_of(&t)
        .map(|(a, _)| a)
        .unwrap_or_default();
    let all = !app.settings.text_docker_checks;
    let take = |key: &str| all || app.settings.text_docker_ticked.iter().any(|k| k == key);
    let (font, style, size, underline, alignment, fill, outline) = (
        take("font"),
        take("style"),
        take("size"),
        take("underline"),
        take("align"),
        take("fill"),
        take("outline"),
    );
    if font {
        app.text_font = sp.font_family.clone();
        app.text_default_font = sp.font_family.clone();
    }
    if style {
        app.text_bold = sp.bold;
        app.text_italic = sp.italic;
        app.text_default_bold = sp.bold;
        app.text_default_italic = sp.italic;
    }
    if size {
        // As seen: new text, not scaled, comes out the same size.
        app.text_size_pt = sp.size_pt * app.text_scale(t.id);
        app.text_default_size = app.text_size_pt;
    }
    if underline {
        app.text_underline = sp.underline.is_on();
    }
    if alignment {
        app.text_align = align;
        app.text_default_align = align;
    }
    app.status = tr("docker.text_defaults_applied");
    if fill {
        let f = sp.fill.clone().unwrap_or_else(|| t.fill.clone());
        app.request_default_change(crate::defaults::DefaultChange::Fill(f));
    } else if outline {
        app.request_default_change(crate::defaults::DefaultChange::OutlineColor(
            t.stroke.as_ref().map(|s| s.color),
        ));
    }
}

/// Draw the docker.
pub fn text_docker(app: &mut App, ui: &mut Ui) {
    // The active table cell shows as the text it holds.
    let first = app.active_cell_text_shape().or_else(|| {
        app.selected_shapes()
            .into_iter()
            .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
    });
    // With the Shape tool the property bar does not read the text fields:
    // the docker reads them itself, from the first chosen character
    // (#1662).
    if let Some(t) = first.as_ref().filter(|_| app.chosen_chars_active()) {
        app.sync_text_defaults_from(t.id);
    }
    let from = (app.settings.text_docker_from as usize).min(SECTIONS.len() - 1);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, (id, key)) in SECTIONS.iter().enumerate() {
            if picture_button(ui, i == from, &tr(key), |p, r| section_picture(p, r, id)) {
                show_from(app, i);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let checks = app.settings.text_docker_checks;
            if picture_button(ui, checks, &tr("docker.text_show_ticks"), eye_picture) {
                app.settings.text_docker_checks = !checks;
            }
            if picture_button(ui, false, &tr("docker.text_apply_default"), apply_picture) {
                apply_to_default(app);
            }
        });
    });
    ui.add_space(2.0);
    for (i, (id, key)) in SECTIONS.iter().enumerate().skip(from) {
        let (open, gear) = header(app, ui, id, &tr(key), i == 1);
        if gear {
            app.dialog = crate::ui::dialogs::Dialog::CustomHyphens(Default::default());
        }
        if open {
            ui.add_space(4.0);
            match i {
                0 => character_panel(app, ui, first.as_ref(), "docker", true, false),
                1 => paragraph_panel(app, ui, first.as_ref(), "docker", true, false),
                _ => frame_panel(app, ui, first.as_ref(), "docker", true, false),
            }
            ui.add_space(6.0);
        }
    }
    if first.is_none() {
        ui.label(
            egui::RichText::new(tr("docker.text_hint"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
    }
}

/// A fill row: an icon, the kind (none or uniform), the colour and "...".
/// Returns the fill chosen, when changed.
fn fill_row(
    ui: &mut Ui,
    id: &str,
    icon: &str,
    tip: &str,
    fill: Option<&Fill>,
    more: &mut bool,
) -> Option<Option<Fill>> {
    let mut out = None;
    let color = fill.and_then(|f| f.preview_color());
    ui.label(egui::RichText::new(icon).strong()).rich_tip(tip);
    let uniform = color.is_some();
    let names = [tr("docker.no_fill"), tr("docker.uniform_fill")];
    crate::ui::keynav::ComboBox::from_id_salt(id)
        .width(120.0)
        .selected_text(names[usize::from(uniform)].clone())
        .show_ui(ui, |ui| {
            if ui.selectable_label(!uniform, &names[0]).clicked() && uniform {
                out = Some(None);
            }
            if ui.selectable_label(uniform, &names[1]).clicked() && !uniform {
                out = Some(Some(Fill::Solid(Color::BLACK)));
            }
        })
        .response
        .rich_tip(format!("{tip}\n{}", tr("docker.text_paint_desc")));
    let mut c = color.unwrap_or(Color::BLACK);
    ui.add_enabled_ui(uniform, |ui| {
        if crate::ui::color_picker::color_button(ui, &mut c) {
            out = Some(Some(Fill::Solid(c)));
        }
    });
    if ui
        .small_button("\u{2022}\u{2022}\u{2022}")
        .rich_tip(tr("docker.more_settings"))
        .clicked()
    {
        *more = true;
    }
    out
}

/// A background colour given to characters joins the document palette
/// (and its ink the drawing), in the step that applied it (#6030).
fn remember_background(app: &mut App, c: Color) {
    app.add_ink_for(c);
    app.remember_color(c);
}

/// The style list: the faces the family has (Regular, SemiBold, Bold
/// ...), else regular, italic, bold and bold italic. A face of a weight
/// between is the family named with its weight, so the list shows
/// "SemiBold" for "Titillium Web SemiBold", never Bold (#892). True when
/// the style changed.
fn style_list(app: &mut App, ui: &mut Ui, salt: &str) -> bool {
    let font = app.text_font.clone();
    let base = tracedraw_text::split_weight(&font).map_or(font.as_str(), |(b, _)| b);
    let faces = app
        .font_previews
        .info(base)
        .map(|i| i.faces)
        .unwrap_or_default();
    let now = (font.clone(), app.text_bold, app.text_italic);
    let picks: Vec<(String, (String, bool, bool))> = faces
        .iter()
        .map(|f| (f.name.clone(), tracedraw_text::face_family(base, f)))
        .collect();
    let shown = style_name(&picks, &now);
    let mut changed = false;
    crate::ui::keynav::ComboBox::from_id_salt(format!("{salt}_text_style"))
        .width(110.0)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            let mut chosen = None;
            if picks.is_empty() {
                for (b, i, key) in STYLES {
                    let on = app.text_bold == b && app.text_italic == i;
                    if ui.selectable_label(on, tr(key)).clicked() {
                        chosen = Some((font.clone(), b, i));
                    }
                }
            } else {
                for (name, pick) in &picks {
                    if ui.selectable_label(*pick == now, name).clicked() {
                        chosen = Some(pick.clone());
                    }
                }
            }
            if let Some((family, bold, italic)) = chosen {
                if family != app.text_font {
                    app.text_font = family;
                }
                app.text_bold = bold;
                app.text_italic = italic;
                changed = true;
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed("docker.font_style"));
    changed
}

/// The style the list shows for the text settings `now` (family, bold,
/// italic) among a family's faces and the names text gives them: the
/// face's own name, else the weight a family name ends in ("SemiBold"),
/// else regular, italic, bold or bold italic.
fn style_name(picks: &[(String, (String, bool, bool))], now: &(String, bool, bool)) -> String {
    if let Some((name, _)) = picks.iter().find(|(_, p)| p == now) {
        return name.clone();
    }
    let (family, bold, italic) = now;
    if let Some(weight) = tracedraw_text::weight_suffix(family).filter(|_| !*bold) {
        return if *italic {
            format!("{weight} {}", tr("docker.style_italic"))
        } else {
            weight.to_string()
        };
    }
    let idx = STYLES
        .iter()
        .position(|(b, i, _)| b == bold && i == italic)
        .unwrap_or(0);
    tr(STYLES[idx].2)
}

/// The Character width picture (#2190): an A over a line with an arrow
/// head at each end, drawn, so no font needs an arrow.
pub(crate) fn char_width_icon(ui: &mut Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    let p = ui.painter();
    let color = ui.visuals().text_color();
    p.text(
        rect.center_top() + egui::vec2(0.0, 1.0),
        egui::Align2::CENTER_TOP,
        "A",
        egui::FontId::proportional(11.0),
        color,
    );
    let y = rect.bottom() - 3.5;
    let (l, r) = (rect.left() + 1.5, rect.right() - 1.5);
    let stroke = egui::Stroke::new(1.0, color);
    p.line_segment([egui::pos2(l, y), egui::pos2(r, y)], stroke);
    for (tip, dir) in [(l, 1.0), (r, -1.0)] {
        for dy in [-2.5, 2.5] {
            p.line_segment(
                [egui::pos2(tip, y), egui::pos2(tip + dir * 2.5, y + dy)],
                stroke,
            );
        }
    }
    resp
}

/// The character widths a field takes (#2190), percent.
pub(crate) const CHAR_WIDTH_RANGE: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

/// The underline and strikethrough style lists' usual width.
const LINE_STYLE_LIST_W: f32 = 150.0;

pub(crate) fn character_panel(
    app: &mut App,
    ui: &mut Ui,
    first: Option<&tracedraw_core::Shape>,
    salt: &str,
    show_checks: bool,
    force_expanded: bool,
) {
    // The character at the caret, the first one chosen with the Shape
    // tool, else the text's first (#1662).
    let span = first.and_then(|t| app.shown_span(t));
    let mut changed = false;
    ui.horizontal(|ui| {
        let w = ui.available_width()
            - if show_checks && app.settings.text_docker_checks {
                CHECK_W + 6.0
            } else {
                0.0
            };
        changed |= crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("toolbar.font"), |ui| {
            crate::ui::font_list::text_font_list(
                app,
                ui,
                &format!("{salt}_text_font"),
                w.max(120.0),
            )
        });
        row_check_when(app, ui, "font", show_checks);
    });
    ui.horizontal(|ui| {
        changed |= style_list(app, ui, salt);
        row_check_when(app, ui, "style", show_checks);
        changed |= crate::ui::toolbar::text_size_list(app, ui);
        // The axes of a variable font, beside its size (#870).
        font_axes_button(app, ui, salt);
        row_check_when(app, ui, "size", show_checks);
    });
    if changed {
        app.apply_text_style();
    }
    // Range kerning and underline.
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("AV").strong().size(11.0))
            .rich_tip(tr("docker.tracking"));
        let mut kern = span.as_ref().map_or(0.0, |s| s.tracking_pct);
        let enabled = span.is_some();
        let mut kc = false;
        ui.add_enabled_ui(enabled, |ui| {
            kc = number(ui, &mut kern, -50.0..=200.0, " %");
        });
        if kc {
            edit_spans(app, move |sp| sp.tracking_pct = kern);
        }
        row_check_when(app, ui, "kerning", show_checks);
        // The underline style (#1209); with no text selected, the list
        // sets whether new text is underlined.
        let style = span
            .as_ref()
            .map_or(LineStyle::from(app.text_underline), |s| s.underline);
        ui.label(egui::RichText::new("U").underline().size(14.0))
            .rich_tip(crate::ui::tips::pair(
                "toolbar.underline",
                "toolbar.underline_desc",
            ));
        // The list takes what the row leaves after Strikethrough (and
        // its tick), up to its usual width, so the row keeps to a docker
        // that leaves its scroll bar a strip (#5995).
        let after = 26.0
            + ui.spacing().item_spacing.x
            + if show_checks && app.settings.text_docker_checks {
                CHECK_W + 6.0
            } else {
                0.0
            };
        let list_w = (ui.available_width() - after - ui.spacing().item_spacing.x)
            .clamp(110.0, LINE_STYLE_LIST_W);
        if let Some(picked) = line_style_list(
            ui,
            &format!("{salt}_underline"),
            style,
            "toolbar.underline",
            list_w,
        ) {
            app.text_underline = picked.is_on();
            if span.is_some() {
                edit_spans(app, move |sp| sp.underline = picked);
            }
        }
        // Strikethrough beside Underline, as on the text bar (#1022): on
        // for any strike line style (#1209), a click switches between
        // none and a single thin line.
        let on = span
            .as_ref()
            .map_or(app.text_strikethrough, |s| s.strikethrough.is_on());
        if ui
            .add_sized(
                [26.0, 22.0],
                egui::Button::selectable(on, egui::RichText::new("S").strikethrough().size(14.0)),
            )
            .rich_tip(tr("toolbar.strikethrough"))
            .clicked()
        {
            app.text_strikethrough = !on;
            let s = LineStyle::from(!on);
            if span.is_some() {
                edit_spans(app, move |sp| sp.strikethrough = s);
            }
        }
        row_check_when(app, ui, "underline", show_checks);
    });
    // The underline's place and width (#4674), under its style while the
    // selected text is underlined.
    if let Some(sp) = span.as_ref().filter(|s| s.underline.is_on()) {
        let adjust = sp.underline_adjust.unwrap_or_default();
        ui.horizontal(|ui| {
            let (mut off, mut thick) = (adjust.offset_pct, adjust.thickness_pct);
            ui.label(tr("docker.underline_offset"))
                .rich_tip(tr("docker.underline_offset_tip"));
            let oc = number(ui, &mut off, -100.0..=100.0, " %");
            ui.label(tr("docker.underline_thickness"))
                .rich_tip(tr("docker.underline_thickness_tip"));
            let tc = number(ui, &mut thick, 10.0..=1000.0, " %");
            if oc || tc {
                let set = tracedraw_core::UnderlineAdjust {
                    offset_pct: off,
                    thickness_pct: thick,
                }
                .or_none();
                edit_spans(app, move |sp| sp.underline_adjust = set);
            }
        });
    }
    // Character width (#2190): the letters narrowed or widened, their
    // height kept.
    ui.horizontal(|ui| {
        char_width_icon(ui).rich_tip(crate::ui::tips::keyed("docker.char_width"));
        let mut width = span.as_ref().map_or(100.0, |s| s.width_pct);
        let mut wc = false;
        ui.add_enabled_ui(span.is_some(), |ui| {
            wc = number(ui, &mut width, CHAR_WIDTH_RANGE, " %");
        });
        if wc {
            edit_spans(app, move |sp| sp.width_pct = width);
        }
    });
    // Text fill, background and outline.
    let mut more_fill = false;
    let text_fill = first.map(|t| {
        span.as_ref()
            .and_then(|s| s.fill.clone())
            .unwrap_or_else(|| t.fill.clone())
    });
    ui.horizontal(|ui| {
        if let Some(f) = fill_row(
            ui,
            &format!("{salt}_text_fill"),
            "A",
            &tr("docker.text_fill"),
            text_fill.as_ref(),
            &mut more_fill,
        ) {
            // Dragging in the picker: one step, and the colour joins the
            // document palette on release, not every shade passed over
            // (#4869).
            let live = app.live_fill.is_some() || ui.input(|i| i.pointer.any_down());
            set_text_fill(app, f, live);
        }
        row_check_when(app, ui, "fill", show_checks);
    });
    let mut more_bg = false;
    let bg = span.as_ref().and_then(|s| s.background.clone());
    // The characters' background colour joins the document palette like
    // the other colours applied (#6030), once the picker is let go.
    let bg_pending = egui::Id::new("text_background_palette_pending");
    if !ui.input(|i| i.pointer.any_down()) {
        if let Some(c) = ui.data_mut(|d| d.remove_temp::<Option<Color>>(bg_pending)).flatten() {
            remember_background(app, c);
        }
    }
    ui.horizontal(|ui| {
        if let Some(f) = fill_row(
            ui,
            &format!("{salt}_text_background"),
            "ab",
            &tr("docker.text_background"),
            bg.as_ref(),
            &mut more_bg,
        ) {
            // The colour Text > Highlight puts behind characters (#5619).
            let solid = match &f {
                Some(tracedraw_core::Fill::Solid(c)) => Some(*c),
                _ => None,
            };
            if let Some(c) = solid {
                app.settings.highlight_color = c;
            }
            edit_spans(app, move |sp| sp.background = f.clone());
            if let Some(c) = solid {
                if ui.input(|i| i.pointer.any_down()) {
                    ui.data_mut(|d| d.insert_temp(bg_pending, Some(c)));
                } else {
                    remember_background(app, c);
                }
            }
        }
        row_check_when(app, ui, "background", show_checks);
    });
    if more_fill || more_bg {
        app.open_fill_editor();
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("A").strong().color(Tokens::text_dim()))
            .rich_tip(tr("docker.text_outline"));
        // Table cells being edited: the outline goes to their characters,
        // never to the cell borders (#6801).
        let in_cells = app.table_edit.is_some();
        let char_scoped = in_cells || app.text_selection_active() || app.chosen_chars_active();
        let stroke = if char_scoped {
            match span.as_ref().and_then(|s| s.outline.clone()) {
                Some(o) => (o.width > 0.0).then_some(o),
                None => first.and_then(|t| t.stroke.clone()),
            }
        } else {
            first.and_then(|t| t.stroke.clone())
        };
        let mut pt = stroke.as_ref().map_or(0.0, |s| s.width * 72.0 / 25.4);
        crate::ui::keynav::ComboBox::from_id_salt(format!("{salt}_text_outline"))
            .width(108.0)
            .selected_text(if stroke.is_some() {
                width_name((pt * 1000.0).round() / 1000.0)
            } else {
                width_name(0.0)
            })
            .show_ui(ui, |ui| {
                for w in OUTLINE_WIDTHS_PT {
                    if ui
                        .selectable_label((w - pt).abs() < 1e-3, width_name(w))
                        .clicked()
                    {
                        if in_cells {
                            cells_outline_width(app, w * 25.4 / 72.0);
                        } else if w <= 0.0 {
                            app.apply_outline_color(None);
                        } else {
                            app.apply_outline_width(w * 25.4 / 72.0);
                        }
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "docker.text_outline",
                "docker.text_outline_width_desc",
            ));
        if ui
            .add(
                egui::DragValue::new(&mut pt)
                    .range(0.0..=40.0)
                    .speed(0.05)
                    .max_decimals(2)
                    .suffix(" pt"),
            )
            .rich_tip(tr("docker.text_outline_width_desc"))
            .changed()
        {
            if in_cells {
                cells_outline_width(app, pt * 25.4 / 72.0);
            } else if pt <= 0.0 && !char_scoped {
                app.apply_outline_color(None);
            } else {
                app.apply_outline_width(pt * 25.4 / 72.0);
            }
        }
        let mut c = stroke.as_ref().map_or(app.current_colors.1, |s| s.color);
        if crate::ui::color_picker::color_button(ui, &mut c) {
            // Dragging in the picker: one step, and the colour joins the
            // document palette on release, not every shade passed over
            // (#6030).
            if in_cells {
                cells_outline_color(app, c);
            } else if app.live_stroke.is_some() || ui.input(|i| i.pointer.any_down()) {
                app.apply_outline_color_live(c);
            } else {
                app.apply_outline_color(Some(c));
            }
        }
        if ui
            .small_button("\u{2022}\u{2022}\u{2022}")
            .rich_tip(tr("docker.more_settings"))
            .clicked()
        {
            app.open_outline_editor();
        }
        row_check_when(app, ui, "outline", show_checks);
    });
    // The everyday controls alone: the rest goes in a fold the caller
    // puts after the paragraph (#5135).
    if everyday(ui.ctx()) {
        return;
    }
    if !force_expanded && !expander(ui, "character") {
        return;
    }
    let Some(sp) = span else {
        return;
    };
    character_more(app, ui, &sp, first, salt);
}

/// The Character section's less used settings: the offsets and angle,
/// the styles, the OpenType features and the font's axes.
fn character_more(
    app: &mut App,
    ui: &mut Ui,
    sp: &TextSpan,
    first: Option<&Shape>,
    salt: &str,
) {
    // Character offsets and angle: the selected characters while editing,
    // else every character.
    ui.horizontal_wrapped(|ui| {
        crate::ui::propbar::char_offset_part(app, ui);
    });
    character_styles(app, ui, sp, first, salt);
    feature_buttons(app, ui, sp);
    font_axes(app, ui, sp);
}

/// [`character_more`] for `first`, on its own: the Properties panel's
/// fold of advanced character settings with the everyday text controls
/// first (#5135).
pub(crate) fn character_advanced(
    app: &mut App,
    ui: &mut Ui,
    first: Option<&tracedraw_core::Shape>,
    salt: &str,
) {
    let Some(sp) = first.and_then(|t| app.shown_span(t)) else {
        return;
    };
    character_more(app, ui, &sp, first, salt);
}

fn everyday_id() -> egui::Id {
    egui::Id::new("text_docker_everyday")
}

/// Set while the Properties panel draws a text's everyday controls
/// (#5135): [`character_panel`] then stops after the paint rows.
pub(crate) fn set_everyday(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(everyday_id(), on));
}

fn everyday(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(everyday_id()).unwrap_or(false))
}

/// The OpenType feature buttons of the Character section (#1201), in
/// their order: the feature's tag and the key of its name (the tip's
/// second line is the `_desc` of the key).
pub(crate) const FEATURE_BUTTONS: [(&str, &str); 13] = [
    ("liga", "docker.ligatures"),
    ("dlig", "docker.discretionary_ligatures"),
    ("smcp", "docker.small_caps"),
    ("c2sc", "docker.caps_to_small_caps"),
    ("case", "docker.case_forms"),
    ("lnum", "docker.lining_nums"),
    ("onum", "docker.oldstyle_nums"),
    ("tnum", "docker.tabular_nums"),
    ("frac", "docker.fractions"),
    ("ordn", "docker.ordinals"),
    ("zero", "docker.slashed_zero"),
    ("salt", "docker.stylistic_alternates"),
    ("swsh", "docker.swash"),
];

/// The stylistic sets among a font's features `has` (ss01 to ss20), with
/// their numbers, in order (#4893).
pub(crate) fn stylistic_sets(has: &[String]) -> Vec<(String, u8)> {
    let mut sets: Vec<(String, u8)> = has
        .iter()
        .filter_map(|f| {
            let n: u8 = f.strip_prefix("ss")?.parse().ok()?;
            (f.len() == 4 && (1..=20).contains(&n)).then(|| (f.clone(), n))
        })
        .collect();
    sets.sort_by_key(|(_, n)| *n);
    sets.dedup();
    sets
}

/// Features of which only one is drawn at a time: turning one on turns
/// the other off.
const EXCLUSIVE_FEATURES: [(&str, &str); 1] = [("lnum", "onum")];

/// The OpenType features of the font the span `sp` is drawn with (cached
/// for the fonts as they are now, like [`axes_of`]).
fn features_of(ctx: &egui::Context, sp: &TextSpan) -> std::sync::Arc<Vec<String>> {
    let fonts = tracedraw_text::fonts();
    let id = egui::Id::new((
        "font_features",
        &sp.font_family,
        sp.bold,
        sp.italic,
        fonts.generation(),
    ));
    if let Some(f) = ctx.data(|d| d.get_temp::<std::sync::Arc<Vec<String>>>(id)) {
        return f;
    }
    let f = std::sync::Arc::new(fonts.face_features(&sp.font_family, sp.bold, sp.italic));
    ctx.data_mut(|d| d.insert_temp(id, f.clone()));
    f
}

/// The OpenType features of the font `sp` is drawn with, for the
/// OpenType button beside a text selection (#5127).
pub(crate) fn font_features(ctx: &egui::Context, sp: &TextSpan) -> std::sync::Arc<Vec<String>> {
    features_of(ctx, sp)
}

/// Turn the OpenType feature `tag` on or off on the selected characters
/// (one undo step), turning off the feature it excludes (lining and
/// old-style figures) as the Character section's buttons do (#5127).
pub(crate) fn set_feature_on_selection(app: &mut App, tag: &str, on: bool) {
    let tag = tag.to_string();
    let off: Vec<&'static str> = EXCLUSIVE_FEATURES
        .iter()
        .filter_map(|(a, b)| match (tag == *a, tag == *b) {
            (true, _) => Some(*b),
            (_, true) => Some(*a),
            _ => None,
        })
        .collect();
    edit_spans(app, move |s| {
        s.set_feature(&tag, Some(on));
        if on {
            for other in &off {
                s.set_feature(other, None);
            }
        }
    });
}

/// A button label of two parts: `big` at the label size and `small`
/// after it, smaller, aligned at `valign` (a superscript, a small
/// capital, an old-style figure).
fn two_part_label(big: &str, small: &str, valign: egui::Align) -> egui::WidgetText {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    job.append(
        big,
        0.0,
        TextFormat {
            font_id: egui::FontId::proportional(13.0),
            color: Color32::PLACEHOLDER,
            ..Default::default()
        },
    );
    job.append(
        small,
        0.0,
        TextFormat {
            font_id: egui::FontId::proportional(8.5),
            color: Color32::PLACEHOLDER,
            valign,
            ..Default::default()
        },
    );
    egui::WidgetText::LayoutJob(job.into())
}

/// The picture on a feature button: letters that show what the feature
/// does, all in the bundled interface fonts.
fn feature_label(tag: &str) -> egui::WidgetText {
    match tag {
        "liga" => egui::RichText::new("fi").size(13.0).into(),
        "dlig" => egui::RichText::new("st").size(13.0).into(),
        "smcp" => two_part_label("A", "B", egui::Align::BOTTOM),
        "c2sc" => egui::RichText::new("AB").size(9.5).into(),
        "case" => egui::RichText::new("(A)").size(13.0).into(),
        "lnum" => egui::RichText::new("12").size(13.0).into(),
        "onum" => two_part_label("1", "2", egui::Align::BOTTOM),
        "tnum" => egui::RichText::new("00").monospace().size(13.0).into(),
        "frac" => two_part_label("1/", "2", egui::Align::BOTTOM),
        "ordn" => two_part_label("1", "st", egui::Align::TOP),
        "zero" => egui::RichText::new("\u{d8}").size(13.0).into(),
        "salt" => egui::RichText::new("alt").size(11.0).into(),
        "swsh" => egui::RichText::new("Sw").size(13.0).italics().into(),
        "sups" => two_part_label("x", "2", egui::Align::TOP),
        "subs" => two_part_label("x", "2", egui::Align::BOTTOM),
        other => egui::RichText::new(other).size(11.0).into(),
    }
}

/// Where the feature button `tag` was drawn last, for tests.
#[cfg(test)]
pub(crate) fn feature_button_rect(ctx: &egui::Context, tag: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new(("feature_button_rect", tag.to_string()))))
}

/// One small toggle of the OpenType row: enabled only when the font has
/// the feature; a tip names it with what it does, or says the font lacks
/// it. Returns true when it was clicked.
fn feature_button(ui: &mut Ui, tag: &str, key: &str, on: bool, has: bool) -> bool {
    let resp = ui.add_enabled(
        has,
        egui::Button::selectable(on && has, feature_label(tag)).min_size(Vec2::new(26.0, 22.0)),
    );
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("feature_button_rect", tag.to_string())),
            resp.rect,
        )
    });
    let mut resp = resp.rich_tip(crate::ui::tips::keyed(key));
    if !has {
        resp = resp.rich_disabled_tip(crate::i18n::trf(
            "docker.feature_missing",
            &[("feature", &tr(key))],
        ));
    }
    resp.clicked()
}

/// The OpenType row of the Character section (#1201): a button for each
/// of [`FEATURE_BUTTONS`], then Superscript and Subscript. A feature the
/// shaper applies by itself (ligatures) shows on while the font has it
/// and the text has not switched it off; a click switches it off
/// ("-liga" in `TextSpan::features`). The others show on when the text
/// turns them on. Each click is one undo step on the selected text.
fn feature_buttons(app: &mut App, ui: &mut Ui, sp: &TextSpan) {
    let has = features_of(ui.ctx(), sp);
    // Wrapped, so the buttons never widen the docker.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.label(tr("docker.opentype"));
        for (tag, key) in FEATURE_BUTTONS {
            let font_has = has.iter().any(|f| f == tag);
            let on = sp.feature_on(tag);
            if feature_button(ui, tag, key, on, font_has) {
                let setting = Some(!on);
                let off: Vec<&'static str> = EXCLUSIVE_FEATURES
                    .iter()
                    .filter_map(|(a, b)| match (tag == *a, tag == *b) {
                        (true, _) => Some(*b),
                        (_, true) => Some(*a),
                        _ => None,
                    })
                    .collect();
                edit_spans(app, move |s| {
                    s.set_feature(tag, setting);
                    if setting == Some(true) {
                        for other in &off {
                            s.set_feature(other, None);
                        }
                    }
                });
            }
        }
        // The stylistic sets the font has (ss01 to ss20), each a numbered
        // toggle (#4893).
        let sets = stylistic_sets(&has);
        if !sets.is_empty() {
            ui.add_space(6.0);
            ui.label(tr("docker.stylistic_sets"))
                .rich_tip(crate::ui::tips::keyed("docker.stylistic_sets"));
            for (tag, n) in sets {
                let on = sp.feature_on(&tag);
                let name = crate::i18n::trf("docker.stylistic_set", &[("n", &n.to_string())]);
                if ui
                    .add(
                        egui::Button::selectable(on, egui::RichText::new(n.to_string()).size(11.0))
                            .min_size(Vec2::new(22.0, 22.0)),
                    )
                    .rich_tip(format!("{name}\n{}", tr("docker.stylistic_sets_desc")))
                    .clicked()
                {
                    let setting = Some(!on);
                    edit_spans(app, move |s| s.set_feature(&tag, setting));
                }
            }
        }
        ui.add_space(6.0);
        for (position, key) in [
            (
                tracedraw_core::TextPosition::Superscript,
                "docker.superscript",
            ),
            (tracedraw_core::TextPosition::Subscript, "docker.subscript"),
        ] {
            let tag = position.feature().unwrap_or("sups");
            let on = sp.position == position;
            if feature_button(ui, tag, key, on, true) {
                let target = if on {
                    tracedraw_core::TextPosition::Normal
                } else {
                    position
                };
                edit_spans(app, move |s| s.position = target);
            }
        }
    });
}

/// The name of an underline or strike line style (#1209).
pub(crate) fn line_style_name(s: LineStyle) -> String {
    tr(match s {
        LineStyle::None => "docker.line_none",
        LineStyle::SingleThin => "docker.line_single_thin",
        LineStyle::SingleThick => "docker.line_single_thick",
        LineStyle::DoubleThin => "docker.line_double_thin",
        LineStyle::SingleThinWord => "docker.line_single_thin_word",
        LineStyle::SingleThickWord => "docker.line_single_thick_word",
        LineStyle::DoubleThinWord => "docker.line_double_thin_word",
    })
}

/// A list of the line styles (#1209) showing `current`, with the tip of
/// `tip_key`; the style picked, if one was.
fn line_style_list(
    ui: &mut Ui,
    id: &str,
    current: LineStyle,
    tip_key: &str,
    width: f32,
) -> Option<LineStyle> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(line_style_name(current))
        .show_ui(ui, |ui| {
            for s in LineStyle::ALL {
                if ui
                    .selectable_label(s == current, line_style_name(s))
                    .clicked()
                    && s != current
                {
                    picked = Some(s);
                }
            }
        })
        .response
        .rich_tip(crate::ui::tips::pair(tip_key, &format!("{tip_key}_desc")));
    picked
}

/// Where the control `name` of the character styles was drawn last, for
/// tests.
#[cfg(test)]
pub(crate) fn style_control_rect(ctx: &egui::Context, name: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new(("style_control_rect", name.to_string()))))
}

#[cfg(test)]
fn record_style_control(ui: &Ui, name: &str, rect: Rect) {
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("style_control_rect", name.to_string())),
            rect,
        )
    });
}

#[cfg(not(test))]
fn record_style_control(_ui: &Ui, _name: &str, _rect: Rect) {}

/// The character styles of the Character expander (#1209): the strike
/// line list, the All caps and Enclosed buttons and the two overprint
/// boxes. Each change is one undo step on the selected text; an overprint
/// box set as the object's overprint leaves the characters following
/// the object.
fn character_styles(app: &mut App, ui: &mut Ui, sp: &TextSpan, first: Option<&Shape>, salt: &str) {
    ui.horizontal(|ui| {
        ui.label(tr("docker.strikethrough"));
        if let Some(picked) = line_style_list(
            ui,
            &format!("{salt}_strikethrough"),
            sp.strikethrough,
            "docker.strikethrough",
            LINE_STYLE_LIST_W,
        ) {
            edit_spans(app, move |s| s.strikethrough = picked);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let caps = ui
            .add(
                egui::Button::selectable(sp.all_caps, egui::RichText::new("AB").size(12.0))
                    .min_size(Vec2::new(26.0, 22.0)),
            )
            .rich_tip(crate::ui::tips::keyed("docker.all_caps"));
        record_style_control(ui, "all_caps", caps.rect);
        if caps.clicked() {
            let on = !sp.all_caps;
            edit_spans(app, move |s| s.all_caps = on);
        }
        let enclosed = ui
            .add(
                egui::Button::selectable(sp.enclosed, egui::RichText::new("A").size(11.0))
                    .min_size(Vec2::new(26.0, 22.0)),
            )
            .rich_tip(crate::ui::tips::keyed("docker.enclosed"));
        // The ring of the enclosed button, round its letter.
        ui.painter().circle_stroke(
            enclosed.rect.center(),
            8.0,
            Stroke::new(1.0, ui.visuals().text_color()),
        );
        record_style_control(ui, "enclosed", enclosed.rect);
        if enclosed.clicked() {
            let on = !sp.enclosed;
            edit_spans(app, move |s| s.enclosed = on);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let object_fill = first.is_some_and(|t| t.overprint_fill);
        let object_outline = first.is_some_and(|t| t.overprint_outline);
        let mut fill = sp.overprint_fill.unwrap_or(object_fill);
        let resp = ui
            .checkbox(&mut fill, tr("docker.overprint_fill"))
            .rich_tip(crate::ui::tips::keyed("docker.overprint_fill"));
        record_style_control(ui, "overprint_fill", resp.rect);
        if resp.changed() {
            let v = (fill != object_fill).then_some(fill);
            edit_spans(app, move |s| s.overprint_fill = v);
        }
        let mut outline = sp.overprint_outline.unwrap_or(object_outline);
        let resp = ui
            .checkbox(&mut outline, tr("docker.overprint_outline"))
            .rich_tip(crate::ui::tips::keyed("docker.overprint_outline"));
        record_style_control(ui, "overprint_outline", resp.rect);
        if resp.changed() {
            let v = (outline != object_outline).then_some(outline);
            edit_spans(app, move |s| s.overprint_outline = v);
        }
    });
}

/// The axes of a variable font (cached for the fonts as they are now).
fn axes_of(ctx: &egui::Context, sp: &TextSpan) -> Vec<tracedraw_text::VariationAxis> {
    let fonts = tracedraw_text::fonts();
    let id = egui::Id::new((
        "font_axes",
        &sp.font_family,
        sp.bold,
        sp.italic,
        fonts.generation(),
    ));
    if let Some(axes) = ctx.data(|d| d.get_temp::<Vec<tracedraw_text::VariationAxis>>(id)) {
        return axes;
    }
    let axes: Vec<tracedraw_text::VariationAxis> = fonts
        .variation_axes(&sp.font_family, sp.bold, sp.italic)
        .into_iter()
        .filter(|a| !a.hidden && a.max > a.min)
        .collect();
    ctx.data_mut(|d| d.insert_temp(id, axes.clone()));
    axes
}

/// An axis's name: the registered axes in the interface language, the
/// others as the font names them.
fn axis_name(axis: &tracedraw_text::VariationAxis) -> String {
    match axis.tag.as_str() {
        "wght" => tr("docker.axis_wght"),
        "wdth" => tr("docker.axis_wdth"),
        "slnt" => tr("docker.axis_slnt"),
        "ital" => tr("docker.axis_ital"),
        "opsz" => tr("docker.axis_opsz"),
        _ => axis.name.clone(),
    }
}

/// The axes of the selected text's variable font (#870): a slider for
/// each (weight, width, slant, optical size and the font's own axes),
/// showing the value set on the text or, with none set, the one its
/// weight and slant give. The text follows a slider while it is dragged;
/// releasing it (or typing a value) sets the value on the selected
/// characters, one undo step; Default axes takes every value off again.
/// Nothing shows for a static font.
fn font_axes(app: &mut App, ui: &mut Ui, sp: &TextSpan) {
    let axes = axes_of(ui.ctx(), sp);
    if axes.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(tr("docker.font_axes"))
            .rich_tip(tr("docker.font_axes_tip"));
        if ui
            .add_enabled(
                !sp.variations.is_empty(),
                crate::ui::btn_icons::Ib::new("docker.font_axes_reset").small(),
            )
            .clicked()
        {
            edit_spans(app, |s| s.variations.clear());
        }
    });
    for axis in &axes {
        ui.horizontal(|ui| {
            ui.add_sized([72.0, 18.0], egui::Label::new(axis_name(axis)).truncate())
                .rich_tip(&axis.tag);
            let id = ui.id().with(("font_axis", &axis.tag));
            let held = sp
                .variation(&axis.tag)
                .map_or(axis.auto, |v| v.clamp(axis.min, axis.max));
            let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(held);
            let step = if axis.max - axis.min > 20.0 { 1.0 } else { 0.1 };
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
            let r = ui.add(crate::ui::Slider::new(&mut v, axis.min..=axis.max).step_by(step));
            if r.dragged() {
                ui.data_mut(|d| d.insert_temp(id, v));
                if r.changed() {
                    preview_axis(app, &axis.tag, v);
                }
            }
            if r.drag_stopped() || r.changed() && !r.dragged() {
                ui.data_mut(|d| d.remove::<f64>(id));
                set_axis(app, &axis.tag, v);
            }
        });
    }
}

/// Show the selected text with `tag` at `v` while its slider is dragged
/// (#870): a preview the history does not keep, replaced at each value.
fn preview_axis(app: &mut App, tag: &str, v: f64) {
    end_axis_preview(app);
    app.engine.begin_preview();
    app.live_axis = true;
    let tag = tag.to_string();
    edit_spans(app, move |s| s.set_variation(&tag, Some(v)));
}

/// Set `tag` to `v` on the selected text, one undo step, the preview of
/// a drag taken back first.
fn set_axis(app: &mut App, tag: &str, v: f64) {
    end_axis_preview(app);
    let tag = tag.to_string();
    edit_spans(app, move |s| s.set_variation(&tag, Some(v)));
}

/// The text as it was before an axis slider was dragged.
fn end_axis_preview(app: &mut App) {
    if std::mem::take(&mut app.live_axis) {
        app.engine.withdraw_preview();
    }
}

/// The first span of the selected text, or of the text being edited:
/// the font whose axes the axes button offers (#870).
pub(crate) fn selected_text_span(app: &App) -> Option<TextSpan> {
    app.selected_shapes().iter().find_map(|s| match &s.kind {
        ShapeKind::Text { spans, .. } => spans.first().cloned(),
        _ => None,
    })
}

/// Where the axes button of the bar or docker `salt` was drawn last, for
/// tests.
#[cfg(test)]
pub(crate) fn font_axes_button_rect(ctx: &egui::Context, salt: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new(("font_axes_button_rect", salt))))
}

/// Where the axes popup of the bar or docker `salt` was drawn last, for
/// tests.
#[cfg(test)]
pub(crate) fn font_axes_popup_rect(ctx: &egui::Context, salt: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new(("font_axes_popup_rect", salt))))
}

/// The popup of the axes button whose id is `id`.
fn font_axes_popup_id(id: egui::Id) -> egui::Id {
    id.with("popup")
}

/// The button beside the font size that opens the axis sliders of the
/// selected text's variable font in a small window under it (#870): the
/// same sliders as the Character section. It is enabled only when that
/// font has axes; its tip says why when it is not.
pub(crate) fn font_axes_button(app: &mut App, ui: &mut Ui, salt: &str) {
    use crate::ui::tips::RichTip;
    let span = selected_text_span(app);
    let enabled = span
        .as_ref()
        .is_some_and(|sp| !axes_of(ui.ctx(), sp).is_empty());
    // Salted with the bar's id too: the property bar and the Text
    // toolbar can both show one.
    let id = ui.make_persistent_id(("font_axes_button", salt));
    let popup_id = font_axes_popup_id(id);
    let ctx = ui.ctx().clone();
    let open = egui::Popup::is_id_open(&ctx, popup_id);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::hover());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    #[cfg(test)]
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(("font_axes_button_rect", salt)), rect));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if open {
            painter.rect_filled(rect, 2.0, Tokens::tool_active());
        } else if enabled && resp.hovered() {
            painter.rect_filled(rect, 2.0, Tokens::tool_hover());
        }
        let color = if enabled {
            Tokens::icon()
        } else {
            Tokens::text_dim().gamma_multiply(0.6)
        };
        // A letter over a slider.
        painter.text(
            rect.center() - Vec2::new(0.0, 3.0),
            egui::Align2::CENTER_CENTER,
            "A",
            egui::FontId::proportional(13.0),
            color,
        );
        let y = rect.bottom() - 5.0;
        painter.line_segment(
            [
                egui::pos2(rect.left() + 4.0, y),
                egui::pos2(rect.right() - 4.0, y),
            ],
            Stroke::new(1.0, color),
        );
        painter.circle_filled(egui::pos2(rect.center().x + 3.0, y), 2.5, color);
    }
    let why = if enabled {
        "toolbar.font_axes_desc"
    } else {
        "toolbar.font_axes_none"
    };
    let resp = resp.rich_tip(format!("{}\n{}", tr("toolbar.font_axes"), tr(why)));
    if resp.clicked() {
        egui::Popup::toggle_id(&ctx, popup_id);
    }
    if !enabled && open {
        egui::Popup::close_id(&ctx, popup_id);
    }
    let Some(sp) = span.filter(|_| enabled) else {
        return;
    };
    let _shown = egui::Popup::new(popup_id, ctx.clone(), resp.rect, ui.layer_id())
        .open_memory(None)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(280.0)
        .show(|ui| {
            ui.set_width(280.0);
            font_axes(app, ui, &sp);
        });
    #[cfg(test)]
    if let Some(r) = _shown {
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new(("font_axes_popup_rect", salt)),
                r.response.rect,
            )
        });
    }
}

/// The outline width (mm) of the characters of the table cells being
/// edited (the selected ones, else the whole cell), keeping their colour;
/// 0 takes their outline off. The cell borders keep theirs (#6801).
pub(crate) fn cells_outline_width(app: &mut App, width: f64) {
    app.cells_apply_style(move |sp| {
        let mut st = sp
            .outline
            .clone()
            .filter(|o| o.width > 0.0)
            .unwrap_or_default();
        st.width = width.max(0.0);
        sp.outline = Some(st);
    });
}

/// The outline colour of the characters of the table cells being edited,
/// keeping their width (the default pen's when they have no outline). The
/// cell borders keep theirs (#6801).
pub(crate) fn cells_outline_color(app: &mut App, color: Color) {
    app.cells_apply_style(move |sp| {
        let mut st = sp
            .outline
            .clone()
            .filter(|o| o.width > 0.0)
            .unwrap_or_default();
        st.color = color;
        sp.outline = Some(st);
    });
}

/// The text fill: the selected characters' colour while editing (or the
/// characters chosen with the Shape tool), else the text objects' fill
/// (span colours give way to it).
fn set_text_fill(app: &mut App, fill: Option<Fill>, live: bool) {
    if app.table_edit.is_some() {
        let f = Some(fill.unwrap_or(Fill::None));
        app.cells_apply_style(move |sp| sp.fill = f.clone());
        return;
    }
    let solid = matches!(fill, Some(Fill::Solid(_)));
    if app.text_selection_active() || app.chosen_chars_active() {
        if live && solid {
            app.apply_fill_live(fill.unwrap_or(Fill::None));
        } else {
            app.apply_fill(fill.unwrap_or(Fill::None));
        }
        return;
    }
    let has_span_fills = app.selected_shapes().iter().any(|s| match &s.kind {
        ShapeKind::Text { spans, .. } => spans.iter().any(|sp| sp.fill.is_some()),
        _ => false,
    });
    if has_span_fills {
        edit_spans(app, |sp| sp.fill = None);
    }
    if live && solid && !has_span_fills {
        app.apply_fill_live(fill.unwrap_or(Fill::None));
    } else {
        app.apply_fill(fill.unwrap_or(Fill::None));
    }
}

pub(crate) fn paragraph_panel(
    app: &mut App,
    ui: &mut Ui,
    first: Option<&tracedraw_core::Shape>,
    salt: &str,
    show_checks: bool,
    force_expanded: bool,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (a, pic, key) in [
            (TextAlign::None, Pic::TextNone, "docker.align_none"),
            (TextAlign::Left, Pic::TextLeft, "docker.align_left_short"),
            (
                TextAlign::Center,
                Pic::TextCenter,
                "docker.align_center_short",
            ),
            (TextAlign::Right, Pic::TextRight, "docker.align_right_short"),
            (
                TextAlign::Justify,
                Pic::TextJustify,
                "docker.align_justify_short",
            ),
            (
                TextAlign::ForceJustify,
                Pic::TextForceJustify,
                "docker.align_force_justify",
            ),
        ] {
            let current = first
                .and_then(|t| app.paragraph_style_of(t))
                .map_or(app.text_align, |(a, _)| a);
            if pic_button(ui, pic, &tr(key), true, current == a).clicked() {
                set_align(app, a);
            }
        }
        row_check_when(app, ui, "align", show_checks);
    });
    let Some(t) = first else {
        return;
    };
    // The paragraph at the caret while editing, else the first one.
    let Some((_, mut p)) = app.paragraph_style_of(t) else {
        return;
    };
    // The direction the paragraph runs in (#2670).
    ui.horizontal(|ui| {
        use tracedraw_core::TextDirection as D;
        let tip = crate::ui::tips::pair("docker.text_direction", "docker.text_direction_desc");
        ui.label(tr("docker.text_direction")).rich_tip(&tip);
        for (d, key) in [
            (D::LeftToRight, "docker.direction_ltr"),
            (D::RightToLeft, "docker.direction_rtl"),
        ] {
            if ui
                .selectable_label(p.direction == d, tr(key))
                .rich_tip(&tip)
                .clicked()
                && p.direction != d
            {
                let align = app.paragraph_style_of(t).map(|(a, _)| a);
                set_direction(app, d, align);
            }
        }
    });
    // Kashida in justified Arabic-script lines (#3827), for right-to-left
    // paragraphs and text written in Arabic script.
    let arabic = matches!(&t.kind, ShapeKind::Text { spans, .. }
        if spans.iter().any(|sp| sp.text.chars().any(arabic_script)));
    if p.direction.is_right_to_left() || arabic {
        use tracedraw_core::Kashida as K;
        ui.horizontal(|ui| {
            let tip = crate::ui::tips::pair("docker.kashida", "docker.kashida_desc");
            ui.label(tr("docker.kashida")).rich_tip(&tip);
            let name = |k: K| {
                tr(match k {
                    K::Off => "docker.kashida_off",
                    K::Low => "docker.kashida_low",
                    K::Medium => "docker.kashida_medium",
                    K::High => "docker.kashida_high",
                })
            };
            crate::ui::keynav::ComboBox::from_id_salt(format!("{salt}_kashida"))
                .width(120.0)
                .selected_text(name(p.kashida))
                .show_ui(ui, |ui| {
                    for k in K::ALL {
                        if ui.selectable_label(p.kashida == k, name(k)).clicked() && p.kashida != k
                        {
                            edit_paragraphs(app, move |q| q.kashida = k);
                        }
                    }
                })
                .response
                .rich_tip(&tip);
        });
        // The digits numbers are drawn with (#5249): as typed at first.
        use tracedraw_core::Digits as D;
        ui.horizontal(|ui| {
            let tip = crate::ui::tips::pair("docker.digits", "docker.digits_desc");
            ui.label(tr("docker.digits")).rich_tip(&tip);
            let name = |d: D| {
                tr(match d {
                    D::AsTyped => "docker.digits_as_typed",
                    D::Persian => "docker.digits_persian",
                    D::ArabicIndic => "docker.digits_arabic_indic",
                })
            };
            crate::ui::keynav::ComboBox::from_id_salt(format!("{salt}_digits"))
                .width(120.0)
                .selected_text(name(p.digits))
                .show_ui(ui, |ui| {
                    for d in D::ALL {
                        if ui.selectable_label(p.digits == d, name(d)).clicked() && p.digits != d {
                            edit_paragraphs(app, move |q| q.digits = d);
                        }
                    }
                })
                .response
                .rich_tip(&tip);
        });
    }
    let before = p.clone();
    let mut pc = false;
    let line_icon = |ui: &mut Ui, icon: ParaIcon, key: &str| {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), egui::Sense::hover());
        for shape in para_icon_shapes(icon, r, ui.visuals().text_color()) {
            ui.painter().add(shape);
        }
        resp.rich_tip(tr(key));
    };
    ui.horizontal(|ui| {
        line_icon(ui, ParaIcon::Leading, "docker.leading");
        let (range, suffix) = match p.leading_unit {
            LeadingUnit::Points => (0.0..=2000.0, " pt"),
            _ => (0.0..=2000.0, " %"),
        };
        pc |= number(ui, &mut p.leading_pct, range, suffix);
        let unit_name = |u: LeadingUnit| {
            tr(match u {
                LeadingUnit::PercentCharHeight => "docker.leading_char_height",
                LeadingUnit::Points => "docker.leading_points",
                LeadingUnit::PercentPointSize => "docker.leading_point_size",
            })
        };
        crate::ui::keynav::ComboBox::from_id_salt(format!("{salt}_leading_unit"))
            .width(120.0)
            .selected_text(unit_name(p.leading_unit))
            .show_ui(ui, |ui| {
                for u in LeadingUnit::ALL {
                    if ui
                        .selectable_label(p.leading_unit == u, unit_name(u))
                        .clicked()
                        && p.leading_unit != u
                    {
                        // Keep the spacing about the same in the new unit.
                        let size_pt = t_size_pt(t);
                        p.leading_pct = convert_leading(p.leading_pct, p.leading_unit, u, size_pt);
                        // The space before and after in the new unit:
                        // out of percent of the character height, the
                        // distance it stood for (#2613).
                        if u != LeadingUnit::PercentCharHeight {
                            let line = char_height_mm(size_pt);
                            p.space_before = p.space_before_mm(line);
                            p.space_after = p.space_after_mm(line);
                            p.space_before_pct = None;
                            p.space_after_pct = None;
                        }
                        p.leading_unit = u;
                        pc = true;
                    }
                }
            });
        row_check_when(app, ui, "leading", show_checks);
    });
    egui::Grid::new(format!("{salt}_text_paragraph"))
        .num_columns(4)
        .spacing([4.0, 4.0])
        .show(ui, |ui| {
            line_icon(ui, ParaIcon::LeftIndent, "docker.left_indent");
            pc |= length(ui, app, &mut p.left_indent);
            line_icon(ui, ParaIcon::SpaceBefore, "docker.space_before");
            pc |= space_field(ui, app, &mut p, true, t_size_pt(t));
            ui.end_row();
            line_icon(ui, ParaIcon::FirstLineIndent, "docker.first_line_indent");
            pc |= length(ui, app, &mut p.first_line_indent);
            line_icon(ui, ParaIcon::SpaceAfter, "docker.space_after");
            pc |= space_field(ui, app, &mut p, false, t_size_pt(t));
            ui.end_row();
            line_icon(ui, ParaIcon::RightIndent, "docker.right_indent");
            pc |= length(ui, app, &mut p.right_indent);
            ui.end_row();
        });
    // The paragraph's tab stops at a glance, and the Tabs dialog box that
    // sets them (#2003).
    ui.horizontal(|ui| {
        let tip = crate::ui::tips::pair("dialog.tab_stops", "docker.tabs_tip");
        ui.label(tr("dialog.tab_stops")).rich_tip(&tip);
        if ui.ibutton("menu.text.tabs").rich_tip(&tip).clicked() {
            app.dialog = crate::ui::dialogs::Dialog::TextTabs;
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(tab_summary(&p.tabs, app.units)).color(Tokens::text_dim()),
            )
            .truncate(),
        )
        .rich_tip(&tip);
    });
    if force_expanded || expander(ui, "paragraph") {
        egui::Grid::new(format!("{salt}_text_paragraph_more"))
            .num_columns(2)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                label(ui, "docker.char_spacing");
                pc |= number(ui, &mut p.char_spacing_pct, -100.0..=2000.0, " %");
                ui.end_row();
                label(ui, "docker.word_spacing");
                pc |= number(ui, &mut p.word_spacing_pct, 0.0..=2000.0, " %");
                ui.end_row();
            });
    }
    if pc {
        // Only what changed reaches the paragraphs, each keeping the rest.
        let before = tracedraw_core::ParagraphFormat::of(TextAlign::Left, &before);
        let after = tracedraw_core::ParagraphFormat::of(TextAlign::Left, &p);
        edit_paragraphs(app, move |q| {
            let mut f = tracedraw_core::ParagraphFormat::of(TextAlign::Left, q);
            f.take_changes(&before, &after);
            f.apply_to(q);
        });
    }
}

/// The tab stops of a paragraph in a few words: their places in the
/// unit `u` ("20, 40, 60 mm", the first six), or the default grid's step.
pub(crate) fn tab_summary(tabs: &[tracedraw_core::TabStop], u: crate::app::Units) -> String {
    use crate::ui::dialogs::trim_number;
    if tabs.is_empty() {
        let step = format!(
            "{} {}",
            trim_number(u.from_mm(tracedraw_core::default_tab_step())),
            u.short()
        );
        return crate::i18n::trf("docker.tabs_default", &[("step", &step)]);
    }
    let mut places: Vec<String> = tabs
        .iter()
        .take(6)
        .map(|t| trim_number((u.from_mm(t.pos) * 100.0).round() / 100.0))
        .collect();
    if tabs.len() > 6 {
        places.push("\u{2026}".into());
    }
    format!("{} {}", places.join(", "), u.short())
}

/// The character height of `size_pt` text, mm, as the docker takes it
/// (1.2 times the size, see [`convert_leading`]).
pub(crate) fn char_height_mm(size_pt: f64) -> f64 {
    size_pt * 1.2 * 25.4 / 72.0
}

/// The space before (`before`) or after a paragraph: in percent of the
/// character height while the line spacing is in that unit, as the
/// reference program shows all three, else a length. A percent typed is
/// kept as one, so the room follows the text's size; a length typed
/// replaces it (#2613).
///
/// Before 100 % is no extra room. The space after is shown as the
/// reference program gives it: the larger of it and the space before
/// parts two paragraphs, so after 125 % under before 100 % is a quarter
/// of a line of room, and anything up to the space before is none (0 %
/// shown). It is kept as the room past the space before, as .cdr files
/// are read (#4162): kept as typed, 125 % showed as 25 % on a file and,
/// typed, opened a gap of one and a quarter lines (#5349).
pub(crate) fn space_field(
    ui: &mut Ui,
    app: &App,
    p: &mut tracedraw_core::ParagraphStyle,
    before: bool,
    size_pt: f64,
) -> bool {
    let line = char_height_mm(size_pt);
    // The space before, in percent: what the space after counts from.
    let before_pct = p
        .space_before_pct
        .filter(|v| v.is_finite())
        .unwrap_or_else(|| {
            if line > 0.0 {
                100.0 + p.space_before / line * 100.0
            } else {
                100.0
            }
        })
        .max(100.0);
    let none = if before { 100.0 } else { 0.0 };
    let (mm, pct) = if before {
        (&mut p.space_before, &mut p.space_before_pct)
    } else {
        (&mut p.space_after, &mut p.space_after_pct)
    };
    if p.leading_unit == LeadingUnit::PercentCharHeight {
        let kept = pct.unwrap_or_else(|| {
            if line > 0.0 {
                ((none + *mm / line * 100.0) * 10.0).round() / 10.0
            } else {
                none
            }
        });
        let shown = if before {
            kept
        } else {
            after_shown(kept, before_pct)
        };
        let mut v = shown;
        if number(ui, &mut v, 0.0..=10000.0, " %") && v != shown {
            let k = if before { v } else { after_kept(v, before_pct) };
            *pct = Some(k);
            *mm = tracedraw_core::document::space_mm(*mm, Some(k), none, line);
            return true;
        }
        false
    } else if length(ui, app, mm) {
        *pct = None;
        true
    } else {
        false
    }
}

/// The space after a paragraph as the docker shows it, percent, from the
/// room past the space before it keeps (`kept`, percent) under a space
/// before of `before_pct` (100 or more): no room shows as 0 % (#5349).
pub(crate) fn after_shown(kept: f64, before_pct: f64) -> f64 {
    if kept <= 1e-9 {
        0.0
    } else {
        ((kept + before_pct) * 10.0).round() / 10.0
    }
}

/// The room past the space before kept for a space after typed as `v`
/// percent under a space before of `before_pct` (see [`after_shown`]).
pub(crate) fn after_kept(v: f64, before_pct: f64) -> f64 {
    (v - before_pct).max(0.0)
}

/// The largest font size of a text, points.
fn t_size_pt(t: &tracedraw_core::Shape) -> f64 {
    match &t.kind {
        ShapeKind::Text { spans, .. } => {
            spans.iter().map(|s| s.size_pt).fold(0.0, f64::max).max(1.0)
        }
        _ => 12.0,
    }
}

/// A line spacing value in `from` given in `to`, for text of `size_pt`
/// (the character height taken as 1.2 times the size).
pub(crate) fn convert_leading(v: f64, from: LeadingUnit, to: LeadingUnit, size_pt: f64) -> f64 {
    let pts = match from {
        LeadingUnit::PercentCharHeight => v / 100.0 * size_pt * 1.2,
        LeadingUnit::Points => v,
        LeadingUnit::PercentPointSize => v / 100.0 * size_pt,
    };
    let out = match to {
        LeadingUnit::PercentCharHeight => pts / (size_pt * 1.2) * 100.0,
        LeadingUnit::Points => pts,
        LeadingUnit::PercentPointSize => pts / size_pt * 100.0,
    };
    (out * 10.0).round() / 10.0
}

pub(crate) fn frame_panel(
    app: &mut App,
    ui: &mut Ui,
    first: Option<&tracedraw_core::Shape>,
    salt: &str,
    show_checks: bool,
    force_expanded: bool,
) {
    let para_text = first.and_then(|t| match &t.kind {
        ShapeKind::Text { frame: Some(_), .. } => app.paragraph_style_of(t).map(|(_, p)| (t.id, p)),
        _ => None,
    });
    let Some((id, mut p)) = para_text else {
        ui.label(
            egui::RichText::new(tr("docker.frame_hint"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        return;
    };
    let mut pc = false;
    ui.horizontal(|ui| {
        // Background colour of the frame.
        let has = p.frame_fill.is_some();
        let mut c = p
            .frame_fill
            .as_ref()
            .and_then(|f| f.preview_color())
            .unwrap_or(Color::WHITE);
        if ui
            .selectable_label(has, egui::RichText::new("\u{25A3}").size(15.0))
            .rich_tip(tr("docker.frame_background"))
            .clicked()
        {
            p.frame_fill = if has { None } else { Some(Fill::Solid(c)) };
            pc = true;
        }
        ui.add_enabled_ui(has, |ui| {
            if crate::ui::color_picker::color_button(ui, &mut c) {
                p.frame_fill = Some(Fill::Solid(c));
                pc = true;
            }
        });
        row_check_when(app, ui, "frame_fill", show_checks);
        // Vertical alignment, a list.
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 26.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
        }
        paint_vertical_align(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
            p.vertical_align,
            Tokens::icon(),
        );
        let resp = resp.rich_tip(tr("docker.vertical_align"));
        egui::Popup::menu(&resp)
            .id(egui::Id::new(format!("{salt}_valign")))
            .show(|ui| {
                for (v, key) in [
                    (VerticalAlign::Top, "docker.valign_top"),
                    (VerticalAlign::Center, "docker.valign_center"),
                    (VerticalAlign::Bottom, "docker.valign_bottom"),
                ] {
                    if ui
                        .selectable_label(p.vertical_align == v, tr(key))
                        .clicked()
                    {
                        p.vertical_align = v;
                        pc = true;
                        ui.close();
                    }
                }
            });
        // Fit the text to the frame, a drawn picture: the arrow it had
        // is in no bundled font and showed as nothing on Windows (#1041).
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 26.0), Sense::click());
        crate::ui::propbar::frame(ui, rect, resp.hovered(), p.fit_to_frame);
        paint_fit_to_frame(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
            Tokens::icon(),
        );
        if resp.rich_tip(tr("menu.text.frame_fit_text")).clicked() {
            p.fit_to_frame = !p.fit_to_frame;
            pc = true;
        }
    });
    // Type block: each line its own size, filling the frame's width.
    pc |= ui
        .checkbox(&mut p.type_block, tr("docker.type_block"))
        .rich_tip(crate::ui::tips::keyed("docker.type_block"))
        .changed();
    egui::Grid::new(format!("{salt}_text_frame"))
        .num_columns(2)
        .spacing([6.0, 4.0])
        .show(ui, |ui| {
            label(ui, "dialog.columns");
            let before = p.columns;
            ui.add_sized([90.0, 22.0], NumField::new(&mut p.columns).range(1..=8));
            pc |= p.columns != before;
            ui.end_row();
            label(ui, "docker.gutter");
            ui.add_enabled_ui(p.columns > 1, |ui| {
                pc |= length(ui, app, &mut p.gutter);
            });
            ui.end_row();
        });
    if force_expanded || expander(ui, "frame") {
        ui.horizontal(|ui| {
            if pic_button(ui, Pic::Bullets, &tr("menu.text.bullets"), true, p.bullets).clicked() {
                app.dialog = crate::ui::dialogs::Dialog::TextBullets;
            }
            if pic_button(
                ui,
                Pic::DropCap,
                &tr("menu.text.drop_cap"),
                true,
                p.drop_cap_lines > 1,
            )
            .clicked()
            {
                app.dialog = crate::ui::dialogs::Dialog::TextDropCap;
            }
            if ui.ibutton("menu.text.columns").clicked() {
                app.dialog = crate::ui::dialogs::Dialog::TextColumns;
            }
        });
        pc |= ui
            .checkbox(&mut p.hyphenate, tr("docker.hyphenate"))
            .changed();
    }
    if pc {
        if app.table_edit.is_some() {
            // Table cells being edited: where their text sits (#3859).
            app.set_cells_vertical_align(p.vertical_align);
        } else {
            app.set_paragraph_style(id, p);
        }
    }
}

/// The small pictures beside the paragraph spacing and indent fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParaIcon {
    Leading,
    LeftIndent,
    RightIndent,
    FirstLineIndent,
    SpaceBefore,
    SpaceAfter,
}

/// The lines of a paragraph icon in `r`: lines of text with an arrow or a
/// bar showing what the field sets. Drawn rather than taken from a font,
/// whose arrows the interface fonts of some systems lack (#863).
pub(crate) fn para_icon_shapes(
    icon: ParaIcon,
    r: egui::Rect,
    color: egui::Color32,
) -> Vec<egui::Shape> {
    let st = egui::Stroke::new(1.0, color);
    let c = r.center();
    let (l, rt) = (c.x - 7.0, c.x + 7.0);
    let line = |x0: f32, x1: f32, y: f32| {
        egui::Shape::line_segment([egui::pos2(x0, y), egui::pos2(x1, y)], st)
    };
    let arrow = |from: egui::Pos2, to: egui::Pos2| {
        let d = (to - from).normalized() * 3.0;
        let n = egui::vec2(-d.y, d.x);
        vec![
            egui::Shape::line_segment([from, to], st),
            egui::Shape::line_segment([to, to - d + n], st),
            egui::Shape::line_segment([to, to - d - n], st),
        ]
    };
    let mut out = Vec::new();
    match icon {
        ParaIcon::Leading => {
            out.push(line(l, rt - 5.0, c.y - 6.0));
            out.push(line(l, rt - 5.0, c.y + 6.0));
            out.extend(arrow(
                egui::pos2(rt - 1.0, c.y),
                egui::pos2(rt - 1.0, c.y - 6.0),
            ));
            out.extend(arrow(
                egui::pos2(rt - 1.0, c.y),
                egui::pos2(rt - 1.0, c.y + 6.0),
            ));
        }
        ParaIcon::LeftIndent | ParaIcon::RightIndent => {
            let left = icon == ParaIcon::LeftIndent;
            let (x0, x1) = if left { (l + 6.0, rt) } else { (l, rt - 6.0) };
            for k in -1..=1 {
                out.push(line(x0, x1, c.y + k as f32 * 4.0));
            }
            if left {
                out.extend(arrow(egui::pos2(l, c.y), egui::pos2(l + 4.0, c.y)));
            } else {
                out.extend(arrow(egui::pos2(rt, c.y), egui::pos2(rt - 4.0, c.y)));
            }
        }
        ParaIcon::FirstLineIndent => {
            out.push(line(l + 6.0, rt, c.y - 4.0));
            out.push(line(l, rt, c.y));
            out.push(line(l, rt, c.y + 4.0));
            out.extend(arrow(
                egui::pos2(l, c.y - 4.0),
                egui::pos2(l + 4.0, c.y - 4.0),
            ));
        }
        ParaIcon::SpaceBefore => {
            out.push(line(l, rt, c.y - 7.0));
            out.push(line(l, rt, c.y + 3.0));
            out.push(line(l, rt, c.y + 7.0));
            out.extend(arrow(
                egui::pos2(c.x, c.y - 6.0),
                egui::pos2(c.x, c.y + 1.0),
            ));
        }
        ParaIcon::SpaceAfter => {
            out.push(line(l, rt, c.y - 7.0));
            out.push(line(l, rt, c.y - 3.0));
            out.push(line(l, rt, c.y + 7.0));
            out.extend(arrow(
                egui::pos2(c.x, c.y + 6.0),
                egui::pos2(c.x, c.y - 1.0),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5349: the space after shows as the reference program gives it,
    /// counted with the space before: a .cdr's 125 % after under 100 %
    /// before (kept as 25 % past it) shows 125 %, and 125 % typed keeps
    /// a quarter of a line of room, not one and a quarter.
    #[test]
    fn space_after_shows_and_keeps_the_reference_percent() {
        assert_eq!(after_shown(25.0, 100.0), 125.0);
        assert_eq!(after_kept(125.0, 100.0), 25.0);
        assert_eq!(after_kept(125.0, 150.0), 0.0);
        assert_eq!(after_shown(0.0, 100.0), 0.0);
        assert_eq!(after_kept(60.0, 100.0), 0.0);
        for v in [101.0, 125.0, 300.0] {
            assert_eq!(after_shown(after_kept(v, 100.0), 100.0), v);
        }
    }

    /// #4869: dragging in the text's fill picker adds only the colour let
    /// go on to the document palette, not every shade passed over.
    #[test]
    fn a_drag_in_the_text_fill_picker_adds_one_palette_colour() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new("Hi", "Sans", 24.0)],
                origin: tracedraw_core::geometry::Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .unwrap();
        app.select(vec![id]);
        let before = app.doc().palette.len();
        for g in 0..20u8 {
            let c = tracedraw_core::Color::rgb8(200, g * 10, 40);
            set_text_fill(&mut app, Some(Fill::Solid(c)), true);
        }
        assert_eq!(app.doc().palette.len(), before);
        app.end_live_fill();
        assert_eq!(app.doc().palette.len(), before + 1);
        assert_eq!(app.doc().palette.last(), Some(&tracedraw_core::Color::rgb8(200, 190, 40)));
        assert_eq!(app.doc().find_shape(id).unwrap().fill, Fill::Solid(tracedraw_core::Color::rgb8(200, 190, 40)));
    }

    /// #6030: dragging in the text outline picker adds only the colour let
    /// go on to the document palette, not one swatch per shade passed
    /// over; a background given to the characters joins it too.
    #[test]
    fn a_drag_in_the_text_outline_picker_adds_one_palette_colour() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new("Hi", "Sans", 24.0)],
                origin: tracedraw_core::geometry::Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .unwrap();
        app.select(vec![id]);
        app.apply_outline_width(0.2);
        let before = app.doc().palette.len();
        for g in 0..20u8 {
            app.apply_outline_color_live(Color::rgb8(30, g * 10, 200));
        }
        assert_eq!(app.doc().palette.len(), before);
        app.end_live_stroke();
        assert_eq!(app.doc().palette.len(), before + 1);
        let last = Color::rgb8(30, 190, 200);
        assert_eq!(app.doc().palette.last(), Some(&last));
        let stroke = app.doc().find_shape(id).unwrap().stroke.clone().unwrap();
        assert_eq!(stroke.color, last);
        // One undo step takes the whole drag back.
        app.undo();
        let back = app.doc().find_shape(id).unwrap().stroke.clone().unwrap();
        assert_ne!(back.color, last);
        app.redo();
        // The characters' background colour joins the palette.
        let bg = Color::rgb8(180, 220, 170);
        edit_spans(&mut app, move |sp| sp.background = Some(Fill::Solid(bg)));
        remember_background(&mut app, bg);
        assert!(app.doc().palette.contains(&bg));
    }

    /// Every text icon of the panel is in the fonts the app bundles, so
    /// none draws as an empty box or nothing where no system font has it:
    /// the Fit Text to Frame arrow did (#1041), as the indent and spacing
    /// arrows had (#863).
    #[test]
    fn every_text_icon_is_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts_bundled(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(12.0);
        let missing: Vec<String> =
            crate::ui::color_docker::tests::source_glyphs(include_str!("text_docker.rs"))
                .into_iter()
                // The full-width colon is trimmed off labels, not drawn.
                .filter(|c| *c != '\u{FF1A}')
                .filter(|c| !ctx.fonts_mut(|f| f.has_glyph(&font, *c)))
                .map(|c| format!("U+{:04X}", c as u32))
                .collect();
        assert!(missing.is_empty(), "not in the bundled fonts: {missing:?}");
        let arrow = char::from_u32(0x2922).expect("a char");
        assert!(!ctx.fonts_mut(|f| f.has_glyph(&font, arrow)));
    }

    /// The paragraph icons are drawn lines inside their box, not font
    /// arrows, which the interface fonts of some systems do not have and
    /// left the boxes empty (#863).
    #[test]
    fn paragraph_icons_are_drawn_lines_inside_their_box() {
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(18.0, 22.0));
        for icon in [
            ParaIcon::Leading,
            ParaIcon::LeftIndent,
            ParaIcon::RightIndent,
            ParaIcon::FirstLineIndent,
            ParaIcon::SpaceBefore,
            ParaIcon::SpaceAfter,
        ] {
            let shapes = para_icon_shapes(icon, r, egui::Color32::BLACK);
            assert!(shapes.len() >= 4, "{icon:?}");
            for sh in &shapes {
                match sh {
                    egui::Shape::LineSegment { points, .. } => {
                        for p in points {
                            assert!(r.expand(0.5).contains(*p), "{icon:?}: {p:?} outside {r:?}");
                        }
                    }
                    other => panic!("{icon:?}: not a line: {other:?}"),
                }
            }
        }
    }
    use tracedraw_core::{Point, Size, TextSpan};

    fn draw(app: &mut App) {
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| text_docker(app, ui));
        out.textures_delta.clear();
    }

    /// A text in a variable font shows its axes in the Character section
    /// (#870); a value set there goes on the text in one undo step and
    /// Default axes takes it off; a static font shows none.
    #[test]
    fn variable_font_axes_show_and_set_on_the_text() {
        let quicksand = include_bytes!("../../../../crates/text/testdata/Quicksand-VF.ttf");
        let _ = tracedraw_text::fonts().add_fonts(vec![quicksand.to_vec()]);
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Quicksand", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(("text_docker_more", "character")), true));
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input(), |ui| text_docker(&mut app, ui));
        out.textures_delta.clear();
        let sp = TextSpan::new("Text", "Quicksand", 24.0);
        let axes = axes_of(&ctx, &sp);
        assert_eq!(axes.len(), 1, "{axes:?}");
        assert_eq!(axes[0].tag, "wght");
        assert_eq!(axis_name(&axes[0]), tr("docker.axis_wght"));
        assert!(axes_of(&ctx, &TextSpan::new("Text", "Selawik", 24.0)).is_empty());

        let wght = |app: &App| match app.doc().find_shape(id).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans[0].variation("wght"),
            _ => panic!("text"),
        };
        edit_spans(&mut app, |s| s.set_variation("wght", Some(650.0)));
        assert_eq!(wght(&app), Some(650.0));
        // It draws with the value set.
        let mut out = ctx.run_ui(input(), |ui| text_docker(&mut app, ui));
        out.textures_delta.clear();
        edit_spans(&mut app, |s| s.variations.clear());
        assert_eq!(wght(&app), None);
        app.undo();
        assert_eq!(wght(&app), Some(650.0));

        // Dragged, the text follows each value; released, the last one is
        // kept in one undo step that takes it back to where it was.
        let steps = app.engine.history_labels().0.len();
        for v in [400.0, 500.0, 600.0] {
            preview_axis(&mut app, "wght", v);
            assert_eq!(wght(&app), Some(v));
        }
        set_axis(&mut app, "wght", 600.0);
        assert!(!app.live_axis && !app.engine.in_preview());
        assert_eq!(wght(&app), Some(600.0));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        app.undo();
        assert_eq!(wght(&app), Some(650.0));
    }

    /// A click on the docker at `pos`: the pointer moves there, presses
    /// and releases over two frames, then a frame settles.
    fn click(ctx: &egui::Context, app: &mut App, pos: egui::Pos2) {
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let press = |pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(pos)],
            vec![press(true)],
            vec![press(false)],
            Vec::new(),
        ] {
            let mut out = ctx.run_ui(input(events), |ui| text_docker(app, ui));
            out.textures_delta.clear();
        }
    }

    /// #4893: the stylistic sets a font has, ss01 to ss20, in order;
    /// other features and out-of-range tags are not sets.
    #[test]
    fn stylistic_sets_are_found_among_the_fonts_features() {
        let has: Vec<String> = ["kern", "ss03", "liga", "ss01", "ss20", "ss21", "ss1", "ssxx"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            stylistic_sets(&has),
            vec![("ss01".to_string(), 1), ("ss03".to_string(), 3), ("ss20".to_string(), 20)]
        );
        // Turned on in a span, the set is one of its features.
        let mut sp = TextSpan::new("a", "Inter", 12.0);
        assert!(!sp.feature_on("ss03"));
        sp.set_feature("ss03", Some(true));
        assert!(sp.feature_on("ss03"));
    }

    /// The OpenType buttons (#1201): one for each feature, enabled only
    /// when the font has it; ligatures show on by default and a click
    /// switches them off ("-liga") and on again; a feature the font lacks
    /// cannot be clicked; Superscript and Subscript set the position and
    /// a second click takes it off; each click is one undo step.
    #[test]
    fn opentype_buttons_follow_the_font_and_switch_features_on_and_off() {
        use tracedraw_core::TextPosition;
        let quicksand = include_bytes!("../../../../crates/text/testdata/Quicksand-VF.ttf");
        let _ = tracedraw_text::fonts().add_fonts(vec![quicksand.to_vec()]);
        // Register Selawik even when this test runs in a separate shard.
        let selawik = include_bytes!("../../assets/fonts/Selawik-Regular.ttf");
        let _ = tracedraw_text::fonts().add_document_fonts(&[tracedraw_core::DocumentFont::new(
            "Selawik",
            selawik.to_vec(),
        )]);
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("fi 2", "Quicksand", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(("text_docker_more", "character")), true));
        crate::ui::tips::start_recording();
        click(&ctx, &mut app, egui::pos2(-10.0, -10.0));
        let tips = crate::ui::tips::recorded();
        // Every button has its tip, and the ones the font lacks say so.
        for (_, key) in FEATURE_BUTTONS {
            assert!(tips.contains(&crate::ui::tips::keyed(key)), "{key}");
        }
        assert!(tips.contains(&crate::ui::tips::keyed("docker.superscript")));
        let missing = crate::i18n::trf(
            "docker.feature_missing",
            &[("feature", &tr("docker.small_caps"))],
        );
        assert!(tips.contains(&missing), "{tips:?}");
        let has_liga = crate::i18n::trf(
            "docker.feature_missing",
            &[("feature", &tr("docker.ligatures"))],
        );
        assert!(!tips.contains(&has_liga), "{tips:?}");
        let span = |app: &App| match app.doc().find_shape(id).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans[0].clone(),
            _ => panic!("text"),
        };
        let rect = |tag: &str| feature_button_rect(&ctx, tag).expect(tag);
        let steps = app.engine.history_labels().0.len();

        // Ligatures: on by default, off with a click, on again with another.
        assert!(span(&app).feature_on("liga"));
        click(&ctx, &mut app, rect("liga").center());
        assert_eq!(span(&app).features, vec!["-liga".to_string()]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        click(&ctx, &mut app, rect("liga").center());
        assert!(span(&app).features.is_empty());
        // Slashed zero: off by default, on with a click.
        click(&ctx, &mut app, rect("zero").center());
        assert_eq!(span(&app).features, vec!["zero".to_string()]);
        // Small caps: Quicksand has none, so the button does nothing.
        click(&ctx, &mut app, rect("smcp").center());
        assert_eq!(span(&app).features, vec!["zero".to_string()]);
        // Superscript, then subscript (which replaces it), then off.
        click(&ctx, &mut app, rect("sups").center());
        assert_eq!(span(&app).position, TextPosition::Superscript);
        click(&ctx, &mut app, rect("subs").center());
        assert_eq!(span(&app).position, TextPosition::Subscript);
        click(&ctx, &mut app, rect("subs").center());
        assert_eq!(span(&app).position, TextPosition::Normal);
        app.undo();
        assert_eq!(span(&app).position, TextPosition::Subscript);

        // Lining and old-style numerals exclude each other.
        edit_spans(&mut app, |s| {
            s.set_feature("onum", Some(true));
            s.set_feature("lnum", Some(true));
        });
        let mut sp = span(&app);
        sp.set_feature("onum", Some(true));
        // Through the same code the buttons run.
        let off: Vec<&str> = EXCLUSIVE_FEATURES
            .iter()
            .filter_map(|(a, b)| (*a == "lnum").then_some(*b))
            .collect();
        assert_eq!(off, vec!["onum"]);
        // A font without the features: every feature button is disabled.
        let other = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Selawik", 24.0)],
                origin: Point::new(10.0, 30.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![other]);
        click(&ctx, &mut app, egui::pos2(-10.0, -10.0));
        click(&ctx, &mut app, rect("liga").center());
        let spans = match app.doc().find_shape(other).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans,
            _ => panic!("text"),
        };
        assert!(spans[0].features.is_empty());
        assert!(features_of(&ctx, &spans[0]).iter().any(|f| f == "sups"));
    }

    /// The character styles (#1209): All caps and Enclosed switch on and
    /// off with a click each, the overprint boxes set the characters'
    /// own overprint (none again when set as the object's), the line
    /// style lists name every style and set it through the span edit,
    /// and each change is one undo step.
    #[test]
    fn character_styles_switch_on_the_selected_text() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Styled", "Selawik", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(("text_docker_more", "character")), true));
        click(&ctx, &mut app, egui::pos2(-10.0, -10.0));
        let span = |app: &App| match app.doc().find_shape(id).map(|s| s.kind.clone()) {
            Some(ShapeKind::Text { spans, .. }) => spans[0].clone(),
            _ => panic!("text"),
        };
        let rect = |name: &str| style_control_rect(&ctx, name).expect(name);
        let steps = app.engine.history_labels().0.len();

        click(&ctx, &mut app, rect("all_caps").center());
        assert!(span(&app).all_caps);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        click(&ctx, &mut app, rect("all_caps").center());
        assert!(!span(&app).all_caps);
        click(&ctx, &mut app, rect("enclosed").center());
        assert!(span(&app).enclosed);
        assert_eq!(app.engine.history_labels().0.len(), steps + 3);

        // Overprint: the box sets the characters' own value; back as the
        // object's, they follow the object again.
        let fill_box = rect("overprint_fill");
        click(
            &ctx,
            &mut app,
            fill_box.left_center() + egui::vec2(8.0, 0.0),
        );
        assert_eq!(span(&app).overprint_fill, Some(true));
        click(
            &ctx,
            &mut app,
            fill_box.left_center() + egui::vec2(8.0, 0.0),
        );
        assert_eq!(span(&app).overprint_fill, None);
        let outline_box = rect("overprint_outline");
        click(
            &ctx,
            &mut app,
            outline_box.left_center() + egui::vec2(8.0, 0.0),
        );
        assert_eq!(span(&app).overprint_outline, Some(true));
        assert_eq!(app.engine.history_labels().0.len(), steps + 6);
        app.undo();
        assert_eq!(span(&app).overprint_outline, None);

        // The line styles: every one named, set through the span edit.
        let mut names: Vec<String> = LineStyle::ALL.iter().map(|s| line_style_name(*s)).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), LineStyle::ALL.len());
        assert_eq!(line_style_name(LineStyle::None), tr("docker.line_none"));
        edit_spans(&mut app, |s| s.strikethrough = LineStyle::DoubleThinWord);
        edit_spans(&mut app, |s| s.underline = LineStyle::SingleThick);
        assert_eq!(span(&app).strikethrough, LineStyle::DoubleThinWord);
        assert_eq!(span(&app).underline, LineStyle::SingleThick);
        // The docker draws the styled text, and the underline shown for
        // new text follows the text selected: on, whatever its style.
        click(&ctx, &mut app, egui::pos2(-10.0, -10.0));
        app.sync_text_defaults_from(id);
        assert!(app.text_underline);
    }

    /// The Paragraph section names the stops of the paragraph, or the
    /// default grid when it has none, beside the button to the Tabs
    /// dialog box (#2003).
    #[test]
    fn the_paragraph_section_sums_up_the_tab_stops() {
        use tracedraw_core::TabStop;
        let mm = crate::app::Units::Millimeters;
        let step = crate::ui::dialogs::trim_number(tracedraw_core::default_tab_step());
        assert!(tab_summary(&[], mm).contains(&format!("{step} mm")));
        let tabs = vec![
            TabStop::left(20.0),
            TabStop::new(42.5, tracedraw_core::TabKind::Right),
        ];
        assert_eq!(tab_summary(&tabs, mm), "20, 42.5 mm");
        let many: Vec<TabStop> = (1..=8).map(|i| TabStop::left(10.0 * i as f64)).collect();
        assert_eq!(
            tab_summary(&many, mm),
            "10, 20, 30, 40, 50, 60, \u{2026} mm"
        );
        // Drawn for a paragraph frame with stops.
        let mut app = App::headless();
        let mut para = ParagraphStyle::default();
        para.tabs = tabs;
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Arial", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: Some(Size::new(60.0, 40.0)),
                align: TextAlign::Left,
                para,
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        draw(&mut app);
        assert!(matches!(app.dialog, crate::ui::dialogs::Dialog::None));
    }

    #[test]
    fn the_sections_open_close_and_draw_for_any_text() {
        let mut app = App::headless();
        draw(&mut app);
        for frame in [None, Some(Size::new(60.0, 40.0))] {
            let id = app
                .new_shape(ShapeKind::Text {
                    spans: vec![TextSpan::new("Text", "Arial", 24.0)],
                    origin: Point::new(10.0, 10.0),
                    frame,
                    align: TextAlign::Left,
                    para: ParagraphStyle::default(),
                    on_path: None,
                })
                .expect("text");
            app.select(vec![id]);
            draw(&mut app);
        }
        for (id, _) in SECTIONS {
            assert!(is_open(&app, id));
            toggle(&mut app, id);
            assert!(!is_open(&app, id));
        }
        draw(&mut app);
        assert_eq!(app.settings.text_sections_closed.len(), 3);
    }

    /// The style list names a semibold face by its weight, never Bold
    /// (#892, #624): from the family's faces, and from the family name
    /// when the faces are not known.
    #[test]
    fn the_style_list_shows_a_semibold_face_as_semibold() {
        let face = |name: &str, weight: u16, italic: bool| tracedraw_text::FaceStyle {
            name: name.into(),
            weight,
            italic,
        };
        let faces = [
            face("Regular", 400, false),
            face("SemiBold", 600, false),
            face("Bold", 700, false),
        ];
        let picks: Vec<(String, (String, bool, bool))> = faces
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    tracedraw_text::face_family("Titillium Web", f),
                )
            })
            .collect();
        let now = |f: &str, b: bool| (f.to_string(), b, false);
        assert_eq!(
            style_name(&picks, &now("Titillium Web SemiBold", false)),
            "SemiBold"
        );
        assert_eq!(style_name(&picks, &now("Titillium Web", true)), "Bold");
        assert_eq!(style_name(&picks, &now("Titillium Web", false)), "Regular");
        // Faces not known (the family is not installed).
        assert_eq!(
            style_name(&[], &now("Titillium Web SemiBold", false)),
            "SemiBold"
        );
        assert_eq!(
            style_name(&[], &now("Titillium Web", true)),
            tr("docker.style_bold")
        );
        // A .cdr run in the semibold face shows as that face in the docker,
        // with Bold off.
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Selawik SemiBold", 11.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        app.sync_text_defaults_from(id);
        draw(&mut app);
        assert_eq!(app.text_font, "Selawik SemiBold");
        assert!(!app.text_bold);
    }

    /// The vertical alignment a paragraph text takes is kept with it and
    /// moves its lines.
    #[test]
    fn vertical_alignment_is_kept_with_the_text() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Arial", 24.0)],
                origin: Point::new(10.0, 10.0),
                frame: Some(Size::new(60.0, 80.0)),
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        let p = ParagraphStyle {
            vertical_align: VerticalAlign::Bottom,
            ..ParagraphStyle::default()
        };
        app.set_paragraph_style(id, p);
        let s = app.doc().find_shape(id).cloned().expect("text");
        assert!(matches!(
            s.kind,
            ShapeKind::Text { ref para, .. } if para.vertical_align == VerticalAlign::Bottom
        ));
        // Kept in the native format.
        let json = serde_json::to_string(&s).expect("json");
        assert!(json.contains("\"vertical_align\":\"bottom\""), "{json}");
    }

    /// The section buttons show the docker from that section on; the eye
    /// shows the row boxes; Apply to default text gives new text the
    /// selected text's settings (only the ticked rows with the boxes on).
    #[test]
    fn section_buttons_boxes_and_apply_to_default() {
        let mut app = App::headless();
        let mut sp = TextSpan::new("Text", "Selawik", 30.0);
        sp.bold = true;
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![sp],
                origin: Point::new(10.0, 10.0),
                frame: Some(Size::new(60.0, 40.0)),
                align: TextAlign::ForceJustify,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        for from in 0..3 {
            show_from(&mut app, from);
            app.settings.text_docker_checks = from == 1;
            draw(&mut app);
            assert_eq!(app.settings.text_docker_from as usize, from);
        }
        // Everything, with the boxes hidden.
        app.settings.text_docker_checks = false;
        app.text_font = "Other".into();
        app.text_size_pt = 9.0;
        apply_to_default(&mut app);
        assert_eq!(app.text_font, "Selawik");
        assert_eq!(app.text_size_pt, 30.0);
        assert!(app.text_bold);
        assert_eq!(app.text_align, TextAlign::ForceJustify);
        // Only the ticked rows with the boxes shown.
        app.dialog = crate::ui::dialogs::Dialog::None;
        app.text_font = "Other".into();
        app.text_size_pt = 9.0;
        app.settings.text_docker_checks = true;
        app.settings.text_docker_ticked = vec!["size".into()];
        apply_to_default(&mut app);
        assert_eq!((app.text_font.as_str(), app.text_size_pt), ("Other", 30.0));
    }

    /// Text turned right to left (#2670) runs from the right: the
    /// paragraph's direction is set, and left-aligned text is aligned
    /// right; turned back, right-aligned text is aligned left.
    #[test]
    fn text_turned_right_to_left_is_aligned_right() {
        use tracedraw_core::TextDirection as D;
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Arial", 20.0)],
                origin: Point::new(10.0, 10.0),
                frame: Some(Size::new(50.0, 20.0)),
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let state = |app: &App| {
            let s = app.doc().find_shape(id).cloned().expect("text");
            app.paragraph_style_of(&s)
                .map(|(a, p)| (a, p.direction))
                .expect("paragraph")
        };
        set_direction(&mut app, D::RightToLeft, Some(TextAlign::Left));
        assert_eq!(state(&app), (TextAlign::Right, D::RightToLeft));
        set_direction(&mut app, D::LeftToRight, Some(TextAlign::Right));
        assert_eq!(state(&app), (TextAlign::Left, D::LeftToRight));
        // Centred text stays centred.
        set_align(&mut app, TextAlign::Center);
        set_direction(&mut app, D::RightToLeft, Some(TextAlign::Center));
        assert_eq!(state(&app), (TextAlign::Center, D::RightToLeft));
    }

    /// The fields edit the selected text: background, alignment and line
    /// spacing in another unit.
    #[test]
    fn fields_edit_the_selected_text() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Arial", 20.0)],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        let yellow = Fill::Solid(Color::rgb8(255, 255, 0));
        let f = yellow.clone();
        edit_spans(&mut app, move |sp| sp.background = Some(f.clone()));
        set_align(&mut app, TextAlign::None);
        edit_paragraphs(&mut app, |p| {
            p.leading_unit = LeadingUnit::Points;
            p.leading_pct = 24.0;
        });
        let s = app.doc().find_shape(id).cloned().expect("text");
        let ShapeKind::Text {
            spans, align, para, ..
        } = &s.kind
        else {
            panic!("text");
        };
        assert_eq!(spans[0].background, Some(yellow));
        assert_eq!(*align, TextAlign::None);
        assert_eq!(
            (para.leading_unit, para.leading_pct),
            (LeadingUnit::Points, 24.0)
        );
        // 120 % of the character height of 10 pt text is 14.4 pt, or
        // 144 % of the size.
        assert_eq!(
            convert_leading(
                120.0,
                LeadingUnit::PercentCharHeight,
                LeadingUnit::Points,
                10.0
            ),
            14.4
        );
        assert_eq!(
            convert_leading(
                14.4,
                LeadingUnit::Points,
                LeadingUnit::PercentPointSize,
                10.0
            ),
            144.0
        );
    }
}
