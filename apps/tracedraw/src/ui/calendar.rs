//! Object > Insert > Calendar (#4662): a whole year or one month made as
//! tables of days, one table a month with the month's name on top and
//! the names of the days under it, laid out in rows of months, as one
//! group in the middle of the page. The names come in the language
//! chosen; the week starts on Monday or Sunday; Sundays (and Saturdays
//! when asked) take their own colour. Every month is an ordinary table,
//! so its cells, fonts, colours and sizes can be changed afterwards like
//! any other table's.

use crate::app::App;
use crate::i18n::tr;
use crate::ui::dialogs::{ok_cancel, window};
use crate::ui::field::NumField;
use crate::ui::tips::RichTip;
use egui::Context;
use tracedraw_core::document::{Shape, ShapeKind, Table, TextAlign, TextSpan};
use tracedraw_core::geometry::{Point, Rect};
use tracedraw_core::style::{Fill, Stroke};
use tracedraw_core::{Color, Command, ShapeId};

/// The dialog's settings, kept for the next calendar.
#[derive(Debug, Clone, PartialEq)]
pub struct Calendar {
    pub year: i32,
    /// 0: the whole year; 1 to 12: that month only.
    pub month: u32,
    /// Months side by side in a row.
    pub columns: u32,
    pub monday_first: bool,
    /// The language of the names of months and days ("" = the
    /// interface's).
    pub language: String,
    /// The side of a day's cell, mm.
    pub cell_mm: f64,
    /// The text size of the days, points.
    pub size_pt: f64,
    pub font: String,
    /// Sundays in `holiday`; Saturdays too with `saturdays`.
    pub holiday: Color,
    pub saturdays: bool,
    /// Lines round the cells.
    pub lines: bool,
    /// Where the calendar goes and how big it is (D#5171).
    pub fit: CalendarFit,
    /// The text grows and shrinks with the day cell: `size_pt` is the
    /// size at the cell of [`STANDARD_CELL_MM`] (D#5623). Off at first.
    pub scale_text: bool,
    /// Days that take the holiday colour every year, as day/month
    /// ("1/1, 25/12"); empty at first (D#5623).
    pub holidays: String,
    /// The font of the months' names and the year ("" = `font`)
    /// (D#5623).
    pub title_font: String,
    /// The style of the days' font, picked in the font list: bold and
    /// italic where the family has them (#5557).
    pub bold: bool,
    pub italic: bool,
}

/// The day cell the text size is given for when it follows the cell.
pub const STANDARD_CELL_MM: f64 = 8.0;

impl Calendar {
    /// The size of the days' text, points: `size_pt`, or that size at
    /// the standard cell grown with the cell when the text follows it.
    pub fn text_size(&self) -> f64 {
        let size = self.size_pt.clamp(2.0, 400.0);
        if self.scale_text {
            (size * self.cell_mm.clamp(2.0, 200.0) / STANDARD_CELL_MM).clamp(1.0, 2000.0)
        } else {
            size
        }
    }

    /// The (day, month) pairs of `holidays`: numbers as day/month,
    /// day.month or day-month, apart by commas, semicolons or spaces.
    /// What is not a day of a month (31/2, 0/5, words) is left out.
    pub fn holiday_days(&self) -> Vec<(u32, u32)> {
        self.holidays
            .split([',', ';', ' ', '\n', '\t'])
            .filter_map(|item| {
                let mut parts = item.trim().split(['/', '.', '-']);
                let d: u32 = parts.next()?.trim().parse().ok()?;
                let m: u32 = parts.next()?.trim().parse().ok()?;
                // 29/2 counts: it shows in leap years.
                ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(2024, m)).then_some((d, m))
            })
            .collect()
    }

    /// The font of the months' names and the year.
    fn title_font(&self) -> &str {
        match (self.title_font.trim(), self.font.trim()) {
            ("", "") => "Arial",
            ("", f) => f,
            (f, _) => f,
        }
    }
}

/// Where a new calendar goes (D#5171): at the size its cells give in the
/// middle of the page, made as large as fits inside the page's margins,
/// or inside the objects selected when it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalendarFit {
    #[default]
    CellSize,
    Page,
    Selection,
}

impl CalendarFit {
    pub const ALL: [CalendarFit; 3] = [CalendarFit::CellSize, CalendarFit::Page, CalendarFit::Selection];

    pub fn key(self) -> &'static str {
        match self {
            CalendarFit::CellSize => "calendar.fit_cell",
            CalendarFit::Page => "calendar.fit_page",
            CalendarFit::Selection => "calendar.fit_selection",
        }
    }
}

/// The margin kept round a calendar fitted to the page, mm.
const PAGE_MARGIN_MM: f64 = 10.0;

impl Default for Calendar {
    fn default() -> Self {
        Calendar {
            year: current_year(),
            month: 0,
            columns: 3,
            monday_first: true,
            language: String::new(),
            cell_mm: 8.0,
            size_pt: 9.0,
            font: "Arial".into(),
            holiday: Color::rgb8(200, 30, 30),
            saturdays: false,
            lines: false,
            fit: CalendarFit::CellSize,
            scale_text: false,
            holidays: String::new(),
            title_font: String::new(),
            bold: false,
            italic: false,
        }
    }
}

/// This year, from the clock.
fn current_year() -> i32 {
    let secs = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Days since 1970-01-01 to a civil year (proleptic Gregorian).
    let days = (secs / 86_400) as i64;
    civil_from_days(days).0
}

/// The (year, month, day) of `z` days after 1970-01-01.
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The day of the week of `y`-`m`-`d`, 0 = Sunday.
pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + T[(m - 1) as usize] + d as i32)
        .rem_euclid(7) as u32
}

/// The weeks of a month, each seven days (None outside the month), the
/// first column Monday or Sunday.
pub fn weeks(y: i32, m: u32, monday_first: bool) -> Vec<[Option<u32>; 7]> {
    let first = weekday(y, m, 1);
    let lead = if monday_first { (first + 6) % 7 } else { first } as usize;
    let mut out = Vec::new();
    let mut week = [None; 7];
    let mut col = lead;
    for d in 1..=days_in_month(y, m) {
        week[col] = Some(d);
        col += 1;
        if col == 7 {
            out.push(week);
            week = [None; 7];
            col = 0;
        }
    }
    if col > 0 {
        out.push(week);
    }
    out
}

/// `key` in the calendar's language.
fn name(c: &Calendar, key: &str) -> String {
    crate::i18n::tr_in(&c.language, key)
}

/// The short names of the days in column order.
pub fn day_names(c: &Calendar) -> Vec<String> {
    // Keys calendar.day_1 (Monday) to calendar.day_7 (Sunday).
    let order: [u32; 7] = if c.monday_first {
        [1, 2, 3, 4, 5, 6, 7]
    } else {
        [7, 1, 2, 3, 4, 5, 6]
    };
    order
        .iter()
        .map(|d| name(c, &format!("calendar.day_{d}")))
        .collect()
}

/// Whether column `col` holds a day that takes the holiday colour.
fn holiday_column(c: &Calendar, col: usize) -> bool {
    // Weekday of the column, 0 = Sunday.
    let wd = if c.monday_first { (col + 1) % 7 } else { col };
    wd == 0 || (c.saturdays && wd == 6)
}

/// One month as a table whose top left corner is at `top_left`: a row
/// with the month's name across, a row of day names, and the weeks.
pub fn month_table(c: &Calendar, m: u32, top_left: Point, with_year: bool) -> Table {
    let ws = weeks(c.year, m, c.monday_first);
    let cell = c.cell_mm.clamp(2.0, 200.0);
    let rows = 2 + ws.len() as u32;
    let rect = Rect::new(
        top_left.x,
        top_left.y - rows as f64 * cell,
        top_left.x + 7.0 * cell,
        top_left.y,
    );
    let border = c.lines.then(|| Stroke::hairline(Color::BLACK));
    let mut t = Table::new(rect, rows, 7, border);
    t.padding = (cell * 0.08).min(1.0);
    let font = if c.font.trim().is_empty() { "Arial" } else { c.font.trim() };
    let size = c.text_size();
    let special = c.holiday_days();
    let span = |text: &str, size: f64, bold: bool, color: Option<Color>| {
        let mut s = TextSpan::new(text, font, size);
        s.bold = bold || c.bold;
        s.italic = c.italic;
        if let Some(color) = color {
            s.fill = Some(Fill::Solid(color));
        }
        s
    };
    // The month's name across the first row.
    t.cells.retain(|x| !(x.row == 0 && x.col > 0));
    let title = if with_year {
        format!("{} {}", name(c, &format!("calendar.month_{m}")), c.year)
    } else {
        name(c, &format!("calendar.month_{m}"))
    };
    if let Some(i) = t.cell_index(0, 0) {
        let x = &mut t.cells[i];
        x.col_span = 7;
        let mut name = span(&title, size * 1.3, true, None);
        name.font_family = c.title_font().to_string();
        x.text = vec![name];
        x.align = TextAlign::Center;
    }
    for (col, day) in day_names(c).iter().enumerate() {
        if let Some(i) = t.cell_index(1, col as u32) {
            let color = holiday_column(c, col).then_some(c.holiday);
            t.cells[i].text = vec![span(day, size, true, color)];
            t.cells[i].align = TextAlign::Center;
        }
    }
    for (r, week) in ws.iter().enumerate() {
        for (col, d) in week.iter().enumerate() {
            let Some(d) = d else { continue };
            if let Some(i) = t.cell_index(2 + r as u32, col as u32) {
                let color = (holiday_column(c, col) || special.contains(&(*d, m)))
                    .then_some(c.holiday);
                t.cells[i].text = vec![span(&d.to_string(), size, false, color)];
                t.cells[i].align = TextAlign::Center;
            }
        }
    }
    t
}

/// The months the settings make, with their top left corners from
/// `top_left` (rows of `columns` months, a cell's gap between them; the
/// tallest month of a row sets the next row's place), and the year's
/// title above a whole year.
pub fn months(c: &Calendar, top_left: Point) -> (Option<(String, Point)>, Vec<Table>) {
    let cell = c.cell_mm.clamp(2.0, 200.0);
    let list: Vec<u32> = if (1..=12).contains(&c.month) {
        vec![c.month]
    } else {
        (1..=12).collect()
    };
    let one = list.len() == 1;
    let columns = c.columns.clamp(1, 12) as usize;
    let gap = cell;
    let width = 7.0 * cell;
    let mut y = top_left.y;
    let mut title = None;
    if !one {
        title = Some((c.year.to_string(), Point::new(top_left.x, y)));
        y -= cell * 2.0;
    }
    let mut out = Vec::new();
    for row in list.chunks(columns) {
        let mut tallest = 0.0f64;
        for (k, m) in row.iter().enumerate() {
            let x = top_left.x + k as f64 * (width + gap);
            let t = month_table(c, *m, Point::new(x, y), one);
            tallest = tallest.max(t.rect.height());
            out.push(t);
        }
        y -= tallest + gap;
    }
    (title, out)
}

impl App {
    pub fn open_calendar_dialog(&mut self) {
        self.dialog = crate::ui::dialogs::Dialog::Calendar(Box::new(self.last_calendar.clone()));
    }

    /// Insert the calendar of `c` in the middle of the page, as one group
    /// of tables (and the year's title), selected. One undo step.
    pub fn insert_calendar(&mut self, c: &Calendar) -> Option<ShapeId> {
        let layer = self.active_layer()?;
        self.last_calendar = c.clone();
        // The box a fitted calendar fills (D#5171): the page inside its
        // margins, or the selected objects.
        let target = match c.fit {
            CalendarFit::CellSize => None,
            CalendarFit::Page => {
                let p = self.page_rect();
                let m = PAGE_MARGIN_MM.min(p.width().min(p.height()) / 4.0);
                Some(p.inset(-m))
            }
            CalendarFit::Selection => self.selection_bounds(),
        };
        let fitted;
        let c = match target {
            Some(t) if t.width() > 1e-6 && t.height() > 1e-6 => {
                // Every size of the calendar grows with its cell, so one
                // scale of the cell and the text makes it fill the box.
                let (bw, bh) = block_size(c)?;
                let k = (t.width() / bw).min(t.height() / bh);
                fitted = Calendar {
                    cell_mm: c.cell_mm.clamp(2.0, 200.0) * k,
                    size_pt: c.text_size() * k,
                    scale_text: false,
                    ..c.clone()
                };
                &fitted
            }
            _ => c,
        };
        let (title, tables) = months(c, Point::ZERO);
        // The whole block's box, to centre it on the page.
        let mut bounds: Option<Rect> = None;
        for t in &tables {
            bounds = Some(bounds.map_or(t.rect, |b| b.union(t.rect)));
        }
        let b = bounds?;
        let top = if title.is_some() { 2.0 * c.cell_mm.clamp(2.0, 200.0) } else { 0.0 };
        let centre = match target {
            Some(t) => t.center(),
            None => self.page_rect().center(),
        };
        let dx = centre.x - (b.x0 + b.x1) / 2.0;
        let dy = centre.y - (b.y0 + b.y1 + top) / 2.0;
        let mut kids = Vec::new();
        if let Some((text, at)) = title {
            let mut span = TextSpan::new(&text, c.title_font(), c.text_size() * 2.2);
            span.bold = true;
            let mut s = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Text {
                    spans: vec![span],
                    origin: Point::new(at.x + (b.x0 + b.x1) / 2.0 - b.x0 + dx, at.y + dy - c.cell_mm * 1.4),
                    frame: None,
                    align: TextAlign::Center,
                    para: Default::default(),
                    on_path: None,
                },
            );
            s.fill = Fill::Solid(Color::BLACK);
            s.stroke = None;
            kids.push(s);
        }
        for mut t in tables {
            t.rect = Rect::new(t.rect.x0 + dx, t.rect.y0 + dy, t.rect.x1 + dx, t.rect.y1 + dy);
            let mut s = Shape::new(self.engine.new_shape_id(), ShapeKind::Table(t));
            s.fill = Fill::None;
            s.stroke = None;
            kids.push(s);
        }
        let id = self.engine.new_shape_id();
        let mut group = Shape::new(id, ShapeKind::Group { children: kids });
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(tr("calendar.object_name"));
        self.run(Command::AddShape {
            layer,
            shape: group,
        });
        self.select(vec![id]);
        Some(id)
    }
}

/// The width and height of the calendar `c` makes, with the year's title.
fn block_size(c: &Calendar) -> Option<(f64, f64)> {
    let (title, tables) = months(c, Point::ZERO);
    let b = tables
        .iter()
        .map(|t| t.rect)
        .reduce(|a, b| a.union(b))?;
    let top = if title.is_some() { 2.0 * c.cell_mm.clamp(2.0, 200.0) } else { 0.0 };
    Some((b.width(), b.height() + top))
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut Calendar, close: &mut bool) {
    let units = app.units;
    window(ctx, tr("calendar.title")).show(ctx, |ui| {
        ui.set_width(320.0);
        egui::Grid::new("calendar").num_columns(2).show(ui, |ui| {
            ui.label(tr("calendar.year"));
            let mut y = f64::from(st.year);
            if ui
                .add(NumField::new(&mut y).range(1.0..=9999.0).speed(0.2).max_decimals(0))
                .rich_tip(crate::ui::tips::keyed("calendar.year"))
                .changed()
            {
                st.year = y.round().clamp(1.0, 9999.0) as i32;
            }
            ui.end_row();
            ui.label(tr("calendar.months"));
            let shown = if st.month == 0 {
                tr("calendar.whole_year")
            } else {
                name(st, &format!("calendar.month_{}", st.month))
            };
            crate::ui::keynav::ComboBox::from_id_salt("calendar_month")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.month, 0, tr("calendar.whole_year"));
                    for m in 1..=12 {
                        let label = name(st, &format!("calendar.month_{m}"));
                        ui.selectable_value(&mut st.month, m, label);
                    }
                })
                .response
                .rich_tip(crate::ui::tips::keyed("calendar.months"));
            ui.end_row();
            if st.month == 0 {
                ui.label(tr("calendar.columns"));
                let mut n = f64::from(st.columns);
                if ui
                    .add(NumField::new(&mut n).range(1.0..=12.0).speed(0.1).max_decimals(0))
                    .rich_tip(crate::ui::tips::keyed("calendar.columns"))
                    .changed()
                {
                    st.columns = n.round().clamp(1.0, 12.0) as u32;
                }
                ui.end_row();
            }
            ui.label(tr("calendar.week_starts"));
            ui.horizontal(|ui| {
                let monday = name(st, "calendar.day_1");
                let sunday = name(st, "calendar.day_7");
                ui.radio_value(&mut st.monday_first, true, monday)
                    .rich_tip(crate::ui::tips::keyed("calendar.week_starts"));
                ui.radio_value(&mut st.monday_first, false, sunday)
                    .rich_tip(crate::ui::tips::keyed("calendar.week_starts"));
            });
            ui.end_row();
            ui.label(tr("calendar.language"));
            let current = if st.language.is_empty() {
                tr("calendar.language_interface")
            } else {
                crate::i18n::LANGUAGES
                    .iter()
                    .find(|(c, _)| *c == st.language)
                    .map_or_else(|| st.language.clone(), |(_, n)| n.to_string())
            };
            crate::ui::keynav::ComboBox::from_id_salt("calendar_language")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.language, String::new(), tr("calendar.language_interface"));
                    for (code, native) in crate::i18n::LANGUAGES {
                        ui.selectable_value(&mut st.language, code.to_string(), native);
                    }
                })
                .response
                .rich_tip(crate::ui::tips::keyed("calendar.language"));
            ui.end_row();
            ui.label(tr("calendar.cell"));
            let mut u = units.from_mm(st.cell_mm);
            if ui
                .add(
                    NumField::new(&mut u)
                        .range(units.from_mm(2.0)..=units.from_mm(200.0))
                        .speed(0.1)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::keyed("calendar.cell"))
                .changed()
            {
                st.cell_mm = units.to_mm(u).clamp(2.0, 200.0);
            }
            ui.end_row();
            ui.label(tr("calendar.size"));
            ui.add(NumField::new(&mut st.size_pt).range(2.0..=400.0).speed(0.1).suffix(" pt"))
                .rich_tip(crate::ui::tips::keyed("calendar.size"));
            ui.end_row();
            // The font list of the rest of the program, with previews,
            // search and the family's styles, not a name to type (#5557).
            ui.label(tr("calendar.font"));
            let (pick, _) = crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("calendar.font"), |ui| {
            crate::ui::font_list::font_list_live(app, ui, "calendar_font", &st.font, 180.0)
        });
            if let Some(p) = pick {
                st.font = p.family;
                if let Some((b, i)) = p.style {
                    st.bold = b;
                    st.italic = i;
                }
            }
            ui.end_row();
            ui.label(tr("calendar.title_font"));
            let shown = if st.title_font.trim().is_empty() { st.font.clone() } else { st.title_font.clone() };
            let (pick, _) = crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("calendar.title_font"), |ui| {
            crate::ui::font_list::font_list_live(app, ui, "calendar_title_font", &shown, 180.0)
        });
            if let Some(p) = pick {
                st.title_font = p.family;
            }
            ui.end_row();
            ui.label(tr("calendar.holiday"));
            crate::ui::color_picker::color_button(ui, &mut st.holiday);
            ui.end_row();
            ui.label(tr("calendar.holidays"));
            ui.add(egui::TextEdit::singleline(&mut st.holidays).hint_text("1/1, 25/12"))
                .rich_tip(crate::ui::tips::keyed("calendar.holidays"));
            ui.end_row();
        });
        // Where it goes: the cells' size, fitted to the page or to the
        // selected objects (D#5171).
        let has_selection = !app.selection.is_empty();
        if st.fit == CalendarFit::Selection && !has_selection {
            st.fit = CalendarFit::CellSize;
        }
        ui.horizontal(|ui| {
            ui.label(tr("calendar.fit"));
            crate::ui::keynav::ComboBox::from_id_salt("calendar_fit")
                .selected_text(tr(st.fit.key()))
                .show_ui(ui, |ui| {
                    for f in CalendarFit::ALL {
                        let enabled = f != CalendarFit::Selection || has_selection;
                        ui.add_enabled_ui(enabled, |ui| {
                            ui.selectable_value(&mut st.fit, f, tr(f.key()));
                        });
                    }
                })
                .response
                .rich_tip(crate::ui::tips::keyed("calendar.fit"));
        });
        ui.checkbox(&mut st.saturdays, tr("calendar.saturdays"))
            .rich_tip(crate::ui::tips::keyed("calendar.saturdays"));
        ui.checkbox(&mut st.scale_text, tr("calendar.scale_text"))
            .rich_tip(crate::ui::tips::keyed("calendar.scale_text"));
        ui.checkbox(&mut st.lines, tr("calendar.lines"))
            .rich_tip(crate::ui::tips::keyed("calendar.lines"));
        ui.add_space(6.0);
        if ok_cancel(ui, close) {
            let st = st.clone();
            app.insert_calendar(&st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_weeks_are_right() {
        // 1 January 2026 was a Thursday; 2024 was a leap year.
        assert_eq!(weekday(2026, 1, 1), 4);
        assert_eq!(weekday(2000, 1, 1), 6);
        assert_eq!(weekday(2024, 2, 29), 4);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_423), (2025, 12, 1));
        // February 2026 starts on a Sunday: last column with Monday
        // first, first column with Sunday first.
        let w = weeks(2026, 2, true);
        assert_eq!(w[0], [None, None, None, None, None, None, Some(1)]);
        assert_eq!(w.len(), 5);
        let w = weeks(2026, 2, false);
        assert_eq!(w[0][0], Some(1));
        assert_eq!(w.len(), 4);
        assert_eq!(w.iter().flatten().flatten().count(), 28);
    }

    #[test]
    fn the_text_follows_the_cell_and_holidays_and_title_font_are_set() {
        crate::i18n::set_language("en");
        let plain = Calendar {
            year: 2026,
            month: 12,
            cell_mm: 16.0,
            ..Default::default()
        };
        let cell = |t: &Table, day: &str| {
            t.cells
                .iter()
                .find(|x| x.row >= 2 && x.text.first().is_some_and(|s| s.text == day))
                .map(|x| x.text[0].clone())
                .expect("the day")
        };
        // Off at first: the size given, one font, Sundays only.
        let t = month_table(&plain, 12, Point::new(0.0, 100.0), true);
        assert_eq!(cell(&t, "25").size_pt, 9.0);
        assert_ne!(cell(&t, "25").fill, Some(Fill::Solid(plain.holiday)));
        assert_eq!(t.cells[t.cell_index(0, 0).unwrap()].text[0].font_family, "Arial");
        let c = Calendar {
            scale_text: true,
            holidays: "1/1, 25.12; 31/2 8-12 x/3".into(),
            title_font: "Georgia".into(),
            ..plain.clone()
        };
        assert_eq!(c.holiday_days(), vec![(1, 1), (25, 12), (8, 12)]);
        let t = month_table(&c, 12, Point::new(0.0, 100.0), true);
        // A cell twice the standard one: text twice as large.
        assert_eq!(cell(&t, "25").size_pt, 18.0);
        let title = &t.cells[t.cell_index(0, 0).unwrap()].text[0];
        assert_eq!(title.font_family, "Georgia");
        assert!((title.size_pt - 18.0 * 1.3).abs() < 1e-9);
        assert_eq!(cell(&t, "25").font_family, "Arial");
        // Friday the 25th and Tuesday the 8th in the holiday colour.
        assert_eq!(cell(&t, "25").fill, Some(Fill::Solid(c.holiday)));
        assert_eq!(cell(&t, "8").fill, Some(Fill::Solid(c.holiday)));
        assert_ne!(cell(&t, "24").fill, Some(Fill::Solid(c.holiday)));
        // The style picked in the font list goes onto the days (#5557).
        let styled = Calendar {
            font: "Georgia".into(),
            italic: true,
            ..plain.clone()
        };
        let t = month_table(&styled, 12, Point::new(0.0, 100.0), true);
        assert!(cell(&t, "24").italic);
        assert_eq!(cell(&t, "24").font_family, "Georgia");
        // Fitted to the page, the text is scaled once, with the cells.
        let mut app = App::headless();
        let fitted = Calendar {
            fit: CalendarFit::Page,
            ..c.clone()
        };
        let id = app.insert_calendar(&fitted).expect("a calendar");
        let group = app.doc().find_shape(id).expect("the group").clone();
        let ShapeKind::Group { children } = &group.kind else {
            panic!("not a group")
        };
        let ShapeKind::Table(t) = &children[0].kind else {
            panic!("not a table")
        };
        let side = t.rect.width() / 7.0;
        let day = cell(t, "25");
        assert!(
            (day.size_pt - 9.0 * side / STANDARD_CELL_MM).abs() < 1e-6,
            "{} pt in a {side} mm cell",
            day.size_pt
        );
    }

    #[test]
    fn a_month_is_a_table_with_its_name_days_and_holidays() {
        crate::i18n::set_language("en");
        let c = Calendar {
            year: 2026,
            month: 3,
            ..Default::default()
        };
        let t = month_table(&c, 3, Point::new(0.0, 100.0), true);
        // March 2026: Sunday the 1st, so six weeks with Monday first.
        assert_eq!(t.rows(), 2 + 6);
        let text = |r: u32, col: u32| {
            t.cell_index(r, col)
                .map(|i| t.cells[i].text.iter().map(|s| s.text.as_str()).collect::<String>())
                .unwrap_or_default()
        };
        assert_eq!(text(0, 0), "March 2026");
        assert_eq!(t.cells[t.cell_index(0, 0).unwrap()].col_span, 7);
        assert_eq!(text(1, 0), "Mon");
        assert_eq!(text(1, 6), "Sun");
        assert_eq!(text(2, 6), "1");
        assert_eq!(text(7, 1), "31");
        // Sundays in the holiday colour, other days not.
        let fill = |r: u32, col: u32| t.cells[t.cell_index(r, col).unwrap()].text[0].fill.clone();
        assert_eq!(fill(2, 6), Some(Fill::Solid(c.holiday)));
        assert_ne!(fill(3, 0), Some(Fill::Solid(c.holiday)));
        // Another language's names.
        let pt = Calendar {
            language: "pt-BR".into(),
            ..c.clone()
        };
        let t = month_table(&pt, 3, Point::new(0.0, 100.0), true);
        let title: String = t.cells[t.cell_index(0, 0).unwrap()].text[0].text.clone();
        assert_eq!(title, "Março 2026");
    }

    #[test]
    fn a_year_is_one_group_of_twelve_months_in_one_step() {
        crate::i18n::set_language("en");
        let mut app = App::headless();
        let before = app.doc().all_layers().map(|l| l.shapes.len()).sum::<usize>();
        let c = Calendar {
            year: 2027,
            columns: 4,
            ..Default::default()
        };
        let id = app.insert_calendar(&c).expect("calendar");
        assert_eq!(app.selection, vec![id]);
        let g = app.doc().find_shape(id).expect("group").clone();
        let ShapeKind::Group { children } = &g.kind else {
            panic!("a group");
        };
        let tables = children.iter().filter(|s| matches!(s.kind, ShapeKind::Table(_))).count();
        assert_eq!(tables, 12);
        assert!(children.iter().any(|s| matches!(&s.kind, ShapeKind::Text { spans, .. } if spans[0].text == "2027")));
        // Centred on the page.
        let b = g.bounds();
        let c0 = app.page_rect().center();
        assert!(((b.x0 + b.x1) / 2.0 - c0.x).abs() < 1.0, "{b:?} {c0:?}");
        app.undo();
        let after = app.doc().all_layers().map(|l| l.shapes.len()).sum::<usize>();
        assert_eq!(after, before, "one undo step");
    }

    /// Fitted to the page, a calendar fills the page inside its margins
    /// on one side and is centred; fitted to a selected object, it fills
    /// that object's box (D#5171).
    #[test]
    fn a_calendar_fits_the_page_or_the_selected_object() {
        crate::i18n::set_language("en");
        let mut app = App::headless();
        let page = app.page_rect();
        let inside = page.inset(-PAGE_MARGIN_MM);
        let c = Calendar {
            year: 2027,
            month: 3,
            fit: CalendarFit::Page,
            ..Default::default()
        };
        let id = app.insert_calendar(&c).expect("calendar");
        let b = app.doc().find_shape(id).expect("group").bounds();
        let fills_w = (b.width() - inside.width()).abs() < 0.5;
        let fills_h = (b.height() - inside.height()).abs() < 0.5;
        assert!(fills_w || fills_h, "{b:?} {inside:?}");
        assert!(b.width() <= inside.width() + 0.5 && b.height() <= inside.height() + 0.5);
        assert!((b.center() - inside.center()).hypot() < 0.5, "{b:?}");
        // Much larger than at the cells' own size.
        assert!(b.width() > 7.0 * 8.0 * 2.0);
        // The settings stay as typed for the next calendar.
        assert_eq!(app.last_calendar.cell_mm, 8.0);
        // Inside a selected box.
        let frame = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 30.0, 120.0, 90.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![frame]);
        let box_ = app.selection_bounds().expect("bounds");
        let id = app
            .insert_calendar(&Calendar {
                columns: 4,
                fit: CalendarFit::Selection,
                ..c
            })
            .expect("calendar");
        let b = app.doc().find_shape(id).expect("group").bounds();
        assert!(b.width() <= box_.width() + 0.5 && b.height() <= box_.height() + 0.5, "{b:?} {box_:?}");
        assert!(
            (b.width() - box_.width()).abs() < 0.5 || (b.height() - box_.height()).abs() < 0.5,
            "{b:?} {box_:?}"
        );
        assert!((b.center() - box_.center()).hypot() < 0.5);
    }
}
