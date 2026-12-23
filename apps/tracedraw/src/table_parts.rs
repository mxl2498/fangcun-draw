//! A table in parts (#4691): split a table at a row into two tables
//! that move on their own, attach the parts back into one table, and
//! flow a long table onto the next pages, repeating its header rows on
//! top of each part. The parts of one table carry a `table_part` entry
//! in their object data, "chain/index/header", so they know each other
//! wherever they are; the link between them is drawn only while one of
//! them is selected.

use crate::app::App;
use crate::i18n::tr;
use tracedraw_core::geometry::{Affine, Point};
use tracedraw_core::{Command, Shape, ShapeId, ShapeKind, Table};

/// The object data key of a table part.
pub const PART_KEY: &str = "table_part";

/// The gap below a part when a table is split on the page, in mm.
pub const SPLIT_GAP: f64 = 8.0;

/// The page margin used to flow a table when the document has none, in
/// mm.
pub const FLOW_MARGIN: f64 = 10.0;

/// Where a part belongs: its table (`chain`), its place in it from 0,
/// and how many header rows it repeats on top (0 for the first part).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub chain: String,
    pub index: u32,
    pub header: u32,
}

impl Part {
    pub fn of(s: &Shape) -> Option<Part> {
        let (_, v) = s.data.iter().find(|(k, _)| k == PART_KEY)?;
        let mut it = v.split('/');
        let chain = it.next()?.to_string();
        let index = it.next()?.parse().ok()?;
        let header = it.next().and_then(|h| h.parse().ok()).unwrap_or(0);
        (!chain.is_empty()).then_some(Part {
            chain,
            index,
            header,
        })
    }

    fn value(&self) -> String {
        format!("{}/{}/{}", self.chain, self.index, self.header)
    }
}

/// `data` with the part entry set to `part`, or taken out (`None`).
pub fn with_part(data: &[(String, String)], part: Option<&Part>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = data.iter().filter(|(k, _)| k != PART_KEY).cloned().collect();
    if let Some(p) = part {
        out.push((PART_KEY.to_string(), p.value()));
    }
    out
}

/// One part of a table as found in the document.
#[derive(Debug, Clone)]
pub struct Found {
    pub page: usize,
    /// The layer it is on (an index into the page's layers).
    #[allow(dead_code)]
    pub layer: usize,
    pub shape: Shape,
    pub part: Part,
}

/// Every part of table `chain` in the document, in order.
pub fn parts_of(doc: &tracedraw_core::Document, chain: &str) -> Vec<Found> {
    let mut out = Vec::new();
    for (pi, page) in doc.pages.iter().enumerate() {
        for (li, layer) in page.layers.iter().enumerate() {
            for s in &layer.shapes {
                if !matches!(s.kind, ShapeKind::Table(_)) {
                    continue;
                }
                if let Some(part) = Part::of(s).filter(|p| p.chain == chain) {
                    out.push(Found {
                        page: pi,
                        layer: li,
                        shape: s.clone(),
                        part,
                    });
                }
            }
        }
    }
    out.sort_by_key(|f| (f.part.index, f.page));
    out
}

/// The page and layer index of a top level shape.
fn place_of(doc: &tracedraw_core::Document, id: ShapeId) -> Option<(usize, usize)> {
    doc.pages.iter().enumerate().find_map(|(pi, page)| {
        page.layers
            .iter()
            .position(|l| l.shapes.iter().any(|s| s.id == id))
            .map(|li| (pi, li))
    })
}

/// The table of `parts` joined back into one, in order, each part's
/// repeated header left out.
pub fn joined(parts: &[Found]) -> Option<Table> {
    let ShapeKind::Table(first) = &parts.first()?.shape.kind else {
        return None;
    };
    let mut t = first.clone();
    for f in &parts[1..] {
        if let ShapeKind::Table(next) = &f.shape.kind {
            t.append_rows(next, f.part.header);
        }
    }
    Some(t)
}

/// A part made of the first `header` rows of `t` and its rows
/// `from..to`, its top left corner where the table's is.
pub fn part_table(t: &Table, header: u32, from: u32, to: u32) -> Table {
    if header == 0 || from <= header {
        return t.take_rows(from, to);
    }
    let mut p = t.take_rows(0, header);
    p.append_rows(&t.take_rows(from, to), 0);
    p
}

/// How many header rows a later part repeats: the asked number, no more
/// than the rows above the cut and never cutting a merged cell.
pub fn header_rows(t: &Table, asked: u32, cut: u32) -> u32 {
    let mut h = asked.min(cut.saturating_sub(1)).min(t.rows().saturating_sub(1));
    while h > 0 && !t.can_cut(h) {
        h -= 1;
    }
    h
}

impl App {
    /// The table part the menus act on: the table being edited or the
    /// selected one, and its part entry if it is one.
    pub fn table_part_target(&self) -> Option<(ShapeId, Shape, Option<Part>)> {
        let (id, _, _) = self.table_target()?;
        let s = self.doc().find_shape(id)?.clone();
        let part = Part::of(&s);
        Some((id, s, part))
    }

    /// Whether the selected or edited table is one of several parts.
    pub fn table_is_part(&self) -> bool {
        self.table_part_target()
            .and_then(|(_, _, p)| p)
            .is_some_and(|p| parts_of(self.doc(), &p.chain).len() > 1)
    }

    /// The row a split cuts above: the active cell's (its first row for a
    /// merged cell), else the first selected row.
    pub fn table_split_row(&self) -> Option<u32> {
        let (id, _, t) = self.table_target()?;
        let row = self
            .table_selected_rows(id, &t)
            .map(|(a, _)| a)
            .or_else(|| self.table_edit.as_ref().and_then(|e| e.cells.first()).map(|c| c.0))?;
        (row > 0 && row < t.rows() && t.can_cut(row)).then_some(row)
    }

    /// Split the table above the active row into two tables (#4691): the
    /// rows above stay, the rest becomes a table of its own just below,
    /// with the header rows repeated on top, that moves on its own. One
    /// undo step.
    pub fn table_split_here(&mut self) {
        let Some((id, s, part)) = self.table_part_target() else {
            return;
        };
        let ShapeKind::Table(t) = &s.kind else {
            return;
        };
        let Some(row) = self.table_split_row() else {
            self.status = tr("table.split_no_row");
            return;
        };
        let Some((pi, li)) = place_of(self.doc(), id) else {
            return;
        };
        let layer = self.doc().pages[pi].layers[li].id;
        // A part already repeating a header passes the same header on.
        let own = part.as_ref().map(|p| p.header).unwrap_or(0);
        let asked = if own > 0 { own } else { self.table_ui.repeat_header };
        let header = header_rows(t, asked, row);
        let top = t.take_rows(0, row);
        let rest = part_table(t, header, row, t.rows());
        let chain = part
            .as_ref()
            .map(|p| p.chain.clone())
            .unwrap_or_else(|| id.raw().to_string());
        let index = part.as_ref().map(|p| p.index).unwrap_or(0);
        let mut cmds = Vec::new();
        // Later parts move one place on.
        for f in parts_of(self.doc(), &chain) {
            if f.part.index > index && f.shape.id != id {
                let p = Part {
                    index: f.part.index + 1,
                    ..f.part.clone()
                };
                cmds.push(Command::SetObjectData {
                    shape: f.shape.id,
                    data: with_part(&f.shape.data, Some(&p)),
                });
            }
        }
        let first = Part {
            chain: chain.clone(),
            index,
            header: own,
        };
        let drop = top.rect.height() + SPLIT_GAP;
        cmds.push(Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Table(top),
        });
        cmds.push(Command::SetObjectData {
            shape: id,
            data: with_part(&s.data, Some(&first)),
        });
        let new_id = self.engine.new_shape_id();
        let mut b = s.clone();
        b.id = new_id;
        b.kind = ShapeKind::Table(rest);
        b.transform = s.transform * Affine::translate((0.0, -drop));
        b.data = with_part(
            &s.data,
            Some(&Part {
                chain,
                index: index + 1,
                header,
            }),
        );
        cmds.push(Command::AddShape { layer, shape: b });
        match self.engine.run_batch("Split Table", &cmds) {
            Ok(_) => {
                self.table_edit = None;
                self.select(vec![new_id]);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Store table `id`, edited to `t`, as one undo step; when it is a
    /// part with a part after it, the rows past its first `keep` pass on
    /// to the top of the next part, below its repeated header, so the
    /// parts act as one table shown in two places (#4882). False when `id`
    /// is not such a part (nothing is stored then).
    pub fn table_store_passing_rows(&mut self, id: ShapeId, mut t: Table, keep: u32, label: &'static str) -> bool {
        let Some(part) = self.doc().find_shape(id).and_then(Part::of) else {
            return false;
        };
        let Some(next) = parts_of(self.doc(), &part.chain)
            .into_iter()
            .find(|f| f.part.index == part.index + 1 && f.shape.id != id)
        else {
            return false;
        };
        let ShapeKind::Table(nt) = &next.shape.kind else {
            return false;
        };
        let rows = t.rows();
        if keep == 0 || keep >= rows || !t.can_cut(keep) {
            return false;
        }
        let over = t.take_rows(keep, rows);
        let h = next.part.header.min(nt.rows());
        let mut moved = if h > 0 {
            let mut m = nt.take_rows(0, h);
            m.append_rows(&over, 0);
            m
        } else {
            over
        };
        if h < nt.rows() {
            moved.append_rows(nt, h);
        }
        t = t.take_rows(0, keep);
        t.refit();
        moved.refit();
        let cmds = vec![
            Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Table(t),
            },
            Command::SetShapeKind {
                shape: next.shape.id,
                kind: ShapeKind::Table(moved),
            },
        ];
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
        }
        true
    }

    /// Attach every part of the selected table back into one table where
    /// its first part is, each repeated header left out (#4691). One undo
    /// step.
    pub fn table_attach_parts(&mut self) {
        let Some((_, _, Some(part))) = self.table_part_target() else {
            return;
        };
        let parts = parts_of(self.doc(), &part.chain);
        if parts.len() < 2 {
            return;
        }
        let Some(t) = joined(&parts) else {
            return;
        };
        let first = &parts[0].shape;
        let cmds = vec![
            Command::SetShapeKind {
                shape: first.id,
                kind: ShapeKind::Table(t),
            },
            Command::SetObjectData {
                shape: first.id,
                data: with_part(&first.data, None),
            },
            Command::DeleteShapes {
                shapes: parts[1..].iter().map(|f| f.shape.id).collect(),
            },
        ];
        let id = first.id;
        match self.engine.run_batch("Attach Table Parts", &cmds) {
            Ok(_) => {
                self.table_edit = None;
                self.select(vec![id]);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Flow the selected table onto the next pages (#4691): it keeps its
    /// place and is cut where it meets the page's bottom margin; the rest
    /// goes on at the top margin of the next page, the header rows
    /// repeated on top, as many pages on as it takes (new pages are added
    /// at the end, the size of the table's page). A table already in
    /// parts is joined first, so flowing again after an edit lays it out
    /// anew. One undo step.
    pub fn table_flow_to_pages(&mut self) {
        let Some((_, s, part)) = self.table_part_target() else {
            return;
        };
        let doc = self.doc();
        // The whole table, from its first part.
        let (first, table, others) = match &part {
            Some(p) => {
                let parts = parts_of(doc, &p.chain);
                let Some(t) = joined(&parts) else {
                    return;
                };
                let others: Vec<ShapeId> = parts[1..].iter().map(|f| f.shape.id).collect();
                (parts[0].shape.clone(), t, others)
            }
            None => {
                let ShapeKind::Table(t) = &s.kind else {
                    return;
                };
                (s.clone(), t.clone(), Vec::new())
            }
        };
        let [a, b, c, d, _, _] = first.transform.as_coeffs();
        if b.abs() > 1e-9 || c.abs() > 1e-9 || a <= 0.0 || d <= 0.0 {
            self.status = tr("table.flow_rotated");
            return;
        }
        let Some((pi, li)) = place_of(doc, first.id) else {
            self.status = tr("table.flow_rotated");
            return;
        };
        let page_rect = doc.pages[pi].rect();
        let inner = match &doc.metadata.margins {
            Some(m) => m.inner(
                page_rect,
                tracedraw_core::spreads::side_of(pi, doc.metadata.facing_start),
            ),
            None => page_rect.inset(-FLOW_MARGIN),
        };
        let top_y = (first.transform * Point::new(table.rect.x0, table.rect.y1)).y;
        let first_room = (top_y - inner.y0) / d;
        let room = inner.height() / d;
        let header = header_rows(&table, self.table_ui.repeat_header, table.rows());
        let ranges = table.flow_ranges(first_room.max(0.0), room, header);
        let chain = part
            .as_ref()
            .map(|p| p.chain.clone())
            .unwrap_or_else(|| first.id.raw().to_string());
        let layer_name = doc.pages[pi].layers[li].name.clone();
        let size = doc.pages[pi].size;
        let pages = doc.pages.len();
        let mut cmds = Vec::new();
        if !others.is_empty() {
            cmds.push(Command::DeleteShapes { shapes: others });
        }
        let (r0, r1) = ranges[0];
        cmds.push(Command::SetShapeKind {
            shape: first.id,
            kind: ShapeKind::Table(table.take_rows(r0, r1)),
        });
        let one = ranges.len() == 1;
        cmds.push(Command::SetObjectData {
            shape: first.id,
            data: with_part(
                &first.data,
                (!one)
                    .then(|| Part {
                        chain: chain.clone(),
                        index: 0,
                        header: 0,
                    })
                    .as_ref(),
            ),
        });
        // Later parts sit at the top margin of their page.
        let lift = Affine::translate((0.0, inner.y1 - top_y));
        for (k, (from, to)) in ranges.iter().copied().enumerate().skip(1) {
            let mut shape = first.clone();
            shape.id = self.engine.new_shape_id();
            shape.kind = ShapeKind::Table(part_table(&table, header, from, to));
            shape.transform = lift * first.transform;
            shape.data = with_part(
                &first.data,
                Some(&Part {
                    chain: chain.clone(),
                    index: k as u32,
                    header,
                }),
            );
            let page = pi + k;
            if page < pages {
                let doc = self.doc();
                let layers = &doc.pages[page].layers;
                let Some(layer) = layers
                    .iter()
                    .find(|l| l.name == layer_name)
                    .or_else(|| layers.last())
                    .map(|l| l.id)
                else {
                    continue;
                };
                cmds.push(Command::AddShape { layer, shape });
            } else {
                cmds.push(Command::InsertPage {
                    at: page.min(pages + k),
                    name: None,
                    size,
                    layer: Some(layer_name.clone()),
                    shapes: vec![shape],
                });
            }
        }
        if one && part.is_none() {
            self.status = tr("table.flow_fits");
            return;
        }
        match self.engine.run_batch("Flow Table to Pages", &cmds) {
            Ok(_) => {
                self.table_edit = None;
                self.select(vec![first.id]);
                if !one {
                    self.status = crate::i18n::trf(
                        "table.flow_done",
                        &[("n", &ranges.len().to_string())],
                    );
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }
}

/// With a part of a table selected, a dashed line joins each part on the
/// page to the next one (bottom middle to top middle), and a part whose
/// next one is on another page says which (#4691).
pub fn draw_table_links(app: &App, painter: &egui::Painter) {
    let chains: Vec<String> = app
        .selected_rc()
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Table(_)))
        .filter_map(Part::of)
        .map(|p| p.chain)
        .collect();
    if chains.is_empty() {
        return;
    }
    let doc = app.doc();
    let here = app.page_index();
    let view = &app.view;
    let color = crate::theme::Tokens::SELECTION;
    let stroke = egui::Stroke::new(1.2, color);
    let mut done: Vec<&str> = Vec::new();
    for chain in &chains {
        if done.contains(&chain.as_str()) {
            continue;
        }
        done.push(chain);
        let parts = parts_of(doc, chain);
        for pair in parts.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let (ba, bb) = (a.shape.bounds(), b.shape.bounds());
            let from = Point::new((ba.x0 + ba.x1) / 2.0, ba.y0);
            let to = Point::new((bb.x0 + bb.x1) / 2.0, bb.y1);
            if a.page == here && b.page == here {
                let (f, t) = (view.to_screen(from), view.to_screen(to));
                painter.extend(egui::Shape::dashed_line(&[f, t], stroke, 5.0, 3.0));
                painter.circle_filled(f, 3.0, color);
                painter.circle_filled(t, 3.0, color);
            } else if a.page == here {
                let f = view.to_screen(from);
                let t = f + egui::vec2(0.0, 18.0);
                painter.extend(egui::Shape::dashed_line(&[f, t], stroke, 4.0, 2.0));
                painter.circle_filled(f, 3.0, color);
                painter.text(
                    t + egui::vec2(0.0, 2.0),
                    egui::Align2::CENTER_TOP,
                    crate::i18n::trf("table.continues_on", &[("n", &(b.page + 1).to_string())]),
                    egui::FontId::proportional(11.0),
                    color,
                );
            } else if b.page == here {
                let t = view.to_screen(to);
                let f = t - egui::vec2(0.0, 18.0);
                painter.extend(egui::Shape::dashed_line(&[f, t], stroke, 4.0, 2.0));
                painter.circle_filled(t, 3.0, color);
                painter.text(
                    f - egui::vec2(0.0, 2.0),
                    egui::Align2::CENTER_BOTTOM,
                    crate::i18n::trf("table.continued_from", &[("n", &(a.page + 1).to_string())]),
                    egui::FontId::proportional(11.0),
                    color,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Stroke, TextSpan};

    fn text(t: &Table, r: u32, c: u32) -> String {
        t.cell_index(r, c)
            .map(|i| t.cells[i].text.iter().map(|s| s.text.as_str()).collect())
            .unwrap_or_default()
    }

    /// A table of `rows` rows 10 mm tall, two columns, its top at y = 280
    /// on an A4 page; each first cell holds its row number.
    fn app_with(rows: u32) -> (App, ShapeId) {
        let mut app = App::headless();
        let mut t = Table::new(
            Rect::new(20.0, 280.0 - rows as f64 * 10.0, 120.0, 280.0),
            rows,
            2,
            Some(Stroke::hairline(tracedraw_core::Color::BLACK)),
        );
        for r in 0..rows {
            let i = t.cell_index(r, 0).unwrap();
            t.cells[i].text = vec![TextSpan::new(r.to_string(), "Arial", 10.0)];
        }
        let id = app.new_shape(ShapeKind::Table(t)).unwrap();
        app.select(vec![id]);
        (app, id)
    }

    fn table(app: &App, id: ShapeId) -> Table {
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Table(t) => t.clone(),
            _ => panic!("not a table"),
        }
    }

    /// Splitting at a row leaves two tables that know each other: the
    /// lower one just below with the header row on top; attaching joins
    /// them back without the repeated header, in one undo step each.
    #[test]
    fn a_table_splits_at_a_row_and_attaches_back() {
        let (mut app, id) = app_with(6);
        app.table_ui.repeat_header = 1;
        app.table_edit = Some(crate::table::TableEdit::new(id, vec![(3, 0)], 0));
        app.table_split_here();
        let other = app.selection[0];
        assert_ne!(other, id);
        let (a, b) = (table(&app, id), table(&app, other));
        assert_eq!(a.rows(), 3);
        assert_eq!(b.rows(), 4);
        assert_eq!(text(&b, 0, 0), "0", "the header row goes on top");
        assert_eq!(text(&b, 1, 0), "3");
        let sa = app.doc().find_shape(id).unwrap().clone();
        let sb = app.doc().find_shape(other).unwrap().clone();
        assert_eq!(Part::of(&sa).unwrap().index, 0);
        let pb = Part::of(&sb).unwrap();
        assert_eq!((pb.index, pb.header), (1, 1));
        // The lower part starts below the upper one.
        assert!(sb.bounds().y1 < sa.bounds().y0);
        assert!(app.table_is_part());

        app.table_attach_parts();
        let t = table(&app, id);
        assert_eq!(t.rows(), 6);
        assert_eq!((0..6).map(|r| text(&t, r, 0)).collect::<Vec<_>>(), ["0", "1", "2", "3", "4", "5"]);
        assert!(app.doc().find_shape(other).is_none());
        assert!(Part::of(app.doc().find_shape(id).unwrap()).is_none());
        app.undo();
        assert!(app.doc().find_shape(other).is_some());
    }

    /// A split leaves no extra header unless one is asked for (#4881),
    /// and a row added to the first part pushes its last row on into the
    /// second part, the first keeping its size (#4882).
    #[test]
    fn a_row_added_to_a_split_part_flows_on() {
        let (mut app, id) = app_with(10);
        app.table_edit = Some(crate::table::TableEdit::new(id, vec![(5, 0)], 0));
        app.table_split_here();
        let other = app.selection[0];
        assert_eq!((table(&app, id).rows(), table(&app, other).rows()), (5, 5));
        app.select(vec![id]);
        app.table_edit = Some(crate::table::TableEdit::new(id, vec![(1, 0)], 0));
        app.table_insert_rows(1, true);
        let (a, b) = (table(&app, id), table(&app, other));
        assert_eq!((a.rows(), b.rows()), (5, 6));
        assert_eq!(text(&b, 0, 0), "4", "the first part's last row goes on");
        assert_eq!(text(&b, 1, 0), "5");
        app.undo();
        assert_eq!((table(&app, id).rows(), table(&app, other).rows()), (5, 5));
    }

    /// A table too long for its page flows onto new pages at the top
    /// margin, each part repeating the header; flowing again after the
    /// parts are moved lays them out anew.
    #[test]
    fn a_long_table_flows_onto_the_next_pages() {
        let (mut app, id) = app_with(60);
        app.table_ui.repeat_header = 1;
        let pages = app.doc().pages.len();
        app.table_flow_to_pages();
        let chain = Part::of(app.doc().find_shape(id).unwrap()).unwrap().chain;
        let parts = parts_of(app.doc(), &chain);
        assert!(parts.len() >= 3, "{} parts", parts.len());
        assert_eq!(app.doc().pages.len(), pages + parts.len() - 1);
        let mut seen = Vec::new();
        for (k, f) in parts.iter().enumerate() {
            assert_eq!(f.page, k);
            let b = f.shape.bounds();
            assert!(b.y0 >= FLOW_MARGIN - 1e-6, "part {k} runs past the margin: {b:?}");
            let ShapeKind::Table(t) = &f.shape.kind else { panic!() };
            if k > 0 {
                assert_eq!(text(t, 0, 0), "0");
                let page_h = app.doc().pages[f.page].size.height;
                assert!((b.y1 - (page_h - FLOW_MARGIN)).abs() < 1e-6);
            }
            let skip = if k > 0 { 1 } else { 0 };
            for r in skip..t.rows() {
                seen.push(text(t, r, 0));
            }
        }
        assert_eq!(seen, (0..60).map(|r| r.to_string()).collect::<Vec<_>>());
        // Again: the same parts, no more pages.
        app.select(vec![id]);
        app.table_flow_to_pages();
        assert_eq!(parts_of(app.doc(), &chain).len(), parts.len());
        assert_eq!(app.doc().pages.len(), pages + parts.len() - 1);
    }

    /// A short table that fits is left alone.
    #[test]
    fn a_table_that_fits_does_not_flow() {
        let (mut app, id) = app_with(4);
        app.table_flow_to_pages();
        assert!(Part::of(app.doc().find_shape(id).unwrap()).is_none());
        assert_eq!(app.doc().pages.len(), 1);
    }
}
