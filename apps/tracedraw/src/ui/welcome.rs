//! Welcome Screen: Get Started (new, open, recent documents), Workspace,
//! What's New, Learn, Templates.

use crate::ui::btn_icons::{Ib, IconUi};
use crate::app::{App, WelcomeTab};
use crate::i18n::{tr, trf};
use crate::quick_start::{Entry, EntryAction};
use crate::theme::Tokens;
use crate::ui::icons;
use crate::ui::tips::RichTip;
use egui::Ui;

/// One release in the What's New history: its version, its release date
/// and the language keys of its short title and its paragraph.
pub(crate) struct Release {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

/// How many releases the What's New page lists.
pub(crate) const HISTORY_LEN: usize = 10;

/// The What's New history, newest first: the last [`HISTORY_LEN`]
/// releases. At each release add the new version on top (its title and
/// paragraph in every `lang/*.toml`, written from its `CHANGELOG.md`
/// section) and drop the last row; a test checks that the top row is the
/// version being built.
pub(crate) const RELEASES: &[Release] = &[
    Release {
        version: "0.63.0",
        date: "2026-12-20",
        title: "welcome.news.v0_63_0_title",
        body: "welcome.news.v0_63_0_body",
    },
    Release {
        version: "0.62.0",
        date: "2026-12-18",
        title: "welcome.news.v0_62_0_title",
        body: "welcome.news.v0_62_0_body",
    },
    Release {
        version: "0.61.1",
        date: "2026-12-16",
        title: "welcome.news.v0_61_1_title",
        body: "welcome.news.v0_61_1_body",
    },
    Release {
        version: "0.61.0",
        date: "2026-12-15",
        title: "welcome.news.v0_61_0_title",
        body: "welcome.news.v0_61_0_body",
    },
    Release {
        version: "0.60.2",
        date: "2026-12-13",
        title: "welcome.news.v0_60_2_title",
        body: "welcome.news.v0_60_2_body",
    },
    Release {
        version: "0.60.1",
        date: "2026-12-11",
        title: "welcome.news.v0_60_1_title",
        body: "welcome.news.v0_60_1_body",
    },
    Release {
        version: "0.60.0",
        date: "2026-12-10",
        title: "welcome.news.v0_60_0_title",
        body: "welcome.news.v0_60_0_body",
    },
    Release {
        version: "0.59.0",
        date: "2026-12-06",
        title: "welcome.news.v0_59_0_title",
        body: "welcome.news.v0_59_0_body",
    },
    Release {
        version: "0.58.0",
        date: "2026-12-04",
        title: "welcome.news.v0_58_0_title",
        body: "welcome.news.v0_58_0_body",
    },
    Release {
        version: "0.57.1",
        date: "2026-12-02",
        title: "welcome.news.v0_57_1_title",
        body: "welcome.news.v0_57_1_body",
    },
];

/// The GitHub release page of `version`, with its full list of changes.
pub(crate) fn release_page(version: &str) -> String {
    format!("https://github.com/mxl2498/fangcun-draw/releases/tag/v{version}")
}

/// The heading of a release's row: version, date and title.
fn news_heading(r: &Release) -> String {
    format!("{}  \u{b7}  {}  \u{b7}  {}", r.version, r.date, tr(r.title))
}

/// The id of a release's row in the What's New history.
pub(crate) fn news_row_id(version: &str) -> egui::Id {
    egui::Id::new(("welcome_news", version))
}

pub fn welcome_screen(app: &mut App, ui: &mut Ui) {
    // A start page, not a document: its title, captions and headings
    // are not text to select, and a drag over them selects nothing
    // (#3206). What's New's paragraphs stay selectable to copy.
    ui.style_mut().interaction.selectable_labels = false;
    ui.add_space(8.0);
    // The tabs go on to a second line on a narrow screen (#1691).
    ui.horizontal_wrapped(|ui| {
        ui.add_space(24.0);
        ui.heading(egui::RichText::new("方寸 Draw").size(26.0));
        ui.add_space(30.0);
        for (tab, key) in [
            (WelcomeTab::QuickStart, "welcome.quick_start"),
            (WelcomeTab::GetStarted, "welcome.get_started"),
            (WelcomeTab::Workspace, "welcome.workspace"),
            (WelcomeTab::News, "welcome.whats_new"),
            (WelcomeTab::Learn, "welcome.learn"),
            (WelcomeTab::Templates, "welcome.templates"),
        ] {
            if ui
                .selectable_label(
                    app.welcome_tab == tab,
                    egui::RichText::new(tr(key)).size(14.0),
                )
                .clicked()
            {
                app.welcome_tab = tab;
            }
        }
    });
    ui.separator();
    // Get Started keeps its buttons in place: only its list of recent
    // documents scrolls, in the window's remaining height (#1383).
    if app.welcome_tab == WelcomeTab::GetStarted {
        ui.add_space(12.0);
        get_started(app, ui);
        return;
    }
    // The page of the other tabs scrolls under the tab row (a small
    // window), with the wheel and a scroll bar (#1288); each tab keeps its
    // own place.
    egui::ScrollArea::vertical()
        .id_salt(("welcome_page", format!("{:?}", app.welcome_tab)))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(12.0);
            match app.welcome_tab {
                WelcomeTab::QuickStart => quick_start(app, ui),
                WelcomeTab::GetStarted => {}
                WelcomeTab::Workspace => workspace(app, ui),
                WelcomeTab::News => {
                    if let Some(url) = news(ui) {
                        app.open_url(&url);
                    }
                }
                WelcomeTab::Learn => learn(ui),
                WelcomeTab::Templates => templates(app, ui),
            }
            ui.add_space(12.0);
        });
}

fn big_button(ui: &mut Ui, icon: icons::Action, title: String, subtitle: String) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(240.0, 64.0), egui::Sense::click());
    let bg = if resp.hovered() {
        Tokens::tool_hover()
    } else {
        Tokens::panel()
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, bg);
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, Tokens::border()),
        egui::epaint::StrokeKind::Inside,
    );
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        egui::vec2(28.0, 28.0),
    );
    icons::draw_action(painter, icon_rect, icon, Tokens::ACCENT);
    let text_x = rect.left() + 64.0;
    painter.text(
        egui::pos2(
            text_x,
            rect.center().y - if subtitle.is_empty() { 0.0 } else { 9.0 },
        ),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        Tokens::text(),
    );
    if !subtitle.is_empty() {
        painter.text(
            egui::pos2(text_x, rect.center().y + 10.0),
            egui::Align2::LEFT_CENTER,
            subtitle,
            egui::FontId::proportional(11.0),
            Tokens::text_dim(),
        );
    }
    resp.clicked()
}

/// The warning colour of a draft whose source drawing has gone missing.
const WARN: egui::Color32 = egui::Color32::from_rgb(0xD0, 0x2B, 0x2B);

/// One of the four Quick Start entries (Q01): a wide card with an icon,
/// a title and a one-line hint. A disabled card is dimmed and does nothing.
fn entry_card(
    ui: &mut Ui,
    icon: icons::Action,
    title: String,
    subtitle: String,
    enabled: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(300.0, 68.0), egui::Sense::click());
    let hovered = enabled && resp.hovered();
    let bg = if hovered {
        Tokens::tool_hover()
    } else {
        Tokens::panel()
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, bg);
    painter.rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(
            1.0,
            if hovered {
                Tokens::ACCENT
            } else {
                Tokens::border()
            },
        ),
        egui::epaint::StrokeKind::Inside,
    );
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::vec2(28.0, 28.0),
    );
    let ink = if enabled {
        Tokens::ACCENT
    } else {
        Tokens::text_dim()
    };
    icons::draw_action(painter, icon_rect, icon, ink);
    let text_x = rect.left() + 66.0;
    painter.text(
        egui::pos2(text_x, rect.center().y - 9.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        if enabled {
            Tokens::text()
        } else {
            Tokens::text_dim()
        },
    );
    painter.text(
        egui::pos2(text_x, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(11.0),
        Tokens::text_dim(),
    );
    enabled && resp.clicked()
}

/// Q01: the Quick Start home: four entries and the local order draft.
fn quick_start(app: &mut App, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.add_space(WELCOME_SIDE_MARGIN);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - WELCOME_SIDE_MARGIN).max(0.0));
            ui.label(
                egui::RichText::new(tr("quick_start.hint"))
                    .color(Tokens::text_dim())
                    .size(12.0),
            );
            ui.add_space(10.0);
            let has_draft = app.order_draft.is_some();
            let entries = [
                (Entry::Describe, icons::Action::New, true),
                (Entry::ImportTable, icons::Action::Import, true),
                (Entry::ExistingDrawing, icons::Action::Open, true),
                (Entry::ResumeLast, icons::Action::Undo, has_draft),
            ];
            egui::Grid::new("quick_start_entries")
                .spacing([12.0, 12.0])
                .show(ui, |ui| {
                    for (i, (entry, icon, enabled)) in entries.into_iter().enumerate() {
                        let subtitle = if entry == Entry::ResumeLast && !has_draft {
                            tr("quick_start.resume_none")
                        } else {
                            entry.hint()
                        };
                        if entry_card(ui, icon, entry.label(), subtitle, enabled) {
                            match app.begin_order_entry(entry) {
                                EntryAction::ChooseFile => {
                                    app.open_dialog();
                                    app.attach_chosen_source();
                                }
                                EntryAction::BlankDrawing | EntryAction::None => {}
                            }
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(16.0);
            draft_card(app, ui);
        });
    });
}

/// The local order draft: its title, stage, open questions, source file
/// and the buttons to resume or clear it.
fn draft_card(app: &mut App, ui: &mut Ui) {
    ui.strong(tr("quick_start.draft_title"));
    ui.add_space(4.0);
    let Some(draft) = app.order_draft.clone() else {
        ui.label(
            egui::RichText::new(tr("quick_start.draft_none"))
                .color(Tokens::text_dim())
                .size(12.0),
        );
        return;
    };
    let missing = draft
        .source
        .as_deref()
        .map(|s| !std::path::Path::new(s).is_file())
        .unwrap_or(false);
    egui::Frame::new()
        .fill(Tokens::panel())
        .stroke(egui::Stroke::new(1.0, Tokens::border()))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_max_width(620.0);
            ui.label(egui::RichText::new(&draft.title).strong().size(14.0));
            ui.label(
                egui::RichText::new(trf("quick_start.draft_stage", &[("stage", &draft.stage)]))
                    .color(Tokens::text_dim())
                    .size(12.0),
            );
            if let Some(source) = &draft.source {
                if missing {
                    ui.label(
                        egui::RichText::new(trf(
                            "quick_start.draft_source_missing",
                            &[("path", source)],
                        ))
                        .color(WARN)
                        .size(12.0),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(trf("quick_start.draft_source", &[("path", source)]))
                            .color(Tokens::text_dim())
                            .size(12.0),
                    );
                }
            }
            if !draft.open_questions.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr("quick_start.draft_questions"))
                        .strong()
                        .size(12.0),
                );
                for question in &draft.open_questions {
                    ui.label(egui::RichText::new(format!("\u{b7} {question}")).size(12.0));
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(Ib::with_text(
                        "quick_start.resume_button",
                        tr("quick_start.resume"),
                    ))
                    .clicked()
                {
                    app.resume_last_order();
                }
                if ui
                    .add(Ib::with_text(
                        "quick_start.clear_button",
                        tr("quick_start.clear_draft"),
                    ))
                    .clicked()
                {
                    app.clear_order_draft();
                }
            });
        });
}

fn get_started(app: &mut App, ui: &mut Ui) {
    // On a phone the recent documents go under the buttons and the page
    // scrolls: side by side they need some 700 points (#1301, #1691).
    if crate::ui::phone::phone() {
        egui::ScrollArea::vertical()
            .id_salt("welcome_get_started")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() - 12.0);
                        start_buttons(app, ui);
                        // A browser keeps no recent documents.
                        if !crate::files::WEB {
                            ui.add_space(20.0);
                            recent_documents(app, ui, true);
                        }
                    });
                });
            });
        return;
    }
    ui.horizontal_top(|ui| {
        ui.add_space(WELCOME_SIDE_MARGIN);
        ui.vertical(|ui| {
            ui.set_width(260.0);
            start_buttons(app, ui);
        });
        // A browser keeps no recent documents.
        if crate::files::WEB {
            return;
        }
        ui.add_space(40.0);
        // As far from the window's right edge as the buttons are from its
        // left, so the table and its scroll bar do not touch it (#2867).
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - WELCOME_SIDE_MARGIN).max(0.0));
            recent_documents(app, ui, false);
        });
    });
}

/// New Document, New From Template, Open and the shortcuts hint.
fn start_buttons(app: &mut App, ui: &mut Ui) {
    if big_button(
        ui,
        icons::Action::New,
        tr("welcome.new_document"),
        crate::shortcuts::shown("Ctrl+N".into()),
    ) {
        app.request_new_document();
    }
    ui.add_space(8.0);
    if big_button(
        ui,
        icons::Action::Template,
        tr("welcome.new_from_template"),
        String::new(),
    ) {
        app.open_template_dialog();
    }
    ui.add_space(8.0);
    if big_button(
        ui,
        icons::Action::Open,
        tr("welcome.open_document"),
        crate::shortcuts::shown("Ctrl+O".into()),
    ) {
        app.open_dialog();
        if app.file.is_some() || app.doc().all_layers().any(|l| !l.shapes.is_empty()) {
            app.show_welcome = false;
        }
    }
    ui.add_space(20.0);
    // A touch screen without keys gets the gestures instead (#1691).
    let hint = if crate::touch_modifiers::offered(ui.ctx()) {
        "welcome.touch_hint"
    } else {
        "welcome.shortcuts_hint"
    };
    ui.label(
        egui::RichText::new(tr(hint))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    crate::ui::thanks::welcome_card(app, ui);
}

/// The recent documents heading, list and Clear button; the list scrolls
/// on its own except on a `phone`, whose whole page scrolls.
fn recent_documents(app: &mut App, ui: &mut Ui, phone: bool) {
    ui.strong(tr("welcome.recent_documents"));
    // As many as Options > General keeps (#4608); a lower number set
    // there leaves out the oldest until the list is next written.
    let kept = app.settings.recent_documents_kept();
    let recent: Vec<_> = app.settings.recent_files.iter().take(kept).cloned().collect();
    if recent.is_empty() {
        ui.label(egui::RichText::new(tr("welcome.no_recent")).color(Tokens::text_dim()));
    }
    ui.add_space(4.0);
    // The list has a scroll area of its own, as tall as the window
    // leaves under the heading, less the Clear button and a margin
    // (#1383); the heading, the button and the left column stay put. On
    // a phone the whole page scrolls instead.
    let clear = if recent.is_empty() {
        0.0
    } else {
        ui.spacing().interact_size.y + ui.spacing().item_spacing.y
    };
    let mut actions = Vec::new();
    // With room, a table across the window: name, location, size and
    // the last edit (#1675); else (a phone, a narrow window) the name
    // over the folder.
    let table = !phone && ui.available_width() >= TABLE_MIN_WIDTH && !recent.is_empty();
    let tz = jiff::tz::TimeZone::system();
    let look = RowLook { table, tz: &tz };
    if app.settings.recent_as_tiles && !recent.is_empty() {
        // Options > General: large thumbnails in a grid (D#5496).
        let mut tiles = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for p in &recent {
                    actions.push((recent_tile(app, ui, p), p));
                }
            });
        };
        if phone {
            tiles(ui);
        } else {
            let height = (ui.available_height() - clear - 12.0).max(RECENT_TILE.y);
            egui::ScrollArea::vertical()
                .id_salt("welcome_recent_list")
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, tiles);
        }
    } else if phone {
        for p in &recent {
            actions.push((recent_row(app, ui, p, &look), p));
        }
    } else {
        if table {
            table_header(ui);
        }
        let header = if table { TABLE_HEADER_H } else { 0.0 };
        let height = (ui.available_height() - clear - 12.0 - header).max(RECENT_ROW.y);
        egui::ScrollArea::vertical()
            .id_salt("welcome_recent_list")
            .max_height(height)
            .auto_shrink([!table, true])
            .show(ui, |ui| {
                for p in &recent {
                    actions.push((recent_row(app, ui, p, &look), p));
                }
            });
    }
    for (action, p) in actions {
        match action {
            RecentAction::None => {}
            RecentAction::Open => {
                app.open_path(p.clone());
                app.show_welcome = false;
            }
            RecentAction::Remove => app.remove_recent(p),
        }
    }
    if !app.settings.recent_files.is_empty()
        && ui.small_button(tr("menu.file.clear_recent")).clicked()
    {
        app.settings.recent_files.clear();
        app.settings.save();
        crate::thumbnails::clear();
        app.recent_thumbs.clear();
    }
}

/// What a click on a recent document's row asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecentAction {
    None,
    Open,
    /// Take it off the list (the x on the row, or the row's right-click
    /// menu), #1152.
    Remove,
}

/// The id of the recent documents row of `path`.
pub(crate) fn recent_row_id(path: &std::path::Path) -> egui::Id {
    egui::Id::new(("welcome_recent_row", path))
}

/// The id of the x that takes `path` off the recent documents list.
pub(crate) fn remove_recent_id(path: &std::path::Path) -> egui::Id {
    egui::Id::new(("welcome_recent_remove", path))
}

/// The room left of the start buttons and right of the recent documents
/// on a desktop (#2867).
const WELCOME_SIDE_MARGIN: f32 = 24.0;
/// The size of a recent document's row (the narrow list's).
const RECENT_ROW: egui::Vec2 = egui::vec2(380.0, 56.0);
/// The recent documents' thumbnail.
const RECENT_THUMB: egui::Vec2 = egui::vec2(64.0, 48.0);
/// The size of a recent document's tile in the grid (D#5496).
const RECENT_TILE: egui::Vec2 = egui::vec2(168.0, 158.0);
/// The tile's thumbnail.
const TILE_THUMB: egui::Vec2 = egui::vec2(160.0, 120.0);
/// The room the remove button takes at a row's right.
const RECENT_X: f32 = 20.0;
/// The width from which the recent documents show as a table (#1675).
const TABLE_MIN_WIDTH: f32 = 560.0;
/// The table's header row.
const TABLE_HEADER_H: f32 = 20.0;
/// The table's columns after the thumbnail: their keys and shares of the
/// width.
const TABLE_COLUMNS: [(&str, f32); 4] = [
    ("welcome.col_name", 0.32),
    ("welcome.col_location", 0.38),
    ("welcome.col_size", 0.12),
    ("welcome.col_modified", 0.18),
];

/// How the recent rows are laid out this frame.
struct RowLook<'a> {
    table: bool,
    /// The time zone the last edits are shown in.
    tz: &'a jiff::tz::TimeZone,
}

/// The left edges and widths of the table's columns in a row spanning
/// `left..right`.
fn table_columns(left: f32, right: f32) -> [(f32, f32); 4] {
    let x0 = left + 4.0 + RECENT_THUMB.x + 10.0;
    let w = (right - RECENT_X - 8.0 - x0).max(0.0);
    let mut x = x0;
    TABLE_COLUMNS.map(|(_, share)| {
        let col = (x, w * share);
        x += w * share;
        col
    })
}

/// The table's header: the columns' names over them.
fn table_header(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), TABLE_HEADER_H),
        egui::Sense::hover(),
    );
    let painter = ui.painter();
    for ((key, _), (x, w)) in TABLE_COLUMNS
        .iter()
        .zip(table_columns(rect.left(), rect.right()))
    {
        let clip = egui::Rect::from_min_max(
            egui::pos2(x, rect.top()),
            egui::pos2(x + w - 6.0, rect.bottom()),
        );
        painter.with_clip_rect(clip).text(
            egui::pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            tr(key),
            egui::FontId::proportional(11.0),
            Tokens::text_dim(),
        );
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, Tokens::border()),
    );
}

/// One recent drawing: its thumbnail (a blank page when it has none), its
/// name and folder, in a table also its size and last edit; a missing
/// file is greyed out. While the pointer is on the row an x at its right
/// takes it off the list, as does Remove from List in its right-click
/// menu (#1152).
fn recent_row(app: &mut App, ui: &mut Ui, path: &std::path::Path, look: &RowLook) -> RecentAction {
    const ROW: egui::Vec2 = RECENT_ROW;
    const THUMB: egui::Vec2 = RECENT_THUMB;
    const X: f32 = RECENT_X;
    // Asked of the disk on a worker thread: a drawing on a share that does
    // not answer never holds the window (#1388).
    let exists = crate::file_presence::exists(path, Some(ui.ctx()));
    let thumb = if exists {
        app.recent_thumbnail(ui.ctx(), path)
    } else {
        None
    };
    // No wider than the room (a phone's page); a table takes it all.
    let row = if look.table {
        egui::vec2(ui.available_width().max(ROW.x), ROW.y)
    } else {
        egui::vec2(ROW.x.min(ui.available_width().max(THUMB.x + 40.0)), ROW.y)
    };
    let (rect, _) = ui.allocate_exact_size(row, egui::Sense::hover());
    let resp = ui.interact(rect, recent_row_id(path), egui::Sense::click());
    let on_row = ui.rect_contains_pointer(rect);
    let painter = ui.painter();
    if exists && on_row {
        painter.rect_filled(rect, 2.0, Tokens::tool_hover());
    }
    let frame = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), THUMB);
    painter.rect_filled(frame, 0.0, egui::Color32::WHITE);
    if let Some(t) = &thumb {
        let size = t.size_vec2();
        let scale = (THUMB.x / size.x.max(1.0)).min(THUMB.y / size.y.max(1.0));
        let r = egui::Rect::from_center_size(frame.center(), size * scale);
        painter.image(
            t.id(),
            r,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    painter.rect_stroke(
        frame,
        0.0,
        egui::Stroke::new(1.0, Tokens::border()),
        egui::StrokeKind::Inside,
    );
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    // A document the Android picker returned has a URI, not a folder.
    // Without the `\\?\` prefix of a canonical Windows path (#3812).
    let folder = path
        .parent()
        .filter(|_| !crate::files::is_document_path(path))
        .map(|d| crate::files::plain_path(d).display().to_string())
        .unwrap_or_default();
    let text_x = frame.right() + 10.0;
    let color = if exists {
        Tokens::text()
    } else {
        Tokens::text_dim()
    };
    if look.table {
        // Each text kept to its column; size and date as the disk last
        // said (read on the worker thread that checks the file is
        // there), empty for a missing file.
        let info = exists
            .then(|| crate::file_presence::info(path))
            .flatten()
            .unwrap_or_default();
        let size = info
            .size
            .map(|b| crate::export::human_size(usize::try_from(b).unwrap_or(usize::MAX)))
            .unwrap_or_default();
        let date = info
            .modified
            .map(|t| crate::time_tracker::date_time(t, look.tz))
            .unwrap_or_default();
        let cells = [
            (name, 13.0, color),
            (folder, 11.0, Tokens::text_dim()),
            (size, 11.0, Tokens::text_dim()),
            (date, 11.0, Tokens::text_dim()),
        ];
        for ((text, size, c), (x, w)) in cells
            .into_iter()
            .zip(table_columns(rect.left(), rect.right()))
        {
            let clip = egui::Rect::from_min_max(
                egui::pos2(x, rect.top()),
                egui::pos2(x + w - 6.0, rect.bottom()),
            );
            painter.with_clip_rect(clip).text(
                egui::pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(size),
                c,
            );
        }
    } else {
        // The texts stop short of the x.
        let clip =
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - X - 8.0, rect.bottom()));
        let texts = painter.with_clip_rect(clip);
        texts.text(
            egui::pos2(text_x, frame.top() + 6.0),
            egui::Align2::LEFT_TOP,
            name,
            egui::FontId::proportional(13.0),
            color,
        );
        texts.text(
            egui::pos2(text_x, frame.top() + 26.0),
            egui::Align2::LEFT_TOP,
            folder,
            egui::FontId::proportional(11.0),
            Tokens::text_dim(),
        );
    }
    let xr = egui::Rect::from_center_size(
        egui::pos2(rect.right() - X / 2.0 - 4.0, rect.center().y),
        egui::vec2(X, X),
    );
    recent_actions(app, ui, path, resp, on_row.then_some(xr), exists)
}

/// What the pointer asks of a recent document's row or tile: the x at
/// `remove` (shown while the pointer is on it), Remove from List in the
/// right-click menu, or a click that opens it.
fn recent_actions(
    app: &mut App,
    ui: &mut Ui,
    path: &std::path::Path,
    resp: egui::Response,
    remove: Option<egui::Rect>,
    exists: bool,
) -> RecentAction {
    let mut action = RecentAction::None;
    // The x shows only while the pointer is on the row; added after the
    // row, it takes the click before the row does.
    if let Some(xr) = remove {
        let x = ui
            .interact(xr, remove_recent_id(path), egui::Sense::click())
            .rich_tip(crate::ui::tips::keyed("welcome.remove_recent"));
        let p = ui.painter();
        if x.hovered() {
            p.rect_filled(xr, 3.0, Tokens::border());
        }
        let c = xr.center();
        let s = egui::Stroke::new(
            1.5,
            if x.hovered() {
                Tokens::text()
            } else {
                Tokens::text_dim()
            },
        );
        p.line_segment([c + egui::vec2(-4.0, -4.0), c + egui::vec2(4.0, 4.0)], s);
        p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], s);
        if x.clicked() {
            action = RecentAction::Remove;
        }
    }
    crate::ui::context_menus::filter_popup(
        egui::Popup::context_menu(&resp),
        &app.settings.context_menus,
        "recent_file",
    )
    .show(|ui| {
        let _menu =
            crate::ui::context_menus::Scope::new(&app.settings.context_menus, "recent_file");
        if crate::ui::context_menus::show_item(ui, "welcome.remove_recent")
            && ui
                .ibutton("welcome.remove_recent")
                .rich_tip(crate::ui::tips::keyed("welcome.remove_recent"))
                .clicked()
        {
            action = RecentAction::Remove;
            ui.close();
        }
    });
    let resp = resp.rich_tip(crate::files::plain_path(path).display().to_string());
    if action == RecentAction::None && exists && resp.clicked() {
        action = RecentAction::Open;
    }
    action
}

/// One recent drawing as a tile of the grid: a large thumbnail (a blank
/// page when it has none) over its name; a missing file is greyed out.
/// The x at the top right and the right-click menu take it off the list
/// as on a row.
fn recent_tile(app: &mut App, ui: &mut Ui, path: &std::path::Path) -> RecentAction {
    let exists = crate::file_presence::exists(path, Some(ui.ctx()));
    let thumb = if exists {
        app.recent_thumbnail(ui.ctx(), path)
    } else {
        None
    };
    let (rect, _) = ui.allocate_exact_size(RECENT_TILE, egui::Sense::hover());
    let resp = ui.interact(rect, recent_row_id(path), egui::Sense::click());
    let on_tile = ui.rect_contains_pointer(rect);
    let painter = ui.painter();
    if exists && on_tile {
        painter.rect_filled(rect, 2.0, Tokens::tool_hover());
    }
    let frame = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), TILE_THUMB);
    painter.rect_filled(frame, 0.0, egui::Color32::WHITE);
    if let Some(t) = &thumb {
        let size = t.size_vec2();
        let scale = (TILE_THUMB.x / size.x.max(1.0)).min(TILE_THUMB.y / size.y.max(1.0));
        let r = egui::Rect::from_center_size(frame.center(), size * scale);
        painter.image(
            t.id(),
            r,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    painter.rect_stroke(
        frame,
        0.0,
        egui::Stroke::new(1.0, Tokens::border()),
        egui::StrokeKind::Inside,
    );
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let color = if exists {
        Tokens::text()
    } else {
        Tokens::text_dim()
    };
    let clip = egui::Rect::from_min_max(
        egui::pos2(frame.left(), frame.bottom()),
        egui::pos2(frame.right(), rect.bottom()),
    );
    painter.with_clip_rect(clip).text(
        egui::pos2(frame.center().x, frame.bottom() + 6.0),
        egui::Align2::CENTER_TOP,
        name,
        egui::FontId::proportional(12.0),
        color,
    );
    let xr = egui::Rect::from_min_size(
        egui::pos2(frame.right() - RECENT_X - 2.0, frame.top() + 2.0),
        egui::vec2(RECENT_X, RECENT_X),
    );
    recent_actions(app, ui, path, resp, on_tile.then_some(xr), exists)
}

fn workspace(app: &mut App, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.strong(tr("welcome.choose_workspace"));
            for (ws, key, desc) in [
                (
                    crate::app::Workspace::Default,
                    "menu.window.workspace_default",
                    "welcome.ws_default_desc",
                ),
                (
                    crate::app::Workspace::Lite,
                    "menu.window.workspace_lite",
                    "welcome.ws_lite_desc",
                ),
                (
                    crate::app::Workspace::Essential,
                    "menu.window.workspace_essential",
                    "welcome.ws_essential_desc",
                ),
                (
                    crate::app::Workspace::Classic,
                    "menu.window.workspace_classic",
                    "welcome.ws_classic_desc",
                ),
                (
                    crate::app::Workspace::Illustration,
                    "menu.window.workspace_illustration",
                    "welcome.ws_illustration_desc",
                ),
                (
                    crate::app::Workspace::PageLayout,
                    "menu.window.workspace_page_layout",
                    "welcome.ws_page_layout_desc",
                ),
                (
                    crate::app::Workspace::Touch,
                    "menu.window.workspace_touch",
                    "welcome.ws_touch_desc",
                ),
            ] {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(
                            app.workspace == ws && !app.custom_workspace_on,
                            egui::RichText::new(tr(key)).size(13.0),
                        )
                        .clicked()
                    {
                        app.pick_workspace(ws);
                        app.save_settings();
                    }
                    ui.label(
                        egui::RichText::new(tr(desc))
                            .color(Tokens::text_dim())
                            .size(11.0),
                    );
                });
            }
            // The everyday commands and tools only, or all of them (#4569).
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let mut simple = app.settings.simple_interface;
                if ui
                    .checkbox(
                        &mut simple,
                        egui::RichText::new(tr("menu.window.simple_interface")).size(13.0),
                    )
                    .changed()
                {
                    app.settings.simple_interface = simple;
                    app.save_settings();
                }
                ui.label(
                    egui::RichText::new(tr("welcome.simple_interface_desc"))
                        .color(Tokens::text_dim())
                        .size(11.0),
                );
            });
            ui.add_space(12.0);
            ui.strong(tr("options.language"));
            let current = crate::i18n::language();
            ui.horizontal_wrapped(|ui| {
                for (code, name) in crate::i18n::LANGUAGES {
                    if ui.selectable_label(current == code, name).clicked() {
                        crate::i18n::set_language(code);
                        app.settings.language = code.to_string();
                        app.settings.save();
                    }
                }
            });
        });
    });
}

/// The What's New history: a row per release, newest first and open, the
/// others closed; a row opens to its paragraph and a link to its release
/// page. Gives the address of a link clicked.
fn news(ui: &mut Ui) -> Option<String> {
    let mut open = None;
    ui.horizontal_top(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.set_max_width(640.0);
            for (i, r) in RELEASES.iter().take(HISTORY_LEN).enumerate() {
                ui.add_space(4.0);
                let heading = egui::RichText::new(news_heading(r)).strong().size(14.0);
                egui::CollapsingHeader::new(heading)
                    .id_salt(news_row_id(r.version))
                    .default_open(i == 0)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(tr(r.body)).selectable(true));
                        ui.add_space(2.0);
                        let url = release_page(r.version);
                        if ui
                            .link(tr("welcome.news.more"))
                            .on_hover_text(&url)
                            .clicked()
                        {
                            open = Some(url);
                        }
                    });
            }
        });
    });
    open
}

fn learn(ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.set_max_width(640.0);
            for (t, b) in [
                ("welcome.learn_1_title", "welcome.learn_1_body"),
                ("welcome.learn_2_title", "welcome.learn_2_body"),
                ("welcome.learn_3_title", "welcome.learn_3_body"),
                ("welcome.learn_4_title", "welcome.learn_4_body"),
                ("welcome.learn_5_title", "welcome.learn_5_body"),
            ] {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(tr(t)).strong().size(14.0));
                ui.label(tr(b));
            }
        });
    });
}

fn templates(app: &mut App, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.strong(tr("welcome.templates"));
            let list = crate::templates::built_in();
            if let Some(i) = crate::ui::template_dialog::strip(ui, &list) {
                if let Some(t) = list.get(i) {
                    let name = app.next_untitled_name();
                    if let Some(doc) = crate::templates::document(t, &name) {
                        app.open_document(doc, None);
                    }
                }
            }
            ui.add_space(6.0);
            if ui.ibutton("tpl.more").clicked() {
                app.open_template_dialog();
            }
            ui.add_space(12.0);
            ui.strong(tr("welcome.my_templates"));
            if ui.ibutton("welcome.open_template").clicked() {
                crate::files::Dialog::new()
                    .add_filter("方寸 Draw 模板", &["tdt", "tdraw"])
                    .pick_file(app, |app, p| app.open_as_template(p));
            }
            let dir = crate::settings::config_dir().map(|d| d.join("templates"));
            if let Some(dir) = dir {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let p = e.path();
                        if p.extension().and_then(|x| x.to_str()) == Some("tdt") {
                            let name = p
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            if ui.button(name).clicked() {
                                app.open_as_template(p.clone());
                            }
                        }
                    }
                }
                ui.label(
                    egui::RichText::new(trf(
                        "welcome.templates_folder",
                        &[("d", &dir.display().to_string())],
                    ))
                    .color(Tokens::text_dim())
                    .size(11.0),
                );
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the Welcome Screen in a window 1200 x 600; the top of
    /// the New Document button's title as drawn.
    fn run(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Option<f32> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| welcome_screen(app, ui));
        });
        out.textures_delta.clear();
        let title = tr("welcome.new_document");
        out.shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == title => Some(t.pos.y),
            _ => None,
        })
    }

    /// #1675: with room, the recent documents are a table across the
    /// window under a header (name, location, size, last edit), the size
    /// and date read from the disk off the window's thread; a missing
    /// file shows neither.
    #[test]
    fn the_recent_documents_are_a_table_with_size_and_date() {
        if crate::files::WEB {
            return;
        }
        let dir = std::env::temp_dir().join(format!("td-recent-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let here = dir.join("here.tdraw");
        std::fs::write(&here, vec![0u8; 3000]).expect("write");
        let gone = dir.join("gone.tdraw");
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::GetStarted;
        app.settings.recent_files = vec![here.clone(), gone.clone()];
        let ctx = crate::theme::ui_context();
        let texts = |ctx: &egui::Context, app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 600.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| welcome_screen(app, ui));
            });
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        };
        let size = crate::export::human_size(3000);
        let mut shown = Vec::new();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(10) {
            shown = texts(&ctx, &mut app);
            if shown.contains(&size) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for key in [
            "welcome.col_name",
            "welcome.col_location",
            "welcome.col_size",
            "welcome.col_modified",
        ] {
            assert!(shown.contains(&tr(key)), "{key} heads a column");
        }
        assert!(shown.contains(&size), "the size: {shown:?}");
        let info = crate::file_presence::info(&here).expect("read");
        let date = crate::time_tracker::date_time(
            info.modified.expect("a date"),
            &jiff::tz::TimeZone::system(),
        );
        assert!(shown.contains(&date), "the last edit {date}: {shown:?}");
        assert_eq!(crate::file_presence::info(&gone), None);
        // The rows take the window's width, past the narrow list's.
        let row = ctx
            .read_response(recent_row_id(&here))
            .expect("the row")
            .rect;
        assert!(row.width() > 600.0, "{row:?}");
        // #2867: and stop short of the window's right edge, as far from
        // it as the buttons are from the left.
        assert!(
            row.right() <= 1200.0 - WELCOME_SIDE_MARGIN,
            "the table touches the right edge: {row:?}"
        );
        // The size and date stand in their columns, right of the name.
        let cols = table_columns(row.left(), row.right());
        assert!(cols[2].0 > cols[1].0 && cols[3].0 > cols[2].0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1288: recent documents below the window are reached with the
    /// wheel.
    #[test]
    fn the_recent_documents_scroll_into_view() {
        if crate::files::WEB {
            return;
        }
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::GetStarted;
        let paths: Vec<std::path::PathBuf> = (0..30)
            .map(|i| std::path::PathBuf::from(format!("/no/such/folder/drawing-{i}.tdraw")))
            .collect();
        app.settings.recent_files = paths.clone();
        app.settings.recent_documents = paths.len();
        let ctx = crate::theme::ui_context();
        run(&ctx, &mut app, Vec::new());
        run(&ctx, &mut app, Vec::new());
        let last = paths.last().expect("a path");
        let bottom = |ctx: &egui::Context| {
            ctx.read_response(recent_row_id(last))
                .expect("the last row is laid out")
                .rect
                .bottom()
        };
        let before = bottom(&ctx);
        assert!(before > 600.0, "{before}");
        run(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(600.0, 300.0))],
        );
        for _ in 0..40 {
            run(
                &ctx,
                &mut app,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -10.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        for _ in 0..30 {
            run(&ctx, &mut app, Vec::new());
        }
        let after = bottom(&ctx);
        assert!(after <= 600.0, "the last row ends at {after}");
    }

    /// #1383: only the list of recent documents scrolls; the New and Open
    /// buttons and the list's heading stay where they are, and the wheel
    /// over the buttons scrolls nothing.
    #[test]
    fn only_the_recent_documents_scroll() {
        if crate::files::WEB {
            return;
        }
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::GetStarted;
        let paths: Vec<std::path::PathBuf> = (0..30)
            .map(|i| std::path::PathBuf::from(format!("/no/such/folder/drawing-{i}.tdraw")))
            .collect();
        app.settings.recent_files = paths.clone();
        app.settings.recent_documents = paths.len();
        let ctx = crate::theme::ui_context();
        run(&ctx, &mut app, Vec::new());
        let new_at = run(&ctx, &mut app, Vec::new()).expect("the New Document button");
        let row = |ctx: &egui::Context, p: &std::path::Path| {
            ctx.read_response(recent_row_id(p))
                .expect("the row is laid out")
                .rect
        };
        let first = row(&ctx, &paths[0]);
        let wheel = |ctx: &egui::Context, app: &mut App, at: egui::Pos2| {
            run(ctx, app, vec![egui::Event::PointerMoved(at)]);
            let mut new_at = None;
            for _ in 0..40 {
                new_at = run(
                    ctx,
                    app,
                    vec![egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: egui::vec2(0.0, -10.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            for _ in 0..30 {
                new_at = run(ctx, app, Vec::new());
            }
            new_at
        };
        // The wheel over the buttons moves neither them nor the list.
        let at = wheel(&ctx, &mut app, egui::pos2(120.0, 150.0));
        assert_eq!(at, Some(new_at));
        assert_eq!(row(&ctx, &paths[0]), first);
        // The wheel over the list scrolls it to its last row, inside the
        // window, and the buttons stay.
        let at = wheel(&ctx, &mut app, first.center());
        assert_eq!(at, Some(new_at));
        let last = row(&ctx, paths.last().expect("a path"));
        assert!(
            last.bottom() <= 600.0,
            "the last row ends at {}",
            last.bottom()
        );
        assert!(row(&ctx, &paths[0]).top() < first.top());
        // The list starts under its heading and never above it: its clip
        // keeps the rows off the heading.
        assert!(first.top() > new_at - 20.0);
    }

    /// The version numbers of `v` (`0.39.0`, `0.39.0-rc.1`) as numbers.
    fn numbers(v: &str) -> Vec<u32> {
        let core = v.split(['-', '+']).next().unwrap_or(v);
        core.split('.')
            .map(|n| n.parse().expect("a number"))
            .collect()
    }

    /// A release PR cannot forget What's New: its newest row is the
    /// version being built (major.minor.patch).
    #[test]
    fn the_newest_release_is_this_version() {
        let newest = RELEASES.first().expect("a release");
        assert_eq!(
            numbers(newest.version),
            numbers(env!("CARGO_PKG_VERSION")),
            "add the What's New paragraph of {} on top of RELEASES (ui/welcome.rs) \
             and drop the oldest; see MAINTAINING.md",
            env!("CARGO_PKG_VERSION")
        );
    }

    /// At most ten releases, newest first, each with its own keys, all of
    /// them in the English file (`every_language_covers_english_keys`
    /// checks the other languages).
    #[test]
    fn the_history_holds_ten_releases_with_their_texts() {
        assert!(!RELEASES.is_empty());
        assert!(
            RELEASES.len() <= HISTORY_LEN,
            "{} releases; drop the oldest",
            RELEASES.len()
        );
        for pair in RELEASES.windows(2) {
            assert!(
                numbers(pair[0].version) > numbers(pair[1].version),
                "{} before {}",
                pair[0].version,
                pair[1].version
            );
            assert!(pair[0].date >= pair[1].date, "{}", pair[0].version);
        }
        let en = crate::i18n::parse(include_str!("../../lang/en.toml"));
        for r in RELEASES {
            let n = numbers(r.version);
            assert_eq!(n.len(), 3, "{}", r.version);
            assert_eq!(r.date.len(), 10, "{}", r.date);
            let stem = format!("welcome.news.v{}_{}", n[0], n[1]);
            assert!(r.title.starts_with(&stem), "{} for {}", r.title, r.version);
            assert!(r.body.starts_with(&stem), "{} for {}", r.body, r.version);
            for key in [r.title, r.body] {
                let text = en
                    .get(key)
                    .unwrap_or_else(|| panic!("{key} not in en.toml"));
                assert!(!text.is_empty(), "{key}");
                assert!(!text.contains('\u{2014}'), "{key} has an em dash");
            }
        }
        assert!(en.contains_key("welcome.news.more"));
    }

    /// Each row's link opens its own version's release page.
    #[test]
    fn each_release_links_to_its_own_page() {
        let mut seen = std::collections::HashSet::new();
        for r in RELEASES {
            let url = release_page(r.version);
            assert_eq!(
                url,
                format!(
                    "https://github.com/mxl2498/fangcun-draw/releases/tag/v{}",
                    r.version
                )
            );
            assert!(seen.insert(url), "{}", r.version);
        }
        assert_eq!(
            release_page("0.39.0"),
            "https://github.com/mxl2498/fangcun-draw/releases/tag/v0.39.0"
        );
    }

    /// One frame of the What's New page alone in a window 1200 x 2000:
    /// the link clicked, if any, and every text drawn with its rectangle.
    fn news_frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> (Option<String>, Vec<(String, egui::Rect)>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 2000.0),
            )),
            events,
            ..Default::default()
        };
        let mut url = None;
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| url = news(ui));
        });
        out.textures_delta.clear();
        let texts = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect();
        (url, texts)
    }

    /// Moves to `at`, presses and lets go there; the link clicked, if any.
    fn news_click(ctx: &egui::Context, at: egui::Pos2) -> Option<String> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut url = news_frame(ctx, vec![egui::Event::PointerMoved(at)]).0;
        url = url.or(news_frame(ctx, vec![button(true)]).0);
        url = url.or(news_frame(ctx, vec![button(false)]).0);
        // Let the row's opening animation end.
        for _ in 0..30 {
            url = url.or(news_frame(ctx, Vec::new()).0);
        }
        url
    }

    fn find(texts: &[(String, egui::Rect)], text: &str) -> Option<egui::Rect> {
        texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// Help > What's New shows the history: every release's row, the
    /// newest open with its paragraph and the others closed.
    #[test]
    fn help_whats_new_opens_the_history() {
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::GetStarted;
        let ctx = crate::theme::ui_context();
        crate::ui::menus::open_whats_new(&mut app);
        assert_eq!(app.welcome_tab, WelcomeTab::News);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 2000.0),
            )),
            ..Default::default()
        };
        let mut texts = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| welcome_screen(&mut app, ui));
            });
            out.textures_delta.clear();
            texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>();
        }
        for r in RELEASES {
            assert!(texts.contains(&news_heading(r)), "{}", r.version);
        }
        assert!(texts.contains(&tr(RELEASES[0].body)));
        for r in &RELEASES[1..] {
            assert!(!texts.contains(&tr(r.body)), "{} is open", r.version);
        }
    }

    /// A click on a closed row opens it to its paragraph and its link,
    /// which opens that release's page; the newest row stays open.
    #[test]
    fn a_click_opens_a_closed_release() {
        if crate::files::WEB {
            return;
        }
        let ctx = crate::theme::ui_context();
        news_frame(&ctx, Vec::new());
        let (_, texts) = news_frame(&ctx, Vec::new());
        let r = &RELEASES[2];
        assert!(find(&texts, &tr(r.body)).is_none(), "{} is open", r.version);
        assert!(find(&texts, &tr(RELEASES[0].body)).is_some());
        let heading = find(&texts, &news_heading(r)).expect("the row's heading");
        assert_eq!(news_click(&ctx, heading.center()), None);
        let (_, texts) = news_frame(&ctx, Vec::new());
        let body = find(&texts, &tr(r.body)).expect("the row opened");
        assert!(body.top() > heading.bottom());
        assert!(find(&texts, &tr(RELEASES[0].body)).is_some());
        assert!(find(&texts, &tr(RELEASES[1].body)).is_none());
        // Its link is the one under its paragraph, and opens its page.
        let link = texts
            .iter()
            .filter(|(t, rect)| *t == tr("welcome.news.more") && rect.top() > body.bottom())
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("the row's link");
        assert_eq!(
            news_click(&ctx, link.center()),
            Some(release_page(r.version))
        );
    }

    /// #3206: the welcome screen's title and captions are not text to
    /// select (no text cursor over them, a drag selects nothing); a
    /// What's New paragraph still is, to copy from.
    #[test]
    fn the_title_is_not_selectable_text() {
        let mut app = App::headless();
        app.show_welcome = true;
        let ctx = crate::theme::ui_context();
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 2000.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| welcome_screen(app, ui));
            });
            out.textures_delta.clear();
            let texts: Vec<(String, egui::Rect)> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect();
            (out.platform_output.cursor_icon, texts)
        };
        let cursor_over = |app: &mut App, text: &str| {
            let (_, texts) = frame(app, Vec::new());
            let at = find(&texts, text).expect(text).center();
            frame(app, vec![egui::Event::PointerMoved(at)]);
            frame(app, vec![egui::Event::PointerMoved(at)]).0
        };
        for tab in [WelcomeTab::GetStarted, WelcomeTab::Learn] {
            app.welcome_tab = tab;
            assert_ne!(cursor_over(&mut app, "方寸 Draw"), egui::CursorIcon::Text);
        }
        app.welcome_tab = WelcomeTab::News;
        assert_eq!(
            cursor_over(&mut app, &tr(RELEASES[0].body)),
            egui::CursorIcon::Text
        );
    }

    /// Q01: the Quick Start home shows the four entries and the local
    /// order draft, and a draft on the home shows its title, stage and
    /// open questions.
    #[test]
    fn the_quick_start_home_shows_the_four_entries_and_the_order_draft() {
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::QuickStart;
        app.order_draft = None;
        fn draw(app: &mut App) -> Vec<String> {
            let ctx = crate::theme::ui_context();
            let mut texts = Vec::new();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 2000.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| welcome_screen(app, ui));
                });
                out.textures_delta.clear();
                texts = out
                    .shapes
                    .iter()
                    .filter_map(|c| match &c.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                        _ => None,
                    })
                    .collect();
            }
            texts
        }
        let texts = draw(&mut app);
        for entry in [
            Entry::Describe,
            Entry::ImportTable,
            Entry::ExistingDrawing,
            Entry::ResumeLast,
        ] {
            assert!(
                texts.iter().any(|t| *t == entry.label()),
                "{entry:?} missing: {texts:?}"
            );
        }
        assert!(
            texts.iter().any(|t| *t == tr("quick_start.draft_none")),
            "{texts:?}"
        );

        let draft = crate::quick_start::OrderDraft::new(Entry::ImportTable);
        app.order_draft = Some(draft.clone());
        let texts = draw(&mut app);
        assert!(texts.iter().any(|t| *t == draft.title), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains(&draft.stage)), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains(&draft.open_questions[0])),
            "{texts:?}"
        );
    }
}

#[cfg(test)]
mod hidden_recent_popup_tests {
    use super::*;

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| welcome_screen(app, ui));
            },
        );
        output.textures_delta.clear();
    }

    fn right_click(app: &mut App, ctx: &egui::Context, position: egui::Pos2) {
        frame(app, ctx, vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        frame(app, ctx, Vec::new());
    }

    #[test]
    fn hidden_recent_menu_closes_without_removing_the_file_or_reopening() {
        let path = std::path::PathBuf::from("missing-context-menu-recent.tdraw");
        let mut app = App::headless();
        app.show_welcome = true;
        app.welcome_tab = WelcomeTab::GetStarted;
        app.settings.recent_files = vec![path.clone()];
        let ctx = crate::theme::ui_context();
        frame(&mut app, &ctx, Vec::new());
        frame(&mut app, &ctx, Vec::new());
        let position = ctx
            .read_response(recent_row_id(&path))
            .expect("recent row")
            .rect
            .center();
        right_click(&mut app, &ctx, position);
        assert!(egui::Popup::is_any_open(&ctx), "default menu opens");
        app.settings
            .context_menus
            .set_visible("recent_file", "welcome.remove_recent", false);
        frame(&mut app, &ctx, Vec::new());
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "existing empty menu closes"
        );
        right_click(&mut app, &ctx, position);
        assert!(!egui::Popup::is_any_open(&ctx), "hidden menu stays closed");
        assert_eq!(app.settings.recent_files, vec![path]);
        app.settings
            .context_menus
            .set_visible("recent_file", "welcome.remove_recent", true);
        frame(&mut app, &ctx, Vec::new());
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "restoring does not reopen it"
        );
        right_click(&mut app, &ctx, position);
        assert!(egui::Popup::is_any_open(&ctx), "a fresh click opens it");
    }
}
