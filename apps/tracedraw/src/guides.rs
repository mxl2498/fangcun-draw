//! Guidelines on the active page: hit testing, selection, dragging (move,
//! rotate, drag off the drawing window to delete), locking and presets.
//! The guideline geometry and appearance live in the document
//! (`tracedraw_core::document::Guide`); every change is a command.

use crate::app::{App, Drag};
use tracedraw_core::{
    document::{Guide, GuideLine},
    geometry::{Affine, Point, Rect, Size, Vec2},
    Color, Command,
};

/// Screen distance (px) within which a click picks a guideline.
const PICK_PX: f64 = 4.0;
/// How near a guideline, in screen pixels, a click picks it.
pub(crate) const GUIDE_PICK_PX: f64 = PICK_PX;
/// Screen distance from the pivot to each rotation handle of a guideline
/// in rotate mode (second click on a selected guideline).
pub const ROTATE_HANDLE_PX: f64 = 70.0;
/// Screen radius within which a press grabs a rotation handle.
const HANDLE_PICK_PX: f64 = 7.0;

/// Which preset guidelines Document Setup > Guidelines > Presets adds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GuidePreset {
    /// Guidelines at a margin from each page edge.
    Margins {
        top: f64,
        bottom: f64,
        left: f64,
        right: f64,
    },
    /// Equal columns between the left and right page edges, with a gutter.
    Columns { count: u32, gutter: f64 },
    /// A grid of rows and columns over the page.
    Grid { rows: u32, columns: u32 },
}

impl GuidePreset {
    /// The guideline lines this preset adds to a page of `size`.
    pub fn lines(self, size: Size) -> Vec<GuideLine> {
        let mut out = Vec::new();
        match self {
            GuidePreset::Margins {
                top,
                bottom,
                left,
                right,
            } => {
                out.push(GuideLine::Horizontal {
                    y: size.height - top,
                });
                out.push(GuideLine::Horizontal { y: bottom });
                out.push(GuideLine::Vertical { x: left });
                out.push(GuideLine::Vertical {
                    x: size.width - right,
                });
            }
            GuidePreset::Columns { count, gutter } => {
                let n = count.clamp(1, 100) as f64;
                let gutter = gutter.max(0.0);
                let col = ((size.width - gutter * (n - 1.0)) / n).max(0.0);
                let mut x = 0.0;
                for i in 0..count.clamp(1, 100) {
                    if i > 0 {
                        out.push(GuideLine::Vertical { x });
                    }
                    x += col;
                    if i + 1 < count.clamp(1, 100) {
                        out.push(GuideLine::Vertical { x });
                        x += gutter;
                    }
                }
                out.dedup();
            }
            GuidePreset::Grid { rows, columns } => {
                let (r, c) = (rows.clamp(1, 200), columns.clamp(1, 200));
                for i in 0..=c {
                    out.push(GuideLine::Vertical {
                        x: size.width * i as f64 / c as f64,
                    });
                }
                for i in 0..=r {
                    out.push(GuideLine::Horizontal {
                        y: size.height * i as f64 / r as f64,
                    });
                }
            }
        }
        out
    }
}

/// The guidelines of a modular grid over `area` (page space, y up):
/// `rows` by `columns` equal fields with `row_gutter` between one row and
/// the next and `column_gutter` between one column and the next, a line
/// on every field edge (one line where a gutter is zero). The fields
/// share what the gutters leave of the area.
pub fn modular_grid_lines(
    area: tracedraw_core::geometry::Rect,
    rows: u32,
    columns: u32,
    row_gutter: f64,
    column_gutter: f64,
) -> Vec<GuideLine> {
    fn edges(from: f64, to: f64, n: u32, gutter: f64) -> Vec<f64> {
        let n = n.clamp(1, 200);
        let span = (to - from).max(0.0);
        let gutter = if gutter.is_finite() {
            gutter.clamp(0.0, span / n.max(1) as f64)
        } else {
            0.0
        };
        let field = ((span - gutter * (n - 1) as f64) / n as f64).max(0.0);
        let mut out = vec![from];
        let mut at = from;
        for i in 0..n {
            at += field;
            out.push(at);
            if i + 1 < n && gutter > 0.0 {
                at += gutter;
                out.push(at);
            }
        }
        out.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        out
    }
    let mut out = Vec::new();
    for x in edges(area.x0, area.x1, columns, column_gutter) {
        out.push(GuideLine::Vertical { x });
    }
    // Rows count from the top of the area down.
    for y in edges(area.y0, area.y1, rows, row_gutter) {
        out.push(GuideLine::Horizontal {
            y: area.y1 - (y - area.y0),
        });
    }
    out
}

impl GuidePreset {
    /// The lines of a Margins preset with the page edge each keeps its
    /// distance from (#4268), in the order [`GuidePreset::lines`] gives
    /// them; `None` for the other presets.
    pub fn anchors(self) -> Option<[tracedraw_core::document::GuideAnchor; 4]> {
        use tracedraw_core::document::{GuideAnchor, GuideEdge};
        let GuidePreset::Margins {
            top,
            bottom,
            left,
            right,
        } = self
        else {
            return None;
        };
        let a = |edge, distance| GuideAnchor { edge, distance };
        Some([
            a(GuideEdge::Top, top),
            a(GuideEdge::Bottom, bottom),
            a(GuideEdge::Left, left),
            a(GuideEdge::Right, right),
        ])
    }
}

/// Where a Guides row's Move To sends its guidelines (#3578): to the
/// guidelines every page shows, or to the own guidelines of the odd or
/// the even pages (counted from 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidesTarget {
    AllPages,
    OddPages,
    EvenPages,
}

impl App {
    /// Name the guideline `index` of those being edited (#3574); an empty
    /// name takes the name away.
    pub fn rename_guide(&mut self, index: usize, name: &str) {
        let Some(g) = self.page_guides().get(index).cloned() else {
            return;
        };
        let name = name.trim();
        let name = (!name.is_empty()).then(|| name.to_string());
        if g.name == name {
            return;
        }
        self.replace_guide(index, Guide { name, ..g }, "Rename Guideline");
    }

    /// Move all the guidelines being edited to `target` (#3578), in one
    /// undo step: the page's own to the guidelines of all pages, or the
    /// page's or all pages' to the own guidelines of every odd or even
    /// page. A page among the targets keeps its own; the guidelines of
    /// all pages moved to them are no longer on the others.
    pub fn move_guides_to(&mut self, target: GuidesTarget) {
        let moved = self.page_guides();
        if moved.is_empty() || (self.edit_master_guides && target == GuidesTarget::AllPages) {
            return;
        }
        let doc = self.doc();
        let from_page = (!self.edit_master_guides).then_some(self.page);
        let mut cmds = Vec::new();
        match target {
            GuidesTarget::AllPages => {
                let mut all = doc.master_guides.clone();
                all.extend(moved.iter().cloned());
                cmds.push(Command::SetMasterGuides { guides: all });
                if let Some(page) = from_page {
                    cmds.push(Command::SetGuides {
                        page,
                        guides: Vec::new(),
                    });
                }
            }
            GuidesTarget::OddPages | GuidesTarget::EvenPages => {
                let odd = target == GuidesTarget::OddPages;
                let mut source_is_target = false;
                let mut reached = 0;
                for (k, p) in doc.pages.iter().enumerate() {
                    if (k % 2 == 0) != odd {
                        continue;
                    }
                    if Some(p.id) == from_page {
                        source_is_target = true;
                        continue;
                    }
                    reached += 1;
                    let mut own = p.guides.clone();
                    own.extend(moved.iter().cloned());
                    cmds.push(Command::SetGuides {
                        page: p.id,
                        guides: own,
                    });
                }
                // No page to take them (Even Pages in a one-page
                // drawing): nothing moves, nothing is lost.
                if reached == 0 {
                    return;
                }
                match from_page {
                    None => cmds.push(Command::SetMasterGuides { guides: Vec::new() }),
                    Some(page) if !source_is_target => cmds.push(Command::SetGuides {
                        page,
                        guides: Vec::new(),
                    }),
                    Some(_) => {}
                }
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Move Guidelines", &cmds) {
            self.status = format!("Move Guidelines: {e}");
            return;
        }
        self.selected_guides.clear();
        self.guide_rotate = None;
    }

    /// The guidelines being edited: the active page's own, or the master
    /// page's (every page shows them, #1928) while those are chosen.
    pub fn page_guides(&self) -> Vec<Guide> {
        if self.edit_master_guides {
            return self.doc().master_guides.clone();
        }
        self.doc()
            .page(self.page)
            .map(|p| p.guides.clone())
            .unwrap_or_default()
    }

    /// The guidelines not being edited that the active page shows: the
    /// master page's while the page's own are edited, and the other way
    /// round. They are drawn and snapped to, not picked.
    pub fn other_guides_on_page(&self) -> Vec<Guide> {
        if self.edit_master_guides {
            self.doc()
                .page(self.page)
                .map(|p| p.guides.clone())
                .unwrap_or_default()
        } else {
            self.doc().master_guides.clone()
        }
    }

    /// Whether the guidelines being edited are shown: guidelines on, and
    /// their own eye in the Objects docker open (#1775).
    pub fn edited_guides_shown(&self) -> bool {
        self.show_guides
            && self
                .doc()
                .guides_shown((!self.edit_master_guides).then_some(self.page))
    }

    /// Whether the other set of guidelines on the page (see
    /// [`App::other_guides_on_page`]) is shown.
    pub fn other_guides_shown(&self) -> bool {
        self.show_guides
            && self
                .doc()
                .guides_shown(self.edit_master_guides.then_some(self.page))
    }

    /// Show or hide one set of guidelines by its eye: the master page's
    /// (`page` `None`) or a page's own (#1775). One undo step. Showing a
    /// set turns guidelines on when they were off.
    pub fn set_guides_shown(&mut self, page: Option<tracedraw_core::PageId>, shown: bool) {
        if self.doc().guides_shown(page) != shown {
            self.run(tracedraw_core::Command::SetGuidesShown { page, shown });
        }
        if shown {
            self.show_guides = true;
        } else if page.is_none() == self.edit_master_guides {
            self.selected_guides.clear();
        }
    }

    /// Choose which guidelines are edited: the master page's (every page
    /// shows them) or the active page's own (#1928). The selection of
    /// guidelines is dropped.
    pub fn choose_master_guides(&mut self, master: bool) {
        if self.edit_master_guides != master {
            self.selected_guides.clear();
            self.guide_rotate = None;
        }
        self.edit_master_guides = master;
    }

    /// The topmost guideline under `p` (page coordinates), when guidelines
    /// are shown.
    pub fn guide_at(&self, p: Point) -> Option<usize> {
        if !self.edited_guides_shown() {
            return None;
        }
        let tol = PICK_PX / self.view.zoom.max(1e-6) as f64;
        self.page_guides()
            .iter()
            .rposition(|g| !g.hidden && g.distance(p).abs() <= tol)
    }

    /// The guideline under `p` to pick: one of the guidelines being edited,
    /// else one of the other set (the master page's while the page's own
    /// are edited, and the other way round), which then becomes the set
    /// being edited, so a guideline a file brought on the master page
    /// answers a click at once (#2029).
    pub fn pick_guide_at(&mut self, p: Point) -> Option<usize> {
        if let Some(i) = self.guide_at(p) {
            return Some(i);
        }
        if !self.other_guides_shown() {
            return None;
        }
        let tol = PICK_PX / self.view.zoom.max(1e-6) as f64;
        let i = self
            .other_guides_on_page()
            .iter()
            .rposition(|g| !g.hidden && g.distance(p).abs() <= tol)?;
        self.choose_master_guides(!self.edit_master_guides);
        Some(i)
    }

    /// The outlines, in page space, of the objects on the guides layers
    /// shown on the current page (#5810): drawn as guidelines and snapped
    /// to with them. None while guidelines are hidden.
    pub fn guide_object_paths(&self) -> Vec<tracedraw_core::geometry::BezPath> {
        if !self.show_guides || self.symbol_edit_index().is_some() {
            return Vec::new();
        }
        self.page_layers()
            .into_iter()
            .filter(|l| l.guides && l.visible)
            .flat_map(|l| &l.shapes)
            .filter(|s| s.visible)
            .map(|s| s.page_path())
            .collect()
    }

    /// Put the objects `ids` on the guides layer of `page` (the master
    /// page's, shown on every page, with `None`), made when there is
    /// none (#5810): they then behave as guidelines. One undo step.
    pub fn move_to_guides_layer(&mut self, ids: &[tracedraw_core::ShapeId], page: Option<tracedraw_core::PageId>) {
        if ids.is_empty() {
            return;
        }
        let find = |app: &App| {
            let doc = app.doc();
            match page {
                Some(p) => doc.page(p).ok().and_then(|p| p.layers.iter().find(|l| l.guides)).map(|l| l.id),
                None => doc.master.iter().find(|l| l.guides).map(|l| l.id),
            }
        };
        let mark = self.engine.begin_group();
        if find(self).is_none() {
            self.run(tracedraw_core::Command::AddGuidesLayer {
                page,
                name: crate::i18n::tr("docker.guides"),
            });
        }
        if let Some(layer) = find(self) {
            crate::ui::objects_docker::move_to_layer(self, ids, layer);
        }
        self.engine.end_group(mark, "Move to Guides Layer");
        self.raster.borrow_mut().invalidate();
    }

    /// The colour a guideline is drawn with: its own, or the document's
    /// default guideline colour.
    pub fn guide_color(&self, g: &Guide) -> Color {
        g.color.unwrap_or(self.doc().metadata.guides.color)
    }

    /// A value typed in the Guidelines panel's fields: the one selected
    /// guideline moves to `line` (#311), and the panel remembers where it
    /// was, for Add (#3068).
    pub fn move_guide_from_form(&mut self, line: GuideLine) -> bool {
        if let [i] = self.selected_guides.as_slice() {
            let i = *i;
            if self.guide_form_from.as_ref().is_none_or(|(at, _)| *at != i) {
                self.guide_form_from = self.page_guides().get(i).cloned().map(|g| (i, g));
            }
        }
        self.set_selected_guide_line(line)
    }

    /// The Guidelines panel's Add: a new guideline at `line`, selected.
    /// A selected guideline the typed values moved goes back where it was,
    /// so Add leaves it in place and only adds the new one (#3068); Modify
    /// is how it moves for good.
    pub fn add_guide_from_form(&mut self, line: GuideLine) {
        if let (Some((i, was)), [sel]) = (self.guide_form_from.clone(), self.selected_guides.as_slice()) {
            if i == *sel && self.page_guides().get(i).is_some_and(|g| g.line == line) {
                self.replace_guide(i, was, "Move Guideline");
            }
        }
        self.guide_form_from = None;
        self.add_guide(Guide::from(line));
        self.selected_guides = vec![self.page_guides().len().saturating_sub(1)];
        self.guide_form_for = self.selected_guides.first().copied();
    }

    pub fn add_guide(&mut self, guide: Guide) {
        if self.edit_master_guides {
            let mut guides = self.doc().master_guides.clone();
            guides.push(guide);
            let _ = self
                .engine
                .run_with_label(&Command::SetMasterGuides { guides }, "Add Guideline");
            return;
        }
        let page = self.page;
        self.run(Command::AddGuide { page, guide });
    }

    /// Replace the page's guidelines (or the master page's, while those
    /// are edited) in one undoable step.
    pub fn set_guides(&mut self, guides: Vec<Guide>, label: &'static str) {
        let page = self.page;
        let n = guides.len();
        let cmd = if self.edit_master_guides {
            Command::SetMasterGuides { guides }
        } else {
            Command::SetGuides { page, guides }
        };
        if let Err(e) = self.engine.run_with_label(&cmd, label) {
            self.status = format!("{label}: {e}");
        }
        self.selected_guides.retain(|i| *i < n);
        if self.guide_rotate.is_some_and(|i| i >= n) {
            self.guide_rotate = None;
        }
    }

    /// Change one guideline (position, angle, colour, style or lock).
    pub fn replace_guide(&mut self, index: usize, guide: Guide, label: &'static str) {
        if self.edit_master_guides {
            let mut guides = self.doc().master_guides.clone();
            if let Some(g) = guides.get_mut(index) {
                *g = guide;
                let _ = self
                    .engine
                    .run_with_label(&Command::SetMasterGuides { guides }, label);
            }
            return;
        }
        let page = self.page;
        if let Err(e) = self
            .engine
            .run_with_label(&Command::MoveGuide { page, index, guide }, label)
        {
            self.status = format!("{label}: {e}");
        }
    }

    /// The line the one selected guideline takes (a value typed in the
    /// Guidelines panel's fields or on the property bar). False when no
    /// guideline or several are selected, or it is locked (the status
    /// bar says so).
    pub fn set_selected_guide_line(&mut self, line: GuideLine) -> bool {
        let [i] = self.selected_guides.as_slice() else {
            return false;
        };
        let i = *i;
        let Some(g) = self.page_guides().get(i).cloned() else {
            return false;
        };
        if g.locked {
            self.status = crate::i18n::tr("status.guideline_locked");
            return false;
        }
        if g.line == line {
            return true;
        }
        self.replace_guide(i, g.with_line(line), "Move Guideline");
        true
    }

    /// The Guidelines panel for guideline `index`, as a double click on
    /// it or Properties in its menu asks: the guideline selected (alone),
    /// the panel shown with its values in the fields.
    pub fn open_guide_properties(&mut self, index: usize) {
        let Some(g) = self.page_guides().get(index).cloned() else {
            return;
        };
        if !self.selection.is_empty() {
            self.select(Vec::new());
        }
        self.selected_guides = vec![index];
        self.guide_rotate = None;
        self.show_dockers = true;
        self.docker_tab = crate::app::DockerTab::Guidelines;
        self.guide_form_for = Some(index);
        self.guide_form_from = None;
        let mut form = self.guide_form;
        form.load(self, &g.line);
        self.guide_form = form;
        // Its position is ready to be typed over (#2883).
        self.guide_focus_field = true;
    }

    /// The Guidelines panel's fields follow the one selected guideline:
    /// when another one becomes the selection, its values load.
    pub fn sync_guide_form(&mut self) {
        let single = match self.selected_guides.as_slice() {
            [i] => Some(*i),
            _ => None,
        };
        if single == self.guide_form_for {
            return;
        }
        self.guide_form_for = single;
        self.guide_form_from = None;
        if let Some(g) = single.and_then(|i| self.page_guides().get(i).cloned()) {
            let mut form = self.guide_form;
            form.load(self, &g.line);
            self.guide_form = form;
        }
    }

    pub fn delete_guide(&mut self, index: usize) {
        if self.edit_master_guides {
            let mut guides = self.doc().master_guides.clone();
            if index < guides.len() {
                guides.remove(index);
                let _ = self
                    .engine
                    .run_with_label(&Command::SetMasterGuides { guides }, "Delete Guideline");
            }
        } else {
            let page = self.page;
            self.run(Command::DeleteGuide { page, index });
        }
        self.selected_guides.clear();
        self.guide_rotate = None;
    }

    /// Delete the selected guidelines that are not locked. Returns false
    /// when nothing was deleted.
    pub fn delete_selected_guides(&mut self) -> bool {
        let guides = self.page_guides();
        let keep: Vec<Guide> = guides
            .iter()
            .enumerate()
            .filter(|(i, g)| g.locked || !self.selected_guides.contains(i))
            .map(|(_, g)| g.clone())
            .collect();
        if keep.len() == guides.len() {
            return false;
        }
        self.selected_guides.clear();
        self.guide_rotate = None;
        self.set_guides(keep, "Delete Guideline");
        true
    }

    /// The Guidelines panel's Delete: the selected guidelines go, and the
    /// next one listed (of `kind`, the type the panel shows) becomes the
    /// selection with its value ready to be typed over, so a second click
    /// on Delete takes it too (#4420). The one before when the last went.
    pub fn delete_selected_guides_then_next(
        &mut self,
        kind: crate::ui::layout_options::GuideKind,
    ) -> bool {
        use crate::ui::layout_options::GuideKind;
        let before = self.page_guides();
        let gone: Vec<usize> = (0..before.len())
            .filter(|i| self.selected_guides.contains(i) && !before[*i].locked)
            .collect();
        let Some(&first) = gone.first() else {
            return false;
        };
        if !self.delete_selected_guides() {
            return false;
        }
        // The indices that stay, in the new numbering.
        let listed: Vec<usize> = (0..before.len())
            .filter(|i| !gone.contains(i) && GuideKind::of(&before[*i].line) == kind)
            .collect();
        let new_index = |old: usize| old - gone.iter().filter(|g| **g < old).count();
        let next = listed
            .iter()
            .find(|i| **i > first)
            .or_else(|| listed.iter().rev().find(|i| **i < first))
            .map(|i| new_index(*i));
        if let Some(i) = next {
            self.open_guide_properties(i);
        }
        true
    }

    /// Move guidelines from one set to another (#3599): from the master
    /// page's (`from` `None`) or a page's own to the master page's (`to`
    /// `None`) or a page's own, at the same places, in one undo step.
    /// Locked ones stay. The guidelines moved become the ones edited, on
    /// `to`'s page, selected. Returns how many moved.
    pub fn move_guides_between(
        &mut self,
        from: Option<tracedraw_core::PageId>,
        indices: &[usize],
        to: Option<tracedraw_core::PageId>,
    ) -> usize {
        use tracedraw_core::Command;
        if from == to {
            return 0;
        }
        let set = |app: &App, page: Option<tracedraw_core::PageId>| match page {
            None => Some(app.doc().master_guides.clone()),
            Some(p) => app.doc().page(p).ok().map(|pg| pg.guides.clone()),
        };
        let (Some(source), Some(mut target)) = (set(self, from), set(self, to)) else {
            return 0;
        };
        let (moved, keep): (Vec<(usize, Guide)>, Vec<(usize, Guide)>) = source
            .into_iter()
            .enumerate()
            .partition(|(i, g)| indices.contains(i) && !g.locked);
        if moved.is_empty() {
            return 0;
        }
        let n = target.len();
        target.extend(moved.iter().map(|(_, g)| g.clone()));
        let keep: Vec<Guide> = keep.into_iter().map(|(_, g)| g).collect();
        let command = |page: Option<tracedraw_core::PageId>, guides: Vec<Guide>| match page {
            None => Command::SetMasterGuides { guides },
            Some(page) => Command::SetGuides { page, guides },
        };
        let cmds = [command(from, keep), command(to, target)];
        if let Err(e) = self.engine.run_batch("Move Guidelines", &cmds) {
            self.status = e.to_string();
            return 0;
        }
        if let Some(i) = to.and_then(|p| self.doc().pages.iter().position(|pg| pg.id == p)) {
            if self.doc().pages[i].id != self.page {
                self.goto_page(i);
            }
        }
        self.select(Vec::new());
        self.edit_master_guides = to.is_none();
        self.selected_guides = (n..n + moved.len()).collect();
        self.guide_rotate = None;
        moved.len()
    }

    /// Edit > Copy (and Cut) with guidelines selected and no objects: the
    /// guidelines go on the clipboard, to be pasted where they are (#376).
    /// False when no guideline is selected.
    pub fn copy_selected_guides(&mut self) -> bool {
        let guides = self.page_guides();
        let copied: Vec<Guide> = self
            .selected_guides
            .iter()
            .filter_map(|i| guides.get(*i))
            .map(|g| Guide {
                locked: false,
                ..g.clone()
            })
            .collect();
        if copied.is_empty() {
            return false;
        }
        let n = copied.len();
        self.clipboard = Some(crate::app::Clipboard {
            shapes: Vec::new(),
            styles: Vec::new(),
            symbols: Vec::new(),
            system: Default::default(),
            guides: copied,
            page_center: None,
            from: None,
        });
        self.mark_system_clipboard(None);
        self.status = crate::i18n::trf("status.guides_copied", &[("n", &n.to_string())]);
        true
    }

    /// Edit > Paste of copied guidelines: copies at the same places on the
    /// current page, selected, in one undo step (#376).
    pub fn paste_guides(&mut self, copied: &[Guide]) {
        let mut guides = self.page_guides();
        let n = guides.len();
        guides.extend_from_slice(copied);
        self.select(Vec::new());
        self.set_guides(guides, "Paste Guidelines");
        self.selected_guides = (n..n + copied.len()).collect();
        self.guide_rotate = None;
    }

    /// The box the Transformations docker works on for the selected
    /// guidelines: round the points that place them (a vertical one at the
    /// page's middle height, a horizontal one at its middle width, an
    /// angled one at its point). `None` with none selected.
    pub fn selected_guides_bounds(&self) -> Option<Rect> {
        let guides = self.page_guides();
        let mid = self.page_rect().center();
        self.selected_guides
            .iter()
            .filter_map(|i| guides.get(*i))
            .map(|g| {
                let p = line_point(g.line, mid);
                Rect::from_points(p, p)
            })
            .reduce(|a, b| a.union(b))
    }

    /// The centre of rotation of the guideline in rotate mode, moved on
    /// the canvas or where it was clicked, while guidelines and no objects
    /// are selected: the Transformations docker's Rotate page turns the
    /// selected guidelines about it with Relative centre on, as it turns
    /// objects about their moved centre (#2335). A guideline out of rotate
    /// mode, selected alone again, keeps the centre it was last given.
    pub fn guide_rotation_center(&self) -> Option<Point> {
        if !self.selection.is_empty() || self.selected_guides.is_empty() {
            return None;
        }
        let p = match self.guide_rotate {
            Some(index) => {
                let unlocked = self.page_guides().get(index).is_some_and(|g| !g.locked);
                unlocked.then_some(self.guide_pivot)?
            }
            None => match self.selected_guides.as_slice() {
                [index] => self.remembered_guide_pivot(*index)?,
                _ => return None,
            },
        };
        (p.x.is_finite() && p.y.is_finite()).then_some(p)
    }

    /// The rotation centre guideline `index` was last given, while it is
    /// where it was then and not locked (#2335).
    pub fn remembered_guide_pivot(&self, index: usize) -> Option<Point> {
        let g = self
            .page_guides()
            .get(index)
            .cloned()
            .filter(|g| !g.locked)?;
        self.guide_pivots
            .iter()
            .rev()
            .find(|(line, _)| *line == g.line)
            .map(|(_, p)| *p)
    }

    /// Remember the rotation centre of the guideline in rotate mode, for
    /// when it is selected again (#2335).
    fn remember_guide_pivot(&mut self) {
        let Some(index) = self.guide_rotate else {
            return;
        };
        let Some(line) = self.page_guides().get(index).map(|g| g.line) else {
            return;
        };
        let p = self.guide_pivot;
        self.guide_pivots.retain(|(l, _)| *l != line);
        self.guide_pivots.push((line, p));
        // A long session keeps only the latest ones.
        if self.guide_pivots.len() > 256 {
            self.guide_pivots.remove(0);
        }
    }

    /// The Transformations docker on guidelines (no objects selected): the
    /// selected ones moved, turned, scaled or skewed by `t` (page space),
    /// or with `copies` that many copies, each the one before transformed
    /// again, the last ones selected. Locked guidelines stay. One undo
    /// step named `label`; false when nothing changed (#376), as for a
    /// horizontal guideline moved sideways (no undo step then).
    pub fn transform_selected_guides(
        &mut self,
        t: Affine,
        copies: u32,
        label: &'static str,
    ) -> bool {
        let mut guides = self.page_guides();
        let mid = self.page_rect().center();
        let picked: Vec<usize> = self
            .selected_guides
            .iter()
            .copied()
            .filter(|i| guides.get(*i).is_some_and(|g| copies > 0 || !g.locked))
            .collect();
        if picked.is_empty() {
            return false;
        }
        if copies == 0 {
            let before = guides.clone();
            for &i in &picked {
                guides[i].line = transformed_line(guides[i].line, t, mid);
            }
            if guides == before {
                return false;
            }
            self.set_guides(guides, label);
            return true;
        }
        let mut last: Vec<Guide> = picked.iter().map(|i| guides[*i].clone()).collect();
        for _ in 0..copies {
            last = last
                .iter()
                .map(|g| Guide {
                    locked: false,
                    line: transformed_line(g.line, t, mid),
                    ..g.clone()
                })
                .collect();
            guides.extend_from_slice(&last);
        }
        let k = last.len();
        let total = guides.len();
        self.set_guides(guides, label);
        self.selected_guides = (total - k..total).collect();
        true
    }

    /// Put the selected guidelines that are not locked on the middle of
    /// the page, as the align keys do for objects (#5594): `CenterV` moves
    /// them across to the page's vertical middle line (the `x` of a
    /// vertical or slanted one), `CenterH` along to its horizontal middle
    /// line (the `y` of a horizontal or slanted one), `CenterPage` both.
    /// A guideline already there, and the other sides, stay. One undo step
    /// "Centre Guidelines"; false when none moved.
    pub fn center_selected_guides(&mut self, how: crate::ops::Align) -> bool {
        use crate::ops::Align;
        let (to_x, to_y) = match how {
            Align::CenterV => (true, false),
            Align::CenterH => (false, true),
            Align::CenterPage => (true, true),
            _ => return false,
        };
        let mid = self.page_rect().center();
        let mut guides = self.page_guides();
        let before = guides.clone();
        for &i in &self.selected_guides {
            let Some(g) = guides.get_mut(i).filter(|g| !g.locked) else {
                continue;
            };
            g.line = match g.line {
                GuideLine::Horizontal { y } => GuideLine::Horizontal {
                    y: if to_y { mid.y } else { y },
                },
                GuideLine::Vertical { x } => GuideLine::Vertical {
                    x: if to_x { mid.x } else { x },
                },
                GuideLine::Angled { x, y, angle } => GuideLine::Angled {
                    x: if to_x { mid.x } else { x },
                    y: if to_y { mid.y } else { y },
                    angle,
                },
            };
        }
        if guides == before {
            if self.selected_guides.iter().any(|&i| before.get(i).is_some_and(|g| g.locked)) {
                self.status = crate::i18n::tr("status.guideline_locked");
            }
            return false;
        }
        self.set_guides(guides, "Centre Guidelines");
        true
    }

    /// Edit > Select All > Guidelines: every guideline of the page.
    pub fn select_all_guides(&mut self) {
        self.select(Vec::new());
        self.selected_guides = (0..self.page_guides().len()).collect();
        self.guide_rotate = None;
    }

    /// Show or hide one guideline of the set being edited by its own eye
    /// (#1775): one undo step; a hidden one leaves the selection.
    pub fn set_guide_hidden(&mut self, index: usize, hidden: bool) {
        let mut guides = self.page_guides();
        let Some(g) = guides.get_mut(index) else {
            return;
        };
        if g.hidden == hidden {
            return;
        }
        g.hidden = hidden;
        if hidden {
            self.selected_guides.retain(|i| *i != index);
            if self.guide_rotate == Some(index) {
                self.guide_rotate = None;
            }
        }
        self.set_guides(
            guides,
            if hidden {
                "Hide Guideline"
            } else {
                "Show Guideline"
            },
        );
    }

    /// Lock or unlock the given guidelines.
    pub fn set_guides_locked(&mut self, indices: &[usize], locked: bool) {
        let mut guides = self.page_guides();
        let mut changed = false;
        for &i in indices {
            if let Some(g) = guides.get_mut(i) {
                changed |= g.locked != locked;
                g.locked = locked;
            }
        }
        if locked && self.guide_rotate.is_some_and(|i| indices.contains(&i)) {
            self.guide_rotate = None;
        }
        if changed {
            self.set_guides(
                guides,
                if locked {
                    "Lock Guideline"
                } else {
                    "Unlock Guideline"
                },
            );
        }
    }

    /// Pick tool press: select the guideline under `p` (Shift adds to the
    /// selection) and start moving it unless it is locked. A press on a
    /// rotation handle of the guideline in rotate mode starts rotating.
    /// Returns true when the press was taken.
    pub fn press_guide(&mut self, p: Point, extend: bool) -> bool {
        if self.guide_pivot_at(p) {
            self.drag = Drag::GuidePivot;
            return true;
        }
        if let Some((index, pivot)) = self.rotate_handle_at(p) {
            if let Some(g) = self.page_guides().get(index).cloned() {
                let v = p - pivot;
                self.drag = Drag::RotateGuide {
                    index,
                    pivot,
                    guide: g.clone(),
                    start: g,
                    grab: v.y.atan2(v.x).to_degrees(),
                };
                return true;
            }
        }
        let Some(index) = self.pick_guide_at(p) else {
            return false;
        };
        let Some(g) = self.page_guides().get(index).cloned() else {
            return false;
        };
        if extend {
            if !self.selected_guides.contains(&index) {
                self.selected_guides.push(index);
            }
        } else if !self.selected_guides.contains(&index) {
            self.selected_guides = vec![index];
        }
        if !self.selection.is_empty() {
            self.select(Vec::new());
        }
        self.drag = if g.locked {
            Drag::None
        } else {
            self.guide_rotate = None;
            Drag::MoveGuide {
                index,
                press: p,
                start: g.clone(),
                guide: g,
                delta: Vec2::ZERO,
            }
        };
        true
    }

    /// Pick tool click (press and release without moving) on a guideline:
    /// selects it; a click on the only selected guideline toggles its
    /// rotation handles, unless it is locked (#1385).
    pub fn click_guide(&mut self, p: Point, extend: bool) -> bool {
        // A click on the rotation centre keeps the handles where they
        // are, also with the centre moved off the guideline (#1850).
        if !extend && self.guide_pivot_at(p) {
            return true;
        }
        let Some(index) = self.pick_guide_at(p) else {
            return false;
        };
        if !self.selection.is_empty() {
            self.select(Vec::new());
        }
        if extend {
            if let Some(i) = self.selected_guides.iter().position(|g| *g == index) {
                self.selected_guides.remove(i);
            } else {
                self.selected_guides.push(index);
            }
            self.guide_rotate = None;
            return true;
        }
        if self.selected_guides == [index] {
            let locked = self.page_guides().get(index).is_some_and(|g| g.locked);
            self.guide_rotate = match self.guide_rotate {
                _ if locked => None,
                Some(i) if i == index => None,
                _ => Some(index),
            };
            if self.guide_rotate.is_some() {
                if let Some(c) = self.remembered_guide_pivot(index) {
                    // The centre it was given before (#2335).
                    self.guide_pivot = c;
                } else if let Some(g) = self.page_guides().get(index).filter(|g| !g.locked) {
                    // The pivot is where the guideline was clicked.
                    let (o, d) = g.line.point_and_direction();
                    let t = (p - o).dot(d);
                    self.guide_pivot = o + d * t;
                    self.remember_guide_pivot();
                }
            }
        } else {
            self.selected_guides = vec![index];
            self.guide_rotate = None;
        }
        true
    }

    /// Duplicate the selected guidelines (Edit > Duplicate, Ctrl+D, with
    /// guidelines and no objects selected), moved by the duplicate offset;
    /// the copies become the selection. False when no guideline is
    /// selected.
    pub fn duplicate_selected_guides(&mut self) -> bool {
        if self.selected_guides.is_empty() {
            return false;
        }
        let mut guides = self.page_guides();
        let n = guides.len();
        let d = self.duplicate_offset;
        let mid = self.page_rect().center();
        // The copies of the last Duplicate still selected: each new copy
        // takes the step from its original to it (the offset, or the
        // move and turn done to the copy since), as objects do (#1494).
        let last = self.last_guide_duplicate.take();
        let picked: Vec<(GuideLine, Guide)> = self
            .selected_guides
            .iter()
            .filter_map(|i| guides.get(*i).map(|g| (*i, g.clone())))
            .map(|(i, g)| {
                let from = last
                    .as_ref()
                    .and_then(|l| l.pairs.iter().find(|(_, c)| *c == i))
                    .map(|(o, _)| *o);
                let line = match from {
                    Some(o) => transformed_line(g.line, guide_step(o, g.line, mid), mid),
                    None => moved_line(g.line, d),
                };
                (
                    g.line,
                    Guide {
                        locked: false,
                        ..g.with_line(line)
                    },
                )
            })
            .collect();
        if picked.is_empty() {
            return false;
        }
        let k = picked.len();
        let originals: Vec<GuideLine> = picked.iter().map(|(o, _)| *o).collect();
        guides.extend(picked.into_iter().map(|(_, c)| c));
        self.set_guides(guides, "Duplicate Guidelines");
        self.selected_guides = (n..n + k).collect();
        self.last_guide_duplicate = Some(GuideDuplicate {
            page: self.page,
            pairs: originals.into_iter().zip(n..n + k).collect(),
        });
        true
    }

    /// Document Setup > Delete All (D#3916): every guideline shown (the
    /// page's own, or the master page's when those are edited) goes, but
    /// the locked ones; one undo step.
    pub fn delete_all_page_guides(&mut self) {
        let all = self.page_guides();
        let kept: Vec<Guide> = all.iter().filter(|g| g.locked).cloned().collect();
        if kept.len() != all.len() {
            self.set_guides(kept, "Delete All Guidelines");
            self.selected_guides.clear();
            self.guide_rotate = None;
        } else if !all.is_empty() {
            self.status = crate::i18n::tr("status.guideline_locked");
        }
    }

    /// Delete every guideline of one kind on the page (the Guidelines
    /// docker's Clear): horizontal, vertical or angled. Locked ones stay
    /// (#1385); with only locked ones of the kind the status bar says so.
    /// One undo step.
    pub fn clear_guides_of_kind(&mut self, kind: crate::ui::layout_options::GuideKind) {
        use crate::ui::layout_options::GuideKind;
        let all = self.page_guides();
        let kept: Vec<Guide> = all
            .iter()
            .filter(|g| g.locked || GuideKind::of(&g.line) != kind)
            .cloned()
            .collect();
        if kept.len() != all.len() {
            self.set_guides(kept, "Clear Guidelines");
            self.selected_guides.clear();
            self.guide_rotate = None;
        } else if all.iter().any(|g| GuideKind::of(&g.line) == kind) {
            self.status = crate::i18n::tr("status.guideline_locked");
        }
    }

    /// Change the selected guidelines that are not locked with `edit`
    /// (the Guidelines docker's colour and style), one undo step named
    /// `label`. A locked guideline keeps its look (#1385); with only
    /// locked ones selected the status bar says so. False when nothing
    /// changed.
    pub fn edit_selected_guides(&mut self, label: &'static str, edit: impl Fn(&mut Guide)) -> bool {
        let mut guides = self.page_guides();
        let before = guides.clone();
        let mut locked = false;
        for &i in &self.selected_guides {
            if let Some(g) = guides.get_mut(i) {
                if g.locked {
                    locked = true;
                } else {
                    edit(g);
                }
            }
        }
        if guides == before {
            if locked {
                self.status = crate::i18n::tr("status.guideline_locked");
            }
            return false;
        }
        self.set_guides(guides, label);
        true
    }

    /// Clear the guideline selection and rotate mode.
    pub fn deselect_guides(&mut self) {
        self.selected_guides.clear();
        self.guide_rotate = None;
    }

    /// Turn the guideline of a rotation drag to the pointer at `p`: in
    /// whole degrees, or with `whole_degrees` off (Shift held, #5847) at
    /// the pointer's own angle.
    pub fn rotate_guide_to(&mut self, p: Point, whole_degrees: bool) {
        let Drag::RotateGuide {
            index,
            pivot,
            start,
            grab,
            ..
        } = self.drag.clone()
        else {
            return;
        };
        let v: Vec2 = p - pivot;
        if v.hypot() <= 1e-9 {
            return;
        }
        // The pointer's angle is the line's; the line turns about the
        // pivot by as much, so one off the pivot keeps its distance from
        // it (#1850).
        let mut a = v.y.atan2(v.x).to_degrees();
        if whole_degrees {
            a = a.round();
        }
        let turn = (a - grab).to_radians();
        let (o, d) = start.line.point_and_direction();
        let foot = o + d * (pivot - o).dot(d);
        let at = Affine::rotate_about(turn, pivot) * foot;
        let angle = start.line.angle() + (a - grab);
        self.drag = Drag::RotateGuide {
            index,
            pivot,
            guide: start.with_line(start.line.rotated_to(angle, at)),
            start,
            grab,
        };
    }

    /// Follow the pointer while a guideline is dragged: a moved guideline
    /// keeps its offset from the pointer and snaps to the grid, the page
    /// and objects; a rotated one turns about its pivot in whole degrees.
    pub fn drag_guide_to(&mut self, p: Point) {
        match self.drag.clone() {
            Drag::MoveGuide {
                index,
                press,
                start,
                ..
            } => {
                let d = p - press;
                let (line, delta) = match start.line {
                    GuideLine::Horizontal { y } => {
                        let ny = self.snap_guide_near(y + d.y, false, p.x);
                        (GuideLine::Horizontal { y: ny }, Vec2::new(d.x, ny - y))
                    }
                    GuideLine::Vertical { x } => {
                        let nx = self.snap_guide_near(x + d.x, true, p.y);
                        (GuideLine::Vertical { x: nx }, Vec2::new(nx - x, d.y))
                    }
                    GuideLine::Angled { x, y, angle } => {
                        let moved = Point::new(x + d.x, y + d.y);
                        // Onto the objects it comes near across its
                        // length, as an upright or level one (#4967);
                        // else its point snaps as before.
                        let (_, dir) = start.line.point_and_direction();
                        let q = match self.slanted_guide_stop(moved, dir, p) {
                            Some((shift, t)) => {
                                self.snap_mark.set(Some(t));
                                moved + shift
                            }
                            None => self.snap_point_without_guides(moved),
                        };
                        (
                            GuideLine::Angled {
                                x: q.x,
                                y: q.y,
                                angle,
                            },
                            Vec2::new(q.x - x, q.y - y),
                        )
                    }
                };
                self.drag = Drag::MoveGuide {
                    index,
                    press,
                    guide: start.with_line(line),
                    start,
                    delta,
                };
            }
            Drag::RotateGuide { .. } => self.rotate_guide_to(p, true),
            Drag::GuidePivot => {
                // Snaps as a drawing tool's point does: to objects and
                // their nodes, the page, the grid and guidelines.
                self.guide_pivot = self.snap_point(p);
            }
            _ => {}
        }
    }

    /// The guidelines a drag carries and where it has them now: the one
    /// pressed, then the other selected ones that are not locked, moved as
    /// far (#376).
    pub fn guide_drag_moves(&self) -> Vec<(usize, Guide)> {
        let Drag::MoveGuide {
            index,
            guide,
            delta,
            ..
        } = &self.drag
        else {
            return Vec::new();
        };
        let guides = self.page_guides();
        let mut out = vec![(*index, guide.clone())];
        for &i in &self.selected_guides {
            if i == *index {
                continue;
            }
            if let Some(g) = guides.get(i).filter(|g| !g.locked) {
                out.push((i, g.with_line(moved_line(g.line, *delta))));
            }
        }
        out
    }

    /// Space while guidelines are dragged: copies of them stay where the
    /// drag has them now, one undo step; the drag goes on (#4421).
    pub fn stamp_guide_copies(&mut self) {
        let Drag::MoveGuide { start, guide, .. } = &self.drag else {
            return;
        };
        if start == guide {
            return;
        }
        let moves = self.guide_drag_moves();
        let mut guides = self.page_guides();
        guides.extend(moves.into_iter().map(|(_, g)| g));
        self.set_guides(guides, "Copy Guidelines");
    }

    /// Release after dragging guidelines: commit the move or rotation as
    /// one undo step; after a right click during the drag, copies take the
    /// move and the guidelines stay; dropped outside the drawing window,
    /// the guidelines go.
    pub fn finish_guide_move(&mut self, released_at: egui::Pos2) {
        let moves = self.guide_drag_moves();
        let copy = std::mem::replace(&mut self.drag_copy, false);
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::MoveGuide { start, guide, .. } => {
                let mut guides = self.page_guides();
                if !self.canvas_rect.contains(released_at) {
                    if copy {
                        return;
                    }
                    if let [(index, _)] = moves.as_slice() {
                        self.delete_guide(*index);
                        return;
                    }
                    let gone: Vec<usize> = moves.iter().map(|(i, _)| *i).collect();
                    let kept: Vec<Guide> = guides
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| !gone.contains(i))
                        .map(|(_, g)| g)
                        .collect();
                    self.set_guides(kept, "Delete Guideline");
                    self.selected_guides.clear();
                } else if guide != start {
                    if copy {
                        let n = guides.len();
                        guides.extend(moves.iter().map(|(_, g)| g.clone()));
                        self.set_guides(guides, "Copy Guidelines");
                        self.selected_guides = (n..n + moves.len()).collect();
                    } else {
                        for (i, g) in &moves {
                            if let Some(slot) = guides.get_mut(*i) {
                                *slot = g.clone();
                            }
                        }
                        let label = if moves.len() > 1 {
                            "Move Guidelines"
                        } else {
                            "Move Guideline"
                        };
                        self.set_guides(guides, label);
                    }
                }
            }
            Drag::RotateGuide { index, guide, .. } => {
                self.replace_guide(index, guide, "Rotate Guideline");
                // The turned guideline keeps its centre (#2335).
                self.remember_guide_pivot();
            }
            // The rotation centre is where the drag left it, and stays
            // there for the guideline selected again later (#2335).
            Drag::GuidePivot => self.remember_guide_pivot(),
            other => self.drag = other,
        }
    }

    /// A new guideline dragged out of a ruler is added where it is
    /// released inside the drawing window.
    pub fn finish_guide_drag(&mut self) {
        if let Drag::NewGuide { horizontal, pos } = self.drag.clone() {
            if self.canvas_rect.contains(self.view.to_screen(pos)) {
                let pos = self.facing_guide_page(pos);
                let guide = if horizontal {
                    Guide::horizontal(pos.y)
                } else {
                    Guide::vertical(pos.x)
                };
                self.add_guide(guide);
                self.selected_guides = vec![self.page_guides().len().saturating_sub(1)];
            }
            self.drag = Drag::None;
        }
    }

    /// With facing pages, a guideline dragged out of a ruler belongs to
    /// the page of the spread it is released over, as that page's own
    /// (#5848): the master page's guidelines show on every page, so one
    /// placed on the left page came back at the same place on the right
    /// page, and one released over the facing page went to the current
    /// page. That page becomes current and its own guidelines are
    /// edited; `pos` (current page's coordinates) comes back in that
    /// page's coordinates. Without facing pages nothing changes.
    fn facing_guide_page(&mut self, pos: Point) -> Point {
        if self.doc().facing().is_none() || !self.shows_other_pages() {
            return pos;
        }
        let shown = self.shown_pages();
        let Some(target) = crate::multipage::page_at(&shown, pos) else {
            return pos;
        };
        let mut local = pos;
        if target != self.page {
            let here = shown
                .iter()
                .find(|(id, _)| *id == self.page)
                .map(|(_, r)| *r);
            let there = shown.iter().find(|(id, _)| *id == target).map(|(_, r)| *r);
            let (Some(here), Some(there)) = (here, there) else {
                return pos;
            };
            self.multipage_activate(target);
            if self.page != target {
                return pos;
            }
            local = Point::new(pos.x - (there.x0 - here.x0), pos.y - (there.y0 - here.y0));
        }
        self.choose_master_guides(false);
        local
    }

    /// Screen positions of the rotation handles of the guideline in rotate
    /// mode: the pivot and one handle each side along the line. A locked
    /// guideline has none, even if it was locked while showing them.
    pub fn guide_rotate_handles(&self) -> Option<(usize, Point, [Point; 2])> {
        let index = self.guide_rotate?;
        let g = self
            .page_guides()
            .get(index)
            .cloned()
            .filter(|g| !g.locked)?;
        let line = match &self.drag {
            Drag::RotateGuide {
                index: i, guide, ..
            } if *i == index => guide.line,
            _ => g.line,
        };
        let (_, d) = line.point_and_direction();
        let reach = ROTATE_HANDLE_PX / self.view.zoom.max(1e-6) as f64;
        let pivot = self.guide_pivot;
        Some((index, pivot, [pivot + d * reach, pivot - d * reach]))
    }

    /// `p` (page) is on the rotation centre of the guideline in rotate
    /// mode, which a press drags (#1850).
    pub fn guide_pivot_at(&self, p: Point) -> bool {
        let tol = HANDLE_PICK_PX / self.view.zoom.max(1e-6) as f64;
        self.guide_rotate_handles()
            .is_some_and(|(_, pivot, _)| (pivot - p).hypot() <= tol)
    }

    /// `p` (page) is on a rotation handle of the guideline in rotate mode.
    pub fn guide_rotate_handle_at(&self, p: Point) -> bool {
        self.rotate_handle_at(p).is_some()
    }

    fn rotate_handle_at(&self, p: Point) -> Option<(usize, Point)> {
        let (index, pivot, handles) = self.guide_rotate_handles()?;
        let tol = HANDLE_PICK_PX / self.view.zoom.max(1e-6) as f64;
        handles
            .iter()
            .any(|h| (*h - p).hypot() <= tol)
            .then_some((index, pivot))
    }
}

/// The last Duplicate of guidelines: on which page, and each original's
/// line with the index of its copy (#1494).
#[derive(Debug, Clone, PartialEq)]
pub struct GuideDuplicate {
    pub page: tracedraw_core::PageId,
    pub pairs: Vec<(GuideLine, usize)>,
}

/// The move or turn that takes guideline `from` to `to`, what a smart
/// Duplicate repeats (#1494): a turn about the point where the two
/// lines cross (the pivot it was turned about), or, for lines that run
/// the same way, the move square to them. `mid` places the foot of that
/// move on the lines.
pub fn guide_step(from: GuideLine, to: GuideLine, mid: Point) -> Affine {
    let (p, u) = from.point_and_direction();
    let (q, v) = to.point_and_direction();
    // The turn from one to the other, lines having no direction: within
    // a quarter turn either way.
    let turn = (to.angle() - from.angle() + 90.0).rem_euclid(180.0) - 90.0;
    let cross = u.x * v.y - u.y * v.x;
    if turn.abs() < 1e-9 || cross.abs() < 1e-12 {
        let foot = |o: Point, d: Vec2| o + d * (mid - o).dot(d);
        return Affine::translate(foot(q, v) - foot(p, u));
    }
    // p + u t = q + v s: t from the cross product with v.
    let t = ((q - p).x * v.y - (q - p).y * v.x) / cross;
    let x = p + u * t;
    if !(x.x.is_finite() && x.y.is_finite()) {
        return Affine::IDENTITY;
    }
    Affine::translate(x.to_vec2())
        * Affine::rotate(turn.to_radians())
        * Affine::translate(-x.to_vec2())
}

/// A guideline line moved by `d`: a horizontal one only up and down, a
/// vertical one only sideways, an angled one both ways.
/// A point that places `line`: on a horizontal one at `mid`'s x, on a
/// vertical one at `mid`'s y, an angled one's own point.
fn line_point(line: GuideLine, mid: Point) -> Point {
    match line {
        GuideLine::Horizontal { y } => Point::new(mid.x, y),
        GuideLine::Vertical { x } => Point::new(x, mid.y),
        GuideLine::Angled { x, y, .. } => Point::new(x, y),
    }
}

/// `line` under `t` (page space): the line through the image of a point on
/// it, along the image of its direction; horizontal or vertical again when
/// it ends up so. `mid` places the point taken on a horizontal or vertical
/// line (see [`line_point`]).
pub fn transformed_line(line: GuideLine, t: Affine, mid: Point) -> GuideLine {
    let p = line_point(line, mid);
    let dir = match line {
        GuideLine::Horizontal { .. } => Vec2::new(1.0, 0.0),
        GuideLine::Vertical { .. } => Vec2::new(0.0, 1.0),
        GuideLine::Angled { angle, .. } => {
            let a = angle.to_radians();
            Vec2::new(a.cos(), a.sin())
        }
    };
    let q = t * p;
    let d = t * (p + dir) - q;
    if !(q.x.is_finite() && q.y.is_finite()) || d.hypot() < 1e-12 {
        return line;
    }
    let angle = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    if near(angle, 0.0) || near(angle, 180.0) {
        GuideLine::Horizontal { y: q.y }
    } else if near(angle, 90.0) {
        GuideLine::Vertical { x: q.x }
    } else {
        GuideLine::Angled {
            x: q.x,
            y: q.y,
            angle,
        }
    }
}

/// The guidelines that run along the straight sides of `path`: one per
/// side, sides on one line giving one guideline. A path with no straight
/// side (a circle, an ellipse, a free curve) gives the four edges of its
/// bounding box instead (#3954).
pub fn guide_lines_of_path(path: &tracedraw_core::geometry::BezPath) -> Vec<GuideLine> {
    use tracedraw_core::geometry::PathEl;
    let mut out: Vec<GuideLine> = Vec::new();
    let push = |a: Point, b: Point, out: &mut Vec<GuideLine>| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        if !(dx.is_finite() && dy.is_finite()) || dx.hypot(dy) < 1e-6 {
            return;
        }
        let mut angle = dy.atan2(dx).to_degrees();
        angle = angle.rem_euclid(180.0);
        let line = if angle < 1e-6 || angle > 180.0 - 1e-6 {
            GuideLine::Horizontal { y: a.y }
        } else if (angle - 90.0).abs() < 1e-6 {
            GuideLine::Vertical { x: a.x }
        } else {
            GuideLine::Angled {
                x: a.x,
                y: a.y,
                angle,
            }
        };
        if !out.iter().any(|g| same_line(g, &line)) {
            out.push(line);
        }
    };
    let mut start: Option<Point> = None;
    let mut at: Option<Point> = None;
    let mut curved = false;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                start = Some(p);
                at = Some(p);
            }
            PathEl::LineTo(p) => {
                if let Some(a) = at {
                    push(a, p, &mut out);
                }
                at = Some(p);
            }
            PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                curved = true;
                at = Some(p);
            }
            PathEl::ClosePath => {
                if let (Some(a), Some(s)) = (at, start) {
                    push(a, s, &mut out);
                }
                at = start;
            }
        }
    }
    if out.is_empty() && curved {
        let b = tracedraw_core::geometry::Shape::bounding_box(path);
        if b.width().is_finite() && b.height().is_finite() && (b.width() > 1e-6 || b.height() > 1e-6) {
            out.push(GuideLine::Vertical { x: b.x0 });
            out.push(GuideLine::Vertical { x: b.x1 });
            out.push(GuideLine::Horizontal { y: b.y0 });
            out.push(GuideLine::Horizontal { y: b.y1 });
            out.dedup_by(|a, b| same_line(a, b));
        }
    }
    out
}

/// Whether two guidelines lie on the same line (within a micron).
fn same_line(a: &GuideLine, b: &GuideLine) -> bool {
    const E: f64 = 1e-3;
    match (a, b) {
        (GuideLine::Horizontal { y: p }, GuideLine::Horizontal { y: q })
        | (GuideLine::Vertical { x: p }, GuideLine::Vertical { x: q }) => (p - q).abs() < E,
        (
            GuideLine::Angled { angle, .. },
            GuideLine::Angled {
                x: x2,
                y: y2,
                angle: a2,
            },
        ) => {
            let d = (angle - a2).rem_euclid(180.0);
            (d < 1e-3 || d > 180.0 - 1e-3) && a.distance(Point::new(*x2, *y2)).abs() < E
        }
        _ => false,
    }
}

impl App {
    /// Whether Convert to Guidelines has something to convert: an
    /// unlocked selected object.
    pub fn can_convert_to_guides(&self) -> bool {
        self.selected_shapes().iter().any(|s| !s.locked)
    }

    /// Convert to Guidelines (#3954): each selected object becomes the
    /// guidelines along its straight sides (the edges of its bounding box
    /// for a curved one) and is removed, one undo step. Guidelines already
    /// on the page are not added twice.
    pub fn convert_to_guides(&mut self) {
        self.guides_from_selection(false);
    }

    /// Add Guidelines (#4459): the guidelines Convert to Guidelines makes
    /// along each selected object's sides, the objects kept as they are.
    pub fn add_guides_from_selection(&mut self) {
        self.guides_from_selection(true);
    }

    /// Guidelines along the selected objects' sides, one undo step; the
    /// objects are removed unless `keep`.
    fn guides_from_selection(&mut self, keep: bool) {
        let shapes: Vec<_> = self
            .selected_shapes()
            .into_iter()
            .filter(|s| !s.locked)
            .collect();
        if shapes.is_empty() {
            return;
        }
        let have = self.page_guides();
        let mut added: Vec<GuideLine> = Vec::new();
        for s in &shapes {
            for line in guide_lines_of_path(&s.page_path()) {
                let known = have.iter().any(|g| same_line(&g.line, &line))
                    || added.iter().any(|g| same_line(g, &line));
                if !known {
                    added.push(line);
                }
            }
        }
        let ids: Vec<_> = shapes.iter().map(|s| s.id).collect();
        let mut cmds = Vec::new();
        if self.edit_master_guides {
            if !added.is_empty() {
                let mut guides = have;
                guides.extend(added.into_iter().map(Guide::from));
                cmds.push(Command::SetMasterGuides { guides });
            }
        } else {
            let page = self.page;
            cmds.extend(added.into_iter().map(|line| Command::AddGuide {
                page,
                guide: Guide::from(line),
            }));
        }
        if keep {
            if cmds.is_empty() {
                return;
            }
        } else {
            cmds.push(Command::DeleteShapes { shapes: ids });
        }
        let name = if keep { "Add Guidelines" } else { "Convert to Guidelines" };
        if let Err(e) = self.engine.run_batch(name, &cmds) {
            self.status = e.to_string();
            return;
        }
        if !keep {
            self.select(Vec::new());
        }
    }
}

pub fn moved_line(line: GuideLine, d: Vec2) -> GuideLine {
    match line {
        GuideLine::Horizontal { y } => GuideLine::Horizontal { y: y + d.y },
        GuideLine::Vertical { x } => GuideLine::Vertical { x: x + d.x },
        GuideLine::Angled { x, y, angle } => GuideLine::Angled {
            x: x + d.x,
            y: y + d.y,
            angle,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #3954: a triangle gives a guideline along each side (the slanted
    /// one angled), a square's opposite sides two each, and a circle the
    /// edges of its box.
    #[test]
    fn guidelines_run_along_the_straight_sides() {
        use tracedraw_core::geometry::{BezPath, Circle, Shape as _};
        let mut tri = BezPath::new();
        tri.move_to((0.0, 0.0));
        tri.line_to((10.0, 0.0));
        tri.line_to((0.0, 10.0));
        tri.close_path();
        let lines = guide_lines_of_path(&tri);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines.contains(&GuideLine::Horizontal { y: 0.0 }));
        assert!(lines.contains(&GuideLine::Vertical { x: 0.0 }));
        assert!(lines.iter().any(|l| matches!(l, GuideLine::Angled { angle, .. }
            if (angle - 135.0).abs() < 1e-9)));
        // Two sides on one line give one guideline.
        let mut zig = BezPath::new();
        zig.move_to((0.0, 0.0));
        zig.line_to((5.0, 0.0));
        zig.line_to((5.0, 5.0));
        zig.move_to((8.0, 0.0));
        zig.line_to((12.0, 0.0));
        let lines = guide_lines_of_path(&zig);
        assert_eq!(lines, [GuideLine::Horizontal { y: 0.0 }, GuideLine::Vertical { x: 5.0 }]);
        let circle = Circle::new((5.0, 5.0), 3.0).to_path(0.1);
        let lines = guide_lines_of_path(&circle);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines.iter().any(|l| matches!(l, GuideLine::Vertical { x } if (x - 2.0).abs() < 1e-6)));
        assert!(lines.iter().any(|l| matches!(l, GuideLine::Horizontal { y } if (y - 8.0).abs() < 1e-6)));
        assert!(guide_lines_of_path(&BezPath::new()).is_empty());
    }

    fn app() -> App {
        let mut app = App::headless();
        app.view.zoom = 1.0;
        app.canvas_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        app
    }

    /// #3068: a guideline double-clicked into the Guidelines panel, a new
    /// position typed (which moves it, #311) and Add: the original stays
    /// where it was and one new guideline is added at the typed place,
    /// not two at the new place. Modify still moves it, and Add with
    /// nothing typed adds a copy at the shown place.
    #[test]
    fn add_in_the_panel_after_a_typed_position_keeps_the_original() {
        let mut app = app();
        app.add_guide(Guide::vertical(50.0));
        let i = app.page_guides().len() - 1;
        app.open_guide_properties(i);
        app.sync_guide_form();
        let typed = GuideLine::Vertical { x: 80.0 };
        assert!(app.move_guide_from_form(typed));
        assert_eq!(app.page_guides()[i].line, typed, "moved as typed (#311)");
        app.add_guide_from_form(typed);
        let lines: Vec<GuideLine> = app.page_guides().iter().map(|g| g.line).collect();
        assert_eq!(lines.len(), i + 2, "{lines:?}");
        assert_eq!(lines[i], GuideLine::Vertical { x: 50.0 }, "the original stays");
        assert_eq!(lines[i + 1], typed, "the new one at the typed place");
        assert_eq!(app.selected_guides, vec![i + 1]);
        // Typing again on the new one and Add: it stays at 80 too.
        let again = GuideLine::Vertical { x: 120.0 };
        app.sync_guide_form();
        assert!(app.move_guide_from_form(again));
        app.add_guide_from_form(again);
        let lines: Vec<GuideLine> = app.page_guides().iter().map(|g| g.line).collect();
        assert_eq!(&lines[i..], &[GuideLine::Vertical { x: 50.0 }, typed, again]);
        // Add with nothing typed: a second guideline at the same place.
        app.add_guide_from_form(again);
        assert_eq!(app.page_guides().len(), i + 4);
        assert_eq!(app.page_guides()[i + 3].line, again);
    }

    /// #3578: a page's own guidelines moved to all pages go to the
    /// guidelines every page shows; all pages' moved to the odd pages go
    /// to the own guidelines of pages 1 and 3 and leave the shared set;
    /// a page among the targets keeps its own; each move undoes in one
    /// step, and Even Pages in a drawing of one page moves nothing.
    #[test]
    fn a_guides_row_moves_its_guidelines_to_all_odd_or_even_pages() {
        let mut app = app();
        app.move_guides_to(GuidesTarget::EvenPages);
        app.add_guide(Guide::vertical(30.0));
        app.move_guides_to(GuidesTarget::EvenPages);
        assert_eq!(app.doc().master_guides.len(), 1, "no even page: kept");
        app.add_page();
        app.add_page();
        let pages: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(pages.len(), 3);
        app.goto_page(0);
        app.choose_master_guides(true);
        app.move_guides_to(GuidesTarget::OddPages);
        assert!(app.doc().master_guides.is_empty());
        let own = |app: &App, k: usize| app.doc().page(pages[k]).unwrap().guides.len();
        assert_eq!((own(&app, 0), own(&app, 1), own(&app, 2)), (1, 0, 1));
        app.undo();
        assert_eq!(app.doc().master_guides.len(), 1);
        assert_eq!((own(&app, 0), own(&app, 1), own(&app, 2)), (0, 0, 0));
        app.redo();
        // Page 1's own to all pages: the shared set, page 1 empty.
        app.choose_master_guides(false);
        app.move_guides_to(GuidesTarget::AllPages);
        assert_eq!(app.doc().master_guides.len(), 1);
        assert_eq!(own(&app, 0), 0);
        // Page 3's own to the odd pages: page 1 gets a copy, page 3 keeps
        // its own.
        app.goto_page(2);
        app.choose_master_guides(false);
        app.move_guides_to(GuidesTarget::OddPages);
        assert_eq!((own(&app, 0), own(&app, 1), own(&app, 2)), (1, 0, 1));
    }

    /// #5810: objects let go on a Guides row go to that page's guides
    /// layer (made then, in the same undo step): they stay as they are,
    /// are left out of the drawing, its prints and exports, and the
    /// pointer snaps to their outlines as to guidelines, with Snap to
    /// Objects off.
    #[test]
    fn objects_on_the_guides_layer_behave_as_guidelines() {
        use tracedraw_core::geometry::{Point, Rect};
        use tracedraw_core::ShapeKind;
        let mut app = app();
        app.view.zoom = 4.0;
        let ring = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(20.0, 20.0, 60.0, 60.0),
                arc: None,
            })
            .expect("a circle");
        let page = app.page;
        let layers_before = app.doc().page(page).unwrap().layers.len();
        let drawn = |app: &App| {
            app.doc()
                .layers_drawn_for_page(page)
                .unwrap()
                .iter()
                .any(|l| l.shapes.iter().any(|s| s.id == ring))
        };
        assert!(drawn(&app));
        app.move_to_guides_layer(&[ring], Some(page));
        let layers = &app.doc().page(page).unwrap().layers;
        assert_eq!(layers.len(), layers_before + 1);
        let guides = layers.iter().find(|l| l.guides).expect("a guides layer");
        assert!(!guides.printable);
        assert_eq!(guides.shapes.iter().map(|s| s.id).collect::<Vec<_>>(), vec![ring]);
        assert!(!drawn(&app), "not drawn, printed or exported with the drawing");
        assert_eq!(app.guide_object_paths().len(), 1);
        // Saved and opened again, it is still a guides layer.
        let json = app.doc().to_json().expect("save");
        let back = tracedraw_core::Document::from_json(&json).expect("open");
        assert!(back.pages[0].layers.iter().any(|l| l.guides && l.shapes.len() == 1));
        // Snapped to as a guideline: the circle's right quadrant.
        app.snap.objects = false;
        app.snap.grid = false;
        app.snap.guides = true;
        let p = app.snap_point(Point::new(60.4, 40.3));
        assert!((p.x - 60.0).abs() < 1e-6 && (p.y - 40.0).abs() < 1e-6, "{p:?}");
        app.snap.guides = false;
        let p = app.snap_point(Point::new(60.4, 40.3));
        assert_eq!(p, Point::new(60.4, 40.3));
        // Hidden guidelines hide them too.
        app.show_guides = false;
        assert!(app.guide_object_paths().is_empty());
        app.show_guides = true;
        // One Undo takes back a whole drop, the new layer with it.
        app.undo();
        assert_eq!(app.doc().page(page).unwrap().layers.len(), layers_before);
        assert!(drawn(&app));
    }

    /// #3574: a guideline takes a name (trimmed), saved with the drawing
    /// and undone; an empty name takes it away.
    #[test]
    fn a_guideline_is_renamed() {
        let mut app = app();
        app.add_guide(Guide::vertical(30.0));
        app.rename_guide(0, "  Fold  ");
        assert_eq!(app.page_guides()[0].name.as_deref(), Some("Fold"));
        let json = app.doc().to_json().expect("save");
        let back = tracedraw_core::Document::from_json(&json).expect("open");
        assert_eq!(back.master_guides[0].name.as_deref(), Some("Fold"));
        app.rename_guide(0, " ");
        assert_eq!(app.page_guides()[0].name, None);
        app.undo();
        assert_eq!(app.page_guides()[0].name.as_deref(), Some("Fold"));
    }

    /// #1775: in a new drawing a guideline goes to the master page's
    /// guidelines, so every page has it; choosing a page's own Guides
    /// row makes the next ones that page's. Each row's eye hides its own
    /// guidelines only: hidden, they are neither picked nor snapped to,
    /// the other set stays, and the drawing keeps the choice.
    #[test]
    fn guidelines_are_shared_at_first_and_each_set_has_its_own_eye() {
        let mut app = app();
        app.add_page();
        let pages: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        app.goto_page(0);
        app.add_guide(Guide::vertical(30.0));
        assert_eq!(app.doc().master_guides.len(), 1, "shared by default");
        assert!(app.doc().pages.iter().all(|p| p.guides.is_empty()));
        app.choose_master_guides(false);
        app.add_guide(Guide::horizontal(50.0));
        assert_eq!(app.doc().page(pages[0]).unwrap().guides.len(), 1);
        assert_eq!(app.doc().guides_on_page(pages[1]).unwrap().len(), 1);
        assert_eq!(app.doc().guides_on_page(pages[0]).unwrap().len(), 2);

        app.snap.guides = true;
        app.snap.grid = false;
        app.snap.objects = false;
        // The master page's eye: page 1 keeps its own guideline.
        app.set_guides_shown(None, false);
        assert!(!app.doc().guides_shown(None));
        assert!(app.show_guides, "the others still show");
        let shown = app.doc().guides_on_page(pages[0]).unwrap();
        assert_eq!(shown.len(), 1);
        assert!(matches!(shown[0].line, GuideLine::Horizontal { .. }));
        assert!(!app.other_guides_shown());
        assert!(app.edited_guides_shown());
        let p = app.snap_point(Point::new(30.4, 10.0));
        assert!(
            (p.x - 30.4).abs() < 1e-9,
            "not snapped to a hidden one: {p:?}"
        );
        assert_eq!(app.pick_guide_at(Point::new(30.0, 10.0)), None);
        assert_eq!(app.guide_at(Point::new(10.0, 50.0)), Some(0));
        // The page's own eye too: nothing left on page 1, page 2 not
        // touched.
        app.set_guides_shown(Some(pages[0]), false);
        assert!(app.doc().guides_on_page(pages[0]).unwrap().is_empty());
        assert_eq!(app.guide_at(Point::new(10.0, 50.0)), None);
        assert!(app.doc().guides_shown(Some(pages[1])));
        // Saved with the drawing, and undone one eye at a time.
        let json = app.doc().to_json().expect("save");
        let back = tracedraw_core::Document::from_json(&json).expect("open");
        assert!(!back.guides_shown(None) && !back.guides_shown(Some(pages[0])));
        app.undo();
        assert!(app.doc().guides_shown(Some(pages[0])));
        app.undo();
        assert!(app.doc().guides_shown(None));
        // With guidelines off, an eye opened turns them on again.
        app.show_guides = false;
        app.set_guides_shown(None, false);
        app.set_guides_shown(None, true);
        assert!(app.show_guides && app.doc().guides_shown(None));
    }

    /// #5848: with facing pages, a guideline dragged out of a ruler goes
    /// to the page of the spread it is released over, as that page's
    /// own, so the facing page does not show it too.
    #[test]
    fn a_ruler_guideline_on_a_spread_belongs_to_the_page_it_lands_on() {
        let mut app = app();
        app.add_page();
        app.add_page();
        app.set_facing_pages(true, tracedraw_core::spreads::PageSide::Right);
        let pages: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        app.goto_page(1);
        let spread = app.fit_rect();
        let window = app.canvas_rect;
        app.view.fit(spread, window);
        assert!(app.edit_master_guides, "new drawings edit the master's");
        let shown = app.shown_pages();
        assert_eq!(shown.len(), 2, "the spread of pages 2 and 3");
        let right = shown.iter().find(|(id, _)| *id == pages[2]).unwrap().1;
        let left = shown.iter().find(|(id, _)| *id == pages[1]).unwrap().1;
        // On the left page.
        app.drag = Drag::NewGuide {
            horizontal: false,
            pos: Point::new(left.x0 + 30.0, left.y0 + 50.0),
        };
        app.finish_guide_drag();
        assert!(app.doc().master_guides.is_empty());
        assert_eq!(app.page, pages[1]);
        assert_eq!(
            app.doc().page(pages[1]).unwrap().guides[0].line,
            GuideLine::Vertical { x: 30.0 }
        );
        assert!(app.doc().page(pages[2]).unwrap().guides.is_empty());
        assert!(
            app.other_page_guides().is_empty(),
            "the right page shows none"
        );
        // On the right page: it goes there, in that page's own place.
        app.drag = Drag::NewGuide {
            horizontal: false,
            pos: Point::new(right.x0 + 40.0, right.y0 + 50.0),
        };
        app.finish_guide_drag();
        assert_eq!(app.page, pages[2]);
        assert_eq!(app.doc().page(pages[1]).unwrap().guides.len(), 1);
        assert_eq!(
            app.doc().page(pages[2]).unwrap().guides[0].line,
            GuideLine::Vertical { x: 40.0 }
        );
        assert_eq!(app.selected_guides, vec![0]);
    }

    /// #1928: with the master page's guidelines chosen (the Objects
    /// docker's "Guides (all pages)" row), a new guideline goes there
    /// once and every page shows it and snaps to it; it is picked,
    /// moved and deleted there, the page's own guidelines are left
    /// alone, and each step undoes.
    #[test]
    fn master_guidelines_are_set_once_for_every_page() {
        let mut app = app();
        app.add_page();
        let pages: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(pages.len(), 2);
        app.goto_page(0);
        app.choose_master_guides(false);
        app.add_guide(Guide::horizontal(50.0));
        app.choose_master_guides(true);
        app.add_guide(Guide::vertical(30.0));
        assert_eq!(app.doc().master_guides.len(), 1);
        assert_eq!(app.doc().page(pages[0]).unwrap().guides.len(), 1);
        assert!(app.doc().page(pages[1]).unwrap().guides.is_empty());
        // The second page shows it and snaps to it.
        app.goto_page(1);
        let shown = app.doc().guides_on_page(pages[1]).unwrap();
        assert_eq!(shown.len(), 1);
        assert_eq!(app.guide_at(Point::new(30.0, 10.0)), Some(0));
        app.snap.guides = true;
        app.snap.grid = false;
        app.snap.objects = false;
        let p = app.snap_point(Point::new(30.4, 10.0));
        assert!((p.x - 30.0).abs() < 1e-9, "{p:?}");
        // Moved there, every page has it moved.
        app.replace_guide(0, Guide::vertical(40.0), "Move Guideline");
        assert_eq!(
            app.doc().master_guides[0].line,
            GuideLine::Vertical { x: 40.0 }
        );
        // The page's own guidelines are not picked while the master's
        // are edited, and the other way round.
        app.goto_page(0);
        assert_eq!(app.guide_at(Point::new(10.0, 50.0)), None);
        app.choose_master_guides(false);
        assert_eq!(app.guide_at(Point::new(10.0, 50.0)), Some(0));
        assert_eq!(app.guide_at(Point::new(40.0, 10.0)), None);
        app.choose_master_guides(true);
        app.delete_guide(0);
        assert!(app.doc().master_guides.is_empty());
        app.undo();
        assert_eq!(app.doc().master_guides.len(), 1);
        app.undo();
        app.undo();
        assert!(app.doc().master_guides.is_empty());
        assert_eq!(app.doc().page(pages[0]).unwrap().guides.len(), 1);
    }

    /// A value typed for the one selected guideline moves it at once (the
    /// panel's fields, the property bar); a locked one stays and the
    /// status bar says so; a double click opens the panel on it with its
    /// values, and the fields follow the selection (#306).
    #[test]
    fn typed_values_move_the_selected_guideline_and_the_panel_follows_it() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        app.add_guide(Guide::vertical(20.0));
        app.selected_guides = vec![1];
        assert!(app.set_selected_guide_line(GuideLine::Vertical { x: 35.0 }));
        assert_eq!(app.page_guides()[1].line, GuideLine::Vertical { x: 35.0 });
        assert_eq!(app.page_guides()[0].line, GuideLine::Horizontal { y: 50.0 });
        // Several selected: nothing moves.
        app.selected_guides = vec![0, 1];
        assert!(!app.set_selected_guide_line(GuideLine::Vertical { x: 1.0 }));
        // Locked: nothing moves, the status bar says so.
        app.set_guides_locked(&[1], true);
        app.selected_guides = vec![1];
        app.status.clear();
        assert!(!app.set_selected_guide_line(GuideLine::Vertical { x: 1.0 }));
        assert_eq!(app.page_guides()[1].line, GuideLine::Vertical { x: 35.0 });
        assert!(!app.status.is_empty());
        // The panel on the horizontal guideline, its value in the field.
        app.show_dockers = false;
        app.open_guide_properties(0);
        assert_eq!(app.selected_guides, vec![0]);
        assert!(app.show_dockers);
        assert_eq!(app.docker_tab, crate::app::DockerTab::Guidelines);
        assert!((app.guide_form.y - app.to_ruler(Point::new(0.0, 50.0)).y).abs() < 1e-9);
        // Selecting the other one by a click: the fields follow.
        assert!(app.click_guide(Point::new(35.0, 10.0), false));
        app.sync_guide_form();
        assert!((app.guide_form.x - app.to_ruler(Point::new(35.0, 0.0)).x).abs() < 1e-9);
        // The property bar draws for the selected guideline.
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 80.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            ui.horizontal(|ui| crate::ui::propbar::guide_bar(&mut app, ui));
        });
        out.textures_delta.clear();
    }

    /// Delete in the Guidelines panel selects the next guideline of the
    /// type shown, its value ready to be typed over (#4420).
    #[test]
    fn deleting_a_guide_in_the_panel_selects_the_next_one() {
        use crate::ui::layout_options::GuideKind;
        let mut app = app();
        app.add_guide(Guide::vertical(10.0));
        app.add_guide(Guide::horizontal(50.0));
        app.add_guide(Guide::vertical(20.0));
        app.add_guide(Guide::vertical(30.0));
        app.open_guide_properties(0);
        app.guide_focus_field = false;
        assert!(app.delete_selected_guides_then_next(GuideKind::Vertical));
        let g = app.page_guides();
        assert_eq!(g.len(), 3);
        // The next vertical (x 20) is selected, skipping the horizontal.
        assert_eq!(app.selected_guides.len(), 1);
        assert_eq!(g[app.selected_guides[0]].line, GuideLine::Vertical { x: 20.0 });
        assert!(app.guide_focus_field);
        // The last one listed goes: the one before it is selected.
        let last = g
            .iter()
            .position(|g| g.line == GuideLine::Vertical { x: 30.0 })
            .unwrap();
        app.open_guide_properties(last);
        assert!(app.delete_selected_guides_then_next(GuideKind::Vertical));
        let g = app.page_guides();
        assert_eq!(g[app.selected_guides[0]].line, GuideLine::Vertical { x: 20.0 });
    }

    /// Space while a guideline is dragged leaves a copy there each time,
    /// as it does for objects (#4421).
    #[test]
    fn space_during_a_guide_drag_leaves_copies() {
        let mut app = app();
        // Not drawn to the copies it leaves (#5051): steps of 10 mm are
        // within the snapping radius at this zoom.
        app.snap.guides = false;
        app.add_guide(Guide::horizontal(50.0));
        assert!(app.press_guide(Point::new(5.0, 50.0), false));
        app.drag_guide_to(Point::new(5.0, 60.0));
        app.stamp_guide_copies();
        app.drag_guide_to(Point::new(5.0, 70.0));
        app.stamp_guide_copies();
        app.drag_guide_to(Point::new(5.0, 80.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        let ys: Vec<GuideLine> = app.page_guides().iter().map(|g| g.line).collect();
        assert_eq!(
            ys,
            vec![
                GuideLine::Horizontal { y: 80.0 },
                GuideLine::Horizontal { y: 60.0 },
                GuideLine::Horizontal { y: 70.0 },
            ]
        );
    }

    #[test]
    fn dragging_a_guide_is_one_undo_step_and_leaves_other_guides_alone() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        app.add_guide(Guide::vertical(20.0));
        // Move the vertical guide, then the horizontal one.
        assert!(app.press_guide(Point::new(20.0, 10.0), false));
        app.drag_guide_to(Point::new(35.0, 10.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        assert!(app.press_guide(Point::new(5.0, 50.0), false));
        app.drag_guide_to(Point::new(5.0, 70.0));
        app.drag_guide_to(Point::new(5.0, 80.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        let g = app.page_guides();
        assert_eq!(g[0].line, GuideLine::Horizontal { y: 80.0 });
        assert_eq!(g[1].line, GuideLine::Vertical { x: 35.0 });
        // One undo puts back only the last move.
        app.engine.undo().unwrap();
        let g = app.page_guides();
        assert_eq!(g[0].line, GuideLine::Horizontal { y: 50.0 });
        assert_eq!(g[1].line, GuideLine::Vertical { x: 35.0 });
    }

    #[test]
    fn dropping_a_guide_outside_the_window_deletes_it() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        assert!(app.press_guide(Point::new(0.0, 50.0), false));
        app.drag_guide_to(Point::new(0.0, 60.0));
        app.finish_guide_move(egui::pos2(-20.0, 100.0));
        assert!(app.page_guides().is_empty());
    }

    #[test]
    fn locked_guides_select_but_do_not_move_or_delete() {
        let mut app = app();
        app.add_guide(Guide::vertical(20.0));
        app.add_guide(Guide::vertical(40.0));
        app.set_guides_locked(&[0], true);
        assert!(app.press_guide(Point::new(20.0, 0.0), false));
        assert!(matches!(app.drag, Drag::None));
        assert_eq!(app.selected_guides, vec![0]);
        app.select_all_guides();
        assert_eq!(app.selected_guides, vec![0, 1]);
        assert!(app.delete_selected_guides());
        let g = app.page_guides();
        assert_eq!(g.len(), 1);
        assert!(g[0].locked);
        // Nothing left that can be deleted.
        app.select_all_guides();
        assert!(!app.delete_selected_guides());
    }

    #[test]
    fn second_click_rotates_a_guide_about_the_clicked_point() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        let p = Point::new(30.0, 50.0);
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, None);
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        let (_, pivot, handles) = app.guide_rotate_handles().unwrap();
        assert_eq!(pivot, p);
        // Grab the right handle and turn it to 45 degrees.
        assert!(app.press_guide(handles[0], false));
        app.drag_guide_to(pivot + Vec2::new(10.0, 10.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        assert_eq!(
            app.page_guides()[0].line,
            GuideLine::Angled {
                x: 30.0,
                y: 50.0,
                angle: 45.0
            }
        );
    }

    /// The rotation centre of a guideline in rotate mode can be dragged,
    /// snapping to an object's node; the guideline then turns about it,
    /// #3424: a guideline over an object that is not selected is picked
    /// by a click as by a press (the click went to the object, so the
    /// guideline could be dragged but not selected there); over the
    /// selected object the click stays the object's.
    #[test]
    fn a_click_on_a_guideline_over_an_object_selects_the_guideline() {
        let mut app = app();
        app.settings.treat_all_filled = true;
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 90.0, 90.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        app.add_guide(Guide::horizontal(50.0));
        let p = Point::new(30.0, 50.0);
        assert_eq!(app.hit_test(p), Some(id));
        // Selected, the object keeps the click.
        app.select(vec![id]);
        assert!(!app.guide_wins_press(p));
        // Not selected, the guideline takes press and click alike.
        app.select(Vec::new());
        assert!(app.guide_wins_press(p));
        assert!(app.press_guide(p, false));
        app.finish_guide_move(egui::pos2(30.0, 50.0));
        assert!(app.guide_wins_press(p));
        assert!(app.click_guide(p, false));
        assert_eq!(app.selected_guides, vec![0]);
        assert!(app.selection.is_empty());
    }

    /// #4651: a line drawn on a guideline is picked by a click on it; the
    /// guideline is still taken along the rest of its length.
    #[test]
    fn a_line_on_a_guideline_takes_the_click() {
        let mut app = app();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((10.0, 50.0));
        path.line_to((40.0, 50.0));
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Path { path, closed: false })
            .expect("a line");
        app.add_guide(Guide::horizontal(50.0));
        let on_line = Point::new(25.0, 50.0);
        assert_eq!(app.hit_test(on_line), Some(id));
        assert!(!app.guide_wins_press(on_line));
        assert!(app.guide_wins_press(Point::new(70.0, 50.0)));
        // Just beside the line, where the guideline is still picked, the
        // line wins too.
        let tol = GUIDE_PICK_PX / app.view.zoom.max(1e-6) as f64;
        assert!(!app.guide_wins_press(Point::new(25.0, 50.0 + tol * 0.9)));
        // With the guideline in rotate mode, the line still takes a click
        // away from the handles and centre.
        app.select(Vec::new());
        assert!(app.click_guide(Point::new(70.0, 50.0), false));
        assert!(app.click_guide(Point::new(70.0, 50.0), false));
        assert!(app.guide_rotate.is_some());
        assert!(!app.guide_wins_press(on_line));
    }

    /// keeping its distance from it (#1850).
    #[test]
    fn a_guides_rotation_centre_drags_and_snaps_to_a_node() {
        let mut app = app();
        app.snap.objects = true;
        app.settings.snap.threshold_px = 3.0;
        app.view.zoom = 1.0;
        app.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(100.0, 100.0, 140.0, 120.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a rectangle");
        app.select(Vec::new());
        app.add_guide(Guide::horizontal(50.0));
        let p = Point::new(30.0, 50.0);
        assert!(app.click_guide(p, false));
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        // The centre dragged near the rectangle's corner lands on it.
        assert!(app.press_guide(p, false));
        app.drag_guide_to(Point::new(101.5, 98.5));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        assert_eq!(app.guide_pivot, Point::new(100.0, 100.0));
        // The guideline stays where it was, in rotate mode, no undo step.
        assert_eq!(app.page_guides()[0].line, GuideLine::Horizontal { y: 50.0 });
        assert_eq!(app.guide_rotate, Some(0));
        let (_, pivot, handles) = app.guide_rotate_handles().expect("handles");
        assert_eq!(pivot, Point::new(100.0, 100.0));
        // A click on the centre, off the guideline now, keeps the handles.
        assert!(app.click_guide(pivot, false));
        assert_eq!(app.guide_rotate, Some(0));
        assert_eq!(app.selected_guides, vec![0]);
        // Turned a quarter: the line keeps its 50 mm from the centre.
        assert!(app.press_guide(handles[0], false));
        app.drag_guide_to(pivot + Vec2::new(0.0, 30.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        let line = app.page_guides()[0].line;
        assert!(
            matches!(line, GuideLine::Vertical { x } if (x - 150.0).abs() < 1e-9),
            "{line:?}"
        );
    }

    /// #1385: the Guidelines docker's Clear, colour and style leave a
    /// locked guideline as it is.
    #[test]
    fn clear_colour_and_style_leave_locked_guides_alone() {
        use crate::ui::layout_options::GuideKind;
        use tracedraw_core::document::GuideStyle;
        let mut app = app();
        app.add_guide(Guide::vertical(10.0));
        app.add_guide(Guide::vertical(20.0));
        app.add_guide(Guide::horizontal(30.0));
        app.set_guides_locked(&[1], true);
        let locked = app.page_guides()[1].clone();
        app.select_all_guides();
        let red = tracedraw_core::Color::rgb8(255, 0, 0);
        assert!(app.edit_selected_guides("Guideline Color", |g| g.color = Some(red)));
        let style = GuideStyle::ALL
            .into_iter()
            .find(|s| *s != locked.style)
            .expect("another style");
        assert!(app.edit_selected_guides("Guideline Style", |g| g.style = style));
        let g = app.page_guides();
        assert_eq!(g[1], locked);
        assert_eq!(g[0].color, Some(red));
        assert_eq!(g[2].style, style);
        // Only the locked one selected: nothing changes, no undo step.
        app.selected_guides = vec![1];
        let steps = app.engine.history_labels().0.len();
        assert!(!app.edit_selected_guides("Guideline Color", |g| g.color = None));
        assert_eq!(app.engine.history_labels().0.len(), steps);
        assert_eq!(app.page_guides()[1], locked);
        // Clear takes the unlocked verticals, the locked one stays.
        app.clear_guides_of_kind(GuideKind::Vertical);
        let g = app.page_guides();
        assert_eq!(g.len(), 2);
        assert!(g.contains(&locked));
        // Only the locked vertical left: Clear changes nothing.
        app.clear_guides_of_kind(GuideKind::Vertical);
        assert_eq!(app.page_guides().len(), 2);
    }

    #[test]
    fn locked_guide_shows_no_rotation_handles() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        let p = Point::new(30.0, 50.0);
        // Locked before the clicks: the second click does not rotate.
        app.set_guides_locked(&[0], true);
        assert!(app.click_guide(p, false));
        assert!(app.click_guide(p, false));
        assert_eq!(app.selected_guides, vec![0]);
        assert_eq!(app.guide_rotate, None);
        assert!(app.guide_rotate_handles().is_none());
        assert!(!app.guide_rotate_handle_at(p));
        // Locked while the handles are showing: they go away.
        app.set_guides_locked(&[0], false);
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        app.set_guides_locked(&[0], true);
        assert_eq!(app.guide_rotate, None);
        assert!(app.guide_rotate_handles().is_none());
        // Unlocked again: rotation works as before.
        app.set_guides_locked(&[0], false);
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        assert!(app.guide_rotate_handles().is_some());
    }

    #[test]
    fn preset_lines_cover_margins_columns_and_grids() {
        let cols = GuidePreset::Columns {
            count: 3,
            gutter: 10.0,
        }
        .lines(Size::new(120.0, 100.0));
        // Three 33.33 mm columns with two 10 mm gutters: four inner lines.
        assert_eq!(cols.len(), 4);
        assert!(matches!(cols[0], GuideLine::Vertical { x } if (x - 100.0 / 3.0).abs() < 1e-9));
        let margins = GuidePreset::Margins {
            top: 5.0,
            bottom: 6.0,
            left: 7.0,
            right: 8.0,
        }
        .lines(Size::new(100.0, 50.0));
        assert!(margins.contains(&GuideLine::Horizontal { y: 45.0 }));
        assert!(margins.contains(&GuideLine::Vertical { x: 92.0 }));
        let grid = GuidePreset::Grid {
            rows: 2,
            columns: 4,
        }
        .lines(Size::new(100.0, 50.0));
        assert_eq!(grid.len(), 5 + 3);
        assert!(grid.contains(&GuideLine::Horizontal { y: 25.0 }));
    }

    /// A modular grid: fields with gutters between them, inside an area
    /// (the margins); with no gutters it is the even grid of before.
    #[test]
    fn a_modular_grid_has_gutters_between_its_fields() {
        use tracedraw_core::geometry::Rect;
        let even = modular_grid_lines(Rect::new(0.0, 0.0, 100.0, 50.0), 2, 4, 0.0, 0.0);
        let mut before = GuidePreset::Grid {
            rows: 2,
            columns: 4,
        }
        .lines(Size::new(100.0, 50.0));
        let key = |l: &GuideLine| match l {
            GuideLine::Vertical { x } => (0, (x * 1e6).round() as i64),
            GuideLine::Horizontal { y } => (1, (y * 1e6).round() as i64),
            _ => (2, 0),
        };
        let mut now = even.clone();
        before.sort_by_key(key);
        now.sort_by_key(key);
        assert_eq!(now, before);
        // 3 columns in 10..190 with 6 mm gutters: fields of 56.
        let m = modular_grid_lines(Rect::new(10.0, 20.0, 190.0, 280.0), 2, 3, 4.0, 6.0);
        let xs: Vec<f64> = m
            .iter()
            .filter_map(|l| match l {
                GuideLine::Vertical { x } => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(xs, vec![10.0, 66.0, 72.0, 128.0, 134.0, 190.0]);
        // 2 rows in 20..280 with a 4 mm gutter, from the top: 280, 152,
        // 148, 20.
        let ys: Vec<f64> = m
            .iter()
            .filter_map(|l| match l {
                GuideLine::Horizontal { y } => Some(*y),
                _ => None,
            })
            .collect();
        assert_eq!(ys, vec![280.0, 152.0, 148.0, 20.0]);
        // A gutter too wide for the area is held to it; nothing breaks.
        let wide = modular_grid_lines(Rect::new(0.0, 0.0, 10.0, 10.0), 3, 3, 1e9, f64::NAN);
        assert!(!wide.is_empty());
    }

    /// The Transformations docker turns a guideline in rotate mode about
    /// its centre moved on the canvas, not about a point of the guideline
    /// at the page's middle height (#2335).
    #[test]
    fn the_docker_turns_a_guideline_about_its_moved_centre() {
        let mut app = app();
        app.add_guide(Guide::vertical(100.0));
        app.select(Vec::new());
        // Rotate mode, the centre dragged up the guideline (#2335).
        let p = Point::new(100.0, 150.0);
        assert!(app.click_guide(p, false));
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        assert!(app.press_guide(p, false));
        app.drag_guide_to(Point::new(100.0, 40.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        let centre = app.guide_pivot;
        assert!((centre.y - 40.0).abs() < 1.0, "{centre:?}");
        assert!((app.page_rect().center().y - centre.y).abs() > 20.0);
        // The docker: 45 degrees, one copy, Relative centre on.
        app.transform = Default::default();
        app.transform.tab = crate::app::TransformTab::Rotate;
        app.transform.angle = 45.0;
        app.transform.copies = 1;
        assert!(app.transform.relative_center);
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].line, GuideLine::Vertical { x: 100.0 });
        // The copy crosses the original at the centre, turned 45 degrees.
        assert!(g[1].line.distance(centre).abs() < 1e-6, "{:?}", g[1].line);
        assert!(
            (g[1].line.angle() - 45.0).abs() < 1e-6 || (g[1].line.angle() - 135.0).abs() < 1e-6,
            "{:?}",
            g[1].line
        );
        // Applied again, the next one turns about the same point.
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert_eq!(g.len(), 3);
        assert!(g[2].line.distance(centre).abs() < 1e-6, "{:?}", g[2].line);
    }

    /// A guideline whose centre of rotation was moved keeps it once it is
    /// deselected: selected again, alone or back in rotate mode, the
    /// Transformations docker turns it about that centre, not about the
    /// page's middle or where it was clicked again (#2335, khad96's video).
    #[test]
    fn a_guideline_keeps_its_moved_centre_once_deselected() {
        let mut app = app();
        app.add_guide(Guide::vertical(100.0));
        app.select(Vec::new());
        let p = Point::new(100.0, 150.0);
        assert!(app.click_guide(p, false));
        assert!(app.click_guide(p, false));
        assert_eq!(app.guide_rotate, Some(0));
        assert!(app.press_guide(p, false));
        app.drag_guide_to(Point::new(100.0, 40.0));
        app.finish_guide_move(egui::pos2(100.0, 100.0));
        let centre = app.guide_pivot;
        assert!((centre.y - 40.0).abs() < 1.0, "{centre:?}");
        // Deselected (a click on an empty spot), then selected again
        // with one click: no rotation handles, the centre kept.
        app.deselect_guides();
        assert!(app.selected_guides.is_empty());
        assert_eq!(app.guide_rotation_center(), None);
        let q = Point::new(100.0, 180.0);
        assert!(app.click_guide(q, false));
        assert_eq!(app.selected_guides, vec![0]);
        assert_eq!(app.guide_rotate, None);
        assert_eq!(app.guide_rotation_center(), Some(centre));
        app.transform = Default::default();
        app.transform.tab = crate::app::TransformTab::Rotate;
        app.transform.angle = 45.0;
        app.transform.copies = 1;
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert_eq!(g.len(), 2);
        assert!(g[1].line.distance(centre).abs() < 1e-6, "{:?}", g[1].line);
        // Back in rotate mode with a click elsewhere on it: the handles
        // come back about the same centre.
        app.deselect_guides();
        assert!(app.click_guide(q, false));
        assert!(app.click_guide(q, false));
        assert_eq!(app.guide_rotate, Some(0));
        assert_eq!(app.guide_pivot, centre);
        // A guideline never given a centre has none out of rotate mode.
        app.add_guide(Guide::horizontal(70.0));
        app.deselect_guides();
        assert!(app.click_guide(Point::new(30.0, 70.0), false));
        assert_eq!(app.guide_rotation_center(), None);
    }

    /// Several selected guidelines move together; a right click during
    /// the drag leaves copies; Duplicate copies them; Clear empties a
    /// type (#376).
    /// Copy and Paste of selected guidelines (no objects selected) puts
    /// copies where they were, selected, in one undo step; Cut removes
    /// them; the Transformations docker moves, turns and copies them; the
    /// duplicate offset is the document's (#376).
    #[test]
    fn guidelines_copy_paste_in_place_and_take_the_transformations_docker() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        app.add_guide(Guide::vertical(200.0));
        app.add_guide(Guide::from(GuideLine::Angled {
            x: 10.0,
            y: 10.0,
            angle: 30.0,
        }));
        app.select(Vec::new());
        app.selected_guides = vec![0, 2];
        app.copy_with_system();
        assert_eq!(
            app.status,
            crate::i18n::trf("status.guides_copied", &[("n", "2")])
        );
        let depth = app.engine.history_labels().0.len();
        app.paste();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let g = app.page_guides();
        assert_eq!(g.len(), 5);
        assert_eq!(g[3].line, g[0].line, "in the same place");
        assert_eq!(g[4].line, g[2].line);
        assert_eq!(app.selected_guides, vec![3, 4]);
        // Cut takes the pasted ones away; Paste brings them back.
        app.cut();
        assert_eq!(app.page_guides().len(), 3);
        app.paste();
        assert_eq!(app.page_guides().len(), 5);
        app.undo();
        app.undo();
        app.undo();
        assert_eq!(app.page_guides().len(), 3);
        // The docker: moved 10 right and 5 up.
        app.selected_guides = vec![0, 1];
        app.transform = Default::default();
        app.transform.position = [10.0, 5.0];
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert_eq!(g[0].line, GuideLine::Horizontal { y: 55.0 });
        assert_eq!(g[1].line, GuideLine::Vertical { x: 210.0 });
        // Turned 90 degrees about their box's centre: the horizontal one
        // becomes vertical and the vertical one horizontal.
        app.transform.tab = crate::app::TransformTab::Rotate;
        app.transform.angle = 90.0;
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert!(
            matches!(g[0].line, GuideLine::Vertical { .. }),
            "{:?}",
            g[0].line
        );
        assert!(
            matches!(g[1].line, GuideLine::Horizontal { .. }),
            "{:?}",
            g[1].line
        );
        // Two copies, each 20 further right, the last ones selected.
        app.undo();
        app.transform.tab = crate::app::TransformTab::Position;
        app.transform.position = [20.0, 0.0];
        app.transform.copies = 2;
        app.selected_guides = vec![1];
        crate::ui::transform_docker::apply(&mut app);
        let g = app.page_guides();
        assert_eq!(g.len(), 5);
        assert_eq!(g[4].line, GuideLine::Vertical { x: 250.0 });
        assert_eq!(app.selected_guides, vec![4]);
        // An angled one keeps its angle when moved.
        let angled = transformed_line(
            GuideLine::Angled {
                x: 0.0,
                y: 0.0,
                angle: 30.0,
            },
            Affine::translate((5.0, 0.0)),
            Point::ZERO,
        );
        match angled {
            GuideLine::Angled { x, angle, .. } => {
                assert!((x - 5.0).abs() < 1e-9 && (angle - 30.0).abs() < 1e-9)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn selected_guidelines_move_copy_duplicate_and_clear_together() {
        let mut app = app();
        app.add_guide(Guide::horizontal(50.0));
        app.add_guide(Guide {
            ..Guide::from(GuideLine::Angled {
                x: 10.0,
                y: 10.0,
                angle: 30.0,
            })
        });
        app.add_guide(Guide::vertical(200.0));
        app.selected_guides = vec![0, 1];
        let inside = egui::pos2(100.0, 100.0);
        // Pressed on the horizontal one, both go.
        assert!(app.press_guide(Point::new(30.0, 50.0), false));
        assert_eq!(app.selected_guides, vec![0, 1]);
        app.drag_guide_to(Point::new(37.0, 61.0));
        assert_eq!(app.guide_drag_moves().len(), 2);
        app.finish_guide_move(inside);
        let gs = app.page_guides();
        let GuideLine::Horizontal { y } = gs[0].line else {
            panic!("horizontal");
        };
        let dy = y - 50.0;
        assert!(dy.abs() > 1.0, "{gs:?}");
        let GuideLine::Angled { x: ax, y: ay, .. } = gs[1].line else {
            panic!("angled");
        };
        assert!(
            (ay - 10.0 - dy).abs() < 1e-9 && (ax - 17.0).abs() < 1e-9,
            "{gs:?}"
        );
        assert_eq!(gs[2].line, GuideLine::Vertical { x: 200.0 });
        // One undo puts both back.
        app.undo();
        assert_eq!(app.page_guides()[0].line, GuideLine::Horizontal { y: 50.0 });
        // A right click during the drag: copies, the originals stay.
        app.selected_guides = vec![0, 1];
        assert!(app.press_guide(Point::new(30.0, 50.0), false));
        app.drag_guide_to(Point::new(30.0, 70.0));
        app.drag_copy = true;
        app.finish_guide_move(inside);
        let gs = app.page_guides();
        assert_eq!(gs.len(), 5);
        assert_eq!(gs[0].line, GuideLine::Horizontal { y: 50.0 });
        assert_eq!(app.selected_guides, vec![3, 4]);
        assert!(!app.drag_copy);
        // Duplicate with guidelines (and no objects) selected.
        app.select(Vec::new());
        app.selected_guides = vec![2];
        app.duplicate_offset = Vec2::new(5.0, 5.0);
        app.duplicate();
        let gs = app.page_guides();
        assert_eq!(gs.len(), 6);
        assert_eq!(gs[5].line, GuideLine::Vertical { x: 205.0 });
        assert_eq!(app.selected_guides, vec![5]);
        // Clear the vertical ones: one step.
        app.clear_guides_of_kind(crate::ui::layout_options::GuideKind::Vertical);
        assert!(app
            .page_guides()
            .iter()
            .all(|g| !matches!(g.line, GuideLine::Vertical { .. })));
        app.undo();
        assert_eq!(app.page_guides().len(), 6);
    }

    /// Duplicate a guideline (none of an offset at first: on top of it),
    /// move the copy and each next Duplicate moves a new copy as far
    /// again; turn a copy about a point and each next one turns about it
    /// as much again. Deselected, Duplicate takes the offset again (#1494).
    #[test]
    fn duplicating_guidelines_repeats_their_move_and_turn() {
        let mut app = app();
        assert_eq!(app.duplicate_offset, Vec2::ZERO);
        app.set_guides(vec![Guide::horizontal(50.0)], "Add");
        app.selected_guides = vec![0];
        app.duplicate();
        assert_eq!(app.page_guides()[1].line, GuideLine::Horizontal { y: 50.0 });
        assert_eq!(app.selected_guides, vec![1]);
        // Moved 10 mm: each next copy 10 mm further.
        app.transform_selected_guides(Affine::translate((0.0, 10.0)), 0, "Move");
        app.forget_duplicate_unless_selected();
        app.duplicate();
        app.forget_duplicate_unless_selected();
        app.duplicate();
        let ys: Vec<GuideLine> = app.page_guides().iter().map(|g| g.line).collect();
        assert_eq!(
            ys,
            vec![
                GuideLine::Horizontal { y: 50.0 },
                GuideLine::Horizontal { y: 60.0 },
                GuideLine::Horizontal { y: 70.0 },
                GuideLine::Horizontal { y: 80.0 },
            ]
        );
        // Deselected: the offset (none) again, also with the copy picked.
        app.deselect_guides();
        app.forget_duplicate_unless_selected();
        app.selected_guides = vec![3];
        app.duplicate();
        assert_eq!(app.page_guides()[4].line, GuideLine::Horizontal { y: 80.0 });
        // A copy turned 30 degrees about (20, 80): each next copy turns
        // about the same point.
        let pivot = Point::new(20.0, 80.0);
        let turn = Affine::translate(pivot.to_vec2())
            * Affine::rotate(30f64.to_radians())
            * Affine::translate(-pivot.to_vec2());
        app.transform_selected_guides(turn, 0, "Rotate");
        app.forget_duplicate_unless_selected();
        app.duplicate();
        let last = app.page_guides().last().map(|g| g.line).expect("copy");
        let GuideLine::Angled { x, y, angle } = last else {
            panic!("{last:?}");
        };
        assert!((angle - 60.0).abs() < 1e-6, "{angle}");
        // Through the pivot.
        let off =
            (y - pivot.y) * 60f64.to_radians().cos() - (x - pivot.x) * 60f64.to_radians().sin();
        assert!(off.abs() < 1e-6, "{last:?}");
        // Another one: a vertical guideline (90 degrees).
        app.forget_duplicate_unless_selected();
        app.duplicate();
        let last = app.page_guides().last().map(|g| g.line).expect("copy");
        assert!(
            matches!(last, GuideLine::Vertical { x } if (x - 20.0).abs() < 1e-6),
            "{last:?}"
        );
    }
}
