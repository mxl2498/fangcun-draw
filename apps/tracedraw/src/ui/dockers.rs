//! Dockers: Properties, Objects (layer manager) and Hints.

use crate::ui::btn_icons::IconUi;
use crate::app::{App, DockerDrag, DockerPlace, DockerTab};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::pattern_pick::{PatternAction, PatternPickers};
use crate::ui::slider::Settled;
use crate::ui::tips::RichTip;
use egui::Ui;

#[path = "properties_classic.rs"]
mod classic;
use tracedraw_core::document::FillLook;
use tracedraw_core::patch::{FillField, FillMix, StrokeField, StrokeMix};
use tracedraw_core::{
    document::ShapeKind, Arrowhead, Color, ColorBlend, Command, Fill, Fountain, FountainKind,
    FountainRepeat, Pattern, PatternTile, Procedural, ProceduralParam, ProceduralParams,
    ProceduralPattern, Stop, Stroke, Texture, TextureKind,
};

/// The vertical strip of docker tabs on the right edge of the window.
/// Height of a docker's title bar (it runs across the tab column too).
pub const TITLE_H: f32 = 27.0;
/// The slot at the top of each tab where its close cross shows while
/// the pointer is over the tab (#docker tabs).
const CLOSE_SLOT: f32 = 16.0;

/// Where a tab's close cross sits: the slot at the top of the tab `bg`.
pub fn tab_close_rect(bg: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(bg.min.x, bg.min.y + 2.0),
        egui::vec2(bg.width(), CLOSE_SLOT - 2.0),
    )
}

/// The width of a docker tab column.
pub const STRIP_W: f32 = 27.0;

/// The fill of a docker tab: the docker in front takes the theme's
/// colour for the tab in front, the light blue of the document tab in
/// front on the light themes (the High Contrast theme's highlight
/// there). It was the frame colour of windows, a grey hardly apart from
/// the other tabs (#2316).
pub(crate) fn tab_fill(active: bool, hovered: bool) -> egui::Color32 {
    use crate::theme::{Theme, Tokens};
    if active {
        if crate::theme::theme() == Theme::HighContrast {
            Tokens::window_border()
        } else {
            Tokens::tab_active()
        }
    } else if hovered {
        Tokens::icon_off()
    } else {
        Tokens::tab()
    }
}

/// A docker tab column: the open dockers of the column at `place` as
/// vertical tabs (an icon on top, the name running downwards), grey, the
/// open one in the colour of the tab in front ([`tab_fill`]), then the
/// button that adds a docker. A tab dragged moves its docker (see
/// [`drag_overlay`]).
pub fn tab_strip(app: &mut App, ui: &mut Ui, place: DockerPlace) {
    let full = ui.max_rect();
    // The title bar's part and the line along the docker.
    ui.painter()
        .rect_filled(full, 0.0, crate::theme::Tokens::tab_strip());
    let line_x = if strip_at_left(place) {
        full.right() - 0.5
    } else {
        full.left() + 0.5
    };
    ui.painter().vline(
        line_x,
        (full.top() + TITLE_H)..=full.bottom(),
        egui::Stroke::new(1.0, crate::theme::Tokens::window_border()),
    );
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    ui.add_space(TITLE_H);
    // More tabs than the column's height: the column slides, with
    // arrows at its ends and the mouse wheel over it, so the last tabs
    // and the add button stay in reach (#950).
    let salt = format!("docker_tabs_{}", place as u8);
    crate::ui::overflow::column(ui, &salt, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let (tabs, front, shown) = app.docker_column(place);
        let lower_group = app.docker_lower_group(place).to_vec();
        let tabs = strip_order(tabs, &lower_group);
        let lower_from = tabs.len() - lower_group.iter().filter(|t| tabs.contains(t)).count();
        // Where the lower part of a split column starts this frame or the
        // last: the lower group's tabs start there too (#4372).
        let lower_top = ui.ctx().data(|d| d.get_temp::<(u64, f32)>(lower_top_id(place)));
        let nr_now = ui.ctx().cumulative_frame_nr();
        let mut laid = Vec::with_capacity(tabs.len());
        let galleys: Vec<_> = tabs
            .iter()
            .map(|tab| {
                ui.painter().layout_no_wrap(
                    tab_name(*tab),
                    egui::FontId::proportional(12.0),
                    Tokens::text(),
                )
            })
            .collect();
        let compact = icons_only(&tabs, app.settings.docker_tabs_icons_only);
        // The upper group of a split column taller than the room above the
        // lower docker: its tabs show their pictures alone (the one in front
        // keeps its name), so they stay above the line instead of running
        // into the lower group (#4533).
        let squeeze_upper = !lower_group.is_empty()
            && match lower_top {
                Some((f, y)) if f + 1 >= nr_now => {
                    let room = y - ui.cursor().top() - 6.0;
                    let need: f32 = tabs[..lower_from]
                        .iter()
                        .zip(&galleys)
                        .map(|(t, g)| {
                            let icon_h = if tab_icon(*t).is_some() { 24.0 } else { 0.0 };
                            tab_height(icon_h, g.size().x, false)
                        })
                        .sum();
                    need > room
                }
                _ => false,
            };
        for (k, (tab, galley)) in tabs.into_iter().zip(galleys).enumerate() {
            if k == lower_from && !lower_group.is_empty() {
                // The lower group of a split column (#4372): a line across
                // the strip, its tabs from the height of the lower docker
                // when there is room above.
                let gap = match lower_top {
                    Some((f, y)) if f + 1 >= nr_now => (y - ui.cursor().top()).max(6.0),
                    _ => 6.0,
                };
                let (g, _) =
                    ui.allocate_exact_size(egui::vec2(full.width(), gap), egui::Sense::hover());
                ui.painter().hline(
                    g.x_range().shrink(4.0),
                    g.bottom() - 3.0,
                    egui::Stroke::new(1.0, crate::theme::Tokens::window_border()),
                );
            }
            let name = tab_name(tab);
            let below = app.docker_below(place) == Some(tab);
            let active = shown && (front == tab || below);
            let w = galley.size().x;
            let gh = galley.size().y;
            let icon_h = if tab_icon(tab).is_some() { 24.0 } else { 0.0 };
            // A slot at the top of the tab for the close cross, shown while
            // the pointer is over the tab.
            // Pictures alone: the panel in front still shows its name, so
            // the one open is read at a glance (#4121).
            let pictured = compact || (squeeze_upper && k < lower_from && tab_icon(tab).is_some());
            let named = !pictured || active;
            let h = tab_height(icon_h, w, !named);
            let (r, resp) =
                ui.allocate_exact_size(egui::vec2(full.width(), h), egui::Sense::click_and_drag());
            laid.push((tab, r));
            let bg = if strip_at_left(place) {
                egui::Rect::from_min_max(r.min, egui::pos2(r.max.x - 1.0, r.max.y))
            } else {
                egui::Rect::from_min_max(egui::pos2(r.min.x + 1.0, r.min.y), r.max)
            };
            let fill = tab_fill(active, resp.hovered());
            ui.painter().rect_filled(bg, 0.0, fill);
            let close = tab_close_rect(bg);
            let over_close = resp.hover_pos().is_some_and(|p| close.contains(p));
            if resp.hovered() {
                let col = if over_close {
                    Tokens::text()
                } else {
                    Tokens::text_dim()
                };
                let c = close.center();
                let s = egui::Stroke::new(1.3, col);
                ui.painter()
                    .line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], s);
                ui.painter()
                    .line_segment([c + egui::vec2(3.5, -3.5), c + egui::vec2(-3.5, 3.5)], s);
            }
            let resp = if over_close {
                resp.rich_tip(tr("docker.close_docker"))
            } else {
                resp.rich_tip(format!("{name}\n{}", tr("docker.tab_desc")))
            };
            if let Some(icon) = tab_icon(tab) {
                let ir = egui::Rect::from_center_size(
                    egui::pos2(bg.center().x, r.min.y + CLOSE_SLOT + 7.0 + icon_h / 2.0),
                    egui::vec2(16.0, 16.0),
                );
                icon(ui.painter(), ir);
            }
            if named {
                let text_top = r.min.y + CLOSE_SLOT + 7.0 + icon_h;
                let mut ts = egui::epaint::TextShape::new(
                    egui::pos2(bg.center().x + gh / 2.0, text_top),
                    galley,
                    Tokens::text(),
                );
                if active && crate::theme::theme() == crate::theme::Theme::HighContrast {
                    ts.override_text_color = Some(crate::theme::on_highlight());
                }
                ts.angle = std::f32::consts::FRAC_PI_2;
                ui.painter().add(ts);
            }
            // A tab dragged moves its docker; not when a finger slides a
            // long column along its length to reach the tabs below (#1997).
            if resp.drag_started_by(egui::PointerButton::Primary)
                && !crate::ui::overflow::finger_sliding(ui.ctx())
            {
                let grab = resp
                    .interact_pointer_pos()
                    .map(|p| p - r.min)
                    .unwrap_or(egui::vec2(12.0, 12.0));
                app.docker_drag = Some(DockerDrag {
                    tab,
                    grab: egui::vec2(grab.x.min(60.0), grab.y.min(TITLE_H)),
                    last: None,
                });
            }
            if resp.clicked() {
                let on_close = resp
                    .interact_pointer_pos()
                    .is_some_and(|p| close.contains(p));
                // A locked docker keeps its place: its close button does
                // nothing until it is unlocked (#3953).
                if on_close {
                    if !app.docker_locked(tab) {
                        app.close_docker(tab);
                    }
                } else {
                    click_tab(app, place, tab);
                }
            }
            crate::ui::context_menus::filter_popup(
                egui::Popup::context_menu(&resp)
                    .id(egui::Id::new(("docker_tab_menu", tab.key())))
                    .style(crate::ui::menus::menu_popup_style),
                &app.settings.context_menus,
                "docker_tabs",
            )
            .show(|ui| {
                let _scope = crate::ui::context_menus::Scope::new(
                    &app.settings.context_menus,
                    "docker_tabs",
                );
                crate::ui::menus::body(ui, |ui| {
                    docker_context_menu(app, ui, tab);
                })
            });
        }
        // Where the tabs lie this frame, within the part of the column on
        // screen: a tab dragged onto the column goes in between the two
        // it is dropped between (#1051).
        let shown_part = ui.clip_rect();
        let strip = egui::Rect::from_x_y_ranges(
            full.x_range(),
            shown_part.top().max(full.top() + TITLE_H)..=shown_part.bottom().min(full.bottom()),
        );
        let nr = ui.ctx().cumulative_frame_nr();
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                strip_id(place),
                StripLayout {
                    frame: nr,
                    strip,
                    tabs: laid,
                    lower_from,
                },
            )
        });
        // The panel list: three dots.
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(full.width(), 22.0), egui::Sense::hover());
        let resp = ui.interact(r, more_button_id(place), egui::Sense::click());
        let c = r.center() + egui::vec2(0.5, 0.0);
        if resp.hovered() {
            ui.painter().rect_filled(
                egui::Rect::from_center_size(c, egui::vec2(18.0, 18.0)),
                0.0,
                crate::theme::Tokens::icon_off(),
            );
        }
        for dx in [-4.5, 0.0, 4.5] {
            ui.painter().circle_filled(
                c + egui::vec2(dx, 0.0),
                1.4,
                crate::theme::Tokens::text_dim(),
            );
        }
        let resp = resp.rich_tip(tr("docker.add_docker"));
        // The panels in the groups of the Window menu, each row a box
        // ticked at a panel open anywhere, the panel's picture (the one
        // its tab shows, or a blank where it has none), its name: ticking
        // opens it in front of this column, unticking closes it.
        egui::Popup::menu(&resp)
            .id(more_menu_id(place))
            .style(crate::ui::menus::menu_popup_style)
            .show(|ui| {
                crate::ui::menus::body(ui, |ui| {
                    let row = |ui: &mut Ui, app: &mut App, tab: DockerTab| {
                        let open = app.docker_open(tab);
                        let pic = tab_icon(tab);
                        let pic = pic
                            .as_ref()
                            .map(|f| f as &dyn Fn(&egui::Painter, egui::Rect));
                        if crate::ui::menus::check_pic(ui, tab.key(), "", open, pic) {
                            if open {
                                app.close_docker(tab);
                            } else {
                                open_from_list(app, tab, place);
                            }
                        }
                    };
                    for (i, group) in DockerTab::MENU_GROUPS.iter().enumerate() {
                        if i > 0 {
                            crate::ui::menus::sep(ui);
                        }
                        for tab in group.iter() {
                            row(ui, app, *tab);
                        }
                        if i == 5 {
                            crate::ui::menus::sep(ui);
                            for tab in DockerTab::EFFECTS_MENU {
                                row(ui, app, tab);
                            }
                        }
                    }
                    // The Fangcun Assistant panel is listed only while
                    // Options > General > "Fangcun Assistant panel" is on.
                    if crate::ui::assistant_docker::listed(app) {
                        crate::ui::menus::sep(ui);
                        row(ui, app, DockerTab::Assistant);
                    }
                })
            });
    });
}

/// A docker ticked in the three-dot list of the column at `place`: in
/// front of it, or under a locked docker there, which stays (#4254).
pub(crate) fn open_from_list(app: &mut App, tab: DockerTab, place: DockerPlace) {
    if !app.open_beside_locked(tab, place) {
        app.move_docker(tab, place, None);
    }
}

/// The three-dot button at the end of the tab column at `place`.
pub fn more_button_id(place: DockerPlace) -> egui::Id {
    egui::Id::new(("docker_more", place as u8))
}

/// The panel list the three-dot button of the column at `place` opens.
pub fn more_menu_id(place: DockerPlace) -> egui::Id {
    egui::Id::new(("docker_add_menu", place as u8))
}

/// A column's tab strip as last drawn: the part of it on screen and its
/// tabs' rectangles.
#[derive(Clone)]
struct StripLayout {
    frame: u64,
    strip: egui::Rect,
    tabs: Vec<(DockerTab, egui::Rect)>,
    /// The first of `tabs` in the lower group of a split column (#4372);
    /// `tabs.len()` when the column shows one docker.
    lower_from: usize,
}

/// Where the lower part of the split column at `place` starts (#4372),
/// with the frame it was drawn in.
fn lower_top_id(place: DockerPlace) -> egui::Id {
    egui::Id::new(("docker_lower_top", place as u8))
}

/// Where a docker dragged over a column's tab strip goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum StripDrop {
    /// Among the column's tabs (the upper group of a split column),
    /// before this tab (last of them when none).
    Upper(Option<DockerTab>),
    /// Into the lower group of a split column, at this place among its
    /// tabs (#4372).
    Lower(usize),
    /// At this place among the tabs of a column shown whole.
    At(usize),
}

fn strip_id(place: DockerPlace) -> egui::Id {
    egui::Id::new(("docker_tab_strip", place as u8))
}

/// A docker dragged with the pointer at `p` over a column's tab strip
/// (drawn this frame or the last): the column, the place among its
/// other tabs it would take, and the line marking that place.
fn strip_drop(
    ctx: &egui::Context,
    p: egui::Pos2,
    dragged: DockerTab,
) -> Option<(DockerPlace, StripDrop, egui::Rect)> {
    let nr = ctx.cumulative_frame_nr();
    [
        DockerPlace::Right,
        DockerPlace::RightInner,
        DockerPlace::Left,
        DockerPlace::LeftInner,
    ]
    .into_iter()
    .find_map(|place| {
        let l = ctx.data(|d| d.get_temp::<StripLayout>(strip_id(place)))?;
        if l.frame + 1 < nr || !l.strip.contains(p) {
            return None;
        }
        let split = l.lower_from < l.tabs.len();
        let others: Vec<(DockerTab, egui::Rect, bool)> = l
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| *t != dragged)
            .map(|(k, (t, r))| (*t, *r, k >= l.lower_from))
            .collect();
        let index = others.iter().filter(|o| o.1.center().y < p.y).count();
        let y = match (
            index.checked_sub(1).and_then(|i| others.get(i)),
            others.get(index),
        ) {
            (_, Some(next)) => next.1.top(),
            (Some(last), None) => last.1.bottom(),
            (None, None) => l.strip.top(),
        };
        // A tab slid out of view: the line stays at the strip's end.
        let y = y.clamp(l.strip.top() + 1.5, l.strip.bottom() - 1.5);
        let line = egui::Rect::from_x_y_ranges(l.strip.x_range(), (y - 1.5)..=(y + 1.5));
        let upper_n = others.iter().filter(|o| !o.2).count();
        // Past the line between the groups of a split column: the lower
        // group (#4372).
        let first_lower = others.iter().find(|o| o.2).map(|o| o.1.top());
        let drop = if !split {
            StripDrop::At(index)
        } else if first_lower.is_some_and(|t| p.y >= t - 4.0) || index > upper_n {
            StripDrop::Lower(index.saturating_sub(upper_n))
        } else {
            StripDrop::Upper(others.get(index).filter(|o| !o.2).map(|o| o.0))
        };
        Some((place, drop, line))
    })
}

/// The places a docker can go, a dot at the one it has (a tab's menu and
/// a docker's title menu). A side's second column is offered while the
/// column at that side's edge holds another docker (a docker alone in
/// it would only come back there).
fn docker_context_menu(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    const PLACES: [(&str, DockerPlace); 5] = [
        ("bars.right", DockerPlace::Right),
        ("docker.right_inner", DockerPlace::RightInner),
        ("bars.left", DockerPlace::Left),
        ("docker.left_inner", DockerPlace::LeftInner),
        ("bars.floating", DockerPlace::Floating),
    ];
    let current = app.docker_place(tab);
    // A floating panel docks back where it was, first in its menu
    // (#3950, #4247).
    if current == Some(DockerPlace::Floating) {
        if crate::ui::menus::item(ui, "docker.dock_back", "", true) {
            app.dock_back(tab);
        }
        crate::ui::menus::sep(ui);
    }
    for key in crate::ui::context_menu_filter::ordered_keys(&[
        "bars.right",
        "docker.right_inner",
        "bars.left",
        "docker.left_inner",
        "bars.floating",
        "docker.stack_below",
        "docker.lock_docker",
        "docker.close_docker",
        "docker.close_all_dockers",
    ])
    .iter()
    .copied()
    {
        if let Some((_, place)) = PLACES
            .iter()
            .copied()
            .find(|(candidate, _)| *candidate == key)
        {
            let enabled = !place.is_inner() || can_take_inner(app, place, tab);
            if crate::ui::menus::radio_if(ui, key, "", current == Some(place), enabled)
                && current != Some(place)
            {
                app.move_docker(tab, place, None);
            }
        } else if key == "docker.stack_below" {
            stack_item(app, ui, tab);
        } else if key == "docker.lock_docker" {
            lock_item(app, ui, tab);
        } else if key == "docker.close_docker" {
            crate::ui::menus::sep(ui);
            // A locked docker cannot be closed (#3953).
            let open = !app.docker_locked(tab);
            if crate::ui::menus::item(ui, key, "", open) {
                app.close_docker(tab);
            }
        } else if key == "docker.close_all_dockers" {
            // Every open panel at once, the locked ones kept (#4436).
            if crate::ui::menus::item(ui, key, "", app.open_docker_list().len() > 1) {
                app.close_all_dockers();
            }
        }
    }
    // A window of its own, for another monitor (#2884); grey where the
    // system cannot open more windows (the web, Android).
    let own = app.docker_in_own_window(tab);
    let can = crate::ui::detached::can_detach(ui.ctx());
    if crate::ui::menus::check_if(ui, "docker.own_window", own, can || own) {
        app.set_docker_own_window(tab, !own);
    }
}

/// Show Below in a docker's menus: ticked while `tab` is in the lower
/// group of its column (#4372), under the front docker; ticking stacks it
/// there, unticking puts it back among the upper tabs (#2312). Offered
/// for a docker of a column that holds another docker.
fn stack_item(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    let Some(place) = app
        .docker_place(tab)
        .filter(|p| *p != DockerPlace::Floating)
    else {
        return;
    };
    let below = app.docker_in_lower(place, tab);
    let enabled = app.docker_column(place).0.len() > 1;
    crate::ui::menus::sep(ui);
    if crate::ui::menus::check_if(ui, "docker.stack_below", below, enabled) {
        if below {
            app.unstack_tab(place, tab);
        } else {
            app.stack_docker(tab, place);
        }
    }
}

/// Lock Docker in a docker's menus (#3953): a locked docker stays in
/// front of its column and cannot be closed; a docker opened there goes
/// under it (or to the side's second column when the one under it is
/// locked too). Off by default. Offered for a docker in a column.
fn lock_item(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    if app.docker_place(tab).is_none_or(|p| p == DockerPlace::Floating) {
        return;
    }
    let locked = app.docker_locked(tab);
    if crate::ui::menus::check_if(ui, "docker.lock_docker", locked, true) {
        app.set_docker_locked(tab, !locked);
    }
}

/// `tab` can go into the second column at `inner`: the column is there
/// already, or the column at that side's edge holds a docker other than
/// `tab` for it to stand beside.
fn can_take_inner(app: &App, inner: DockerPlace, tab: DockerTab) -> bool {
    !app.docker_column(inner).0.is_empty()
        || app.docker_column(inner.edge()).0.iter().any(|t| *t != tab)
}

/// The collapse button's two triangles in `r`: pointing right for a
/// column at the window's right edge, left for one at the left edge.
pub(crate) fn fold_arrows(r: egui::Rect, at_left: bool) -> [[egui::Pos2; 3]; 2] {
    let dir = if at_left { -1.0 } else { 1.0 };
    [-3.5f32, 3.0].map(|dx| {
        let c = r.center() + egui::vec2(dx * dir, 0.0);
        [
            c + egui::vec2(-2.5 * dir, -4.5),
            c + egui::vec2(2.5 * dir, 0.0),
            c + egui::vec2(-2.5 * dir, 4.5),
        ]
    })
}

/// A column's tab strip lies at the window's left edge: the other
/// column's (the default column's in a right-to-left language).
/// A side's second column has its strip at the same side as the column at
/// that side's edge.
pub(crate) fn strip_at_left(place: DockerPlace) -> bool {
    (place.edge() == DockerPlace::Left) != crate::i18n::is_rtl()
}

/// Where the window drawing keeps, each frame, the docker columns on
/// screen (their places and rects: the tab strip and the docker), for the
/// drop targets of a dragged docker and of the palette.
pub const DOCKER_COLUMNS: &str = "docker_column_rects";

/// The docker columns the last layout put on screen (see
/// [`DOCKER_COLUMNS`]).
pub fn column_rects(ctx: &egui::Context) -> Vec<(DockerPlace, egui::Rect)> {
    ctx.data(|d| d.get_temp::<Vec<(DockerPlace, egui::Rect)>>(egui::Id::new(DOCKER_COLUMNS)))
        .unwrap_or_default()
}

/// Where a docker dropped with the pointer at `p` goes, in a window
/// `screen` wide with the docker columns `columns` on screen: over a
/// column into it; within [`crate::ui::bars::EDGE_ZONE`] of a side the
/// column there; within that distance of the drawing's side of a side's
/// only column a second column there, beside it; elsewhere floating.
pub fn drop_target(
    screen: egui::Rect,
    columns: &[(DockerPlace, egui::Rect)],
    p: egui::Pos2,
) -> DockerPlace {
    let zone = crate::ui::bars::EDGE_ZONE;
    if let Some((place, _)) = columns.iter().find(|(_, r)| r.contains(p)) {
        return *place;
    }
    let (left, right) = if crate::i18n::is_rtl() {
        (DockerPlace::Right, DockerPlace::Left)
    } else {
        (DockerPlace::Left, DockerPlace::Right)
    };
    if p.x <= screen.left() + zone {
        return left;
    }
    if p.x >= screen.right() - zone {
        return right;
    }
    for (place, r) in columns {
        if place.is_inner() || columns.iter().any(|(q, _)| *q == place.inner()) {
            continue;
        }
        let gap = if strip_at_left(*place) {
            p.x - r.right()
        } else {
            r.left() - p.x
        };
        if (0.0..=zone).contains(&gap) && p.y >= r.top() && p.y <= r.bottom() {
            return place.inner();
        }
    }
    DockerPlace::Floating
}

/// The band (or, floating, the window) a dragged docker would take: a
/// column on screen, a new second column beside the side's column, or a
/// column at the window's edge.
fn drop_zone(
    screen: egui::Rect,
    menu_h: f32,
    columns: &[(DockerPlace, egui::Rect)],
    place: DockerPlace,
    p: egui::Pos2,
    grab: egui::Vec2,
) -> egui::Rect {
    let top = screen.top() + menu_h;
    let w = STRIP_W + 340.0;
    if let Some((_, r)) = columns.iter().find(|(q, _)| *q == place) {
        return *r;
    }
    if place.is_inner() {
        if let Some((_, r)) = columns.iter().find(|(q, _)| *q == place.edge()) {
            return if strip_at_left(place) {
                egui::Rect::from_min_max(
                    egui::pos2(r.right(), r.top()),
                    egui::pos2(r.right() + w, r.bottom()),
                )
            } else {
                egui::Rect::from_min_max(
                    egui::pos2(r.left() - w, r.top()),
                    egui::pos2(r.left(), r.bottom()),
                )
            };
        }
    }
    match place {
        DockerPlace::Floating => {
            egui::Rect::from_min_size(p - grab, crate::app::FloatingDocker::DEFAULT_SIZE)
        }
        place if strip_at_left(place) => egui::Rect::from_min_max(
            egui::pos2(screen.left(), top),
            egui::pos2(screen.left() + w, screen.bottom()),
        ),
        _ => egui::Rect::from_min_max(
            egui::pos2(screen.right() - w, top),
            egui::pos2(screen.right(), screen.bottom()),
        ),
    }
}

/// The share of a column's docker part, from its bottom, where a dragged
/// docker dropped stacks under the docker in front (#2312).
pub const STACK_ZONE: f32 = 0.35;

/// A docker dragged with the pointer at `p` over the lower part of a
/// shown column's docker (the lowest [`STACK_ZONE`] of it, drawn this
/// frame or the last): the column and the band the docker would take.
/// Not over the column's own front docker alone, nor for the docker
/// already shown below there.
fn stack_drop(
    app: &App,
    ctx: &egui::Context,
    p: egui::Pos2,
    dragged: DockerTab,
) -> Option<(DockerPlace, egui::Rect)> {
    if crate::ui::phone::phone() {
        return None;
    }
    let nr = ctx.cumulative_frame_nr();
    DockerPlace::COLUMNS.into_iter().find_map(|place| {
        let b = ctx.data(|d| d.get_temp::<ColumnBody>(body_id(place)))?;
        let (tabs, front, shown) = app.docker_column(place);
        if b.frame + 1 < nr || !shown || tabs.is_empty() || !b.rect.contains(p) {
            return None;
        }
        let top = b.rect.bottom() - b.rect.height() * STACK_ZONE;
        if p.y < top
            || app.docker_in_lower(place, dragged)
            || (front == dragged && tabs.len() < 2)
        {
            return None;
        }
        let split = place
            .column_index()
            .map_or(crate::app::DockerStack::DEFAULT_SPLIT, |i| {
                app.docker_stacks[i].split
            });
        let (_, _, lower) = stack_rects(b.rect, split);
        Some((place, lower))
    })
}

/// A docker being moved: the band or window it would take shows under the
/// pointer, and the release puts it there (also when the pointer has left
/// the window: the last place it was seen counts).
pub fn drag_overlay(app: &mut App, ctx: &egui::Context, menu_h: f32) {
    let Some(mut drag) = app.docker_drag else {
        return;
    };
    let screen = ctx.content_rect();
    let (pointer, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let Some(p) = pointer.or(drag.last) else {
        if !down {
            app.docker_drag = None;
        }
        return;
    };
    drag.last = Some(p);
    app.docker_drag = Some(drag);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("docker_drag_overlay"),
    ));
    let fill = egui::Color32::from_rgba_unmultiplied(0x1E, 0x78, 0xD7, 46);
    let edge = egui::Stroke::new(1.5, egui::Color32::from_rgb(0x1E, 0x78, 0xD7));
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    // Over a column's tabs: a line between the two tabs it would go
    // between, and the release puts it there, so the tabs of a column
    // can be put in any order (#1051).
    if let Some((place, drop, line)) = strip_drop(ctx, p, drag.tab) {
        painter.rect_filled(line, 0.0, edge.color);
        if !down {
            app.docker_drag = None;
            match drop {
                StripDrop::At(index) => app.insert_docker(drag.tab, place, index),
                StripDrop::Upper(before) => app.insert_docker_upper(drag.tab, place, before),
                StripDrop::Lower(at) => app.stack_docker_at(drag.tab, place, at),
            }
        }
        return;
    }
    // Over the lower part of a column's docker: the dragged docker goes
    // under the one in front there, the two stacked (#2312).
    if let Some((place, zone)) = stack_drop(app, ctx, p, drag.tab) {
        painter.rect(zone, 2.0, fill, edge, egui::StrokeKind::Inside);
        if !down {
            app.docker_drag = None;
            app.stack_docker(drag.tab, place);
        }
        return;
    }
    let columns = column_rects(ctx);
    let mut place = drop_target(screen, &columns, p);
    // A docker alone in its column, dropped beside it: it stays.
    if place.is_inner() && !can_take_inner(app, place, drag.tab) {
        place = place.edge();
    }
    let zone = drop_zone(screen, menu_h, &columns, place, p, drag.grab);
    painter.rect(zone, 2.0, fill, edge, egui::StrokeKind::Inside);
    if !down {
        app.docker_drag = None;
        let at = (place == DockerPlace::Floating).then_some(zone.min);
        // Dropped where it already is: nothing moves.
        let same = app.docker_place(drag.tab) == Some(place) && place != DockerPlace::Floating;
        if !same {
            app.move_docker(drag.tab, place, at);
        }
    }
}

/// The floating dockers, each in a window of its own with a title bar
/// (its name; a menu with its places; close), resizable at its edges.
/// Dragging the title moves it (near a side it docks there).
pub fn floating_dockers(app: &mut App, ctx: &egui::Context) {
    let tabs: Vec<DockerTab> = app.floating_dockers.iter().map(|f| f.tab).collect();
    let own_windows = crate::ui::detached::can_detach(ctx);
    for tab in tabs {
        let Some(fd) = app.floating_dockers.iter_mut().find(|f| f.tab == tab) else {
            continue;
        };
        let raise = app.raise_docker == Some(tab);
        if raise {
            app.raise_docker = None;
        }
        if fd.own_window && own_windows {
            if raise {
                let id = egui::ViewportId::from_hash_of(("docker_window", tab.key()));
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            own_window(app, ctx, tab);
            continue;
        }
        ctx.data_mut(|d| d.remove::<egui::Pos2>(own_window_opened_at(tab)));
        let screen = ctx.content_rect();
        let mut pos = fd.pos;
        pos.x = pos
            .x
            .clamp(screen.left(), (screen.right() - 60.0).max(screen.left()));
        pos.y = pos
            .y
            .clamp(screen.top(), (screen.bottom() - TITLE_H).max(screen.top()));
        let size = fd.size;
        let place = std::mem::take(&mut fd.place);
        let mut window = egui::Window::new(tab_name(tab))
            .id(egui::Id::new(("floating_docker", tab.key())))
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(true)
            .default_size(size)
            .default_pos(pos)
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::Tokens::field())
                    .stroke(egui::Stroke::new(
                        1.0,
                        crate::theme::Tokens::window_border(),
                    ))
                    .shadow(crate::theme::shadow(egui::epaint::Shadow {
                        offset: [0, 3],
                        blur: 10,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(50),
                    })),
            );
        if place {
            window = window.current_pos(pos).fixed_size(size);
        }
        let shown = window.show(ctx, |ui| {
            ui.set_min_size(ui.available_size());
            docker_title(app, ui, tab, DockerPlace::Floating);
            let content = ui.available_rect_before_wrap();
            let inner = content.shrink2(egui::vec2(8.0, 6.0));
            let mut page = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            page.set_clip_rect(content.intersect(ui.clip_rect()));
            ui.advance_cursor_after_rect(content);
            docker_page(app, &mut page, tab);
        });
        if let Some(shown) = shown {
            if raise {
                ctx.move_to_top(shown.response.layer_id);
            }
            if let Some(fd) = app.floating_dockers.iter_mut().find(|f| f.tab == tab) {
                let r = shown.response.rect;
                if r.is_finite() && r.width() >= 120.0 && r.height() >= 120.0 {
                    fd.pos = r.min;
                    fd.size = r.size();
                }
            }
        }
    }
}

/// Where the window of `tab`'s own was opened on the desktop: the place
/// it is given every frame, so the system leaves it where the user puts it.
fn own_window_opened_at(tab: DockerTab) -> egui::Id {
    egui::Id::new(("docker_window_opened_at", tab.key()))
}

/// The smallest window of its own a panel gets.
const OWN_WINDOW_MIN: egui::Vec2 = egui::vec2(200.0, 160.0);

/// A floating panel in a window of the system of its own (#2884), which
/// can go to another monitor: the panel's title bar (its name, the menu
/// with its places, close) over its page. It opens where the panel
/// floated, or where its window was last; where it goes and how large it
/// is are kept. Closing the window closes the panel; Own Window unticked
/// in the title's menu brings it back to float in the main window.
fn own_window(app: &mut App, ctx: &egui::Context, tab: DockerTab) {
    let Some(fd) = app.floating_dockers.iter().find(|f| f.tab == tab).copied() else {
        return;
    };
    let key = own_window_opened_at(tab);
    let at = ctx.data(|d| d.get_temp::<egui::Pos2>(key)).or_else(|| {
        let at = fd
            .desktop
            .or_else(|| crate::ui::detached::desktop_point(ctx, fd.pos));
        if let Some(at) = at {
            ctx.data_mut(|d| d.insert_temp(key, at));
        }
        at
    });
    let builder =
        egui::ViewportBuilder::default().with_title(format!("方寸 Draw - {}", tab_name(tab)));
    #[cfg(not(target_arch = "wasm32"))]
    let builder = builder.with_app_id(crate::splash::APP_ID);
    // Off the taskbar: on Windows the panel's window then belongs to the
    // main window, comes to the front with it and stays above it; it
    // stayed behind the programs used in between and could be brought
    // back only through the taskbar, one panel at a time (#6640).
    let mut builder = builder
        .with_inner_size(fd.size.max(OWN_WINDOW_MIN))
        .with_min_inner_size(OWN_WINDOW_MIN)
        .with_taskbar(false);
    if let Some(at) = at {
        builder = builder.with_position(at);
    }
    let id = egui::ViewportId::from_hash_of(("docker_window", tab.key()));
    ctx.show_viewport_immediate(id, builder, |ui, _| {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.data_mut(|d| d.remove::<egui::Pos2>(key));
            app.close_docker(tab);
            return;
        }
        let outer = ctx.input(|i| i.viewport().outer_rect);
        let inner = ctx.input(|i| i.viewport().inner_rect);
        if let Some(fd) = app.floating_dockers.iter_mut().find(|f| f.tab == tab) {
            if let Some(r) = outer.filter(|r| r.is_finite()) {
                fd.desktop = Some(r.min);
            }
            if let Some(r) = inner.filter(|r| r.is_finite()) {
                if r.width() >= OWN_WINDOW_MIN.x && r.height() >= OWN_WINDOW_MIN.y {
                    fd.size = r.size();
                }
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Tokens::field()))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                docker_title(app, ui, tab, DockerPlace::Floating);
                let content = ui.available_rect_before_wrap();
                let inner = content.shrink2(egui::vec2(8.0, 6.0));
                let mut page = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                page.set_clip_rect(content.intersect(ui.clip_rect()));
                ui.advance_cursor_after_rect(content);
                docker_page(app, &mut page, tab);
            });
    });
}

pub(crate) type TabIcon = fn(&egui::Painter, egui::Rect);

/// A docker's name: its title, or the name the program of an external
/// panel gave it.
pub(crate) fn tab_name(tab: DockerTab) -> String {
    if tab == DockerTab::External {
        return crate::external_panel::title();
    }
    tr(tab.key())
}

/// A docker tab's height: the close slot, the picture (`icon_h`) and the
/// name running downwards (`name_w` long), or no name when `compact`.
fn tab_height(icon_h: f32, name_w: f32, compact: bool) -> f32 {
    if compact {
        CLOSE_SLOT + 14.0 + icon_h
    } else {
        CLOSE_SLOT + 14.0 + icon_h + name_w
    }
}

/// Whether a column's tabs show their pictures alone (the name stays in
/// the tip, and on the tab in front, #4121): only when Options > Customization > Appearance asks for it
/// (`chosen`) and every tab has a picture. Otherwise each tab shows its
/// picture and its name, however short the column: a column too short
/// for its tabs slides (#950, #2902).
fn icons_only(tabs: &[DockerTab], chosen: bool) -> bool {
    chosen && tabs.iter().all(|t| tab_icon(*t).is_some())
}

/// The small picture above a docker tab's name.
pub(crate) fn tab_icon(tab: DockerTab) -> Option<TabIcon> {
    match tab {
        DockerTab::SelectSame => Some(|p, r| {
            crate::ui::menu_glyphs::draw(
                p,
                r,
                crate::ui::menu_glyphs::Glyph::SelectAll,
                Tokens::icon(),
            );
        }),
        DockerTab::Hints => Some(|p, r| {
            // A pointer with a question mark.
            let s = egui::Stroke::new(1.2, Tokens::icon());
            let o = r.min + egui::vec2(2.0, 1.0);
            let pts = vec![
                o,
                o + egui::vec2(0.0, 11.0),
                o + egui::vec2(3.0, 8.0),
                o + egui::vec2(5.5, 13.0),
                o + egui::vec2(7.0, 12.2),
                o + egui::vec2(4.6, 7.4),
                o + egui::vec2(8.5, 7.4),
            ];
            p.add(egui::epaint::PathShape::convex_polygon(
                pts,
                Tokens::icon(),
                s,
            ));
            p.text(
                r.min + egui::vec2(12.5, 3.5),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(10.0),
                Tokens::icon(),
            );
        }),
        DockerTab::Properties => Some(|p, r| {
            // A pen over a ruled sheet.
            let s = egui::Stroke::new(1.2, Tokens::icon());
            let c = r.center();
            p.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(5.0, -5.0)], s);
            p.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(-3.0, 5.0)], s);
            p.line_segment([c + egui::vec2(3.0, -7.0), c + egui::vec2(7.0, -3.0)], s);
            for y in [2.0, 5.0] {
                p.line_segment([c + egui::vec2(1.0, y), c + egui::vec2(7.0, y)], s);
            }
        }),
        DockerTab::Objects => Some(|p, r| {
            // Three stacked sheets.
            let c = r.center();
            for (k, dy) in [(0u8, 4.0f32), (1, 0.0), (2, -4.0)] {
                let pts = vec![
                    c + egui::vec2(-7.0, dy),
                    c + egui::vec2(0.0, dy - 3.5),
                    c + egui::vec2(7.0, dy),
                    c + egui::vec2(0.0, dy + 3.5),
                ];
                let fill = if k == 2 {
                    Tokens::icon()
                } else {
                    crate::theme::Tokens::field()
                };
                p.add(egui::epaint::PathShape::convex_polygon(
                    pts,
                    fill,
                    egui::Stroke::new(1.0, Tokens::icon()),
                ));
            }
        }),
        // Every other panel has its picture too, so a tab is known at a
        // glance (#2708): the one its menu row or its tool shows where
        // there is one, else a small drawing of its own.
        DockerTab::Transformations => {
            Some(|p, r| tool_pic(p, r, crate::tools::Tool::FreeTransform))
        }
        DockerTab::Undo => Some(|p, r| action_pic(p, r, crate::ui::icons::Action::Undo)),
        DockerTab::AlignDistribute => Some(|p, r| glyph_pic(p, r, Glyph::AlignLeft)),
        DockerTab::Shaping => Some(|p, r| {
            // Two overlapping rings, the overlap filled.
            let c = r.center();
            let s = egui::Stroke::new(1.2, Tokens::icon());
            p.circle_filled(c, 2.2, Tokens::icon());
            p.circle_stroke(c + egui::vec2(-2.5, 0.0), 4.5, s);
            p.circle_stroke(c + egui::vec2(2.5, 0.0), 4.5, s);
        }),
        DockerTab::StepAndRepeat => Some(|p, r| glyph_pic(p, r, Glyph::StepRepeat)),
        DockerTab::Text => Some(|p, r| tool_pic(p, r, crate::tools::Tool::Text)),
        DockerTab::Glyphs => Some(|p, r| letters(p, r, "\u{3a9}", 13.0)),
        DockerTab::Color => Some(|p, r| {
            // Three colour dots.
            let c = r.center();
            for (d, col) in [
                (
                    egui::vec2(0.0, -3.0),
                    egui::Color32::from_rgb(0xD0, 0x2B, 0x2B),
                ),
                (
                    egui::vec2(-3.2, 2.5),
                    egui::Color32::from_rgb(0x1E, 0x9E, 0x3C),
                ),
                (
                    egui::vec2(3.2, 2.5),
                    egui::Color32::from_rgb(0x1F, 0x6F, 0xD0),
                ),
            ] {
                p.circle_filled(c + d, 3.2, col);
            }
        }),
        DockerTab::ColorStyles => Some(|p, r| {
            // A colour swatch with style lines beside it.
            let c = r.center();
            let s = egui::Stroke::new(1.2, Tokens::icon());
            let sw = egui::Rect::from_center_size(c + egui::vec2(-3.5, 0.0), egui::vec2(6.0, 10.0));
            p.rect_filled(sw, 0.0, egui::Color32::from_rgb(0x1F, 0x6F, 0xD0));
            for y in [-4.0, 0.0, 4.0] {
                p.line_segment([c + egui::vec2(1.5, y), c + egui::vec2(7.0, y)], s);
            }
        }),
        DockerTab::ObjectStyles => Some(|p, r| glyph_pic(p, r, Glyph::CopyProperties)),
        DockerTab::FindReplace => Some(|p, r| glyph_pic(p, r, Glyph::Find)),
        DockerTab::Scripts => Some(|p, r| glyph_pic(p, r, Glyph::Script)),
        // A gradient swatch over a plain one (#4508).
        DockerTab::FillGallery => Some(|p, r| {
            let c = r.center();
            let back = egui::Rect::from_center_size(c + egui::vec2(-2.5, -2.5), egui::vec2(10.0, 10.0));
            p.rect_filled(back, 1.0, egui::Color32::from_rgb(0x1F, 0x6F, 0xD0));
            let front = egui::Rect::from_center_size(c + egui::vec2(2.5, 2.5), egui::vec2(10.0, 10.0));
            let mut mesh = egui::Mesh::default();
            let (a, b) = (
                egui::Color32::from_rgb(0xE8, 0xA3, 0x17),
                egui::Color32::from_rgb(0xD0, 0x2B, 0x2B),
            );
            mesh.colored_vertex(front.left_top(), a);
            mesh.colored_vertex(front.right_top(), b);
            mesh.colored_vertex(front.right_bottom(), b);
            mesh.colored_vertex(front.left_bottom(), a);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            p.add(mesh);
            p.rect_stroke(
                front,
                0.0,
                egui::Stroke::new(1.0, egui::Color32::WHITE),
                egui::StrokeKind::Outside,
            );
        }),
        DockerTab::Palettes => Some(|p, r| {
            // Four swatches in a square.
            let c = r.center();
            let cols = [
                egui::Color32::from_rgb(0xD0, 0x2B, 0x2B),
                egui::Color32::from_rgb(0xE8, 0xA3, 0x17),
                egui::Color32::from_rgb(0x1E, 0x9E, 0x3C),
                egui::Color32::from_rgb(0x1F, 0x6F, 0xD0),
            ];
            for (k, col) in cols.into_iter().enumerate() {
                let o = egui::vec2(
                    if k % 2 == 0 { -6.5 } else { 0.5 },
                    if k < 2 { -6.5 } else { 0.5 },
                );
                p.rect_filled(
                    egui::Rect::from_min_size(c + o, egui::vec2(6.0, 6.0)),
                    0.0,
                    col,
                );
            }
        }),
        DockerTab::Lens => Some(|p, r| glyph_pic(p, r, Glyph::Lens)),
        DockerTab::Blend => Some(|p, r| glyph_pic(p, r, Glyph::Blend)),
        DockerTab::Contour => Some(|p, r| glyph_pic(p, r, Glyph::Contour)),
        DockerTab::Envelope => Some(|p, r| tool_pic(p, r, crate::tools::Tool::Envelope)),
        DockerTab::Extrude => Some(|p, r| glyph_pic(p, r, Glyph::Extrude)),
        // The Extrude picture, reused until the panel gets its own (a new
        // picture waits for the maintainer's choice).
        DockerTab::Shape3d => Some(|p, r| glyph_pic(p, r, Glyph::Extrude)),
        DockerTab::Bevel => Some(|p, r| glyph_pic(p, r, Glyph::Bevel)),
        DockerTab::BrushStrokes => Some(|p, r| glyph_pic(p, r, Glyph::BrushStrokes)),
        DockerTab::BitmapMask => Some(|p, r| tool_pic(p, r, crate::tools::Tool::ColorEyedropper)),
        DockerTab::ObjectData => Some(|p, r| glyph_pic(p, r, Glyph::DocProperties)),
        DockerTab::Links => Some(|p, r| {
            // Two chain links.
            let c = r.center();
            let s = egui::Stroke::new(1.3, Tokens::icon());
            for d in [egui::vec2(-2.8, 2.8), egui::vec2(2.8, -2.8)] {
                let m = c + d;
                let pts: Vec<egui::Pos2> = (0..=16)
                    .map(|k| {
                        let a = k as f32 / 16.0 * std::f32::consts::TAU;
                        let (x, y) = (a.cos() * 5.0, a.sin() * 2.6);
                        // Turned an eighth of a turn.
                        let h = std::f32::consts::FRAC_1_SQRT_2;
                        m + egui::vec2((x + y) * h, (y - x) * h)
                    })
                    .collect();
                p.add(egui::Shape::line(pts, s));
            }
        }),
        DockerTab::Symbols => Some(|p, r| glyph_pic(p, r, Glyph::Symbol)),
        DockerTab::Pages => Some(|p, r| glyph_pic(p, r, Glyph::PageSize)),
        // The Page Background picture, reused until the panel gets its
        // own (a new picture waits for the maintainer's choice).
        DockerTab::FrameGenerator => Some(|p, r| glyph_pic(p, r, Glyph::PageBackground)),
        // The Perspective picture: the design laid on a surface.
        DockerTab::Mockup => Some(|p, r| glyph_pic(p, r, Glyph::Perspective)),
        DockerTab::Guidelines => {
            Some(|p, r| action_pic(p, r, crate::ui::icons::Action::ShowGuidelines))
        }
        DockerTab::Grid => Some(|p, r| action_pic(p, r, crate::ui::icons::Action::ShowGrid)),
        DockerTab::Fonts => Some(|p, r| glyph_pic(p, r, Glyph::FontManager)),
        DockerTab::FontSampler => Some(|p, r| letters(p, r, "Aa", 11.0)),
        DockerTab::Corners => Some(|p, r| {
            // A corner rounded off.
            let c = r.center();
            let s = egui::Stroke::new(1.4, Tokens::icon());
            let mut pts = vec![c + egui::vec2(-6.0, 7.0), c + egui::vec2(-6.0, 0.0)];
            for k in 0..=8 {
                let a = std::f32::consts::PI + k as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                pts.push(c + egui::vec2(0.0, 0.0) + egui::vec2(a.cos() * 6.0, a.sin() * 6.0));
            }
            pts.push(c + egui::vec2(7.0, -6.0));
            p.add(egui::Shape::line(pts, s));
        }),
        DockerTab::JoinCurves => Some(|p, r| glyph_pic(p, r, Glyph::JoinCurves)),
        DockerTab::FitToPath => Some(|p, r| {
            // Letters standing on an arc.
            let c = r.center();
            let s = egui::Stroke::new(1.2, Tokens::icon());
            let pts: Vec<egui::Pos2> = (0..=12)
                .map(|k| {
                    let a = std::f32::consts::PI * (1.15 + 0.7 * k as f32 / 12.0);
                    c + egui::vec2(0.0, 9.0) + egui::vec2(a.cos() * 9.0, a.sin() * 9.0)
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
            p.text(
                c + egui::vec2(0.0, -2.5),
                egui::Align2::CENTER_CENTER,
                "T",
                egui::FontId::proportional(10.0),
                Tokens::icon(),
            );
        }),
        DockerTab::Coordinates => {
            Some(|p, r| action_pic(p, r, crate::ui::icons::Action::ShowRulers))
        }
        DockerTab::VectorMosaic | DockerTab::PictureMosaic | DockerTab::SymbolScatter => {
            Some(|p, r| glyph_pic(p, r, Glyph::Mosaic))
        }
        // A wavy path with small diamonds bent along it (#4586).
        DockerTab::PathPattern => Some(|p, r| {
            let c = r.center();
            let s = egui::Stroke::new(1.1, Tokens::icon());
            let wave = |x: f32| c + egui::vec2(x, -3.0 * (x / 7.5 * std::f32::consts::PI).sin());
            let pts: Vec<egui::Pos2> = (0..=16).map(|i| wave(-7.5 + 15.0 * i as f32 / 16.0)).collect();
            p.add(egui::Shape::line(pts, s));
            for x in [-5.0f32, 0.0, 5.0] {
                let q = wave(x);
                p.add(egui::Shape::convex_polygon(
                    vec![
                        q + egui::vec2(0.0, -2.6),
                        q + egui::vec2(2.0, 0.0),
                        q + egui::vec2(0.0, 2.6),
                        q + egui::vec2(-2.0, 0.0),
                    ],
                    Tokens::icon(),
                    egui::Stroke::NONE,
                ));
            }
        }),
        // Five colour stripes side by side: a generated palette (#4564).
        DockerTab::PaletteGenerator => Some(|p, r| {
            let c = r.center();
            let cols = [
                egui::Color32::from_rgb(0x26, 0x46, 0x53),
                egui::Color32::from_rgb(0x2A, 0x9D, 0x8F),
                egui::Color32::from_rgb(0xE9, 0xC4, 0x6A),
                egui::Color32::from_rgb(0xF4, 0xA2, 0x61),
                egui::Color32::from_rgb(0xE7, 0x6F, 0x51),
            ];
            for (k, col) in cols.into_iter().enumerate() {
                let x = c.x - 7.5 + 3.0 * k as f32;
                p.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(x, c.y - 7.0), egui::vec2(3.0, 14.0)),
                    0.0,
                    col,
                );
            }
        }),
        // The Graph Paper tool's picture, reused until the panel gets its
        // own (a new picture waits for the maintainer's choice).
        DockerTab::ShapeGenerator => {
            Some(|p, r| tool_pic(p, r, crate::tools::Tool::GraphPaper))
        }
        // Two axes with a wave across them: graphs of formulas.
        DockerTab::MathShapes => Some(|p, r| {
            let c = r.center();
            let s = egui::Stroke::new(1.1, Tokens::icon());
            p.line_segment([c + egui::vec2(-7.5, 3.0), c + egui::vec2(7.5, 3.0)], s);
            p.line_segment([c + egui::vec2(-4.0, 7.5), c + egui::vec2(-4.0, -7.5)], s);
            let pts: Vec<egui::Pos2> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let x = -7.0 + 14.0 * t;
                    c + egui::vec2(x, -1.5 - 4.0 * (t * std::f32::consts::TAU).sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.5, Tokens::ACCENT)));
        }),
        DockerTab::Shelf => Some(|p, r| {
            // An open tray holding a sheet.
            let c = r.center();
            let s = egui::Stroke::new(1.3, Tokens::icon());
            p.add(egui::Shape::line(
                vec![
                    c + egui::vec2(-7.0, -1.0),
                    c + egui::vec2(-7.0, 6.0),
                    c + egui::vec2(7.0, 6.0),
                    c + egui::vec2(7.0, -1.0),
                ],
                s,
            ));
            p.rect_stroke(
                egui::Rect::from_min_max(c + egui::vec2(-3.5, -6.0), c + egui::vec2(3.5, 3.0)),
                0.0,
                s,
                egui::StrokeKind::Middle,
            );
        }),
        DockerTab::Export | DockerTab::QuickExport => {
            Some(|p, r| action_pic(p, r, crate::ui::icons::Action::Export))
        }
        DockerTab::Comments => Some(|p, r| tool_pic(p, r, crate::tools::Tool::Callout)),
        DockerTab::AiGenerate => Some(|p, r| glyph_pic(p, r, Glyph::Ai)),
        DockerTab::Effects => Some(|p, r| letters(p, r, "fx", 12.0)),
        DockerTab::Macros => Some(|p, r| glyph_pic(p, r, Glyph::Record)),
        DockerTab::PrintMerge => Some(|p, r| action_pic(p, r, crate::ui::icons::Action::Print)),
        DockerTab::TraceCut => Some(|p, r| glyph_pic(p, r, Glyph::TraceCut)),
        DockerTab::PixelLayers
        | DockerTab::PixelSelection
        | DockerTab::PixelRetouch
        | DockerTab::PixelDistort
        | DockerTab::PixelEffects
        | DockerTab::PixelImage
        | DockerTab::PixelHistogram
        | DockerTab::PixelHints
        | DockerTab::PixelNavigator
        | DockerTab::PixelHistory
        | DockerTab::PixelChannels
        | DockerTab::PixelColor
        | DockerTab::PixelInfo => crate::ui::pixel_mode::docker_icon(tab),
        DockerTab::External => None,
        DockerTab::Assistant => Some(|p, r| glyph_pic(p, r, Glyph::Ai)),
    }
}

use crate::ui::menu_glyphs::Glyph;

/// A tab picture from the menus' glyphs, in the icon colour.
fn glyph_pic(p: &egui::Painter, r: egui::Rect, g: Glyph) {
    crate::ui::menu_glyphs::draw(p, r, g, Tokens::icon());
}

/// A tab picture from a tool's icon.
fn tool_pic(p: &egui::Painter, r: egui::Rect, tool: crate::tools::Tool) {
    crate::ui::icons::draw(p, r, tool, Tokens::icon());
}

/// A tab picture from a command's icon.
fn action_pic(p: &egui::Painter, r: egui::Rect, a: crate::ui::icons::Action) {
    crate::ui::icons::draw_action(p, r, a, Tokens::icon());
}

/// A tab picture of a few letters.
fn letters(p: &egui::Painter, r: egui::Rect, text: &str, size: f32) {
    p.text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(size),
        Tokens::icon(),
    );
}

/// How tall the bar between two stacked dockers is, which drags to share
/// the column's height between them (#2312).
pub const DIVIDER_H: f32 = 6.0;

/// Where the docker part of each column lay last frame (under its tab
/// strip's title row), for the drop that stacks a dragged docker under
/// the one in front (#2312).
#[derive(Clone)]
struct ColumnBody {
    frame: u64,
    rect: egui::Rect,
}

fn body_id(place: DockerPlace) -> egui::Id {
    egui::Id::new(("docker_column_body", place as u8))
}

/// A click on the tab of `tab` in the strip of the column at `place`.
/// A docker in sight (in front, or in the lower part of a split column)
/// closes the column, the split kept for when it opens again; the lower
/// docker of a closed split column opens it as it was; another docker
/// comes to the front, the lower one staying under it (#3524). Show
/// Below in the tab's menu, or the lower docker's own button, takes the
/// lower docker out of the split.
pub(crate) fn click_tab(app: &mut App, place: DockerPlace, tab: DockerTab) {
    let (_, front, shown) = app.docker_column(place);
    let below = app.docker_below(place) == Some(tab);
    if shown && (front == tab || below) {
        app.set_docker_column(place, false, None);
    } else if app.docker_in_lower(place, tab) {
        // Another docker of the lower group comes into sight there, the
        // upper docker staying (#4372).
        app.show_lower_docker(place, tab);
    } else if below {
        app.set_docker_column(place, true, None);
    } else if !app.open_beside_locked(tab, place) {
        // A locked front docker stays; the clicked one goes under it
        // (#3953).
        app.set_docker_column(place, true, Some(tab));
    }
}

/// A column's tabs in the order its strip shows them: the dockers of the
/// lower group of a split column last, at the bottom of the strip as
/// their docker is at the bottom of the column (#3524, #4372).
pub(crate) fn strip_order(tabs: &[DockerTab], lower: &[DockerTab]) -> Vec<DockerTab> {
    let mut v: Vec<DockerTab> = tabs.iter().copied().filter(|t| !lower.contains(t)).collect();
    v.extend(lower.iter().copied().filter(|b| tabs.contains(b)));
    v
}

/// The upper and lower docker's rectangles in a column's docker part
/// `full`, the upper one taking `split` of the height, with the divider
/// between them.
pub fn stack_rects(full: egui::Rect, split: f32) -> (egui::Rect, egui::Rect, egui::Rect) {
    let split = crate::app::DockerStack::clamp_split(split);
    let room = (full.height() - DIVIDER_H).max(0.0);
    let y = full.top() + (room * split).round();
    let upper = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), y));
    let divider = egui::Rect::from_min_max(
        egui::pos2(full.left(), y),
        egui::pos2(full.right(), y + DIVIDER_H),
    );
    let lower = egui::Rect::from_min_max(egui::pos2(full.left(), y + DIVIDER_H), full.max);
    (upper, divider, lower)
}

/// The docker column at `place`: the title bar of the docker in front,
/// then its page in the width the column has. With a docker stacked
/// under it, the two share the column's height, a bar between them that
/// drags to change their shares (#2312).
pub fn dockers(app: &mut App, ui: &mut Ui, place: DockerPlace) {
    let full = ui.max_rect();
    let nr = ui.ctx().cumulative_frame_nr();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            body_id(place),
            ColumnBody {
                frame: nr,
                rect: full,
            },
        )
    });
    let (_, front, _) = app.docker_column(place);
    let stacked = app
        .docker_below(place)
        .filter(|_| !crate::ui::phone::phone());
    let (Some(below), Some(i)) = (stacked, place.column_index()) else {
        docker_part(app, ui, front, place);
        return;
    };
    let (upper, divider, lower) = stack_rects(full, app.docker_stacks[i].split);
    ui.ctx()
        .data_mut(|d| d.insert_temp(lower_top_id(place), (nr, lower.top())));
    let mut up = ui.new_child(egui::UiBuilder::new().max_rect(upper));
    up.set_clip_rect(upper.intersect(ui.clip_rect()));
    docker_part(app, &mut up, front, place);
    let resp = ui
        .interact(
            divider,
            egui::Id::new(("docker_stack_divider", place as u8)),
            egui::Sense::drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .rich_tip(tr("docker.stack_divider"));
    let line = if resp.hovered() || resp.dragged() {
        Tokens::text_dim()
    } else {
        crate::theme::Tokens::window_border()
    };
    ui.painter()
        .rect_filled(divider, 0.0, crate::theme::Tokens::tab_strip());
    ui.painter().hline(
        divider.x_range(),
        divider.center().y,
        egui::Stroke::new(1.0, line),
    );
    if resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            let room = (full.height() - DIVIDER_H).max(1.0);
            let split = (p.y - DIVIDER_H / 2.0 - full.top()) / room;
            app.docker_stacks[i].split = crate::app::DockerStack::clamp_split(split);
        }
    }
    let mut low = ui.new_child(egui::UiBuilder::new().max_rect(lower));
    low.set_clip_rect(lower.intersect(ui.clip_rect()));
    docker_part(app, &mut low, below, place);
    ui.advance_cursor_after_rect(full);
}

/// One docker of a column in the room `ui` gives it: its title bar, then
/// its page.
fn docker_part(app: &mut App, ui: &mut Ui, front: DockerTab, place: DockerPlace) {
    let full = ui.max_rect();
    docker_title(app, ui, front, place);
    let content = egui::Rect::from_min_max(egui::pos2(full.left(), full.top() + TITLE_H), full.max);
    ui.painter()
        .rect_filled(content, 0.0, crate::theme::Tokens::field());
    // The docker keeps the width it was given (its default or the one the
    // user dragged it to): the page lies in a child that never widens the
    // panel, clipped to the docker, so no section can push it wider.
    let inner = content.shrink2(egui::vec2(8.0, 6.0));
    let mut page = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    page.set_clip_rect(content.intersect(ui.clip_rect()));
    ui.advance_cursor_after_rect(content);
    // Another program's window covers the whole page (external_panel.rs).
    if front == DockerTab::External {
        let clipped = content.intersect(ui.clip_rect());
        crate::external_panel::page(ui, clipped);
        return;
    }
    // The Welcome Screen is no drawing: the dockers that work on one say
    // so instead of showing the hidden drawing's selection (#482); Hints
    // still helps, and so does the Fangcun Assistant panel, which shows
    // what it would work on.
    if !app.drawing_shown() && front != DockerTab::Hints && front != DockerTab::Assistant {
        page.label(
            egui::RichText::new(crate::i18n::tr("docker.no_drawing"))
                .color(crate::theme::Tokens::text_dim()),
        );
    } else {
        docker_page(app, &mut page, front);
    }
    // How wide the page's widgets came out, for the tests that check
    // that every section keeps to the docker.
    #[cfg(test)]
    {
        let need = page.min_rect().width() - inner.width();
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("docker_overflow"), need));
    }
}

/// A docker's title bar: its name, then collapse (a column's) and close in
/// grey at the right. Dragging it moves the docker; a right click lists
/// its places.
fn docker_title(app: &mut App, ui: &mut Ui, tab: DockerTab, place: DockerPlace) {
    let full = ui.max_rect();
    let (bar, resp) = ui.allocate_exact_size(
        egui::vec2(full.width(), TITLE_H),
        egui::Sense::click_and_drag(),
    );
    let desc = if place == DockerPlace::Floating {
        "docker.title_floating_desc"
    } else {
        "docker.title_desc"
    };
    let resp = resp.rich_tip(format!("{}\n{}", tab_name(tab), tr(desc)));
    ui.painter()
        .rect_filled(bar, 0.0, crate::theme::Tokens::tab_strip());
    ui.painter().text(
        egui::pos2(bar.left() + 7.0, bar.center().y),
        egui::Align2::LEFT_CENTER,
        tab_name(tab),
        egui::FontId::proportional(12.0),
        Tokens::text(),
    );
    // A panel in a window of its own moves with that window, by the
    // system's title bar; dragging docks only within the main window.
    if resp.drag_started_by(egui::PointerButton::Primary)
        && ui.ctx().viewport_id() == egui::ViewportId::ROOT
    {
        let grab = resp
            .interact_pointer_pos()
            .map(|p| p - bar.min)
            .unwrap_or(egui::vec2(12.0, 12.0));
        app.docker_drag = Some(DockerDrag {
            tab,
            grab: egui::vec2(grab.x.clamp(0.0, 300.0), grab.y.clamp(0.0, TITLE_H)),
            last: None,
        });
    }
    // A floating panel, in the main window or in a window of its own,
    // docks back where it was with a double click on its title or with
    // Dock Back, first in its title's menu (#3950, #4247).
    if place == DockerPlace::Floating && resp.double_clicked_by(egui::PointerButton::Primary) {
        app.docker_drag = None;
        app.dock_back(tab);
    }
    crate::ui::context_menus::filter_popup(
        egui::Popup::context_menu(&resp)
            .id(egui::Id::new(("docker_title_menu", tab.key())))
            .style(crate::ui::menus::menu_popup_style),
        &app.settings.context_menus,
        "docker_title",
    )
    .show(|ui| {
        let _scope =
            crate::ui::context_menus::Scope::new(&app.settings.context_menus, "docker_title");
        crate::ui::menus::body(ui, |ui| {
            docker_context_menu(app, ui, tab);
        })
    });
    let grey = crate::theme::Tokens::text_dim();
    // Close, at the right end.
    let close = egui::Rect::from_center_size(
        egui::pos2(bar.right() - 12.0, bar.center().y),
        egui::vec2(20.0, 20.0),
    );
    let resp = ui
        .interact(
            close,
            egui::Id::new(("docker_close", tab.key())),
            egui::Sense::click(),
        )
        .rich_tip(tr("docker.close_docker"));
    let col = if resp.hovered() { Tokens::text() } else { grey };
    let c = close.center();
    let s = egui::Stroke::new(1.5, col);
    ui.painter()
        .line_segment([c + egui::vec2(-4.5, -4.5), c + egui::vec2(4.5, 4.5)], s);
    ui.painter()
        .line_segment([c + egui::vec2(4.5, -4.5), c + egui::vec2(-4.5, 4.5)], s);
    if resp.clicked() {
        app.close_docker(tab);
    }
    if place == DockerPlace::Floating {
        return;
    }
    // Collapse: two small triangles pointing at the window edge the
    // column folds toward (left for a column at the left).
    let fold = egui::Rect::from_center_size(
        egui::pos2(bar.right() - 36.0, bar.center().y),
        egui::vec2(20.0, 20.0),
    );
    // The lower docker of a stacked column folds back into its tab alone.
    let lower = app.docker_below(place) == Some(tab);
    let resp = ui
        .interact(
            fold,
            if lower {
                egui::Id::new(("docker_fold_lower", place as u8))
            } else {
                egui::Id::new(("docker_fold", place as u8))
            },
            egui::Sense::click(),
        )
        .rich_tip(tr(if lower {
            "docker.unstack"
        } else {
            "docker.collapse"
        }));
    let col = if resp.hovered() { Tokens::text() } else { grey };
    for points in fold_arrows(fold, strip_at_left(place)) {
        ui.painter().add(egui::epaint::PathShape::convex_polygon(
            points.to_vec(),
            col,
            egui::Stroke::NONE,
        ));
    }
    if resp.clicked() {
        if lower {
            app.unstack_docker(place);
        } else {
            app.set_docker_column(place, false, None);
        }
    }
}

/// The page of the docker `tab`: its own layout under the title bar.
fn docker_page(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    // Keep the history position and controls above the scrolling list.
    if tab == DockerTab::Undo {
        undo_docker(app, ui);
        return;
    }
    // Hints scrolls its page above its own navigation bar.
    if tab == DockerTab::Hints {
        crate::ui::hints::hints_docker(app, ui);
        return;
    }
    // AI Generate keeps Generate at the bottom, under its own scroll.
    if tab == DockerTab::AiGenerate {
        crate::ui::ai_generate_docker::ai_generate(app, ui);
        return;
    }
    // Objects keeps its New Layer and Delete bar under the tree.
    if tab == DockerTab::Objects {
        crate::ui::objects_docker::objects_docker(app, ui);
        return;
    }
    docker_scroll(ui, ("docker_scroll", tab.key()), |ui| {
        // The page is as wide as the panel: sizes taken from the room
        // left (previews, fields) fit it, rather than the widest row
        // widening the page past the panel's edge (#4323).
        ui.set_max_width(ui.available_width());
        crate::ui::docker_form::begin_page(ui);
        docker_page_body(app, ui, tab);
        crate::ui::docker_form::end_page(ui);
    });
}

/// A docker page's scroll area. The bar floats over the page, as
/// everywhere else, but the page leaves it a strip of its own: the
/// right-hand ends of the rows (the font list's arrow, the spin buttons)
/// stay clear of it (#5995).
fn docker_scroll(ui: &mut Ui, salt: impl egui::AsIdSalt, page: impl FnOnce(&mut Ui)) {
    let scroll = ui.spacing().scroll;
    ui.spacing_mut().scroll.floating_allocated_width = docker_bar_room(&scroll);
    egui::ScrollArea::vertical().id_salt(salt).show(ui, |ui| {
        // Scroll areas inside the page keep the usual style.
        ui.spacing_mut().scroll = scroll;
        page(ui);
    });
    ui.spacing_mut().scroll = scroll;
}

/// The strip a docker page leaves on its right for the scroll bar that
/// floats there: the bar at its widest.
fn docker_bar_room(scroll: &egui::style::ScrollStyle) -> f32 {
    if scroll.floating {
        scroll
            .floating_allocated_width
            .max(scroll.bar_width + scroll.bar_outer_margin)
    } else {
        scroll.floating_allocated_width
    }
}

/// The page of `tab` inside its scroll area.
fn docker_page_body(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    match tab {
        DockerTab::Properties => {
            // The editors it shares with other panels look at the
            // layout while it draws (the classic one: right-aligned
            // labels, the colour picker laid open).
            classic::set_active(ui.ctx(), app.settings.properties_classic);
            properties(app, ui);
            classic::set_active(ui.ctx(), false);
        }
        DockerTab::Hints | DockerTab::Objects | DockerTab::Undo => {}
        DockerTab::Transformations => crate::ui::transform_docker::transformations(app, ui),
        DockerTab::Assistant => crate::ui::assistant_docker::assistant(app, ui),
        other => crate::ui::dockers2::show(app, ui, other),
    }
}

fn color_row(ui: &mut Ui, label: &str, c: &mut Color) -> bool {
    color_row_mixed(ui, label, c, false)
}

/// [`color_row`] for objects whose colours differ when `mixed`: no colour
/// is shown, and the one picked goes to all of them.
fn color_row_mixed(ui: &mut Ui, label: &str, c: &mut Color, mixed: bool) -> bool {
    ui.horizontal(|ui| {
        // The label in the sections' label column, as the other rows.
        let before = ui.cursor().min.x;
        ui.label(egui::RichText::new(label).color(Tokens::text_dim()));
        let used = ui.cursor().min.x - before;
        if used < PROP_LABEL_W {
            ui.add_space(PROP_LABEL_W - used);
        }
        // The picker opens beside the swatch and keeps the colour's
        // model.
        let before = ui.cursor().min;
        let ch = crate::ui::color_picker::color_button(ui, c);
        let swatch = egui::Rect::from_min_size(before, egui::vec2(40.0, 18.0));
        if mixed {
            crate::ui::field::mixed_swatch(ui, swatch);
            crate::ui::field::mixed_note(ui);
        } else {
            ui.label(
                egui::RichText::new(crate::app::color_description(*c))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        ch
    })
    .inner
}

/// Give the selection these further fills and outlines (one undo step).
fn set_extra_paint(
    app: &mut App,
    fills: Vec<Fill>,
    strokes: Vec<tracedraw_core::Stroke>,
    looks: Option<Vec<FillLook>>,
) {
    let shapes = app.selection.clone();
    app.run(Command::SetExtraPaint {
        shapes,
        fills,
        strokes,
        looks,
    });
}

/// Grow, Move and Blur under a further fill: its look of its own (see
/// [`FillLook`]). Whether a field changed.
fn fill_look_row(app: &App, ui: &mut Ui, look: &mut FillLook) -> bool {
    let units = app.units;
    let mut changed = false;
    let mut field = |ui: &mut Ui, v: &mut f64, lo: f64, key: &str| {
        let mut x = units.from_mm(*v);
        let r = ui
            .add(
                crate::ui::field::NumField::new(&mut x)
                    .speed(0.1)
                    .max_decimals(2)
                    .range(units.from_mm(lo)..=units.from_mm(500.0))
                    .suffix(format!(" {}", units.short())),
            )
            .rich_tip(crate::ui::tips::keyed(key));
        if r.changed() {
            *v = units.to_mm(x).clamp(lo, 500.0);
            changed = true;
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("docker.fill_grow"));
        field(ui, &mut look.grow, -500.0, "docker.fill_grow");
        ui.label(tr("docker.fill_move"));
        field(ui, &mut look.move_x, -500.0, "docker.fill_move_x");
        field(ui, &mut look.move_y, -500.0, "docker.fill_move_y");
        ui.label(tr("docker.fill_blur"));
        field(ui, &mut look.blur, 0.0, "docker.fill_blur");
    });
    changed
}

/// The further fills of the selection (the first object's): each with
/// its editor and a cross; Add Fill puts a copy of the fill on top. It
/// shows only while the object has a fill (`has_fill`): the first fill
/// comes from the kinds above it, not from this button (#487).
/// The object's opacity beside its fill and its outline colour (#1818):
/// one slider, 100 % solid, for the whole object, fill and outline
/// together (an object has one transparency, so the two cannot differ).
/// It is the Transparency section's uniform transparency the other way
/// round, and a change makes it uniform for the whole object. With
/// another kind of transparency (a fountain, a pattern, a texture), or
/// kinds that differ across the selection, it is shown off: the
/// Transparency section changes those. `salt` keeps the two apart.
fn object_opacity_row(app: &mut App, ui: &mut Ui, salt: &str) {
    use crate::mixed::TransparencyField as F;
    let (mut set, current, mixed, has_selection) = crate::ui::toolbar::transparency_state(app);
    let plain = matches!(current, Some(0) | Some(1));
    let mut opacity = if current == Some(1) {
        100.0 - set.amount
    } else {
        100.0
    };
    let amount_mixed = current == Some(1) && mixed.contains(&F::Amount);
    ui.add_space(4.0);
    // One tip over the slider, its box and the box's arrows.
    let tip = crate::ui::tips::keyed("docker.object_opacity");
    let resp = ui
        .push_id(("object_opacity", salt), |ui| {
            crate::ui::tips::tip_over(ui, tip, |ui| {
                ui.add_enabled(
                    has_selection && plain,
                    crate::ui::Slider::new(&mut opacity, 0.0..=100.0)
                        .text(tr("docker.object_opacity"))
                        .suffix(" %")
                        .mixed(amount_mixed),
                )
            })
        })
        .inner;
    if resp.changed() {
        set.amount = (100.0 - opacity).clamp(0.0, 100.0);
        // The whole object: fill and outline.
        set.target = 2;
        app.patch_transparency(&set, &[F::Amount, F::Target]);
    }
}

/// The chosen mesh nodes' own transparency (#2789, #2154), apart from
/// the whole object's: shown while mesh nodes are chosen.
fn mesh_node_transparency_row(app: &mut App, ui: &mut Ui) {
    let Some((id, i)) = app.selected_mesh_node() else {
        return;
    };
    let alpha = match app.doc().find_shape(id).map(|s| &s.fill) {
        Some(Fill::Mesh(m)) => m.nodes.get(i).map_or(1.0, |n| n.alpha),
        _ => return,
    };
    let mut transparency = ((1.0 - alpha) * 100.0).round() as i32;
    ui.horizontal(|ui| {
        ui.label(tr("toolbar.mesh_node_transparency"));
        if ui
            .add(crate::ui::Slider::new(&mut transparency, 0..=100).suffix(" %"))
            .rich_tip(crate::ui::tips::keyed("toolbar.mesh_node_transparency"))
            .changed()
        {
            app.set_mesh_node_alpha(1.0 - transparency as f32 / 100.0);
        }
    });
}

/// Fill winding (#1211, #1919): on, the selected curves fill with the
/// nonzero rule, so where their contours overlap turning the same way the
/// fill stays (traced lettering made of overlapping parts); off, with the
/// even-odd rule, where an overlap is a hole. Shown for curves and
/// polygons (other shapes have no overlapping contours; text always
/// fills nonzero); a selection that differs shows the box mixed.
fn fill_winding_row(app: &mut App, ui: &mut Ui) {
    use tracedraw_core::shaping::FillRule;
    // The shared selection (no copy of the selected objects each frame,
    // #4521).
    let ids: Vec<(tracedraw_core::ShapeId, FillRule)> = app
        .selected_rc()
        .iter()
        // Curves and polygons: the outlines whose contours can overlap.
        .filter(|s| matches!(s.kind, ShapeKind::Path { .. } | ShapeKind::Polygon { .. }))
        .map(|s| (s.id, s.fill_rule))
        .collect();
    if ids.is_empty() {
        return;
    }
    let nonzero = ids.iter().filter(|(_, r)| *r == FillRule::NonZero).count();
    let mut on = nonzero == ids.len();
    let mixed = nonzero > 0 && nonzero < ids.len();
    let resp = ui
        .add(egui::Checkbox::new(&mut on, tr("docker.fill_winding")).indeterminate(mixed))
        .rich_tip(crate::ui::tips::keyed("docker.fill_winding"));
    if resp.changed() {
        app.run(Command::SetFillRule {
            shapes: ids.into_iter().map(|(id, _)| id).collect(),
            rule: if on {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            },
        });
    }
}

/// Whether the painted objects overprint their fill (`fill`) or their
/// outline: `Some(true)` all of them, `Some(false)` none, `None` mixed or
/// nothing selected.
pub fn overprint_state(app: &App, fill: bool) -> Option<bool> {
    app.selection_overprint(fill)
}

/// The Overprint fill or Overprint outline checkbox of the docker (#1200),
/// as the Edit Fill and Outline Pen dialogs have it.
fn overprint_row(app: &mut App, ui: &mut Ui, fill: bool) {
    if app.selection.is_empty() {
        return;
    }
    let state = overprint_state(app, fill);
    let mut on = state.unwrap_or(false);
    let key = if fill {
        "edit_fill.overprint"
    } else {
        "outline_pen.overprint"
    };
    if ui
        .add(egui::Checkbox::new(&mut on, tr(key)).indeterminate(state.is_none()))
        .rich_tip(crate::ui::tips::pair(key, "docker.overprint_tip"))
        .changed()
    {
        app.set_overprint(fill, on);
    }
}

/// The two arrows beside a further fill or outline (`i` of `count`): the
/// first paints it one place earlier (the second fill or outline trades
/// places with the first), the second one place later. `Some((i, true))`
/// for earlier, `Some((i, false))` for later.
fn order_buttons(ui: &mut Ui, i: usize, count: usize) -> Option<(usize, bool)> {
    let mut out = None;
    if ui
        .small_button("\u{2191}")
        .rich_tip(crate::ui::tips::keyed("docker.paint_earlier"))
        .clicked()
    {
        out = Some((i, true));
    }
    if ui
        .add_enabled(i + 1 < count, egui::Button::new("\u{2193}").small())
        .rich_tip(crate::ui::tips::keyed("docker.paint_later"))
        .rich_disabled_tip(crate::ui::tips::keyed("docker.paint_later"))
        .clicked()
    {
        out = Some((i, false));
    }
    out
}

/// Further paint `i` one place earlier (the first trades places with
/// `base`, when there is one) or later, in paint order.
fn paint_order_step<T>(base: Option<&mut T>, extras: &mut [T], i: usize, earlier: bool) {
    match (earlier, i, base) {
        (true, 0, Some(b)) => std::mem::swap(b, &mut extras[0]),
        (true, 0, None) => {}
        (true, _, _) => extras.swap(i - 1, i),
        (false, _, _) if i + 1 < extras.len() => extras.swap(i, i + 1),
        (false, _, _) => {}
    }
}

fn extra_fills(app: &mut App, ui: &mut Ui, first: &tracedraw_core::Shape, has_fill: bool) {
    let mut fills = first.extra_fills.clone();
    let mut changed = false;
    let mut remove = None;
    let count = fills.len();
    let mut moved = None;
    let mut looks: Vec<FillLook> = (0..count).map(|i| first.fill_look(i)).collect();
    for (i, f) in fills.iter_mut().enumerate() {
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(trf("docker.fill_n", &[("n", &(i + 2).to_string())]));
            if ui
                .small_button("\u{00D7}")
                .rich_tip(tr("docker.remove_fill"))
                .clicked()
            {
                remove = Some(i);
            }
            moved = moved.or(order_buttons(ui, i, count));
        });
        ui.push_id(("extra_fill", i), |ui| {
            changed |= fill_editor(ui, f);
            changed |= fill_look_row(app, ui, &mut looks[i]);
        });
    }
    if let Some(i) = remove {
        fills.remove(i);
        looks.remove(i);
        changed = true;
    }
    if let Some((i, earlier)) = moved.filter(|_| remove.is_none()) {
        let mut base = first.fill.clone();
        paint_order_step(Some(&mut base), &mut fills, i, earlier);
        // The looks move with the further fills; the first fill has none,
        // so trading with it leaves the look in its place.
        paint_order_step(None, &mut looks, i, earlier);
        let shapes = app.selection.clone();
        let cmds = [
            Command::SetFill {
                shapes: shapes.clone(),
                fill: base,
            },
            Command::SetExtraPaint {
                shapes,
                fills,
                strokes: first.extra_strokes.clone(),
                looks: Some(looks),
            },
        ];
        if let Err(e) = app.run_batch_keeping_lines("Fill Order", &cmds) {
            app.status = e.to_string();
        }
        return;
    }
    if has_fill {
        ui.add_space(4.0);
    }
    if has_fill
        && ui
            .ibutton("docker.add_fill")
            .rich_tip(tr("docker.add_fill_tip"))
            .clicked()
    {
        fills.push(first.fill.clone());
        looks.push(FillLook::default());
        changed = true;
    }
    if changed {
        set_extra_paint(app, fills, first.extra_strokes.clone(), Some(looks));
    }
}

/// The further outlines of the selection, as [`extra_fills`]: Add Outline
/// shows only while the object has an outline (`has_outline`); the
/// Outline box gives it its first one (#487).
fn extra_strokes(app: &mut App, ui: &mut Ui, first: &tracedraw_core::Shape, has_outline: bool) {
    let mut strokes = first.extra_strokes.clone();
    let custom = crate::ui::line_style::OutlineLib::of(app);
    let mut changed = false;
    let mut remove = None;
    let count = strokes.len();
    let mut moved = None;
    for (i, st) in strokes.iter_mut().enumerate() {
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(trf("docker.outline_n", &[("n", &(i + 2).to_string())]));
            if ui
                .small_button("\u{00D7}")
                .rich_tip(tr("docker.remove_outline"))
                .clicked()
            {
                remove = Some(i);
            }
            moved = moved.or(order_buttons(ui, i, count));
        });
        ui.push_id(("extra_stroke", i), |ui| {
            let mut s = Some(st.clone());
            if outline_editor(ui, &mut s, &custom) {
                if let Some(s) = s {
                    *st = s;
                }
                changed = true;
            }
        });
    }
    if let Some(i) = remove {
        strokes.remove(i);
        changed = true;
    }
    if let Some((i, earlier)) = moved.filter(|_| remove.is_none()) {
        let mut base = first.stroke.clone();
        paint_order_step(base.as_mut(), &mut strokes, i, earlier);
        let shapes = app.selection.clone();
        let cmds = [
            Command::SetStroke {
                shapes: shapes.clone(),
                stroke: base,
            },
            Command::SetExtraPaint {
                shapes,
                fills: first.extra_fills.clone(),
                strokes,
                looks: None,
            },
        ];
        if let Err(e) = app.run_batch_keeping_lines("Outline Order", &cmds) {
            app.status = e.to_string();
        }
        return;
    }
    if has_outline {
        ui.add_space(4.0);
    }
    if has_outline
        && ui
            .ibutton("docker.add_outline")
            .rich_tip(tr("docker.add_outline_tip"))
            .clicked()
    {
        let base = first
            .stroke
            .clone()
            .unwrap_or_else(|| tracedraw_core::Stroke::hairline(tracedraw_core::Color::BLACK));
        strokes.push(base);
        changed = true;
    }
    if changed {
        set_extra_paint(app, first.extra_fills.clone(), strokes, None);
    }
}

/// Where the fill editors find the current colours (see
/// `App::current_colors`).
fn current_colors_id() -> egui::Id {
    egui::Id::new("fill_editor_current_colors")
}

/// A drop shadow in a line of the Properties docker: flat or the edge
/// it stands on, and its opacity.
pub(crate) fn shadow_summary(sh: &tracedraw_core::Shadow) -> String {
    use tracedraw_core::shadow::ShadowEdge;
    let kind = match sh.perspective.map(|p| p.edge) {
        None => "shadow.flat",
        Some(ShadowEdge::Bottom) => "shadow.edge_bottom",
        Some(ShadowEdge::Top) => "shadow.edge_top",
        Some(ShadowEdge::Left) => "shadow.edge_left",
        Some(ShadowEdge::Right) => "shadow.edge_right",
    };
    let opacity = format!("{:.0}", sh.opacity.clamp(0.0, 1.0) * 100.0);
    trf(
        "docker.shadow_summary",
        &[("kind", &tr(kind)), ("opacity", &opacity)],
    )
}

/// The area a closed object covers on the page, mm²: rectangles,
/// ellipses and pies, polygons and stars, and closed curves, holes taken
/// out as its fill rule has them; `None` for anything else (open curves,
/// text, pictures, tables, groups) (#2599).
pub(crate) fn selection_area_mm2(s: &tracedraw_core::Shape) -> Option<f64> {
    use tracedraw_core::ShapeKind as K;
    let closed = match &s.kind {
        K::Rect { .. } | K::Polygon { .. } => true,
        K::Ellipse { .. } | K::Path { .. } => !s.kind.is_open_curve(),
        _ => false,
    };
    if !closed {
        return None;
    }
    // A whole ellipse is drawn with four curves a little off the true
    // ellipse; its area is the true one, as a measure should be.
    if let K::Ellipse { rect, arc: None } = &s.kind {
        let a = std::f64::consts::PI * rect.width() * rect.height() / 4.0
            * s.transform.determinant().abs();
        return a.is_finite().then_some(a);
    }
    let a = tracedraw_core::shaping::filled_area(&s.page_path(), s.fill_rule);
    a.is_finite().then_some(a)
}

/// The curve length or perimeter of one vector object on the page, mm,
/// and whether the object is closed (perimeter vs open curve length):
/// rectangles, ellipses, arcs and pies, polygons and stars, and curves
/// (all subpaths summed, including inner holes); `None` for anything
/// else (text, pictures, tables, groups).
pub(crate) fn selection_length_mm(s: &tracedraw_core::Shape) -> Option<(f64, bool)> {
    use kurbo::{ParamCurveArclen, Shape as _};
    use tracedraw_core::ShapeKind as K;
    let supported = matches!(
        &s.kind,
        K::Rect { .. } | K::Ellipse { .. } | K::Polygon { .. } | K::Path { .. }
    );
    if !supported {
        return None;
    }
    let closed = !s.kind.is_open_curve();
    // A whole ellipse is drawn with four cubic curves a little off the
    // true ellipse; measure the true ellipse perimeter directly.
    if let K::Ellipse { rect, arc: None } = &s.kind {
        let e = s.transform * kurbo::Ellipse::from_rect(kurbo::Rect::new(rect.x0, rect.y0, rect.x1, rect.y1));
        let len = e.perimeter(1e-6);
        return len.is_finite().then_some((len, true));
    }
    let len: f64 = s
        .page_path()
        .segments()
        .map(|seg| seg.arclen(1e-6))
        .sum();
    len.is_finite().then_some((len, closed))
}

fn properties(app: &mut App, ui: &mut Ui) {
    let cc = app.current_colors;
    ui.data_mut(|d| d.insert_temp(current_colors_id(), cc));
    let shapes = app.selected_rc();
    if shapes.is_empty() {
        ui.label(egui::RichText::new(tr("docker.no_objects_selected")).color(Tokens::text_dim()));
        ui.add_space(6.0);
        ui.strong(tr("docker.default_properties"));
        ui.add_space(4.0);
        // The same sections, in the same order, as with an object
        // selected, so each row of paint kinds sits under its own title
        // (#487).
        if section_header(app, ui, "outline", &tr("docker.outline")) {
            ui.add_space(2.0);
            let mut stroke = app.default_stroke();
            let custom = crate::ui::line_style::OutlineLib::of(app);
            let edited = if app.settings.properties_classic {
                classic::outline_editor(
                    ui,
                    &mut stroke,
                    &custom,
                    &StrokeMix::default(),
                    &mut Vec::new(),
                )
            } else {
                outline_editor(ui, &mut stroke, &custom)
            };
            if edited {
                app.set_default_properties(tracedraw_core::DefaultKind::Graphic, |p| {
                    p.stroke = stroke
                });
            }
            ui.add_space(6.0);
        }
        if section_header(app, ui, "fill", &tr("docker.fill")) {
            ui.add_space(2.0);
            let mut fill = app.default_fill();
            if fill_editor(ui, &mut fill) {
                app.set_default_properties(tracedraw_core::DefaultKind::Graphic, |p| p.fill = fill);
            }
        }
        return;
    }
    let first = &shapes[0];
    ui.strong(format!(
        "{}{}",
        kind_name(&first.kind),
        if shapes.len() > 1 {
            trf(
                "docker.and_n_more",
                &[("n", &(shapes.len() - 1).to_string())],
            )
        } else {
            String::new()
        }
    ));
    // Where it is, how big, and its area and length, on the panel's
    // twelve-column grid so each value starts under the one above it
    // (#4540).
    let b = app.selection_bounds().unwrap_or_default();
    let o = app.to_ruler(tracedraw_core::geometry::Point::new(b.x0, b.y0));
    let unit = app.units.short().to_string();
    let num = |v: f64| {
        egui::RichText::new(format!("{v:.2} {unit}"))
            .monospace()
            .size(11.0)
    };
    let w = |v: f64| app.units.world_from_mm(v);
    for [(a, av), (b2, bv)] in [
        [("x", w(o.x)), ("y", w(o.y))],
        [("w", w(b.width())), ("h", w(b.height()))],
    ] {
        crate::ui::form_grid::row(ui, |r| {
            r.label_text(1, a);
            r.col(5, |ui| ui.label(num(av)));
            r.label_text(1, b2);
            r.col(5, |ui| ui.label(num(bv)));
        });
    }
    // One closed object: the area it covers, in the document's unit
    // squared (#2599).
    if let Some(area) = shapes
        .first()
        .filter(|_| shapes.len() == 1)
        .and_then(selection_area_mm2)
    {
        let k = app.units.world_from_mm(1.0);
        crate::ui::form_grid::row(ui, |r| {
            r.label(4, "docker.area");
            r.col(8, |ui| {
                ui.label(
                    egui::RichText::new(format!("{:.2} {}\u{b2}", area * k * k, unit))
                        .monospace()
                        .size(11.0),
                )
                .rich_tip(crate::ui::tips::keyed("docker.area"));
            });
        });
    }
    if let Some((length, closed)) = shapes
        .first()
        .filter(|_| shapes.len() == 1)
        .and_then(selection_length_mm)
    {
        let key = if closed {
            "docker.perimeter"
        } else {
            "docker.length"
        };
        crate::ui::form_grid::row(ui, |r| {
            r.label(4, key);
            r.col(8, |ui| {
                ui.label(num(app.units.world_from_mm(length)))
                    .rich_tip(crate::ui::tips::keyed(key));
            });
        });
    }

    ui.separator();
    // A jump from elsewhere (F11 to the fill, the outline from the status
    // bar) opens that section.
    if let Some(i) = app.properties_open.take() {
        let id = if i == 0 { "fill" } else { "outline" };
        app.settings.properties_closed.retain(|c| c != id);
        app.settings.properties_tab = id.to_string();
    }
    // The sections this object has, in the docker's order, with the
    // buttons that open and close them.
    let mut sections: Vec<(&'static str, &'static str, SectionIcon)> = Vec::new();
    // A QR code object's own settings come first.
    if first.qr.is_some() {
        sections.push(("qr", "qr.section", SectionIcon::Qr));
    }
    // So do a text's font and paragraph: they are what is changed most,
    // and under the other sections they sat below the window (#4658).
    if matches!(first.kind, ShapeKind::Text { .. }) {
        sections.push((
            "character",
            "docker.character",
            SectionIcon::Tool(crate::tools::Tool::Text),
        ));
    }
    sections.extend([
        (
            "outline",
            "docker.outline",
            SectionIcon::Tool(crate::tools::Tool::OutlinePen),
        ),
        (
            "fill",
            "docker.fill",
            SectionIcon::Tool(crate::tools::Tool::InteractiveFill),
        ),
        (
            "transparency",
            "docker.transparency",
            SectionIcon::Tool(crate::tools::Tool::Transparency),
        ),
    ]);
    let corners = app.corners_as_seen(first);
    if corners.is_some() {
        sections.push((
            "corners",
            "kind.rectangle",
            SectionIcon::Tool(crate::tools::Tool::Rectangle),
        ));
    }
    // Bitmap effects: a bitmap's, or a vector object's.
    sections.push(("effects", "docker.fx", SectionIcon::Effects));
    // A drop shadow has its row in FX, with its eye and Edit; the
    // section of its own that showed it a second time is gone (#4676).
    sections.push(("summary", "docker.summary", SectionIcon::Summary));
    // The classic layout shows one section, picked by its tab.
    let classic = app.settings.properties_classic;
    let ids: Vec<&str> = sections.iter().map(|(id, _, _)| *id).collect();
    let tab = classic::shown_tab(app, &ids);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (id, key, icon) in &sections {
            let open = if classic {
                tab == Some(*id)
            } else {
                !app.settings.properties_closed.iter().any(|c| c == id)
            };
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), egui::Sense::click());
            let fill = if open {
                Some(Tokens::tool_active())
            } else if resp.hovered() {
                Some(Tokens::tool_hover())
            } else {
                None
            };
            if let Some(c) = fill {
                ui.painter().rect_filled(rect, 2.0, c);
            }
            icon.paint(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0)),
            );
            // A click shows the section alone, so the docker's content
            // is what was picked at the top; with Ctrl or Shift it opens
            // or closes beside the others, as the headers do (#2200).
            let tip = if classic {
                tr(key)
            } else {
                crate::ui::tips::pair(key, "docker.section_pick_hint")
            };
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(section_button_id(id), rect));
            let clicked = resp.rich_tip(tip).clicked();
            if clicked && classic {
                app.settings.properties_tab = id.to_string();
            } else if clicked {
                let beside = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                let shown: Vec<&str> = sections.iter().map(|(id, _, _)| *id).collect();
                pick_section(app, id, &shown, beside);
            }
        }
        // The switch between the grouped layout and the classic one, at
        // the end of the row.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            classic::layout_button(app, ui);
        });
    });
    ui.add_space(2.0);
    for (id, key, _) in sections {
        if classic {
            if tab != Some(id) {
                continue;
            }
            classic::title(ui, &tr(key));
        } else if !section_header(app, ui, id, &tr(key)) {
            continue;
        }
        ui.add_space(2.0);
        match id {
            "qr" => {
                if let Some(qr) = &first.qr {
                    qr_section(app, ui, first.id, qr);
                }
            }
            "outline" if app.text_selection_active() => {
                // Characters selected in the text being edited: their own
                // outline, and an edit goes to them alone.
                let old = app.text_selection_stroke().unwrap_or(None);
                let mut stroke = old.clone();
                let custom = crate::ui::line_style::OutlineLib::of(app);
                let edited = if classic {
                    classic::outline_editor(
                        ui,
                        &mut stroke,
                        &custom,
                        &StrokeMix::default(),
                        &mut Vec::new(),
                    )
                } else {
                    outline_editor(ui, &mut stroke, &custom)
                };
                if edited {
                    app.text_apply_outline(stroke);
                }
            }
            "outline" => {
                // A group shows what is inside it; values that differ
                // across the selection show as mixed, and an edit changes
                // only what was edited on each object.
                let base = app.first_paint_target();
                let old = base
                    .as_ref()
                    .map_or(first.stroke.clone(), |b| b.stroke.clone());
                let mix = app.selection_stroke_mix();
                let mut stroke = old.clone();
                let custom = crate::ui::line_style::OutlineLib::of(app);
                let mut touched = Vec::new();
                // Compact (#4477): line ends and arrowheads only for open
                // lines.
                let compact = app.settings.properties_compact && !classic;
                set_compact_outline(
                    ui.ctx(),
                    compact.then(|| shapes.iter().any(|s| holds_open_line(s))),
                );
                let edited = if classic {
                    classic::outline_editor(ui, &mut stroke, &custom, &mix, &mut touched)
                } else {
                    outline_editor_mixed(ui, &mut stroke, &custom, &mix, &mut touched, true)
                };
                set_compact_outline(ui.ctx(), None);
                let pointed = arrow_list_pointed(ui);
                if edited {
                    // An arrowhead shown from its list goes first, so the
                    // change applies to the outline as it was (#5097).
                    let old = if app.live_arrow.is_some() {
                        app.end_arrow_preview();
                        app.first_paint_target()
                            .map_or(first.stroke.clone(), |b| b.stroke.clone())
                    } else {
                        old.clone()
                    };
                    // Dragging in the picker (or a slider): one step, and
                    // a new colour joins the document palette on release.
                    let live = app.live_stroke.is_some() || ui.input(|i| i.pointer.any_down());
                    if live {
                        app.patch_selection_stroke_live(&old, &stroke, &touched);
                    } else {
                        app.patch_selection_stroke(&old, &stroke, &touched);
                    }
                } else if app.settings.arrowhead_list_preview {
                    // The head the open list points at, shown on the
                    // selection while it does (#5097).
                    let frame = ui.ctx().cumulative_pass_nr();
                    let open = pointed.is_some();
                    let want = pointed.and_then(|(end, h)| h.map(|h| (end, h)));
                    match (&want, open) {
                        (Some(_), _) => app.preview_arrowhead(want, frame),
                        (None, true) => {
                            if let Some(l) = app.live_arrow.as_mut() {
                                l.2 = frame;
                            }
                        }
                        (None, false) => app.end_arrow_preview(),
                    }
                }
                let has = stroke.is_some() || mix.presence;
                if classic {
                    ui.separator();
                } else {
                    group_heading(ui, "docker.group_opacity");
                }
                object_opacity_row(app, ui, "outline");
                extra_strokes(app, ui, first, has);
                // Overprint and the dialog's button on one row (#1200).
                let row = |app: &mut App, ui: &mut Ui| {
                    ui.horizontal_wrapped(|ui| {
                        overprint_row(app, ui, false);
                        if ui
                            .ibutton("docker.outline_pen_dialog")
                            .rich_tip(tr("docker.outline_pen_dialog_tip"))
                            .clicked()
                        {
                            app.open_outline_pen();
                        }
                    });
                };
                // Compact (#4477): the print settings in a fold at the end.
                if compact {
                    ui.collapsing(tr("docker.print_settings"), |ui| row(app, ui));
                } else {
                    row(app, ui);
                }
            }
            "fill" if app.text_selection_active() => {
                // Characters selected in the text being edited: their own
                // fill, and an edit goes to them alone.
                let old = app.text_selection_fill().unwrap_or(Fill::None);
                let mut fill = old.clone();
                if fill_editor(ui, &mut fill) {
                    app.text_apply_fill(fill);
                }
            }
            "fill" => {
                let base = app.first_paint_target();
                let old = base.as_ref().map_or(first.fill.clone(), |b| b.fill.clone());
                let mix = app.selection_fill_mix();
                let mut fill = old.clone();
                let mut touched = Vec::new();
                // The drawing's patterns, fetched only when a picker needs
                // them (not every frame).
                let fetch = || app.pattern_library();
                let mut pickers = PatternPickers::new(&fetch);
                pickers.folder = app.settings.pattern_folder.clone();
                let mut edited =
                    fill_editor_mixed(ui, &mut fill, &mix, &mut touched, Some(&mut pickers));
                let action = pickers.action;
                let folder_file = pickers.file.take();
                // Where a fountain's nodes sit, in numbers (#1200).
                if let (Fill::Fountain(f), Some(b)) = (&mut fill, base.as_ref()) {
                    if let Some(bounds) = app.doc().shape_on_page(b.id).map(|s| s.bounds()) {
                        if crate::ui::fountain_place::placement_editor(ui, f, bounds) {
                            touched.push(FillField::Handles);
                            edited = true;
                        }
                    }
                }
                let has = !matches!(fill, Fill::None) || mix.kind;
                if let Some(action) = action {
                    app.run_pattern_action(action);
                }
                if let Some(f) = folder_file {
                    app.import_pattern_bitmap(&f);
                }
                if edited {
                    // Dragging in the picker: one step, and the colour
                    // joins the document palette on release. A pattern's
                    // placement goes into each object's own pattern.
                    let live = app.live_fill.is_some() || ui.input(|i| i.pointer.any_down());
                    let placement_only = matches!(fill, Fill::Pattern(_))
                        && !touched.contains(&FillField::All)
                        && tracedraw_core::patch::fill_changes(&old, &fill)
                            .iter()
                            .all(|f| f.is_placement());
                    if live && !matches!(fill, Fill::Fountain(_)) && !placement_only {
                        app.apply_fill_live(fill);
                    } else {
                        app.patch_selection_fill(&old, &fill, &touched);
                    }
                }
                object_opacity_row(app, ui, "fill");
                mesh_node_transparency_row(app, ui);
                fill_winding_row(app, ui);
                extra_fills(app, ui, first, has);
                // Overprint and the dialog's button on one row (#1200).
                let row = |app: &mut App, ui: &mut Ui| {
                    ui.horizontal_wrapped(|ui| {
                        overprint_row(app, ui, true);
                        if ui
                            .ibutton("docker.edit_fill_dialog")
                            .rich_tip(tr("docker.edit_fill_dialog_tip"))
                            .clicked()
                        {
                            app.open_edit_fill();
                        }
                    });
                };
                // Compact (#4477): the print settings in a fold at the end.
                if app.settings.properties_compact && !classic {
                    ui.collapsing(tr("docker.print_settings"), |ui| row(app, ui));
                } else {
                    row(app, ui);
                }
            }
            "transparency" => {
                crate::ui::toolbar::transparency_section(app, ui);
            }
            "corners" => {
                if let Some(c) = corners {
                    rectangle_section(app, ui, c);
                }
            }
            "effects" => {
                // A clip frame shows the effects of the object it was made
                // of, which its frame keeps (#6182).
                let first = effects_wearer(first);
                let id = first.id;
                // Every effect the object wears, the live ones of its
                // stack (envelope, contour, extrusion, shadows...) first,
                // each with its eye and Edit as the bitmap effects
                // under them (#4231).
                let shadowed = first.shadow.is_some()
                    || crate::ui::effects_docker::parked_shadow(&first).is_some();
                if !first.effect_stack().is_empty() || shadowed {
                    let shape = first.clone();
                    crate::ui::effects_docker::stack_rows(app, ui, &shape);
                    // The drop shadow as a row of its own there (#4454).
                    crate::ui::effects_docker::shadow_row(app, ui, &shape);
                    ui.add_space(2.0);
                }
                crate::ui::effect_dialog::fx_section(app, ui, id);
                props_layer_effects(app, ui);
            }
            "character" => {
                if matches!(first.kind, ShapeKind::Text { .. }) {
                    let target = first.clone();
                    app.sync_text_defaults_from(target.id);
                    if app.settings.properties_text_everyday {
                        text_everyday_first(app, ui, &target);
                    } else {
                        ui.push_id("prop_char", |ui| {
                            crate::ui::text_docker::character_panel(
                                app,
                                ui,
                                Some(&target),
                                "prop_char",
                                false,
                                true,
                            );
                            ui.add_space(4.0);
                            text_case_and_edit_row(app, ui, &target);
                            ui.add_space(4.0);
                            ui.collapsing(tr("docker.paragraph"), |ui| {
                                crate::ui::text_docker::paragraph_panel(
                                    app,
                                    ui,
                                    Some(&target),
                                    "prop_para",
                                    false,
                                    true,
                                );
                            });
                            text_frame_fold(app, ui, &target);
                        });
                    }
                }
            }
            "summary" => summary_section(app, ui, &shapes),
            _ => {}
        }
        ui.add_space(6.0);
    }
}

/// A text's case list, Edit Text and the Text tool's button, on one
/// wrapping row of the Properties panel's Character section.
fn text_case_and_edit_row(app: &mut App, ui: &mut Ui, target: &tracedraw_core::Shape) {
    ui.horizontal_wrapped(|ui| {
        crate::ui::keynav::ComboBox::from_id_salt("prop_char_case")
            .selected_text(tr("edit_text.case"))
            .width(110.0)
            .show_ui(ui, |ui| {
                use crate::ops2::CaseMode as C;
                for (m, key) in [
                    (C::Sentence, "menu.text.case_sentence"),
                    (C::Lower, "menu.text.case_lower"),
                    (C::Upper, "menu.text.case_upper"),
                    (C::Title, "menu.text.case_title"),
                    (C::Toggle, "menu.text.case_toggle"),
                ] {
                    if ui.selectable_label(false, tr(key)).clicked() {
                        app.change_case(m);
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "edit_text.case",
                "edit_text.case_tip",
            ));
        if ui
            .ibutton("menu.text.edit_text")
            .rich_tip(tr("menu.text.edit_text_desc"))
            .clicked()
        {
            app.open_edit_text_dialog();
        }
        if !app.editing_text() && ui.ibutton("docker.edit_with_text_tool").clicked() {
            app.begin_text_edit(target.id);
        }
    });
}

/// A paragraph text's frame settings, in their fold.
fn text_frame_fold(app: &mut App, ui: &mut Ui, target: &tracedraw_core::Shape) {
    if matches!(target.kind, ShapeKind::Text { frame: Some(_), .. }) {
        ui.collapsing(tr("docker.frame"), |ui| {
            crate::ui::text_docker::frame_panel(
                app,
                ui,
                Some(target),
                "prop_frame",
                false,
                true,
            );
        });
    }
}

/// A text's Character section with the everyday controls first (#5135):
/// the font, size, spacing, styles and the three paint rows, then the
/// paragraph's alignment, spacing and indents laid open under them, the
/// case and edit buttons, and the less used character settings (offsets,
/// OpenType, axes) and the frame each in a fold at the end.
fn text_everyday_first(app: &mut App, ui: &mut Ui, target: &tracedraw_core::Shape) {
    ui.push_id("prop_char", |ui| {
        crate::ui::text_docker::set_everyday(ui.ctx(), true);
        crate::ui::text_docker::character_panel(app, ui, Some(target), "prop_char", false, true);
        crate::ui::text_docker::set_everyday(ui.ctx(), false);
        ui.add_space(4.0);
        group_heading(ui, "docker.paragraph");
        crate::ui::text_docker::paragraph_panel(app, ui, Some(target), "prop_para", false, true);
        ui.add_space(4.0);
        text_case_and_edit_row(app, ui, target);
        ui.add_space(4.0);
        ui.collapsing(tr("docker.more_character"), |ui| {
            crate::ui::text_docker::character_advanced(app, ui, Some(target), "prop_char");
        });
        text_frame_fold(app, ui, target);
    });
}

/// What the Summary section of the Properties docker says about the
/// selection (#1202).
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryInfo {
    /// How many objects are selected.
    pub objects: usize,
    /// The names of the layers holding them, each once, in layer order.
    pub layers: Vec<String>,
    /// The kinds of the objects, each once.
    pub kinds: Vec<String>,
    /// Width and height of the selection, mm.
    pub size: (f64, f64),
    /// The middle of the selection, in ruler coordinates (mm).
    pub center: tracedraw_core::geometry::Point,
    /// The centre of rotation, in ruler coordinates (mm).
    pub rotation_center: tracedraw_core::geometry::Point,
    /// One bitmap selected: its pixels across and down and its
    /// resolution at the size it has on the page, dots per inch across
    /// and down (#4573).
    pub resolution: Option<(u32, u32, f64, f64)>,
}

/// The Summary section's figures for the selection; `None` with nothing
/// selected.
pub fn summary_info(app: &App) -> Option<SummaryInfo> {
    let shapes = app.selected_rc();
    if shapes.is_empty() {
        return None;
    }
    let b = app.selection_bounds()?;
    let doc = app.doc();
    // Each layer walked once against the selected ids: asking every
    // layer for every selected object walked a layer of thousands once
    // for each of thousands selected, each frame (#4521).
    let ids: std::collections::HashSet<tracedraw_core::ShapeId> = shapes.iter().map(|s| s.id).collect();
    let mut layers = Vec::new();
    for layer in doc.all_layers() {
        if layer_holds_any(layer, &ids) && !layers.contains(&layer.name) {
            layers.push(layer.name.clone());
        }
    }
    let mut kinds: Vec<String> = Vec::new();
    for s in shapes.iter() {
        let k = kind_name(&s.kind);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    let rotation = app.rotation_center().unwrap_or(b.center());
    let resolution = match shapes.as_slice() {
        [s] => match &s.kind {
            ShapeKind::Bitmap {
                width_px,
                height_px,
                ..
            } if b.width() > 0.0 && b.height() > 0.0 => Some((
                *width_px,
                *height_px,
                *width_px as f64 / (b.width() / 25.4),
                *height_px as f64 / (b.height() / 25.4),
            )),
            _ => None,
        },
        _ => None,
    };
    Some(SummaryInfo {
        objects: shapes.len(),
        layers,
        kinds,
        size: (b.width(), b.height()),
        center: app.to_ruler(b.center()),
        rotation_center: app.to_ruler(rotation),
        resolution,
    })
}

/// Whether `layer` holds one of the shapes `ids`, inside groups and clip
/// frames too.
fn layer_holds_any(
    layer: &tracedraw_core::document::Layer,
    ids: &std::collections::HashSet<tracedraw_core::ShapeId>,
) -> bool {
    fn walk(s: &tracedraw_core::Shape, ids: &std::collections::HashSet<tracedraw_core::ShapeId>) -> bool {
        if ids.contains(&s.id) {
            return true;
        }
        match &s.kind {
            ShapeKind::Group { children } => children.iter().any(|c| walk(c, ids)),
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, ids) || contents.iter().any(|c| walk(c, ids))
            }
            _ => false,
        }
    }
    !ids.is_empty() && layer.shapes.iter().any(|s| walk(s, ids))
}

/// The Summary section: the selection in figures (count, layer, kind,
/// size, centre, centre of rotation), each object, Wrap paragraph text
/// with its style and offset, and Lock Object (#1202).
fn summary_section(app: &mut App, ui: &mut Ui, shapes: &[tracedraw_core::Shape]) {
    let Some(info) = summary_info(app) else {
        return;
    };
    // The classic layout lines the labels up on the right of a column.
    let column = classic::active(ui.ctx()).then(|| {
        let keys = [
            "docker.summary_selection",
            "docker.summary_layer",
            "docker.summary_type",
            "docker.summary_size",
            "docker.summary_center",
            "docker.summary_rotation_center",
            "docker.summary_resolution",
        ];
        classic::label_column(ui, &keys.map(tr))
    });
    let value = |ui: &mut Ui, key: &str, text: String| {
        ui.horizontal(|ui| {
            match column {
                Some(w) => classic::right_label(ui, &tr(key), w),
                None => {
                    ui.label(egui::RichText::new(tr(key)).color(Tokens::text_dim()));
                }
            }
            ui.label(text);
        });
    };
    let u = &app.units;
    value(
        ui,
        "docker.summary_selection",
        trf(
            "docker.summary_objects",
            &[("n", &info.objects.to_string())],
        ),
    );
    value(ui, "docker.summary_layer", info.layers.join(", "));
    value(ui, "docker.summary_type", info.kinds.join(", "));
    value(
        ui,
        "docker.summary_size",
        format!(
            "{:.2} x {:.2} {}",
            u.world_from_mm(info.size.0),
            u.world_from_mm(info.size.1),
            u.short()
        ),
    );
    value(
        ui,
        "docker.summary_center",
        format!(
            "({:.2}, {:.2}) {}",
            u.world_from_mm(info.center.x),
            u.world_from_mm(info.center.y),
            u.short()
        ),
    );
    value(
        ui,
        "docker.summary_rotation_center",
        format!(
            "({:.2}, {:.2}) {}",
            u.world_from_mm(info.rotation_center.x),
            u.world_from_mm(info.rotation_center.y),
            u.short()
        ),
    );
    if let Some((w, h, dx, dy)) = info.resolution {
        // The pixels and the dots per inch at the size on the page; one
        // figure when both directions agree (#4573).
        let dpi = if (dx - dy).abs() < 0.5 {
            format!("{dx:.0} dpi")
        } else {
            format!("{dx:.0} x {dy:.0} dpi")
        };
        value(
            ui,
            "docker.summary_resolution",
            format!("{w} x {h} px, {dpi}"),
        );
    }
    for s in shapes.iter() {
        ui.label(
            egui::RichText::new(format!(
                "{}  id {}  {}",
                kind_name(&s.kind),
                s.id.raw(),
                s.name.clone().unwrap_or_default()
            ))
            .size(11.0)
            .color(Tokens::text_dim()),
        );
    }
    ui.add_space(4.0);
    // Wrap paragraph text: None or a style; the offset while a style is on.
    let (on, current) = app.wrap_state();
    ui.label(tr("docker.summary_wrap"));
    let chosen = if on {
        tr(crate::ui::propbar::wrap_style_key(
            current.mode,
            current.side,
        ))
    } else {
        tr("context.wrap_none")
    };
    egui::ComboBox::from_id_salt("summary_wrap_style")
        .selected_text(chosen)
        .width(200.0)
        .show_ui(ui, |ui| {
            if ui.iselectable(!on, "context.wrap_none").clicked() && on {
                let shapes = app.selection.clone();
                app.run(Command::SetWrapText {
                    shapes,
                    wrap: false,
                });
            }
            for (mode, side) in tracedraw_core::TextWrap::STYLES {
                let here = on && current.mode == mode && current.side == side;
                if ui
                    .selectable_label(here, tr(crate::ui::propbar::wrap_style_key(mode, side)))
                    .clicked()
                {
                    app.set_wrap_style(mode, side);
                }
            }
        })
        .response
        .rich_tip(crate::ui::tips::pair(
            "docker.summary_wrap",
            "context.wrap_style",
        ));
    ui.add_enabled_ui(on, |ui| {
        crate::ui::propbar::wrap_offset_field(app, ui, current.offset)
    });
    ui.add_space(4.0);
    if ui
        .ibutton("menu.object.lock_object")
        .rich_tip(crate::ui::tips::pair(
            "menu.object.lock_object",
            "docker.lock_object_tip",
        ))
        .clicked()
    {
        app.set_locked(true);
    }
}

/// The QR Code section of Properties: the kind of content and its
/// fields, the fills of the dark pixels and the background, the pixels'
/// outline, the pixel size, and Validate. Each change makes the code again
/// (one undo step); content that cannot be encoded is shown in red and
/// changes nothing.
fn qr_section(
    app: &mut App,
    ui: &mut Ui,
    id: tracedraw_core::ShapeId,
    qr: &tracedraw_core::QrCode,
) {
    use tracedraw_core::QrKind;
    let mut next = qr.clone();
    let mut changed = false;
    let msg_id = egui::Id::new(("qr_message", id.raw()));
    // A kind picked whose fields make no content yet is shown and edited
    // here while the object keeps its code (#1845).
    let draft_id = egui::Id::new(("qr_draft", id.raw()));
    let draft: Option<crate::qr::QrDraft> = ui.data(|d| d.get_temp(draft_id));
    let (kind, fields) = match &draft {
        Some(d) => (d.kind, d.fields.clone()),
        None => (qr.kind, qr.fields.clone()),
    };
    let mut content: Option<(QrKind, Vec<String>)> = None;
    // The kind of code drawn (#4228): QR, Data Matrix or rectangular.
    {
        use tracedraw_core::QrSymbol;
        let key = |s: QrSymbol| match s {
            QrSymbol::Qr => "qr.symbol_qr",
            QrSymbol::DataMatrix => "qr.symbol_datamatrix",
            QrSymbol::Rmqr => "qr.symbol_rmqr",
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("qr.symbol")).size(11.0));
            crate::ui::keynav::ComboBox::from_id_salt(("qr_symbol", id.raw()))
                .width(ui.available_width() - 8.0)
                .selected_text(tr(key(next.symbol)))
                .show_ui(ui, |ui| {
                    for s in QrSymbol::ALL {
                        if ui
                            .selectable_label(next.symbol == s, tr(key(s)))
                            .on_hover_text(tr(&format!("{}_tip", key(s))))
                            .clicked()
                            && s != next.symbol
                        {
                            next.symbol = s;
                            changed = true;
                        }
                    }
                });
        });
    }
    crate::ui::keynav::ComboBox::from_id_salt(("qr_kind", id.raw()))
        .width(ui.available_width() - 8.0)
        .selected_text(tr(qr_kind_key(kind)))
        .show_ui(ui, |ui| {
            for k in QrKind::ALL {
                if ui.selectable_label(kind == k, tr(qr_kind_key(k))).clicked() && k != kind {
                    content = Some((k, k.carry(kind, &fields)));
                }
            }
        });
    // The fields are edited as text and committed when they lose focus or
    // Enter is pressed, so typing does not add an undo step per letter.
    for (i, key) in kind.fields().iter().enumerate() {
        let edit_id = egui::Id::new(("qr_field", id.raw(), i));
        let mut text: String = ui
            .data(|d| d.get_temp::<String>(edit_id))
            .unwrap_or_else(|| fields.get(i).cloned().unwrap_or_default());
        ui.label(egui::RichText::new(tr(key)).size(11.0));
        let multi = matches!(kind, QrKind::Text) || key.ends_with("message");
        let resp = if multi {
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            )
        } else {
            ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY))
        };
        if resp.has_focus() {
            ui.data_mut(|d| d.insert_temp(edit_id, text.clone()));
        }
        let commit = resp.lost_focus() || (resp.changed() && !resp.has_focus());
        if commit {
            ui.data_mut(|d| d.remove::<String>(edit_id));
            let mut f = fields.clone();
            if f.len() <= i {
                f.resize(i + 1, String::new());
            }
            if f[i] != text {
                f[i] = text;
                content = Some((kind, f));
            }
        }
    }
    if let Some((k, f)) = content {
        match app.edit_qr_content(id, k, f) {
            Ok(Some(d)) => ui.data_mut(|data| {
                data.insert_temp(msg_id, (false, tr("dialog.qr_empty")));
                data.insert_temp(draft_id, d);
            }),
            Ok(None) => ui.data_mut(|data| {
                data.remove::<(bool, String)>(msg_id);
                data.remove::<crate::qr::QrDraft>(draft_id);
            }),
            Err(e) => ui.data_mut(|data| {
                data.insert_temp(msg_id, (false, e));
            }),
        }
        // The code just made is what the other settings below change.
        if let Some(q) = app.doc().find_shape(id).and_then(|s| s.qr.as_deref()) {
            next = q.clone();
        }
    }
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tr("qr.dark_fill")).size(11.0));
    if fill_editor(ui, &mut next.dark) {
        changed = true;
    }
    ui.label(egui::RichText::new(tr("qr.light_fill")).size(11.0));
    if fill_editor(ui, &mut next.light) {
        changed = true;
    }
    ui.label(egui::RichText::new(tr("qr.outline")).size(11.0));
    let custom = crate::ui::line_style::OutlineLib::of(app);
    if outline_editor(ui, &mut next.outline, &custom) {
        changed = true;
    }
    ui.horizontal(|ui| {
        ui.label(tr("qr.pixel_size"));
        let units = app.units;
        let mut v = units.from_mm(next.pixel_mm);
        if ui
            .add(
                crate::ui::field::NumField::new(&mut v)
                    .speed(0.05)
                    .max_decimals(3)
                    .range(units.from_mm(0.1)..=units.from_mm(50.0))
                    .suffix(format!(" {}", units.short())),
            )
            .changed()
        {
            next.pixel_mm = units.to_mm(v).clamp(0.1, 50.0);
            changed = true;
        }
    });
    // The look of the code (#4511): its pixels, its corner squares, a
    // logo in its middle and a frame.
    {
        use tracedraw_core::{QrEyeStyle, QrFrame, QrModuleStyle};
        egui::Grid::new(("qr_style", id.raw()))
            .num_columns(2)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.label(tr("qr.module_style"));
                crate::ui::keynav::ComboBox::from_id_salt(("qr_module_style", id.raw()))
                    .selected_text(tr(next.module_style.key()))
                    .show_ui(ui, |ui| {
                        for m in QrModuleStyle::ALL {
                            if ui.selectable_label(next.module_style == m, tr(m.key())).clicked()
                                && m != next.module_style
                            {
                                next.module_style = m;
                                changed = true;
                            }
                        }
                    });
                ui.end_row();
                if next.symbol == tracedraw_core::QrSymbol::Qr {
                    ui.label(tr("qr.eye_style"));
                    crate::ui::keynav::ComboBox::from_id_salt(("qr_eye_style", id.raw()))
                        .selected_text(tr(next.eye_style.key()))
                        .show_ui(ui, |ui| {
                            for e in QrEyeStyle::ALL {
                                if ui.selectable_label(next.eye_style == e, tr(e.key())).clicked()
                                    && e != next.eye_style
                                {
                                    next.eye_style = e;
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();
                    ui.label(tr("qr.logo_space"))
                        .rich_tip(tr("qr.logo_space_tip"));
                    let mut pct = next.logo_space * 100.0;
                    if ui
                        .add(
                            crate::ui::field::NumField::new(&mut pct)
                                .range(0.0..=30.0)
                                .speed(0.5)
                                .max_decimals(0)
                                .suffix(" %"),
                        )
                        .rich_tip(tr("qr.logo_space_tip"))
                        .changed()
                    {
                        next.logo_space = (pct / 100.0).clamp(0.0, 0.3);
                        changed = true;
                    }
                    ui.end_row();
                }
                if next.symbol == tracedraw_core::QrSymbol::Qr {
                    // Error correction (#4637).
                    ui.label(tr("qr.ec")).rich_tip(tr("qr.ec_tip"));
                    crate::ui::keynav::ComboBox::from_id_salt(("qr_ec", id.raw()))
                        .selected_text(tr(next.ec.key()))
                        .show_ui(ui, |ui| {
                            for e in tracedraw_core::QrEc::ALL {
                                if ui.selectable_label(next.ec == e, tr(e.key())).clicked() && e != next.ec {
                                    next.ec = e;
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();
                }
                // The light margin round the code (#4637).
                ui.label(tr("qr.margin")).rich_tip(tr("qr.margin_tip"));
                {
                    let units = app.units;
                    let mut v = units.from_mm(crate::qr::quiet_mm(&next));
                    if ui
                        .add(
                            crate::ui::field::NumField::new(&mut v)
                                .speed(0.05)
                                .max_decimals(2)
                                .range(0.0..=units.from_mm(100.0))
                                .suffix(format!(" {}", units.short())),
                        )
                        .rich_tip(tr("qr.margin_tip"))
                        .changed()
                    {
                        next.margin_mm = Some(units.to_mm(v).clamp(0.0, 100.0));
                        changed = true;
                    }
                }
                ui.end_row();
                ui.label(tr("qr.frame"));
                crate::ui::keynav::ComboBox::from_id_salt(("qr_frame", id.raw()))
                    .selected_text(tr(next.frame.key()))
                    .show_ui(ui, |ui| {
                        for f in QrFrame::ALL {
                            if ui.selectable_label(next.frame == f, tr(f.key())).clicked()
                                && f != next.frame
                            {
                                next.frame = f;
                                changed = true;
                            }
                        }
                    });
                ui.end_row();
                if next.frame != QrFrame::None {
                    // The frame's line and its text's size (#4637).
                    ui.label(tr("qr.frame_width"));
                    let units = app.units;
                    let pixel = next.pixel_mm.max(0.01);
                    let mut v = units.from_mm(next.frame_width_mm.unwrap_or(pixel * 0.6));
                    if ui
                        .add(
                            crate::ui::field::NumField::new(&mut v)
                                .speed(0.02)
                                .max_decimals(2)
                                .range(units.from_mm(0.05)..=units.from_mm(50.0))
                                .suffix(format!(" {}", units.short())),
                        )
                        .changed()
                    {
                        next.frame_width_mm = Some(units.to_mm(v).clamp(0.05, 50.0));
                        changed = true;
                    }
                    ui.end_row();
                }
                if next.frame == QrFrame::Label {
                    ui.label(tr("qr.frame_text_size"));
                    let band = crate::qr::label_band_mm(&next);
                    let mut pt = next.frame_text_pt.unwrap_or((band * 0.55) / 25.4 * 72.0);
                    if ui
                        .add(
                            crate::ui::field::NumField::new(&mut pt)
                                .speed(0.2)
                                .max_decimals(1)
                                .range(1.0..=500.0)
                                .suffix(" pt"),
                        )
                        .changed()
                    {
                        next.frame_text_pt = Some(pt.clamp(1.0, 500.0));
                        changed = true;
                    }
                    ui.end_row();
                    ui.label(tr("qr.frame_text"));
                    let edit_id = egui::Id::new(("qr_frame_text", id.raw()));
                    let mut text: String = ui
                        .data(|d| d.get_temp::<String>(edit_id))
                        .unwrap_or_else(|| next.frame_text.clone());
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text(tr("qr.frame_text_default"))
                            .desired_width(120.0),
                    );
                    if resp.has_focus() {
                        ui.data_mut(|d| d.insert_temp(edit_id, text.clone()));
                    } else {
                        ui.data_mut(|d| d.remove::<String>(edit_id));
                        if text != next.frame_text {
                            next.frame_text = text;
                            changed = true;
                        }
                    }
                    ui.end_row();
                }
            });
        if next.symbol == tracedraw_core::QrSymbol::Qr {
            ui.horizontal(|ui| {
                if ui
                    .ibutton("qr.logo_pick")
                    .rich_tip(crate::ui::tips::keyed("qr.logo_pick"))
                    .clicked()
                {
                    let base = next.clone();
                    crate::files::Dialog::new()
                        .add_filter(tr("qr.logo_files"), &["png", "jpg", "jpeg", "bmp", "gif", "webp"])
                        .pick_file(app, move |app, path| {
                            let logo = crate::files::read(&path)
                                .ok()
                                .and_then(|b| crate::qr::logo_from_bytes(&b));
                            match logo {
                                Some(logo) => {
                                    let mut q = base;
                                    q.logo = Some(logo);
                                    if q.logo_space <= 0.0 {
                                        q.logo_space = 0.2;
                                    }
                                    if let Err(e) = app.set_qr_code(id, q) {
                                        app.status = e;
                                    }
                                }
                                None => app.status = tr("qr.logo_bad"),
                            }
                        });
                }
                if next.logo.is_some()
                    && ui
                        .ibutton("qr.logo_remove")
                        .rich_tip(crate::ui::tips::keyed("qr.logo_remove"))
                        .clicked()
                {
                    next.logo = None;
                    changed = true;
                }
            });
        }
    }
    if ui
        .add_sized(
            [ui.available_width() - 8.0, 24.0],
            crate::ui::btn_icons::Ib::new("qr.validate"),
        )
        .clicked()
    {
        let m = match crate::qr::validate(qr) {
            Ok(_) => (true, tr("qr.validate_ok")),
            Err(e) => (false, e),
        };
        ui.data_mut(|d| d.insert_temp(msg_id, m));
    }
    if changed {
        let result = app.set_qr_code(id, next);
        ui.data_mut(|d| match result {
            Ok(()) => {
                d.remove::<(bool, String)>(msg_id);
            }
            Err(e) => {
                d.insert_temp(msg_id, (false, e));
            }
        });
    }
    if let Some((ok, m)) = ui.data(|d| d.get_temp::<(bool, String)>(msg_id)) {
        let colour = if ok {
            egui::Color32::from_rgb(0x10, 0x7C, 0x10)
        } else {
            egui::Color32::from_rgb(0xC4, 0x2B, 0x1C)
        };
        ui.label(egui::RichText::new(m).color(colour).size(11.0));
    }
}

/// The name of a kind of QR content.
fn qr_kind_key(k: tracedraw_core::QrKind) -> &'static str {
    use tracedraw_core::QrKind;
    match k {
        QrKind::Url => "qr.kind_url",
        QrKind::Email => "qr.kind_email",
        QrKind::Phone => "qr.kind_phone",
        QrKind::Sms => "qr.kind_sms",
        QrKind::Contact => "qr.kind_contact",
        QrKind::Text => "qr.kind_text",
        QrKind::Location => "qr.kind_location",
        QrKind::Pix => "qr.kind_pix",
        QrKind::Wifi => "qr.kind_wifi",
        QrKind::WhatsApp => "qr.kind_whatsapp",
        QrKind::Telegram => "qr.kind_telegram",
    }
}

/// The picture on a Properties section's button.
#[derive(Debug, Clone, Copy)]
enum SectionIcon {
    Tool(crate::tools::Tool),
    Effects,
    Summary,
    Qr,
}

impl SectionIcon {
    fn paint(self, painter: &egui::Painter, r: egui::Rect) {
        match self {
            SectionIcon::Tool(t) => crate::ui::icons::draw(painter, r, t, Tokens::icon()),
            SectionIcon::Effects => {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "fx",
                    egui::FontId::proportional(13.0),
                    Tokens::icon(),
                );
            }
            SectionIcon::Qr => {
                // Three finder squares and a few pixels.
                let px = r.width() / 7.0;
                let stroke = egui::Stroke::new(1.2, Tokens::icon());
                for (cx, cy) in [(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)] {
                    let sq = egui::Rect::from_min_size(
                        r.min + egui::vec2(cx * px, cy * px),
                        egui::vec2(3.0 * px, 3.0 * px),
                    );
                    painter.rect_stroke(sq.shrink(0.6), 0.0, stroke, egui::StrokeKind::Inside);
                    painter.rect_filled(sq.shrink(px), 0.0, Tokens::icon());
                }
                for (cx, cy) in [(4.0, 4.0), (6.0, 5.0), (5.0, 6.0), (4.0, 6.0)] {
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            r.min + egui::vec2(cx * px, cy * px),
                            egui::vec2(px, px),
                        ),
                        0.0,
                        Tokens::icon(),
                    );
                }
            }
            SectionIcon::Summary => {
                painter.circle_stroke(r.center(), 7.0, egui::Stroke::new(1.3, Tokens::icon()));
                painter.text(
                    r.center() + egui::vec2(0.0, 0.5),
                    egui::Align2::CENTER_CENTER,
                    "i",
                    egui::FontId::proportional(11.0),
                    Tokens::icon(),
                );
            }
        }
    }
}

/// Open or close a Properties section (kept in the preferences).
fn toggle_section(app: &mut App, id: &str) {
    let closed = &mut app.settings.properties_closed;
    if closed.iter().any(|c| c == id) {
        closed.retain(|c| c != id);
    } else {
        closed.push(id.to_string());
    }
}

/// The object whose effects the Properties panel lists for `s`: `s`
/// itself, or for a clip frame without effects of its own, its frame,
/// which keeps the effects of the object placed around the contents
/// (#6182). They showed on the page but could not be edited or hidden
/// until the frame was taken apart.
fn effects_wearer(s: &tracedraw_core::Shape) -> tracedraw_core::Shape {
    let wears = |s: &tracedraw_core::Shape| {
        !s.effect_stack().is_empty()
            || s.shadow.is_some()
            || s.raster_fx.as_ref().is_some_and(|r| !r.effects.is_empty())
    };
    match &s.kind {
        ShapeKind::ClipFrame { frame, .. } if !wears(s) && wears(frame) => (**frame).clone(),
        _ => s.clone(),
    }
}

/// Properties > Effects: "Stackable effects here too", off by default,
/// shows the Effects docker's list of stackable effects (bevel, shadows,
/// glows, blur...) with their settings under the section's own, so they
/// can be added without the Effects docker (#4982).
pub(crate) fn props_layer_effects(app: &mut App, ui: &mut Ui) {
    let mut here = app.settings.props_layer_effects;
    if ui
        .checkbox(&mut here, tr("docker.props_layer_effects"))
        .rich_tip(crate::ui::tips::keyed("docker.props_layer_effects"))
        .changed()
    {
        app.settings.props_layer_effects = here;
        app.save_settings();
    }
    if here {
        ui.push_id("props_layer_fx", |ui| {
            crate::ui::layer_effects::layer_effects(app, ui);
        });
    }
}

/// Where the button of section `id` was drawn last (for tests).
#[cfg(test)]
fn section_button_id(id: &str) -> egui::Id {
    egui::Id::new(("properties_section_button", id.to_string()))
}

/// Every section the Properties docker can show, whatever is selected.
const PROPERTIES_SECTIONS: [&str; 8] = [
    "qr",
    "outline",
    "fill",
    "transparency",
    "corners",
    "effects",
    "character",
    "summary",
];

/// A click on a section's button at the top of the Properties docker
/// (#2200). The docker then shows that section alone: every other one
/// is closed (those of other kinds of object too, so the docker stays
/// on the section picked when the selection changes) and only their
/// header bars remain. A click on the button of the only open section
/// of `shown` (the sections the selection has) opens them all again.
/// With `beside` (Ctrl or Shift held) the section opens or closes on its
/// own, as a click on its header does.
fn pick_section(app: &mut App, id: &str, shown: &[&str], beside: bool) {
    if beside {
        toggle_section(app, id);
        return;
    }
    let closed = &mut app.settings.properties_closed;
    let is_open = |closed: &[String], s: &str| !closed.iter().any(|c| c == s);
    let alone = is_open(closed, id) && shown.iter().all(|s| *s == id || !is_open(closed, s));
    closed.retain(|c| !PROPERTIES_SECTIONS.contains(&c.as_str()));
    if !alone {
        closed.extend(
            PROPERTIES_SECTIONS
                .iter()
                .filter(|s| **s != id)
                .map(|s| s.to_string()),
        );
    }
}

/// The title of a group of settings inside a Properties section (the
/// outline's appearance, caps and corners, arrowheads, line style,
/// position, opacity: #2573): bold text in the full text colour with a
/// light rule to the right edge, a little space above, so a long
/// section reads as a few short groups.
fn group_heading(ui: &mut Ui, key: &str) {
    ui.add_space(5.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let galley = ui
        .painter()
        .layout_no_wrap(tr(key), crate::theme::bold(11.5), Tokens::text());
    let y = rect.center().y;
    let w = galley.size().x;
    ui.painter().galley(
        egui::pos2(rect.left(), y - galley.size().y / 2.0),
        galley,
        Tokens::text(),
    );
    let x0 = rect.left() + w + 6.0;
    if x0 < rect.right() {
        ui.painter().line_segment(
            [egui::pos2(x0, y), egui::pos2(rect.right(), y)],
            egui::Stroke::new(1.0, Tokens::border()),
        );
    }
}

/// Whether the Properties docker is drawing in its classic layout (for
/// the sections drawn by other modules).
pub(crate) fn classic_active(ctx: &egui::Context) -> bool {
    classic::active(ctx)
}

/// The width of the label column in the Properties sections: every row
/// of a section starts its controls at the same place.
const PROP_LABEL_W: f32 = 62.0;

/// A row's label in the Properties sections: the text of `key` (without
/// the colon some have) in the dimmer text colour, in a column
/// [`PROP_LABEL_W`] wide so the controls after it line up from row to
/// row. A longer label takes the room it needs.
fn prop_label(ui: &mut Ui, key: &str) {
    if classic::active(ui.ctx()) {
        // The classic layout: plain text, right-aligned before its
        // control, with a colon.
        let w = classic::label_column(ui, &[tr(key)]).max(PROP_LABEL_W + 16.0);
        classic::right_label(ui, &tr(key), w);
        return;
    }
    let text = tr(key);
    let text = text.trim_end_matches([':', '\u{ff1a}']).to_owned();
    let before = ui.cursor().min.x;
    ui.label(egui::RichText::new(text).color(Tokens::text_dim()));
    let used = ui.cursor().min.x - before;
    if used < PROP_LABEL_W {
        ui.add_space(PROP_LABEL_W - used);
    }
}

/// A button showing a line drawn with the dash pattern `dash`, for the
/// Properties panel's Dash row: true when clicked.
fn dash_button(ui: &mut Ui, dash: &[f64], on: bool, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(38.0, 24.0), egui::Sense::click());
    let resp = resp.rich_tip(tip);
    crate::theme::paint_icon_button(ui.painter(), rect, resp.hovered(), on);
    crate::ui::line_style::paint_dash(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(28.0, 10.0)),
        dash,
    );
    resp.clicked()
}

/// A Properties section's header: a bar with the open or closed triangle
/// and the title; a click opens or closes the section. True when open.
fn section_header(app: &mut App, ui: &mut Ui, id: &str, title: &str) -> bool {
    let open = !app.settings.properties_closed.iter().any(|c| c == id);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let fill = if resp.hovered() {
        Tokens::tool_hover()
    } else {
        crate::theme::Tokens::control_fill()
    };
    ui.painter().rect_filled(rect, 2.0, fill);
    if open {
        // An open section is marked in the accent down its left edge,
        // so the sections stand apart from the groups inside (#2573).
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                rect.left_top(),
                egui::pos2(rect.left() + 3.0, rect.bottom()),
            ),
            egui::CornerRadius {
                nw: 2,
                sw: 2,
                ne: 0,
                se: 0,
            },
            Tokens::ACCENT,
        );
    }
    let c = egui::pos2(rect.left() + 10.0, rect.center().y);
    let points = if open {
        vec![
            c + egui::vec2(-4.0, -2.0),
            c + egui::vec2(4.0, -2.0),
            c + egui::vec2(0.0, 3.0),
        ]
    } else {
        vec![
            c + egui::vec2(-2.0, -4.0),
            c + egui::vec2(3.0, 0.0),
            c + egui::vec2(-2.0, 4.0),
        ]
    };
    ui.painter().add(egui::epaint::PathShape::convex_polygon(
        points,
        Tokens::icon(),
        egui::Stroke::NONE,
    ));
    ui.painter().text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        crate::theme::bold(12.5),
        Tokens::text(),
    );
    let resp = resp.rich_tip_with(|| format!("{title}\n{}", tr("docker.section_desc")));
    // Style indicators (#1439): a mark at the end of the bar when the
    // section's values come from the object's linked object style; the
    // header's menu shows or hides them.
    if app.settings.style_indicators {
        if let Some(name) = style_source(app, id) {
            let r = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 10.0, rect.center().y),
                egui::vec2(7.0, 7.0),
            );
            ui.painter().rect_filled(r, 1.0, Tokens::ACCENT);
            ui.interact(r, ui.id().with(("style_mark", id)), egui::Sense::hover())
                .rich_tip(trf("docker.style_from", &[("name", &name)]));
        }
    }
    resp.context_menu(|ui| {
        if ui
            .checkbox(
                &mut app.settings.style_indicators,
                tr("docker.style_indicators"),
            )
            .changed()
        {
            app.settings.save();
        }
    });
    if resp.clicked() {
        toggle_section(app, id);
        return !open;
    }
    open
}

/// The name of the object style the first selected object takes the
/// values of Properties section `id` from ("fill", "outline",
/// "transparency"), if it is linked to one that sets them (#1439).
pub(crate) fn style_source(app: &App, id: &str) -> Option<String> {
    let shapes = app.selected_rc();
    let link = shapes.first()?.style?;
    let style = app.doc().object_styles.iter().find(|s| s.id == link)?;
    let sets = match id {
        "fill" => style.parts.fill,
        "outline" => style.parts.outline,
        "transparency" => style.parts.transparency,
        _ => false,
    };
    sets.then(|| style.name.clone())
}

/// The Properties docker's rectangle part: corner style, the four corner
/// sizes, editing them together and relative corner scaling, as on the
/// property bar.
fn rectangle_section(app: &mut App, ui: &mut Ui, c: tracedraw_core::Corners) {
    use crate::ui::propbar::{edit_corners, CornerEdit};
    use tracedraw_core::{CornerKind, Corners};
    let mut edit = None;
    // Values that differ across the selected rectangles show as mixed.
    let mix = app.selection_corner_mix().map_or([false; 6], |(_, m)| m);
    // The corner kinds one under the other, so that long names keep to
    // the docker's width.
    for (kind, key) in [
        (CornerKind::Round, "toolbar.corner_round"),
        (CornerKind::Scallop, "toolbar.corner_scallop"),
        (CornerKind::Chamfer, "toolbar.corner_chamfer"),
    ] {
        if ui.radio(!mix[0] && c.kind == kind, tr(key)).clicked() {
            edit = Some(CornerEdit::Kind(kind));
        }
    }
    let u = app.units;
    // The four radii as the corners lie, two by two, each named above
    // its field. Both columns take half the docker, and a name that does
    // not fit goes on to a second line rather than being cut (#487).
    let gap = 10.0;
    let column = ((ui.available_width() - gap) / 2.0).max(60.0);
    let field_w = column.min(96.0);
    egui::Grid::new("docker_corners")
        .num_columns(2)
        .spacing([gap, 4.0])
        .min_col_width(column)
        .max_col_width(column)
        .show(ui, |ui| {
            for pair in [
                [
                    (Corners::TOP_LEFT, "toolbar.corner_top_left"),
                    (Corners::TOP_RIGHT, "toolbar.corner_top_right"),
                ],
                [
                    (Corners::BOTTOM_LEFT, "toolbar.corner_bottom_left"),
                    (Corners::BOTTOM_RIGHT, "toolbar.corner_bottom_right"),
                ],
            ] {
                for (i, key) in pair {
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr(key))
                                    .color(Tokens::text_dim())
                                    .size(11.0),
                            )
                            .wrap(),
                        );
                        let mut v = u.world_from_mm(c.radii[i]);
                        if mix.get(i + 1).copied().unwrap_or(false) {
                            // Empty until a size is typed, which goes to all.
                            if ui
                                .add(
                                    crate::ui::field::NumField::new(&mut v)
                                        .range(0.0..=10_000.0)
                                        .suffix(format!(" {}", u.short()))
                                        .width(field_w)
                                        .mixed(true),
                                )
                                .changed()
                            {
                                edit = Some(CornerEdit::Size(i, u.world_to_mm(v)));
                            }
                        } else {
                            let r = ui.add(
                                crate::ui::field::NumField::new(&mut v)
                                    .range(0.0..=10_000.0)
                                    .speed(0.1)
                                    .suffix(format!(" {}", u.short()))
                                    .width(field_w),
                            );
                            if r.changed() && (u.world_to_mm(v) - c.radii[i]).abs() > 1e-12 {
                                edit = Some(CornerEdit::Size(i, u.world_to_mm(v)));
                            }
                        }
                    });
                }
                ui.end_row();
            }
        });
    ui.checkbox(&mut app.corners_together, tr("toolbar.corners_together"));
    let mut relative = !c.fixed;
    if ui
        .add(
            egui::Checkbox::new(&mut relative, tr("toolbar.relative_corners"))
                .indeterminate(mix[5]),
        )
        .changed()
    {
        edit = Some(CornerEdit::Scaling(relative));
    }
    if let Some(e) = edit {
        edit_corners(app, e);
    }
}

/// The picture of a fill kind (0 none, 1 uniform, 2 gradient, 3 pattern,
/// 4 texture, 5 mesh, 6 procedural, 7 vector pattern, 8 bitmap pattern)
/// in a 16 x 16 square.
pub(crate) fn fill_kind_picture(painter: &egui::Painter, r: egui::Rect, kind: usize) {
    let edge = egui::Stroke::new(1.0, Tokens::icon());
    let sq = r.shrink(1.0);
    match kind {
        6 => {
            // An octagon of the procedural tiling, its flats on the edges.
            let s = sq.width();
            let k = s / (1.0 + std::f32::consts::SQRT_2) / 2.0;
            let (h, m) = (s / 2.0, sq.min);
            let at = |x: f32, y: f32| m + egui::vec2(x, y);
            let pts = vec![
                at(h - k, 0.0),
                at(h + k, 0.0),
                at(s, h - k),
                at(s, h + k),
                at(h + k, s),
                at(h - k, s),
                at(0.0, h + k),
                at(0.0, h - k),
            ];
            painter.add(egui::Shape::closed_line(
                pts,
                egui::Stroke::new(1.2, Tokens::icon()),
            ));
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
        }
        0 => {
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
            painter.line_segment(
                [sq.left_bottom(), sq.right_top()],
                egui::Stroke::new(1.3, egui::Color32::from_rgb(0xD0, 0x30, 0x30)),
            );
        }
        1 => {
            painter.rect_filled(sq, 0.0, Tokens::icon());
        }
        2 => {
            let mut mesh = egui::Mesh::default();
            let dark = Tokens::icon();
            let light = egui::Color32::WHITE;
            mesh.colored_vertex(sq.left_top(), dark);
            mesh.colored_vertex(sq.right_top(), light);
            mesh.colored_vertex(sq.right_bottom(), light);
            mesh.colored_vertex(sq.left_bottom(), dark);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(mesh);
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
        }
        3 => {
            let n = 4;
            let w = sq.width() / n as f32;
            for y in 0..n {
                for x in 0..n {
                    if (x + y) % 2 == 0 {
                        let cell = egui::Rect::from_min_size(
                            sq.min + egui::vec2(x as f32 * w, y as f32 * w),
                            egui::vec2(w, w),
                        );
                        painter.rect_filled(cell, 0.0, Tokens::icon());
                    }
                }
            }
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
        }
        4 => {
            // Speckles of a texture.
            for (x, y, rad) in [
                (3.0, 4.0, 1.6),
                (9.0, 3.0, 1.2),
                (12.0, 9.0, 1.8),
                (5.0, 11.0, 1.4),
                (8.5, 7.5, 1.0),
                (12.5, 13.0, 1.0),
            ] {
                painter.circle_filled(sq.min + egui::vec2(x, y), rad, Tokens::icon());
            }
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
        }
        7 | 8 => crate::ui::pattern_pick::draw_pattern_kind(painter, r, kind),
        _ => {
            painter.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Inside);
            for t in [1.0 / 3.0, 2.0 / 3.0] {
                let x = sq.left() + sq.width() * t;
                let y = sq.top() + sq.height() * t;
                painter.line_segment(
                    [egui::pos2(x, sq.top()), egui::pos2(x + 1.5, sq.bottom())],
                    egui::Stroke::new(0.9, Tokens::icon()),
                );
                painter.line_segment(
                    [egui::pos2(sq.left(), y), egui::pos2(sq.right(), y - 1.5)],
                    egui::Stroke::new(0.9, Tokens::icon()),
                );
            }
        }
    }
}

/// The fill type shown in the type row: `fill_kind`, with a pattern's
/// kind told apart (3 two-colour, 7 vector, 8 bitmap; 6 is the
/// procedural fill).
pub(crate) fn fill_kind_shown(fill: &Fill) -> usize {
    match fill {
        Fill::Pattern(Pattern::Vector { .. }) => 7,
        Fill::Pattern(Pattern::Bitmap { .. }) => 8,
        _ => tracedraw_core::patch::fill_kind(fill),
    }
}

/// The fill types of the type row, in order: none, uniform, gradient,
/// two-colour pattern, vector pattern, bitmap pattern, texture, mesh,
/// procedural.
pub(crate) const FILL_KINDS: [(usize, &str); 9] = [
    (0, "docker.fill_none"),
    (1, "docker.fill_uniform"),
    (2, "docker.fill_fountain"),
    (3, "docker.fill_pattern"),
    (7, "docker.fill_vector_pattern"),
    (8, "docker.fill_bitmap_pattern"),
    (4, "docker.fill_texture"),
    (5, "docker.fill_mesh"),
    (6, "docker.fill_procedural"),
];

fn fill_editor(ui: &mut Ui, fill: &mut Fill) -> bool {
    fill_editor_mixed(ui, fill, &FillMix::default(), &mut Vec::new(), None)
}

/// [`fill_editor`] for a selection whose fills differ as `mix` says: no
/// type is highlighted when the types differ (and no settings are shown
/// until one is picked), a uniform colour that differs shows no colour.
/// A choice that equals the value shown still applies to every object:
/// it is added to `touched`.
fn fill_editor_mixed(
    ui: &mut Ui,
    fill: &mut Fill,
    mix: &FillMix,
    touched: &mut Vec<FillField>,
    mut pickers: Option<&mut PatternPickers>,
) -> bool {
    let mut changed = false;
    let mut kind = fill_kind_shown(fill);
    let shown_kind = (!mix.kind).then_some(kind);
    // The kinds as pictures: none, uniform, gradient, two-colour, vector
    // and bitmap pattern, texture, mesh, procedural.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, n) in FILL_KINDS {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), egui::Sense::click());
            if shown_kind == Some(i) {
                ui.painter().rect_filled(rect, 2.0, Tokens::tool_active());
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 2.0, Tokens::tool_hover());
            }
            fill_kind_picture(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)),
                i,
            );
            if resp.rich_tip(tr(n)).clicked() && shown_kind != Some(i) {
                if kind == i {
                    // The type the first object has, picked for objects
                    // of other types: they all take its fill.
                    touched.push(FillField::All);
                }
                kind = i;
                changed = true;
            }
        }
    });
    if mix.kind && !changed {
        crate::ui::field::mixed_note(ui);
        return false;
    }
    if changed && fill_kind_shown(fill) != kind {
        let base = fill
            .preview_color()
            .unwrap_or(Color::cmyk_pct(0.0, 0.0, 0.0, 20.0));
        // A pattern keeps its placement when its kind changes.
        let placement = match fill {
            Fill::Pattern(p) => *p.placement(),
            _ => tracedraw_core::style::PatternPlacement::with_object(),
        };
        *fill = match kind {
            0 => Fill::None,
            1 => Fill::Solid(base),
            2 => Fill::linear(base, Color::WHITE, 0.0),
            3 => Fill::Pattern(Pattern::TwoColor {
                tile: PatternTile::Checker,
                front: base,
                back: Color::WHITE,
                size_mm: 10.0,
                placement,
            }),
            // A vector or bitmap pattern the drawing holds (the first), or
            // a bitmap pattern from a picture on the page; with none, the
            // way to make one (Object > Create > Pattern Fill, or a picture
            // file), the fill unchanged until then.
            7 | 8 => {
                let Some(pk) = pickers.as_deref_mut() else {
                    return false;
                };
                let lib = pk.library();
                let found = if kind == 7 {
                    lib.vector.first().cloned()
                } else {
                    lib.bitmap
                        .first()
                        .cloned()
                        .or_else(|| lib.picture_pattern(0))
                };
                match found {
                    Some(p) => Fill::Pattern(p.with_placement(placement)),
                    None => {
                        pk.action = Some(if kind == 7 {
                            PatternAction::CreateVector
                        } else if crate::files::WEB {
                            PatternAction::ImportBitmap
                        } else {
                            PatternAction::CreateBitmap
                        });
                        return false;
                    }
                }
            }
            4 => Fill::Texture(Texture {
                kind: TextureKind::Clouds,
                color_a: base,
                color_b: Color::WHITE,
                scale: 20.0,
                seed: 1,
            }),
            5 => Fill::Mesh(tracedraw_core::Mesh::new(
                tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 100.0),
                2,
                2,
                base,
            )),
            _ => Fill::Procedural(Procedural::new(ProceduralPattern::Octagons, base)),
        };
    }
    if !mix.kind && !mix.fields.is_empty() && !matches!(fill, Fill::Solid(_)) {
        crate::ui::field::mixed_note(ui);
    }
    match fill {
        Fill::None => {}
        Fill::Solid(c) if classic::active(ui.ctx()) && (mix.kind || !mix.has(FillField::All)) => {
            // The classic layout lays the picker open in the section.
            changed |= classic::inline_color(ui, c);
        }
        Fill::Solid(c) => {
            let mixed = !mix.kind && mix.has(FillField::All);
            if color_row_mixed(ui, &tr("docker.colour"), c, mixed) {
                changed = true;
                if mixed {
                    touched.push(FillField::All);
                }
            }
        }
        Fill::Fountain(f) => changed |= fountain_editor(ui, f),
        Fill::Pattern(p) => changed |= pattern_editor(ui, p, mix, touched, pickers),
        Fill::Texture(t) => changed |= texture_editor(ui, t),
        Fill::Procedural(p) => changed |= procedural_editor(ui, p),
        Fill::Mesh(m) => {
            ui.label(trf(
                "docker.mesh_n",
                &[("r", &m.rows.to_string()), ("c", &m.cols.to_string())],
            ));
            ui.horizontal(|ui| {
                ui.label(tr("docker.grid"));
                let (mut r, mut c) = (m.rows, m.cols);
                if ui
                    .add(crate::ui::field::NumField::new(&mut r).range(1..=50))
                    .changed()
                    || ui
                        .add(crate::ui::field::NumField::new(&mut c).range(1..=50))
                        .changed()
                {
                    // The colours stay where the old grid had them.
                    *m = m.regrid(r, c);
                    changed = true;
                }
            });
            changed |= ui
                .checkbox(&mut m.smooth, tr("docker.smooth_colour"))
                .changed();
            ui.label(
                egui::RichText::new(tr("docker.mesh_hint"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
    }
    changed
}

/// Stops drawn left to right as one mesh.
pub(crate) fn gradient_swatch(p: &egui::Painter, r: egui::Rect, stops: &[tracedraw_core::Stop]) {
    let mut mesh = egui::Mesh::default();
    for (i, st) in stops.iter().enumerate() {
        let [cr, cg, cb] = st.color.to_rgb8();
        let c = egui::Color32::from_rgb(cr, cg, cb);
        let x = r.left() + r.width() * st.pos.clamp(0.0, 1.0) as f32;
        mesh.colored_vertex(egui::pos2(x, r.top()), c);
        mesh.colored_vertex(egui::pos2(x, r.bottom()), c);
        if i > 0 {
            let a = (i as u32 - 1) * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Stops drawn bottom to top as one mesh.
fn gradient_swatch_up(p: &egui::Painter, r: egui::Rect, stops: &[tracedraw_core::Stop]) {
    let mut mesh = egui::Mesh::default();
    for (i, st) in stops.iter().enumerate() {
        let [cr, cg, cb] = st.color.to_rgb8();
        let c = egui::Color32::from_rgb(cr, cg, cb);
        let y = r.bottom() - r.height() * st.pos.clamp(0.0, 1.0) as f32;
        mesh.colored_vertex(egui::pos2(r.left(), y), c);
        mesh.colored_vertex(egui::pos2(r.right(), y), c);
        if i > 0 {
            let a = (i as u32 - 1) * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The i18n key of a fountain kind's short name.
pub fn fountain_kind_key(k: FountainKind) -> &'static str {
    match k {
        FountainKind::Linear => "fill.linear",
        FountainKind::Radial => "fill.radial",
        FountainKind::Conical => "fill.conical",
        FountainKind::Square => "fill.square",
        FountainKind::Diamond => "fill.diamond",
        FountainKind::Shaped => "fill.shaped",
        FountainKind::Points => "fill.points",
    }
}

fn fountain_editor(ui: &mut Ui, f: &mut Fountain) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("docker.type"));
        for k in FountainKind::ALL {
            if ui
                .selectable_label(f.kind == k, tr(fountain_kind_key(k)))
                .clicked()
                && f.kind != k
            {
                f.kind = k;
                changed = true;
            }
        }
    });
    // The whole run as it is drawn: repeats, mirror and inversion in.
    let (r, _) = ui.allocate_exact_size(
        egui::vec2(crate::ui::docker_form::fit_w(ui, 240.0), 14.0),
        egui::Sense::hover(),
    );
    gradient_swatch(ui.painter(), r, &f.resolved_stops());
    ui.painter().rect_stroke(
        r,
        2.0,
        egui::Stroke::new(1.0, crate::theme::Tokens::border()),
        egui::StrokeKind::Inside,
    );
    // Built-in gradients: a click replaces the stops.
    egui::CollapsingHeader::new(tr("docker.gradient_presets"))
        .id_salt("fountain_presets")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                // First, the current colours: the last fill colour picked
                // to the last outline colour picked.
                let (a, b) = ui
                    .data(|d| d.get_temp::<(Color, Color)>(current_colors_id()))
                    .unwrap_or((Color::BLACK, Color::WHITE));
                let current = vec![Stop::new(0.0, a), Stop::new(1.0, b)];
                let (r, resp) =
                    ui.allocate_exact_size(egui::vec2(34.0, 20.0), egui::Sense::click());
                gradient_swatch(ui.painter(), r, &current);
                let line = if resp.hovered() {
                    crate::theme::Tokens::ACCENT
                } else {
                    crate::theme::Tokens::border()
                };
                ui.painter().rect_stroke(
                    r,
                    2.0,
                    egui::Stroke::new(1.0, line),
                    egui::StrokeKind::Inside,
                );
                if resp.rich_tip(tr("grad.current_colors")).clicked() {
                    f.stops = current;
                    changed = true;
                }
                for (i, (key, _)) in crate::gradient_presets::PRESETS.iter().enumerate() {
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(34.0, 20.0), egui::Sense::click());
                    if let Some(stops) = crate::gradient_presets::stops(i) {
                        let angle = crate::gradient_presets::angle(i);
                        if angle.is_some() {
                            // Landscapes show ground at the bottom, sky on top.
                            gradient_swatch_up(ui.painter(), r, &stops);
                        } else {
                            gradient_swatch(ui.painter(), r, &stops);
                        }
                        let line = if resp.hovered() {
                            crate::theme::Tokens::ACCENT
                        } else {
                            crate::theme::Tokens::border()
                        };
                        ui.painter().rect_stroke(
                            r,
                            2.0,
                            egui::Stroke::new(1.0, line),
                            egui::StrokeKind::Inside,
                        );
                        if resp.rich_tip(tr(key)).clicked() {
                            f.stops = stops;
                            if let Some(a) = angle.filter(|_| f.kind == FountainKind::Linear) {
                                f.angle = a;
                            }
                            changed = true;
                        }
                    }
                }
            });
        });
    // Stops: position and colour, add after, remove (keep at least two).
    let mut remove = None;
    let mut insert = None;
    let n = f.stops.len();
    // The colour chosen on the drawing has its row marked (#5128).
    let chosen = ui
        .data(|d| d.get_temp::<Option<usize>>(egui::Id::new(crate::color_points::CHOSEN_STOP)))
        .flatten();
    for i in 0..n {
        let stop = &mut f.stops[i];
        let fill = if chosen == Some(i) {
            crate::theme::Tokens::tool_active()
        } else {
            egui::Color32::TRANSPARENT
        };
        egui::Frame::new().fill(fill).corner_radius(2.0).show(ui, |ui| ui.horizontal(|ui| {
            if crate::ui::color_picker::color_button(ui, &mut stop.color) {
                changed = true;
            }
            let mut pct = stop.pos * 100.0;
            if ui
                .add(
                    crate::ui::field::NumField::new(&mut pct)
                        .range(0.0..=100.0)
                        .suffix("%")
                        .speed(1.0),
                )
                .changed()
            {
                stop.pos = pct / 100.0;
                changed = true;
            }
            // The stop's opacity (#1200).
            let mut opacity = f64::from(stop.opacity) * 100.0;
            if ui
                .add(
                    crate::ui::field::NumField::new(&mut opacity)
                        .range(0.0..=100.0)
                        .suffix("%")
                        .speed(1.0)
                        .width(52.0),
                )
                .rich_tip(tr("docker.stop_opacity"))
                .changed()
            {
                stop.opacity = (opacity / 100.0).clamp(0.0, 1.0) as f32;
                changed = true;
            }
            if ui
                .small_button("+")
                .rich_tip(tr("docker.add_stop"))
                .clicked()
            {
                insert = Some(i);
            }
            if n > 2
                && ui
                    .small_button("x")
                    .rich_tip(tr("docker.remove_stop"))
                    .clicked()
            {
                remove = Some(i);
            }
        }));
    }
    // A `.ggr` gradient file replaces the stops (of this editor: the fill
    // and the outline each have one).
    let ggr_key = format!("fountain_ggr{:?}", ui.id());
    if ui
        .ibutton("docker.import_gradient")
        .rich_tip(tr("docker.import_gradient_tip"))
        .clicked()
    {
        crate::files::Dialog::new()
            .add_filter("GIMP gradient", &["ggr"])
            .pick_into(&ggr_key);
    }
    if let Some(path) = crate::files::take_picked(&ggr_key) {
        match crate::files::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| tracedraw_io::ggr::read(&text))
        {
            Ok(g) => {
                f.stops = g.stops;
                changed = true;
            }
            Err(e) => log::warn!("{}: {e}", path.display()),
        }
    }
    if let Some(i) = insert {
        let next = f.stops.get(i + 1).map(|s| s.pos).unwrap_or(1.0);
        let pos = (f.stops[i].pos + next) / 2.0;
        // The stops' own colour there (not the repeats or the inversion).
        let color = tracedraw_core::style::sample_stops(&f.sorted_stops(), pos);
        f.stops.insert(i + 1, Stop::new(pos, color));
        changed = true;
    }
    if let Some(i) = remove {
        f.stops.remove(i);
        changed = true;
    }
    if matches!(
        f.kind,
        FountainKind::Linear | FountainKind::Conical | FountainKind::Square | FountainKind::Diamond
    ) {
        changed |= ui
            .add(
                crate::ui::Slider::new(&mut f.angle, -180.0..=180.0)
                    .text(tr("docker.angle_lc"))
                    .suffix("°"),
            )
            .settled();
    }
    if !matches!(f.kind, FountainKind::Linear | FountainKind::Shaped) {
        ui.horizontal(|ui| {
            ui.label(tr("docker.centre_offset"));
            changed |= ui
                .add(
                    crate::ui::field::NumField::new(&mut f.offset.x)
                        .range(-1.0..=1.0)
                        .speed(0.01),
                )
                .changed();
            changed |= ui
                .add(
                    crate::ui::field::NumField::new(&mut f.offset.y)
                        .range(-1.0..=1.0)
                        .speed(0.01),
                )
                .changed();
        });
    }
    let mut pad = f.edge_pad * 100.0;
    if ui
        .add(
            crate::ui::Slider::new(&mut pad, 0.0..=49.0)
                .text(tr("docker.edge_pad"))
                .suffix("%"),
        )
        .settled()
    {
        f.edge_pad = pad / 100.0;
        changed = true;
    }
    changed |= fountain_spread_editor(ui, f);
    changed
}

/// The repeat mode and count, the bilinear mirror and the inversion.
fn fountain_spread_editor(ui: &mut Ui, f: &mut Fountain) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("docker.repeat"));
        for (m, key) in [
            (FountainRepeat::None, "docker.repeat_none"),
            (FountainRepeat::Repeat, "docker.repeat_sawtooth"),
            (FountainRepeat::Mirror, "docker.repeat_mirror"),
        ] {
            if ui.selectable_label(f.repeat == m, tr(key)).clicked() && f.repeat != m {
                f.repeat = m;
                if m != FountainRepeat::None && f.repeats < 2 {
                    f.repeats = 2;
                }
                changed = true;
            }
        }
    });
    if f.repeat != FountainRepeat::None {
        ui.horizontal(|ui| {
            ui.label(tr("docker.repeat_count"));
            changed |= ui
                .add(
                    crate::ui::field::NumField::new(&mut f.repeats)
                        .range(1..=Fountain::MAX_REPEATS),
                )
                .changed();
        });
    }
    ui.horizontal_wrapped(|ui| {
        changed |= ui
            .checkbox(&mut f.bilinear, tr("docker.bilinear"))
            .rich_tip(tr("docker.bilinear_tip"))
            .changed();
        changed |= ui
            .checkbox(&mut f.invert, tr("docker.invert_colours"))
            .rich_tip(tr("docker.invert_colours_tip"))
            .changed();
    });
    changed |= fountain_blend_editor(ui, f);
    changed
}

/// The step count a fountain gets when Steps is first ticked.
const FIRST_STEPS: u32 = 16;

/// The i18n key of a blend direction's name (the Blend effect's words).
pub fn blend_direction_key(how: ColorBlend) -> &'static str {
    match how {
        ColorBlend::Direct => "docker.blend_direct",
        ColorBlend::Clockwise => "docker.blend_clockwise",
        ColorBlend::CounterClockwise => "docker.blend_counterclockwise",
    }
}

/// The blend direction, the steps, sharp colours (#5192), the smooth
/// transition and the acceleration (#1208).
fn fountain_blend_editor(ui: &mut Ui, f: &mut Fountain) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("docker.blend_direction"))
            .rich_tip(tr("docker.blend_direction_tip"));
        for how in ColorBlend::ALL {
            if ui
                .selectable_label(f.blend_direction == how, tr(blend_direction_key(how)))
                .clicked()
                && f.blend_direction != how
            {
                f.blend_direction = how;
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        // Unticked, the fill is smooth; the count last used comes back
        // when it is ticked again.
        let mut stepped = f.stepped();
        let last_id = ui.id().with("fountain_steps");
        if ui
            .checkbox(&mut stepped, tr("docker.steps"))
            .rich_tip(tr("docker.fountain_steps_tip"))
            .changed()
        {
            if stepped {
                f.steps = ui
                    .data(|d| d.get_temp::<u32>(last_id))
                    .unwrap_or(FIRST_STEPS);
            } else {
                ui.data_mut(|d| d.insert_temp(last_id, f.band_count()));
                f.steps = Fountain::SMOOTH_STEPS;
            }
            changed = true;
        }
        if f.stepped() {
            let mut n = f.band_count();
            if ui
                .add(
                    crate::ui::field::NumField::new(&mut n)
                        .range(Fountain::MIN_STEPS..=Fountain::SMOOTH_STEPS - 1),
                )
                .changed()
            {
                f.steps = n;
                changed = true;
            }
        }
    });
    // Sharp: no blends, each colour up to a hard edge between two nodes,
    // which the midpoints and the acceleration move (#5192).
    changed |= ui
        .checkbox(&mut f.sharp, tr("docker.fountain_sharp"))
        .rich_tip(tr("docker.fountain_sharp_tip"))
        .changed();
    // The smooth transition eases blends, which a sharp fill has none of.
    ui.add_enabled_ui(!f.sharp, |ui| {
        changed |= ui
            .checkbox(&mut f.smooth, tr("docker.smooth_transition"))
            .rich_tip(tr("docker.smooth_transition_tip"))
            .changed();
    });
    changed |= ui
        .checkbox(&mut f.dither, tr("docker.fountain_dither"))
        .rich_tip(tr("docker.fountain_dither_tip"))
        .changed();
    ui.horizontal(|ui| {
        ui.label(tr("docker.fountain_acceleration"))
            .rich_tip(tr("docker.fountain_acceleration_tip"));
        changed |= ui
            .add(
                crate::ui::field::NumField::new(&mut f.acceleration)
                    .range(-Fountain::MAX_ACCELERATION..=Fountain::MAX_ACCELERATION),
            )
            .changed();
    });
    changed
}

/// The settings of a pattern fill: the tile (a two-colour tile and its
/// colours; a vector or bitmap pattern picked from the drawing's, with
/// `pickers`), then the placement every kind shares: tile size (with a
/// lock keeping the proportions), offset, rotation, skew, mirrored
/// tiles, row or column offset, Transform with object. Values that
/// differ across the selection (`mix`) show as mixed; a value set to
/// what a mixed field shows goes into `touched`.
pub(crate) fn pattern_editor(
    ui: &mut Ui,
    p: &mut Pattern,
    mix: &FillMix,
    touched: &mut Vec<FillField>,
    pickers: Option<&mut PatternPickers>,
) -> bool {
    use crate::ui::field::NumField;
    use crate::ui::pattern_pick::{draw_lock, draw_mirror, draw_shift, picture_button};
    use tracedraw_core::style::TileShift;
    let mut changed = false;
    match p {
        Pattern::TwoColor {
            tile, front, back, ..
        } => {
            crate::ui::keynav::ComboBox::from_label(tr("docker.tile"))
                .selected_text(pattern_tile_name(*tile))
                .show_ui(ui, |ui| {
                    for t in PatternTile::ALL {
                        if ui
                            .selectable_label(*tile == t, pattern_tile_name(t))
                            .clicked()
                        {
                            *tile = t;
                            changed = true;
                        }
                    }
                });
            changed |= color_row(ui, &tr("docker.front"), front);
            changed |= color_row(ui, &tr("docker.back"), back);
        }
        Pattern::Bitmap {
            width_px,
            height_px,
            ..
        } => {
            ui.label(trf(
                "docker.bitmap_tile_n",
                &[("w", &width_px.to_string()), ("h", &height_px.to_string())],
            ));
        }
        Pattern::Vector { shapes, .. } => {
            ui.label(trf(
                "docker.vector_tile_n",
                &[("n", &shapes.len().to_string())],
            ));
        }
    }
    // The drawing's patterns of this kind, and the ways to a new one.
    if let (Some(pk), false) = (pickers, matches!(p, Pattern::TwoColor { .. })) {
        let vector = matches!(p, Pattern::Vector { .. });
        let placement = *p.placement();
        let mut pick: Option<Pattern> = None;
        let mut action = None;
        {
            // The drawing is walked only while the list is open, not on
            // every frame the panel shows a pattern.
            crate::ui::keynav::ComboBox::from_id_salt("pattern_pick")
                .selected_text(tr("docker.pattern_pick"))
                .width(crate::ui::docker_form::fit_w(ui, 220.0))
                .show_ui(ui, |ui| {
                    let lib = pk.library();
                    let list = if vector { &lib.vector } else { &lib.bitmap };
                    let current = lib.position(p);
                    for (i, lp) in list.iter().enumerate() {
                        let name = crate::ui::pattern_pick::pattern_name(lp, i);
                        if ui.selectable_label(current == Some(i), name).clicked()
                            && current != Some(i)
                        {
                            pick = Some(lp.clone());
                        }
                    }
                    if !vector {
                        for (i, (w, h, _, _)) in lib.pictures.iter().enumerate() {
                            let name = trf(
                                "docker.pattern_from_picture",
                                &[("w", &w.to_string()), ("h", &h.to_string())],
                            );
                            if ui.selectable_label(false, name).clicked() {
                                pick = lib.picture_pattern(i);
                            }
                        }
                    }
                    ui.separator();
                    if ui
                        .iselectable(false, "docker.pattern_new")
                        .rich_tip(tr("docker.pattern_new_tip"))
                        .clicked()
                    {
                        action = Some(if vector {
                            PatternAction::CreateVector
                        } else {
                            PatternAction::CreateBitmap
                        });
                    }
                    if !vector
                        && ui
                            .iselectable(false, "docker.pattern_import")
                            .rich_tip(tr("docker.pattern_import_tip"))
                            .clicked()
                    {
                        action = Some(PatternAction::ImportBitmap);
                    }
                    // A folder of pictures to take tiles from (#3323).
                    if !vector {
                        if let Some(dir) = pk.folder.clone() {
                            ui.separator();
                            let name = dir
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| dir.display().to_string());
                            ui.label(trf("docker.pattern_folder_n", &[("f", &name)]))
                                .rich_tip(dir.display().to_string());
                            if let Some(f) = crate::ui::pattern_pick::folder_rows(ui, &dir) {
                                pk.file = Some(f);
                            }
                        }
                        let can = matches!(
                            crate::files::FolderUse::PatternFolder.action(),
                            crate::files::FolderAction::PickFolder(_)
                        );
                        let tip = crate::files::FolderUse::PatternFolder
                            .tip()
                            .unwrap_or("docker.pattern_folder_tip");
                        if ui
                            .add_enabled(
                                can,
                                crate::ui::btn_icons::Ib::selectable(false, "docker.pattern_folder"),
                            )
                            .rich_tip(tr(tip))
                            .clicked()
                        {
                            action = Some(PatternAction::ChooseFolder);
                        }
                    }
                });
        }
        if let Some(np) = pick {
            *p = np.with_placement(placement);
            changed = true;
            touched.push(FillField::All);
        }
        if action.is_some() {
            pk.action = action;
        }
    }

    // The placement, shared by every kind.
    let differs = |f: FillField| mix.fields.contains(&f);
    let mut pl = *p.placement();
    fn field<'v>(
        v: &'v mut f64,
        mixed: bool,
        range: std::ops::RangeInclusive<f64>,
        suffix: &str,
    ) -> NumField<'v, f64> {
        NumField::new(v)
            .range(range)
            .speed(0.1)
            .max_decimals(2)
            .suffix(suffix)
            .width(58.0)
            .mixed(mixed)
    }
    fn mm(v: &mut f64, mixed: bool) -> NumField<'_, f64> {
        field(v, mixed, -10000.0..=10000.0, " mm").unit_mm(1.0)
    }
    let lock_id = ui.id().with("pattern_wh_lock");
    let mut locked = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(lock_id))
        .unwrap_or(true);
    let size = p.tile_size();
    let (mut w, mut h) = (size.width, size.height);
    let size_mixed = differs(FillField::TileSize);
    // The long labels (tile size, row or column offset) take a line of
    // their own so the fields fit the panel in every language.
    ui.label(tr("docker.tile_size"));
    ui.horizontal(|ui| {
        let wr = ui
            .add(mm(&mut w, size_mixed).prefix(tr("docker.w")))
            .rich_tip(tr("docker.tile_width"));
        let hr = ui
            .add(mm(&mut h, size_mixed).prefix(tr("docker.h")))
            .rich_tip(tr("docker.tile_height"));
        if picture_button(ui, locked, &tr("docker.tile_lock_tip"), |p, r| {
            draw_lock(p, r, locked)
        }) {
            locked = !locked;
            ui.ctx().data_mut(|d| d.insert_temp(lock_id, locked));
        }
        if wr.changed() || hr.changed() {
            let (ow, oh) = (size.width.max(1e-9), size.height.max(1e-9));
            if locked && wr.changed() {
                h = (w * oh / ow).max(Pattern::MIN_TILE_MM);
            } else if locked && hr.changed() {
                w = (h * ow / oh).max(Pattern::MIN_TILE_MM);
            }
            let w = w.max(Pattern::MIN_TILE_MM);
            let h = h.max(Pattern::MIN_TILE_MM);
            p.set_tile_size(tracedraw_core::geometry::Size::new(w, h));
            pl = *p.placement();
            changed = true;
            if size_mixed {
                touched.push(FillField::TileSize);
            }
        }
    });
    let offset_mixed = differs(FillField::TileOffset);
    ui.horizontal(|ui| {
        ui.label(tr("docker.offset"));
        let xr = ui
            .add(mm(&mut pl.offset_x, offset_mixed).prefix(tr("docker.x")))
            .rich_tip(tr("docker.tile_offset_x_tip"));
        let yr = ui
            .add(mm(&mut pl.offset_y, offset_mixed).prefix(tr("docker.y")))
            .rich_tip(tr("docker.tile_offset_y_tip"));
        if xr.changed() || yr.changed() {
            changed = true;
            if offset_mixed {
                touched.push(FillField::TileOffset);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(tr("docker.rotation"));
        let rot_mixed = differs(FillField::TileRotation);
        if ui
            .add(field(&mut pl.rotation, rot_mixed, -360.0..=360.0, "\u{b0}"))
            .rich_tip(tr("docker.tile_rotation_tip"))
            .changed()
        {
            changed = true;
            if rot_mixed {
                touched.push(FillField::TileRotation);
            }
        }
        ui.label(tr("docker.skew"));
        let skew_mixed = differs(FillField::TileSkew);
        if ui
            .add(field(&mut pl.skew, skew_mixed, -89.0..=89.0, "\u{b0}"))
            .rich_tip(tr("docker.tile_skew_tip"))
            .changed()
        {
            changed = true;
            if skew_mixed {
                touched.push(FillField::TileSkew);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(tr("docker.mirror_tiles"));
        let mirror_mixed = differs(FillField::TileMirror);
        if picture_button(
            ui,
            pl.mirror_horizontal && !mirror_mixed,
            &tr("docker.mirror_horizontal_tip"),
            |p, r| draw_mirror(p, r, false),
        ) {
            pl.mirror_horizontal = !pl.mirror_horizontal;
            changed = true;
            if mirror_mixed {
                touched.push(FillField::TileMirror);
            }
        }
        if picture_button(
            ui,
            pl.mirror_vertical && !mirror_mixed,
            &tr("docker.mirror_vertical_tip"),
            |p, r| draw_mirror(p, r, true),
        ) {
            pl.mirror_vertical = !pl.mirror_vertical;
            changed = true;
            if mirror_mixed {
                touched.push(FillField::TileMirror);
            }
        }
    });
    ui.label(tr("docker.row_column_offset"));
    ui.horizontal(|ui| {
        let shift_mixed = differs(FillField::TileShift);
        for (kind, tip) in [
            (TileShift::Row, "docker.row_offset_tip"),
            (TileShift::Column, "docker.column_offset_tip"),
        ] {
            if picture_button(ui, pl.shift == kind && !shift_mixed, &tr(tip), |p, r| {
                draw_shift(p, r, kind == TileShift::Column)
            }) && (pl.shift != kind || shift_mixed)
            {
                pl.shift = kind;
                changed = true;
                if shift_mixed {
                    touched.push(FillField::TileShift);
                }
            }
        }
        if ui
            .add(field(&mut pl.shift_percent, shift_mixed, 0.0..=100.0, " %"))
            .rich_tip(tr("docker.row_column_offset_tip"))
            .changed()
        {
            changed = true;
            if shift_mixed {
                touched.push(FillField::TileShift);
            }
        }
    });
    // Rows (columns) lying over one another: hexagonal tiles interlock.
    ui.horizontal(|ui| {
        let shift_mixed = differs(FillField::TileShift);
        ui.label(tr("docker.tile_overlap"));
        if ui
            .add(field(
                &mut pl.overlap_percent,
                shift_mixed,
                0.0..=90.0,
                " %",
            ))
            .rich_tip(tr("docker.tile_overlap_tip"))
            .changed()
        {
            changed = true;
            if shift_mixed {
                touched.push(FillField::TileShift);
            }
        }
    });
    let two_mixed = differs(FillField::TransformWithObject);
    let mut with_object = pl.transform_with_object && !two_mixed;
    if ui
        .checkbox(&mut with_object, tr("docker.transform_with_object"))
        .rich_tip(tr("docker.transform_with_object_tip"))
        .changed()
    {
        pl.transform_with_object = with_object;
        changed = true;
        if two_mixed {
            touched.push(FillField::TransformWithObject);
        }
    }
    if pl != *p.placement() {
        *p.placement_mut() = pl.sanitized();
    }
    changed
}

/// The colours a holographic texture starts with: the dark of the foil's
/// shadows and the silver of its highlights.
pub(crate) const HOLO_DARK: Color = Color::Rgb {
    r: 28.0 / 255.0,
    g: 30.0 / 255.0,
    b: 44.0 / 255.0,
};
pub(crate) const HOLO_LIGHT: Color = Color::Rgb {
    r: 236.0 / 255.0,
    g: 238.0 / 255.0,
    b: 242.0 / 255.0,
};

pub(crate) fn texture_editor(ui: &mut Ui, t: &mut Texture) -> bool {
    let mut changed = false;
    // Six kinds: the row wraps in a narrow docker.
    ui.horizontal_wrapped(|ui| {
        for (k, n) in [
            (TextureKind::Clouds, "texture.clouds"),
            (TextureKind::Marble, "texture.marble"),
            (TextureKind::Noise, "texture.noise"),
            (TextureKind::Wood, "texture.wood"),
            (TextureKind::Holographic, "texture.holographic"),
            (TextureKind::HoloGlitter, "texture.holo_glitter"),
        ] {
            if ui.selectable_label(t.kind == k, tr(n)).clicked() && t.kind != k {
                // A holographic texture starts as a dark foil with silver
                // highlights, which is what makes the rainbow read as foil.
                if k.is_holographic() && !t.kind.is_holographic() {
                    t.color_a = HOLO_DARK;
                    t.color_b = HOLO_LIGHT;
                }
                t.kind = k;
                changed = true;
            }
        }
    });
    changed |= color_row(ui, &tr("docker.colour_a"), &mut t.color_a);
    changed |= color_row(ui, &tr("docker.colour_b"), &mut t.color_b);
    changed |= ui
        .add(
            crate::ui::Slider::new(&mut t.scale, 1.0..=200.0)
                .text(tr("docker.scale_mm"))
                .logarithmic(true),
        )
        .settled();
    ui.horizontal(|ui| {
        ui.label(tr("docker.seed"));
        changed |= ui
            .add(crate::ui::field::NumField::new(&mut t.seed))
            .changed();
        if ui.small_button(tr("docker.regenerate")).clicked() {
            t.seed = t.seed.wrapping_add(1);
            changed = true;
        }
    });
    changed
}

/// The i18n key of a built-in two-colour pattern tile's name.
pub fn pattern_tile_key(t: PatternTile) -> &'static str {
    match t {
        PatternTile::Checker => "pattern_tile.checker",
        PatternTile::Dots => "pattern_tile.dots",
        PatternTile::Stripes => "pattern_tile.stripes",
        PatternTile::DiagonalStripes => "pattern_tile.diagonal_stripes",
        PatternTile::Grid => "pattern_tile.grid",
        PatternTile::Bricks => "pattern_tile.bricks",
        PatternTile::Crosshatch => "pattern_tile.crosshatch",
        PatternTile::Waves => "pattern_tile.waves",
    }
}

/// A built-in two-colour pattern tile's name in the interface language.
pub fn pattern_tile_name(t: PatternTile) -> String {
    tr(pattern_tile_key(t))
}

/// The i18n key of a procedural pattern's name.
pub fn procedural_pattern_key(p: ProceduralPattern) -> &'static str {
    match p {
        ProceduralPattern::Octagons => "procedural.octagons",
        ProceduralPattern::Triangles => "procedural.triangles",
        ProceduralPattern::Bricks => "procedural.bricks",
        ProceduralPattern::Honeycomb => "procedural.honeycomb",
        ProceduralPattern::Crosshatch => "procedural.crosshatch",
        ProceduralPattern::Dots => "procedural.dots",
        ProceduralPattern::Waves => "procedural.waves",
        ProceduralPattern::Spirals => "procedural.spirals",
        ProceduralPattern::Speckle => "procedural.speckle",
    }
}

/// The procedural fill's editor: the pattern list by name, a preview of
/// four tiles (the renderer's picture of the tile paths, kept until the
/// fill changes), the numbers the pattern uses, then the foreground and
/// the background colour. A slider reports its change when the drag ends,
/// so a drag is one undo step.
pub(crate) fn procedural_editor(ui: &mut Ui, p: &mut Procedural) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt("procedural_pattern")
        .selected_text(tr(procedural_pattern_key(p.pattern)))
        .show_ui(ui, |ui| {
            for k in ProceduralPattern::ALL {
                if ui
                    .selectable_label(p.pattern == k, tr(procedural_pattern_key(k)))
                    .clicked()
                    && p.pattern != k
                {
                    p.pattern = k;
                    changed = true;
                }
            }
        })
        .response
        .rich_tip(tr("docker.proc_pattern"));
    // Two tiles each way, the box in the tile's proportions.
    let tile = tracedraw_core::procedural::procedural_tile(p);
    let (tw, th) = (tile.size.width.max(1e-6), tile.size.height.max(1e-6));
    let ratio = (th / tw).clamp(0.5, 2.0) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0 * ratio), egui::Sense::hover());
    crate::ui::edit_fill::draw_fill_in(
        ui,
        rect,
        &Fill::Procedural(p.clone()),
        tracedraw_core::geometry::Rect::new(0.0, 0.0, 2.0 * tw, 2.0 * th),
        egui::Id::new("procedural_editor_preview_tex"),
    );
    let q = &mut p.params;
    for param in p.pattern.params() {
        match param {
            ProceduralParam::Size => {
                changed |= ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(
                            &mut q.size_mm,
                            ProceduralParams::MIN_SIZE_MM..=ProceduralParams::MAX_SIZE_MM,
                        )
                        .text(tr("docker.tile_size_mm"))
                        .logarithmic(true),
                    ))
                    .drag_stopped();
            }
            ProceduralParam::LineWidth => {
                changed |= ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(
                            &mut q.line_width_mm,
                            ProceduralParams::MIN_LINE_WIDTH_MM..=10.0,
                        )
                        .text(tr("docker.line_width_mm"))
                        .logarithmic(true),
                    ))
                    .drag_stopped();
            }
            ProceduralParam::Share => {
                let mut pct = q.share * 100.0;
                if ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(&mut pct, 0.0..=ProceduralParams::MAX_SHARE * 100.0)
                            .text(tr("docker.cover_pct")),
                    ))
                    .drag_stopped()
                {
                    q.share = pct / 100.0;
                    changed = true;
                }
            }
            ProceduralParam::Amplitude => {
                let mut pct = q.amplitude * 100.0;
                if ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(&mut pct, 0.0..=ProceduralParams::MAX_AMPLITUDE * 100.0)
                            .text(tr("docker.amplitude_pct")),
                    ))
                    .drag_stopped()
                {
                    q.amplitude = pct / 100.0;
                    changed = true;
                }
            }
            ProceduralParam::Turns => {
                changed |= ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(&mut q.turns, 0.5..=ProceduralParams::MAX_TURNS)
                            .text(tr("docker.turns")),
                    ))
                    .drag_stopped();
            }
            ProceduralParam::Density => {
                changed |= ui
                    .add(crate::ui::Rail(
                        egui::Slider::new(&mut q.density, 1.0..=ProceduralParams::MAX_DENSITY)
                            .text(tr("docker.specks"))
                            .logarithmic(true),
                    ))
                    .drag_stopped();
            }
            ProceduralParam::Seed => {
                ui.horizontal(|ui| {
                    ui.label(tr("docker.seed"));
                    changed |= ui
                        .add(crate::ui::field::NumField::new(&mut p.seed))
                        .changed();
                    if ui.small_button(tr("docker.regenerate")).clicked() {
                        p.seed = p.seed.wrapping_add(1);
                        changed = true;
                    }
                });
            }
        }
    }
    changed |= color_row(ui, &tr("docker.foreground"), &mut p.foreground);
    ui.horizontal(|ui| {
        let mut has = p.background.is_some();
        if ui.checkbox(&mut has, tr("docker.background")).changed() {
            p.background = has.then_some(Color::WHITE);
            changed = true;
        }
        if let Some(bg) = p.background.as_mut() {
            changed |= crate::ui::color_picker::color_button(ui, bg);
        }
    });
    changed
}

/// An arrowhead's name in the interface's language (#4932: the built-in
/// heads were listed in English whatever the language); a drawn head
/// keeps the name it was given.
pub(crate) fn arrowhead_name(a: &Arrowhead) -> String {
    let key = match a {
        Arrowhead::None => "docker.arrowhead_none",
        Arrowhead::Arrow => "docker.arrowhead_arrow",
        Arrowhead::OpenArrow => "docker.arrowhead_open_arrow",
        Arrowhead::Circle => "docker.arrowhead_circle",
        Arrowhead::Square => "docker.arrowhead_square",
        Arrowhead::Bar => "docker.arrowhead_bar",
        Arrowhead::Diamond => "docker.arrowhead_diamond",
        Arrowhead::Custom { name, .. } => return name.clone(),
    };
    tr(key)
}

/// The size of one end's arrowhead (a percentage of the preset head),
/// beside its list in Properties: typed, dragged, or stepped with the
/// mouse wheel over the box (#5097). Greyed with no head at that end.
/// True when it changed.
fn arrow_size_field(ui: &mut Ui, s: &mut Stroke, end: bool, mix: &StrokeMix) -> bool {
    let field = if end {
        StrokeField::EndHead
    } else {
        StrokeField::StartHead
    };
    let has_head = if end {
        s.end_arrow != Arrowhead::None
    } else {
        s.start_arrow != Arrowhead::None
    };
    let mut size = if end { s.end_head.size } else { s.start_head.size };
    let r = ui
        .add_enabled(
            has_head,
            crate::ui::field::NumField::new(&mut size)
                .range(tracedraw_core::ArrowheadPlacement::SIZE_RANGE)
                .suffix("%")
                .speed(1.0)
                .max_decimals(0)
                .width(52.0)
                .mixed(mix.has(field)),
        )
        .rich_tip(tr("docker.arrow_size_tip"));
    if !r.changed() {
        return false;
    }
    if end {
        s.end_head.size = size;
    } else {
        s.start_head.size = size;
        if s.share_arrowheads {
            s.share_start_head();
        }
    }
    true
}

/// Where an open arrowhead list `id` leaves the head under the pointer
/// for the frame (#5097).
fn arrow_hover_id(id: &str) -> egui::Id {
    egui::Id::new(("arrow_hover", id))
}

/// The arrowhead the Properties docker's open list points at this frame:
/// its end (true: the line's end) and the head, `Some((end, None))` with
/// the list open and no head under the pointer; `None` with no list open.
fn arrow_list_pointed(ui: &Ui) -> Option<(bool, Option<Arrowhead>)> {
    ["Start", "End", "ClassicStart", "ClassicEnd"]
        .iter()
        .find_map(|id| {
            ui.data_mut(|d| d.remove_temp::<Option<Arrowhead>>(arrow_hover_id(id)))
                .map(|h| (id.ends_with("End"), h))
        })
}

static ARROWS_DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Customization > Appearance > Arrowheads drawn: the Outline panel's and
/// the Arrowhead editor's head lists draw the heads (#3879).
pub fn set_arrows_drawn(on: bool) {
    ARROWS_DRAWN.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The outline of a head of its own kind (a user-made one, or one of
/// "More arrowheads") fitted in `rect`, the tip to the right at the end
/// of a line from the left: the closed pieces, and where the line ends
/// (#5625). `None` for a preset or an empty head.
pub(crate) fn drawn_head(
    head: &Arrowhead,
    rect: egui::Rect,
) -> Option<(Vec<Vec<egui::Pos2>>, egui::Pos2)> {
    use tracedraw_core::geometry::{PathEl, Shape as _};
    let Arrowhead::Custom { path, .. } = head else {
        return None;
    };
    let b = path.bounding_box();
    if !(b.width().is_finite() && b.height().is_finite()) || path.elements().is_empty() {
        return None;
    }
    let room_w = f64::from(rect.width()) * 0.55;
    let room_h = f64::from(rect.height()) - 6.0;
    let scale = (room_w / b.width().max(0.25)).min(room_h / b.height().max(0.25));
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    // The head's far side 5 px from the right; the line's end (the
    // head's origin) where that puts it.
    let ox = f64::from(rect.right()) - 5.0 - b.x1 * scale;
    let oy = f64::from(rect.center().y) + (b.y0 + b.y1) / 2.0 * scale;
    let at = |q: tracedraw_core::geometry::Point| {
        egui::pos2((ox + q.x * scale) as f32, (oy - q.y * scale) as f32)
    };
    let mut pieces: Vec<Vec<egui::Pos2>> = Vec::new();
    tracedraw_core::geometry::flatten(path, 0.02, &mut |el| match el {
        PathEl::MoveTo(q) => pieces.push(vec![at(q)]),
        PathEl::LineTo(q) => {
            if let Some(piece) = pieces.last_mut() {
                piece.push(at(q));
            }
        }
        _ => {}
    });
    pieces.retain(|piece| piece.len() >= 3);
    if pieces.is_empty() {
        return None;
    }
    let end = egui::pos2((ox as f32).clamp(rect.left() + 8.0, rect.right()), rect.center().y);
    Some((pieces, end))
}

/// A row of an arrowhead list with the head drawn on a line, as wide as
/// the list; its name is the tip (#5625).
fn drawn_head_row(ui: &mut Ui, selected: bool, head: &Arrowhead, name: &str) -> egui::Response {
    let size = egui::vec2(ui.available_width().max(72.0), ui.spacing().interact_size.y);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&r, selected);
        if selected || r.hovered() {
            ui.painter().rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
        }
        let ink = visuals.text_color();
        if let Some((pieces, end)) = drawn_head(head, rect) {
            ui.painter().line_segment(
                [egui::pos2(rect.left() + 5.0, rect.center().y), end],
                egui::Stroke::new(1.5, ink),
            );
            for piece in pieces {
                let mut mesh = egui::Mesh::default();
                for q in &piece {
                    mesh.colored_vertex(*q, ink);
                }
                for [i, j, k] in crate::ui::icon_paint::triangulate(&piece) {
                    mesh.add_triangle(i as u32, j as u32, k as u32);
                }
                ui.painter().add(egui::Shape::mesh(mesh));
            }
        } else {
            ui.painter().text(
                rect.left_center() + egui::vec2(5.0, 0.0),
                egui::Align2::LEFT_CENTER,
                name,
                egui::TextStyle::Button.resolve(ui.style()),
                ink,
            );
        }
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
    r.on_hover_text(name)
}

pub(crate) fn arrow_combo(
    ui: &mut Ui,
    id: &str,
    label: &str,
    a: &mut Arrowhead,
    custom: &[Arrowhead],
    mixed: bool,
) -> bool {
    let mut changed = false;
    // The heads drawn as the top toolbar draws them, the name as the
    // tip, when Customization > Appearance asks for it (#3879).
    let drawn = ARROWS_DRAWN.load(std::sync::atomic::Ordering::Relaxed);
    let face = |k: &Arrowhead| {
        if drawn {
            crate::ui::propbar::arrow_label(k)
        } else {
            arrowhead_name(k)
        }
    };
    // Without a label (the classic Properties layout puts an arrow
    // picture before it) the list shows the arrowhead's name alone.
    let shown = match (label.is_empty(), mixed) {
        (true, true) => String::new(),
        (true, false) => face(a),
        (false, true) => format!("{label}:"),
        (false, false) => format!("{label}: {}", face(a)),
    };
    let tip = if id.to_lowercase().ends_with("end") {
        "toolbar.end_arrow"
    } else {
        "toolbar.start_arrow"
    };
    let mut pointed: Option<Option<Arrowhead>> = None;
    crate::ui::keynav::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            let mut hovered = None;
            for k in Arrowhead::ALL {
                let mut r = ui.selectable_label(!mixed && *a == k, face(&k));
                if drawn {
                    r = r.on_hover_text(arrowhead_name(&k));
                }
                if r.hovered() {
                    hovered = Some(k.clone());
                }
                if r.clicked() {
                    *a = k;
                    changed = true;
                }
            }
            for (i, k) in custom.iter().enumerate() {
                let name = if k.name().is_empty() {
                    trf("docker.custom_arrowhead_n", &[("n", &(i + 1).to_string())])
                } else {
                    k.name().to_string()
                };
                // Drawn, a head of its own shows its real outline, not
                // its name (#5625).
                let r = if drawn {
                    drawn_head_row(ui, !mixed && a == k, k, &name)
                } else {
                    ui.selectable_label(!mixed && a == k, name)
                };
                if r.hovered() {
                    hovered = Some(k.clone());
                }
                if r.clicked() {
                    *a = k.clone();
                    changed = true;
                    if drawn {
                        ui.close();
                    }
                }
            }
            pointed = Some(hovered);
        })
        .response
        .rich_tip(crate::ui::tips::keyed(tip));
    // While the list is open, the head under the pointer, for the
    // Properties docker to show it on the selection (#5097).
    if let Some(h) = pointed {
        ui.data_mut(|d| d.insert_temp(arrow_hover_id(id), h));
    }
    changed
}

/// An outline's paint as a fill: its own fill, or its colour as a
/// uniform fill.
fn outline_paint_of(s: &Stroke) -> Fill {
    match s.fill.as_deref() {
        Some(f) if !matches!(f, Fill::None | Fill::Solid(_)) => f.clone(),
        _ => Fill::Solid(s.color),
    }
}

/// Give an outline the paint chosen in its fill editor: a uniform paint
/// becomes its colour, the other kinds its own fill. True when the
/// paint is none (the outline goes).
fn set_outline_paint(s: &mut Stroke, paint: Fill) -> bool {
    match paint {
        Fill::None => true,
        Fill::Solid(c) => {
            s.color = c;
            s.fill = None;
            false
        }
        other => {
            s.fill = Some(Box::new(other));
            false
        }
    }
}

fn outline_editor(
    ui: &mut Ui,
    stroke: &mut Option<Stroke>,
    lib: &crate::ui::line_style::OutlineLib,
) -> bool {
    outline_editor_mixed(ui, stroke, lib, &StrokeMix::default(), &mut Vec::new(), false)
}

/// The outline width the Hairline box stands for: hairline itself, or no
/// width at all (files that write a hairline as 0).
fn is_hairline_width(width: f64) -> bool {
    width <= 1e-9 || (width - Stroke::HAIRLINE).abs() <= 1e-9
}

/// [`outline_editor`] for a selection whose outlines differ as `mix`
/// says: a value that differs shows empty (no colour, an empty width box,
/// no button highlighted, a check box neither on nor off). Every control
/// the user sets adds its field to `touched`, so a value chosen in a
/// mixed control applies to every object even when it equals the one
/// shown. With `live` the width slider reports each step of a drag (the
/// caller applies them as one undo step); without, only its release.
fn outline_editor_mixed(
    ui: &mut Ui,
    stroke: &mut Option<Stroke>,
    lib: &crate::ui::line_style::OutlineLib,
    mix: &StrokeMix,
    touched: &mut Vec<StrokeField>,
    live: bool,
) -> bool {
    let custom = lib.arrows.as_slice();
    let mut changed = false;
    let mut has = stroke.is_some();
    if ui
        .add(egui::Checkbox::new(&mut has, tr("docker.outline")).indeterminate(mix.presence))
        .rich_tip(crate::ui::tips::keyed("docker.outline"))
        .changed()
    {
        *stroke = if has {
            // Black in the drawing's primary colour mode.
            Some(Stroke {
                color: lib.black,
                ..Stroke::default()
            })
        } else {
            None
        };
        changed = true;
    }
    let mut remove = false;
    if let Some(s) = stroke.as_mut() {
        // The outline's paint offers every kind a fill does, with the
        // same editors: none takes the outline away, uniform is its
        // colour, the others its own fill.
        group_heading(ui, "docker.group_appearance");
        let mut paint = outline_paint_of(s);
        let paint_mix = if mix.has(StrokeField::Paint) {
            FillMix {
                kind: false,
                fields: vec![FillField::All],
            }
        } else {
            FillMix::default()
        };
        let mut paint_touched = Vec::new();
        let edited = ui
            .push_id("outline_paint", |ui| {
                fill_editor_mixed(ui, &mut paint, &paint_mix, &mut paint_touched, None)
            })
            .inner;
        if edited {
            changed = true;
            touched.push(StrokeField::Paint);
            remove = set_outline_paint(s, paint);
        }
        // A gradient can run along the line instead of across it.
        if !remove && matches!(s.fill.as_deref(), Some(Fill::Fountain(_))) {
            let along_mixed = mix.has(StrokeField::Paint);
            if ui
                .add(
                    egui::Checkbox::new(&mut s.fill_along, tr("docker.outline_fill_along"))
                        .indeterminate(along_mixed),
                )
                .rich_tip(crate::ui::tips::keyed("docker.outline_fill_along"))
                .changed()
            {
                changed = true;
                touched.push(StrokeField::Paint);
            }
        }
    }
    if remove {
        *stroke = None;
    }
    if let Some(s) = stroke {
        let width_mixed = mix.has(StrokeField::Width);
        // Hairline is its own width: a width the wheel or the box takes
        // below it keeps the slider and the box, so the wheel can turn it
        // back up (#5974: the box went away under the pointer).
        let mut hair = is_hairline_width(s.width);
        if ui
            .add(egui::Checkbox::new(&mut hair, tr("docker.hairline")).indeterminate(width_mixed))
            .rich_tip(crate::ui::tips::keyed("docker.hairline"))
            .changed()
        {
            s.width = if hair { Stroke::HAIRLINE } else { 0.5 };
            touched.push(StrokeField::Width);
            changed = true;
        }
        if !hair || width_mixed {
            // The slider applies as it is dragged, one undo step (#3823);
            // the box takes any width typed (Enter or leaving it applies).
            ui.horizontal(|ui| {
                let width_tip =
                    crate::ui::tips::pair("toolbar.outline_width", "docker.outline_width_desc");
                prop_label(ui, "fxp.width");
                let r = ui
                    .add(
                        crate::ui::Slider::new(&mut s.width, 0.1..=25.0)
                            .logarithmic(true)
                            .show_value(false)
                            // The width box and the unit list after it.
                            .reserve(150.0),
                    )
                    .rich_tip(width_tip.clone());
                let mut w = r.settled() || (live && r.changed());
                // The width in the outline unit; the model keeps mm.
                let u = lib.units;
                let mut v = u.from_mm(s.width);
                if ui
                    .add(
                        crate::ui::field::NumField::new(&mut v)
                            .range(u.from_mm(0.001)..=u.from_mm(1000.0))
                            .unit_mm(u.mm())
                            .max_decimals(4)
                            .width(56.0)
                            .mixed(width_mixed),
                    )
                    .rich_tip(width_tip)
                    .changed()
                {
                    s.width = u.to_mm(v).clamp(0.001, 1000.0);
                    w = true;
                }
                if let Some(nu) =
                    crate::ui::propbar::outline_unit_combo(ui, "outline_units_docker", u)
                {
                    crate::ui::line_style::request_units(ui, nu);
                }
                if w {
                    touched.push(StrokeField::Width);
                    changed = true;
                }
            });
        }
        group_heading(ui, "docker.group_caps_corners");
        // The choices of a row are pictures, as in the Outline Pen
        // dialog, each named and described by its tip.
        use crate::ui::outline_pen::{pic_button_tipped, Pic};
        let choice_tip = |n: &str| {
            format!(
                "{}\n{}. {}",
                tr(n),
                tr(&format!("{n}_tip")),
                tr(&format!("{n}_desc"))
            )
        };
        // Compact (#4477): the line ends only where an open line has
        // them.
        let compact = compact_outline(ui.ctx());
        let show_ends = compact != Some(false);
        if show_ends {
            ui.horizontal(|ui| {
                prop_label(ui, "docker.caps");
                ui.spacing_mut().item_spacing.x = 2.0;
                let mixed = mix.has(StrokeField::Cap);
                for (c, pic, n) in [
                    (tracedraw_core::LineCap::Butt, Pic::CapButt, "docker.cap_butt"),
                    (tracedraw_core::LineCap::Round, Pic::CapRound, "docker.cap_round"),
                    (tracedraw_core::LineCap::Square, Pic::CapSquare, "docker.cap_square"),
                ] {
                    if pic_button_tipped(ui, pic, !mixed && s.cap == c, true, &choice_tip(n)) {
                        s.cap = c;
                        touched.push(StrokeField::Cap);
                        changed = true;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            prop_label(ui, "docker.corners");
            ui.spacing_mut().item_spacing.x = 2.0;
            let mixed = mix.has(StrokeField::Join);
            for (j, pic, n) in [
                (tracedraw_core::LineJoin::Miter, Pic::JoinMiter, "docker.join_miter"),
                (tracedraw_core::LineJoin::Round, Pic::JoinRound, "docker.join_round"),
                (tracedraw_core::LineJoin::Bevel, Pic::JoinBevel, "docker.join_bevel"),
            ] {
                if pic_button_tipped(ui, pic, !mixed && s.join == j, true, &choice_tip(n)) {
                    s.join = j;
                    touched.push(StrokeField::Join);
                    changed = true;
                }
            }
        });
        if s.join == tracedraw_core::LineJoin::Miter {
            ui.horizontal(|ui| {
                ui.label(tr("docker.miter_limit"));
                if ui
                    .add(
                        crate::ui::field::NumField::new(&mut s.miter_limit)
                            .range(Stroke::MITER_LIMIT_RANGE)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix("°")
                            .width(56.0)
                            .mixed(mix.has(StrokeField::MiterLimit)),
                    )
                    .rich_tip(tr("docker.miter_limit_tip"))
                    .changed()
                {
                    touched.push(StrokeField::MiterLimit);
                    changed = true;
                }
            });
        }
        if show_ends {
            group_heading(ui, "docker.group_arrowheads");
            ui.horizontal_wrapped(|ui| {
                for (field, id, key) in [
                    (StrokeField::StartArrow, "Start", "docker.arrow_start"),
                    (StrokeField::EndArrow, "End", "docker.arrow_end"),
                ] {
                    let end = field == StrokeField::EndArrow;
                    // With Share attributes on the end follows the start.
                    let enabled = !end || !s.share_arrowheads;
                    ui.add_enabled_ui(enabled, |ui| {
                        let a = if end {
                            &mut s.end_arrow
                        } else {
                            &mut s.start_arrow
                        };
                        if arrow_combo(ui, id, &tr(key), a, custom, mix.has(field)) {
                            if !end && s.share_arrowheads {
                                s.share_start_head();
                            }
                            touched.push(field);
                            changed = true;
                        }
                        // The Arrowhead editor (#1210): size, offset, mirror,
                        // rotation of this end's head.
                        if ui
                            .small_button("...")
                            .rich_tip(crate::ui::tips::keyed("arrowhead_editor.edit"))
                            .clicked()
                        {
                            crate::ui::arrowhead_editor::request(ui, end);
                        }
                    });
                }
                if ui
                    .add(
                        egui::Checkbox::new(&mut s.share_arrowheads, tr("arrowhead_editor.share"))
                            .indeterminate(mix.has(StrokeField::ShareArrowheads)),
                    )
                    .rich_tip(crate::ui::tips::keyed("arrowhead_editor.share"))
                    .changed()
                {
                    if s.share_arrowheads {
                        s.share_start_head();
                    }
                    touched.push(StrokeField::ShareArrowheads);
                    changed = true;
                }
            });
            // Each head's size under its list, the mouse wheel over a box
            // steps it (#5097); on a row of their own so the lists keep the
            // panel's width.
            ui.horizontal_wrapped(|ui| {
                for end in [false, true] {
                    ui.add_enabled_ui(!end || !s.share_arrowheads, |ui| {
                        prop_label(
                            ui,
                            if end {
                                "docker.arrow_end"
                            } else {
                                "docker.arrow_start"
                            },
                        );
                        if arrow_size_field(ui, s, end, mix) {
                            touched.push(if end {
                                StrokeField::EndHead
                            } else {
                                StrokeField::StartHead
                            });
                            if !end && s.share_arrowheads {
                                touched.push(StrokeField::EndHead);
                            }
                            changed = true;
                        }
                    });
                }
            });
        }
        group_heading(ui, "docker.group_line_style");
        ui.horizontal_wrapped(|ui| {
            prop_label(ui, "docker.dash");
            ui.spacing_mut().item_spacing.x = 2.0;
            let mixed = mix.has(StrokeField::Dash);
            for (d, n) in [
                (vec![], "docker.dash_solid"),
                (vec![4.0, 2.0], "docker.dash_dashed"),
                (vec![1.0, 1.0], "docker.dash_dotted"),
                (vec![6.0, 2.0, 1.0, 2.0], "docker.dash_dash_dot"),
                (
                    tracedraw_core::Stroke::ROUND_DOTS.to_vec(),
                    "docker.dash_round_dots",
                ),
            ] {
                if dash_button(ui, &d, !mixed && s.dash == d, &choice_tip(n)) {
                    // Round dots take round caps (#3404).
                    if s.set_dash(&d) {
                        touched.push(StrokeField::Cap);
                    }
                    touched.push(StrokeField::Dash);
                    changed = true;
                }
            }
            // Compact (#4477): the fuller list on the same line.
            if compact.is_some() && more_dashes_combo(ui, s, mix, touched) {
                changed = true;
            }
        });
        // The fuller set of line styles, drawn (#3881), on a line of its
        // own under the five.
        if compact.is_none() {
            ui.horizontal(|ui| {
                prop_label(ui, "docker.more_dashes");
                if more_dashes_combo(ui, s, mix, touched) {
                    changed = true;
                }
            });
        }
        if !lib.dashes.is_empty() {
            // Custom dash patterns from Edit Line Style.
            ui.horizontal_wrapped(|ui| {
                prop_label(ui, "docker.dash_custom");
                for d in &lib.dashes {
                    let r = ui
                        .push_id(
                            ("custom_dash", d.len(), d.iter().sum::<f64>() as i64),
                            |ui| {
                                let r = crate::ui::line_style::preview(ui, d, 48.0);
                                if s.dash == *d {
                                    ui.painter().rect_stroke(
                                        r.rect.expand(2.0),
                                        0.0,
                                        egui::Stroke::new(1.0, Tokens::ACCENT),
                                        egui::StrokeKind::Outside,
                                    );
                                }
                                r
                            },
                        )
                        .inner;
                    if r.clicked() {
                        s.dash = d.clone();
                        touched.push(StrokeField::Dash);
                        changed = true;
                    }
                }
            });
        }
        // Wrapping: the button and its picture go under the checkbox
        // where the two do not fit side by side.
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !s.dash.is_empty(),
                    egui::Checkbox::new(&mut s.align_dashes, tr("docker.align_dashes")),
                )
                .rich_tip(tr("docker.align_dashes_tip"))
                .changed()
            {
                touched.push(StrokeField::AlignDashes);
                changed = true;
            }
            if ui
                .ibutton("docker.edit_line_style")
                .rich_tip(crate::ui::tips::keyed("docker.edit_line_style"))
                .clicked()
            {
                crate::ui::line_style::request(ui);
            }
        });
        // Compact (#4477): the place of the outline goes in the fold of
        // less used settings.
        if compact.is_none() {
            group_heading(ui, "docker.group_position");
            if position_rows(ui, s, mix, touched) {
                changed = true;
            }
        }
        // The settings few outlines need, under their own header so the
        // common ones are found at a glance (#487): open at first when
        // one of them is set away from its default or differs between
        // the objects, so nothing set is hidden.
        let advanced_set = s.stretch != 1.0
            || s.nib_angle != 0.0
            || [StrokeField::Stretch, StrokeField::NibAngle]
                .iter()
                .any(|f| mix.has(*f));
        let advanced = egui::CollapsingHeader::new(tr("docker.outline_advanced"))
            .id_salt("docker_outline_advanced")
            .default_open(advanced_set)
            .show(ui, |ui| {
                if compact.is_some() && position_rows(ui, s, mix, touched) {
                    changed = true;
                }
                // The calligraphic nib (#1200): stretch as a percentage,
                // the angle, and the nib itself, dragged to turn and
                // flatten it, as in the Outline Pen dialog.
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr("docker.nib_stretch"));
                            let mut pct = s.stretch * 100.0;
                            if ui
                                .add(
                                    crate::ui::field::NumField::new(&mut pct)
                                        .range(10.0..=100.0)
                                        .speed(1.0)
                                        .max_decimals(0)
                                        .suffix(" %")
                                        .width(60.0)
                                        .mixed(mix.has(StrokeField::Stretch)),
                                )
                                .rich_tip(crate::ui::tips::pair(
                                    "docker.nib_stretch_tip",
                                    "docker.nib_stretch_desc",
                                ))
                                .changed()
                            {
                                s.stretch = (pct / 100.0).clamp(0.1, 1.0);
                                touched.push(StrokeField::Stretch);
                                changed = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr("docker.nib_angle_lc"));
                            if ui
                                .add(
                                    crate::ui::field::NumField::new(&mut s.nib_angle)
                                        .range(-90.0..=90.0)
                                        .speed(1.0)
                                        .max_decimals(1)
                                        .suffix("°")
                                        .width(60.0)
                                        .mixed(mix.has(StrokeField::NibAngle)),
                                )
                                .rich_tip(crate::ui::tips::pair(
                                    "docker.nib_angle",
                                    "docker.nib_angle_desc",
                                ))
                                .changed()
                            {
                                touched.push(StrokeField::NibAngle);
                                changed = true;
                            }
                        });
                    });
                    if let Some((stretch, angle)) =
                        crate::ui::outline_pen::nib_picture(ui, s.stretch, s.nib_angle)
                    {
                        s.stretch = stretch;
                        s.nib_angle = angle;
                        touched.push(StrokeField::Stretch);
                        touched.push(StrokeField::NibAngle);
                        changed = true;
                    }
                });
            });
        advanced.header_response.rich_tip(crate::ui::tips::pair(
            "docker.outline_advanced",
            "docker.outline_advanced_desc",
        ));
    }
    changed
}

/// The list of the fuller set of line styles (#3881); true when one was
/// picked.
fn more_dashes_combo(
    ui: &mut Ui,
    s: &mut Stroke,
    mix: &StrokeMix,
    touched: &mut Vec<StrokeField>,
) -> bool {
    let mut changed = false;
    let mixed = mix.has(StrokeField::Dash);
    let more = &crate::ui::propbar::DASHES[7..];
    let current = (!mixed && more.contains(&s.dash.as_slice())).then(|| s.dash.clone());
    let r = crate::ui::keynav::ComboBox::from_id_salt("docker_more_dashes")
        .selected_text(String::new())
        .width(84.0)
        .show_ui(ui, |ui| {
            let mut picked = None;
            for d in more {
                if crate::ui::propbar::dash_item(ui, current.as_deref() == Some(*d), d) {
                    picked = Some(d.to_vec());
                }
            }
            picked
        });
    if let Some(d) = &current {
        crate::ui::line_style::paint_dash(
            ui.painter(),
            r.response.rect.shrink2(egui::vec2(6.0, 0.0)).with_max_x(r.response.rect.right() - 18.0),
            d,
        );
    }
    r.response.rich_tip(tr("docker.more_dashes_tip"));
    if let Some(d) = r.inner.flatten() {
        if s.set_dash(&d) {
            touched.push(StrokeField::Cap);
        }
        touched.push(StrokeField::Dash);
        changed = true;
    }
    changed
}

/// Where the Properties panel keeps, while it draws, whether the compact
/// layout is on (#4477) and then whether the selection holds an open
/// line.
fn compact_outline_id() -> egui::Id {
    egui::Id::new("properties_compact_outline")
}

/// `Some(open lines selected)` while the compact Properties draw.
fn compact_outline(ctx: &egui::Context) -> Option<bool> {
    ctx.data(|d| d.get_temp::<Option<bool>>(compact_outline_id()))
        .flatten()
}

fn set_compact_outline(ctx: &egui::Context, v: Option<bool>) {
    ctx.data_mut(|d| d.insert_temp(compact_outline_id(), v));
}

/// Whether `s`, or anything in it, is an open line: what has line ends
/// and arrowheads (#4477).
pub(crate) fn holds_open_line(s: &tracedraw_core::Shape) -> bool {
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(holds_open_line),
        k => k.is_open_curve(),
    }
}

/// The outline's place (outside, centre, inside), behind the fill and
/// scaled with the object.
fn position_rows(
    ui: &mut Ui,
    s: &mut Stroke,
    mix: &StrokeMix,
    touched: &mut Vec<StrokeField>,
) -> bool {
    use crate::ui::outline_pen::{pic_button_tipped, Pic};
    let choice_tip = |n: &str| {
        format!(
            "{}\n{}. {}",
            tr(n),
            tr(&format!("{n}_tip")),
            tr(&format!("{n}_desc"))
        )
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        prop_label(ui, "docker.outline_position");
        ui.spacing_mut().item_spacing.x = 2.0;
        for (pos, pic, n) in [
            (
                tracedraw_core::OutlinePosition::Outside,
                Pic::Outside,
                "docker.position_outside",
            ),
            (
                tracedraw_core::OutlinePosition::Center,
                Pic::Center,
                "docker.position_center",
            ),
            (
                tracedraw_core::OutlinePosition::Inside,
                Pic::Inside,
                "docker.position_inside",
            ),
        ] {
            let shown = !mix.has(StrokeField::Position) && s.position == pos;
            if pic_button_tipped(ui, pic, shown, true, &choice_tip(n)) {
                s.position = pos;
                touched.push(StrokeField::Position);
                changed = true;
            }
        }
    });
    for (field, key) in [
        (StrokeField::BehindFill, "docker.behind_fill"),
        (StrokeField::ScaleWithObject, "docker.scale_with_object"),
    ] {
        let v = if field == StrokeField::BehindFill {
            &mut s.behind_fill
        } else {
            &mut s.scale_with_object
        };
        if ui
            .add(egui::Checkbox::new(v, tr(key)).indeterminate(mix.has(field)))
            .rich_tip(crate::ui::tips::keyed(key))
            .changed()
        {
            touched.push(field);
            changed = true;
        }
    }
    changed
}

/// Stable, language-independent object type for scripts (`Shape.Type`).
pub fn kind_id(k: &ShapeKind) -> &'static str {
    match k {
        ShapeKind::Rect { .. } => "Rectangle",
        ShapeKind::Ellipse { .. } => "Ellipse",
        ShapeKind::Polygon {
            complex: Some(_), ..
        } => "ComplexStar",
        ShapeKind::Polygon { sharpness, .. }
            if tracedraw_core::geometry::is_star_sharpness(*sharpness) =>
        {
            "Star"
        }
        ShapeKind::Polygon { .. } => "Polygon",
        ShapeKind::Path { .. } => "Curve",
        ShapeKind::Text { .. } => "Text",
        ShapeKind::Group { .. } => "Group",
        ShapeKind::Bitmap { .. } => "Bitmap",
        ShapeKind::ClipFrame { .. } => "ClipFrame",
        ShapeKind::Table(_) => "Table",
        ShapeKind::SymbolInstance { .. } => "Symbol",
    }
}

/// What an object is, with what makes it more than its kind: a
/// symmetry (#2997) or an object clone (#2877); a common shape is named
/// as the shape it is (#4045).
pub fn tagged_kind(s: &tracedraw_core::document::Shape, kind: String) -> String {
    let mut kind = kind;
    // A common shape goes by its own name, as long as it is one (#4045).
    if s.common_shape.is_some() {
        if let Some((shape, _, _)) = crate::common_shapes::live(s) {
            kind = shape.name();
        }
    }
    if s
        .effects
        .iter()
        .any(|e| matches!(e, tracedraw_core::live::Effect::Symmetry { .. }))
    {
        kind = trf("status.symmetry_kind", &[("k", &kind)]);
    }
    if crate::object_clone::clone_link(&s.data).is_some() {
        kind = trf("status.clone_kind", &[("k", &kind)]);
    }
    kind
}

pub fn kind_name(k: &ShapeKind) -> String {
    match k {
        ShapeKind::Rect { .. } => tr("kind.rectangle"),
        ShapeKind::Ellipse { .. } => tr("kind.ellipse"),
        ShapeKind::Polygon {
            sharpness,
            points,
            complex,
            ..
        } => {
            let n = points.to_string();
            if complex.is_some() {
                trf("kind.complex_star_n", &[("n", &n)])
            } else if tracedraw_core::geometry::is_star_sharpness(*sharpness) {
                trf("kind.star_n", &[("n", &n)])
            } else {
                trf("kind.polygon_n", &[("n", &n)])
            }
        }
        ShapeKind::Path { path, .. } => {
            let n = tracedraw_core::nodes::nodes(path).len();
            trf("kind.curve_n", &[("n", &n.to_string())])
        }
        ShapeKind::Text { spans, frame, .. } => {
            let t: String = spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
                .chars()
                .take(20)
                .collect();
            let key = if frame.is_some() {
                "kind.paragraph_text"
            } else {
                "kind.artistic_text"
            };
            trf(key, &[("t", &t)])
        }
        ShapeKind::Group { children } => trf("kind.group_n", &[("n", &children.len().to_string())]),
        ShapeKind::Bitmap {
            width_px,
            height_px,
            ..
        } => trf(
            "kind.bitmap_n",
            &[("w", &width_px.to_string()), ("h", &height_px.to_string())],
        ),
        ShapeKind::ClipFrame { contents, .. } => {
            trf("kind.clip_frame_n", &[("n", &contents.len().to_string())])
        }
        ShapeKind::Table(t) => trf(
            "kind.table_n",
            &[("r", &t.rows().to_string()), ("c", &t.cols().to_string())],
        ),
        ShapeKind::SymbolInstance { index } => {
            trf("kind.symbol_n", &[("n", &(index + 1).to_string())])
        }
    }
}

/// Step zero is the oldest retained state, not necessarily a blank drawing.
/// Use the normal edit commands so dirty state, page and selection all follow.
/// Selection-only edits and curve nodes may consume a command without moving
/// the document stack. Stop if neither stack makes progress.
fn jump_history(app: &mut App, target: usize) {
    let (undo, redo) = app.engine.history_labels();
    if target > undo.len() + redo.len() {
        return;
    }
    let back = target < undo.len();
    let pending = |app: &App| {
        if back {
            app.curve_steps.undo.len()
                + app.selection_steps.undo.len()
                + usize::from(app.forgotten_duplicate.is_some())
        } else {
            app.curve_steps.redo.len() + app.selection_steps.redo.len()
        }
    };
    loop {
        let at = app.engine.undo_len();
        if at == target || (target < at) != back {
            break;
        }
        let local = pending(app);
        if back {
            app.undo();
        } else {
            app.redo();
        }
        if app.engine.undo_len().abs_diff(target) >= at.abs_diff(target) && pending(app) >= local {
            break;
        }
    }
}

fn undo_docker(app: &mut App, ui: &mut Ui) {
    // Focus, scroll and a pointer press belong to just this document window.
    let Some(slot) = app.docs.get(app.active_doc) else {
        return;
    };
    let window = (slot.drawing, slot.window);
    ui.push_id(("history", window), |ui| {
        history_list(app, ui, window);
    });
}

#[derive(Clone, Copy)]
struct HistoryView {
    window: (u64, u32),
    state: (usize, Option<u64>, usize),
    offset: f32,
}

fn history_keys_enabled(app: &App, ctx: &egui::Context) -> bool {
    matches!(app.dialog, crate::ui::dialogs::Dialog::None)
        && !app.macros.modal()
        && !app.sprayer_library.open
        && app.text_edit.is_none()
        && app.table_edit.is_none()
        && app.pixel_edit.is_none()
        && !crate::ui::keynav::takes_keys(ctx)
}

pub(crate) fn history_focused(app: &App, ctx: &egui::Context) -> bool {
    let Some(id) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    let Some(view) = ctx.data(|d| d.get_temp::<HistoryView>(id)) else {
        return false;
    };
    app.docs.get(app.active_doc).map(|s| (s.drawing, s.window)) == Some(view.window)
        && history_keys_enabled(app, ctx)
}

fn history_list(app: &mut App, ui: &mut Ui, window: (u64, u32)) {
    use egui::Key;
    let (undo, redo) = app.engine.history_labels();
    let current = undo.len();
    let total = current + redo.len();
    let position = trf(
        "history.position",
        &[
            ("step", &current.to_string()),
            ("total", &total.to_string()),
        ],
    );
    let focus = ui.add(
        egui::Label::new(egui::RichText::new(position).strong())
            .sense(egui::Sense::focusable_noninteractive()),
    );
    if ui.available_height() >= 110.0 {
        ui.label(
            egui::RichText::new(tr("history.hint"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        ui.add_space(4.0);
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                current > 0,
                crate::ui::btn_icons::Ib::new("docker.undo").min_size(egui::vec2(0.0, 28.0)),
            )
            .rich_tip(crate::ui::tips::keyed("docker.undo"))
            .clicked()
        {
            app.undo();
        }
        if ui
            .add_enabled(
                !redo.is_empty(),
                crate::ui::btn_icons::Ib::new("docker.redo").min_size(egui::vec2(0.0, 28.0)),
            )
            .rich_tip(crate::ui::tips::keyed("docker.redo"))
            .clicked()
        {
            app.redo();
        }
    });
    ui.separator();
    let height = ui.spacing().interact_size.y.max(28.0);
    let pitch = height + ui.spacing().item_spacing.y;
    let page = (ui.available_height() / pitch).floor().max(1.0) as usize;
    let mut target = None;
    if focus.has_focus() && ui.is_enabled() && history_keys_enabled(app, ui.ctx()) {
        let keys = [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ];
        if let Some(key) = ui.input_mut(|i| {
            // consume_key ignores extra Shift and Alt. Don't jump on a
            // modified arrow that the user may have assigned to a command.
            let key = i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() && keys.contains(key) => Some(*key),
                _ => None,
            })?;
            i.consume_key(egui::Modifiers::NONE, key).then_some(key)
        }) {
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            target = crate::ui::keynav::step(total + 1, Some(current), key, page, false);
        }
    }

    // Follow edits, but let the user scroll away until the position changes.
    let state = (current, app.engine.last_step_id(), page);
    let previous = ui.data(|d| d.get_temp::<HistoryView>(focus.id));
    let room = (page as f32 * pitch - ui.spacing().item_spacing.y).min(ui.available_height());
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("steps")
        .max_height(room.max(0.0))
        .min_scrolled_height(0.0)
        .auto_shrink([false, false]);
    if previous.map(|p| p.state) != Some(state) {
        let offset = previous.map_or(0.0, |p| p.offset);
        let y = current as f32 * pitch;
        if previous.is_none() || y < offset || y + height > offset + room {
            scroll = scroll.vertical_scroll_offset(current.saturating_sub(page / 2) as f32 * pitch);
        }
    }
    ui.spacing_mut().scroll.floating_allocated_width = docker_bar_room(&ui.spacing().scroll);
    let list = scroll.show_rows(ui, height, total + 1, |ui, rows| {
        let labels = undo.iter().chain(redo.iter().rev()).copied().map(Some);
        for (step, label) in rows
            .clone()
            .zip(std::iter::once(None).chain(labels).skip(rows.start))
        {
            let label = label
                .map(crate::i18n::history_label)
                .unwrap_or_else(|| tr("history.first"));
            let mut text = egui::RichText::new(format!("{step}   {label}"));
            if step > current {
                text = text.color(Tokens::text_dim());
            }
            let row = ui.add(
                egui::Button::selectable(step == current, text)
                    .min_size(egui::vec2(ui.available_width(), height))
                    .sense(egui::Sense::CLICK)
                    .truncate(),
            );
            let desc = if step == current {
                "docker.undo_row_last_desc"
            } else if step < current {
                "docker.undo_row_desc"
            } else {
                "history.forward"
            };
            if row
                .rich_tip_with(|| {
                    if step == 0 && current == 0 {
                        label
                    } else {
                        format!("{label}\n{}", tr(desc))
                    }
                })
                .clicked()
            {
                focus.request_focus();
                target = Some(step);
            }
        }
    });
    let view = HistoryView {
        window,
        state,
        offset: list.state.offset.y,
    };
    ui.data_mut(|d| d.insert_temp(focus.id, view));
    if let Some(step) = target.filter(|&step| step != current) {
        jump_history(app, step);
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn add_history_shape(app: &mut App, x: f64) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 10.0, 20.0),
            radius: 0.0,
            corners: None,
        })
        .unwrap()
    }

    #[test]
    fn history_jumps_restore_saved_revision_and_selection_across_sixty_steps() {
        let mut app = App::headless();
        app.settings.undo_selects_changed = true;
        app.engine.set_max_history(100);
        for n in 0..30 {
            add_history_shape(&mut app, n as f64);
        }
        app.engine.mark_saved();
        for n in 30..59 {
            add_history_shape(&mut app, n as f64);
        }
        let last = add_history_shape(&mut app, 59.0);
        app.select(vec![last]);
        app.invert_selection();
        assert!(!app.selection_steps.undo.is_empty());
        jump_history(&mut app, 30);
        assert_eq!(app.engine.undo_len(), 30);
        assert_eq!(app.engine.history_labels().1.len(), 30);
        assert!(!app.engine.is_dirty());
        assert!(!app.dirty_documents().contains(&app.active_doc));
        assert!(!app.selection.contains(&last));
        jump_history(&mut app, 0);
        assert!(app.engine.is_dirty());
        assert!(app.dirty_documents().contains(&app.active_doc));
        assert_eq!(app.engine.undo_len(), 0);
        assert!(app.selection.is_empty());
        jump_history(&mut app, 60);
        assert!(app.engine.is_dirty());
        assert_eq!(app.selection, vec![last]);
        assert_eq!(app.engine.undo_len(), 60);
        assert!(app.engine.history_labels().1.is_empty());
    }

    #[test]
    fn history_bounds_follow_retained_steps_and_discarded_redo() {
        let mut app = App::headless();
        jump_history(&mut app, 1);
        assert_eq!(app.engine.undo_len(), 0);
        app.engine.set_max_history(2);
        let oldest = add_history_shape(&mut app, 0.0);
        add_history_shape(&mut app, 1.0);
        let discarded = add_history_shape(&mut app, 2.0);
        jump_history(&mut app, 0);
        assert!(app.doc().find_shape(oldest).is_some());
        assert!(app.doc().find_shape(discarded).is_none());
        jump_history(&mut app, 0);
        add_history_shape(&mut app, 3.0);
        let revision = app.engine.revision();
        jump_history(&mut app, 2);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), 1);
        assert!(app.engine.history_labels().1.is_empty());
        assert!(app.doc().find_shape(discarded).is_none());
    }

    #[test]
    fn history_rows_and_focused_keys_jump_only_in_the_active_drawing() {
        use egui::{Event, Key, Modifiers};
        let mut app = App::headless();
        app.settings.shortcuts.clear();
        for x in 0..3 {
            add_history_shape(&mut app, x as f64);
        }
        let ctx = egui::Context::default();
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 460.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.keyboard(&ctx);
                egui::CentralPanel::default().show(ui, |ui| undo_docker(app, ui));
            });
            out.textures_delta.clear();
            out.shapes
        };
        let press = |key| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        };
        frame(&mut app, Vec::new());
        let out = frame(&mut app, press(Key::Home));
        assert_eq!(app.engine.undo_len(), 3);
        let row = |prefix: &str| {
            out.iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.text().split_whitespace().next() == Some(prefix) =>
                    {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let pointer = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        for (prefix, expected) in [("1", 1), ("3", 3)] {
            for pressed in [true, false] {
                frame(&mut app, pointer(row(prefix), pressed));
            }
            assert_eq!(app.engine.undo_len(), expected);
        }
        for (key, expected) in [
            (Key::Home, 0),
            (Key::ArrowDown, 1),
            (Key::End, 3),
            (Key::ArrowUp, 2),
        ] {
            frame(&mut app, press(key));
            assert_eq!(app.engine.undo_len(), expected);
        }
        let shortcut = |key, modifiers| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        frame(&mut app, shortcut(Key::Z, Modifiers::COMMAND));
        assert_eq!(app.engine.undo_len(), 1);
        frame(
            &mut app,
            shortcut(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
        );
        assert_eq!(app.engine.undo_len(), 2);
        frame(&mut app, press(Key::ArrowDown));
        assert_eq!(app.engine.undo_len(), 3);
        frame(&mut app, press(Key::ArrowUp));
        assert_eq!(app.engine.undo_len(), 2);
        app.settings.shortcuts = vec![
            ("menu.file.new".into(), "Ctrl+Z".into()),
            ("menu.edit.redo".into(), "Ctrl+Y".into()),
        ];
        frame(&mut app, shortcut(Key::Z, Modifiers::COMMAND));
        assert_eq!(app.pending_command.take().as_deref(), Some("menu.file.new"));
        frame(&mut app, shortcut(Key::Y, Modifiers::COMMAND));
        assert_eq!(
            app.pending_command.take().as_deref(),
            Some("menu.edit.redo")
        );
        frame(&mut app, shortcut(Key::ArrowDown, Modifiers::SHIFT));
        assert_eq!(app.engine.undo_len(), 2);
        app.settings.shortcuts.clear();
        app.dialog = crate::ui::dialogs::Dialog::Options;
        frame(&mut app, shortcut(Key::Z, Modifiers::COMMAND));
        frame(&mut app, press(Key::ArrowDown));
        assert_eq!(app.engine.undo_len(), 2);
        app.dialog = crate::ui::dialogs::Dialog::None;
        // Releasing a click after switching drawings must not replay it there.
        let first = app.active_doc;
        frame(&mut app, pointer(row("1"), true));
        app.open_document(tracedraw_core::Document::default(), None);
        add_history_shape(&mut app, 5.0);
        add_history_shape(&mut app, 6.0);
        frame(&mut app, pointer(row("1"), false));
        assert_eq!(app.engine.undo_len(), 2);
        frame(&mut app, press(Key::Home));
        assert_eq!(app.engine.undo_len(), 2);
        app.switch_document(first);
        assert_eq!(app.engine.undo_len(), 2);
    }

    #[test]
    fn stacked_dockers_share_the_column_height() {
        let full = egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(300.0, 606.0));
        let (up, div, low) = stack_rects(full, 0.6);
        assert_eq!(up.top(), 100.0);
        assert_eq!(up.height(), 360.0);
        assert_eq!(div.height(), DIVIDER_H);
        assert_eq!(low.bottom(), full.bottom());
        assert_eq!(low.top(), div.bottom());
        // A divider dragged to an end still leaves room for both.
        let (up, _, low) = stack_rects(full, 0.0);
        assert!(up.height() >= 0.15 * 600.0 - 1.0 && low.height() > up.height());
        let (up, _, _) = stack_rects(full, f32::NAN);
        assert_eq!(up.height(), 360.0);
    }

    /// The built-in two-colour pattern names follow the interface
    /// language (#2509): every language has each of them, and in
    /// Portuguese none stays in English.
    #[test]
    fn the_two_colour_pattern_names_are_translated() {
        for code in ["en", "pt-BR", "de", "ja", "ar"] {
            crate::i18n::with_thread_language(code, || {
                for t in PatternTile::ALL {
                    let name = pattern_tile_name(t);
                    assert_ne!(name, pattern_tile_key(t), "{code}: {t:?}");
                    assert!(!name.is_empty(), "{code}: {t:?}");
                }
            });
        }
        crate::i18n::with_thread_language("pt-BR", || {
            for t in PatternTile::ALL {
                assert_ne!(pattern_tile_name(t), t.name(), "{t:?}");
            }
            assert_eq!(pattern_tile_name(PatternTile::Bricks), "Tijolos");
        });
    }

    /// A docker dropped over a column joins it; just inside a side's only
    /// column (on the drawing's side) it makes a second column there;
    /// over the second column it joins that; near a window side with no
    /// column, the column there; elsewhere it floats.
    #[test]
    fn a_docker_dropped_beside_a_column_makes_a_second_column() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let edge = egui::Rect::from_min_max(egui::pos2(1233.0, 100.0), egui::pos2(1600.0, 960.0));
        let one = [(DockerPlace::Right, edge)];
        let at = |cols: &[(DockerPlace, egui::Rect)], x: f32, y: f32| {
            drop_target(screen, cols, egui::pos2(x, y))
        };
        assert_eq!(at(&one, 1400.0, 500.0), DockerPlace::Right);
        assert_eq!(at(&one, 1200.0, 500.0), DockerPlace::RightInner);
        assert_eq!(at(&one, 1233.0 - 56.0, 500.0), DockerPlace::RightInner);
        assert_eq!(at(&one, 1100.0, 500.0), DockerPlace::Floating);
        assert_eq!(at(&one, 20.0, 500.0), DockerPlace::Left);
        // The band: a column's width on the drawing's side of the column.
        let band = drop_zone(
            screen,
            24.0,
            &one,
            DockerPlace::RightInner,
            egui::pos2(1200.0, 500.0),
            egui::Vec2::ZERO,
        );
        assert_eq!(band.right(), edge.left());
        assert_eq!(band.width(), STRIP_W + 340.0);
        assert_eq!(band.y_range(), edge.y_range());
        // With a second column: over it joins it, and no third is made.
        let inner = egui::Rect::from_min_max(egui::pos2(866.0, 100.0), egui::pos2(1233.0, 960.0));
        let two = [(DockerPlace::Right, edge), (DockerPlace::RightInner, inner)];
        assert_eq!(at(&two, 1000.0, 500.0), DockerPlace::RightInner);
        assert_eq!(at(&two, 1400.0, 500.0), DockerPlace::Right);
        assert_eq!(at(&two, 840.0, 500.0), DockerPlace::Floating);
        let band = drop_zone(
            screen,
            24.0,
            &two,
            DockerPlace::RightInner,
            egui::pos2(1000.0, 500.0),
            egui::Vec2::ZERO,
        );
        assert_eq!(band, inner);
        // The left side, mirrored.
        let left = egui::Rect::from_min_max(egui::pos2(0.0, 100.0), egui::pos2(367.0, 960.0));
        let cols = [(DockerPlace::Right, edge), (DockerPlace::Left, left)];
        assert_eq!(at(&cols, 380.0, 500.0), DockerPlace::LeftInner);
        // A docker alone in its column has nothing to stand beside.
        let mut app = App::headless();
        assert!(can_take_inner(
            &app,
            DockerPlace::RightInner,
            DockerTab::Hints
        ));
        assert!(!can_take_inner(
            &app,
            DockerPlace::LeftInner,
            DockerTab::Hints
        ));
        app.move_docker(DockerTab::Hints, DockerPlace::Left, None);
        assert!(!can_take_inner(
            &app,
            DockerPlace::LeftInner,
            DockerTab::Hints
        ));
        assert!(can_take_inner(
            &app,
            DockerPlace::LeftInner,
            DockerTab::Objects
        ));
    }

    /// #2312: a docker dropped on the lower part of a column's docker
    /// goes under the one in front there; both draw, and the bar between
    /// them drags to share the height.
    #[test]
    fn a_docker_dropped_low_in_a_column_stacks_under_the_front_one() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.open_docker(DockerTab::Objects);
        app.move_docker(DockerTab::Properties, DockerPlace::Left, None);
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        run(&mut app, Vec::new());
        let body = ctx
            .data(|d| d.get_temp::<ColumnBody>(body_id(DockerPlace::Right)))
            .expect("the default column's docker part")
            .rect;
        let press = |at: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Over the upper part the docker joins the column in front.
        assert!(stack_drop(
            &app,
            &ctx,
            body.center() - egui::vec2(0.0, 100.0),
            DockerTab::Properties
        )
        .is_none());
        app.docker_drag = Some(DockerDrag {
            tab: DockerTab::Properties,
            grab: egui::vec2(10.0, 10.0),
            last: None,
        });
        let at = egui::pos2(body.center().x, body.bottom() - 40.0);
        run(
            &mut app,
            vec![egui::Event::PointerMoved(at), press(at, true)],
        );
        assert!(app.docker_drag.is_some());
        run(&mut app, vec![press(at, false)]);
        assert!(app.docker_drag.is_none());
        assert_eq!(
            app.docker_place(DockerTab::Properties),
            Some(DockerPlace::Right)
        );
        assert_eq!(app.docker_tab, DockerTab::Objects);
        assert_eq!(
            app.docker_below(DockerPlace::Right),
            Some(DockerTab::Properties)
        );
        run(&mut app, Vec::new());
        // The divider dragged up gives the lower docker more room.
        let (_, div, _) = stack_rects(body, app.docker_stacks[0].split);
        let from = div.center();
        let to = from - egui::vec2(0.0, 150.0);
        run(
            &mut app,
            vec![egui::Event::PointerMoved(from), press(from, true)],
        );
        run(
            &mut app,
            vec![egui::Event::PointerMoved(from - egui::vec2(0.0, 20.0))],
        );
        run(&mut app, vec![egui::Event::PointerMoved(to)]);
        run(&mut app, vec![press(to, false)]);
        assert!(
            app.docker_stacks[0].split < crate::app::DockerStack::DEFAULT_SPLIT - 0.1,
            "{}",
            app.docker_stacks[0].split
        );
        // A click on either tab keeps the split (#3524): the lower one's
        // tab sits last in the strip; a click on it closes the column, a
        // click again opens it split as it was; another tab comes to the
        // front with the lower one still under it.
        let (tabs, _, _) = app.docker_column(DockerPlace::Right);
        let order = strip_order(tabs, app.docker_lower_group(DockerPlace::Right));
        assert_eq!(order.last(), Some(&DockerTab::Properties));
        assert_eq!(order.len(), tabs.len());
        click_tab(&mut app, DockerPlace::Right, DockerTab::Properties);
        assert!(!app.docker_column(DockerPlace::Right).2);
        assert_eq!(app.docker_below(DockerPlace::Right), Some(DockerTab::Properties));
        click_tab(&mut app, DockerPlace::Right, DockerTab::Properties);
        assert!(app.docker_column(DockerPlace::Right).2);
        assert_eq!(app.docker_tab, DockerTab::Objects);
        assert_eq!(app.docker_below(DockerPlace::Right), Some(DockerTab::Properties));
        click_tab(&mut app, DockerPlace::Right, DockerTab::Objects);
        click_tab(&mut app, DockerPlace::Right, DockerTab::Objects);
        assert_eq!(app.docker_below(DockerPlace::Right), Some(DockerTab::Properties));
        if let Some(other) = app
            .docker_column(DockerPlace::Right)
            .0
            .iter()
            .copied()
            .find(|t| *t != DockerTab::Objects && *t != DockerTab::Properties)
        {
            click_tab(&mut app, DockerPlace::Right, other);
            assert_eq!(app.docker_tab, other);
            assert_eq!(app.docker_below(DockerPlace::Right), Some(DockerTab::Properties));
            click_tab(&mut app, DockerPlace::Right, DockerTab::Objects);
        }
        run(&mut app, Vec::new());
        // Its title's fold button puts it back among the tabs.
        app.unstack_docker(DockerPlace::Right);
        run(&mut app, Vec::new());
        assert!(app.docker_shown(DockerTab::Objects) && !app.docker_shown(DockerTab::Properties));
    }

    pub(crate) fn draw(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
    }

    /// #3823: dragging the outline width slider of the Properties docker
    /// reports each step of the drag (applied live as one undo step);
    /// elsewhere it still reports only the release.
    #[test]
    fn the_outline_width_slider_reports_the_drag_as_it_goes() {
        let ctx = crate::theme::ui_context();
        let app = App::headless();
        let lib = crate::ui::line_style::OutlineLib::of(&app);
        for live in [true, false] {
            let mut stroke = Some(Stroke {
                width: 1.0,
                ..Stroke::default()
            });
            let run = |stroke: &mut Option<Stroke>, events: Vec<egui::Event>| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                };
                let mut changed = false;
                let mut out = ctx.run_ui(input, |ui| {
                    changed = outline_editor_mixed(
                        ui,
                        stroke,
                        &lib,
                        &StrokeMix::default(),
                        &mut Vec::new(),
                        live,
                    );
                });
                out.textures_delta.clear();
                changed
            };
            run(&mut stroke, Vec::new());
            run(&mut stroke, Vec::new());
            let rail = crate::ui::slider::rail_rect(&ctx, "").expect("the width slider");
            let from = rail.left_center() + egui::vec2(rail.width() * 0.3, 0.0);
            let to = rail.left_center() + egui::vec2(rail.width() * 0.8, 0.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run(&mut stroke, vec![egui::Event::PointerMoved(from)]);
            run(&mut stroke, vec![button(from, true)]);
            let mut during = false;
            for i in 1..=4 {
                let p = from + (to - from) * (i as f32 / 4.0);
                during |= run(&mut stroke, vec![egui::Event::PointerMoved(p)]);
            }
            assert_eq!(during, live, "live {live}");
            let released = run(&mut stroke, vec![button(to, false)]);
            assert!(during || released, "the release applies");
            assert!(stroke.as_ref().is_some_and(|s| s.width > 1.5), "{stroke:?}");
        }
    }

    /// #5974: a width the wheel turns below hairline keeps the width box
    /// and slider in the Properties docker, so the wheel can turn it back
    /// up; hairline itself (and no width) shows the Hairline box alone.
    #[test]
    fn a_width_below_hairline_keeps_the_width_box() {
        let app = App::headless();
        let lib = crate::ui::line_style::OutlineLib::of(&app);
        let shows_slider = |width: f64| {
            let ctx = crate::theme::ui_context();
            let mut stroke = Some(Stroke {
                width,
                ..Stroke::default()
            });
            let run = |stroke: &mut Option<Stroke>| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 900.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    outline_editor_mixed(
                        ui,
                        stroke,
                        &lib,
                        &StrokeMix::default(),
                        &mut Vec::new(),
                        false,
                    );
                });
                out.textures_delta.clear();
            };
            run(&mut stroke);
            run(&mut stroke);
            crate::ui::slider::rail_rect(&ctx, "").is_some()
        };
        assert!(shows_slider(0.5));
        assert!(shows_slider(0.05), "below hairline");
        assert!(shows_slider(0.001), "the smallest width");
        assert!(!shows_slider(Stroke::HAIRLINE), "hairline");
        assert!(!shows_slider(0.0), "no width");
    }

    /// The texture editor applies its Scale slider however the value
    /// changes: a value typed in the slider's box and an arrow key with
    /// the groove focused count, not only the end of a drag (they snapped
    /// back before).
    #[test]
    fn the_fill_editor_sliders_apply_typed_and_stepped_values() {
        let ctx = crate::theme::ui_context();
        let mut t = Texture {
            kind: Default::default(),
            color_a: tracedraw_core::Color::BLACK,
            color_b: tracedraw_core::Color::WHITE,
            scale: 10.0,
            seed: 1,
        };
        let run = |t: &mut Texture, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut changed = false;
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| changed = texture_editor(ui, t));
            });
            out.textures_delta.clear();
            changed
        };
        let key = |key: egui::Key, pressed: bool| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut t, Vec::new());
        run(&mut t, Vec::new());
        let rail = crate::ui::slider::rail_rect(&ctx, &tr("docker.scale_mm")).expect("drawn");
        // Type 25 in the box.
        let in_box = egui::pos2(rail.right() + 26.0, rail.center().y);
        run(&mut t, vec![egui::Event::PointerMoved(in_box)]);
        run(&mut t, vec![press(in_box, true)]);
        run(&mut t, vec![press(in_box, false)]);
        run(&mut t, Vec::new());
        run(&mut t, vec![egui::Event::Text("25".into())]);
        let applied = run(
            &mut t,
            vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)],
        );
        assert!(applied, "a typed value applies");
        assert!((t.scale - 25.0).abs() < 1e-9, "{}", t.scale);
        // Focus the groove (as Tab does) and step it with an arrow key.
        let groove = crate::ui::slider::rail_id(&ctx, &tr("docker.scale_mm")).expect("drawn");
        ctx.memory_mut(|m| m.request_focus(groove));
        run(&mut t, Vec::new());
        let applied = run(
            &mut t,
            vec![
                key(egui::Key::ArrowRight, true),
                key(egui::Key::ArrowRight, false),
            ],
        );
        assert!(applied, "an arrow key step applies");
        assert!(t.scale > 25.0, "{}", t.scale);
    }

    /// Every panel's tab has a picture, so panels are known at a glance
    /// (#2708).
    #[test]
    fn every_docker_tab_has_a_picture() {
        let missing: Vec<_> = DockerTab::ALL
            .iter()
            .filter(|t| tab_icon(**t).is_none())
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        // Each draws without trouble.
        let ctx = crate::theme::ui_context();
        // The first frame loads the fonts.
        for draw in [false, true] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let r = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(16.0, 16.0));
                for icon in DockerTab::ALL.iter().filter_map(|t| tab_icon(*t)) {
                    if draw {
                        icon(ui.painter(), r);
                    }
                }
            });
            out.textures_delta.clear();
        }
    }

    /// The tabs show their pictures and names however short the column
    /// (it slides instead, #950); with Options > Customization >
    /// Appearance > icons only, the pictures alone, the name in the tip
    /// (#2902, #2708).
    #[test]
    fn tabs_keep_their_names_unless_icons_only_is_chosen() {
        let tabs = [DockerTab::Properties, DockerTab::Objects, DockerTab::Blend];
        assert!(!icons_only(&tabs, false), "names by default");
        assert!(icons_only(&tabs, true), "pictures alone when chosen");
        // The tab in front keeps its name below its picture (#4121).
        assert!(tab_height(24.0, 60.0, false) > tab_height(24.0, 60.0, true));
        assert!(!crate::settings::Settings::default().docker_tabs_icons_only);
        // Drawn: five panels in a tall column, then a short one.
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for tab in [
            DockerTab::Properties,
            DockerTab::Objects,
            DockerTab::Transformations,
            DockerTab::AlignDistribute,
            DockerTab::Blend,
        ] {
            if !app.open_dockers.contains(&tab) {
                app.move_docker(tab, DockerPlace::Right, None);
            }
        }
        let run = |app: &mut App, height: f32| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(27.0, height),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| tab_strip(app, ui, DockerPlace::Right));
            out.textures_delta.clear();
            ctx.data(|d| d.get_temp::<StripLayout>(strip_id(DockerPlace::Right)))
                .expect("laid out")
                .tabs
        };
        let tall = run(&mut app, 2000.0);
        assert!(tall.iter().all(|(_, r)| r.height() > 60.0), "{tall:?}");
        let n = tall.len() as f32;
        // A short column keeps the names (it slides, #950).
        let short = run(&mut app, TITLE_H + 30.0 + n * 60.0);
        assert_eq!(short.len(), tall.len());
        for ((_, a), (_, b)) in short.iter().zip(&tall) {
            assert!((a.height() - b.height()).abs() < 0.5, "{a:?} {b:?}");
        }
        // Icons only chosen: the pictures alone, in any column, but for
        // the panel in front, which keeps its name (#4121).
        app.settings.docker_tabs_icons_only = true;
        let compact = run(&mut app, 2000.0);
        let (_, front, _) = app.docker_column(DockerPlace::Right);
        for (tab, r) in &compact {
            if *tab == front {
                assert!(r.height() > 60.0, "{tab:?} {r:?}");
            } else {
                assert!((r.height() - 54.0).abs() < 0.5, "{tab:?} {r:?}");
            }
        }
    }

    /// A split column whose upper tabs are taller than the room above the
    /// lower docker: the upper tabs show their pictures alone (the one in
    /// front keeps its name) and stay above the line (#4533).
    #[test]
    fn upper_tabs_of_a_split_column_shrink_to_stay_above_the_lower_docker() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for tab in [
            DockerTab::Properties,
            DockerTab::Objects,
            DockerTab::Transformations,
            DockerTab::AlignDistribute,
            DockerTab::Blend,
            DockerTab::Hints,
        ] {
            if !app.open_dockers.contains(&tab) {
                app.move_docker(tab, DockerPlace::Right, None);
            }
        }
        app.stack_docker(DockerTab::Hints, DockerPlace::Right);
        assert!(app.docker_in_lower(DockerPlace::Right, DockerTab::Hints));
        let lower_y = 420.0;
        let mut run = |app: &mut App| {
            let nr = ctx.cumulative_frame_nr();
            ctx.data_mut(|d| d.insert_temp(lower_top_id(DockerPlace::Right), (nr, lower_y)));
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(27.0, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| tab_strip(app, ui, DockerPlace::Right));
            out.textures_delta.clear();
            ctx.data(|d| d.get_temp::<StripLayout>(strip_id(DockerPlace::Right)))
                .expect("laid out")
        };
        let l = run(&mut app);
        let (_, front, _) = app.docker_column(DockerPlace::Right);
        let upper: Vec<_> = l.tabs[..l.lower_from].to_vec();
        assert!(!upper.is_empty());
        for (tab, r) in &upper {
            assert!(r.bottom() <= lower_y + 0.5, "{tab:?} {r:?} runs past the line");
            if *tab != front {
                assert!((r.height() - 54.0).abs() < 0.5, "{tab:?} {r:?}");
            }
        }
        // The lower group's tab starts at the lower docker.
        let (_, first_lower) = l.tabs[l.lower_from];
        assert!(first_lower.top() >= lower_y - 0.5, "{first_lower:?}");
    }

    /// The pointer over a docker tab shows a close cross at its top; a
    /// click on the cross closes that docker, a click lower on the tab
    /// brings it to the front as before.
    #[test]
    fn a_docker_tab_closes_with_the_cross_at_its_top() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let tabs = app.open_dockers.clone();
        assert!(tabs.len() >= 2, "{tabs:?}");
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(27.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| tab_strip(app, ui, DockerPlace::Right));
            out.textures_delta.clear();
        };
        run(&mut app, Vec::new());
        // The first tab starts under the title band; its cross sits in
        // the slot at its top.
        let first = tabs[0];
        let cross = egui::pos2(13.5, TITLE_H + 2.0 + (CLOSE_SLOT - 2.0) / 2.0);
        let click = |app: &mut App, at: egui::Pos2| {
            run(app, vec![egui::Event::PointerMoved(at)]);
            run(app, vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                run(
                    app,
                    vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            run(app, Vec::new());
        };
        // Lower on the tab: brought to the front, still open.
        app.docker_tab = tabs[1];
        click(&mut app, egui::pos2(13.5, TITLE_H + CLOSE_SLOT + 30.0));
        assert_eq!(app.docker_tab, first);
        assert!(app.open_dockers.contains(&first));
        // On the cross: closed.
        click(&mut app, cross);
        assert!(!app.open_dockers.contains(&first), "{:?}", app.open_dockers);
    }

    /// The docker in front has its tab marked in the colour of the tab in
    /// front, as the document tabs are, in every theme: light blue on the
    /// light themes. It was a grey close to the other tabs' (#2316).
    #[test]
    fn the_tab_of_the_docker_in_front_is_marked() {
        let ctx = crate::theme::ui_context();
        for theme in crate::theme::Theme::ALL {
            crate::theme::set_theme(theme);
            let on = tab_fill(true, false);
            assert_ne!(on, tab_fill(false, false), "{theme:?}");
            assert_ne!(on, tab_fill(false, true), "{theme:?}");
            if theme != crate::theme::Theme::HighContrast {
                assert_eq!(on, Tokens::tab_active(), "{theme:?}");
            }
            let mut app = App::headless();
            let tab = app.open_dockers[0];
            let place = app.docker_place(tab).unwrap_or(DockerPlace::Right);
            app.set_docker_column(place, true, Some(tab));
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(STRIP_W, 600.0),
                    )),
                    ..Default::default()
                },
                |ui| tab_strip(&mut app, ui, place),
            );
            out.textures_delta.clear();
            let filled = out
                .shapes
                .iter()
                .any(|c| matches!(&c.shape, egui::epaint::Shape::Rect(r) if r.fill == on));
            assert!(filled, "{theme:?}: no tab in {on:?}");
        }
        crate::theme::set_theme(crate::theme::Theme::Light);
    }

    /// More docker tabs than the column's height: the mouse wheel over
    /// the column slides it, so the last tab can be clicked to the
    /// front. It lay past the window's bottom edge, out of reach (#950).
    #[test]
    fn docker_tabs_past_the_column_bottom_come_into_reach() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for tab in DockerTab::MENU_GROUPS[0].iter() {
            if !app.open_dockers.contains(tab) {
                app.move_docker(*tab, DockerPlace::Right, None);
            }
        }
        let first = app.open_dockers[0];
        app.docker_tab = first;
        let last = *app.open_dockers.last().unwrap();
        let height = 400.0;
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(27.0, height),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| tab_strip(app, ui, DockerPlace::Right));
            out.textures_delta.clear();
        };
        let click = |app: &mut App, at: egui::Pos2| {
            run(app, vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                run(
                    app,
                    vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            run(app, Vec::new());
        };
        run(&mut app, Vec::new());
        run(&mut app, Vec::new());
        // Wheel down over the column until it slides no further.
        let over = egui::pos2(13.5, height / 2.0);
        for _ in 0..200 {
            run(
                &mut app,
                vec![
                    egui::Event::PointerMoved(over),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -200.0),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                    },
                ],
            );
        }
        for _ in 0..60 {
            run(&mut app, vec![egui::Event::PointerMoved(over)]);
        }
        // The last tab lies just above the add button and the down arrow
        // at the column's foot: a click there brings it to the front.
        click(
            &mut app,
            egui::pos2(
                13.5,
                height - crate::ui::overflow::BUTTON - 22.0 - 8.0 - 30.0,
            ),
        );
        assert_eq!(app.docker_tab, last, "{:?}", app.open_dockers);
    }

    /// A tab dragged along its column and dropped between two other
    /// tabs goes there; the column keeps the tab it had in front (#1051).
    #[test]
    fn a_docker_tab_dragged_along_its_column_changes_the_order() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        let press = |at: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let rect_of = |t: DockerTab| {
            let l = ctx
                .data(|d| d.get_temp::<StripLayout>(strip_id(DockerPlace::Right)))
                .expect("the right column's tabs are laid out");
            l.tabs.iter().find(|(x, _)| *x == t).expect("tab drawn").1
        };
        // A tab pressed at its middle, dragged to `to` and let go there.
        let drag = |app: &mut App, tab: DockerTab, to: egui::Pos2| {
            let from = rect_of(tab).center();
            run(
                app,
                vec![egui::Event::PointerMoved(from), press(from, true)],
            );
            for k in 1..=4 {
                let p = from + (to - from) * (k as f32 / 4.0);
                run(app, vec![egui::Event::PointerMoved(p)]);
            }
            assert!(app.docker_drag.is_some(), "the tab is being dragged");
            run(app, vec![press(to, false)]);
            assert!(app.docker_drag.is_none());
            run(app, Vec::new());
        };
        run(&mut app, Vec::new());
        run(&mut app, Vec::new());
        let before = app.open_dockers.clone();
        assert!(before.len() >= 3, "{before:?}");
        let (front, shown) = (app.docker_tab, app.show_dockers);
        // The last tab dragged onto the top half of the first one: it
        // goes first.
        let last = *before.last().unwrap();
        let first = rect_of(before[0]);
        drag(
            &mut app,
            last,
            egui::pos2(first.center().x, first.top() + CLOSE_SLOT + 4.0),
        );
        let mut want = before.clone();
        want.pop();
        want.insert(0, last);
        assert_eq!(app.open_dockers, want);
        assert_eq!((app.docker_tab, app.show_dockers), (front, shown));
        // And dragged onto the bottom of the last tab it goes last again.
        let end = rect_of(*want.last().unwrap());
        drag(
            &mut app,
            last,
            egui::pos2(end.center().x, end.bottom() - 4.0),
        );
        assert_eq!(app.open_dockers, before);
        assert_eq!((app.docker_tab, app.show_dockers), (front, shown));
    }

    /// The collapse button of a docker column points at the window edge
    /// the column folds toward: right for the right column, left for a
    /// column docked at the left (it pointed right on both sides). Read
    /// from the shapes the window paints.
    #[test]
    fn the_collapse_arrows_point_to_the_side_of_their_column() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.move_docker(DockerTab::Objects, DockerPlace::Left, None);
        app.set_docker_column(DockerPlace::Left, true, Some(DockerTab::Objects));
        app.set_docker_column(DockerPlace::Right, true, Some(DockerTab::Hints));
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(&mut app, ui));
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Left)
        );
        // Which way the triangles drawn in a button's rectangle point:
        // the tip is the corner off the line of the other two.
        let pointing = |place: DockerPlace| -> Vec<f32> {
            let r = ctx
                .read_response(egui::Id::new(("docker_fold", place as u8)))
                .map(|r| r.rect)
                .expect("the collapse button");
            let mut dirs = Vec::new();
            for clipped in &shapes {
                if let egui::Shape::Path(p) = &clipped.shape {
                    if p.points.len() == 3 && p.points.iter().all(|q| r.contains(*q)) {
                        let [a, b, c] = [p.points[0], p.points[1], p.points[2]];
                        let base = (a.x + c.x) / 2.0;
                        dirs.push((b.x - base).signum());
                    }
                }
            }
            dirs
        };
        assert_eq!(pointing(DockerPlace::Right), vec![1.0, 1.0]);
        assert_eq!(pointing(DockerPlace::Left), vec![-1.0, -1.0]);
        // In pictures: the left column's button is mirrored.
        let r = egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(20.0, 20.0));
        let right = fold_arrows(r, false);
        let left = fold_arrows(r, true);
        for (a, b) in right.iter().flatten().zip(left.iter().flatten()) {
            assert!((a.x - 50.0 + (b.x - 50.0)).abs() < 1e-4 && a.y == b.y);
        }
    }

    /// A panel in a window of its own docks back in the column it came
    /// from with Dock Back, and closing its window keeps the window for
    /// when the panel is opened again (#3950).
    #[test]
    fn a_panel_in_its_own_window_docks_back_and_reopens_there() {
        let mut app = App::headless();
        app.show_welcome = false;
        app.move_docker(DockerTab::Objects, DockerPlace::Left, None);
        app.set_docker_own_window(DockerTab::Objects, true);
        assert!(app.docker_in_own_window(DockerTab::Objects));
        app.dock_back(DockerTab::Objects);
        assert_eq!(app.docker_place(DockerTab::Objects), Some(DockerPlace::Left));
        assert!(!app.docker_in_own_window(DockerTab::Objects));
        // Closed in its window, opened again from the Window menu.
        app.set_docker_own_window(DockerTab::Objects, true);
        app.floating_dockers[0].desktop = Some(egui::pos2(2100.0, 80.0));
        app.close_docker(DockerTab::Objects);
        assert_eq!(app.docker_place(DockerTab::Objects), None);
        app.toggle_docker(DockerTab::Objects);
        assert!(app.docker_in_own_window(DockerTab::Objects));
        assert_eq!(
            app.floating_dockers[0].desktop,
            Some(egui::pos2(2100.0, 80.0))
        );
        // Never docked before: Dock Back puts it in the right column.
        app.close_docker(DockerTab::Hints);
        app.set_docker_own_window(DockerTab::Hints, true);
        app.docked_before.retain(|(t, _)| *t != DockerTab::Hints);
        app.dock_back(DockerTab::Hints);
        assert_eq!(app.docker_place(DockerTab::Hints), Some(DockerPlace::Right));
        // A panel closed while docked opens docked as before.
        app.close_docker(DockerTab::Hints);
        app.open_docker(DockerTab::Hints);
        assert_eq!(app.docker_place(DockerTab::Hints), Some(DockerPlace::Right));
    }

    /// A double click on the title of a floating panel docks it back in
    /// the column it came from (#4247).
    #[test]
    fn a_double_click_on_a_floating_title_docks_it_back() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.move_docker(DockerTab::Objects, DockerPlace::Left, None);
        app.move_docker(
            DockerTab::Objects,
            DockerPlace::Floating,
            Some(egui::pos2(500.0, 300.0)),
        );
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Floating)
        );
        let mut time = 0.0;
        let mut run = |app: &mut App, events: Vec<egui::Event>| {
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        for _ in 0..5 {
            run(&mut app, Vec::new());
        }
        let fd = app
            .floating_dockers
            .iter()
            .find(|f| f.tab == DockerTab::Objects)
            .copied()
            .expect("floating");
        let at = fd.pos + egui::vec2(40.0, TITLE_H / 2.0);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            run(&mut app, vec![press(true)]);
            run(&mut app, vec![press(false)]);
        }
        for _ in 0..3 {
            run(&mut app, Vec::new());
        }
        assert_eq!(app.docker_place(DockerTab::Objects), Some(DockerPlace::Left));
    }

    /// A panel given a window of its own (#2884) floats there, keeps it
    /// in the preferences with where the window was, and comes back to
    /// float in the main window. Where windows are embedded (here, as a
    /// test's egui does) it floats as before; its window draws too.
    #[test]
    fn a_panel_goes_to_a_window_of_its_own_and_back() {
        let mut app = App::headless();
        app.show_welcome = false;
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Right)
        );
        app.set_docker_own_window(DockerTab::Objects, true);
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Floating)
        );
        assert!(app.docker_in_own_window(DockerTab::Objects));
        app.floating_dockers[0].desktop = Some(egui::pos2(2100.0, 80.0));
        // Floating elsewhere and back keeps the window.
        app.move_docker(DockerTab::Objects, DockerPlace::Floating, None);
        assert!(app.docker_in_own_window(DockerTab::Objects));
        let setup = app.docker_setup();
        let mut next = App::headless();
        next.set_docker_setup(&setup);
        assert!(next.docker_in_own_window(DockerTab::Objects));
        assert_eq!(
            next.floating_dockers[0].desktop,
            Some(egui::pos2(2100.0, 80.0))
        );
        // Preferences of before have no such fields: a plain floating panel.
        let old: crate::settings::FloatingSetup =
            serde_json::from_str(r#"{"tab":"docker.objects","pos":[10,20],"size":[340,480]}"#)
                .unwrap();
        assert!(!old.own_window && old.desktop.is_none());
        let ctx = crate::theme::ui_context();
        // The main window (the panel floats in it here), then the panel's
        // own window alone.
        for own in [false, false, true, true] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if own {
                    own_window(&mut app, ui.ctx(), DockerTab::Objects);
                } else {
                    crate::ui::root(&mut app, ui);
                }
            });
            out.textures_delta.clear();
        }
        assert!(app.docker_in_own_window(DockerTab::Objects));
        app.set_docker_own_window(DockerTab::Objects, false);
        assert!(!app.docker_in_own_window(DockerTab::Objects));
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Floating)
        );
    }

    /// A docker dragged by its tab (or its title) and dropped near the
    /// left edge goes to the column there, and the window draws with both
    /// columns and a floating docker.
    #[test]
    fn a_docker_dragged_to_a_side_docks_there_and_the_window_draws_them_all() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        run(&mut app, Vec::new());
        // A drag under way (as a tab starts one), the pointer held down
        // at the left edge: the band shows; the release docks it there.
        app.docker_drag = Some(DockerDrag {
            tab: DockerTab::Hints,
            grab: egui::vec2(10.0, 10.0),
            last: None,
        });
        let at = egui::pos2(20.0, 450.0);
        run(
            &mut app,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(app.docker_drag.is_some());
        assert_eq!(app.docker_place(DockerTab::Hints), Some(DockerPlace::Right));
        run(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.docker_drag.is_none());
        assert_eq!(app.docker_place(DockerTab::Hints), Some(DockerPlace::Left));
        assert!(app.show_left_dockers && app.left_tab == DockerTab::Hints);
        // The middle of the window: floating, with its top left corner
        // where the grab point puts it.
        app.docker_drag = Some(DockerDrag {
            tab: DockerTab::Objects,
            grab: egui::vec2(10.0, 10.0),
            last: None,
        });
        let at = egui::pos2(600.0, 300.0);
        run(
            &mut app,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            app.docker_place(DockerTab::Objects),
            Some(DockerPlace::Floating)
        );
        let fd = app.floating_dockers[0];
        assert_eq!(fd.pos, egui::pos2(590.0, 290.0));
        // Both columns and the floating window draw, and the floating
        // window keeps near where it was put.
        for _ in 0..3 {
            run(&mut app, Vec::new());
        }
        let fd = app.floating_dockers[0];
        assert!(
            (fd.pos.x - 590.0).abs() < 2.0 && (fd.pos.y - 290.0).abs() < 2.0,
            "{fd:?}"
        );
        assert!(fd.size.x > 200.0 && fd.size.y > 200.0, "{fd:?}");
        assert_eq!(app.open_dockers, [DockerTab::AiGenerate, DockerTab::Properties]);
        // Dropped at the right edge: back in the default column, in front.
        assert_eq!(
            drop_target(ctx.content_rect(), &[], egui::pos2(1390.0, 400.0)),
            DockerPlace::Right
        );
        app.move_docker(DockerTab::Objects, DockerPlace::Right, None);
        assert!(app.floating_dockers.is_empty());
        assert_eq!(
            app.open_dockers,
            [DockerTab::AiGenerate, DockerTab::Properties, DockerTab::Objects]
        );
        assert_eq!(app.docker_tab, DockerTab::Objects);
        run(&mut app, Vec::new());
    }

    /// Dragging in the outline colour picker, as with the fill: every
    /// colour passed over shows on the outline, but the drag is one undo
    /// step and only the colour it ends on joins the document palette.
    #[test]
    fn an_outline_dragged_in_the_picker_is_one_step_and_one_palette_colour() {
        use tracedraw_core::{Color, Stroke};
        let mut app = App::headless();
        app.settings.palette.auto_update_document = true;
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let stroke = |app: &App| app.doc().find_shape(id).expect("shape").stroke.clone();
        let before = stroke(&app);
        let old = Some(before.clone().unwrap_or_default());
        let steps = |app: &App| app.engine.history_labels().0.len();
        let n = steps(&app);
        let palette = app.doc().palette.clone();
        let colours = [
            Color::rgb8(250, 10, 10),
            Color::rgb8(10, 250, 10),
            Color::rgb8(10, 10, 250),
        ];
        for c in colours {
            let new = Some(Stroke {
                color: c,
                ..old.clone().unwrap_or_default()
            });
            app.patch_selection_stroke_live(&old, &new, &[]);
            assert_eq!(stroke(&app).map(|s| s.color), Some(c));
            assert_eq!(steps(&app), n + 1, "one step for the drag");
            assert_eq!(app.doc().palette, palette, "nothing added while dragging");
        }
        // A frame with the button up ends the drag: the last colour only.
        let ctx = crate::theme::ui_context();
        draw(&ctx, &mut app);
        assert!(app.live_stroke.is_none());
        let added: Vec<Color> = app
            .doc()
            .palette
            .iter()
            .filter(|c| !palette.contains(c))
            .copied()
            .collect();
        assert_eq!(added, vec![colours[2]]);
        assert_eq!(steps(&app), n + 1);
        // One undo takes the whole drag back, palette colour included.
        app.undo();
        assert_eq!(stroke(&app), before);
        assert_eq!(app.doc().palette, palette);
    }

    /// Dragging in the fill colour picker: every colour passed over shows
    /// on the object, but the drag is one undo step and only the colour
    /// it ends on joins the document palette, when the button is let go.
    #[test]
    fn a_fill_dragged_in_the_picker_is_one_step_and_one_palette_colour() {
        use tracedraw_core::Color;
        let mut app = App::headless();
        app.settings.palette.auto_update_document = true;
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let before_fill = app.doc().find_shape(id).expect("shape").fill.clone();
        let steps = |app: &App| app.engine.history_labels().0.len();
        let n = steps(&app);
        let palette = app.doc().palette.clone();
        let colours = [
            Color::rgb8(250, 10, 10),
            Color::rgb8(10, 250, 10),
            Color::rgb8(10, 10, 250),
        ];
        for c in colours {
            app.apply_fill_live(Fill::Solid(c));
            assert_eq!(
                app.doc().find_shape(id).expect("shape").fill,
                Fill::Solid(c)
            );
            assert_eq!(steps(&app), n + 1, "one step for the drag");
            assert_eq!(app.doc().palette, palette, "nothing added while dragging");
        }
        // A frame with the button up ends the drag: the last colour only.
        let ctx = crate::theme::ui_context();
        draw(&ctx, &mut app);
        assert!(app.live_fill.is_none());
        let added: Vec<Color> = app
            .doc()
            .palette
            .iter()
            .filter(|c| !palette.contains(c))
            .copied()
            .collect();
        assert_eq!(added, vec![colours[2]]);
        assert_eq!(steps(&app), n + 1);
        // One undo takes the whole drag back, palette colour included.
        app.undo();
        assert_eq!(app.doc().find_shape(id).expect("shape").fill, before_fill);
        assert_eq!(app.doc().palette, palette);
        // A new drag after other work starts its own step.
        app.apply_fill_live(Fill::Solid(colours[0]));
        app.end_live_fill();
        app.apply_fill_live(Fill::Solid(colours[1]));
        app.end_live_fill();
        assert_eq!(steps(&app), n + 2);
    }

    /// A procedural fill shows its section in the Properties panel: the
    /// pattern's name, the numbers the pattern uses (and not the others)
    /// and the colour rows; a change of one number through the panel's
    /// path is one undo step that goes into each object's own fill, which
    /// keeps its other numbers (#1212).
    #[test]
    fn procedural_fill_section_shows_its_fields_and_patches_one_at_a_time() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let mut ids = Vec::new();
        for x in [10.0, 70.0] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 40.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            ids.push(id);
        }
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        // The Outline section closed, so the fill's rows are in view (the
        // docker paints only what its scroll area shows).
        app.settings.properties_closed = vec!["outline".into()];
        let mut spirals = Procedural::new(ProceduralPattern::Spirals, Color::rgb8(200, 0, 0));
        spirals.params.size_mm = 8.0;
        app.select(vec![ids[0]]);
        app.apply_fill(Fill::Procedural(spirals.clone()));
        let texts = painted_texts(&ctx, &mut app);
        let count = |t: &str| texts.iter().filter(|x| x.as_str() == t).count();
        assert_eq!(count("Spirals"), 1, "{texts:?}");
        assert_eq!(count("line width mm"), 1, "{texts:?}");
        assert_eq!(count("turns"), 1, "{texts:?}");
        assert_eq!(count("Foreground"), 1, "{texts:?}");
        assert_eq!(count("Background"), 1, "{texts:?}");
        // Spirals have no cover, amplitude or specks; the seed is the
        // speckle's.
        assert_eq!(
            count("cover %") + count("amplitude %") + count("specks per tile"),
            0
        );
        let seeds = count("Seed");
        let mut speckle = spirals.clone();
        speckle.pattern = ProceduralPattern::Speckle;
        app.apply_fill(Fill::Procedural(speckle));
        let texts = painted_texts(&ctx, &mut app);
        assert_eq!(texts.iter().filter(|x| x.as_str() == "Speckle").count(), 1);
        assert_eq!(
            texts
                .iter()
                .filter(|x| x.as_str() == "specks per tile")
                .count(),
            1
        );
        assert_eq!(
            texts.iter().filter(|x| x.as_str() == "Seed").count(),
            seeds + 1
        );

        // Two objects, tiles of 8 and 20 mm: a new line width goes into
        // both as one step, their sizes kept.
        let mut big = spirals.clone();
        big.params.size_mm = 20.0;
        app.select(vec![ids[1]]);
        app.apply_fill(Fill::Procedural(big.clone()));
        app.select(ids.clone());
        let steps = |app: &App| app.engine.history_labels().0.len();
        let n = steps(&app);
        let old = Fill::Procedural(spirals.clone());
        let mut wide = spirals.clone();
        wide.params.line_width_mm = 1.5;
        app.patch_selection_fill(&old, &Fill::Procedural(wide), &[]);
        assert_eq!(steps(&app), n + 1);
        let fill_of = |app: &App, id| app.doc().find_shape(id).expect("shape").fill.clone();
        let (Fill::Procedural(a), Fill::Procedural(b)) =
            (fill_of(&app, ids[0]), fill_of(&app, ids[1]))
        else {
            panic!("procedural fills");
        };
        assert_eq!((a.params.line_width_mm, b.params.line_width_mm), (1.5, 1.5));
        assert_eq!((a.params.size_mm, b.params.size_mm), (8.0, 20.0));
        // The panel shows the width once, the size as mixed.
        let mix = app.selection_fill_mix();
        assert!(mix.has(FillField::ProceduralSize));
        assert!(!mix.has(FillField::ProceduralLineWidth));
        app.undo();
        let Fill::Procedural(a) = fill_of(&app, ids[0]) else {
            panic!("a procedural fill");
        };
        assert_eq!(a.params.line_width_mm, 0.5);
    }

    /// Every text the frame painted.
    pub(crate) fn painted_texts(ctx: &egui::Context, app: &mut App) -> Vec<String> {
        fn walk(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 1200.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for c in &out.shapes {
            walk(&c.shape, &mut texts);
        }
        texts
    }

    /// The Properties docker shows the gradient's blend direction, steps,
    /// smooth transition and acceleration rows, with the values the fill
    /// has; a change through the fill patching goes into each object's
    /// own gradient as one undo step (#1208).
    #[test]
    fn gradient_blend_rows_show_and_patch() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let mut ids = Vec::new();
        for x in [10.0, 70.0] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 40.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            ids.push(id);
        }
        app.select(ids.clone());
        let mut f = Fountain::two(
            FountainKind::Linear,
            tracedraw_core::Color::BLACK,
            tracedraw_core::Color::WHITE,
            0.0,
        );
        f.steps = 24;
        f.acceleration = -37;
        f.blend_direction = ColorBlend::CounterClockwise;
        app.apply_fill(Fill::Fountain(f.clone()));
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        // The Outline section closed, so the fill's rows are in view (the
        // docker paints only what its scroll area shows).
        toggle_section(&mut app, "outline");
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        let count = |s: &str| texts.iter().filter(|t| t.as_str() == s).count();
        for key in [
            "docker.blend_direction",
            "docker.blend_direct",
            "docker.blend_clockwise",
            "docker.blend_counterclockwise",
            "docker.steps",
            "docker.smooth_transition",
            "docker.fountain_acceleration",
        ] {
            assert!(count(&tr(key)) >= 1, "{key} shows: {texts:?}");
        }
        // The step count and the acceleration as the fill has them.
        assert!(count("24") >= 1, "{texts:?}");
        assert!(count("-37") >= 1, "{texts:?}");
        // Unticked steps hide the count field.
        let mut smooth = f.clone();
        smooth.steps = Fountain::SMOOTH_STEPS;
        app.apply_fill(Fill::Fountain(smooth.clone()));
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert!(!texts.iter().any(|t| t == "24"), "{texts:?}");
        // The second object gets its own angle; an edit of the smooth
        // transition then changes only that on each, in one undo step.
        let mut turned = smooth.clone();
        turned.angle = 60.0;
        app.run(Command::PatchFill {
            shapes: vec![ids[1]],
            fill: Fill::Fountain(turned),
            fields: vec![FillField::Angle],
        });
        let steps = app.engine.history_labels().0.len();
        let mut edited = smooth.clone();
        edited.smooth = true;
        edited.steps = 5;
        app.patch_selection_fill(&Fill::Fountain(smooth), &Fill::Fountain(edited), &[]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        for (i, angle) in [(0, 0.0), (1, 60.0)] {
            let Fill::Fountain(g) = &app.doc().find_shape(ids[i]).expect("shape").fill else {
                panic!("a gradient");
            };
            assert_eq!((g.smooth, g.steps, g.angle), (true, 5, angle));
            assert_eq!(g.blend_direction, ColorBlend::CounterClockwise);
            assert_eq!(g.acceleration, -37);
        }
        app.undo();
        let Fill::Fountain(g) = &app.doc().find_shape(ids[1]).expect("shape").fill else {
            panic!("a gradient");
        };
        assert_eq!((g.smooth, g.steps, g.angle), (false, 256, 60.0));
    }

    /// The Fill part of a pattern fill shows the placement fields, with
    /// one object's values, and the values that differ across two objects
    /// as mixed; a placement change goes into each object's own pattern
    /// (each keeps its tile) as one undo step.
    #[test]
    fn pattern_placement_fields_show_and_patch_each_pattern() {
        use tracedraw_core::style::PatternPlacement;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let pattern = |tile: PatternTile, rotation: f64| {
            Fill::Pattern(Pattern::TwoColor {
                tile,
                front: tracedraw_core::Color::BLACK,
                back: tracedraw_core::Color::WHITE,
                size_mm: 10.0,
                placement: PatternPlacement {
                    rotation,
                    ..PatternPlacement::default()
                },
            })
        };
        let mut ids = Vec::new();
        for (x, tile, rotation) in [
            (10.0, PatternTile::Checker, 0.0),
            (70.0, PatternTile::Dots, 33.0),
        ] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 40.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: pattern(tile, rotation),
            });
            ids.push(id);
        }
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        // The Outline part closed, so the whole Fill part is in view.
        app.settings.properties_closed = vec!["outline".into()];
        let mixed = tr("docker.mixed");
        app.select(ids[1..].to_vec());
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        for key in [
            "docker.tile_size",
            "docker.mirror_tiles",
            "docker.row_column_offset",
            "docker.transform_with_object",
        ] {
            assert!(texts.iter().any(|t| *t == tr(key)), "{key}: {texts:?}");
        }
        assert!(!texts.contains(&mixed));
        assert!(
            texts.iter().any(|t| t.starts_with("33")),
            "the rotation shows: {texts:?}"
        );
        // Both: the tiles differ, so do the rotations; the panel says so.
        app.select(ids.clone());
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert!(texts.contains(&mixed), "{texts:?}");
        assert!(!texts.iter().any(|t| t.starts_with("33")), "{texts:?}");
        let mix = app.selection_fill_mix();
        assert!(mix.fields.contains(&FillField::TileRotation) && mix.has(FillField::All));

        // A rotation set on the selection: each object's own tile turned,
        // one step.
        let steps = |app: &App| app.engine.history_labels().0.len();
        let n = steps(&app);
        let old = pattern(PatternTile::Checker, 0.0);
        let new = pattern(PatternTile::Checker, 45.0);
        app.patch_selection_fill(&old, &new, &[]);
        assert_eq!(steps(&app), n + 1);
        for (id, tile) in ids.iter().zip([PatternTile::Checker, PatternTile::Dots]) {
            let s = app.doc().find_shape(*id).expect("shape");
            let Fill::Pattern(p) = &s.fill else {
                panic!("a pattern");
            };
            assert!(matches!(p, Pattern::TwoColor { tile: t, .. } if *t == tile));
            assert_eq!(p.placement().rotation, 45.0);
        }
    }

    /// Two objects with different outline colours and widths: the panel
    /// shows the colour and the width as mixed (no colour, an empty width
    /// box); one object alone shows its values.
    #[test]
    fn mixed_values_show_empty() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        // Widths in millimetres, as the numbers below are.
        app.settings.outline_units = crate::app::Units::Millimeters.id().to_string();
        let mut ids = Vec::new();
        for (x, c, w) in [
            (10.0, tracedraw_core::Color::rgb8(0, 0, 255), 1.234),
            (70.0, tracedraw_core::Color::rgb8(255, 255, 0), 3.456),
        ] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 40.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: Some(Stroke::new(c, w)),
            });
            ids.push(id);
        }
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        let mixed = tr("docker.mixed");
        app.select(ids[..1].to_vec());
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert!(!texts.iter().any(|t| *t == mixed));
        assert!(texts.iter().any(|t| t == "1.234"), "the width shows");
        app.select(ids.clone());
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert!(texts.iter().any(|t| *t == mixed), "the colour is mixed");
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("1.234") || t.contains("3.456")),
            "no width shows: {:?}",
            texts
                .iter()
                .filter(|t| t.contains("1.234") || t.contains("3.456"))
                .collect::<Vec<_>>()
        );
        let mix = app.selection_stroke_mix();
        assert!(mix.has(StrokeField::Width) && mix.has(StrokeField::Paint));
    }

    /// #1210: the outline section has the Arrowhead editor's "..." after
    /// each arrowhead list and Share attributes after the end's; a click
    /// on Share attributes gives the end the start's head as one step.
    #[test]
    fn the_arrowhead_editor_and_share_attributes_sit_beside_the_lists() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let mut p = tracedraw_core::geometry::BezPath::new();
        p.move_to((10.0, 50.0));
        p.line_to((60.0, 50.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: p,
                closed: false,
            })
            .expect("line");
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke {
                start_arrow: tracedraw_core::Arrowhead::Diamond,
                ..Stroke::new(tracedraw_core::Color::BLACK, 1.0)
            }),
        });
        app.select(vec![id]);
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        let frame = |app: &mut App, events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
            fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => out.push((
                        t.galley.text().to_string(),
                        egui::Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 1900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            texts
        };
        for _ in 0..3 {
            frame(&mut app, Vec::new());
        }
        let texts = frame(&mut app, Vec::new());
        let share = tr("arrowhead_editor.share");
        assert_eq!(
            texts.iter().filter(|(t, _)| *t == share).count(),
            1,
            "{texts:?}"
        );
        assert!(
            texts.iter().filter(|(t, _)| t == "...").count() >= 2,
            "the editor buttons: {texts:?}"
        );
        // Share attributes: the end takes the start's diamond, one step.
        let at = texts
            .iter()
            .find(|(t, _)| *t == share)
            .map(|(_, r)| r.center())
            .expect("Share attributes");
        let steps = app.engine.history_labels().0.len();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&mut app, vec![press(true)]);
        frame(&mut app, vec![press(false)]);
        frame(&mut app, Vec::new());
        let s = app
            .doc()
            .find_shape(id)
            .and_then(|s| s.stroke.clone())
            .expect("outline");
        assert!(s.share_arrowheads);
        assert_eq!(s.end_arrow, tracedraw_core::Arrowhead::Diamond);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        // The "..." asks for the editor on that end.
        let dots: Vec<egui::Pos2> = texts
            .iter()
            .filter(|(t, _)| t == "...")
            .map(|(_, r)| r.center())
            .collect();
        let first = dots[0];
        let press = |pressed| egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![egui::Event::PointerMoved(first)]);
        frame(&mut app, vec![press(true)]);
        frame(&mut app, vec![press(false)]);
        frame(&mut app, Vec::new());
        assert!(
            matches!(app.dialog, crate::ui::dialogs::Dialog::ArrowheadEditor(_)),
            "{:?}",
            app.dialog
        );
    }

    /// The outline's paint editor works on the outline: uniform is its
    /// colour, the other kinds its own fill, none takes it away.
    #[test]
    fn outline_paint_offers_every_fill_kind() {
        let red = tracedraw_core::Color::rgb8(255, 0, 0);
        let mut s = tracedraw_core::Stroke::new(red, 1.0);
        assert_eq!(outline_paint_of(&s), Fill::Solid(red));
        let texture = Fill::Texture(Texture {
            kind: TextureKind::Wood,
            color_a: red,
            color_b: tracedraw_core::Color::WHITE,
            scale: 5.0,
            seed: 1,
        });
        for paint in [
            Fill::linear(red, tracedraw_core::Color::WHITE, 0.0),
            Fill::Pattern(Pattern::TwoColor {
                tile: PatternTile::Dots,
                front: red,
                back: tracedraw_core::Color::WHITE,
                size_mm: 4.0,
                placement: Default::default(),
            }),
            texture,
            Fill::Mesh(tracedraw_core::Mesh::new(
                tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                1,
                1,
                red,
            )),
        ] {
            assert!(!set_outline_paint(&mut s, paint.clone()));
            assert_eq!(s.fill.as_deref(), Some(&paint));
            assert_eq!(outline_paint_of(&s), paint);
        }
        let blue = tracedraw_core::Color::rgb8(0, 0, 255);
        assert!(!set_outline_paint(&mut s, Fill::Solid(blue)));
        assert_eq!((s.color, s.fill.is_none()), (blue, true));
        assert!(set_outline_paint(&mut s, Fill::None));
        // A plain colour kept as the outline's fill reads as uniform.
        s.fill = Some(Box::new(Fill::Solid(red)));
        assert_eq!(outline_paint_of(&s), Fill::Solid(blue));
        assert_eq!(fountain_kind_key(FountainKind::Shaped), "fill.shaped");
        assert_ne!(tr("fill.shaped"), "fill.shaped");
    }

    /// The Properties docker has the same titled sections with and without
    /// a selection, so each row of paint kinds is named; Add Outline and
    /// Add Fill show only once there is an outline or a fill to add to;
    /// the corner names are never cut short (#487).
    #[test]
    fn properties_sections_are_titled_and_add_buttons_need_a_paint() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.settings.autocorrect.enabled = false;
        app.settings.properties_closed.clear();
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        let count = |texts: &[String], key: &str| texts.iter().filter(|t| **t == tr(key)).count();
        // Nothing selected: an Outline title over the outline's kinds and
        // a Fill title over the fill's.
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert_eq!(count(&texts, "docker.fill"), 1, "{texts:?}");
        assert!(
            count(&texts, "docker.outline") >= 2,
            "title and box: {texts:?}"
        );
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 2.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: None,
        });
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::None,
        });
        app.select(vec![id]);
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert_eq!(count(&texts, "docker.add_outline"), 0, "{texts:?}");
        assert_eq!(count(&texts, "docker.add_fill"), 0, "{texts:?}");
        // Every corner named in full.
        for key in [
            "toolbar.corner_top_left",
            "toolbar.corner_top_right",
            "toolbar.corner_bottom_left",
            "toolbar.corner_bottom_right",
        ] {
            let name = tr(key);
            assert!(
                texts.iter().any(|t| t.replace('\n', " ") == name),
                "{name} cut short: {texts:?}"
            );
        }
        assert!(!texts.iter().any(|t| t.ends_with('\u{2026}')), "{texts:?}");
        // With an outline and a fill, a further one can be added.
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke::new(tracedraw_core::Color::BLACK, 1.0)),
        });
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(tracedraw_core::Color::BLACK),
        });
        draw(&ctx, &mut app);
        let texts = painted_texts(&ctx, &mut app);
        assert_eq!(count(&texts, "docker.add_outline"), 1, "{texts:?}");
        assert_eq!(count(&texts, "docker.add_fill"), 1, "{texts:?}");
    }

    /// Every outline option stays in the Properties docker, with and
    /// without a selection: the common ones in view, the mitre limit and
    /// the nib under an Advanced header that a click opens (open at once
    /// when one of them is set), and no label cut short (#487).
    #[test]
    fn every_outline_option_is_in_the_properties_docker() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.settings.autocorrect.enabled = false;
        app.settings.properties_closed.clear();
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        // The texts painted, with where they are.
        let frame = |app: &mut App, events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
            fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => out.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 1900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            texts
        };
        // The choices of Caps, Corners, Dash and Position are pictures
        // (their names are in the tips), so only the rows' labels are
        // text.
        let common = [
            "docker.hairline",
            "fxp.width",
            "docker.caps",
            "docker.corners",
            "docker.miter_limit",
            "docker.dash",
            "docker.align_dashes",
            "docker.edit_line_style",
            "docker.outline_position",
            "docker.behind_fill",
            "docker.scale_with_object",
            "docker.outline_advanced",
        ];
        let advanced = [
            "docker.nib_stretch",
            "docker.nib_angle_lc",
        ];
        let has = |texts: &[(String, egui::Rect)], key: &str| {
            let want = tr(key);
            texts
                .iter()
                .any(|(t, _)| t.replace('\n', " ") == want || t.starts_with(&want))
        };
        let check = |app: &mut App, what: &str| {
            for _ in 0..3 {
                frame(app, Vec::new());
            }
            let texts = frame(app, Vec::new());
            for key in common
                .iter()
                .chain(["docker.arrow_start", "docker.arrow_end"].iter())
            {
                assert!(has(&texts, key), "{what}: {key} missing in {texts:?}");
            }
            for key in advanced {
                assert!(!has(&texts, key), "{what}: {key} not under Advanced");
            }
            assert!(
                !texts.iter().any(|(t, _)| t.ends_with('\u{2026}')),
                "{what}: a label cut short in {texts:?}"
            );
            // The outline's settings come in titled groups (#2573), each
            // title above its first setting and below the group before.
            let y_of = |key: &str| {
                let want = tr(key);
                texts
                    .iter()
                    .find(|(t, _)| *t == want)
                    .or_else(|| texts.iter().find(|(t, _)| t.starts_with(&want)))
                    .map(|(_, r)| r.center().y)
                    .unwrap_or_else(|| panic!("{what}: {key} missing in {texts:?}"))
            };
            let mut last = f32::MIN;
            for (title, first) in [
                ("docker.group_appearance", "docker.hairline"),
                ("docker.group_caps_corners", "docker.caps"),
                ("docker.group_arrowheads", "arrowhead_editor.share"),
                ("docker.group_line_style", "docker.dash"),
                ("docker.group_position", "docker.outline_position"),
            ] {
                let (t, f) = (y_of(title), y_of(first));
                assert!(
                    last < t && t < f,
                    "{what}: {title} at {t} not between {last} and {first} at {f}"
                );
                last = f;
            }
            // A click on the header shows the rest.
            let at = texts
                .iter()
                .find(|(t, _)| *t == tr("docker.outline_advanced"))
                .map(|(_, r)| r.center())
                .expect("the Advanced header");
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, vec![egui::Event::PointerMoved(at)]);
            frame(app, vec![press(true)]);
            frame(app, vec![press(false)]);
            for _ in 0..3 {
                frame(app, Vec::new());
            }
            let texts = frame(app, Vec::new());
            for key in advanced {
                assert!(
                    has(&texts, key),
                    "{what}: {key} missing when open: {texts:?}"
                );
            }
            assert!(!texts.iter().any(|(t, _)| t.ends_with('\u{2026}')));
            // Closed again for the next check.
            frame(app, vec![egui::Event::PointerMoved(at)]);
            frame(app, vec![press(true)]);
            frame(app, vec![press(false)]);
        };
        // Nothing selected: the outline of new objects (mitred corners, so
        // the mitre limit shows).
        let mut pen = app.default_stroke().unwrap_or_default();
        pen.join = tracedraw_core::LineJoin::Miter;
        app.change_defaults(
            &crate::defaults::DefaultChange::Outline(Some(pen.clone())),
            [true, true, true],
        );
        check(&mut app, "nothing selected");
        // An object with that outline.
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(pen.clone()),
        });
        app.select(vec![id]);
        check(&mut app, "a rectangle");
        // A nib set away from its default: the header comes open.
        let ctx2 = crate::theme::ui_context();
        let mut app2 = App::headless();
        app2.show_welcome = false;
        app2.settings.autocorrect.enabled = false;
        app2.settings.properties_closed.clear();
        app2.show_dockers = true;
        app2.docker_tab = DockerTab::Properties;
        let id = app2
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app2.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke {
                nib_angle: 30.0,
                ..pen
            }),
        });
        app2.select(vec![id]);
        for _ in 0..3 {
            draw(&ctx2, &mut app2);
        }
        let texts = painted_texts(&ctx2, &mut app2);
        // The slider's label, with the colon the slider adds.
        assert!(
            texts
                .iter()
                .any(|t| t.trim_end_matches(':') == tr("docker.nib_angle_lc")),
            "{texts:?}"
        );
    }

    /// The Properties docker keeps its default width with every section
    /// open, whatever the object, its fill, outline and transparency, in
    /// the languages with the longest words: no section needs more room
    /// than the docker has, and selecting an object never widens it.
    #[test]
    fn properties_sections_fit_the_default_docker_width() {
        use tracedraw_core::geometry::{Point, Rect};
        use tracedraw_core::Color;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.settings.autocorrect.enabled = false;
        app.settings.properties_closed.clear();
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 2.0,
                corners: None,
            })
            .expect("rect");
        let ellipse = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(70.0, 10.0, 120.0, 40.0),
                arc: None,
            })
            .expect("ellipse");
        let polygon = app
            .new_shape(ShapeKind::Polygon {
                rect: Rect::new(130.0, 10.0, 170.0, 40.0),
                points: 5,
                sharpness: 50.0,
                complex: None,
                twist: 0.0,
                bend: 0.0,
            })
            .expect("polygon");
        app.start_text(Point::new(20.0, 80.0), None);
        app.text_insert("Docker test");
        app.finish_text();
        let text = app.selection[0];
        app.start_text(
            Point::new(20.0, 100.0),
            Some(tracedraw_core::geometry::Size::new(60.0, 30.0)),
        );
        app.text_insert("Paragraph");
        app.finish_text();
        let paragraph = app.selection[0];
        app.select(vec![ellipse]);
        app.duplicate();
        app.convert_to_bitmap(50.0, true);
        let bitmap = app.selection[0];
        app.select(Vec::new());
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        let overflow = |ctx: &egui::Context, app: &mut App| {
            for _ in 0..3 {
                draw(ctx, app);
            }
            let need: f32 = ctx
                .data(|d| d.get_temp(egui::Id::new("docker_overflow")))
                .expect("the docker is drawn");
            let width = egui::containers::panel::PanelState::load(ctx, egui::Id::new("dockers"))
                .map(|s| s.size().x)
                .expect("the docker is shown");
            (need, width)
        };
        let red = Color::rgb8(255, 0, 0);
        let fills = [
            Fill::Solid(red),
            Fill::linear(red, Color::WHITE, 0.0),
            Fill::Pattern(Pattern::TwoColor {
                tile: PatternTile::Dots,
                front: red,
                back: Color::WHITE,
                size_mm: 5.0,
                placement: Default::default(),
            }),
            Fill::Texture(tracedraw_core::style::Texture {
                kind: tracedraw_core::style::TextureKind::Wood,
                color_a: red,
                color_b: Color::WHITE,
                scale: 5.0,
                seed: 1,
            }),
        ];
        for lang in ["en", "de", "ru", "pt-BR"] {
            crate::i18n::with_thread_language(lang, || {
                app.select(Vec::new());
                let (need, empty) = overflow(&ctx, &mut app);
                assert!(need <= 0.5, "{lang}, nothing selected: {need} too wide");
                assert!(empty <= 341.0, "{lang}: {empty}");
                for (name, id) in [
                    ("rectangle", rect),
                    ("ellipse", ellipse),
                    ("polygon", polygon),
                    ("text", text),
                    ("paragraph", paragraph),
                    ("bitmap", bitmap),
                ] {
                    app.select(vec![id]);
                    let (need, w) = overflow(&ctx, &mut app);
                    assert!(need <= 0.5, "{lang}, {name}: {need} too wide");
                    assert!((w - empty).abs() < 1.0, "{lang}, {name}: {w} after {empty}");
                }
                app.select(vec![rect]);
                for (k, fill) in fills.iter().enumerate() {
                    app.apply_fill(fill.clone());
                    for kind in 0..4u8 {
                        app.transparency_default.set_kind(kind);
                        let t = app.transparency_default.clone();
                        app.patch_transparency(&t, &[crate::mixed::TransparencyField::Kind]);
                        let (need, w) = overflow(&ctx, &mut app);
                        assert!(need <= 0.5, "{lang}, fill {k}, transparency {kind}: {need}");
                        assert!((w - empty).abs() < 1.0, "{lang}, fill {k}: {w}");
                    }
                    // Every type of the type buttons, vector and bitmap
                    // patterns too (#1439).
                    for ty in crate::ui::transparency_docker::TransparencyType::ALL {
                        let Some(mask) = ty.default_mask() else {
                            continue;
                        };
                        app.transparency_default.mask = mask;
                        let t = app.transparency_default.clone();
                        app.patch_transparency(&t, &[crate::mixed::TransparencyField::Mask]);
                        let (need, w) = overflow(&ctx, &mut app);
                        assert!(need <= 0.5, "{lang}, fill {k}, {ty:?}: {need}");
                        assert!((w - empty).abs() < 1.0, "{lang}, fill {k}, {ty:?}: {w}");
                    }
                }
            });
        }
    }

    /// #2200: a click on a section's button at the top shows that
    /// section alone, a second click on it all of them again; with Ctrl
    /// or Shift the section opens or closes beside the others. The
    /// sections of other kinds of object are closed too, so text selected
    /// next still shows the section picked.
    #[test]
    fn a_section_button_shows_its_section_alone() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        // What a rectangle shows.
        let shown = [
            "outline",
            "fill",
            "transparency",
            "corners",
            "effects",
            "summary",
        ];
        let open = |app: &App| -> Vec<&'static str> {
            PROPERTIES_SECTIONS
                .into_iter()
                .filter(|s| !app.settings.properties_closed.iter().any(|c| c == s))
                .collect()
        };
        assert_eq!(open(&app).len(), PROPERTIES_SECTIONS.len());
        // Fill alone; the button's tip says so.
        pick_section(&mut app, "fill", &shown, false);
        assert_eq!(open(&app), ["fill"]);
        crate::ui::tips::start_recording();
        draw(&ctx, &mut app);
        let tips = crate::ui::tips::recorded();
        assert!(
            tips.contains(&crate::ui::tips::pair(
                "docker.fill",
                "docker.section_pick_hint"
            )),
            "{tips:?}"
        );
        // Another button: that section alone.
        pick_section(&mut app, "summary", &shown, false);
        assert_eq!(open(&app), ["summary"]);
        // With Ctrl or Shift: beside the others, and closed again.
        pick_section(&mut app, "outline", &shown, true);
        assert_eq!(open(&app), ["outline", "summary"]);
        pick_section(&mut app, "outline", &shown, true);
        assert_eq!(open(&app), ["summary"]);
        // The button of the only open section: all of them again.
        pick_section(&mut app, "summary", &shown, false);
        assert_eq!(open(&app).len(), PROPERTIES_SECTIONS.len());
        assert!(app.settings.properties_closed.is_empty());
        // A section the selection does not have, open from before, does
        // not count: Fill is the only one open of those shown.
        app.settings.properties_closed = shown
            .iter()
            .filter(|s| **s != "fill")
            .map(|s| s.to_string())
            .collect();
        assert!(open(&app).contains(&"character"));
        pick_section(&mut app, "fill", &shown, false);
        assert!(app.settings.properties_closed.is_empty());
        // The headers still open and close one section.
        toggle_section(&mut app, "fill");
        assert_eq!(app.settings.properties_closed, ["fill"]);
        draw(&ctx, &mut app);

        // The buttons themselves: a click, then a click with Ctrl held.
        app.settings.properties_closed.clear();
        draw(&ctx, &mut app);
        let click = |app: &mut App, id: &str, modifiers: egui::Modifiers| {
            let rect: egui::Rect = ctx
                .data(|d| d.get_temp(section_button_id(id)))
                .expect("the button is drawn");
            let at = rect.center();
            for pressed in [true, false] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 900.0),
                    )),
                    events: vec![
                        egui::Event::ModifiersChanged(modifiers),
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers,
                        },
                    ],
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
            }
            draw(&ctx, app);
        };
        click(&mut app, "transparency", egui::Modifiers::NONE);
        assert_eq!(open(&app), ["transparency"], "a click");
        click(&mut app, "fill", egui::Modifiers::COMMAND);
        assert_eq!(open(&app), ["fill", "transparency"], "a click with Ctrl");
        click(&mut app, "fill", egui::Modifiers::NONE);
        assert_eq!(open(&app), ["fill"]);
        click(&mut app, "fill", egui::Modifiers::NONE);
        assert!(app.settings.properties_closed.is_empty(), "all again");
    }

    /// The classic layout: the button at the end of the section row
    /// switches to it; the docker then shows one section, the one whose
    /// tab was clicked, under a plain title, with the outline in short
    /// rows (width list, arrowheads, calligraphy); the button switches
    /// back to the grouped layout.
    #[test]
    fn the_classic_layout_shows_one_section_per_tab() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        // A uniform fill, so the Fill tab shows its colour.
        app.set_default_properties(tracedraw_core::DefaultKind::Graphic, |p| {
            p.fill = Fill::Solid(Color::BLACK)
        });
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        draw(&ctx, &mut app);
        let click = |app: &mut App, rect: egui::Rect| {
            let at = rect.center();
            for pressed in [true, false] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 900.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
            }
            draw(&ctx, app);
        };
        let layout_button = |ctx: &egui::Context| -> egui::Rect {
            ctx.data(|d| d.get_temp(egui::Id::new("properties_layout_button")))
                .expect("the layout button is drawn")
        };
        assert!(!app.settings.properties_classic, "grouped by default");
        click(&mut app, layout_button(&ctx));
        assert!(app.settings.properties_classic);
        // The outline first, in its classic rows.
        let texts = painted_texts(&ctx, &mut app);
        let has = |t: &[String], key: &str| {
            let want = tr(key);
            let want = want.trim_end_matches(':');
            t.iter().any(|s| s.trim_end_matches(':') == want)
        };
        assert!(has(&texts, "docker.outline"), "{texts:?}");
        assert!(has(&texts, "outline_pen.calligraphy"), "{texts:?}");
        assert!(has(&texts, "docker.group_arrowheads"), "{texts:?}");
        assert!(has(&texts, "docker.miter_limit"), "{texts:?}");
        assert!(!has(&texts, "docker.group_caps_corners"), "no grouped headings");
        assert!(!has(&texts, "docker.transparency"), "one section: {texts:?}");
        // The fill tab: the fill alone.
        let fill_tab: egui::Rect = ctx
            .data(|d| d.get_temp(section_button_id("fill")))
            .expect("the fill tab is drawn");
        click(&mut app, fill_tab);
        assert_eq!(app.settings.properties_tab, "fill");
        let texts = painted_texts(&ctx, &mut app);
        assert!(has(&texts, "docker.fill"), "{texts:?}");
        assert!(!has(&texts, "outline_pen.calligraphy"), "{texts:?}");
        // A uniform fill: the picker laid open, its model on a row.
        assert!(has(&texts, "docker.model"), "{texts:?}");
        // The summary: its labels on the right of a column.
        let summary_tab: egui::Rect = ctx
            .data(|d| d.get_temp(section_button_id("summary")))
            .expect("the summary tab is drawn");
        click(&mut app, summary_tab);
        let texts = painted_texts(&ctx, &mut app);
        assert!(has(&texts, "docker.summary_layer"), "{texts:?}");
        // A jump to the outline (from the status bar) picks its tab.
        app.properties_open = Some(1);
        draw(&ctx, &mut app);
        assert_eq!(app.settings.properties_tab, "outline");
        // And back to the grouped layout.
        click(&mut app, layout_button(&ctx));
        assert!(!app.settings.properties_classic);
        let texts = painted_texts(&ctx, &mut app);
        assert!(has(&texts, "docker.group_caps_corners"), "{texts:?}");
    }

    /// The classic outline's width list: None takes the outline away, a
    /// width gives one back in black, and changes an outline's width.
    #[test]
    fn the_classic_outline_width_list_sets_none_and_widths() {
        let black = tracedraw_core::Color::BLACK;
        let mut stroke = Some(Stroke {
            width: 1.0,
            color: tracedraw_core::Color::rgb8(255, 0, 0),
            ..Stroke::default()
        });
        let red = tracedraw_core::Color::rgb8(255, 0, 0);
        let seen = |s: &Option<Stroke>| s.as_ref().map(|s| (s.width, s.color));
        classic::pick_width(&mut stroke, Some(2.0), black);
        assert_eq!(seen(&stroke), Some((2.0, red)));
        classic::pick_width(&mut stroke, None, black);
        assert!(stroke.is_none());
        classic::pick_width(&mut stroke, Some(Stroke::HAIRLINE), black);
        assert_eq!(seen(&stroke), Some((Stroke::HAIRLINE, black)));
    }

    /// The arrows beside a further fill or outline move it one place in
    /// paint order; the second trades places with the first, and with no
    /// first outline it stays.
    #[test]
    fn further_paint_moves_one_place_at_a_time() {
        let mut base = 1;
        let mut extras = [2, 3, 4];
        paint_order_step(Some(&mut base), &mut extras, 2, true);
        assert_eq!((base, extras), (1, [2, 4, 3]));
        paint_order_step(Some(&mut base), &mut extras, 0, true);
        assert_eq!((base, extras), (2, [1, 4, 3]));
        paint_order_step(Some(&mut base), &mut extras, 1, false);
        assert_eq!((base, extras), (2, [1, 3, 4]));
        paint_order_step(Some(&mut base), &mut extras, 2, false);
        assert_eq!((base, extras), (2, [1, 3, 4]));
        paint_order_step(None, &mut extras, 0, true);
        assert_eq!(extras, [1, 3, 4]);
    }

    /// #6182: an object with effects made into a clip frame (Place
    /// Inside) keeps them on its frame; Properties > Effects lists them
    /// there, so they can be hidden and edited without taking the frame
    /// apart.
    #[test]
    fn a_clip_frame_lists_the_effects_its_frame_keeps() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 10.0, x + 50.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let frame = rect(&mut app, 10.0);
        let inner = rect(&mut app, 20.0);
        app.edit_bitmap_effects(frame, "Add Effect", |l| {
            l.push(crate::fx::new_effect("gaussian_blur"))
        });
        app.place_inside(vec![inner], frame);
        let clip = app.doc().find_shape(frame).cloned().expect("clip frame");
        let ShapeKind::ClipFrame { frame: kept, .. } = &clip.kind else {
            panic!("not a clip frame: {:?}", clip.kind);
        };
        let shown = effects_wearer(&clip);
        assert_eq!(shown.id, kept.id, "the frame's effects");
        let fx = app.bitmap_effects(shown.id);
        assert_eq!(fx.len(), 1, "{fx:?}");
        assert_eq!(fx[0].id, "gaussian_blur");
        // Its eye there hides it on the frame.
        app.edit_bitmap_effects(shown.id, "Hide Effect", |l| l[0].visible = false);
        assert!(!app.bitmap_effects(shown.id)[0].visible);
        // An object without a clip frame shows its own.
        let plain = rect(&mut app, 100.0);
        let s = app.doc().find_shape(plain).cloned().unwrap();
        assert_eq!(effects_wearer(&s).id, plain);
    }

    /// #4982: Properties > Effects lists the stackable effects of the
    /// Effects docker only when its box is ticked; off by default.
    #[test]
    fn properties_effects_list_the_stackable_effects_when_asked() {
        assert!(!crate::settings::Settings::default().props_layer_effects);
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        let shown = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| props_layer_effects(app, ui));
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            texts
        };
        let title = tr("layer_fx.title");
        let blur = tr(crate::ui::layer_effects::Kind::GaussianBlur.key());
        let off = shown(&mut app);
        assert!(off.contains(&tr("docker.props_layer_effects")), "{off:?}");
        assert!(!off.contains(&title), "off: no list");
        app.settings.props_layer_effects = true;
        let on = shown(&mut app);
        assert!(on.contains(&title) && on.contains(&blur), "{on:?}");
    }

    /// #5223: with "Effect rows alike" (off at first) the picture
    /// effects' buttons sit at the right edge as the stack's rows do, and
    /// the stackable effects' list has an eye and a remove button for
    /// those the object has and an add button for the others, instead of
    /// check boxes.
    #[test]
    fn effect_rows_alike_line_their_buttons_up_at_the_right() {
        assert!(!crate::settings::Settings::default().effect_rows_alike);
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.edit_bitmap_effects(id, "Add Effect", |l| l.push(crate::fx::new_effect("gaussian_blur")));
        app.settings.props_layer_effects = true;
        // Every text drawn, with where it starts.
        let drawn = |app: &mut App, fx: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if fx {
                    crate::ui::effect_dialog::fx_section(app, ui, id);
                } else {
                    props_layer_effects(app, ui);
                }
            });
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<(String, f32)>) {
                match s {
                    egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.pos.x)),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            texts
        };
        let remove_x = |texts: &[(String, f32)]| {
            texts.iter().find(|(t, _)| t == "\u{00D7}").map(|(_, x)| *x).expect("remove button")
        };
        let before = remove_x(&drawn(&mut app, true));
        app.settings.effect_rows_alike = true;
        let after = remove_x(&drawn(&mut app, true));
        assert!(after > 300.0 && after > before + 50.0, "{before} -> {after}");
        // The stackable effects: an add button each, none applied yet.
        let n = crate::ui::layer_effects::Kind::ALL.len();
        let count = |texts: &[(String, f32)], s: &str| texts.iter().filter(|(t, _)| t == s).count();
        let list = drawn(&mut app, false);
        assert_eq!(count(&list, "+"), n, "{list:?}");
        assert_eq!(count(&list, "\u{00D7}"), 0);
        let kind = crate::ui::layer_effects::Kind::GaussianBlur;
        let start = app.layer_fx_start(kind);
        app.set_layer_effect_on(kind, true, &start);
        let list = drawn(&mut app, false);
        assert_eq!(count(&list, "+"), n - 1, "{list:?}");
        assert_eq!(count(&list, "\u{00D7}"), 1);
        assert!(remove_x(&list) > 300.0);
    }

    /// The texts the Properties panel draws, with where they start.
    fn properties_texts(app: &mut App, width: f32) -> Vec<(String, egui::Pos2)> {
        let ctx = crate::theme::ui_context();
        let mut found = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 3000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| properties(app, ui));
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<(String, egui::Pos2)>) {
                match s {
                    egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.pos)),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            found.clear();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
        }
        found
    }

    /// Compact object properties (#4477): a closed shape shows no line
    /// ends or arrowheads and its print settings fold away; an open line
    /// keeps its arrowheads. Off, every row shows as before.
    #[test]
    fn compact_properties_show_line_ends_only_for_open_lines() {
        let mut app = App::headless();
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let mut line = kurbo::BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((50.0, 20.0));
        let open = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        assert!(holds_open_line(&app.doc().shape_on_page(open).expect("line")));
        assert!(!holds_open_line(&app.doc().shape_on_page(rect).expect("rect")));
        app.settings.properties_closed.clear();
        app.settings.properties_tab = "outline".into();
        let has = |t: &[(String, egui::Pos2)], k: &str| t.iter().any(|(s, _)| *s == tr(k));
        app.select(vec![rect]);
        let plain = properties_texts(&mut app, 420.0);
        assert!(has(&plain, "docker.group_arrowheads"), "{plain:?}");
        assert!(has(&plain, "docker.group_position"), "{plain:?}");
        app.settings.properties_compact = true;
        let compact = properties_texts(&mut app, 420.0);
        assert!(!has(&compact, "docker.group_arrowheads"), "{compact:?}");
        assert!(!has(&compact, "docker.caps"), "{compact:?}");
        assert!(!has(&compact, "docker.group_position"), "{compact:?}");
        assert!(has(&compact, "docker.print_settings"), "{compact:?}");
        app.select(vec![open]);
        let open_line = properties_texts(&mut app, 420.0);
        assert!(has(&open_line, "docker.group_arrowheads"), "{open_line:?}");
        assert!(has(&open_line, "docker.caps"), "{open_line:?}");
    }

    /// Everyday text controls first (#5135): the paragraph's settings lie
    /// open under the font and paint, the OpenType buttons wait in a fold
    /// after them. Off, the character settings come whole and the
    /// paragraph in its fold.
    #[test]
    fn everyday_text_controls_come_first() {
        let mut app = App::headless();
        app.start_text(tracedraw_core::geometry::Point::new(10.0, 20.0), None);
        app.text_insert("Everyday");
        app.finish_text();
        app.settings.properties_closed.clear();
        let has = |t: &[(String, egui::Pos2)], k: &str| t.iter().any(|(s, _)| *s == tr(k));
        let plain = properties_texts(&mut app, 420.0);
        assert!(has(&plain, "docker.opentype"), "{plain:?}");
        assert!(!has(&plain, "docker.text_direction"), "{plain:?}");
        app.settings.properties_text_everyday = true;
        let everyday = properties_texts(&mut app, 420.0);
        assert!(!has(&everyday, "docker.opentype"), "{everyday:?}");
        assert!(has(&everyday, "docker.more_character"), "{everyday:?}");
        let y = |k: &str| {
            everyday
                .iter()
                .find(|(s, _)| *s == tr(k))
                .map(|(_, p)| p.y)
                .unwrap_or_else(|| panic!("{k} in {everyday:?}"))
        };
        assert!(y("docker.character") < y("docker.paragraph"));
        assert!(y("docker.paragraph") < y("docker.text_direction"));
        assert!(y("docker.text_direction") < y("docker.more_character"));
    }

    /// The Properties sections come open; a button or a header closes and
    /// opens one (kept in the preferences), and a jump to the fill or the
    /// outline opens it again.
    #[test]
    fn properties_sections_open_close_and_jump() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        assert!(app.settings.properties_closed.is_empty());
        draw(&ctx, &mut app);
        toggle_section(&mut app, "fill");
        toggle_section(&mut app, "transparency");
        assert_eq!(app.settings.properties_closed, ["fill", "transparency"]);
        draw(&ctx, &mut app);
        toggle_section(&mut app, "transparency");
        assert_eq!(app.settings.properties_closed, ["fill"]);
        // F11 (the fill) opens the fill section again.
        app.properties_open = Some(0);
        draw(&ctx, &mut app);
        assert!(app.settings.properties_closed.is_empty());
        assert!(app.properties_open.is_none());
        // Further fills and outlines show with their editors.
        set_extra_paint(
            &mut app,
            vec![Fill::Solid(tracedraw_core::Color::BLACK)],
            vec![tracedraw_core::Stroke::hairline(
                tracedraw_core::Color::WHITE,
            )],
            Some(vec![FillLook {
                grow: 1.0,
                ..Default::default()
            }]),
        );
        let s = app.doc().find_shape(id).expect("shape").clone();
        assert_eq!((s.extra_fills.len(), s.extra_strokes.len()), (1, 1));
        assert_eq!(s.fill_look(0).grow, 1.0, "the further fill's look");
        draw(&ctx, &mut app);
        app.undo();
        assert!(app
            .doc()
            .find_shape(id)
            .expect("shape")
            .extra_fills
            .is_empty());
        // Every outline paint and the gradient options draw in the docker.
        let mut fountain = Fountain::two(
            FountainKind::Shaped,
            tracedraw_core::Color::BLACK,
            tracedraw_core::Color::WHITE,
            0.0,
        );
        fountain.repeat = FountainRepeat::Mirror;
        fountain.repeats = 3;
        fountain.bilinear = true;
        fountain.invert = true;
        app.apply_fill(Fill::Fountain(fountain.clone()));
        for paint in [
            Fill::Fountain(fountain),
            Fill::Texture(Texture {
                kind: TextureKind::Marble,
                color_a: tracedraw_core::Color::BLACK,
                color_b: tracedraw_core::Color::WHITE,
                scale: 5.0,
                seed: 1,
            }),
            Fill::Mesh(tracedraw_core::Mesh::new(
                tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                2,
                2,
                tracedraw_core::Color::BLACK,
            )),
        ] {
            let mut stroke = tracedraw_core::Stroke::new(tracedraw_core::Color::BLACK, 2.0);
            stroke.fill = Some(Box::new(paint));
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: Some(stroke),
            });
            draw(&ctx, &mut app);
            let s = app.doc().find_shape(id).expect("shape");
            assert!(s.stroke.as_ref().and_then(|st| st.fill.as_ref()).is_some());
        }
    }

    /// A docker whose contents are longer than the docker: a finger
    /// dragged up them scrolls them, as egui's scroll areas do on a touch
    /// screen (#1997).
    #[test]
    fn a_finger_dragged_up_a_docker_scrolls_its_contents() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let scroll_id = std::cell::Cell::new(egui::Id::NULL);
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.02);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(240.0, 160.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                // The id the scroll area gives itself from its salt.
                scroll_id.set(ui.make_persistent_id(egui::IdSalt::new((
                    "docker_scroll",
                    DockerTab::Properties.key(),
                ))));
                docker_page(app, ui, DockerTab::Properties);
            });
            out.textures_delta.clear();
        };

        let touch = |phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(2),
            phase,
            pos,
            force: None,
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // A finger (or, without `finger`, the mouse) down at `from`, moved
        // to `to` in `steps`; `lift` lets go there, else it stays down.
        let drag = |app: &mut App,
                    from: egui::Pos2,
                    to: egui::Pos2,
                    steps: usize,
                    finger: bool,
                    lift: bool| {
            let mut events = vec![egui::Event::PointerMoved(from), press(from, true)];
            if finger {
                events.insert(0, touch(egui::TouchPhase::Start, from));
            }
            frame(app, events);
            for k in 1..=steps {
                let p = from + (to - from) * (k as f32 / steps as f32);
                let mut events = vec![egui::Event::PointerMoved(p)];
                if finger {
                    events.insert(0, touch(egui::TouchPhase::Move, p));
                }
                frame(app, events);
            }
            if lift {
                let mut events = vec![press(to, false), egui::Event::PointerGone];
                if finger {
                    events.insert(0, touch(egui::TouchPhase::End, to));
                }
                frame(app, events);
                frame(app, Vec::new());
            }
        };

        let offset = || {
            egui::scroll_area::State::load(&ctx, scroll_id.get())
                .map(|s| s.offset.y)
                .unwrap_or(0.0)
        };
        for _ in 0..3 {
            frame(&mut app, Vec::new());
        }
        assert_eq!(offset(), 0.0);
        // The screen touched once (beside the docker), so egui knows it
        // is a touch screen, then a finger dragged up the contents.
        let off = egui::pos2(-10.0, -10.0);
        frame(
            &mut app,
            vec![
                touch(egui::TouchPhase::Start, off),
                touch(egui::TouchPhase::End, off),
            ],
        );
        frame(&mut app, Vec::new());
        drag(
            &mut app,
            egui::pos2(200.0, 140.0),
            egui::pos2(200.0, 40.0),
            10,
            true,
            true,
        );
        // 100 px of finger: egui's drag-to-scroll has no tap distance.
        assert!(offset() > 50.0, "the contents scrolled up: {}", offset());
    }

    /// #5995: a page longer than its docker leaves the floating scroll
    /// bar a strip on its right, so the ends of its rows (the font list's
    /// arrow) are not under the bar; a page that fits keeps the whole
    /// width.
    #[test]
    fn a_long_docker_page_leaves_the_scroll_bar_its_strip() {
        let ctx = crate::theme::ui_context();
        let page_gap = |rows: usize| {
            let right = std::cell::Cell::new(0.0f32);
            let outer = std::cell::Cell::new(0.0f32);
            let style = std::cell::Cell::new(egui::style::ScrollStyle::default());
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(240.0, 160.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    outer.set(ui.max_rect().right());
                    style.set(ui.spacing().scroll);
                    docker_scroll(ui, ("docker_scroll_test", rows), |ui| {
                        for k in 0..rows {
                            ui.label(format!("row {k}"));
                        }
                        right.set(ui.max_rect().right());
                    });
                });
                out.textures_delta.clear();
            }
            (outer.get() - right.get(), style.get())
        };
        let (gap, scroll) = page_gap(100);
        assert!(scroll.floating, "the bar floats over the page");
        assert!(
            gap >= scroll.bar_width + scroll.bar_outer_margin - 0.5,
            "the page stops {gap} short of the edge"
        );
        let (gap, _) = page_gap(1);
        assert!(gap < 1.0, "a page that fits keeps its width: {gap}");
    }

    /// #2599: the area of one closed object, holes out; none for an open
    /// curve or a text.
    #[test]
    fn the_area_of_one_closed_object() {
        use tracedraw_core::geometry::Rect;
        let rect = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        let a = selection_area_mm2(&rect).expect("closed");
        assert!((a - 200.0).abs() < 1e-6, "{a}");
        let circle = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(2),
            ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                arc: None,
            },
        );
        let a = selection_area_mm2(&circle).expect("closed");
        assert!((a - std::f64::consts::PI * 100.0).abs() < 1e-9, "{a}");
        let mut line = tracedraw_core::geometry::BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((10.0, 10.0));
        line.line_to((20.0, 0.0));
        let open = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(3),
            ShapeKind::Path {
                path: line,
                closed: false,
            },
        );
        assert_eq!(selection_area_mm2(&open), None);
    }

    /// #4097: Selecting a text shape shows the live character controls in
    /// the Properties docker, and the controls can edit its font, style
    /// and alignment.
    #[test]
    fn properties_docker_shows_full_text_controls() {
        use tracedraw_core::geometry::Point;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        app.settings.properties_closed.clear();
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("Properties Text");
        app.finish_text();
        let text_id = app.selection[0];
        assert_eq!(app.selection, vec![text_id]);

        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| properties(&mut app, ui));
        out.textures_delta.clear();

        let s = app.doc().find_shape(text_id).expect("text");
        let ShapeKind::Text { spans, .. } = &s.kind else {
            panic!("text");
        };
        assert_eq!(app.text_font, spans[0].font_family);
        app.change_case(crate::ops2::CaseMode::Upper);
        let s = app.doc().find_shape(text_id).expect("text");
        let ShapeKind::Text { spans, .. } = &s.kind else {
            panic!("text");
        };
        assert_eq!(spans[0].text, "PROPERTIES TEXT");

        // Selecting a framed paragraph text also renders paragraph and frame sections.
        app.start_text(
            Point::new(10.0, 50.0),
            Some(tracedraw_core::geometry::Size::new(80.0, 40.0)),
        );
        app.text_insert("Frame paragraph text");
        app.finish_text();
        let frame_id = app.selection[0];
        assert_eq!(app.selection, vec![frame_id]);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            },
            |ui| properties(&mut app, ui),
        );
        out.textures_delta.clear();
    }

    #[test]
    fn the_length_of_closed_open_and_holed_objects() {
        use tracedraw_core::geometry::Rect;
        let rect = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        let (len, closed) = selection_length_mm(&rect).expect("rect");
        assert!(closed);
        assert!((len - 60.0).abs() < 1e-6, "{len}");

        let circle = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(2),
            ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                arc: None,
            },
        );
        let (len, closed) = selection_length_mm(&circle).expect("circle");
        assert!(closed);
        assert!((len - std::f64::consts::TAU * 10.0).abs() < 1e-5, "{len}");

        let mut poly_line = tracedraw_core::geometry::BezPath::new();
        poly_line.move_to((0.0, 0.0));
        poly_line.line_to((3.0, 4.0));
        poly_line.line_to((3.0, 0.0));
        let open = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(3),
            ShapeKind::Path {
                path: poly_line,
                closed: false,
            },
        );
        let (len, closed) = selection_length_mm(&open).expect("open");
        assert!(!closed);
        assert!((len - 9.0).abs() < 1e-6, "{len}");

        // Closed path with an inner hole: outer 20x20 (80) + inner 10x10 (40) = 120.
        let mut holed = tracedraw_core::geometry::BezPath::new();
        holed.move_to((0.0, 0.0));
        holed.line_to((20.0, 0.0));
        holed.line_to((20.0, 20.0));
        holed.line_to((0.0, 20.0));
        holed.close_path();
        holed.move_to((5.0, 5.0));
        holed.line_to((15.0, 5.0));
        holed.line_to((15.0, 15.0));
        holed.line_to((5.0, 15.0));
        holed.close_path();
        let combined = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(4),
            ShapeKind::Path {
                path: holed,
                closed: true,
            },
        );
        let (len, closed) = selection_length_mm(&combined).expect("holed");
        assert!(closed);
        assert!((len - 120.0).abs() < 1e-6, "{len}");
    }
}

#[cfg(test)]
mod context_menu_settings_tests {
    use super::*;

    /// Close All in a panel's menu closes every open panel, wherever it
    /// lies, and keeps a locked one (#4436).
    #[test]
    fn close_all_closes_every_open_panel_but_a_locked_one() {
        let mut app = App::headless();
        for tab in [DockerTab::Hints, DockerTab::Properties, DockerTab::Objects] {
            app.open_docker(tab);
        }
        app.move_docker(DockerTab::Objects, DockerPlace::Floating, None);
        app.set_docker_locked(DockerTab::Properties, true);
        app.close_all_dockers();
        assert_eq!(app.open_docker_list(), vec![DockerTab::Properties]);
        app.set_docker_locked(DockerTab::Properties, false);
        app.close_all_dockers();
        assert!(app.open_docker_list().is_empty());
    }

    #[test]
    fn hidden_panel_tab_actions_remain_in_the_title_menu() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for key in ["bars.right", "docker.close_docker"] {
            app.settings
                .context_menus
                .set_visible("docker_tabs", key, false);
        }
        let draw = |app: &mut App, scene| {
            crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _scope =
                    crate::ui::context_menus::Scope::new(&app.settings.context_menus, scene);
                docker_context_menu(app, ui, DockerTab::Hints);
            });
            out.textures_delta.clear();
            crate::ui::menus::ROWS.with(|rows| rows.borrow().clone())
        };
        let tabs = draw(&mut app, "docker_tabs");
        assert!(!tabs.iter().any(|(key, _)| key == "bars.right"));
        assert!(!tabs.iter().any(|(key, _)| key == "docker.close_docker"));
        assert!(tabs.iter().any(|(key, _)| key == "bars.left"));
        let title = draw(&mut app, "docker_title");
        assert!(title.iter().any(|(key, _)| key == "bars.right"));
        assert!(title.iter().any(|(key, _)| key == "docker.close_docker"));
    }
}

#[cfg(test)]
mod narrow_panel_tests {
    use super::*;

    /// The texts of the last frame that run past the left edge of the
    /// area they are drawn in, cut off there: (panel, text).
    fn cut_at_left(out: &egui::FullOutput) -> Vec<String> {
        let mut cut = Vec::new();
        for c in &out.shapes {
            if let egui::Shape::Text(t) = &c.shape {
                let r = t.visual_bounding_rect();
                if r.is_positive() && r.left() < c.clip_rect.left() - 2.0 && r.right() > c.clip_rect.left() {
                    cut.push(t.galley.text().to_string());
                }
            }
        }
        cut
    }

    /// The pictures and boxes of the last frame (previews) that run past
    /// the right edge of the area they are drawn in, cut off there.
    fn cut_at_right(out: &egui::FullOutput) -> Vec<String> {
        let mut cut = Vec::new();
        for c in &out.shapes {
            let r = c.shape.visual_bounding_rect();
            let wide = matches!(c.shape, egui::Shape::Mesh(_) | egui::Shape::Rect(_));
            if wide && r.is_positive() && r.width() > 60.0 && r.right() > c.clip_rect.right() + 2.0 && r.left() < c.clip_rect.right() {
                cut.push(format!("{:?} past {}", r, c.clip_rect.right()));
            }
        }
        cut
    }

    /// In a narrow panel no name is cut off at the panel's left edge:
    /// the labels of the form rows wrap or shrink their column instead;
    /// and nothing of a generator (preview, field, button) runs past the
    /// right edge (#4323). Every panel is drawn 240 points wide.
    #[test]
    fn a_narrow_panel_cuts_no_name_at_its_left_edge() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let r = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![r]);
        app.shape_gen.kind = crate::shape_gen::GenKind::Voronoi;
        let mut bad = Vec::new();
        for tab in DockerTab::ALL {
            let mut out: egui::FullOutput = Default::default();
            for _ in 0..2 {
                out.textures_delta.clear();
                out = ctx.run_ui(Default::default(), |ui| {
                    let rect = egui::Rect::from_min_size(egui::pos2(600.0, 40.0), egui::vec2(240.0, 900.0));
                    let mut page = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    page.set_clip_rect(rect);
                    docker_page(&mut app, &mut page, tab);
                });
            }
            out.textures_delta.clear();
            for t in cut_at_left(&out) {
                bad.push(format!("{}: {t}", tab.key()));
            }
            // The generators' rows, buttons and previews fit too.
            let generator = matches!(
                tab,
                DockerTab::ShapeGenerator
                    | DockerTab::FrameGenerator
                    | DockerTab::SymbolScatter
                    | DockerTab::Shape3d
                    | DockerTab::VectorMosaic
                    | DockerTab::PictureMosaic
            );
            if generator {
                for t in cut_at_right(&out) {
                    bad.push(format!("{}: picture {t}", tab.key()));
                }
            }
        }
        assert!(bad.is_empty(), "cut at the edge: {bad:#?}");
    }

    /// Every generator shows Reset to Defaults, and it puts the settings
    /// back while what was picked from the drawing (and the kind of
    /// shape) stays.
    #[test]
    fn the_generators_reset_to_their_defaults() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let name = crate::i18n::tr("docker.reset_defaults");
        for tab in [
            DockerTab::ShapeGenerator,
            DockerTab::FrameGenerator,
            DockerTab::SymbolScatter,
            DockerTab::Shape3d,
            DockerTab::VectorMosaic,
            DockerTab::PictureMosaic,
        ] {
            let mut out: egui::FullOutput = Default::default();
            for _ in 0..2 {
                out.textures_delta.clear();
                out = ctx.run_ui(Default::default(), |ui| {
                    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, 3000.0));
                    let mut page = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    docker_page(&mut app, &mut page, tab);
                });
            }
            out.textures_delta.clear();
            let shown = out
                .shapes
                .iter()
                .any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == name));
            assert!(shown, "{}: no Reset to Defaults", tab.key());
        }

        let kind = crate::shape_gen::GenKind::Voronoi;
        app.shape_gen.kind = kind;
        app.shape_gen.width += 77.0;
        app.shape_gen.reset();
        let mut want = crate::shape_gen::ShapeGenSettings::default();
        want.kind = kind;
        assert_eq!(app.shape_gen, want);

        app.frame_gen.margin += 5.0;
        app.frame_gen.reset();
        assert_eq!(app.frame_gen.margin, crate::frame_gen::FrameSettings::default().margin);

        let shape = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let picked = app.doc().shape(shape).expect("shape").1.clone();
        app.symbol_scatter.picked = vec![picked.clone()];
        app.symbol_scatter.spacing += 9.0;
        app.symbol_scatter.reset();
        assert_eq!(app.symbol_scatter.picked.len(), 1);
        assert_eq!(app.symbol_scatter.spacing, crate::symbol_scatter::ScatterSettings::default().spacing);

        app.shape_3d.art = vec![picked];
        app.shape_3d.tilt += 12.0;
        app.shape_3d.reset();
        assert_eq!(app.shape_3d.art.len(), 1);
        assert_eq!(app.shape_3d.tilt, crate::shape3d::Settings3d::default().tilt);

        app.vector_mosaic.custom = Some(tracedraw_core::geometry::BezPath::new());
        app.vector_mosaic.density += 3.0;
        app.vector_mosaic.reset();
        assert!(app.vector_mosaic.custom.is_some());
        assert_eq!(app.vector_mosaic.density, crate::vector_mosaic::VectorMosaicSettings::default().density);

        app.picture_mosaic.library = Some(std::path::PathBuf::from("pictures"));
        app.picture_mosaic.columns += 4;
        app.picture_mosaic.reset();
        assert!(app.picture_mosaic.library.is_some());
        assert_eq!(app.picture_mosaic.columns, crate::picture_mosaic::PictureMosaicSettings::default().columns);
    }

    /// A text's Character section is the first of the Properties docker,
    /// before Outline and Fill, so the font is in view without scrolling
    /// (#4658).
    #[test]
    fn a_texts_character_section_comes_first() {
        use tracedraw_core::geometry::Point;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.show_dockers = true;
        app.docker_tab = DockerTab::Properties;
        app.settings.properties_closed.clear();
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("First");
        app.finish_text();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| properties(&mut app, ui));
        out.textures_delta.clear();
        let button = |id: &str| -> egui::Rect {
            ctx.data(|d| d.get_temp(section_button_id(id)))
                .unwrap_or_else(|| panic!("the {id} button"))
        };
        let character = button("character");
        for other in ["outline", "fill", "transparency", "effects", "summary"] {
            assert!(
                character.left() < button(other).left(),
                "Character before {other}"
            );
        }
    }
}
