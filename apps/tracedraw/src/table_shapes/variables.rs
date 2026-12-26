//! Optional badge import. Record numbers include the header, not embedded newlines.
use crate::i18n::tr;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    pub enabled: bool,
    pub id: Option<usize>,
    pub name: Option<usize>,
    problems: Vec<(usize, &'static str, &'static str)>,
}

fn cell(row: &[String], col: usize) -> &str {
    row.get(col).map(|s| s.trim()).unwrap_or_default()
}

impl Binding {
    pub(super) fn reload(&mut self, old: &[String], headers: &[String], rows: &[Vec<String>]) {
        let find = |prior: Option<usize>, aliases: &[&str]| {
            if old == headers && !old.is_empty() {
                return prior;
            }
            if let Some(label) = prior.and_then(|i| old.get(i)) {
                let mut hits = headers.iter().enumerate().filter(|(_, h)| *h == label);
                let first = hits.next().map(|(i, _)| i);
                return first.filter(|_| hits.next().is_none());
            }
            headers
                .iter()
                .position(|h| aliases.iter().any(|a| h.eq_ignore_ascii_case(a)))
        };
        self.id = find(self.id, &["编号", "編號", "ID", "number"]);
        self.name = find(self.name, &["姓名", "name"]);
        self.check(rows);
    }

    fn columns(&self) -> Option<(usize, usize)> {
        let pair = (self.id?, self.name?);
        (pair.0 != pair.1).then_some(pair)
    }

    pub(super) fn check(&mut self, rows: &[Vec<String>]) {
        self.problems.clear();
        let Some((id, name)) = self.columns() else {
            return;
        };
        let mut seen = HashSet::new();
        for (i, row) in rows.iter().enumerate() {
            let code = cell(row, id);
            if code.is_empty() {
                self.problems.push((i + 2, "p06.id", "p06.empty"));
            } else if !seen.insert(code) {
                self.problems.push((i + 2, "p06.id", "p06.duplicate"));
            }
            let person = cell(row, name);
            if person.is_empty() {
                self.problems.push((i + 2, "p06.name", "p06.empty"));
            } else if person.chars().count() > 20 {
                self.problems.push((i + 2, "p06.name", "p06.long"));
            }
        }
    }

    pub(super) fn bound(&self, rows: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
        let (id, name) = self.columns()?;
        if rows.is_empty() || !self.problems.is_empty() {
            return None;
        }
        Some(
            rows.iter()
                .map(|r| vec![cell(r, id).to_owned(), cell(r, name).to_owned()])
                .collect(),
        )
    }

    pub(super) fn preview(&self, ui: &mut egui::Ui, rows: &[Vec<String>]) -> bool {
        let Some((id, name)) = self.columns() else {
            ui.label(tr("p06.required"));
            return false;
        };
        ui.strong(tr("p06.preview"));
        for (i, row) in rows.iter().take(3).enumerate() {
            let short = |col| cell(row, col).chars().take(32).collect::<String>();
            ui.label(format!(
                "{} {}   ·   {}   ·   {}",
                tr("p06.row"),
                i + 2,
                short(id),
                short(name)
            ));
        }
        if rows.is_empty() {
            ui.label(tr("p06.empty"));
            return false;
        }
        if self.problems.is_empty() {
            ui.strong(format!("{}  ({})", tr("p06.ready"), rows.len()));
            return true;
        }
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("{}  ({})", tr("p06.errors"), self.problems.len()),
        );
        egui::ScrollArea::vertical().max_height(130.).show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Body),
            self.problems.len(),
            |ui, range| {
                for &(n, field, why) in self.problems.get(range).unwrap_or_default() {
                    ui.add(
                        egui::Label::new(format!(
                            "{} {}   ·   {}   ·   {}",
                            tr("p06.row"),
                            n,
                            tr(field),
                            tr(why)
                        ))
                        .truncate(),
                    );
                }
            },
        );
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::parse_csv;
    #[test]
    fn quoted_comma_and_leading_zero_survive_binding() {
        let (h, r) = parse_csv("姓名,ID,other\n\"Lee, Mei\",001,x\nMo,1,y");
        let mut b = Binding::default();
        b.reload(&[], &h, &r);
        assert_eq!(b.bound(&r).unwrap(), [["001", "Lee, Mei"], ["1", "Mo"]]);
    }
    #[test]
    fn locate_all_errors_and_reuse_mapping_after_correction() {
        let (h, r) =
            parse_csv("key,person\n01,A\n 01 ,  \n,甲乙丙丁戊己庚辛壬癸甲乙丙丁戊己庚辛壬癸甲\n03");
        let mut b = Binding {
            id: Some(0),
            name: Some(1),
            ..Default::default()
        };
        b.check(&r);
        assert_eq!(
            b.problems,
            [
                (3, "p06.id", "p06.duplicate"),
                (3, "p06.name", "p06.empty"),
                (4, "p06.id", "p06.empty"),
                (4, "p06.name", "p06.long"),
                (5, "p06.name", "p06.empty")
            ]
        );
        assert!(b.bound(&r).is_none());
        let (next, fixed) = parse_csv("person,key\n甲乙丙丁戊己庚辛壬癸甲乙丙丁戊己庚辛壬癸,01");
        b.reload(&h, &next, &fixed);
        assert_eq!(b.columns(), Some((1, 0)));
        assert!(b.bound(&fixed).is_some());
    }
    #[test]
    fn no_empty_or_ambiguous_binding() {
        let (h, r) = parse_csv("ID,name\n");
        let mut b = Binding::default();
        b.reload(&[], &h, &r);
        assert!(b.bound(&r).is_none());
        b.name = b.id;
        assert!(b.columns().is_none());
        b.reload(&h, &["ID".into(), "ID".into()], &[]);
        assert!(b.columns().is_none());
    }

    #[test]
    fn s01_badges_keep_every_record_once_on_three_a4_sheets() {
        use crate::imposition::{impose, Layout, Options};
        use crate::imposition_fit::Job;
        use tracedraw_core::geometry::{Point, Rect, Size};
        use tracedraw_core::{Document, Shape, ShapeKind, TextSpan};

        let bytes = include_bytes!("../../../../docs/fangcun/S01.csv");
        let (headers, rows) = parse_csv(&crate::export::decode_text(bytes));
        let mut binding = Binding::default();
        binding.reload(&[], &headers, &rows);
        let records = binding.bound(&rows).unwrap();
        assert_eq!(records.len(), 30);

        let paper = Size::new(210., 297.);
        let margin = 5.;
        let job = Job {
            item: (90., 54.),
            sheet: (paper.width - 2. * margin, paper.height - 2. * margin),
            gap: 2.,
            bleed: 0.,
            copies: records.len() as u32,
            allow_turn: true,
        };
        let turned = Job {
            item: (job.item.1, job.item.0),
            allow_turn: false,
            ..job
        }
        .plan()
        .unwrap();
        assert_eq!((turned.columns, turned.rows), (3, 3));
        let fit = job.plan().unwrap();
        assert!(!fit.rotated);
        assert_eq!((fit.unused_width_mm, fit.unused_height_mm), (18., 9.));
        assert_eq!((fit.columns, fit.rows), (2, 5));
        assert_eq!(
            (fit.copies_per_sheet, fit.sheets, fit.unplaced_copies),
            (10, 3, 0)
        );

        // Use one text marker per bound row to check the sheet geometry without rendering.
        let mut source = Document::new("S01", Size::new(job.item.0, job.item.1));
        let template = source.pages.pop().unwrap();
        for row in &records {
            let mut page = template.clone();
            page.id = source.ids_mut().page();
            page.layers[0].id = source.ids_mut().layer();
            let label = ShapeKind::Text {
                spans: vec![TextSpan::new(row.join(" "), "Arial", 12.)],
                origin: Point::new(5., 15.),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            };
            page.layers[0]
                .shapes
                .push(Shape::new(source.ids_mut().shape(), label));
            source.pages.push(page);
        }
        let options = Options {
            layout: Layout::NUp {
                cols: fit.columns,
                rows: fit.rows,
            },
            sheet: Some(paper),
            paper_margins: [margin; 4],
            gutter: job.gap,
            bleed: job.bleed,
            keep_size: true,
            ..Default::default()
        };
        let out = impose(&source, &options);
        assert_eq!(out.pages.len(), 3);
        for (i, sheet) in out.pages.iter().enumerate() {
            assert_eq!(sheet.size, paper);
            assert_eq!(sheet.layers.len(), 1);
            let cells = &sheet.layers[0].shapes;
            assert_eq!(cells.len(), 10);
            for (j, cell) in cells.iter().enumerate() {
                let n = 10 * i + j + 1;
                let ShapeKind::ClipFrame { contents, .. } = &cell.kind else {
                    panic!("Missing frame for badge {n}")
                };
                assert_eq!(contents.len(), 1);
                // The 182 x 278 mm grid is centred on A4, starting at the top left.
                let x = 14. + (j % 2) as f64 * 92.;
                let y = 233.5 - (j / 2) as f64 * 56.;
                assert_eq!(cell.bounds(), Rect::new(x, y, x + 90., y + 54.));
                let ShapeKind::Text { spans, .. } = &contents[0].kind else {
                    panic!("Missing text for badge {n}")
                };
                assert_eq!(
                    tracedraw_core::document::spans_text(spans),
                    format!("{n:03} 样例员工{n:02}")
                );
            }
        }
    }
}
