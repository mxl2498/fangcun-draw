//! Pages chosen together (#4739): in the Multipage View, Layout > Select
//! Pages lets a click choose a page (Shift or Ctrl adds or takes one
//! away) and a drag choose every page its box touches; Select All Pages
//! takes them all, and the Pages panel's boxes choose them too. The
//! chosen pages are then turned (a quarter turn either way, a half turn
//! or any angle), flipped, scaled, sized or deleted together, one undo
//! step each, from the Selected pages part of the Pages panel.

use crate::app::App;
use crate::i18n::{tr, trf};
use tracedraw_core::geometry::{Affine, Point, Rect, Size};
use tracedraw_core::{Command, PageId, ShapeId};

/// The chosen pages and the settings of their commands.
#[derive(Debug, Clone)]
pub struct PageBatch {
    /// The chosen pages, in the order they were chosen.
    pub pages: Vec<PageId>,
    /// Layout > Select Pages is on: clicks and drags in the Multipage
    /// View choose pages instead of objects.
    pub picking: bool,
    /// The box being dragged, in the current page's coordinates.
    pub drag: Option<(Point, Point)>,
    /// The page a Shift+click range starts from.
    pub anchor: Option<PageId>,
    /// The angle for Rotate by, degrees counterclockwise.
    pub angle: f64,
    /// The scale for Scale contents, percent.
    pub scale: f64,
    /// The size for Size pages, mm (0: as the current page).
    pub width: f64,
    pub height: f64,
}

impl Default for PageBatch {
    fn default() -> Self {
        PageBatch {
            pages: Vec::new(),
            picking: false,
            drag: None,
            anchor: None,
            angle: 15.0,
            scale: 100.0,
            width: 0.0,
            height: 0.0,
        }
    }
}

/// Whether `deg` is an odd number of quarter turns (the page turns from
/// upright to lying, or back).
pub fn quarter_turn(deg: f64) -> bool {
    let q = deg / 90.0;
    (q - q.round()).abs() < 1e-9 && (q.round() as i64).rem_euclid(2) == 1
}

/// What turning page `size` by `deg` does: the new page size (sides
/// swapped for an odd number of quarter turns) and the transform taking
/// the contents about the page's middle to the new page's middle.
pub fn turn(size: Size, deg: f64) -> (Size, Affine) {
    let new = if quarter_turn(deg) {
        Size::new(size.height, size.width)
    } else {
        size
    };
    let c = Point::new(size.width / 2.0, size.height / 2.0);
    let nc = Point::new(new.width / 2.0, new.height / 2.0);
    let t = Affine::translate(nc.to_vec2()) * Affine::rotate(deg.to_radians()) * Affine::translate(-c.to_vec2());
    (new, t)
}

impl App {
    /// The chosen pages that still exist, in page order.
    pub fn batch_pages(&self) -> Vec<PageId> {
        self.doc()
            .pages
            .iter()
            .map(|p| p.id)
            .filter(|id| self.page_batch.pages.contains(id))
            .collect()
    }

    pub fn page_is_chosen(&self, id: PageId) -> bool {
        self.page_batch.pages.contains(&id)
    }

    /// Choose page `id`, or take it from the chosen ones.
    pub fn toggle_page_choice(&mut self, id: PageId) {
        if let Some(i) = self.page_batch.pages.iter().position(|p| *p == id) {
            self.page_batch.pages.remove(i);
        } else {
            self.page_batch.pages.push(id);
        }
        self.page_batch.anchor = Some(id);
    }

    /// Choose every page from the last one chosen to `id`, in page order.
    pub fn choose_page_range(&mut self, id: PageId) {
        let ids: Vec<PageId> = self.doc().pages.iter().map(|p| p.id).collect();
        let to = ids.iter().position(|p| *p == id);
        let from = self
            .page_batch
            .anchor
            .and_then(|a| ids.iter().position(|p| *p == a))
            .or(to);
        if let (Some(a), Some(b)) = (from, to) {
            for p in &ids[a.min(b)..=a.max(b)] {
                if !self.page_batch.pages.contains(p) {
                    self.page_batch.pages.push(*p);
                }
            }
        }
    }

    /// Layout > Select All Pages.
    pub fn choose_all_pages(&mut self) {
        self.page_batch.pages = self.doc().pages.iter().map(|p| p.id).collect();
    }

    /// Layout > Select Pages: on, clicks and drags of the Multipage View
    /// choose pages (the view is turned on); off, they work as before.
    pub fn set_page_picking(&mut self, on: bool) {
        self.page_batch.picking = on;
        self.page_batch.drag = None;
        if on && !self.multipage {
            self.set_multipage(true);
        }
        if on {
            self.status = tr("pages.batch_picking");
        }
    }

    fn page_shapes_ids(&self, page: PageId) -> Vec<ShapeId> {
        self.doc()
            .page(page)
            .map(|p| p.layers.iter().flat_map(|l| l.shapes.iter().map(|s| s.id)).collect())
            .unwrap_or_default()
    }

    /// Turn the chosen pages by `deg` counterclockwise with what is on
    /// them; an odd number of quarter turns swaps each page's sides.
    /// One undo step.
    pub fn rotate_chosen_pages(&mut self, deg: f64) {
        if !deg.is_finite() || deg.abs() < 1e-9 {
            return;
        }
        let mut cmds = Vec::new();
        for page in self.batch_pages() {
            let Ok(p) = self.doc().page(page) else { continue };
            let (size, t) = turn(p.size, deg);
            if size != p.size {
                cmds.push(Command::ResizePage { page, size });
            }
            let shapes = self.page_shapes_ids(page);
            if !shapes.is_empty() {
                cmds.push(Command::TransformShapes { shapes, transform: t });
            }
        }
        self.run_page_batch("Rotate Pages", cmds);
    }

    /// Mirror what is on the chosen pages about each page's middle,
    /// left to right (`across`) or top to bottom. One undo step.
    pub fn flip_chosen_pages(&mut self, across: bool) {
        let mut cmds = Vec::new();
        for page in self.batch_pages() {
            let Ok(p) = self.doc().page(page) else { continue };
            let c = Point::new(p.size.width / 2.0, p.size.height / 2.0).to_vec2();
            let (sx, sy) = if across { (-1.0, 1.0) } else { (1.0, -1.0) };
            let t = Affine::translate(c) * Affine::scale_non_uniform(sx, sy) * Affine::translate(-c);
            let shapes = self.page_shapes_ids(page);
            if !shapes.is_empty() {
                cmds.push(Command::TransformShapes { shapes, transform: t });
            }
        }
        self.run_page_batch("Flip Pages", cmds);
    }

    /// Scale what is on the chosen pages by `pct` percent about each
    /// page's middle. One undo step.
    pub fn scale_chosen_pages(&mut self, pct: f64) {
        if !pct.is_finite() || pct <= 0.0 || (pct - 100.0).abs() < 1e-9 {
            return;
        }
        let k = pct / 100.0;
        let mut cmds = Vec::new();
        for page in self.batch_pages() {
            let Ok(p) = self.doc().page(page) else { continue };
            let c = Point::new(p.size.width / 2.0, p.size.height / 2.0).to_vec2();
            let t = Affine::translate(c) * Affine::scale(k) * Affine::translate(-c);
            let shapes = self.page_shapes_ids(page);
            if !shapes.is_empty() {
                cmds.push(Command::TransformShapes { shapes, transform: t });
            }
        }
        self.run_page_batch("Scale Pages", cmds);
    }

    /// Give the chosen pages one size, their contents kept in the middle.
    /// One undo step.
    pub fn size_chosen_pages(&mut self, size: Size) {
        if !(size.width.is_finite() && size.height.is_finite()) || size.width < 1.0 || size.height < 1.0 {
            self.status = tr("pages.batch_bad_size");
            return;
        }
        let pages = self.batch_pages();
        let cmds: Vec<Command> = pages
            .iter()
            .flat_map(|p| {
                let mut c = self.resize_page_cmds(*p, size);
                // A page of another shape whose middle stays put.
                if c.is_empty() && self.doc().page(*p).is_ok_and(|pg| pg.size != size) {
                    c.push(Command::ResizePage { page: *p, size });
                }
                c
            })
            .collect();
        self.run_page_batch("Size Pages", cmds);
    }

    /// Delete the chosen pages, never every page. One undo step.
    pub fn delete_chosen_pages(&mut self) {
        let pages = self.batch_pages();
        let all: Vec<PageId> = self.doc().pages.iter().map(|p| p.id).collect();
        if pages.is_empty() {
            return;
        }
        if pages.len() >= all.len() {
            self.status = tr("pages.batch_not_all");
            return;
        }
        let flow = self.flow_around_deleted_pages(&pages);
        let cmds: Vec<Command> = pages.iter().map(|&page| Command::DeletePage { page }).collect();
        if let Err(e) = self.engine.run_batch("Delete Pages", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.amend_flow("Delete Pages", flow);
        self.renumber_default_pages();
        if !self.doc().pages.iter().any(|p| p.id == self.page) {
            if let Some(p) = all.iter().find(|p| !pages.contains(p)) {
                self.page = *p;
            }
        }
        self.page_batch.pages.clear();
        self.selection.clear();
        self.selected_layers.clear();
        self.fit_pending = true;
        self.status = trf("pages.batch_deleted", &[("n", &pages.len().to_string())]);
    }

    fn run_page_batch(&mut self, label: &'static str, cmds: Vec<Command>) {
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
        } else {
            self.fit_pending |= cmds.iter().any(|c| matches!(c, Command::ResizePage { .. }));
        }
    }

    /// Clicks and drags of the Multipage View while Select Pages is on
    /// (#4739): a click chooses the page under it (Shift a range from the
    /// last one chosen, Ctrl one more or less), a drag every page its box
    /// touches (with Shift or Ctrl, added to the chosen ones); a click off
    /// every page clears the choice. True when the pointer was taken.
    pub fn page_pick_pointer(&mut self, response: &egui::Response, mods: egui::Modifiers) -> bool {
        if !self.page_batch.picking || !self.shows_other_pages() {
            return false;
        }
        // Esc ends choosing pages, and the canvas works as before (#6324).
        if self.page_batch.drag.is_none()
            && response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.set_page_picking(false);
            return false;
        }
        // Only the left button chooses pages: the middle button still
        // pans the view and the right one opens the menu (#6324).
        let other_button = response
            .ctx
            .input(|i| i.pointer.middle_down() || i.pointer.secondary_down())
            || response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
            || response.drag_stopped_by(egui::PointerButton::Middle)
            || response.drag_stopped_by(egui::PointerButton::Secondary)
            || response.clicked_by(egui::PointerButton::Middle)
            || response.clicked_by(egui::PointerButton::Secondary);
        if other_button && self.page_batch.drag.is_none() {
            return false;
        }
        let Some(pos) = response.interact_pointer_pos().or(response.hover_pos()) else {
            return false;
        };
        let p = self.view.to_page(pos);
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.page_batch.drag = Some((p, p));
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some((a, _)) = self.page_batch.drag {
                self.page_batch.drag = Some((a, p));
            }
        }
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some((a, b)) = self.page_batch.drag.take() {
                self.choose_pages_in(Rect::from_points(a, b), mods.shift || mods.command);
            }
        } else if response.clicked_by(egui::PointerButton::Primary) {
            self.page_click(p, mods);
        }
        true
    }

    /// A click at `p` (the current page's coordinates) while choosing
    /// pages.
    pub fn page_click(&mut self, p: Point, mods: egui::Modifiers) {
        let shown = self.shown_pages();
        match crate::multipage::page_at(&shown, p) {
            Some(id) if mods.shift => self.choose_page_range(id),
            Some(id) if mods.command => self.toggle_page_choice(id),
            Some(id) => {
                self.page_batch.pages = vec![id];
                self.page_batch.anchor = Some(id);
            }
            None if !(mods.shift || mods.command) => self.page_batch.pages.clear(),
            None => {}
        }
    }

    /// Choose every shown page that `r` touches, added to the chosen ones
    /// or in their place.
    pub fn choose_pages_in(&mut self, r: Rect, add: bool) {
        let hit: Vec<PageId> = self
            .shown_pages()
            .into_iter()
            .filter(|(_, pr)| r.x0 <= pr.x1 && r.x1 >= pr.x0 && r.y0 <= pr.y1 && r.y1 >= pr.y0)
            .map(|(id, _)| id)
            .collect();
        if !add {
            self.page_batch.pages.clear();
        }
        for id in hit {
            if !self.page_batch.pages.contains(&id) {
                self.page_batch.pages.push(id);
            }
        }
    }
}

/// The chosen pages outlined and tinted in the Multipage View, and the
/// box being dragged.
pub fn draw_page_picks(app: &App, painter: &egui::Painter) {
    if app.page_batch.pages.is_empty() && app.page_batch.drag.is_none() {
        return;
    }
    if !app.shows_other_pages() {
        return;
    }
    let view = &app.view;
    let color = crate::theme::Tokens::SELECTION;
    let screen = |r: Rect| {
        egui::Rect::from_two_pos(
            view.to_screen(Point::new(r.x0, r.y0)),
            view.to_screen(Point::new(r.x1, r.y1)),
        )
    };
    for (id, r) in app.shown_pages() {
        if app.page_is_chosen(id) {
            let s = screen(r);
            painter.rect_filled(s, 0.0, color.gamma_multiply(0.12));
            painter.rect_stroke(s.expand(3.0), 2.0, egui::Stroke::new(2.5, color), egui::StrokeKind::Outside);
        }
    }
    if let Some((a, b)) = app.page_batch.drag {
        let s = screen(Rect::from_points(a, b));
        painter.rect_filled(s, 0.0, color.gamma_multiply(0.08));
        painter.rect_stroke(s, 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
    }
}

/// The Selected pages part of the Pages panel: how many are chosen,
/// Select All and Clear, and the commands for them.
pub fn batch_section(app: &mut App, ui: &mut egui::Ui) {
    use crate::ui::btn_icons::IconUi;
    use crate::ui::tips::RichTip;
    let chosen = app.batch_pages();
    let n = chosen.len();
    egui::CollapsingHeader::new(egui::RichText::new(trf("pages.batch_title", &[("n", &n.to_string())])).strong())
        .id_salt("pages_batch")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut picking = app.page_batch.picking;
                if ui
                    .iselectable(picking, "menu.layout.select_pages")
                    .rich_tip(crate::ui::tips::keyed("menu.layout.select_pages"))
                    .clicked()
                {
                    picking = !picking;
                    app.set_page_picking(picking);
                }
                if ui
                    .ibutton("menu.layout.select_all_pages")
                    .rich_tip(crate::ui::tips::keyed("menu.layout.select_all_pages"))
                    .clicked()
                {
                    app.choose_all_pages();
                }
                if ui
                    .add_enabled(n > 0, crate::ui::btn_icons::Ib::new("pages.batch_clear"))
                    .rich_tip(crate::ui::tips::keyed("pages.batch_clear"))
                    .clicked()
                {
                    app.page_batch.pages.clear();
                }
            });
            if n == 0 {
                ui.weak(tr("pages.batch_none"));
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (key, deg) in [
                    ("pages.batch_rotate_left", 90.0),
                    ("pages.batch_rotate_right", -90.0),
                    ("pages.batch_rotate_half", 180.0),
                ] {
                    if ui.ibutton(key).rich_tip(crate::ui::tips::keyed(key)).clicked() {
                        app.rotate_chosen_pages(deg);
                    }
                }
                if ui
                    .ibutton("pages.batch_flip_h")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_flip_h"))
                    .clicked()
                {
                    app.flip_chosen_pages(true);
                }
                if ui
                    .ibutton("pages.batch_flip_v")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_flip_v"))
                    .clicked()
                {
                    app.flip_chosen_pages(false);
                }
                if ui
                    .ibutton("pages.batch_delete")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_delete"))
                    .clicked()
                {
                    app.delete_chosen_pages();
                }
            });
            egui::Grid::new("pages_batch_grid").num_columns(3).show(ui, |ui| {
                ui.label(tr("pages.batch_angle"));
                ui.add(
                    egui::DragValue::new(&mut app.page_batch.angle)
                        .range(-360.0..=360.0)
                        .suffix("°")
                        .speed(1.0),
                );
                if ui
                    .ibutton("pages.batch_rotate")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_rotate"))
                    .clicked()
                {
                    app.rotate_chosen_pages(app.page_batch.angle);
                }
                ui.end_row();
                ui.label(tr("pages.batch_scale"));
                ui.add(
                    egui::DragValue::new(&mut app.page_batch.scale)
                        .range(1.0..=1000.0)
                        .suffix(" %")
                        .speed(1.0),
                );
                if ui
                    .ibutton("pages.batch_scale_apply")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_scale_apply"))
                    .clicked()
                {
                    app.scale_chosen_pages(app.page_batch.scale);
                }
                ui.end_row();
                if app.page_batch.width <= 0.0 || app.page_batch.height <= 0.0 {
                    let s = app.page_size();
                    app.page_batch.width = s.width;
                    app.page_batch.height = s.height;
                }
                let units = app.units;
                ui.label(tr("pages.batch_size"));
                ui.horizontal(|ui| {
                    let mut w = units.from_mm(app.page_batch.width);
                    let mut h = units.from_mm(app.page_batch.height);
                    if ui.add(egui::DragValue::new(&mut w).range(0.1..=100000.0).speed(1.0)).changed() {
                        app.page_batch.width = units.to_mm(w);
                    }
                    ui.label("x");
                    if ui.add(egui::DragValue::new(&mut h).range(0.1..=100000.0).speed(1.0)).changed() {
                        app.page_batch.height = units.to_mm(h);
                    }
                    ui.label(units.short());
                });
                if ui
                    .ibutton("pages.batch_size_apply")
                    .rich_tip(crate::ui::tips::keyed("pages.batch_size_apply"))
                    .clicked()
                {
                    app.size_chosen_pages(Size::new(app.page_batch.width, app.page_batch.height));
                }
                ui.end_row();
            });
        })
        .header_response
        .rich_tip(tr("pages.batch_none"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_pages(n: usize) -> App {
        let mut app = App::headless();
        for _ in 1..n {
            app.run(Command::AddPage {
                name: None,
                size: Size::new(210.0, 297.0),
                layer: None,
            });
        }
        app
    }

    fn rect_on(app: &mut App, page: usize) -> ShapeId {
        app.goto_page(page);
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        id
    }

    #[test]
    fn quarter_turns_swap_the_page_sides() {
        assert!(quarter_turn(90.0) && quarter_turn(-90.0) && quarter_turn(270.0));
        assert!(!quarter_turn(180.0) && !quarter_turn(15.0) && !quarter_turn(0.0));
        let (s, t) = turn(Size::new(210.0, 297.0), 90.0);
        assert_eq!((s.width, s.height), (297.0, 210.0));
        // The page's middle goes to the new page's middle.
        let m = t * Point::new(105.0, 148.5);
        assert!((m.x - 148.5).abs() < 1e-9 && (m.y - 105.0).abs() < 1e-9);
    }

    /// Pages chosen by clicks, ranges and a drag in the Multipage View,
    /// then turned, flipped, scaled, sized and deleted together, one undo
    /// step each.
    #[test]
    fn chosen_pages_change_together() {
        let mut app = app_with_pages(4);
        let a = rect_on(&mut app, 1);
        let b = rect_on(&mut app, 2);
        app.goto_page(0);
        app.set_page_picking(true);
        assert!(app.multipage);
        let shown = app.shown_pages();
        let mid = |i: usize| shown[i].1.center();
        app.page_click(mid(1), egui::Modifiers::NONE);
        app.page_click(mid(2), egui::Modifiers::SHIFT);
        let ids: Vec<PageId> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(app.batch_pages(), vec![ids[1], ids[2]]);
        app.page_click(mid(2), egui::Modifiers::COMMAND);
        assert_eq!(app.batch_pages(), vec![ids[1]]);
        // A box over pages 3 and 4.
        let r = Rect::from_points(mid(2), mid(3));
        app.choose_pages_in(r, false);
        assert_eq!(app.batch_pages(), vec![ids[2], ids[3]]);
        app.choose_all_pages();
        assert_eq!(app.batch_pages().len(), 4);

        app.page_batch.pages = vec![ids[1], ids[2]];
        let before = app.doc().find_shape(a).unwrap().bounds();
        app.rotate_chosen_pages(90.0);
        let p2 = app.doc().page(ids[1]).unwrap().size;
        assert_eq!((p2.width, p2.height), (297.0, 210.0));
        assert_eq!(app.doc().page(ids[0]).unwrap().size.width, 210.0);
        let after = app.doc().find_shape(a).unwrap().bounds();
        assert!((after.width() - before.height()).abs() < 1e-6);
        app.undo();
        assert_eq!(app.doc().page(ids[2]).unwrap().size.width, 210.0);

        app.flip_chosen_pages(true);
        let f = app.doc().find_shape(b).unwrap().bounds();
        assert!((f.x1 - 200.0).abs() < 1e-6, "{f:?}");
        app.undo();
        app.scale_chosen_pages(200.0);
        let s = app.doc().find_shape(b).unwrap().bounds();
        assert!((s.width() - 100.0).abs() < 1e-6);
        app.undo();
        app.size_chosen_pages(Size::new(100.0, 100.0));
        assert_eq!(app.doc().page(ids[2]).unwrap().size.width, 100.0);
        app.undo();

        app.choose_all_pages();
        app.delete_chosen_pages();
        assert_eq!(app.doc().pages.len(), 4, "never every page");
        app.page_batch.pages = vec![ids[1], ids[2]];
        app.delete_chosen_pages();
        assert_eq!(app.doc().pages.len(), 2);
        app.undo();
        assert_eq!(app.doc().pages.len(), 4);
    }
}
