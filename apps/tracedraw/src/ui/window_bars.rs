//! The drawing window's edges, laid out: the
//! vertical scrollbar on the right; along the bottom the document
//! navigator (insert page before, first, previous, "1 of N", next, last,
//! insert page after), the page tabs, a splitter, the horizontal
//! scrollbar; and the Navigator button in the corner. With View >
//! Scrollbars off the two scrollbars and the splitter are left out.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Height of the bottom row and width of the vertical scrollbar.
pub const BAR: f32 = 17.0;
/// One click on a scroll arrow moves the view this many pixels.
pub(crate) const LINE: f32 = 40.0;

/// Draw the scrollbars, the navigator row and the corner button around
/// `canvas` inside `full`.
pub fn window_bars(app: &mut App, ui: &mut Ui, full: Rect, canvas: Rect, ruler: f32) {
    let scrollbars = app.settings.show_scrollbars;
    let p = ui.painter_at(full);
    let row = Rect::from_min_max(
        Pos2::new(full.min.x, full.max.y - BAR),
        Pos2::new(full.max.x - BAR, full.max.y),
    );
    let vbar = Rect::from_min_max(
        Pos2::new(full.max.x - BAR, full.min.y + ruler),
        Pos2::new(full.max.x, full.max.y - BAR),
    );
    let corner = Rect::from_min_max(Pos2::new(full.max.x - BAR, full.max.y - BAR), full.max);
    p.rect_filled(row, 0.0, Tokens::panel());
    if scrollbars {
        p.rect_filled(vbar, 0.0, crate::theme::Tokens::panel());
    }
    p.rect_filled(corner, 0.0, Tokens::panel());
    p.hline(row.x_range(), row.min.y, Stroke::new(1.0, Tokens::border()));

    // Bottom row: navigator, page tabs, splitter, horizontal scrollbar.
    let nav_w = 200.0_f32.min(row.width() * 0.4);
    let nav = Rect::from_min_max(
        Pos2::new(row.min.x + ruler, row.min.y),
        Pos2::new(row.min.x + ruler + nav_w, row.max.y),
    );
    let rest = Rect::from_min_max(Pos2::new(nav.max.x, row.min.y), row.max);
    if !scrollbars {
        // No scrollbars (#1344): the page tabs take the rest of the row,
        // the Navigator button stays in its corner.
        ui.scope_builder(egui::UiBuilder::new().max_rect(nav), |ui| {
            page_navigator(app, ui)
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
            ui.set_clip_rect(rest);
            page_tabs(app, ui, rest)
        });
        super::view_navigator(app, ui, corner, canvas);
        return;
    }
    let split_x = rest.min.x + rest.width() * app.page_tabs_fraction.clamp(0.1, 0.9);
    let tabs = Rect::from_min_max(rest.min, Pos2::new(split_x - 4.0, rest.max.y));
    let grip = Rect::from_min_max(
        Pos2::new(split_x - 4.0, rest.min.y),
        Pos2::new(split_x + 4.0, rest.max.y),
    );
    let hbar = Rect::from_min_max(Pos2::new(split_x + 4.0, rest.min.y + 1.0), rest.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(nav), |ui| {
        page_navigator(app, ui)
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(tabs), |ui| {
        ui.set_clip_rect(tabs);
        page_tabs(app, ui, tabs)
    });
    splitter(app, ui, grip, rest);
    horizontal(app, ui, hbar, canvas);
    vertical(app, ui, vbar, canvas);
    super::view_navigator(app, ui, corner, canvas);
}

/// The extent the scrollbars cover: the page plus one page size around
/// it, grown to include whatever is visible.
fn extent(app: &App, canvas: Rect) -> (f64, f64, f64, f64, f64, f64, f64, f64) {
    let page = app.page_rect();
    let desktop = page.inflate(page.width(), page.height());
    let v = app.view;
    let x0 = v.to_page(canvas.left_top()).x;
    let x1 = v.to_page(canvas.right_top()).x;
    let y1 = v.to_page(canvas.left_top()).y;
    let y0 = v.to_page(canvas.left_bottom()).y;
    (
        desktop.x0.min(x0),
        desktop.x1.max(x1),
        desktop.y0.min(y0),
        desktop.y1.max(y1),
        x0,
        x1,
        y0,
        y1,
    )
}

fn horizontal(app: &mut App, ui: &mut Ui, bar: Rect, canvas: Rect) {
    if bar.width() < BAR * 3.0 {
        return;
    }
    let left = Rect::from_min_size(bar.min, Vec2::new(BAR, bar.height()));
    let right = Rect::from_min_size(
        Pos2::new(bar.max.x - BAR, bar.min.y),
        Vec2::new(BAR, bar.height()),
    );
    let track = Rect::from_min_max(
        Pos2::new(left.max.x, bar.min.y),
        Pos2::new(right.min.x, bar.max.y),
    );
    let p = ui.painter_at(bar);
    p.rect_filled(bar, 0.0, crate::theme::Tokens::panel());
    if arrow_button(ui, left, "hscroll_left", Dir::Left) {
        app.view.pan(Vec2::new(LINE, 0.0));
    }
    if arrow_button(ui, right, "hscroll_right", Dir::Right) {
        app.view.pan(Vec2::new(-LINE, 0.0));
    }
    let (ex0, ex1, _, _, vx0, vx1, _, _) = extent(app, canvas);
    let w = (ex1 - ex0).max(1e-6);
    let t0 = ((vx0 - ex0) / w) as f32;
    let t1 = ((vx1 - ex0) / w) as f32;
    let thumb = Rect::from_min_max(
        Pos2::new(track.min.x + track.width() * t0, track.min.y + 2.0),
        Pos2::new(
            track.min.x + track.width() * t1.max(t0 + 0.03),
            track.max.y - 2.0,
        ),
    );
    let resp = ui.interact(track, egui::Id::new("hscroll"), Sense::click_and_drag());
    let hot = resp.dragged() || resp.hover_pos().is_some_and(|h| thumb.contains(h));
    p.rect_filled(
        thumb,
        0.0,
        if hot {
            crate::theme::Tokens::control_border()
        } else {
            crate::theme::Tokens::slider_rail()
        },
    );
    if resp.dragged() {
        let d = resp.drag_delta().x / track.width() * w as f32;
        app.view.pan(Vec2::new(-d * app.view.zoom, 0.0));
    } else if resp.clicked() {
        // A click on the track pages towards the click.
        if let Some(pos) = resp.interact_pointer_pos() {
            let page = canvas.width() * 0.9;
            if pos.x < thumb.min.x {
                app.view.pan(Vec2::new(page, 0.0));
            } else if pos.x > thumb.max.x {
                app.view.pan(Vec2::new(-page, 0.0));
            }
        }
    }
}

fn vertical(app: &mut App, ui: &mut Ui, bar: Rect, canvas: Rect) {
    if bar.height() < BAR * 3.0 {
        return;
    }
    let up = Rect::from_min_size(bar.min, Vec2::new(bar.width(), BAR));
    let down = Rect::from_min_size(
        Pos2::new(bar.min.x, bar.max.y - BAR),
        Vec2::new(bar.width(), BAR),
    );
    let track = Rect::from_min_max(
        Pos2::new(bar.min.x, up.max.y),
        Pos2::new(bar.max.x, down.min.y),
    );
    let p = ui.painter_at(bar);
    if arrow_button(ui, up, "vscroll_up", Dir::Up) {
        app.view.pan(Vec2::new(0.0, LINE));
    }
    if arrow_button(ui, down, "vscroll_down", Dir::Down) {
        app.view.pan(Vec2::new(0.0, -LINE));
    }
    let (_, _, ey0, ey1, _, _, vy0, vy1) = extent(app, canvas);
    let h = (ey1 - ey0).max(1e-6);
    // Page y grows upwards: the top of the bar is ey1.
    let s0 = ((ey1 - vy1) / h) as f32;
    let s1 = ((ey1 - vy0) / h) as f32;
    let thumb = Rect::from_min_max(
        Pos2::new(track.min.x + 2.0, track.min.y + track.height() * s0),
        Pos2::new(
            track.max.x - 2.0,
            track.min.y + track.height() * s1.max(s0 + 0.03),
        ),
    );
    let resp = ui.interact(track, egui::Id::new("vscroll"), Sense::click_and_drag());
    let hot = resp.dragged() || resp.hover_pos().is_some_and(|h| thumb.contains(h));
    p.rect_filled(
        thumb,
        0.0,
        if hot {
            crate::theme::Tokens::control_border()
        } else {
            crate::theme::Tokens::slider_rail()
        },
    );
    if resp.dragged() {
        let d = resp.drag_delta().y / track.height() * h as f32;
        app.view.pan(Vec2::new(0.0, -d * app.view.zoom));
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let page = canvas.height() * 0.9;
            if pos.y < thumb.min.y {
                app.view.pan(Vec2::new(0.0, page));
            } else if pos.y > thumb.max.y {
                app.view.pan(Vec2::new(0.0, -page));
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// A scroll arrow; repeats while held (after a short delay).
pub(crate) fn arrow_button(ui: &mut Ui, r: Rect, id: &str, dir: Dir) -> bool {
    let key = match dir {
        Dir::Left => "view.scroll_left",
        Dir::Right => "view.scroll_right",
        Dir::Up => "view.scroll_up",
        Dir::Down => "view.scroll_down",
    };
    let resp = ui
        .interact(r, egui::Id::new(id), Sense::click_and_drag())
        .rich_tip(crate::ui::tips::keyed(key));
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.rect_filled(r, 0.0, crate::theme::Tokens::control_border());
    } else if resp.hovered() {
        p.rect_filled(r, 0.0, Tokens::tool_hover());
    }
    chevron(p, r.center(), dir, crate::theme::Tokens::text_dim());
    // Held: fire on press, then every 50 ms after 0.4 s.
    let held_id = egui::Id::new((id, "held"));
    let now = ui.input(|i| i.time);
    if resp.is_pointer_button_down_on() {
        let start = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(held_id, || now));
        ui.ctx().request_repaint();
        if now == start {
            return true;
        }
        let since = now - start;
        if since > 0.4 {
            let last_id = egui::Id::new((id, "last"));
            let last = ui.data(|d| d.get_temp::<f64>(last_id)).unwrap_or(start);
            if now - last >= 0.05 {
                ui.data_mut(|d| d.insert_temp(last_id, now));
                return true;
            }
        }
        false
    } else {
        ui.data_mut(|d| d.remove::<f64>(held_id));
        false
    }
}

fn chevron(p: &egui::Painter, c: Pos2, dir: Dir, color: Color32) {
    let s = Stroke::new(1.4, color);
    let (a, b, d) = match dir {
        Dir::Left => (
            Vec2::new(2.0, -4.0),
            Vec2::new(2.0, 4.0),
            Vec2::new(-2.0, 0.0),
        ),
        Dir::Right => (
            Vec2::new(-2.0, -4.0),
            Vec2::new(-2.0, 4.0),
            Vec2::new(2.0, 0.0),
        ),
        Dir::Up => (
            Vec2::new(-4.0, 2.0),
            Vec2::new(4.0, 2.0),
            Vec2::new(0.0, -2.0),
        ),
        Dir::Down => (
            Vec2::new(-4.0, -2.0),
            Vec2::new(4.0, -2.0),
            Vec2::new(0.0, 2.0),
        ),
    };
    p.line_segment([c + a, c + d], s);
    p.line_segment([c + d, c + b], s);
}

/// The dotted grip between the page tabs and the horizontal scrollbar;
/// dragging it shares the row between them.
fn splitter(app: &mut App, ui: &mut Ui, grip: Rect, rest: Rect) {
    let resp = ui
        .interact(grip, egui::Id::new("page_tabs_splitter"), Sense::drag())
        .rich_tip(crate::ui::tips::keyed("view.page_tabs_splitter"));
    if resp.hovered() || resp.dragged() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::ResizeHorizontal);
    }
    if resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            app.page_tabs_fraction = ((pos.x - rest.min.x) / rest.width().max(1.0)).clamp(0.1, 0.9);
        }
    }
    let p = ui.painter();
    for row in 0..5 {
        for col in 0..2 {
            let c = Pos2::new(
                grip.center().x - 1.5 + col as f32 * 3.0,
                grip.min.y + 3.0 + row as f32 * 2.6,
            );
            p.rect_filled(
                Rect::from_center_size(c, Vec2::splat(1.0)),
                0.0,
                Tokens::text_dim(),
            );
        }
    }
}

/// Insert before, first, previous, "1 of N", next, last, insert after.
pub fn page_navigator(app: &mut App, ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let n = app.doc().pages.len();
        let idx = app.page_index();
        if nav_button(ui, Glyph::AddPage, &tr("status.insert_page_before")) {
            app.insert_page(false);
        }
        if nav_button(ui, Glyph::First, &tr("status.first_page")) {
            app.goto_page(0);
        }
        if nav_button(ui, Glyph::Previous, &tr("status.previous_page")) && idx > 0 {
            app.goto_page(idx - 1);
        }
        let counter = ui.add(
            egui::Label::new(
                egui::RichText::new(trf(
                    "status.page_n_of_m",
                    &[("n", &(idx + 1).to_string()), ("m", &n.to_string())],
                ))
                .size(11.0)
                .color(Tokens::text_dim()),
            )
            .sense(Sense::click()),
        );
        // A double click on "1 of N" opens Go to Page, when there is
        // another page to go to (#3780).
        if counter.double_clicked() && n > 1 {
            app.dialog = crate::ui::dialogs::Dialog::GoToPage { page: idx + 1 };
        }
        // A click on it lists every page by name, to go to one in a long
        // document (#5132).
        if n > 1 {
            let counter = counter.rich_tip(tr("status.page_list_tip"));
            let names: Vec<String> = app.doc().pages.iter().map(|p| p.name.clone()).collect();
            let mut go = None;
            egui::Popup::menu(&counter).show(|ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (i, name) in names.iter().enumerate() {
                        let label = if name.is_empty() {
                            trf("status.page_n", &[("n", &(i + 1).to_string())])
                        } else {
                            format!("{}. {name}", i + 1)
                        };
                        if ui.add(egui::Button::selectable(i == idx, label)).clicked() {
                            go = Some(i);
                            ui.close();
                        }
                    }
                });
            });
            if let Some(i) = go {
                app.goto_page(i);
            }
        }
        if nav_button(ui, Glyph::Next, &tr("status.next_page")) {
            app.goto_page(idx + 1);
        }
        if nav_button(ui, Glyph::Last, &tr("status.last_page")) {
            app.goto_page(n.saturating_sub(1));
        }
        if nav_button(ui, Glyph::AddPage, &tr("status.insert_page_after")) {
            app.insert_page(true);
        }
        // In the space before the page tabs: Multipage View on or off,
        // lit while it is on (#1019).
        ui.add_space(8.0);
        if multipage_button(ui, app.multipage) {
            app.set_multipage(!app.multipage);
        }
        // Next to it: which pages the view shows (#1440), lit while a
        // range of pages is chosen.
        let some = !app.doc().metadata.multipage_pages.is_empty();
        if multipage_pages_button(ui, some) {
            app.dialog = app.multipage_pages_dialog();
        }
    });
}

/// The id of the page bar's button choosing the Multipage View's pages.
pub const MULTIPAGE_PAGES_BUTTON: &str = "page_bar_multipage_pages";

/// The Multipage View's pages: two small pages with a tick on the
/// second, on a lit square while a range of pages is chosen. True when
/// clicked.
fn multipage_pages_button(ui: &mut Ui, some: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, BAR - 1.0), Sense::hover());
    let resp = ui.interact(r, egui::Id::new(MULTIPAGE_PAGES_BUTTON), Sense::click());
    let p = ui.painter();
    if some {
        p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), 2.0, Tokens::tool_active());
    } else if resp.hovered() {
        p.rect_filled(r, 0.0, Tokens::tool_hover());
    }
    let color = if some {
        Tokens::text()
    } else {
        Tokens::text_dim()
    };
    let s = Stroke::new(1.0, color);
    let c = r.center();
    // A page behind, a page in front with a tick: "these pages".
    let back = Rect::from_center_size(c + Vec2::new(-2.0, -1.5), Vec2::new(7.0, 9.0));
    let front = Rect::from_center_size(c + Vec2::new(2.0, 1.5), Vec2::new(7.0, 9.0));
    p.rect_stroke(back, 0.0, s, egui::StrokeKind::Inside);
    p.rect_filled(front, 0.0, Tokens::panel());
    p.rect_stroke(front, 0.0, s, egui::StrokeKind::Inside);
    p.line_segment(
        [
            front.center() + Vec2::new(-2.0, 0.0),
            front.center() + Vec2::new(-0.5, 1.5),
        ],
        s,
    );
    p.line_segment(
        [
            front.center() + Vec2::new(-0.5, 1.5),
            front.center() + Vec2::new(2.0, -1.5),
        ],
        s,
    );
    resp.rich_tip(crate::ui::tips::pair(
        "menu.view.multipage_pages",
        "status.multipage_pages_desc",
    ))
    .clicked()
}

/// The id of the page bar's Multipage View button.
pub const MULTIPAGE_BUTTON: &str = "page_bar_multipage";

/// Multipage View on or off: four small pages, on a lit square while
/// the view is on. True when clicked.
fn multipage_button(ui: &mut Ui, on: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, BAR - 1.0), Sense::hover());
    let resp = ui.interact(r, egui::Id::new(MULTIPAGE_BUTTON), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), 2.0, Tokens::tool_active());
    } else if resp.hovered() {
        p.rect_filled(r, 0.0, Tokens::tool_hover());
    }
    let color = if on {
        Tokens::text()
    } else {
        Tokens::text_dim()
    };
    let s = Stroke::new(1.0, color);
    let c = r.center();
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let page = Rect::from_center_size(c + Vec2::new(dx * 2.75, dy * 3.25), Vec2::new(4.5, 5.5));
        p.rect_stroke(page, 0.0, s, egui::StrokeKind::Inside);
    }
    resp.rich_tip(crate::ui::tips::pair(
        "menu.view.multipage",
        "status.multipage_desc",
    ))
    .clicked()
}

#[derive(Clone, Copy)]
enum Glyph {
    AddPage,
    First,
    Previous,
    Next,
    Last,
}

fn nav_button(ui: &mut Ui, g: Glyph, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(16.0, BAR - 1.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 0.0, Tokens::tool_hover());
    }
    let c = r.center();
    let color = Tokens::text_dim();
    let s = Stroke::new(1.0, color);
    let tri = |p: &egui::Painter, tip: f32| {
        // A filled triangle pointing left (tip < 0) or right.
        p.add(egui::epaint::PathShape::convex_polygon(
            vec![
                c + Vec2::new(tip * 3.5, 0.0),
                c + Vec2::new(-tip * 2.5, -4.5),
                c + Vec2::new(-tip * 2.5, 4.5),
            ],
            color,
            Stroke::NONE,
        ));
    };
    match g {
        Glyph::AddPage => {
            let page = Rect::from_center_size(c, Vec2::new(9.0, 11.0));
            p.rect_stroke(page, 0.0, s, egui::StrokeKind::Inside);
            p.line_segment([c + Vec2::new(-2.5, 0.5), c + Vec2::new(2.5, 0.5)], s);
            p.line_segment([c + Vec2::new(0.0, -2.0), c + Vec2::new(0.0, 3.0)], s);
        }
        Glyph::Previous => tri(p, -1.0),
        Glyph::Next => tri(p, 1.0),
        Glyph::First => {
            p.line_segment([c + Vec2::new(-4.5, -4.5), c + Vec2::new(-4.5, 4.5)], s);
            tri(p, -1.0);
        }
        Glyph::Last => {
            p.line_segment([c + Vec2::new(4.5, -4.5), c + Vec2::new(4.5, 4.5)], s);
            tri(p, 1.0);
        }
    }
    resp.rich_tip(tip).clicked()
}

/// The longer side of the page miniature in a page tab's tip, points
/// (#2932).
const TAB_THUMB: f32 = 140.0;

/// One tab per page, slanted at the sides; the current page's tab is white.
/// The tabs that fit are shown from `App::page_tabs_first`: they slide so
/// the current page's tab shows whenever the page changes, and the mouse
/// wheel over them slides them one tab a notch (#794).
fn page_tabs(app: &mut App, ui: &mut Ui, area: Rect) {
    const SLANT: f32 = 5.0;
    app.page_tab_rects.clear();
    // Arabic or Hebrew names with their words from right to left (#6851).
    let names: Vec<String> = app
        .doc()
        .pages
        .iter()
        .map(|p| crate::ui::tabs::seen_title(&p.name))
        .collect();
    let current = app.page_index();
    let n = names.len();
    if n == 0 {
        return;
    }
    let font = egui::FontId::proportional(12.0);
    let width = |ui: &Ui, name: &str| {
        ui.painter()
            .layout_no_wrap(name.to_string(), font.clone(), Tokens::text())
            .size()
            .x
            + 24.0
    };
    let mut first = app.page_tabs_first.min(n.saturating_sub(1));
    // A new current page: slide just enough for its tab to show whole.
    if app.page_tabs_followed != Some(app.page) {
        app.page_tabs_followed = Some(app.page);
        if current < first {
            first = current;
        } else {
            let room = area.width() - 4.0;
            let widths: Vec<f32> = names[first..=current.min(n - 1).max(first)]
                .iter()
                .map(|name| width(ui, name) - SLANT)
                .collect();
            let mut used: f32 = widths.iter().sum::<f32>() + SLANT;
            let mut k = 0;
            while used > room && first + k < current {
                used -= widths[k];
                k += 1;
            }
            first += k;
        }
    }
    // The wheel over the tabs slides them, one tab a notch.
    if ui.rect_contains_pointer(area) {
        let step = ui.input(|i| {
            i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(delta.y),
                egui::Event::MouseWheel { delta, .. } if delta.x != 0.0 => Some(-delta.x),
                _ => None,
            })
        });
        if let Some(d) = step {
            // The scrollbars and the drawing do not scroll as well.
            crate::ui::field::take_wheel(ui);
            if d > 0.0 {
                first = first.saturating_sub(1);
            } else {
                first = (first + 1).min(n.saturating_sub(1));
            }
        }
    }
    app.page_tabs_first = first;
    // A tab being dragged along the row (#2064): the page it came from
    // and where the pointer took hold of it. While it is held the other
    // tabs slide aside to show where it will land, and it follows the
    // pointer (#2712).
    let drag_key = egui::Id::new("page_tab_drag");
    let (pointer_x, released, down) = ui.input(|inp| {
        (
            inp.pointer.latest_pos().map(|p| p.x),
            inp.pointer.any_released(),
            inp.pointer.any_down(),
        )
    });
    let mut held = ui
        .ctx()
        .data(|d| d.get_temp::<(usize, f32)>(drag_key))
        .filter(|(from, _)| *from < n && *from >= first);
    if held.is_some() && !down && !released {
        // A drag that ended without its tab seeing it (the tab went).
        ui.ctx()
            .data_mut(|d| d.remove_temp::<(usize, f32)>(drag_key));
        held = None;
    }
    let start_x = area.min.x + 4.0;
    let held_to = held.zip(pointer_x).map(|((from, grab), px)| {
        let others: Vec<f32> = (first..n)
            .filter(|j| *j != from)
            .map(|j| width(ui, &names[j]) - SLANT)
            .collect();
        let held_w = width(ui, &names[from]) - SLANT;
        // The dragged tab's middle decides, not the pointer's spot on it.
        let mid = px - grab + held_w / 2.0;
        (from, first + tab_drop_slot(&others, start_x, mid))
    });
    let order = match held_to {
        Some((from, to)) => tab_order(n, from, to),
        None => (0..n).collect(),
    };
    let mut floating: Option<(usize, Rect)> = None;
    let mut x = start_x;
    let mut pending_move: Option<(tracedraw_core::PageId, usize)> = None;
    let mut clicked = None;
    let mut double = None;
    let multi = app.settings.page_tabs_multi_select;
    let (shift, ctrl_click) = ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.ctrl));
    let picked_ids = if multi { app.picked_pages.clone() } else { Vec::new() };
    for &i in order.iter().skip(first) {
        let name = &names[i];
        let galley = ui
            .painter()
            .layout_no_wrap(name.clone(), font.clone(), Tokens::text());
        let w = galley.size().x + 24.0;
        let slot = Rect::from_min_max(Pos2::new(x, area.min.y), Pos2::new(x + w, area.max.y - 1.0));
        if slot.min.x > area.max.x && held_to.is_none_or(|(from, _)| from != i) {
            continue;
        }
        let held_here = held.filter(|(from, _)| *from == i);
        // The dragged tab is drawn where the pointer holds it; its slot
        // shows where it will go.
        let r = match (held_here, pointer_x) {
            (Some((_, grab)), Some(px)) => {
                let left = (px - grab).clamp(area.min.x, (area.max.x - w).max(area.min.x));
                Rect::from_min_max(
                    Pos2::new(left, area.min.y),
                    Pos2::new(left + w, area.max.y - 1.0),
                )
            }
            _ => slot,
        };
        // The tip shows the page's miniature above its name, so the page
        // is found without going to it (#2932).
        let page_id = app.doc().pages.get(i).map(|p| (p.id, p.size));
        let revision = app.engine.revision();
        let resp = crate::ui::tips::rich_tip_with_picture(
            ui.interact(r, egui::Id::new(("page_tab", i)), Sense::click_and_drag()),
            format!("{name}\n{}", tr("view.page_tab_desc")),
            |ui| {
                if let Some((id, size)) = page_id {
                    let thumb = crate::ui::preview::page_thumb(
                        ui,
                        app.doc(),
                        revision,
                        id,
                        TAB_THUMB,
                    );
                    let aspect = (size.width / size.height.max(1e-6)) as f32;
                    let box_size = if aspect >= 1.0 {
                        Vec2::new(TAB_THUMB, TAB_THUMB / aspect.min(8.0))
                    } else {
                        Vec2::new(TAB_THUMB * aspect.max(0.125), TAB_THUMB)
                    };
                    let (rect, _) = ui.allocate_exact_size(box_size, Sense::hover());
                    crate::ui::preview::paint_page_thumb(ui, rect, thumb, size);
                    ui.add_space(4.0);
                }
            },
        );
        // A tab dragged along the row and let go moves its page to the
        // place the other tabs made for it (#2064, #2712).
        if resp.drag_started() {
            let grab = pointer_x.map_or(w / 2.0, |px| px - r.min.x);
            ui.ctx().data_mut(|d| d.insert_temp(drag_key, (i, grab)));
        }
        if resp.drag_stopped() {
            ui.ctx()
                .data_mut(|d| d.remove_temp::<(usize, f32)>(drag_key));
            if let Some((from, to)) = held_to.filter(|(from, _)| *from == i) {
                if to != from {
                    if let Some(id) = app.doc().pages.get(from).map(|p| p.id) {
                        pending_move = Some((id, to));
                    }
                }
            }
        }
        if held_here.is_some() {
            // An empty slot where the tab will land; the tab itself is
            // drawn last, over its neighbours.
            let p = ui.painter();
            p.rect_stroke(
                slot.shrink2(Vec2::new(SLANT, 2.0)),
                2.0,
                Stroke::new(1.0, Tokens::text_dim()),
                egui::StrokeKind::Inside,
            );
            app.page_tab_rects.push((i, slot.intersect(area)));
            floating = Some((i, r));
            x += w - SLANT;
            continue;
        }
        // A selection moved onto the tab goes to its page (#1346).
        app.page_tab_rects.push((i, r.intersect(area)));
        let drop_target = app.page_tab_hover.is_some_and(|(j, _)| j == i);
        let selected = i == current;
        let picked = !selected
            && app
                .doc()
                .pages
                .get(i)
                .is_some_and(|p| picked_ids.contains(&p.id));
        let slant = SLANT;
        let shape = vec![
            Pos2::new(r.min.x, r.min.y),
            Pos2::new(r.max.x, r.min.y),
            Pos2::new(r.max.x - slant, r.max.y),
            Pos2::new(r.min.x + slant, r.max.y),
        ];
        // The current page's tab is highlighted as the active document
        // tab above the rulers is (#2049).
        let fill = if selected {
            crate::theme::Tokens::tab_active()
        } else if resp.hovered() || drop_target || picked {
            Tokens::tool_hover()
        } else {
            Tokens::panel_dark()
        };
        let p = ui.painter();
        p.add(egui::epaint::PathShape::convex_polygon(
            shape.clone(),
            fill,
            Stroke::NONE,
        ));
        let edge = Stroke::new(1.0, Tokens::text_dim());
        p.line_segment([shape[0], shape[3]], edge);
        p.line_segment([shape[3], shape[2]], edge);
        p.line_segment([shape[2], shape[1]], edge);
        if picked {
            // A page picked with the current one: marked along its top.
            p.line_segment(
                [shape[0], shape[1]],
                Stroke::new(2.0, crate::theme::Tokens::tab_active()),
            );
        }
        p.galley(
            Pos2::new(
                r.center().x - galley.size().x / 2.0,
                r.center().y - galley.size().y / 2.0,
            ),
            galley,
            Tokens::text(),
        );
        if resp.double_clicked() {
            double = Some(i);
        } else if resp.clicked() {
            clicked = Some(i);
        }
        // A right click on a tab makes its page the current one and opens
        // the page menu.
        if resp.secondary_clicked() {
            app.goto_page(i);
        }
        let mut action = None;
        crate::ui::context_menus::filter_popup(
            egui::Popup::context_menu(&resp),
            &app.settings.context_menus,
            "page_tabs",
        )
        .show(|ui| {
            let _scope =
                crate::ui::context_menus::Scope::new(&app.settings.context_menus, "page_tabs");
            action = page_tab_menu(app, ui);
        });
        if let Some(a) = action {
            apply_page_tab_action(app, a);
        }
        x += w - slant;
    }
    if let Some((i, r)) = floating {
        let galley = ui
            .painter()
            .layout_no_wrap(names[i].clone(), font.clone(), Tokens::text());
        let shape = vec![
            Pos2::new(r.min.x, r.min.y),
            Pos2::new(r.max.x, r.min.y),
            Pos2::new(r.max.x - SLANT, r.max.y),
            Pos2::new(r.min.x + SLANT, r.max.y),
        ];
        let p = ui.painter();
        let fill = if i == current {
            crate::theme::Tokens::tab_active()
        } else {
            Tokens::tool_hover()
        };
        p.add(egui::epaint::PathShape::convex_polygon(
            shape.clone(),
            fill,
            Stroke::new(1.0, Tokens::text_dim()),
        ));
        p.galley(
            Pos2::new(
                r.center().x - galley.size().x / 2.0,
                r.center().y - galley.size().y / 2.0,
            ),
            galley,
            Tokens::text(),
        );
        ui.ctx().request_repaint();
    }
    // A moved selection resting on another page's tab goes there.
    let (time, ctrl) = ui.input(|i| (i.time, i.modifiers.command || i.modifiers.ctrl));
    app.track_page_tab_drag(time, ctrl);
    if app.page_tab_hover.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(0.1));
    }
    if let Some((page, to)) = pending_move {
        if multi && app.picked_pages.len() > 1 && app.picked_pages.contains(&page) {
            let ids: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
            let picked = app.picked_pages.clone();
            let slot = group_drop_slot(&ids, &picked, page, to);
            app.move_picked_pages(&picked, slot);
        } else {
            app.run(tracedraw_core::Command::MovePage { page, to });
            app.page_tabs_followed = None;
        }
    } else if let Some(i) = clicked {
        if multi {
            pick_page_tab(app, i, shift, ctrl_click);
        }
        app.goto_page(i);
    }
    if let Some(i) = double {
        // Double-clicking a page tab renames the page.
        app.goto_page(i);
        let name = app
            .doc()
            .pages
            .get(i)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        app.dialog = crate::ui::dialogs::Dialog::RenamePage { name };
    }
}

/// A click on page tab `i` with the option to pick several pages on
/// (#5507): Shift picks the pages from the current one to it, Ctrl adds
/// or takes out its page, a plain click picks none.
pub(crate) fn pick_page_tab(app: &mut App, i: usize, shift: bool, ctrl: bool) {
    let ids: Vec<tracedraw_core::PageId> = app.doc().pages.iter().map(|p| p.id).collect();
    let Some(&id) = ids.get(i) else {
        return;
    };
    if shift {
        let cur = ids.iter().position(|p| *p == app.page).unwrap_or(i);
        let (a, b) = (cur.min(i), cur.max(i));
        app.picked_pages = ids[a..=b].to_vec();
    } else if ctrl {
        if app.picked_pages.is_empty() {
            app.picked_pages.push(app.page);
        }
        if let Some(k) = app.picked_pages.iter().position(|p| *p == id) {
            app.picked_pages.remove(k);
        } else {
            app.picked_pages.push(id);
        }
    } else {
        app.picked_pages.clear();
    }
}

/// Where a group of picked pages lands when the tab of `page`, one of
/// them, is dropped at place `to` among the other tabs (#5507): the
/// number of unpicked pages before the page the tab was dropped in front
/// of.
pub(crate) fn group_drop_slot(
    ids: &[tracedraw_core::PageId],
    picked: &[tracedraw_core::PageId],
    page: tracedraw_core::PageId,
    to: usize,
) -> usize {
    let others: Vec<_> = ids.iter().copied().filter(|p| *p != page).collect();
    match others.get(to) {
        Some(&before) => {
            let at = ids.iter().position(|p| *p == before).unwrap_or(ids.len());
            ids[..at].iter().filter(|p| !picked.contains(p)).count()
        }
        None => ids.iter().filter(|p| !picked.contains(p)).count(),
    }
}

/// Where a dragged page tab lands among the other tabs (#2712): the
/// number of `others` (their widths along the row, from `start`) whose
/// middle lies left of `mid`, the dragged tab's middle.
pub(crate) fn tab_drop_slot(others: &[f32], start: f32, mid: f32) -> usize {
    let mut x = start;
    for (k, w) in others.iter().enumerate() {
        if mid < x + w / 2.0 {
            return k;
        }
        x += w;
    }
    others.len()
}

/// The order the `n` page tabs are drawn in while tab `from` is dragged
/// to place `to`: the others keep their order and make room for it.
pub(crate) fn tab_order(n: usize, from: usize, to: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).filter(|j| *j != from).collect();
    if from < n {
        order.insert(to.min(order.len()), from);
    }
    order
}

/// What the page tab menu asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageTabAction {
    Rename,
    InsertAfter,
    InsertBefore,
    Duplicate,
    DuplicateToNewDocument,
    Delete,
    SwitchOrientation,
}

/// The rows of the page tab menu, in order, by their label keys. Every
/// row has a picture and the menu has no separators; the page size and
/// background stay in the Layout menu. An ellipsis marks the rows that
/// open a dialog.
pub(crate) const PAGE_TAB_MENU: [(&str, PageTabAction); 7] = [
    ("menu.layout.rename_page", PageTabAction::Rename),
    ("page_tab.insert_after", PageTabAction::InsertAfter),
    ("page_tab.insert_before", PageTabAction::InsertBefore),
    ("menu.layout.duplicate_page", PageTabAction::Duplicate),
    (
        "page_tab.duplicate_to_new_document",
        PageTabAction::DuplicateToNewDocument,
    ),
    ("page_tab.delete", PageTabAction::Delete),
    (
        "menu.layout.switch_orientation",
        PageTabAction::SwitchOrientation,
    ),
];

/// The menu of a page tab, for the current page.
pub(crate) fn page_tab_menu(app: &App, ui: &mut Ui) -> Option<PageTabAction> {
    let mut out = None;
    let keys = PAGE_TAB_MENU.map(|(key, _)| key);
    for key in crate::ui::context_menu_filter::ordered_keys(&keys)
        .iter()
        .copied()
    {
        let Some((_, action)) = PAGE_TAB_MENU
            .iter()
            .copied()
            .find(|(candidate, _)| *candidate == key)
        else {
            continue;
        };
        let enabled = action != PageTabAction::Delete || app.doc().pages.len() > 1;
        // A clicked row closes the menu itself.
        if crate::ui::menus::item(ui, key, "", enabled) {
            out = Some(action);
        }
    }
    out
}

/// Carry out a page tab menu command on the current page.
pub(crate) fn apply_page_tab_action(app: &mut App, action: PageTabAction) {
    use crate::ui::dialogs::Dialog;
    match action {
        PageTabAction::Rename => {
            let name = app
                .doc()
                .page(app.page)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            app.dialog = Dialog::RenamePage { name };
        }
        PageTabAction::InsertBefore => app.insert_page(false),
        PageTabAction::InsertAfter => app.insert_page(true),
        PageTabAction::Duplicate => app.dialog = Dialog::duplicate_page(),
        PageTabAction::DuplicateToNewDocument => app.duplicate_page_to_new_document(),
        PageTabAction::Delete
            if app.settings.page_tabs_multi_select && app.picked_pages.len() > 1 =>
        {
            let picked = app.picked_pages.clone();
            app.delete_picked_pages(&picked);
        }
        PageTabAction::Delete => {
            if app.doc().pages.len() > 1 {
                app.delete_page();
            }
        }
        PageTabAction::SwitchOrientation => {
            let s = app.page_size();
            let page = app.page;
            let size = tracedraw_core::geometry::Size::new(s.height, s.width);
            app.resize_pages_about_centre(&[page], size, "Switch Page Orientation");
            app.fit_pending = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;

    #[test]
    fn a_dragged_page_tab_lands_by_its_middle() {
        use super::{tab_drop_slot, tab_order};
        // Three other tabs 50 wide from x = 0.
        let others = [50.0, 50.0, 50.0];
        assert_eq!(tab_drop_slot(&others, 0.0, 10.0), 0);
        assert_eq!(tab_drop_slot(&others, 0.0, 30.0), 1);
        assert_eq!(tab_drop_slot(&others, 0.0, 120.0), 2);
        assert_eq!(tab_drop_slot(&others, 0.0, 500.0), 3);
        // The others keep their order and make room.
        assert_eq!(tab_order(4, 1, 0), [1, 0, 2, 3]);
        assert_eq!(tab_order(4, 0, 3), [1, 2, 3, 0]);
        assert_eq!(tab_order(4, 2, 2), [0, 1, 2, 3]);
        assert_eq!(tab_order(3, 0, 9), [1, 2, 0]);
    }

    /// #2712: while "Page 2" is dragged before "Page 1" the tabs swap
    /// places on the row before the button is let go, and letting go
    /// moves the page there.
    #[test]
    fn page_tabs_slide_aside_while_one_is_dragged() {
        use egui::{Event, PointerButton, Pos2};
        crate::i18n::set_language("en");
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.add_page();
        let frame = |app: &mut App, events: Vec<Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        let button = |pos: Pos2, pressed: bool| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, Vec::new());
        frame(&mut app, Vec::new());
        let rect = |app: &App, i: usize| {
            app.page_tab_rects
                .iter()
                .find(|(j, _)| *j == i)
                .map(|(_, r)| *r)
                .expect("tab shown")
        };
        let first = app.doc().pages[0].id;
        let second = app.doc().pages[1].id;
        let (r0, r1) = (rect(&app, 0), rect(&app, 1));
        assert!(r0.min.x < r1.min.x);
        let grab = r1.center();
        frame(&mut app, vec![Event::PointerMoved(grab)]);
        frame(&mut app, vec![button(grab, true)]);
        // Along the row, in steps, to the left of the first tab.
        let to = Pos2::new(r0.min.x + 2.0, grab.y);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            let p = Pos2::new(grab.x + (to.x - grab.x) * t, grab.y);
            frame(&mut app, vec![Event::PointerMoved(p)]);
        }
        frame(&mut app, Vec::new());
        // Still held: the page has not moved, but the first page's tab
        // made room on the left for the dragged one.
        assert_eq!(
            app.doc().pages[0].id,
            first,
            "nothing moves before the drop"
        );
        assert!(
            rect(&app, 0).min.x > rect(&app, 1).min.x,
            "the other tab slid aside: {:?} {:?}",
            rect(&app, 0),
            rect(&app, 1)
        );
        frame(&mut app, vec![button(to, false)]);
        frame(&mut app, Vec::new());
        assert_eq!(app.doc().pages[0].id, second, "dropped first");
        assert_eq!(app.doc().pages[1].id, first);
    }

    /// Live test of 0.41: the Navigator has a key, N in the shortcut
    /// table under View > Navigator (free there, see
    /// `options::tests::no_two_default_commands_share_a_shortcut`). Held,
    /// it shows the Navigator until it is let go; the menu row opens it
    /// until Esc or a click, a click on the picture going there first. A
    /// key the user gives it replaces N.
    #[test]
    fn view_navigator_has_the_key_n() {
        use egui::{Event, Key, Modifiers, PointerButton};
        crate::i18n::set_language("en");
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let frame = |app: &mut App, mut events: Vec<Event>| {
            // The modifiers held, as the window reports them with a key.
            let modifiers = events.iter().find_map(|e| match e {
                Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            });
            if let Some(m) = modifiers {
                events.insert(0, Event::ModifiersChanged(m));
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        let key = |k: Key, pressed: bool, modifiers: Modifiers| Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let popup = |ctx: &egui::Context| {
            ctx.memory(|m| m.area_rect(egui::Id::new("view_navigator_popup")))
        };
        frame(&mut app, Vec::new());
        frame(&mut app, Vec::new());
        let entries = crate::ui::menus::commands(&mut app, &ctx);
        let nav = entries
            .iter()
            .find(|e| e.key == "menu.view.navigator")
            .expect("View > Navigator");
        assert_eq!(nav.shortcut, "N");
        assert_eq!(nav.path, ["menu.view"]);
        // Held: open while down, shut once up.
        frame(&mut app, vec![key(Key::N, true, Modifiers::NONE)]);
        assert!(app.navigator_open, "N held opens it");
        frame(&mut app, Vec::new());
        assert!(app.navigator_open, "and keeps it open while held");
        frame(&mut app, vec![key(Key::N, false, Modifiers::NONE)]);
        assert!(!app.navigator_open, "let go, it closes");
        // Shift+N is not its key.
        frame(&mut app, vec![key(Key::N, true, Modifiers::SHIFT)]);
        assert!(!app.navigator_open);
        frame(&mut app, vec![key(Key::N, false, Modifiers::SHIFT)]);
        // Held with the pointer over the drawing: it comes up at the
        // pointer, not in the corner (#3086).
        let at = egui::pos2(500.0, 380.0);
        frame(&mut app, vec![Event::PointerMoved(at)]);
        frame(&mut app, vec![key(Key::N, true, Modifiers::NONE)]);
        frame(&mut app, Vec::new());
        let r = popup(&ctx).expect("the Navigator");
        assert!(r.contains(at), "{r:?} round {at:?}");
        frame(&mut app, vec![key(Key::N, false, Modifiers::NONE)]);
        assert!(!app.navigator_open);
        // The menu row: open until Esc.
        assert!(crate::ui::menus::run_command(
            &mut app,
            &ctx,
            "menu.view.navigator"
        ));
        frame(&mut app, Vec::new());
        frame(&mut app, Vec::new());
        assert!(app.navigator_open && app.navigator_pinned);
        frame(&mut app, vec![key(Key::Escape, true, Modifiers::NONE)]);
        frame(&mut app, vec![key(Key::Escape, false, Modifiers::NONE)]);
        assert!(
            !app.navigator_open && !app.navigator_pinned,
            "Esc closes it"
        );
        // Open again; passing over the picture does not move the view, a
        // click on it does and closes the Navigator.
        crate::ui::menus::run_command(&mut app, &ctx, "menu.view.navigator");
        frame(&mut app, Vec::new());
        frame(&mut app, Vec::new());
        let pic = popup(&ctx).expect("the Navigator's picture");
        let spot = pic.min + (pic.max - pic.min) * 0.2;
        let before = app.view.origin;
        frame(&mut app, vec![Event::PointerMoved(spot)]);
        assert_eq!(app.view.origin, before, "passing over moves nothing");
        let button = |pressed| Event::PointerButton {
            pos: spot,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![button(true)]);
        assert_ne!(app.view.origin, before, "a press goes there");
        frame(&mut app, vec![button(false)]);
        frame(&mut app, Vec::new());
        assert!(!app.navigator_pinned && !app.navigator_open);
        // A click away closes it too.
        crate::ui::menus::run_command(&mut app, &ctx, "menu.view.navigator");
        frame(&mut app, Vec::new());
        let away = egui::pos2(600.0, 300.0);
        frame(&mut app, vec![Event::PointerMoved(away)]);
        frame(
            &mut app,
            vec![Event::PointerButton {
                pos: away,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!app.navigator_pinned);
        frame(
            &mut app,
            vec![Event::PointerButton {
                pos: away,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        // A key of the user's replaces N.
        app.settings
            .shortcuts
            .push(("menu.view.navigator".into(), "Shift+N".into()));
        frame(&mut app, vec![key(Key::N, true, Modifiers::NONE)]);
        assert!(!app.navigator_open, "N is no longer its key");
        frame(&mut app, vec![key(Key::N, false, Modifiers::NONE)]);
        frame(&mut app, vec![key(Key::N, true, Modifiers::SHIFT)]);
        assert!(app.navigator_open, "Shift+N is");
        frame(&mut app, vec![key(Key::N, false, Modifiers::SHIFT)]);
        assert!(!app.navigator_open);
        assert!(!app.navigator_pinned, "held, it does not stay open");
    }

    /// View > Scrollbars hides the drawing window's scrollbars: the
    /// drawing gets their room on the right, the page tabs and the
    /// Navigator button stay, and the command shows them again (#1344).
    #[test]
    fn view_scrollbars_hides_and_shows_them() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let frame = |ctx: &egui::Context, app: &mut App| {
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
            }
        };
        let drawn = |ctx: &egui::Context, id: &str| ctx.read_response(egui::Id::new(id)).is_some();
        frame(&ctx, &mut app);
        assert!(app.settings.show_scrollbars, "shown by default");
        assert!(drawn(&ctx, "vscroll") && drawn(&ctx, "hscroll"));
        let with = app.canvas_rect;
        assert!(crate::ui::menus::run_command(
            &mut app,
            &ctx,
            "menu.view.scrollbars"
        ));
        assert!(!app.settings.show_scrollbars);
        frame(&ctx, &mut app);
        assert!(!drawn(&ctx, "vscroll") && !drawn(&ctx, "hscroll"));
        assert!(!drawn(&ctx, "vscroll_up") && !drawn(&ctx, "hscroll_left"));
        let without = app.canvas_rect;
        assert!(
            (without.right() - with.right() - super::BAR).abs() < 0.5,
            "{with:?} {without:?}"
        );
        assert_eq!(without.bottom(), with.bottom(), "the page tabs stay");
        assert!(drawn(&ctx, "view_navigator"));
        assert!(
            ctx.read_response(egui::Id::new(("page_tab", 0usize)))
                .is_some(),
            "the page tab"
        );
        assert!(crate::ui::menus::run_command(
            &mut app,
            &ctx,
            "menu.view.scrollbars"
        ));
        frame(&ctx, &mut app);
        assert!(drawn(&ctx, "vscroll"));
        assert_eq!(app.canvas_rect, with);
    }

    /// #5507: with the option on, Shift and Ctrl clicks on page tabs
    /// pick several pages, which move together and are deleted together,
    /// each in one undo step.
    #[test]
    fn picked_page_tabs_move_and_go_together() {
        use super::{apply_page_tab_action, group_drop_slot, pick_page_tab, PageTabAction as A};
        let mut app = App::headless();
        app.settings.page_tabs_multi_select = true;
        for _ in 0..4 {
            app.insert_page(true);
        }
        let ids: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 5);
        // Plain click on 1, Shift on 2, Ctrl on 4: pages 1, 2 and 4.
        pick_page_tab(&mut app, 1, false, false);
        app.goto_page(1);
        pick_page_tab(&mut app, 2, true, false);
        pick_page_tab(&mut app, 4, false, true);
        assert_eq!(app.picked_pages, vec![ids[1], ids[2], ids[4]]);
        // Page 2's tab dropped at the very front: all three go first.
        let picked = app.picked_pages.clone();
        let slot = group_drop_slot(&ids, &picked, ids[2], 0);
        assert_eq!(slot, 0);
        app.move_picked_pages(&picked, slot);
        let now: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(now, vec![ids[1], ids[2], ids[4], ids[0], ids[3]]);
        app.undo();
        let back: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(back, ids, "one undo puts them back");
        // Delete Page in the tab menu deletes all three.
        apply_page_tab_action(&mut app, A::Delete);
        let left: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(left, vec![ids[0], ids[3]]);
        assert_eq!(app.page, ids[3]);
        app.undo();
        assert_eq!(app.doc().pages.len(), 5);
        // A plain click picks none again.
        pick_page_tab(&mut app, 0, false, false);
        assert!(app.picked_pages.is_empty());
    }

    #[test]
    fn the_page_tab_menu_inserts_duplicates_turns_and_deletes_pages() {
        use super::{apply_page_tab_action, PageTabAction as A};
        use crate::ui::dialogs::Dialog;
        let mut app = App::headless();
        let first = app.page;
        apply_page_tab_action(&mut app, A::InsertAfter);
        assert_eq!(app.doc().pages.len(), 2);
        assert_eq!(app.page_index(), 1);
        app.goto_page(0);
        apply_page_tab_action(&mut app, A::InsertBefore);
        assert_eq!(app.doc().pages.len(), 3);
        assert_eq!(app.page_index(), 0);
        assert_eq!(app.doc().pages[1].id, first);
        app.goto_page(1);
        // Duplicate opens its dialog with the defaults and changes nothing yet.
        apply_page_tab_action(&mut app, A::Duplicate);
        assert_eq!(app.doc().pages.len(), 3);
        assert_eq!(
            app.dialog,
            Dialog::DuplicatePage {
                before: false,
                contents: true
            }
        );
        app.dialog = Dialog::None;
        app.duplicate_page(false, true);
        assert_eq!(app.doc().pages.len(), 4);
        assert_eq!(app.page_index(), 2);
        let s = app.page_size();
        apply_page_tab_action(&mut app, A::SwitchOrientation);
        let t = app.page_size();
        assert!((s.width - t.height).abs() < 1e-9 && (s.height - t.width).abs() < 1e-9);
        apply_page_tab_action(&mut app, A::Delete);
        assert_eq!(app.doc().pages.len(), 3);
        apply_page_tab_action(&mut app, A::Rename);
        assert!(matches!(app.dialog, Dialog::RenamePage { .. }));
        // The last page is never deleted.
        let mut one = App::headless();
        apply_page_tab_action(&mut one, A::Delete);
        assert_eq!(one.doc().pages.len(), 1);
    }

    fn frame(ctx: &egui::Context, f: impl FnOnce(&mut egui::Ui)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut f = Some(f);
        let mut out = ctx.run_ui(input, |ui| {
            if let Some(f) = f.take() {
                f(ui);
            }
        });
        out.textures_delta.clear();
    }

    /// The rows as the menu draws them, found by clicking each in turn.
    fn replayed_rows(app: &App) -> Vec<(String, super::PageTabAction)> {
        use crate::ui::menus::replay;
        let ctx = crate::theme::ui_context();
        let mut out = Vec::new();
        for i in 0.. {
            replay::start(i);
            let mut action = None;
            frame(&ctx, |ui| action = super::page_tab_menu(app, ui));
            let (hit, rows) = replay::finish();
            if let (Some(k), Some(a)) = (hit, action) {
                out.push((k, a));
            }
            if i + 1 >= rows {
                break;
            }
        }
        out
    }

    #[test]
    fn the_page_tab_menu_has_seven_rows_in_order_each_with_a_picture() {
        use super::PageTabAction as A;
        use crate::i18n::tr;
        let mut app = App::headless();
        app.insert_page(true);
        let rows = replayed_rows(&app);
        let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "menu.layout.rename_page",
                "page_tab.insert_after",
                "page_tab.insert_before",
                "menu.layout.duplicate_page",
                "page_tab.duplicate_to_new_document",
                "page_tab.delete",
                "menu.layout.switch_orientation",
            ]
        );
        let actions: Vec<A> = rows.iter().map(|(_, a)| *a).collect();
        assert_eq!(
            actions,
            [
                A::Rename,
                A::InsertAfter,
                A::InsertBefore,
                A::Duplicate,
                A::DuplicateToNewDocument,
                A::Delete,
                A::SwitchOrientation
            ]
        );
        // Every row has a picture; the two insert rows have their own.
        use crate::ui::menu_glyphs::{for_key, Glyph};
        let ctx = crate::theme::ui_context();
        frame(&ctx, |ui| {
            let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16.0, 16.0));
            for k in &keys {
                assert!(
                    crate::ui::menus::draw_menu_picture(ui.painter(), r, k, egui::Color32::GRAY),
                    "{k} has no picture"
                );
            }
        });
        assert_eq!(
            for_key("page_tab.insert_after"),
            Some(Glyph::PageInsertAfter)
        );
        assert_eq!(
            for_key("page_tab.insert_before"),
            Some(Glyph::PageInsertBefore)
        );
        assert_eq!(for_key("page_tab.delete"), Some(Glyph::PageDelete));
        assert_eq!(
            for_key("menu.layout.duplicate_page"),
            Some(Glyph::PageDuplicate)
        );
        // An ellipsis only where a dialog opens.
        for (k, a) in &rows {
            let dialog = matches!(a, A::Rename | A::Duplicate);
            assert_eq!(tr(k).ends_with("..."), dialog, "{k}: {}", tr(k));
        }
        // With one page, Delete is greyed and cannot be hit.
        let one = App::headless();
        let keys: Vec<String> = replayed_rows(&one).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys.len(), 6);
        assert!(!keys.iter().any(|k| k == "page_tab.delete"));
    }

    #[test]
    fn the_page_tab_menu_has_no_separators() {
        // The menu is exactly as tall as seven rows stacked.
        let app = App::headless();
        let ctx = crate::theme::ui_context();
        let mut heights = [0.0f32; 3];
        frame(&ctx, |ui| {
            let measure = |ui: &mut egui::Ui, f: &mut dyn FnMut(&mut egui::Ui)| {
                ui.vertical(|ui| f(ui)).response.rect.height()
            };
            heights[0] = measure(ui, &mut |ui| {
                crate::ui::menus::item(ui, "menu.layout.rename_page", "", true);
            });
            heights[1] = measure(ui, &mut |ui| {
                crate::ui::menus::item(ui, "menu.layout.rename_page", "", true);
                crate::ui::menus::item(ui, "menu.layout.rename_page", "", true);
            });
            heights[2] = measure(ui, &mut |ui| {
                super::page_tab_menu(&app, ui);
            });
        });
        let step = heights[1] - heights[0];
        let seven = heights[0] + 6.0 * step;
        assert!(
            (heights[2] - seven).abs() < 0.5,
            "menu {} vs seven rows {seven}",
            heights[2]
        );
    }

    #[test]
    fn the_duplicate_page_dialog_puts_the_copy_where_asked_and_undoes() {
        use crate::ui::dialogs::Dialog;
        let mut app = App::headless();
        let first = app.page;
        app.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
            radius: 0.0,
            corners: None,
        })
        .expect("shape");
        let count = |app: &App, i: usize| -> usize {
            app.doc().pages[i]
                .layers
                .iter()
                .map(|l| l.shapes.len())
                .sum()
        };
        assert_eq!(
            Dialog::duplicate_page(),
            Dialog::DuplicatePage {
                before: false,
                contents: true
            }
        );
        // Before, layers only: the copy is first, current and empty.
        app.duplicate_page(true, false);
        assert_eq!(app.doc().pages.len(), 2);
        assert_eq!(app.page_index(), 0);
        assert_ne!(app.page, first);
        assert_eq!(app.doc().pages[1].id, first);
        assert_eq!(count(&app, 0), 0);
        assert_eq!(count(&app, 1), 1);
        assert_eq!(
            app.doc().pages[0].layers.len(),
            app.doc().pages[1].layers.len()
        );
        app.undo();
        assert_eq!(app.doc().pages.len(), 1);
        // After, with contents: the copy follows and is current.
        app.page = first;
        app.duplicate_page(false, true);
        assert_eq!(app.doc().pages.len(), 2);
        assert_eq!(app.page_index(), 1);
        assert_eq!(app.doc().pages[0].id, first);
        assert_eq!(count(&app, 1), 1);
    }

    /// Duplicate Page to New Document (#2510): a new untitled drawing in
    /// its own tab with a copy of the current page, its size, layers and
    /// objects; the drawing it came from keeps its pages.
    #[test]
    fn duplicate_page_to_new_document_opens_a_copy_of_the_page() {
        use super::{apply_page_tab_action, PageTabAction};
        let mut app = App::headless();
        app.insert_page(true);
        let second = app.page;
        app.run(tracedraw_core::Command::ResizePage {
            page: second,
            size: tracedraw_core::geometry::Size::new(100.0, 50.0),
        });
        app.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
            radius: 0.0,
            corners: None,
        })
        .expect("shape");
        let tabs = app.docs.len();
        let layers = app.doc().page(second).map(|p| p.layers.len()).ok();
        apply_page_tab_action(&mut app, PageTabAction::DuplicateToNewDocument);
        assert_eq!(app.docs.len(), tabs + 1);
        assert!(app.file.is_none());
        assert_eq!(app.doc().pages.len(), 1);
        let page = &app.doc().pages[0];
        assert_eq!(app.page, page.id);
        assert_eq!(Some(page.layers.len()), layers);
        let shapes: usize = page.layers.iter().map(|l| l.shapes.len()).sum();
        assert_eq!(shapes, 1);
        let s = app.page_size();
        assert!((s.width - 100.0).abs() < 1e-9 && (s.height - 50.0).abs() < 1e-9);
        assert!(app.engine.undo_label().is_none());
        // The first drawing keeps both pages.
        app.switch_document(tabs - 1);
        assert_eq!(app.doc().pages.len(), 2);
    }

    #[test]
    fn layout_duplicate_page_opens_the_dialog() {
        use crate::ui::dialogs::Dialog;
        use crate::ui::menus::replay;
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        for i in 0.. {
            replay::start(i);
            frame(&ctx, |ui| crate::ui::menus::layout_menu(&mut app, ui));
            let (hit, rows) = replay::finish();
            if hit.as_deref() == Some("menu.layout.duplicate_page") {
                break;
            }
            assert!(i + 1 < rows, "no Duplicate Page row");
            app.dialog = Dialog::None;
        }
        assert_eq!(app.dialog, Dialog::duplicate_page());
        assert_eq!(app.doc().pages.len(), 1);
    }

    #[test]
    fn insert_page_before_and_after_the_current_one() {
        let mut app = App::headless();
        let first = app.page;
        app.insert_page(true);
        assert_eq!(app.page_index(), 1);
        let second = app.page;
        app.goto_page(0);
        app.insert_page(false);
        assert_eq!(app.page_index(), 0);
        let ids: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[1], first);
        assert_eq!(ids[2], second);
        // One undo step each: one Undo takes the page away, where it was
        // a page added at the end and then moved, two steps.
        let names: Vec<String> = app.doc().pages.iter().map(|p| p.name.clone()).collect();
        assert_eq!(app.engine.undo_label(), Some("Insert Page"));
        app.undo();
        let left: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(left, vec![first, second]);
        app.redo();
        let back: Vec<String> = app.doc().pages.iter().map(|p| p.name.clone()).collect();
        assert_eq!(back, names);
    }

    #[test]
    fn the_page_border_and_shadow_are_hit_but_not_the_page_inside() {
        let app = App::headless();
        let paper = crate::canvas::page_screen_rect(&app);
        let right_mid = egui::pos2(paper.max.x, paper.center().y);
        assert!(crate::canvas::on_page_frame(&app, right_mid));
        // In the shadow band to the right.
        assert!(crate::canvas::on_page_frame(
            &app,
            right_mid + egui::vec2(4.0, 0.0)
        ));
        // Well inside the page, and far outside it: no.
        assert!(!crate::canvas::on_page_frame(&app, paper.center()));
        assert!(!crate::canvas::on_page_frame(
            &app,
            right_mid + egui::vec2(40.0, 0.0)
        ));
    }
}

#[cfg(test)]
mod context_menu_settings_tests {
    use super::*;

    #[test]
    fn reordered_page_tab_context_menu_click_uses_the_visible_row() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.context_menus.set_order(
            "page_tabs",
            "",
            &["menu.layout.switch_orientation", "menu.layout.rename_page"],
        );
        let frame = |events| {
            crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
            let mut chosen = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _scope = crate::ui::context_menus::Scope::new(
                        &app.settings.context_menus,
                        "page_tabs",
                    );
                    chosen = page_tab_menu(&app, ui);
                },
            );
            output.textures_delta.clear();
            chosen
        };
        assert_eq!(frame(Vec::new()), None);
        let rows = crate::ui::menus::ROWS.with(|rows| rows.borrow().clone());
        let (key, rect) = rows.first().expect("first page action");
        assert_eq!(key, "menu.layout.switch_orientation");
        let pos = rect.center();
        assert_eq!(
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }
            ]),
            None
        );
        assert_eq!(
            frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]),
            Some(PageTabAction::SwitchOrientation)
        );
        assert_eq!(app.doc().pages.len(), 1);
    }

    #[test]
    fn hidden_page_tab_rows_preserve_all_other_page_actions() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.add_page();
        for key in ["menu.layout.rename_page", "page_tab.delete"] {
            app.settings
                .context_menus
                .set_visible("page_tabs", key, false);
        }
        let draw = |scoped: bool| {
            crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _scope = scoped.then(|| {
                    crate::ui::context_menus::Scope::new(&app.settings.context_menus, "page_tabs")
                });
                page_tab_menu(&app, ui);
            });
            out.textures_delta.clear();
            crate::ui::menus::ROWS.with(|rows| rows.borrow().clone())
        };
        let hidden = draw(true);
        for (key, _) in PAGE_TAB_MENU {
            let visible = !["menu.layout.rename_page", "page_tab.delete"].contains(&key);
            assert_eq!(
                hidden.iter().any(|(drawn, _)| drawn == key),
                visible,
                "{key}"
            );
        }
        let ordinary = draw(false);
        for (key, _) in PAGE_TAB_MENU {
            assert!(ordinary.iter().any(|(drawn, _)| drawn == key), "{key}");
        }
    }
}
