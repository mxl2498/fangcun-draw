//! Dialog windows with a one-pixel grey
//! border, a white 31 px title bar with the title on the left and a close
//! button on the right, a white 5 px frame round a light grey body, centred
//! over the main window. Also the form controls its dialogs use: labels
//! right-aligned before 28 px fields, white text fields and grey lists
//! with a grey border (blue while typing), spin fields, push buttons.

use crate::theme::Tokens;
use egui::{
    Align2, Color32, Context, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Sense, Stroke, Ui,
    Vec2,
};

/// Height of the title bar (under the top border).
pub const TITLE_BAR: f32 = 31.0;
/// The white frame round the body.
pub const EDGE: f32 = 5.0;
/// Height of fields, lists and buttons.
pub const FIELD_H: f32 = 28.0;
/// Rows of a form, one field tall plus the gap.
pub const ROW_PITCH: f32 = 33.0;
/// The close button's width.
const CLOSE_W: f32 = 46.0;
pub const FIELD_FOCUS: Color32 = Color32::from_rgb(0x00, 0xAD, 0xFE);
/// The close button turns red under the pointer.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xE8, 0x11, 0x23);
const TITLE_FONT: f32 = 13.0;

/// A modal-looking window of `size` (borders and title bar included)
/// centred on the screen. `add` draws the body, whose rect starts under
/// the title bar at the window's left edge. Returns true when the close
/// button was clicked or Escape pressed.
pub fn dialog(ctx: &Context, id: &str, title: &str, size: Vec2, add: impl FnOnce(&mut Ui)) -> bool {
    let mut closed = false;
    // On a screen smaller than the dialog, the window takes what there
    // is and its body scrolls (both ways) over the dialog's full layout.
    let room = (ctx.content_rect().size() - Vec2::splat(16.0)).max(Vec2::splat(200.0));
    let shown = size.min(room);
    if shown != size {
        let w = egui::Window::new(id)
            .id(egui::Id::new(id))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(shown);
        placed(w, ctx, egui::Id::new(id))
            .frame(
                Frame::new()
                    .fill(crate::theme::Tokens::title_bar())
                    .stroke(Stroke::new(1.0, crate::theme::Tokens::window_border()))
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                hold_body(ui, egui::Id::new(id));
                ui.set_min_size(shown);
                let (bar, _) =
                    ui.allocate_exact_size(Vec2::new(shown.x, TITLE_BAR), Sense::hover());
                if title_bar(ui, bar, title, id) {
                    closed = true;
                }
                egui::ScrollArea::both()
                    .id_salt((id, "scroll"))
                    .max_width(shown.x)
                    .max_height(shown.y - TITLE_BAR)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(size.x, size.y - TITLE_BAR),
                            Sense::hover(),
                        );
                        let body = Rect::from_min_max(Pos2::new(r.left() - 1.0, r.top()), r.max);
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                body.min + Vec2::new(EDGE, 0.0),
                                body.max - Vec2::new(EDGE, EDGE),
                            ),
                            0.0,
                            Tokens::panel(),
                        );
                        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                            form_style(ui);
                            add(ui)
                        });
                    });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            closed = true;
        }
        return closed;
    }
    let w = egui::Window::new(id)
        .id(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .fixed_size(size);
    placed(w, ctx, egui::Id::new(id))
        .frame(
            Frame::new()
                .fill(crate::theme::Tokens::title_bar())
                .stroke(Stroke::new(1.0, crate::theme::Tokens::window_border()))
                .shadow(crate::theme::shadow(egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(60),
                }))
                .inner_margin(Margin::ZERO),
        )
        .show(ctx, |ui| {
            hold_body(ui, egui::Id::new(id));
            ui.set_min_size(size);
            let (bar, _) = ui.allocate_exact_size(Vec2::new(size.x, TITLE_BAR), Sense::hover());
            if title_bar(ui, bar, title, id) {
                closed = true;
            }
            // Body coordinates: x from the window's outer edge, y from
            // under the title bar.
            let body = Rect::from_min_max(
                Pos2::new(bar.left() - 1.0, bar.bottom()),
                Pos2::new(bar.right(), bar.top() + size.y),
            );
            ui.painter().rect_filled(
                Rect::from_min_max(
                    body.min + Vec2::new(EDGE, 0.0),
                    body.max - Vec2::new(EDGE, EDGE),
                ),
                0.0,
                Tokens::panel(),
            );
            // The body is drawn in a child of its own, cut at the
            // window's edge, so nothing in it can make the window wider
            // or taller: a page a little too wide grew the window for as
            // long as it showed, and the window, placed by its centre,
            // moved to the side with every such change (#2199).
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            form_style(&mut child);
            add(&mut child);
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        closed = true;
    }
    closed
}

/// How much of a dialog stays inside the main window, at least, when it
/// is dragged towards a side: enough of its title bar to take it back.
pub const KEPT_IN_VIEW: f32 = 100.0;

/// Where a dialog of `size` may be dragged within `screen`: anywhere its
/// title bar stays below the top edge and at least [`KEPT_IN_VIEW`] of
/// it stays inside the left, right and bottom edges. A dialog about as
/// large as the window can so still be pushed aside to show the drawing
/// beneath; one held wholly inside the window could not move at all
/// (#908).
pub fn drag_reach(screen: Rect, size: Vec2) -> Rect {
    let side = (size.x - KEPT_IN_VIEW).max(0.0);
    let below = (size.y - TITLE_BAR).max(0.0);
    Rect::from_min_max(
        Pos2::new(screen.left() - side, screen.top()),
        Pos2::new(screen.right() + side, screen.bottom() + below),
    )
}

/// Place a dialog window `id`: it can always be dragged by its title bar,
/// partly out of the main window (see [`drag_reach`]). When it opens (it
/// was not shown on the frame before) it starts at the centre of the
/// main window, or, with Center dialog boxes off, where it was left;
/// while open it stays where the user put it.
fn placed<'a>(window: egui::Window<'a>, ctx: &Context, id: egui::Id) -> egui::Window<'a> {
    placed_with(window, ctx, id, false, true)
}

/// [`placed`]; with `keep_top`, the window's top stays put once it is
/// open (auto-sized dialogs, #4879), and with `keep_left` its left edge
/// too (else it stays centred across).
fn placed_with<'a>(
    window: egui::Window<'a>,
    ctx: &Context,
    id: egui::Id,
    keep_top: bool,
    keep_left: bool,
) -> egui::Window<'a> {
    let frame = ctx.cumulative_frame_nr();
    let key = id.with("chrome_last_frame");
    let last: Option<u64> = ctx.data(|d| d.get_temp(key));
    ctx.data_mut(|d| d.insert_temp(key, frame));
    let opened = last.is_none_or(|l| l + 1 < frame);
    let screen = ctx.content_rect();
    // The size it had last frame; on its first frame the window itself.
    let reach = match ctx.memory(|m| m.area_rect(id)) {
        Some(r) if !opened && r.is_finite() => drag_reach(screen, r.size()),
        _ => screen,
    };
    // Opened about its middle; once its real size is known (two frames
    // on) its top left corner stays where it is, so a dialog that grows
    // or shrinks as its options change (Export) keeps its title bar in
    // place and changes at the bottom and right only, instead of
    // jumping (#4879).
    let opened_at_key = id.with("chrome_opened_at");
    if opened {
        ctx.data_mut(|d| d.insert_temp(opened_at_key, frame));
    }
    let opened_at: u64 = ctx.data(|d| d.get_temp(opened_at_key)).unwrap_or(frame);
    let top_key = id.with("chrome_top_pinned");
    let pinned =
        keep_top && !opened && ctx.data(|d| d.get_temp::<bool>(top_key)).unwrap_or(false);
    let window = window
        .movable(true)
        .default_pos(screen.center())
        .constrain_to(reach);
    // Pinned by its top left corner: a dialog that gets wider or narrower
    // as its options change keeps its left edge too, instead of moving
    // left and right about its middle (#4997, #4999).
    let pin = if keep_left {
        Align2::LEFT_TOP
    } else {
        Align2::CENTER_TOP
    };
    if pinned {
        return window.pivot(pin);
    }
    if keep_top && !opened && frame >= opened_at + 2 {
        if let Some(r) = ctx.memory(|m| m.area_rect(id)).filter(|r| r.is_finite()) {
            ctx.data_mut(|d| d.insert_temp(top_key, true));
            let at = if keep_left { r.left_top() } else { r.center_top() };
            return window.pivot(pin).current_pos(at);
        }
    }
    let was_pinned =
        keep_top && opened && ctx.data(|d| d.get_temp::<bool>(top_key)) == Some(true);
    if opened {
        ctx.data_mut(|d| d.insert_temp(top_key, false));
    }
    let window = window.pivot(Align2::CENTER_CENTER);
    // Opened again where it was left: its place was kept by its top.
    if was_pinned && !center_dialogs(ctx) {
        if let Some(r) = ctx.memory(|m| m.area_rect(id)).filter(|r| r.is_finite()) {
            return window.current_pos(r.center());
        }
    }
    // Opened in the middle; with Center dialogs off, where it was left
    // once it has a place of its own (the first time in the middle too).
    let left_at = ctx.memory(|m| m.area_rect(id)).filter(|r| r.is_finite());
    match left_at {
        _ if !opened => window,
        Some(r) if !center_dialogs(ctx) => window.current_pos(r.center()),
        _ => window.current_pos(ctx.content_rect().center()),
    }
}

/// Where the middle of a dialog opened beside the drawing goes: towards
/// the right edge of `screen`, left of the panels' column, at mid height.
/// In a narrow window it is the centre.
pub fn beside_pos(screen: Rect) -> Pos2 {
    let x = (screen.right() - 240.0).max(screen.center().x);
    Pos2::new(x, screen.center().y)
}

/// An auto-sized dialog window in the same chrome as [`dialog`]: the white
/// title bar with the close button, a white edge and the light grey body,
/// centred over the main window. The close button asks the dialog system
/// to close the dialog (see [`take_close_request`]).
pub struct Window {
    title: String,
    id: egui::Id,
    /// A window the user sizes: its first size and the smallest, with a
    /// maximize button in the title bar.
    resize: Option<(Vec2, Vec2)>,
    /// Opens at the right of the main window instead of its centre.
    beside: bool,
    /// Keeps its left edge and its widest width while open (dialogs);
    /// off, it fits each content anew, centred across (message boxes,
    /// which show one message after another in one window).
    steady: bool,
}

/// The chrome window for a dialog titled `title`.
pub fn window(title: impl Into<String>) -> Window {
    let title = title.into();
    let id = egui::Id::new(("chrome_dialog", title.clone()));
    Window {
        title,
        id,
        resize: None,
        beside: false,
        steady: true,
    }
}

/// Let the dialog titled `title` get narrower again: after an option that
/// takes a whole part away (the Print dialog's preview pane, #5124), the
/// dialog fits what is left instead of keeping the widest width it had.
/// Called after the dialog was drawn for the frame.
pub fn forget_widest(ctx: &Context, title: impl Into<String>) {
    let id = egui::Id::new(("chrome_dialog", title.into()));
    ctx.data_mut(|d| {
        d.remove::<(u64, f32)>(id.with("chrome_widest"));
        // The window itself keeps its last width too, and lines that
        // fill its width (separators, a row of buttons at the right)
        // fill it again: the next frame lays it out from no width, so
        // it takes what its content needs (#5124).
        d.insert_temp(id.with("chrome_shrink"), true);
    });
}

/// Frames after a Tab press in which a dialog takes the focus back
/// (egui hands it on over a frame or two).
const TAB_FRAMES: u8 = 3;

/// Tab and Shift+Tab stay in the dialog drawn on `layer` (#1258).
///
/// egui moves the focus with Tab in the order the widgets were drawn,
/// so from nothing focused (a dialog just opened) or from a dialog's
/// last control it went to the menu bar, drawn first, and the File menu
/// took the keys. For a few frames after Tab the focus is put back in
/// the dialog whenever it is nowhere or in the main window: on its
/// first input box for Tab (its first control when it has no box), on
/// its last for Shift+Tab. Focus inside the dialog, or in a list or
/// another window over it, is left to egui. Nothing runs between Tab
/// presses.
pub(crate) fn keep_tab_in(ctx: &Context, layer: egui::LayerId) {
    let pending_id = layer.id.with("tab_pending");
    let pressed = ctx.input(|i| {
        // The raw events: a key handler may have taken the Tab already.
        i.raw.events.iter().rev().find_map(|e| match e {
            egui::Event::Key {
                key: egui::Key::Tab,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.any() => Some(false),
            egui::Event::Key {
                key: egui::Key::Tab,
                pressed: true,
                modifiers,
                ..
            } if modifiers.shift_only() => Some(true),
            _ => None,
        })
    });
    let mut pending: Option<(u8, bool)> = ctx.data(|d| d.get_temp(pending_id));
    if let Some(back) = pressed {
        pending = Some((TAB_FRAMES, back));
    }
    let Some((frames, back)) = pending else {
        return;
    };
    let focused = ctx.memory(|m| m.focused());
    let (mine, focus_layer) = ctx.viewport(|v| {
        let mine: Vec<egui::Id> = v
            .this_pass
            .widgets
            .get_layer(layer)
            .filter(|w| w.enabled && w.sense.is_focusable())
            .map(|w| w.id)
            .collect();
        // The layer of the focused widget, drawn this frame or the last.
        let focus_layer = focused.and_then(|f| {
            [&v.this_pass.widgets, &v.prev_pass.widgets]
                .into_iter()
                .find_map(|ws| ws.get(f).map(|w| w.layer_id))
        });
        (mine, focus_layer)
    });
    let outside = match (focused, focus_layer) {
        (None, _) => true,
        // The main window's panels: the menu bar, the toolbox, the canvas.
        (Some(_), Some(l)) => l.order < egui::Order::Foreground,
        (Some(_), None) => false,
    };
    if outside {
        let inputs: Vec<egui::Id> = mine
            .iter()
            .copied()
            .filter(|id| egui::TextEdit::load_state(ctx, *id).is_some())
            .collect();
        let target = if back {
            inputs.last().or(mine.last())
        } else {
            inputs.first().or(mine.first())
        };
        if let Some(id) = target {
            ctx.memory_mut(|m| m.request_focus(*id));
        }
    }
    let left = frames.saturating_sub(1);
    ctx.data_mut(|d| {
        if left == 0 {
            d.remove::<(u8, bool)>(pending_id);
        } else {
            d.insert_temp(pending_id, (left, back));
        }
    });
    if left > 0 {
        ctx.request_repaint();
    }
}

/// Whether the resizable dialog `id` fills the main window.
pub fn maximized(ctx: &Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(id.with("chrome_maximized")))
        .unwrap_or(false)
}

/// Maximize the resizable dialog `id`, or put it back to its size.
pub fn set_maximized(ctx: &Context, id: egui::Id, on: bool) {
    ctx.data_mut(|d| d.insert_temp(id.with("chrome_maximized"), on));
}

/// The widest a dialog's title bar must be for its title and close button.
fn title_width(ui: &Ui, title: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        title.to_string(),
        FontId::proportional(TITLE_FONT),
        crate::theme::Tokens::text(),
    );
    galley.size().x + 12.0 + 24.0 + CLOSE_W
}

impl Window {
    /// Name the window by `salt` rather than by its title, for a title
    /// that changes while it is open (a file name): it then stays where
    /// it is instead of opening afresh.
    pub fn id_salt(mut self, salt: &'static str) -> Self {
        self.id = egui::Id::new(("chrome_dialog_salt", salt));
        self
    }

    /// The window the user sizes, from `default` down to `min` (its body
    /// gets the whole room, nothing scrolls), with a maximize button.
    pub fn resizable(mut self, default: Vec2, min: Vec2) -> Self {
        self.resize = Some((default, min));
        self
    }

    /// Open the window at the right of the main window, clear of the
    /// middle of the drawing: for a dialog whose result is previewed on
    /// the drawing while it is open. It is dragged like any other.
    pub fn beside_drawing(mut self) -> Self {
        self.beside = true;
        self
    }

    /// Fit each content anew, centred across, instead of keeping the
    /// left edge and the widest width (message boxes).
    pub fn fits_each_content(mut self) -> Self {
        self.steady = false;
        self
    }

    /// The place and size the resizable window of `salt` (see
    /// [`Window::id_salt`]) had last frame, when it has been shown.
    pub fn salted_rect(ctx: &Context, salt: &'static str) -> Option<Rect> {
        let id = egui::Id::new(("chrome_dialog_salt", salt));
        ctx.memory(|m| m.area_rect(id)).filter(|r| r.is_finite())
    }

    /// Puts the resizable window of `salt` at `rect` next frame, after
    /// which the user sizes it again as before: a window that fits its
    /// body once it has been laid out.
    pub fn set_salted_rect(ctx: &Context, salt: &'static str, rect: Rect) {
        let id = egui::Id::new(("chrome_dialog_salt", salt));
        ctx.data_mut(|d| d.insert_temp(id.with("chrome_restore"), rect));
    }

    /// Draw the window with `add` as its body. Returns what `add` returned.
    pub fn show<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        if self.resize.is_some() {
            return self.show_resizable(ctx, add);
        }
        let mut out = None;
        let mut closed = false;
        let window = egui::Window::new(&self.title)
            .id(self.id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(window_frame());
        // Dragged by the title bar; opens centred (or where it was left).
        let opening = self.beside
            && center_dialogs(ctx)
            && ctx
                .data(|d| d.get_temp::<u64>(self.id.with("chrome_last_frame")))
                .is_none_or(|l| l + 1 < ctx.cumulative_frame_nr());
        let mut window = placed_with(window, ctx, self.id, true, self.steady);
        // Told to forget its width (forget_widest): this frame starts from
        // no width at all, and is laid out again once it has its new one.
        let shrink = ctx
            .data_mut(|d| d.remove_temp::<bool>(self.id.with("chrome_shrink")))
            .unwrap_or(false);
        if shrink {
            window = window.max_width(1.0);
            ctx.request_discard("dialog fits its content again");
        }
        if opening {
            let screen = ctx.content_rect();
            window = window.current_pos(beside_pos(screen));
        }
        // egui sizes and places a window from the frame before. Message
        // boxes share one window, so a box whose text or buttons changed
        // (the next box, or a line that grows) was drawn for a frame in
        // the old box's size and place: shifted against its frame, its
        // text and buttons cut off. Such a frame is laid out again.
        let size_before = ctx
            .memory(|m| m.area_rect(self.id))
            .filter(|r| r.is_finite())
            .map(|r| r.size());
        // The widest the dialog has been since it opened: it never gets
        // narrower again while open, so an option that changes the width
        // of a line (a number, a list's text) widens it once at most
        // instead of making it shrink and grow at every click (#4997,
        // #4999).
        let frame_nr = ctx.cumulative_frame_nr();
        let widest_key = self.id.with("chrome_widest");
        let widest = ctx
            .data(|d| d.get_temp::<(u64, f32)>(widest_key))
            .filter(|(f, w)| self.steady && f + 1 >= frame_nr && w.is_finite())
            .map_or(0.0, |(_, w)| w);
        let mut width_now = 0.0;
        window.show(ctx, |ui| {
            hold_body(ui, self.id);
            ui.spacing_mut().item_spacing.y = 6.0;
            let min_w = title_width(ui, &self.title).max(280.0);
            ui.set_min_width(min_w.max(widest));
            let top = ui.cursor().min;
            ui.add_space(TITLE_BAR);
            let inner = Frame::new()
                .fill(Tokens::panel())
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 12,
                    bottom: 12,
                })
                .outer_margin(Margin {
                    left: EDGE as i8,
                    right: EDGE as i8,
                    top: 0,
                    bottom: EDGE as i8,
                })
                .show(ui, |ui| {
                    form_style(ui);
                    // The panel keeps the widest width it had (outside
                    // the scrolled body, whose scroll bar would add its
                    // width again at every frame).
                    ui.set_min_width((widest - 28.0 - 2.0 * EDGE).max(0.0));
                    // A dialog taller than the window scrolls.
                    let max_h = (ui.ctx().content_rect().height() - TITLE_BAR - 60.0).max(150.0);
                    // The body fills the window's width, so a short dialog's
                    // panel reaches its right edge and its buttons line up
                    // at the right margin (#3590).
                    let body_w = (min_w - 28.0 - 2.0 * EDGE).max(0.0);
                    // The window starts from the size it had last frame, so
                    // the body may grow up to `max_h` before it scrolls.
                    egui::ScrollArea::vertical()
                        .id_salt("dialog_body")
                        .max_height(max_h)
                        .min_scrolled_height(max_h)
                        .show(ui, |ui| {
                            ui.set_min_width(body_w);
                            add(ui)
                        })
                        .inner
                });
            out = Some(inner.inner);
            let width = ui.min_rect().width().max(min_w);
            width_now = width;
            let bar = Rect::from_min_size(top, Vec2::new(width, TITLE_BAR));
            if title_bar(ui, bar, &self.title, &format!("{:?}", self.id)) {
                closed = true;
            }
        });
        ctx.data_mut(|d| d.insert_temp(widest_key, (frame_nr, width_now)));
        let size_after = ctx.memory(|m| m.area_rect(self.id)).map(|r| r.size());
        if let (Some(a), Some(b)) = (size_before, size_after) {
            if (a - b).abs().max_elem() > 0.5 {
                ctx.request_discard("dialog size changed");
            }
        }
        keep_tab_in(ctx, egui::LayerId::new(egui::Order::Foreground, self.id));
        if closed {
            request_close(ctx);
        }
        out
    }

    /// [`Window::show`] for a window the user sizes: the body fills the
    /// window under the title bar; maximized, the window fills the main
    /// window.
    fn show_resizable<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let (default, min) = self
            .resize
            .unwrap_or((Vec2::new(900.0, 600.0), Vec2::new(600.0, 400.0)));
        let mut out = None;
        let mut closed = false;
        let mut toggle_max = false;
        let screen = ctx.content_rect();
        let max = maximized(ctx, self.id);
        let room = (screen.size() - Vec2::splat(8.0)).max(Vec2::splat(200.0));
        let min = min.min(room);
        let mut window = egui::Window::new(&self.title)
            .id(self.id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .frame(window_frame());
        // The size and place it had before it was maximized, to put back.
        let restore_key = self.id.with("chrome_restore");
        if max {
            if ctx.data(|d| d.get_temp::<Rect>(restore_key)).is_none() {
                if let Some(r) = ctx
                    .memory(|m| m.area_rect(self.id))
                    .filter(|r| r.is_finite())
                {
                    ctx.data_mut(|d| d.insert_temp(restore_key, r));
                }
            }
            window = window.resizable(false).movable(false).fixed_rect(screen);
        } else if let Some(r) = ctx.data(|d| d.get_temp::<Rect>(restore_key)) {
            // Restored: this frame puts it back, the next ones size it
            // again as the user likes.
            ctx.data_mut(|d| d.remove::<Rect>(restore_key));
            ctx.data_mut(|d| d.insert_temp(self.id.with("chrome_put_back"), r));
            window = window.resizable(false).fixed_rect(r);
        } else {
            window = placed(
                window
                    .resizable(true)
                    .default_size(default.min(room))
                    .min_size(min)
                    .max_size(room),
                ctx,
                self.id,
            );
            // The frame after it was put back keeps it there, whether
            // dialogs open in the middle or where they were left.
            let put_back = self.id.with("chrome_put_back");
            if let Some(r) = ctx.data(|d| d.get_temp::<Rect>(put_back)) {
                ctx.data_mut(|d| d.remove::<Rect>(put_back));
                window = window.current_pos(r.center());
            }
        }
        window.show(ctx, |ui| {
            hold_body(ui, self.id);
            ui.spacing_mut().item_spacing.y = 6.0;
            let min_w = title_width(ui, &self.title).max(min.x);
            ui.set_min_width(min_w);
            // The window's own rect, as the resize handles size it: the
            // body is drawn inside it and never grows it (content that
            // reaches past it is clipped, not taken as the size wanted).
            let full = ui.available_rect_before_wrap();
            let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLE_BAR));
            let panel = Rect::from_min_max(
                Pos2::new(full.left() + EDGE, bar.bottom()),
                Pos2::new(full.right() - EDGE, full.bottom() - EDGE),
            );
            ui.painter().rect_filled(panel, 0.0, Tokens::panel());
            let body = Rect::from_min_max(
                panel.min + Vec2::new(14.0, 12.0),
                panel.max - Vec2::new(14.0, 12.0),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(body)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(panel);
            child.spacing_mut().item_spacing.y = 6.0;
            form_style(&mut child);
            out = Some(add(&mut child));
            ui.allocate_rect(full, Sense::hover());
            let (close, maximize) =
                title_bar_with(ui, bar, &self.title, &format!("{:?}", self.id), Some(max));
            closed = close;
            toggle_max = maximize;
        });
        if toggle_max {
            set_maximized(ctx, self.id, !max);
        }
        keep_tab_in(ctx, egui::LayerId::new(egui::Order::Foreground, self.id));
        if closed {
            request_close(ctx);
        }
        out
    }
}

/// Dialogs are modal: while one is open, a transparent layer over the
/// whole window, under the dialogs (which sit in the foreground order),
/// takes every click, drag and scroll meant for the menus, toolbars,
/// dockers and the drawing.
pub fn modal_blocker(ctx: &Context) {
    modal_blocker_except(ctx, &[]);
}

/// [`modal_blocker`] leaving `holes` open: the toolbars whose buttons
/// the Customization options let the user move (#563).
pub fn modal_blocker_except(ctx: &Context, holes: &[Rect]) {
    // A colour picker's eyedropper waits for a click on the drawing.
    if crate::ui::color_picker::picking(ctx) {
        return;
    }
    let screen = ctx.content_rect();
    let pieces = if holes.is_empty() {
        vec![screen]
    } else {
        uncovered(screen, holes)
    };
    for (i, r) in pieces.into_iter().enumerate() {
        let id = if i == 0 {
            egui::Id::new("modal_blocker")
        } else {
            egui::Id::new(("modal_blocker", i))
        };
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(r.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(r.size());
                ui.interact(r, id.with("cover"), Sense::click_and_drag());
            });
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
    }
}

/// The layer under `pos` is the modal blocker of an open dialog (not
/// the dialog itself): what a dialog that lets the wheel through to the
/// drawing checks (#1035).
pub fn over_modal_blocker(ctx: &Context, pos: egui::Pos2) -> bool {
    ctx.layer_id_at(pos)
        .is_some_and(|l| l.id == egui::Id::new("modal_blocker"))
}

/// `screen` without `holes`, as rectangles: bands between the holes'
/// top and bottom edges, each cut where holes cross it.
pub fn uncovered(screen: Rect, holes: &[Rect]) -> Vec<Rect> {
    let holes: Vec<Rect> = holes
        .iter()
        .map(|h| h.intersect(screen))
        .filter(|h| h.is_positive())
        .collect();
    let mut ys = vec![screen.top(), screen.bottom()];
    for h in &holes {
        ys.push(h.top());
        ys.push(h.bottom());
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out = Vec::new();
    for w in ys.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        if y1 - y0 < 0.5 {
            continue;
        }
        let mut xs: Vec<(f32, f32)> = holes
            .iter()
            .filter(|h| h.top() <= y0 && h.bottom() >= y1)
            .map(|h| (h.left(), h.right()))
            .collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = screen.left();
        for (a, b) in xs {
            if a > x {
                out.push(Rect::from_min_max(Pos2::new(x, y0), Pos2::new(a, y1)));
            }
            x = x.max(b);
        }
        if x < screen.right() {
            out.push(Rect::from_min_max(
                Pos2::new(x, y0),
                Pos2::new(screen.right(), y1),
            ));
        }
    }
    out
}

/// The frame of every dialog window: white, a grey border and a shadow.
fn window_frame() -> Frame {
    Frame::new()
        .fill(crate::theme::Tokens::title_bar())
        .stroke(Stroke::new(1.0, crate::theme::Tokens::window_border()))
        .shadow(crate::theme::shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(60),
        }))
        .inner_margin(Margin::ZERO)
}

fn center_id() -> egui::Id {
    egui::Id::new("chrome_center_dialogs")
}

/// Customization > Appearance > Center Dialog Boxes, for the dialogs
/// drawn this frame.
pub fn set_center_dialogs(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(center_id(), on));
}

/// Dialogs open in the middle and stay there (the default).
pub fn center_dialogs(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(center_id())).unwrap_or(false)
}

fn close_request_id() -> egui::Id {
    egui::Id::new("chrome_dialog_close_request")
}

/// Ask the dialog system to close the open dialog (its close button).
pub fn request_close(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(close_request_id(), true));
}

/// True once after a dialog's close button was clicked.
pub fn take_close_request(ctx: &Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(close_request_id()))
        .unwrap_or(false)
}

/// The icon a message box shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageIcon {
    Question,
    /// Something to know: an "i".
    Info,
    /// Work going on (checking for updates): a turning ring of dashes,
    /// the text in bold.
    Busy,
}

/// Paint a 32 px message icon at `rect`: a blue disc with a white
/// question mark or "i".
pub(crate) fn paint_message_icon(ui: &Ui, rect: Rect, icon: MessageIcon) {
    let p = ui.painter();
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0;
    let mark = match icon {
        MessageIcon::Question => "?",
        MessageIcon::Info => "i",
        MessageIcon::Busy => {
            // Eight dashes; the brightest one goes round once a second.
            let t = ui.input(|i| i.time);
            let lead = (t * 8.0) as usize % 8;
            for k in 0..8usize {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::new(a.cos(), a.sin());
                let age = (lead + 8 - k) % 8;
                let grey = (40 + age * 24).min(220) as u8;
                p.line_segment(
                    [c + d * r * 0.45, c + d * r * 0.8],
                    Stroke::new(2.0, Color32::from_gray(grey)),
                );
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(60));
            return;
        }
    };
    p.circle_filled(c, r, Color32::from_rgb(0x1F, 0x6F, 0xC5));
    p.circle_stroke(
        c,
        r - 0.5,
        Stroke::new(1.0, Color32::from_rgb(0x14, 0x52, 0x96)),
    );
    p.text(
        c + Vec2::new(0.0, 0.5),
        Align2::CENTER_CENTER,
        mark,
        crate::theme::bold(r * 1.25),
        Color32::WHITE,
    );
}

/// A button label with its access key (the first letter) underlined.
fn access_label(text: &str) -> egui::WidgetText {
    let mut job = egui::text::LayoutJob::default();
    let font = FontId::proportional(13.0);
    let mut chars = text.chars();
    if let Some(first) = chars.next() {
        job.append(
            &first.to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: Tokens::text(),
                underline: Stroke::new(1.0, Tokens::text()),
                ..Default::default()
            },
        );
        job.append(
            chars.as_str(),
            0.0,
            egui::TextFormat {
                font_id: font,
                color: Tokens::text(),
                ..Default::default()
            },
        );
    }
    job.into()
}

/// A row of 100 x 27 push buttons aligned to the right of what was drawn
/// above them. The first is the default button (a blue border, Enter);
/// the last answers Escape. With `access_keys`, each button's first letter
/// is underlined and pressing it (with no field focused) picks it. Returns
/// the index of the button picked this frame.
pub fn button_row(ui: &mut Ui, labels: &[&str], access_keys: bool) -> Option<usize> {
    let left = (ui.min_rect().width() - row_width(labels.len())).max(0.0);
    button_row_after(ui, labels, access_keys, left)
}

/// The width of a row of `n` buttons of [`button_row`].
pub fn row_width(n: usize) -> f32 {
    n as f32 * 100.0 + (n.saturating_sub(1)) as f32 * ROW_SPACING
}

const ROW_SPACING: f32 = 8.0;

/// [`button_row`] with the buttons `left` points past where the row
/// starts.
pub fn button_row_after(
    ui: &mut Ui,
    labels: &[&str],
    access_keys: bool,
    left: f32,
) -> Option<usize> {
    let mut picked = None;
    let spacing = ROW_SPACING;
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        ui.add_space(left);
        for (i, label) in labels.iter().enumerate() {
            let text: egui::WidgetText = if access_keys {
                access_label(label)
            } else {
                (*label).into()
            };
            let resp = ui
                .scope(|ui| {
                    if i == 0 {
                        let w = &mut ui.visuals_mut().widgets;
                        w.inactive.bg_stroke = Stroke::new(1.0, Tokens::ACCENT);
                        w.inactive.weak_bg_fill = crate::theme::Tokens::tool_hover();
                    }
                    ui.add_sized([100.0, 27.0], egui::Button::new(text))
                })
                .inner;
            let resp = crate::ui::tips::named(resp, label);
            if resp.clicked() {
                picked = Some(i);
            }
        }
    });
    let typing = ui.memory(|m| m.focused().is_some());
    ui.input(|inp| {
        if picked.is_some() {
            return;
        }
        if inp.key_pressed(egui::Key::Enter) && !typing {
            picked = Some(0);
        } else if inp.key_pressed(egui::Key::Escape) && labels.len() > 1 {
            picked = Some(labels.len() - 1);
        } else if access_keys && !typing && inp.modifiers.is_none() {
            for ev in &inp.events {
                if let egui::Event::Text(t) = ev {
                    let typed = t.to_lowercase();
                    if let Some(i) = labels.iter().position(|l| {
                        l.chars()
                            .next()
                            .map(|c| c.to_lowercase().to_string() == typed)
                            .unwrap_or(false)
                    }) {
                        picked = Some(i);
                    }
                }
            }
        }
    });
    picked
}

/// A message box: the application name as title, an icon, the message and
/// a row of buttons (see [`button_row`]). Returns the index of the button
/// picked, the last one when the close button was clicked.
pub fn message_box(
    ctx: &Context,
    icon: MessageIcon,
    text: &str,
    buttons: &[&str],
) -> Option<usize> {
    message_box_with(
        ctx,
        icon,
        text,
        buttons,
        None,
        buttons.len().saturating_sub(1),
    )
}

/// A [`message_box`] whose close button (and Esc) answers with the button
/// at `on_close` rather than the last one: for a message whose last
/// button opens a page, so closing it never does.
pub fn message_box_closing_with(
    ctx: &Context,
    icon: MessageIcon,
    text: &str,
    buttons: &[&str],
    on_close: usize,
) -> Option<usize> {
    message_box_with(ctx, icon, text, buttons, None, on_close)
}

/// A [`message_box`] with a check box under the message ("Do not show
/// this message again").
pub fn message_box_check(
    ctx: &Context,
    icon: MessageIcon,
    text: &str,
    buttons: &[&str],
    check: &str,
    checked: &mut bool,
) -> Option<usize> {
    message_box_with(
        ctx,
        icon,
        text,
        buttons,
        Some((check, checked)),
        buttons.len().saturating_sub(1),
    )
}

fn message_box_with(
    ctx: &Context,
    icon: MessageIcon,
    text: &str,
    buttons: &[&str],
    check: Option<(&str, &mut bool)>,
    on_close: usize,
) -> Option<usize> {
    let mut picked = None;
    let before = take_close_request(ctx);
    window("方寸 Draw").fits_each_content().show(ctx, |ui| {
        ui.set_min_width(360.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            paint_message_icon(ui, rect, icon);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.set_max_width(380.0);
                if text.contains("**") {
                    // A warning marked **so** in the message is red and
                    // underlined.
                    ui.add(egui::Label::new(message_job(ui, text)).wrap());
                } else {
                    let mut rich = egui::RichText::new(text).size(13.5);
                    if icon == MessageIcon::Busy {
                        rich = rich.strong();
                    }
                    ui.add(egui::Label::new(rich).wrap());
                }
            });
        });
        if let Some((label, checked)) = check {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(48.0);
                ui.checkbox(checked, label);
            });
        }
        ui.add_space(14.0);
        picked = button_row(ui, buttons, true);
    });
    if before || take_close_request(ctx) {
        picked = Some(on_close);
    }
    picked
}

/// The red of a warning marked in a message.
const WARNING_RED: egui::Color32 = egui::Color32::from_rgb(0xD9, 0x1E, 0x18);

/// `text` laid out for a message box: the parts between `**` marks red
/// and underlined, the rest in the text colour.
fn message_job(ui: &Ui, text: &str) -> egui::text::LayoutJob {
    let font = egui::FontId::proportional(13.5);
    let normal = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
    let marked = egui::TextFormat {
        color: WARNING_RED,
        underline: egui::Stroke::new(1.0, WARNING_RED),
        ..egui::TextFormat::simple(font, WARNING_RED)
    };
    let mut job = egui::text::LayoutJob::default();
    for (i, part) in text.split("**").enumerate() {
        if !part.is_empty() {
            let format = if i % 2 == 1 {
                marked.clone()
            } else {
                normal.clone()
            };
            job.append(part, 0.0, format);
        }
    }
    job
}

/// Only the title bar moves a dialog (#6473): the window under it is
/// dragged from anywhere on its surface (it has no title bar of egui's
/// own), so a drag that began on a button, a label or the empty body
/// carried the whole dialog along. The body, as laid out last frame,
/// takes such drags first; the widgets drawn on it after this still get
/// their own.
fn hold_body(ui: &mut Ui, id: egui::Id) {
    let Some(r) = ui
        .ctx()
        .memory(|m| m.area_rect(id))
        .filter(|r| r.is_finite())
    else {
        return;
    };
    let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + TITLE_BAR), r.max);
    if body.height() > 0.0 {
        // Not focusable: Tab still goes from field to field. Part of
        // the window, as its move handle is.
        ui.interact(body, id.with("chrome_body_hold"), Sense::DRAG)
            .widget_info(|| egui::WidgetInfo::new(egui::WidgetType::Window));
    }
}

/// The white title bar: title at the left, the close button at the right.
/// Returns true when the close button was clicked.
fn title_bar(ui: &mut Ui, bar: Rect, title: &str, id: &str) -> bool {
    title_bar_with(ui, bar, title, id, None).0
}

/// [`title_bar`] with a maximize button (showing `maximized`) before the
/// close button when `maximized` is given. Returns (close clicked,
/// maximize clicked).
fn title_bar_with(
    ui: &mut Ui,
    bar: Rect,
    title: &str,
    id: &str,
    maximized: Option<bool>,
) -> (bool, bool) {
    let painter = ui.painter();
    painter.rect_filled(bar, 0.0, crate::theme::Tokens::title_bar());
    painter.text(
        Pos2::new(bar.left() + 12.0, bar.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(TITLE_FONT),
        crate::theme::Tokens::text(),
    );
    let close = Rect::from_min_max(
        Pos2::new(bar.right() - CLOSE_W, bar.top()),
        bar.right_bottom(),
    );
    let resp = ui.interact(close, egui::Id::new((id, "close")), Sense::click());
    let resp =
        crate::ui::tips::RichTip::rich_tip(resp, crate::ui::tips::keyed("dialog.close_window"));
    let color = if resp.hovered() {
        ui.painter().rect_filled(close, 0.0, CLOSE_HOVER);
        Color32::WHITE
    } else {
        crate::theme::Tokens::text()
    };
    let c = close.center();
    let s = Stroke::new(1.3, color);
    let d = 6.0;
    ui.painter()
        .line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], s);
    ui.painter()
        .line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], s);
    let mut max_clicked = false;
    if let Some(max) = maximized {
        let rect = Rect::from_min_max(
            Pos2::new(close.left() - CLOSE_W, bar.top()),
            Pos2::new(close.left(), bar.bottom()),
        );
        let resp = ui.interact(rect, egui::Id::new((id, "maximize")), Sense::click());
        let key = if max {
            "dialog.restore_window"
        } else {
            "dialog.maximize_window"
        };
        let resp = crate::ui::tips::RichTip::rich_tip(resp, crate::ui::tips::keyed(key));
        let color = if resp.hovered() {
            ui.painter()
                .rect_filled(rect, 0.0, crate::theme::Tokens::panel());
            crate::theme::Tokens::text()
        } else {
            crate::theme::Tokens::text()
        };
        let s = Stroke::new(1.2, color);
        let c = rect.center();
        if max {
            // Two squares, one behind the other.
            let a = Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(8.0));
            let b = Rect::from_center_size(c + Vec2::new(1.5, -1.5), Vec2::splat(8.0));
            ui.painter()
                .rect_stroke(a, 0.0, s, egui::StrokeKind::Middle);
            ui.painter().line_segment([b.left_top(), b.right_top()], s);
            ui.painter()
                .line_segment([b.right_top(), b.right_bottom()], s);
            ui.painter()
                .line_segment([b.right_bottom(), Pos2::new(a.right(), b.bottom())], s);
            ui.painter()
                .line_segment([b.left_top(), Pos2::new(b.left(), a.top())], s);
        } else {
            ui.painter().rect_stroke(
                Rect::from_center_size(c, Vec2::splat(10.0)),
                0.0,
                s,
                egui::StrokeKind::Middle,
            );
        }
        max_clicked = resp.clicked();
    }
    (resp.clicked(), max_clicked)
}

/// Controls inside a dialog body: square corners, grey borders, the blue
/// border while typing, grey lists and buttons.
pub fn form_style(ui: &mut Ui) {
    let v = ui.visuals_mut();
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::ZERO;
        w.expansion = 0.0;
    }
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, crate::theme::Tokens::control_border());
    v.widgets.inactive.weak_bg_fill = crate::theme::Tokens::control_fill();
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, FIELD_FOCUS);
    v.widgets.hovered.weak_bg_fill = crate::theme::Tokens::tool_hover();
    v.widgets.active.bg_stroke = Stroke::new(1.0, FIELD_FOCUS);
    v.widgets.open.bg_stroke = Stroke::new(1.0, FIELD_FOCUS);
    v.widgets.open.weak_bg_fill = crate::theme::Tokens::tool_hover();
    v.selection.stroke = Stroke::new(1.0, FIELD_FOCUS);
    v.extreme_bg_color = crate::theme::Tokens::field();
    v.text_edit_bg_color = Some(crate::theme::Tokens::field());
    // A chosen radio button shows a large black dot, as on the desktop.
    ui.spacing_mut().icon_width_inner = 12.0;
}

/// A white panel with a light border, for lists and page frames.
pub fn panel() -> Frame {
    Frame::new()
        .fill(crate::theme::Tokens::field())
        .stroke(Stroke::new(1.0, crate::theme::Tokens::border()))
        .inner_margin(Margin::same(6))
}

/// A section heading: its text, then a light line to the right edge.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, Tokens::text());
    let h = galley.size().y.max(18.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let text_w = galley.size().x;
    ui.painter().galley(
        Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        Tokens::text(),
    );
    let y = rect.center().y.round() + 0.5;
    ui.painter().hline(
        (rect.left() + text_w + 12.0)..=rect.right(),
        y,
        Stroke::new(1.0, crate::theme::Tokens::border()),
    );
    ui.add_space(4.0);
}

/// A push button of the standard dialog size (100 x 27).
pub fn button(ui: &mut Ui, text: &str) -> egui::Response {
    let resp = ui.add_sized([100.0, 27.0], egui::Button::new(text));
    crate::ui::tips::named(resp, text)
}

// ----- absolute form layout ---------------------------------------------------

/// A bold heading at a point of the body (General, Dimensions).
pub fn heading(ui: &mut Ui, at: Pos2, text: &str) {
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        text,
        crate::theme::bold(13.0),
        crate::theme::Tokens::text(),
    );
}

/// A label right-aligned so it ends at `right`, centred on `y`.
pub fn label_right(ui: &mut Ui, right: f32, y: f32, text: &str) {
    ui.painter().text(
        Pos2::new(right, y),
        Align2::RIGHT_CENTER,
        text,
        FontId::proportional(13.0),
        crate::theme::Tokens::text(),
    );
}

/// A label left-aligned from `at`.
pub fn label_at(ui: &mut Ui, at: Pos2, text: &str) {
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.0),
        crate::theme::Tokens::text(),
    );
}

/// A one-line text field filling `rect`.
pub fn text_field(ui: &mut Ui, rect: Rect, text: &mut String) -> egui::Response {
    ui.put(
        rect,
        egui::TextEdit::singleline(text)
            .vertical_align(egui::Align::Center)
            .margin(Margin::symmetric(4, 0))
            .min_size(rect.size()),
    )
}

/// A push button filling `rect`.
pub fn button_at(ui: &mut Ui, rect: Rect, text: &str) -> egui::Response {
    let resp = ui.put(rect, egui::Button::new(text));
    crate::ui::tips::named(resp, text)
}

/// A list (combo box) filling `rect`.
pub fn combo<R>(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    selected: impl Into<egui::WidgetText>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut out = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().interact_size.y = rect.height();
        ui.spacing_mut().button_padding = Vec2::new(4.0, 0.0);
        out = crate::ui::keynav::ComboBox::from_id_salt(id)
            .width(rect.width())
            .height(400.0)
            .selected_text(selected)
            .show_ui(ui, add)
            .inner;
    });
    out
}

/// A number field with the up and down arrows at its right end (a spin
/// box): typing commits on Enter or when the
/// field loses focus, the arrows step by `step`. Returns the new value.
#[allow(clippy::too_many_arguments)]
pub fn spin_field(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    value: f64,
    decimals: usize,
    suffix: &str,
    step: f64,
    range: std::ops::RangeInclusive<f64>,
) -> Option<f64> {
    let arrows = 23.0;
    let field = Rect::from_min_max(
        rect.min,
        Pos2::new(rect.right() - arrows + 1.0, rect.bottom()),
    );
    let mut out = number_field(ui, id, field, value, decimals, suffix, range.clone());
    // The arrows: a column at the right inside the same border.
    let col = Rect::from_min_max(Pos2::new(field.right() - 1.0, rect.top()), rect.max);
    let painter = ui.painter();
    painter.rect(
        col,
        0.0,
        crate::theme::Tokens::field(),
        Stroke::new(1.0, crate::theme::Tokens::control_border()),
        egui::StrokeKind::Inside,
    );
    let half = col.height() / 2.0;
    for (i, up) in [(0, true), (1, false)] {
        let r = Rect::from_min_size(
            Pos2::new(col.left(), col.top() + i as f32 * half),
            Vec2::new(col.width(), half),
        );
        // Clicks but no focus: Tab from the box goes to the next box,
        // not to the arrows beside it (#3886, as the bars' boxes, #1537).
        let a = ui.interact(r, egui::Id::new((id, "spin", i)), Sense::CLICK);
        if a.hovered() {
            ui.painter()
                .rect_filled(r.shrink(1.0), 0.0, crate::theme::Tokens::tool_hover());
        }
        let c = r.center();
        let pts = if up {
            vec![
                c + Vec2::new(-3.5, 1.5),
                c + Vec2::new(3.5, 1.5),
                c + Vec2::new(0.0, -2.0),
            ]
        } else {
            vec![
                c + Vec2::new(-3.5, -1.5),
                c + Vec2::new(3.5, -1.5),
                c + Vec2::new(0.0, 2.0),
            ]
        };
        ui.painter().add(egui::epaint::PathShape::convex_polygon(
            pts,
            Tokens::text_dim(),
            Stroke::NONE,
        ));
        if a.clicked() {
            let base = out.unwrap_or(value);
            let v = (base + if up { step } else { -step }).clamp(*range.start(), *range.end());
            out = Some(v);
        }
    }
    out
}

/// A number typed in a text field: it commits on Enter or when the field
/// loses focus. Returns the new value.
pub fn number_field(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    value: f64,
    decimals: usize,
    suffix: &str,
    range: std::ops::RangeInclusive<f64>,
) -> Option<f64> {
    let edit_id = egui::Id::new((id, "number_text"));
    let shown = format_number(value, decimals, suffix);
    let stored = ui.ctx().data(|d| d.get_temp::<String>(edit_id));
    let fresh = stored.is_none();
    let mut text = stored.unwrap_or_else(|| shown.clone());
    let resp = ui.put(
        rect,
        egui::TextEdit::singleline(&mut text)
            .id(number_edit_id(id))
            .vertical_align(egui::Align::Center)
            .margin(Margin::symmetric(4, 0))
            .min_size(rect.size()),
    );
    // Just focused, its number is selected to be typed over (#3886).
    crate::ui::field::select_all_when_focused(ui, &resp, fresh, &text);
    let mut out = None;
    if resp.has_focus() {
        ui.ctx().data_mut(|d| d.insert_temp(edit_id, text.clone()));
    } else {
        if resp.lost_focus() {
            if let Some(v) = parse_number(&text) {
                let v = v.clamp(*range.start(), *range.end());
                if (v - value).abs() > 1e-12 {
                    out = Some(v);
                }
            }
        }
        ui.ctx().data_mut(|d| d.remove::<String>(edit_id));
    }
    out
}

/// The id of the text box of [`number_field`] (and [`spin_field`]) `id`,
/// to give it the keyboard.
pub fn number_edit_id(id: &str) -> egui::Id {
    egui::Id::new((id, "number_edit"))
}

/// A number as the fields show it: `decimals` places, the suffix after a
/// space.
pub fn format_number(v: f64, decimals: usize, suffix: &str) -> String {
    let s = format!("{v:.decimals$}");
    if suffix.is_empty() {
        s
    } else {
        format!("{s} {suffix}")
    }
}

/// The number typed in a field's text (a unit after it is ignored; a
/// comma counts as the decimal point; sums such as `10+5` work).
pub fn parse_number(text: &str) -> Option<f64> {
    crate::ui::field::parse(text, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message's part marked `**` is laid out red and underlined, the
    /// rest in the text colour.
    #[test]
    fn a_marked_warning_is_red_and_underlined() {
        let ctx = crate::theme::ui_context();
        let mut job = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            job = Some(message_job(ui, "**Slow:** rest\n\nmore"));
        });
        out.textures_delta.clear();
        let job = job.expect("job");
        assert_eq!(job.text, "Slow: rest\n\nmore");
        assert_eq!(job.sections.len(), 2);
        let (warn, rest) = (&job.sections[0].format, &job.sections[1].format);
        assert_eq!(warn.color, WARNING_RED);
        assert_eq!(warn.underline.width, 1.0);
        assert_ne!(rest.color, WARNING_RED);
        assert_eq!(rest.underline.width, 0.0);
    }

    /// The browser notice opens with its warning, marked, in every
    /// language, then the WebAssembly and the desktop paragraphs.
    #[test]
    fn the_browser_notice_leads_with_its_marked_warning_in_every_language() {
        for (code, _) in crate::i18n::LANGUAGES {
            crate::i18n::with_thread_language(code, || {
                let text = crate::i18n::tr("web.notice_text");
                assert!(text.starts_with("**"), "{code}: {text}");
                assert_eq!(text.matches("**").count(), 2, "{code}: {text}");
                assert_eq!(text.split("\n\n").count(), 3, "{code}: {text}");
                assert!(
                    text.split("\n\n")
                        .nth(1)
                        .unwrap_or("")
                        .contains("WebAssembly"),
                    "{code}"
                );
            });
        }
    }

    /// The browser notice tells what the browser has of fonts: not the
    /// computer's own, but the page's catalogue and the fonts added in
    /// the Font Manager; it said only the bundled fonts were there
    /// (#1417).
    #[test]
    fn the_browser_notice_tells_where_fonts_come_from() {
        crate::i18n::with_thread_language("en", || {
            let text = crate::i18n::tr("web.notice_text");
            let first = text.split("\n\n").next().unwrap_or("");
            assert!(!first.contains("bundled"), "{first}");
            assert!(first.contains("installed on your computer"), "{first}");
            assert!(first.contains("Font Manager"), "{first}");
        });
        let en = crate::i18n::with_thread_language("en", || crate::i18n::tr("web.notice_text"));
        for (code, _) in crate::i18n::LANGUAGES {
            let text =
                crate::i18n::with_thread_language(code, || crate::i18n::tr("web.notice_text"));
            // Each language says it in its own words.
            assert!(code == "en" || text != en, "{code}");
        }
    }

    /// The screen less the holes is covered once, and no piece reaches
    /// into a hole (#563).
    #[test]
    fn the_blocker_leaves_the_holes_open() {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let holes = [
            Rect::from_min_max(Pos2::new(0.0, 24.0), Pos2::new(700.0, 60.0)),
            Rect::from_min_max(Pos2::new(300.0, 100.0), Pos2::new(500.0, 140.0)),
        ];
        let pieces = uncovered(screen, &holes);
        let area: f32 = pieces.iter().map(|r| r.area()).sum();
        let holes_area: f32 = holes.iter().map(|r| r.area()).sum();
        assert!((area + holes_area - screen.area()).abs() < 1.0, "{area}");
        for p in &pieces {
            for h in &holes {
                assert!(!p.intersect(*h).is_positive(), "{p:?} {h:?}");
            }
        }
        assert_eq!(uncovered(screen, &[]), vec![screen]);
    }

    /// A dialog opens centred, moves when its title bar is dragged and
    /// stays there while open; opened again it is centred again.
    #[test]
    fn dialogs_open_centred_and_move_by_their_title_bar() {
        let ctx = crate::theme::ui_context();
        set_center_dialogs(&ctx, true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let run = |ctx: &Context, events: Vec<egui::Event>, show: bool| -> Option<Rect> {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut rect = None;
            let mut out = ctx.run_ui(input, |ui| {
                if show {
                    window("Movable")
                        .show(ui.ctx(), |ui| {
                            ui.label("body");
                            ui.add_space(80.0);
                        })
                        .map(|_| ());
                    rect = ui.ctx().memory(|m| {
                        m.area_rect(egui::Id::new(("chrome_dialog", "Movable".to_string())))
                    });
                }
            });
            out.textures_delta.clear();
            rect
        };
        for _ in 0..3 {
            run(&ctx, Vec::new(), true);
        }
        let r = run(&ctx, Vec::new(), true).expect("shown");
        assert!((r.center() - screen.center()).length() < 2.0, "{r:?}");
        // Drag the title bar 200 px right and 100 px down.
        let from = Pos2::new(r.left() + 40.0, r.top() + TITLE_BAR / 2.0);
        let to = from + Vec2::new(200.0, 100.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&ctx, vec![egui::Event::PointerMoved(from)], true);
        run(&ctx, vec![press(from, true)], true);
        for i in 1..=5 {
            let p = from + (to - from) * (i as f32 / 5.0);
            run(&ctx, vec![egui::Event::PointerMoved(p)], true);
        }
        run(&ctx, vec![press(to, false)], true);
        let moved = run(&ctx, Vec::new(), true).expect("shown");
        assert!(
            (moved.center() - (r.center() + Vec2::new(200.0, 100.0))).length() < 3.0,
            "{r:?} -> {moved:?}"
        );
        // Closed for a frame, then opened again: centred.
        run(&ctx, Vec::new(), false);
        run(&ctx, Vec::new(), false);
        run(&ctx, Vec::new(), true);
        let again = run(&ctx, Vec::new(), true).expect("shown");
        assert!(
            (again.center() - screen.center()).length() < 2.0,
            "{again:?}"
        );
    }

    /// Only the title bar moves a dialog: a drag that starts on one of its
    /// buttons or on the empty body leaves it where it is (#6473), as a
    /// drag on the title bar still moves it.
    #[test]
    fn a_drag_inside_a_dialog_leaves_it_in_place() {
        let ctx = crate::theme::ui_context();
        set_center_dialogs(&ctx, true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let button = std::cell::Cell::new(Rect::NOTHING);
        let run = |ctx: &Context, events: Vec<egui::Event>| -> Option<Rect> {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut rect = None;
            let mut out = ctx.run_ui(input, |ui| {
                window("Held")
                    .show(ui.ctx(), |ui| {
                        button.set(ui.button("OK").rect);
                        ui.add_space(80.0);
                    })
                    .map(|_| ());
                rect = ui
                    .ctx()
                    .memory(|m| m.area_rect(egui::Id::new(("chrome_dialog", "Held".to_string()))));
            });
            out.textures_delta.clear();
            rect
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let drag = |from: Pos2| {
            let to = from + Vec2::new(150.0, 90.0);
            run(&ctx, vec![egui::Event::PointerMoved(from)]);
            run(&ctx, vec![press(from, true)]);
            for i in 1..=5 {
                let p = from + (to - from) * (i as f32 / 5.0);
                run(&ctx, vec![egui::Event::PointerMoved(p)]);
            }
            run(&ctx, vec![press(to, false)]);
            run(&ctx, Vec::new()).expect("shown")
        };
        for _ in 0..3 {
            run(&ctx, Vec::new());
        }
        let r = run(&ctx, Vec::new()).expect("shown");
        let on_button = drag(button.get().center());
        assert!(
            (on_button.min - r.min).length() < 0.5,
            "a drag from the button moved it: {r:?} -> {on_button:?}"
        );
        let empty = Pos2::new(r.center().x, r.bottom() - 30.0);
        let on_body = drag(empty);
        assert!(
            (on_body.min - r.min).length() < 0.5,
            "a drag from the body moved it: {r:?} -> {on_body:?}"
        );
        let moved = drag(Pos2::new(r.left() + 40.0, r.top() + TITLE_BAR / 2.0));
        assert!(
            (moved.min - (r.min + Vec2::new(150.0, 90.0))).length() < 3.0,
            "the title bar still moves it: {r:?} -> {moved:?}"
        );
    }

    /// A dialog whose lines get wider or narrower as its options change
    /// keeps its title bar where it is: its top and left edges stay put,
    /// and once widened it does not get narrower again while open, so it
    /// does not shift left and right at every click (#4997, #4999).
    #[test]
    fn a_dialog_keeps_its_place_when_its_options_change_its_width() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let id = egui::Id::new(("chrome_dialog", "Steady".to_string()));
        let run = |wide: f32, tall: f32| -> Rect {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                window("Steady")
                    .show(ui.ctx(), |ui| {
                        ui.label("body");
                        ui.allocate_space(Vec2::new(wide, tall));
                    })
                    .map(|_| ());
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id)).expect("shown")
        };
        for _ in 0..4 {
            run(300.0, 40.0);
        }
        let first = run(300.0, 40.0);
        // Kept as it is, it stays the same size (the width it keeps is
        // not added to again at every frame).
        for _ in 0..6 {
            let r = run(300.0, 40.0);
            assert!((r.width() - first.width()).abs() < 0.5, "{first:?} -> {r:?}");
        }
        let mut widest = first.width();
        for (frame, (w, h)) in [
            (500.0, 40.0),
            (300.0, 120.0),
            (420.0, 20.0),
            (300.0, 40.0),
            (500.0, 200.0),
        ]
        .into_iter()
        .enumerate()
        {
            for _ in 0..3 {
                let r = run(w, h);
                assert!((r.left() - first.left()).abs() < 1.0, "{frame}: {first:?} -> {r:?}");
                assert!((r.top() - first.top()).abs() < 1.0, "{frame}: {first:?} -> {r:?}");
                assert!(r.width() >= widest - 0.5, "{frame}: narrower {r:?}");
                widest = widest.max(r.width());
            }
        }
        assert!(widest > first.width() + 150.0, "widened {widest}");
    }

    /// #5124: a dialog that loses a whole part (the Print dialog's
    /// preview pane) fits what is left once told to forget its widest
    /// width, instead of keeping the empty room.
    #[test]
    fn a_dialog_told_to_forget_its_width_gets_narrower() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let id = egui::Id::new(("chrome_dialog", "Narrows".to_string()));
        let run = |wide: f32| -> Rect {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                window("Narrows")
                    .show(ui.ctx(), |ui| {
                        ui.allocate_space(Vec2::new(wide, 40.0));
                    })
                    .map(|_| ());
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id)).expect("shown")
        };
        for _ in 0..4 {
            run(900.0);
        }
        let wide = run(900.0);
        // Narrower content alone keeps the width (#4997).
        for _ in 0..3 {
            assert!(run(400.0).width() >= wide.width() - 0.5);
        }
        forget_widest(&ctx, "Narrows");
        let mut r = run(400.0);
        for _ in 0..4 {
            r = run(400.0);
        }
        assert!(r.width() < wide.width() - 300.0, "{wide:?} -> {r:?}");
    }

    /// #5124 again: with lines that fill the dialog's width (separators,
    /// a row of buttons kept at the right, as in the Print dialog) the
    /// window kept the room the preview pane took, since the window
    /// itself kept its last width and those lines filled it again.
    #[test]
    fn a_dialog_with_full_width_lines_gets_narrower_when_told() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let id = egui::Id::new(("chrome_dialog", "Fills".to_string()));
        let run = |wide: f32| -> Rect {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                window("Fills")
                    .show(ui.ctx(), |ui| {
                        ui.label("tabs");
                        ui.separator();
                        ui.allocate_space(Vec2::new(wide, 40.0));
                        ui.separator();
                        ui.horizontal(|ui| {
                            let _ = ui.button("left");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let _ = ui.button("right");
                                },
                            );
                        });
                    })
                    .map(|_| ());
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id)).expect("shown")
        };
        for _ in 0..4 {
            run(900.0);
        }
        let wide = run(900.0);
        for _ in 0..3 {
            assert!(run(400.0).width() >= wide.width() - 0.5);
        }
        forget_widest(&ctx, "Fills");
        let mut r = run(400.0);
        for _ in 0..4 {
            r = run(400.0);
        }
        assert!(r.width() < wide.width() - 300.0, "{wide:?} -> {r:?}");
        // And it stays that width from then on.
        for _ in 0..4 {
            let again = run(400.0);
            assert!((again.width() - r.width()).abs() < 0.5, "{r:?} -> {again:?}");
        }
    }

    /// A resizable dialog keeps its size from frame to frame (its body
    /// never grows it), fills the main window when maximized and comes
    /// back to its size when restored.
    #[test]
    fn a_resizable_dialog_keeps_its_size_and_maximizes() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 1000.0));
        let id = egui::Id::new(("chrome_dialog", "Sized".to_string()));
        let run = |ctx: &Context| -> Option<Rect> {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                window("Sized")
                    .resizable(Vec2::new(900.0, 600.0), Vec2::new(500.0, 400.0))
                    .show(ui.ctx(), |ui| {
                        // A body that takes all the room it is given.
                        let size = ui.available_size();
                        ui.allocate_exact_size(size, egui::Sense::hover());
                        ui.label("more");
                    });
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id))
        };
        let mut last = None;
        for _ in 0..6 {
            last = run(&ctx);
        }
        let r = last.expect("shown");
        assert!(
            (r.width() - 900.0).abs() < 1.0 && (r.height() - 600.0).abs() < 1.0,
            "{r:?}"
        );
        assert!((r.center() - screen.center()).length() < 2.0, "{r:?}");
        set_maximized(&ctx, id, true);
        for _ in 0..3 {
            last = run(&ctx);
        }
        let big = last.expect("shown");
        assert!((big.size() - screen.size()).length() < 2.0, "{big:?}");
        assert!(maximized(&ctx, id));
        set_maximized(&ctx, id, false);
        for _ in 0..4 {
            last = run(&ctx);
        }
        let back = last.expect("shown");
        assert!((back.size() - r.size()).length() < 2.0, "{back:?}");
        assert!((back.min - r.min).length() < 2.0, "{back:?} vs {r:?}");
    }

    /// A dialog nearly as tall as the window moves down and sideways
    /// when its title bar is dragged, out of the window as far as a part
    /// of it stays in (#908): kept wholly inside, it could not move.
    #[test]
    fn a_dialog_as_tall_as_the_window_drags_partly_out_of_it() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let id = egui::Id::new(("chrome_dialog", "Tall".to_string()));
        let run = |ctx: &Context, events: Vec<egui::Event>| -> Option<Rect> {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                window("Tall").show(ui.ctx(), |ui| {
                    ui.label("body");
                    ui.add_space(2000.0);
                });
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id))
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let drag = |ctx: &Context, from: Pos2, to: Pos2| {
            run(ctx, vec![egui::Event::PointerMoved(from)]);
            run(ctx, vec![press(from, true)]);
            for i in 1..=5 {
                run(
                    ctx,
                    vec![egui::Event::PointerMoved(
                        from + (to - from) * (i as f32 / 5.0),
                    )],
                );
            }
            run(ctx, vec![press(to, false)]);
            run(ctx, Vec::new()).expect("shown")
        };
        for _ in 0..3 {
            run(&ctx, Vec::new());
        }
        let r = run(&ctx, Vec::new()).expect("shown");
        assert!(r.height() > 700.0, "{r:?}");
        // Down and to the right by 200 px: it follows.
        let from = Pos2::new(r.left() + 40.0, r.top() + TITLE_BAR / 2.0);
        let moved = drag(&ctx, from, from + Vec2::new(200.0, 200.0));
        assert!(
            (moved.min - (r.min + Vec2::new(200.0, 200.0))).length() < 3.0,
            "{r:?} -> {moved:?}"
        );
        // Far down and left: its title bar and a part of it stay in.
        let from = Pos2::new(moved.left() + 40.0, moved.top() + TITLE_BAR / 2.0);
        let far = drag(&ctx, from, from + Vec2::new(-3000.0, 3000.0));
        assert!(far.top() <= screen.bottom() - TITLE_BAR + 0.5, "{far:?}");
        assert!(far.top() > screen.bottom() - 200.0, "{far:?}");
        assert!(far.right() >= screen.left() + KEPT_IN_VIEW - 0.5, "{far:?}");
        assert!(far.right() < screen.left() + 200.0, "{far:?}");
        // Up: never above the window's top edge.
        let from = Pos2::new(far.right() - 40.0, far.top() + TITLE_BAR / 2.0);
        let up = drag(&ctx, from, Pos2::new(from.x, -3000.0));
        assert!(up.top() >= screen.top() - 0.5, "{up:?}");
    }

    #[test]
    fn drag_reach_keeps_a_part_of_the_dialog_in_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0));
        let r = drag_reach(screen, Vec2::new(400.0, 300.0));
        assert_eq!(r.top(), 0.0);
        assert_eq!(r.left(), -(400.0 - KEPT_IN_VIEW));
        assert_eq!(r.right(), 1000.0 + 400.0 - KEPT_IN_VIEW);
        assert_eq!(r.bottom(), 700.0 + 300.0 - TITLE_BAR);
        // A dialog narrower than what is kept stays inside sideways.
        let r = drag_reach(screen, Vec2::new(60.0, 20.0));
        assert_eq!((r.left(), r.right(), r.bottom()), (0.0, 1000.0, 700.0));
    }

    /// A message box that follows another one of a different size (the
    /// boxes share one window) is drawn in its own size and place from
    /// its first frame: the icon, the text and the buttons inside the
    /// window, and the window centred. egui sizes a window from the frame
    /// before; the frame is laid out again when the size changed (an
    /// update's download line was cut off with its button).
    #[test]
    fn a_message_box_is_laid_out_in_its_own_size_from_its_first_frame() {
        let ctx = crate::theme::ui_context();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1366.0, 700.0));
        let id = egui::Id::new(("chrome_dialog", "方寸 Draw".to_string()));
        let run = |text: &str, buttons: &[&str]| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                message_box(ui.ctx(), MessageIcon::Info, text, buttons);
            });
            out.textures_delta.clear();
            let area = ctx.memory(|m| m.area_rect(id)).expect("shown");
            let mut texts = Vec::new();
            for c in &out.shapes {
                if let egui::Shape::Text(t) = &c.shape {
                    texts.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    ));
                }
            }
            (area, texts)
        };
        let wide = [
            "Install",
            "Download",
            "Release notes",
            "Skip this version",
            "Close",
        ];
        for _ in 0..3 {
            run("TraceDraw 9.0.0 is available (this is 8.0.0).", &wide);
        }
        let long = "A longer message that wraps onto a second line in the narrower \
                    box, with a single button under it.";
        for frame in 0..3 {
            let (area, texts) = run(long, &["Close"]);
            assert!(
                (area.center().x - screen.center().x).abs() < 2.0,
                "frame {frame}: centred {area:?}"
            );
            for (text, r) in &texts {
                assert!(
                    area.expand(0.5).contains_rect(*r),
                    "frame {frame}: {text:?} {r:?} outside {area:?}"
                );
            }
            let close = texts.iter().find(|(t, _)| t == "Close").expect("button");
            assert!(close.1.right() > area.center().x, "on the right");
        }
    }

    #[test]
    fn fields_read_numbers_with_units_and_commas() {
        assert_eq!(parse_number("210.0 mm"), Some(210.0));
        assert_eq!(parse_number(" 1920,5 px"), Some(1920.5));
        assert_eq!(parse_number("-3"), Some(-3.0));
        assert_eq!(parse_number("mm"), None);
        assert_eq!(parse_number(""), None);
        assert_eq!(format_number(210.0, 1, "mm"), "210.0 mm");
        assert_eq!(format_number(3.0, 0, ""), "3");
    }
}
