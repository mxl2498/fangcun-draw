//! Master pages (#4733): A-Master, B-Master, ... each a set of master
//! layers that shows only on the pages it is applied to, with a layer
//! for left and one for right pages when the pages face each other. They
//! are made, renamed, applied and edited from the top of the Pages panel
//! and from the right-click menu of the page tabs; the pages show their
//! master page's letter. A master page is live: whatever is drawn on its
//! layers shows at once on every page it is applied to.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::btn_icons::IconUi;
use crate::ui::tips::RichTip;
use tracedraw_core::spreads::PageSide;
use tracedraw_core::{Command, Document, MasterPage, MasterScope, PageId};

/// The next free prefix: A to Z, then AA, AB, ...
pub fn next_prefix(doc: &Document) -> String {
    let taken = |p: &str| doc.metadata.master_pages.iter().any(|m| m.prefix == p);
    let letters = (b'A'..=b'Z').map(|c| (c as char).to_string());
    letters
        .clone()
        .chain(letters.clone().flat_map(|a| letters.clone().map(move |b| format!("{a}{b}"))))
        .find(|p| !taken(p))
        .unwrap_or_else(|| format!("M{}", doc.metadata.master_pages.len() + 1))
}

/// The layers of master page `m` that show on pages of `side`: those
/// for every page and those for that side (with facing pages).
pub fn side_layers(doc: &Document, m: &MasterPage, side: PageSide) -> Vec<tracedraw_core::Layer> {
    let right = tracedraw_core::command::right_scope(doc.metadata.facing_start);
    m.layers
        .iter()
        .filter_map(|id| doc.master.iter().find(|l| l.id == *id))
        .filter(|l| match l.scope {
            MasterScope::All => true,
            s => (s == right) == (side == PageSide::Right),
        })
        .cloned()
        .collect()
}

/// Whether master page `m` has a layer for left pages apart from one for
/// right pages: it is shown as a spread.
pub fn is_facing(doc: &Document, m: &MasterPage) -> bool {
    m.layers
        .iter()
        .filter_map(|id| doc.master.iter().find(|l| l.id == *id))
        .any(|l| l.scope != MasterScope::All)
}

impl App {
    /// A new master page with the next free letter (#4733): with facing
    /// pages a layer for left and one for right pages, else one layer;
    /// `based_on` copies another master page's objects. The first master
    /// page of a drawing is applied to every page. One undo step.
    pub fn new_master_page(&mut self, based_on: Option<String>) -> Option<String> {
        let doc = self.doc();
        let prefix = next_prefix(doc);
        let first = doc.metadata.master_pages.is_empty();
        let mut cmds = vec![Command::AddMasterPage {
            prefix: prefix.clone(),
            name: "Master".into(),
            facing: doc.metadata.facing_pages,
            based_on,
        }];
        if first {
            cmds.push(Command::ApplyMasterPage {
                pages: doc.pages.iter().map(|p| p.id).collect(),
                prefix: Some(prefix.clone()),
            });
        }
        match self.engine.run_batch("New Master Page", &cmds) {
            Ok(_) => Some(prefix),
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }

    /// Apply master page `prefix` (`None`: none) to `pages`.
    pub fn apply_master_page(&mut self, pages: Vec<PageId>, prefix: Option<String>) {
        if pages.is_empty() {
            return;
        }
        let n = pages.len();
        let label = prefix.clone();
        self.run(Command::ApplyMasterPage { pages, prefix });
        self.status = match label {
            Some(p) => trf("pages.master_applied", &[("m", &p), ("n", &n.to_string())]),
            None => trf("pages.master_removed", &[("n", &n.to_string())]),
        };
    }

    /// Apply master page `prefix` to the pages of `range` ("1-4, 7"),
    /// or say the range names no page.
    pub fn apply_master_to_range(&mut self, prefix: Option<String>, range: &str) {
        let doc = self.doc();
        let pages: Vec<PageId> = tracedraw_core::document::parse_page_range(range, doc.pages.len())
            .into_iter()
            .map(|i| doc.pages[i].id)
            .collect();
        if pages.is_empty() {
            self.status = tr("pages.master_bad_range");
            return;
        }
        self.apply_master_page(pages, prefix);
    }

    /// Edit master page `prefix` (#4733): go to the first page it is
    /// applied to and make its layer for that page the active layer, so
    /// what is drawn goes onto the master page and shows on all its pages.
    pub fn edit_master_page(&mut self, prefix: &str) {
        let doc = self.doc();
        let Some(m) = doc.metadata.master_pages.iter().find(|m| m.prefix == prefix) else {
            return;
        };
        let current = self.page_index();
        let shows = |i: usize| doc.pages.get(i).is_some_and(|p| m.pages.contains(&p.id));
        let Some(index) = shows(current)
            .then_some(current)
            .or_else(|| (0..doc.pages.len()).find(|i| shows(*i)))
        else {
            self.status = trf("pages.master_not_applied", &[("m", &m.title())]);
            return;
        };
        let side = tracedraw_core::spreads::side_of(index, doc.metadata.facing_start);
        let layer = side_layers(doc, m, side).last().map(|l| l.id);
        if index != current {
            self.goto_page(index);
        }
        if let Some(id) = layer {
            self.picked_layer = Some(id);
            self.status = trf("pages.master_editing", &[("m", prefix)]);
        }
    }

    /// The prefix of the master page on page `id`, for the page tabs and
    /// the Pages panel.
    pub fn master_prefix_of(&self, id: PageId) -> Option<String> {
        self.doc().master_page_on(id).map(|m| m.prefix.clone())
    }
}

/// What the master page part of the Pages panel remembers between
/// frames.
#[derive(Debug, Clone, Default)]
struct MasterUi {
    chosen: Option<String>,
    range: String,
    rename_prefix: String,
    rename_name: String,
}

const THUMB: f32 = 40.0;

/// A master page's miniature for one side: its layers alone on a sheet
/// the size of the first page, drawn again when the drawing changes.
fn master_thumb(
    ui: &egui::Ui,
    doc: &Document,
    revision: u64,
    m: &MasterPage,
    side: PageSide,
) -> Option<(egui::TextureId, egui::Vec2)> {
    #[derive(Clone)]
    struct Cached {
        revision: u64,
        texture: Option<egui::TextureHandle>,
        size: egui::Vec2,
    }
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (THUMB * ppp).round().clamp(8.0, 512.0) as u32;
    let id = egui::Id::new(("master_thumb", m.layers.clone(), side == PageSide::Left, px));
    let cached: Option<Cached> = ctx.data(|d| d.get_temp(id));
    if let Some(c) = cached.as_ref().filter(|c| c.revision == revision) {
        return c.texture.as_ref().map(|t| (t.id(), c.size));
    }
    let size = doc.pages.first()?.size;
    let mut d = Document::new("master", size);
    d.pages[0].layers = side_layers(doc, m, side);
    d.master.clear();
    d.symbols = doc.symbols.clone();
    d.color_styles = doc.color_styles.clone();
    d.object_styles = doc.object_styles.clone();
    d.fonts = doc.fonts.clone();
    let longer = size.width.max(size.height);
    let dpi = (px as f64 / longer.max(1.0) * 25.4).max(1.0);
    let page = d.pages[0].id;
    let thumb = match tracedraw_render::render_page_image(&d, page, dpi) {
        Some(pm) => {
            let image = egui::ColorImage::from_rgba_premultiplied(
                [pm.width() as usize, pm.height() as usize],
                pm.data(),
            );
            let texture = ctx.load_texture(
                format!("master_thumb_{}_{px}", m.prefix),
                image,
                egui::TextureOptions::LINEAR,
            );
            Cached {
                revision,
                texture: Some(texture),
                size: egui::vec2(pm.width() as f32, pm.height() as f32) / ppp,
            }
        }
        None => Cached {
            revision,
            texture: None,
            size: egui::Vec2::ZERO,
        },
    };
    ctx.data_mut(|d| d.insert_temp(id, thumb.clone()));
    thumb.texture.map(|t| (t.id(), thumb.size))
}

/// The master pages at the top of the Pages panel (#4733): each one as a
/// miniature (two pages side by side for facing pages) with its name and
/// how many pages use it; New, Duplicate, Delete; for the chosen one,
/// its name, Edit, and Apply to the current page or to pages typed in.
pub fn master_section(app: &mut App, ui: &mut egui::Ui) {
    let state_id = egui::Id::new("pages_master_ui");
    let mut st: MasterUi = ui.data(|d| d.get_temp(state_id)).unwrap_or_default();
    let masters = app.doc().metadata.master_pages.clone();
    if st.chosen.as_ref().is_some_and(|c| !masters.iter().any(|m| &m.prefix == c)) {
        st.chosen = None;
    }
    egui::CollapsingHeader::new(egui::RichText::new(tr("pages.masters")).strong())
        .id_salt("pages_masters")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .ibutton("pages.master_new")
                    .rich_tip(crate::ui::tips::keyed("pages.master_new"))
                    .clicked()
                {
                    if let Some(p) = app.new_master_page(None) {
                        st.chosen = Some(p);
                    }
                }
                let chosen = st.chosen.clone();
                if ui
                    .add_enabled(
                        chosen.is_some(),
                        crate::ui::btn_icons::Ib::new("pages.master_duplicate"),
                    )
                    .rich_tip(crate::ui::tips::keyed("pages.master_duplicate"))
                    .clicked()
                {
                    if let Some(p) = app.new_master_page(chosen.clone()) {
                        st.chosen = Some(p);
                    }
                }
                if ui
                    .add_enabled(
                        chosen.is_some(),
                        crate::ui::btn_icons::Ib::new("pages.master_delete"),
                    )
                    .rich_tip(crate::ui::tips::keyed("pages.master_delete"))
                    .clicked()
                {
                    if let Some(prefix) = chosen {
                        app.run(Command::DeleteMasterPage { prefix });
                        st.chosen = None;
                    }
                }
            });
            if masters.is_empty() {
                ui.weak(tr("pages.masters_none"));
            }
            let revision = app.engine.revision();
            for m in &masters {
                let picked = st.chosen.as_deref() == Some(m.prefix.as_str());
                ui.horizontal(|ui| {
                    let facing = is_facing(app.doc(), m);
                    let sides: &[PageSide] = if facing {
                        &[PageSide::Left, PageSide::Right]
                    } else {
                        &[PageSide::Right]
                    };
                    let size = app.doc().pages[0].size;
                    let w = THUMB * sides.len() as f32;
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(w, THUMB), egui::Sense::click());
                    if picked {
                        ui.painter()
                            .rect_filled(r.expand(2.0), 2.0, crate::theme::Tokens::tool_active());
                    }
                    for (k, side) in sides.iter().enumerate() {
                        let cell = egui::Rect::from_min_size(
                            r.min + egui::vec2(THUMB * k as f32, 0.0),
                            egui::vec2(THUMB, THUMB),
                        );
                        let thumb = master_thumb(ui, app.doc(), revision, m, *side);
                        crate::ui::preview::paint_page_thumb(ui, cell.shrink(1.0), thumb, size);
                    }
                    let count = m.pages.len();
                    let label = format!("{}  ({})", m.title(), count);
                    let tip = || tr("pages.master_row_tip");
                    let double = resp.double_clicked();
                    if resp.rich_tip_with(tip).clicked()
                        || ui.selectable_label(picked, label).rich_tip_with(tip).clicked()
                    {
                        st.chosen = Some(m.prefix.clone());
                        st.rename_prefix = m.prefix.clone();
                        st.rename_name = m.name.clone();
                    }
                    if double {
                        app.edit_master_page(&m.prefix);
                    }
                });
            }
            let Some(m) = st
                .chosen
                .as_ref()
                .and_then(|c| masters.iter().find(|m| &m.prefix == c))
                .cloned()
            else {
                return;
            };
            ui.separator();
            egui::Grid::new("pages_master_grid").num_columns(2).show(ui, |ui| {
                ui.label(tr("pages.master_prefix"));
                let a = ui.add(egui::TextEdit::singleline(&mut st.rename_prefix).desired_width(40.0));
                ui.end_row();
                ui.label(tr("pages.master_name"));
                let b = ui.add(egui::TextEdit::singleline(&mut st.rename_name).desired_width(120.0));
                ui.end_row();
                let done = (a.lost_focus() || b.lost_focus())
                    && (st.rename_prefix.trim() != m.prefix || st.rename_name != m.name);
                if done {
                    let new_prefix = st.rename_prefix.trim().to_string();
                    if let Err(e) = app.engine.run(&Command::RenameMasterPage {
                        prefix: m.prefix.clone(),
                        new_prefix: new_prefix.clone(),
                        name: st.rename_name.clone(),
                    }) {
                        app.status = e.to_string();
                        st.rename_prefix = m.prefix.clone();
                    } else {
                        st.chosen = Some(new_prefix);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .ibutton("pages.master_edit")
                    .rich_tip(crate::ui::tips::keyed("pages.master_edit"))
                    .clicked()
                {
                    app.edit_master_page(&m.prefix);
                }
                if ui
                    .ibutton("pages.master_apply_current")
                    .rich_tip(crate::ui::tips::keyed("pages.master_apply_current"))
                    .clicked()
                {
                    app.apply_master_page(vec![app.page], Some(m.prefix.clone()));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("pages.master_apply_pages"));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.range)
                        .hint_text("1-4, 7")
                        .desired_width(80.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui
                    .ibutton("pages.master_apply")
                    .rich_tip(crate::ui::tips::keyed("pages.master_apply"))
                    .clicked()
                    || enter
                {
                    app.apply_master_to_range(Some(m.prefix.clone()), &st.range);
                }
            });
        })
        .header_response
        .rich_tip(crate::ui::tips::keyed("menu.layout.master_pages"));
    ui.data_mut(|d| d.insert_temp(state_id, st));
}

/// The rows of the Master Page submenu of the page's right-click menu
/// (#4733): None and every master page, the page's own ticked, applied
/// to the page; then New Master Page, made and applied to it.
pub fn master_menu_items(app: &mut App, ui: &mut egui::Ui, page: PageId, close: &mut bool) {
    let masters: Vec<(String, String)> = app
        .doc()
        .metadata
        .master_pages
        .iter()
        .map(|m| (m.prefix.clone(), m.title()))
        .collect();
    let current = app.master_prefix_of(page);
    let mut chosen: Option<Option<String>> = None;
    if ui
        .selectable_label(current.is_none(), tr("pages.master_none"))
        .clicked()
    {
        chosen = Some(None);
    }
    for (prefix, title) in masters {
        if ui
            .selectable_label(current.as_deref() == Some(prefix.as_str()), title)
            .clicked()
        {
            chosen = Some(Some(prefix));
        }
    }
    crate::ui::menus::sep(ui);
    if crate::ui::menus::item(ui, "pages.master_new_menu", "", true) {
        if let Some(p) = app.new_master_page(None) {
            chosen = Some(Some(p));
        }
    }
    if let Some(prefix) = chosen {
        if app.master_prefix_of(page) != prefix {
            app.apply_master_page(vec![page], prefix);
        }
        *close = true;
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::Size;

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

    /// The first master page goes on every page, the next one on none;
    /// a range applies one to some pages; Edit goes to a page of it and
    /// draws on its layer for that side.
    #[test]
    fn master_pages_are_made_applied_and_edited() {
        let mut app = app_with_pages(4);
        app.run(Command::SetMetadata {
            metadata: tracedraw_core::document::Metadata {
                facing_pages: true,
                ..app.doc().metadata.clone()
            },
        });
        assert_eq!(app.new_master_page(None).as_deref(), Some("A"));
        assert_eq!(app.doc().metadata.master_pages[0].pages.len(), 4);
        assert_eq!(app.new_master_page(Some("A".into())).as_deref(), Some("B"));
        assert!(app.doc().metadata.master_pages[1].pages.is_empty());
        assert_eq!(app.doc().metadata.master_pages[1].layers.len(), 2);
        app.apply_master_to_range(Some("B".into()), "2-3");
        let ids: Vec<PageId> = app.doc().pages.iter().map(|p| p.id).collect();
        assert_eq!(app.master_prefix_of(ids[0]).as_deref(), Some("A"));
        assert_eq!(app.master_prefix_of(ids[1]).as_deref(), Some("B"));
        assert_eq!(app.master_prefix_of(ids[2]).as_deref(), Some("B"));
        assert_eq!(app.master_prefix_of(ids[3]).as_deref(), Some("A"));
        app.apply_master_to_range(Some("B".into()), "x");
        assert_eq!(app.status, tr("pages.master_bad_range"));

        app.goto_page(0);
        app.edit_master_page("B");
        assert_eq!(app.page_index(), 1);
        let b = app.doc().metadata.master_pages[1].clone();
        let layer = app.picked_layer.expect("a master layer is active");
        assert!(b.layers.contains(&layer));
        // Page 2 is a left page: its layer is the left one.
        let name = app.doc().master.iter().find(|l| l.id == layer).unwrap().name.clone();
        assert_eq!(name, "B-Master (left)");
        // What is drawn there shows on page 2, not on page 1.
        let page2 = app.doc().layers_for_page(ids[1]).unwrap().iter().any(|l| l.id == layer);
        let page1 = app.doc().layers_for_page(ids[0]).unwrap().iter().any(|l| l.id == layer);
        assert!(page2 && !page1);
    }

    #[test]
    fn prefixes_run_from_a_to_z_then_aa() {
        let mut doc = Document::new("t", Size::new(10.0, 10.0));
        assert_eq!(next_prefix(&doc), "A");
        for c in b'A'..=b'Z' {
            doc.metadata.master_pages.push(MasterPage {
                prefix: (c as char).to_string(),
                ..MasterPage::default()
            });
        }
        assert_eq!(next_prefix(&doc), "AA");
    }
}
