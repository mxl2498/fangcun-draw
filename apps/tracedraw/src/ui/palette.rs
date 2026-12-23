//! The colour palettes docked under the drawing window: the default
//! palette, a strip for each further palette shown (#1164), then the
//! document palette.
//!
//! Each row: a grip, the palette menu button, the eyedropper (it adds
//! colours sampled from the drawing; only the document palette can be
//! changed), the scroll arrow, then 20 px swatches in a one-pixel dark
//! frame, and at the right the other scroll arrow and the button that shows
//! every colour at once. A click sets the fill of the selection, a right
//! click its outline, Ctrl+click mixes a tenth of the colour into the fill,
//! a click and hold shows the colour's shades; the wheel scrolls.

use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::rulers::Pixels;
use crate::ui::tips::RichTip;
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui};
use tracedraw_core::{Color, Command, Fill};

/// Height of a palette row at the default swatch size: a separator line,
/// the swatches in their frame and a pixel of space on each side.
pub const ROW_H: f32 = 25.0;
/// The side of a swatch at first, and the distance between two (the
/// frame line between them).
const SWATCH: f32 = 20.0;
#[cfg(test)]
const STRIDE: f32 = 21.0;
/// What a row holds besides its swatches across: the line, the frame
/// and a pixel of space on each side.
const ROW_PAD: f32 = ROW_H - SWATCH;

/// The side of a swatch of the default palette: Options, Customization,
/// Color Palette; the palette menu's Swatch Size; or Ctrl+wheel over a
/// palette (20 px at first).
pub fn swatch_side(app: &App) -> f32 {
    app.settings.palette.swatch_size()
}

/// From one swatch to the next: the side and the frame line between.
pub fn stride(app: &App) -> f32 {
    swatch_side(app) + 1.0
}

/// The height of a palette row of one line of swatches.
pub fn row_h(app: &App) -> f32 {
    swatch_side(app) + ROW_PAD
}

/// What a strip follows: the default palette's settings for the default
/// palette (and the document palette row under it, but for its own
/// swatch size), a palette bar's own for a further one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripPrefs {
    pub dock: crate::ui::bars::Dock,
    pub rows: u8,
    pub swatch: u8,
    pub float_size: [f32; 2],
}

/// The settings `which` follows.
pub fn strip_prefs(app: &App, which: Row) -> StripPrefs {
    let p = &app.settings.palette;
    let main = StripPrefs {
        dock: app.settings.bars.dock(crate::ui::bars::Bar::Palette),
        rows: p.rows,
        swatch: p.swatch_size,
        float_size: p.float_size,
    };
    match which {
        Row::Main => main,
        // A row under the drawing, one line, of its own swatch size.
        Row::Document => StripPrefs {
            dock: crate::ui::bars::Dock::Bottom,
            rows: 1,
            swatch: p.document_swatch(),
            ..main
        },
        Row::Extra(k) => match app.settings.palette_bars.get(k) {
            Some(b) => StripPrefs {
                dock: b.dock,
                rows: b.rows,
                swatch: b.swatch_size,
                float_size: b.float_size,
            },
            None => main,
        },
    }
}

/// The side of a swatch of `which`.
pub fn swatch_side_of(app: &App, which: Row) -> f32 {
    let s = strip_prefs(app, which).swatch;
    f32::from(s.clamp(crate::settings::SWATCH_MIN, crate::settings::SWATCH_MAX))
}

/// The height of a line of the list of colour names (#3512).
const NAME_LINE: f32 = 18.0;

/// The palette opened out as a list (#3512): each colour's swatch and
/// its name (its values when it has none), scrolling; a click fills, a
/// right click sets the outline. The colour picked and whether it is for
/// the outline.
fn name_list(
    ui: &mut Ui,
    id: egui::Id,
    colors: &[(String, Color)],
    size: egui::Vec2,
) -> Option<(Color, bool)> {
    let mut picked = None;
    ui.set_width(size.x);
    egui::ScrollArea::vertical()
        .id_salt(id.with("names"))
        .max_height(size.y)
        .auto_shrink([false, true])
        .show_rows(ui, NAME_LINE, colors.len(), |ui, range| {
            for i in range {
                let (name, c) = &colors[i];
                let (line, resp) =
                    ui.allocate_exact_size(vec2(size.x - 12.0, NAME_LINE), Sense::click());
                let painter = ui.painter();
                if resp.hovered() {
                    painter.rect_filled(line, 2.0, Tokens::tool_hover());
                }
                let cell = Rect::from_min_size(
                    line.min + vec2(2.0, 2.0),
                    vec2(NAME_LINE - 4.0, NAME_LINE - 4.0),
                );
                painter.rect_filled(cell, 0.0, crate::canvas::to_color32(*c));
                painter.rect_stroke(cell, 0.0, Stroke::new(1.0, FRAME), egui::StrokeKind::Outside);
                let label = if name.trim().is_empty() {
                    color_values(*c)
                } else {
                    crate::palette::shown_color_name(name, *c)
                };
                painter.with_clip_rect(line).text(
                    pos2(cell.right() + 6.0, line.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(12.0),
                    Tokens::text(),
                );
                let resp = resp.rich_tip(swatch_tip(name, *c));
                if resp.clicked() {
                    picked = Some((*c, false));
                }
                if resp.secondary_clicked() {
                    picked = Some((*c, true));
                }
            }
        });
    picked
}

/// From one swatch of `which` to the next.
pub fn stride_of(app: &App, which: Row) -> f32 {
    swatch_side_of(app, which) + 1.0
}

/// The most rows (or columns) a floating palette flows into.
pub const MAX_FLOAT_LINES: usize = 24;

/// How a floating palette lays its swatches in the room asked for
/// (`asked`, points, the title left out): a strip along the longer side,
/// as many lines across as whole swatches fit in the shorter one, never
/// shorter than the buttons and two swatches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flow {
    /// Columns: the strip runs down.
    pub vertical: bool,
    /// Rows (columns when vertical) of swatches.
    pub lines: usize,
    /// The strip's length.
    pub len: f32,
}

/// See [`Flow`]; `side` is the swatch side.
pub fn floating_flow(asked: [f32; 2], side: f32) -> Flow {
    let ok = |v: f32| if v.is_finite() { v.max(1.0) } else { 1.0 };
    let (w, h) = (ok(asked[0]), ok(asked[1]));
    let st = side + 1.0;
    let vertical = h > w;
    let (along, across) = if vertical { (h, w) } else { (w, h) };
    let lines = (((across - side - ROW_PAD) / st).floor() + 1.0).clamp(1.0, MAX_FLOAT_LINES as f32)
        as usize;
    Flow {
        vertical,
        lines,
        len: along.max(min_len(side)),
    }
}

/// The shortest a strip is: its buttons and two swatches.
pub fn min_len(side: f32) -> f32 {
    LEAD + TAIL + 1.0 + 2.0 * (side + 1.0)
}

/// How thick a strip of `lines` rows of swatches `side` wide is.
pub fn thickness_for(side: f32, lines: usize) -> f32 {
    side + ROW_PAD + lines.saturating_sub(1) as f32 * (side + 1.0)
}

/// The size of a floating strip's swatches and buttons (its window less
/// the title and the border): [`floating_flow`] made whole.
pub fn floating_body(app: &App, which: Row) -> (Flow, egui::Vec2) {
    let side = swatch_side_of(app, which);
    let flow = floating_flow(strip_prefs(app, which).float_size, side);
    let thick = thickness_for(side, flow.lines);
    let size = if flow.vertical {
        vec2(thick, flow.len)
    } else {
        vec2(flow.len, thick)
    };
    (flow, size)
}

/// The room a floating strip asks for to show `lines` lines, keeping its
/// length and its direction.
pub fn float_size_for_lines(app: &App, which: Row, lines: usize) -> [f32; 2] {
    let side = swatch_side_of(app, which);
    let (flow, _) = floating_body(app, which);
    let thick = thickness_for(side, lines.max(1));
    if flow.vertical {
        [thick, flow.len.max(thick + 1.0)]
    } else {
        [flow.len.max(thick + 1.0), thick]
    }
}

/// Whether `which` shows the document palette (its row, or a bar of it).
pub fn shows_document(app: &App, which: Row) -> bool {
    match which {
        Row::Document => true,
        Row::Extra(k) => app.extra_palettes.get(k).is_some_and(|r| r.document),
        Row::Main => false,
    }
}

/// The user's own palette `which` shows (a bar of its own, not the
/// document palette), when it takes colours dropped on it.
pub fn user_palette_of(app: &App, which: Row) -> Option<usize> {
    let Row::Extra(k) = which else {
        return None;
    };
    let r = app.extra_palettes.get(k).filter(|r| !r.document)?;
    app.palette_takes_colors(r.index).then_some(r.index)
}

/// The palette of [`App::palettes`] `which` shows (none for the
/// document palette).
pub fn palette_index_of(app: &App, which: Row) -> Option<usize> {
    match which {
        Row::Main => app.visible_palettes.first().copied(),
        Row::Document => None,
        Row::Extra(k) => app
            .extra_palettes
            .get(k)
            .filter(|r| !r.document && r.index < app.palettes.len())
            .map(|r| r.index),
    }
}

/// How many swatches `which` holds, the No Color well included.
pub fn swatch_count(app: &App, which: Row) -> usize {
    let n = if shows_document(app, which) {
        if app.has_document() {
            app.doc().palette.len()
        } else {
            0
        }
    } else {
        match which {
            Row::Extra(k) => app.extra_palettes.get(k).map_or(0, |r| r.colors.len()),
            _ => app.palette.len(),
        }
    };
    n + usize::from(app.settings.palette.show_no_color)
}
/// From a row's left edge to the frame of the first swatch.
const LEAD: f32 = 77.0;
/// Room for the scroll and expand buttons at the right.
const TAIL: f32 = 51.0;
const FRAME: Color32 = Color32::from_gray(90);
const NO_COLOR_LINE: Color32 = Color32::from_rgb(255, 64, 64);
/// Seconds a swatch is held before its shades pop up.
const HOLD: f64 = 0.5;
/// Seconds the right button is held on a swatch to open its menu when a
/// right click sets the outline.
const RIGHT_HOLD: f64 = 1.0;

/// Which palette a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    Main,
    Document,
    /// The `k`th palette shown after the first ([`App::extra_palettes`]).
    Extra(usize),
}

impl Row {
    /// A small number telling the rows apart in widget ids.
    fn key(self) -> u8 {
        match self {
            Row::Main => 0,
            Row::Document => 1,
            Row::Extra(k) => u8::try_from(k.saturating_add(2)).unwrap_or(u8::MAX),
        }
    }
}

/// A further palette shown in a strip of its own: which palette, its
/// colours (and as an RGB drawing shows them, worked out once when the
/// palettes change), and how far the strip is scrolled.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraRow {
    /// The palette in [`App::palettes`] (nothing for the document
    /// palette).
    pub index: usize,
    /// The bar shows the document palette.
    pub document: bool,
    pub colors: Vec<(String, Color)>,
    pub rgb: Vec<(String, Color)>,
    pub scroll: usize,
}

/// The default palette row.
pub fn palette_row(app: &mut App, ui: &mut Ui) {
    row(app, ui, Row::Main, false);
}

/// The document palette row.
pub fn document_palette_row(app: &mut App, ui: &mut Ui) {
    row(app, ui, Row::Document, false);
}

/// The strip of `which`, a row or (`vertical`) a column.
pub fn strip(app: &mut App, ui: &mut Ui, which: Row, vertical: bool) {
    row(app, ui, which, vertical);
}

/// The default palette as a column (docked on the left or the right).
pub fn palette_column(app: &mut App, ui: &mut Ui) {
    row(app, ui, Row::Main, true);
}

/// A strip's geometry: the row's design (left to right, the swatches
/// along it, 25 px across) laid along x for a row or along y for a
/// column.
#[derive(Clone, Copy)]
struct Axis {
    vertical: bool,
    origin: Pos2,
}

/// Where a strip's swatches lie on the screen, kept for colours dropped
/// among them (discussion #5217).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripGeom {
    pub rect: Rect,
    pub origin: Pos2,
    pub vertical: bool,
    pub stride: f32,
    pub cols: usize,
    pub lines: usize,
    pub scroll: usize,
    pub no_color: bool,
}

impl StripGeom {
    /// The place in the palette's list of colours a colour dropped at
    /// `at` goes to: before the swatch whose left half is under the
    /// pointer, after it on its right half. None off the strip.
    pub fn insert_index(&self, at: Pos2) -> Option<usize> {
        if !self.rect.contains(at) {
            return None;
        }
        let (along, across) = if self.vertical {
            (at.y - self.origin.y, at.x - self.origin.x)
        } else {
            (at.x - self.origin.x, at.y - self.origin.y)
        };
        let st = self.stride.max(1.0);
        let col = ((along - LEAD - 1.0) / st).round().max(0.0) as usize;
        let col = col.min(self.cols.max(1));
        let line = ((across - 3.0) / st).floor().max(0.0) as usize;
        let line = line.min(self.lines.max(1) - 1);
        let slot = self.scroll + line * self.cols.max(1) + col;
        Some(slot.saturating_sub(usize::from(self.no_color)))
    }
}

impl Axis {
    /// The rectangle `len` long and `thick` across, starting `along` the
    /// strip and `across` from its edge.
    fn rect(&self, along: f32, across: f32, len: f32, thick: f32) -> Rect {
        if self.vertical {
            Rect::from_min_size(
                pos2(self.origin.x + across, self.origin.y + along),
                vec2(thick, len),
            )
        } else {
            Rect::from_min_size(
                pos2(self.origin.x + along, self.origin.y + across),
                vec2(len, thick),
            )
        }
    }

    fn point(&self, along: f32, across: f32) -> Pos2 {
        self.rect(along, across, 0.0, 0.0).min
    }

    /// A vector `along` the strip and `across` it.
    fn vec(&self, along: f32, across: f32) -> egui::Vec2 {
        if self.vertical {
            vec2(across, along)
        } else {
            vec2(along, across)
        }
    }
}

fn colors_of(app: &App, which: Row) -> Vec<(String, Color)> {
    if which != Row::Document && shows_document(app, which) {
        return colors_of(app, Row::Document);
    }
    match which {
        // An RGB drawing gets the palette's colours as RGB, so what it
        // applies is RGB too; spot inks and registration stay (#483).
        // Worked out when the palette changes, not every frame (#620).
        Row::Main if rgb_drawing(app) => app.palette_rgb.clone(),
        Row::Main => app.palette.clone(),
        Row::Document if !app.has_document() => Vec::new(),
        Row::Document => app
            .doc()
            .palette
            .iter()
            .map(|c| (name_of(app, *c), *c))
            .collect(),
        Row::Extra(k) => match app.extra_palettes.get(k) {
            Some(r) if rgb_drawing(app) => r.rgb.clone(),
            Some(r) => r.colors.clone(),
            None => Vec::new(),
        },
    }
}

/// The value the palette itself holds at `i` when an RGB drawing shows
/// its bar `which` in RGB; `None` otherwise (#4128).
fn palette_value(app: &App, which: Row, i: usize) -> Option<Color> {
    if !rgb_drawing(app) || which == Row::Document || shows_document(app, which) {
        return None;
    }
    let own = match which {
        Row::Main => &app.palette,
        Row::Extra(k) => &app.extra_palettes.get(k)?.colors,
        Row::Document => return None,
    };
    own.get(i).map(|(_, c)| *c)
}

/// `palette` as an RGB drawing shows it: the default palette's colours
/// take the RGB default palette's values, defined directly, found by name
/// and colour so a palette edited in the Palette Editor keeps them (#620);
/// other colours their inks as RGB ([`in_rgb`]).
pub fn as_rgb(palette: &[(String, Color)]) -> Vec<(String, Color)> {
    palette
        .iter()
        .map(|(n, c)| match DEFAULTS.get(n.as_str()) {
            Some((cmyk, rgb)) if cmyk == c => (n.clone(), *rgb),
            _ => (n.clone(), in_rgb(*c)),
        })
        .collect()
}

/// The default palette's colours by name: their CMYK value and the RGB
/// one they show as in an RGB drawing.
static DEFAULTS: std::sync::LazyLock<std::collections::HashMap<String, (Color, Color)>> =
    std::sync::LazyLock::new(|| {
        crate::palette::default_cmyk()
            .into_iter()
            .zip(crate::palette::default_rgb())
            .map(|((n, cmyk), (_, rgb))| (n, (cmyk, rgb)))
            .collect()
    });

/// Whether the palettes show their colours as RGB: the drawing's
/// primary colour mode is RGB (#483) and no palette of RGB colours is
/// shown. With an RGB palette open beside it, a CMYK palette keeps its
/// own colours, so the two do not look the same and the one clicked
/// applies its own kind of colour (#5220).
fn rgb_drawing(app: &App) -> bool {
    app.has_document()
        && app.doc().metadata.primary_color_mode == tracedraw_core::document::PrimaryColorMode::Rgb
        && !rgb_palette_shown(app)
}

/// Whether a palette shown in a bar holds RGB colours (spot inks and
/// registration aside), such as the RGB default palette.
fn rgb_palette_shown(app: &App) -> bool {
    app.visible_palettes.iter().any(|&i| {
        app.palettes.get(i).is_some_and(|p| {
            let mut own = p
                .colors
                .iter()
                .filter(|(_, c)| !matches!(c, Color::Spot { .. } | Color::Registration))
                .peekable();
            own.peek().is_some() && own.all(|(_, c)| c.model_name() == "RGB")
        })
    })
}

/// `c` as an RGB colour, a spot ink or registration as it is. A CMYK
/// colour takes the plain RGB of its inks, not the press simulation: each
/// channel is 255 (1 - min(1, ink + K)), so the palette's black is 0 0 0,
/// its red 255 0 0, its tints the matching RGB tints and C20 M80 K20
/// 153 0 204 (#620).
fn in_rgb(c: Color) -> Color {
    match c {
        Color::Spot { .. } | Color::Registration => c,
        Color::Cmyk { c, m, y, k } => {
            let ink = |v: f32| 1.0 - (v.clamp(0.0, 1.0) + k.clamp(0.0, 1.0)).min(1.0);
            let byte = |v: f32| (ink(v) * 255.0).round() as u8;
            Color::rgb8(byte(c), byte(m), byte(y))
        }
        _ => c.convert_to("RGB"),
    }
}

/// The name of `c`: a spot ink's of the drawing, else its name in the
/// default palette or the palettes shown; empty when it has none.
pub fn name_of(app: &App, c: Color) -> String {
    // A spot colour of the drawing goes by its ink's name, such as the
    // CutContour ink TraceCut adds (#2186).
    if let Color::Spot { ink, .. } = c {
        if let Some(i) = app.has_document().then(|| app.doc().ink(ink)).flatten() {
            if !i.name.is_empty() {
                return i.name.clone();
            }
        }
    }
    // A name given to it in the document palette (#2187).
    if let Some(n) = app
        .has_document()
        .then(|| app.doc().palette_name_of(c))
        .flatten()
    {
        return n.to_string();
    }
    palette_name_of(app, c)
}

/// The name a palette (the default one, then the others) gives colour
/// `c`, or an empty one.
pub fn palette_name_of(app: &App, c: Color) -> String {
    app.palette
        .iter()
        .chain(app.palettes.iter().flat_map(|p| p.colors.iter()))
        .find(|(_, pc)| *pc == c)
        .map(|(n, _)| n.clone())
        .unwrap_or_default()
}

/// The mark of a spot colour's swatch: a small dot in its lower right
/// corner, white on a dark colour and black on a light one, so a spot
/// ink stands out from the process colours beside it (#2321).
pub fn spot_mark(painter: &egui::Painter, cell: Rect, c: tracedraw_core::Color) {
    let side = cell.width().min(cell.height());
    if side < 6.0 {
        return;
    }
    let r = (side * 0.14).clamp(1.5, 3.0);
    let at = cell.right_bottom() - vec2(r + 2.0, r + 2.0);
    let (dot, ring) = mark_colors(c);
    painter.circle(at, r, dot, Stroke::new(0.5, ring));
}

/// The colours of a mark on a swatch of `c`: the mark itself and its thin
/// edge, black on a light colour and white on a dark one.
fn mark_colors(c: tracedraw_core::Color) -> (Color32, Color32) {
    let [red, green, blue] = c.to_rgb8();
    let light = 0.299 * red as f32 + 0.587 * green as f32 + 0.114 * blue as f32 > 140.0;
    if light {
        (Color32::BLACK, Color32::WHITE)
    } else {
        (Color32::WHITE, Color32::BLACK)
    }
}

/// The mark of an overprinting fill or outline on a swatch: a small ring
/// in its lower left corner (the spot colour's dot sits in the lower
/// right), so a colour that prints over the inks beneath it is told from
/// one that knocks them out (#2455).
pub fn overprint_mark(painter: &egui::Painter, cell: Rect, c: tracedraw_core::Color) {
    let side = cell.width().min(cell.height());
    if side < 6.0 {
        return;
    }
    let r = (side * 0.14).clamp(1.5, 3.0);
    let at = cell.left_bottom() + vec2(r + 2.0, -(r + 2.0));
    let (ring, edge) = mark_colors(c);
    painter.circle_stroke(at, r + 0.5, Stroke::new(0.5, edge));
    painter.circle_stroke(at, r, Stroke::new(1.0, ring));
}

/// The marks a fill or outline swatch of `c` carries: the spot colour's
/// dot, and the ring when the colour overprints.
pub fn swatch_marks(
    painter: &egui::Painter,
    cell: Rect,
    c: tracedraw_core::Color,
    overprint: bool,
) {
    if matches!(c, tracedraw_core::Color::Spot { .. }) {
        spot_mark(painter, cell, c);
    }
    if overprint {
        overprint_mark(painter, cell, c);
    }
}

/// Tooltip of a swatch: the colour's name, then its values.
pub fn swatch_tip(name: &str, c: Color) -> String {
    let values = color_values(c);
    if name.is_empty() {
        values
    } else {
        // A built-in palette's name in the interface's language (#6395).
        let name = crate::palette::shown_color_name(name, c);
        format!("{name}\n{values}")
    }
}

/// A swatch's tooltip: the colour's name in bold, then its values one
/// per line (#1082).
pub fn swatch_tip_ui(ui: &mut Ui, name: &str, c: Color) {
    ui.spacing_mut().item_spacing.y = 1.0;
    let size = ui.style().text_styles[&egui::TextStyle::Body].size;
    if !name.is_empty() {
        let name = crate::palette::shown_color_name(name, c);
        ui.label(egui::RichText::new(name).font(crate::theme::bold(size)));
    }
    ui.label(color_lines(c));
}

/// A colour's values one per line ("C: 0", "M: 60", ...).
pub fn color_lines(c: Color) -> String {
    match c {
        Color::Cmyk { .. } | Color::Rgb { .. } => color_values(c)
            .split(' ')
            .collect::<Vec<_>>()
            .chunks(2)
            .map(|p| p.join(" "))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => color_values(c),
    }
}

/// Values as the palette tooltips show them.
pub fn color_values(c: Color) -> String {
    let pct = |v: f32| (v * 100.0).round() as i32;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as i32;
    match c {
        Color::Cmyk { c, m, y, k } => {
            format!("C: {} M: {} Y: {} K: {}", pct(c), pct(m), pct(y), pct(k))
        }
        Color::Rgb { r, g, b } => format!("R: {} G: {} B: {}", byte(r), byte(g), byte(b)),
        Color::Gray { v } => crate::i18n::trf("palette.gray_value", &[("v", &byte(v).to_string())]),
        // A spot colour: its tint and the process colour it stands for;
        // its name (the ink's) goes above, not its number (#2186).
        Color::Spot {
            tint, c, m, y, k, ..
        } => {
            let t = if tint.is_finite() { tint } else { 1.0 };
            format!(
                "{}% {}",
                pct(t.clamp(0.0, 1.0)),
                color_values(Color::Cmyk { c, m, y, k })
            )
        }
        other => crate::app::color_description(other),
    }
}

fn scroll_of(app: &mut App, which: Row) -> &mut usize {
    match which {
        Row::Main => &mut app.palette_scroll,
        Row::Document => &mut app.doc_palette_scroll,
        Row::Extra(k) if k < app.extra_palettes.len() => &mut app.extra_palettes[k].scroll,
        // A strip gone since: nothing scrolls it.
        Row::Extra(_) => &mut app.palette_scroll_spare,
    }
}

/// How thick the strip of `which` is: one row of swatches, and one more
/// swatch for each further row (#610).
pub fn thickness(app: &App, which: Row) -> f32 {
    thickness_for(swatch_side_of(app, which), lines_of(app, which))
}

/// Rows of swatches in the strip of `which` (the document palette row
/// has one): a floating strip's flow from its size, a docked one's
/// setting, "Fit" as many as show every colour in the length it had
/// last, at most [`crate::settings::MAX_ROWS`].
pub fn lines_of(app: &App, which: Row) -> usize {
    if which == Row::Document {
        return 1;
    }
    let prefs = strip_prefs(app, which);
    let side = swatch_side_of(app, which);
    if prefs.dock == crate::ui::bars::Dock::Floating {
        return floating_flow(prefs.float_size, side).lines;
    }
    crate::settings::rows_of(prefs.rows).unwrap_or_else(|| fit_lines(app, which))
}

/// The rows "Fit" gives `which`: every colour in the length it had
/// last.
pub fn fit_lines(app: &App, which: Row) -> usize {
    let len = app.palette_lens.get(&which.key()).copied().unwrap_or(800.0);
    let cols = visible_slots(len, stride_of(app, which));
    swatch_count(app, which)
        .div_ceil(cols.max(1))
        .clamp(1, usize::from(crate::settings::MAX_ROWS))
}

/// How many swatches `stride` apart fit in a row of this width (the No
/// Color well counts as one).
pub fn visible_slots(width: f32, stride: f32) -> usize {
    ((width - LEAD - TAIL - 1.0) / stride.max(1.0))
        .floor()
        .max(1.0) as usize
}

fn row(app: &mut App, ui: &mut Ui, which: Row, vertical: bool) {
    let lines = lines_of(app, which);
    let thick = thickness(app, which);
    let sw = swatch_side_of(app, which);
    let st = stride_of(app, which);
    let is_doc = shows_document(app, which);
    let size = if vertical {
        vec2(thick, ui.available_height())
    } else {
        vec2(ui.available_width(), thick)
    };
    let (rect, bg) = ui.allocate_exact_size(size, Sense::click());
    if which == Row::Document {
        app.doc_palette_rect = Some(rect);
    }
    app.palette_strip_rects.push((which, rect));
    // A palette of the user's takes colours dropped on its bar.
    let own = user_palette_of(app, which);
    if let Some(i) = own {
        app.palette_drop_rects.retain(|(k, _)| *k != i);
        app.palette_drop_rects.push((i, rect));
    }
    let hint = if is_doc {
        Some("palette.document_hint")
    } else {
        own.map(|_| "palette.user_empty_hint")
    };
    let painter = ui.painter_at(rect);
    let ax = Axis {
        vertical,
        origin: pos2(rect.left().round(), rect.top().round()),
    };
    let len = if vertical {
        rect.height()
    } else {
        rect.width()
    }
    .round();
    // The length kept for "Fit", which counts the swatches a line holds.
    if app.palette_lens.get(&which.key()) != Some(&len) {
        app.palette_lens.insert(which.key(), len);
        if crate::settings::rows_of(strip_prefs(app, which).rows).is_none() {
            ui.ctx().request_repaint();
        }
    }
    let mut px = Pixels::default();
    px.rect(ax.rect(0.0, 0.0, len, 1.0), crate::theme::Tokens::border());
    // Swatch frames start 2 px from the strip's edge.
    const EDGE: f32 = 2.0;
    // Grip: dots in a zigzag; dragging it moves the palette. Locked bars
    // show no grip, and a floating palette moves by its title.
    let floating = strip_prefs(app, which).dock == crate::ui::bars::Dock::Floating;
    if !app.settings.bars.locked && !floating {
        for i in 0..5 {
            let c = EDGE + 1.0 + 4.0 * i as f32;
            let a = ax.point(3.0, c);
            px.dot(a.x, a.y, crate::theme::Tokens::text_dim());
            let b = ax.point(7.0, c);
            px.dot(b.x, b.y, crate::theme::Tokens::text_dim());
            let m = ax.point(5.0, c + 2.0);
            px.dot(m.x, m.y, crate::theme::Tokens::text_dim());
        }
    }
    px.paint(&painter);
    let grip_rect = ax.rect(0.0, 0.0, 11.0, thick);
    match which {
        // A palette bar of its own moves by itself.
        Row::Extra(k) if !floating => {
            crate::ui::palette_bars::grip_zone(app, ui, k, grip_rect);
        }
        Row::Extra(_) => {}
        // The document palette row moves by itself too (as a bar of its
        // own), never the default palette above it.
        Row::Document if !floating => {
            crate::ui::palette_bars::document_grip_zone(app, ui, grip_rect);
        }
        Row::Main if !floating => {
            crate::ui::bars::grip_zone(
                app,
                ui,
                crate::ui::bars::Bar::Palette,
                grip_rect,
                which.key(),
            );
        }
        _ => {}
    }

    let colors = colors_of(app, which);
    let no_color = app.settings.palette.show_no_color;
    let count = colors.len() + usize::from(no_color);
    // Several rows fill line by line: each line holds the next run of the
    // palette, and the strip scrolls a swatch at a time (#610).
    let cols = visible_slots(len, st);
    let slots = cols * lines;
    let max_scroll = count.saturating_sub(slots);
    let scroll = (*scroll_of(app, which)).min(max_scroll);
    *scroll_of(app, which) = scroll;
    if which == Row::Main {
        app.main_palette_strip = Some(StripGeom {
            rect,
            origin: ax.origin,
            vertical,
            stride: st,
            cols,
            lines,
            scroll,
            no_color,
        });
    }

    // The palette menu button.
    let menu_rect = ax.rect(13.0, EDGE, 15.0, 22.0);
    let menu_resp = ui.interact(
        menu_rect,
        ui.id().with(("palette_menu", which.key())),
        Sense::click(),
    );
    let c = menu_rect.center();
    painter.add(egui::epaint::PathShape::convex_polygon(
        vec![
            c + ax.vec(-2.0, -4.5),
            c + ax.vec(3.0, 0.5),
            c + ax.vec(-2.0, 5.5),
        ],
        crate::theme::Tokens::text_dim(),
        Stroke::NONE,
    ));
    let menu_resp = menu_resp.rich_tip(tr("palette.menu_tip"));
    crate::ui::context_menus::filter_popup_with(
        egui::Popup::menu(&menu_resp)
            .id(egui::Id::new(("palette_menu_popup", which.key())))
            .style(crate::ui::menus::menu_popup_style),
        &app.settings.context_menus,
        menu_location(app, which),
        &menu_dynamic_items(app, which, menu_location(app, which)),
    )
    .show(|ui| {
        let _scope = crate::ui::context_menus::Scope::new(
            &app.settings.context_menus,
            menu_location(app, which),
        );
        crate::ui::menus::body(ui, |ui| menu(app, ui, which));
    });
    // A double click on the row outside the swatches edits its palette
    // (#2138).
    if bg.double_clicked() {
        if let Some(i) = palette_index_of(app, which) {
            app.open_palette_editor(i);
        } else if shows_document(app, which) {
            app.open_palette_editor(crate::ui::palette_editor::DOCUMENT);
        }
    }
    // A right click on the row outside the swatches opens the same menu.
    crate::ui::context_menus::filter_popup_with(
        egui::Popup::context_menu(&bg)
            .id(egui::Id::new(("palette_context_popup", which.key())))
            .style(crate::ui::menus::menu_popup_style),
        &app.settings.context_menus,
        menu_location(app, which),
        &menu_dynamic_items(app, which, menu_location(app, which)),
    )
    .show(|ui| {
        let _scope = crate::ui::context_menus::Scope::new(
            &app.settings.context_menus,
            menu_location(app, which),
        );
        crate::ui::menus::body(ui, |ui| menu(app, ui, which));
    });

    // The eyedropper: only the document palette takes new colours.
    let drop_rect = ax.rect(34.0, EDGE + 2.0, 18.0, 18.0);
    let can_sample = is_doc && app.drawing_shown();
    let drop_resp = ui.interact(
        drop_rect,
        ui.id().with(("palette_dropper", which.key())),
        if can_sample {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let active = is_doc && app.pending_palette_sample;
    if active || (can_sample && drop_resp.hovered()) {
        painter.rect(
            drop_rect.expand(1.0),
            0.0,
            if active {
                Tokens::tool_active()
            } else {
                Tokens::tool_hover()
            },
            Stroke::new(1.0, Color32::from_rgb(0x99, 0xD1, 0xFF)),
            egui::StrokeKind::Inside,
        );
    }
    crate::ui::icons::draw(
        &painter,
        drop_rect.shrink(1.0),
        crate::tools::Tool::ColorEyedropper,
        if can_sample {
            Tokens::text()
        } else {
            crate::theme::Tokens::icon_off()
        },
    );
    if can_sample {
        let drop_resp = drop_resp.rich_tip(tr("palette.eyedropper_tip"));
        if drop_resp.clicked() {
            app.pending_palette_sample = !app.pending_palette_sample;
            if app.pending_palette_sample {
                app.status = tr("status.palette_sample");
            }
        }
    }

    // Scroll arrows.
    let left = ax.rect(58.0, EDGE, 16.0, 22.0);
    if chevron(app, ui, left, -1, scroll > 0, which, vertical) {
        *scroll_of(app, which) = scroll.saturating_sub(1);
    }
    let right = ax.rect(len - 49.0, EDGE, 16.0, 22.0);
    if chevron(app, ui, right, 1, scroll < max_scroll, which, vertical) {
        *scroll_of(app, which) = (scroll + 1).min(max_scroll);
    }
    let expand = ax.rect(len - 29.0, EDGE, 18.0, 22.0);
    let expand_resp = ui
        .interact(
            expand,
            ui.id().with(("palette_expand", which.key())),
            Sense::click(),
        )
        .rich_tip(tr("palette.expand_tip"));
    double_chevron(
        &painter,
        expand.center(),
        if count > 0 {
            crate::theme::Tokens::text_dim()
        } else {
            crate::theme::Tokens::icon_off()
        },
        vertical,
    );
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("palette_expand_rect", which.key())), expand));
    if expand_resp.clicked() && count > 0 {
        app.palette_expanded = if app.palette_expanded == Some(which) {
            None
        } else {
            Some(which)
        };
    }

    // The swatches.
    let strip = ax.point(LEAD, 0.0);
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new(("palette_strip", which.key())), strip);
        d.insert_temp(
            egui::Id::new(("palette_strip_vertical", which.key())),
            vertical,
        );
    });
    let shown = slots.min(count.saturating_sub(scroll));
    if shown == 0 {
        if let Some(hint) = hint.filter(|_| !vertical) {
            painter.text(
                ax.point(LEAD + 8.0, EDGE + 11.0),
                Align2::LEFT_CENTER,
                tr(hint),
                FontId::proportional(11.0),
                Tokens::text_dim(),
            );
        }
        return;
    }
    let mut px = Pixels::default();
    // One frame per line, as long as the swatches it holds.
    for line in 0..shown.div_ceil(cols) {
        let n = cols.min(shown - line * cols);
        px.rect(
            ax.rect(LEAD, EDGE + line as f32 * st, n as f32 * st + 1.0, st + 1.0),
            FRAME,
        );
    }
    px.paint(&painter);
    // Ctrl+wheel over the strip sizes its swatches, no other palette's
    // (#2900); the plain wheel scrolls it.
    if let Some(steps) = crate::ui::bars::ctrl_wheel_steps(
        ui,
        rect,
        ui.id().with(("palette_size_wheel", which.key())),
    ) {
        let now = strip_prefs(app, which).swatch;
        crate::ui::palette_bars::set_swatch(
            app,
            which,
            crate::settings::swatch_resized(now, steps),
        );
    }
    // The plain wheel: a swatch a notch, on the desktop and in the
    // browser alike (#1406).
    let steps = if ui.rect_contains_pointer(rect) {
        crate::ui::field::wheel_steps_with(
            ui,
            ui.id().with(("palette_scroll_wheel", which.key())),
            |m| !(m.ctrl || m.command),
            true,
        )
        .unwrap_or(0)
    } else {
        0
    };
    let by = steps.unsigned_abs() as usize;
    if steps < 0 {
        *scroll_of(app, which) = (scroll + by).min(max_scroll);
    } else if steps > 0 {
        *scroll_of(app, which) = scroll.saturating_sub(by);
    }
    // A finger dragged along a strip longer than its room scrolls it with
    // the finger, a swatch for every swatch's width; one dragged off the
    // strip drags a colour as before (#1997). Known before the swatches
    // are drawn, so the one under the finger drags and fills nothing.
    if ui.input(|i| i.has_touch_screen()) {
        let key = egui::Id::new(("palette_finger", which.key()));
        let before: Option<crate::ui::overflow::Grab> = ui.ctx().data(|d| d.get_temp(key));
        let mut grab = before;
        if max_scroll > 0 {
            let room = ax.rect(LEAD, 0.0, (len - LEAD - TAIL).max(0.0), thick);
            let was = scroll as f32 * st;
            if let Some(pos) =
                crate::ui::overflow::finger_slide(ui, key, &mut grab, room, !vertical, was)
            {
                let to = (pos / st).round().max(0.0) as usize;
                *scroll_of(app, which) = to.min(max_scroll);
                app.palette_drag = None;
            }
        } else {
            grab = None;
        }
        if grab != before {
            ui.ctx().data_mut(|d| match grab {
                Some(g) => {
                    d.insert_temp(key, g);
                }
                None => {
                    d.remove::<crate::ui::overflow::Grab>(key);
                }
            });
        }
    }
    for slot in 0..shown {
        let index = scroll + slot;
        let cell = ax.rect(
            LEAD + 1.0 + (slot % cols) as f32 * st,
            EDGE + 1.0 + (slot / cols) as f32 * st,
            sw,
            sw,
        );
        let color_index = if no_color {
            index.checked_sub(1)
        } else {
            Some(index)
        };
        let entry = color_index.and_then(|i| colors.get(i));
        swatch(app, ui, &painter, cell, entry, which, index, color_index);
    }
    if let Some(hint) = hint.filter(|_| shown < slots && colors.is_empty() && !vertical) {
        painter.text(
            ax.point(LEAD + shown as f32 * st + 9.0, EDGE + 11.0),
            Align2::LEFT_CENTER,
            tr(hint),
            FontId::proportional(11.0),
            Tokens::text_dim(),
        );
    }
}

/// One swatch; `entry` is `None` for the No Color well.
#[allow(clippy::too_many_arguments)]
/// Show Color Names turned on or off from `which` row's menu: on, the
/// row opens out at once as the list of names (the names only show in
/// that list, so the choice seemed to do nothing, #3790); off, the list
/// closes.
pub(crate) fn toggle_color_names(app: &mut App, which: Row) {
    let on = !app.settings.palette.show_names;
    app.settings.palette.show_names = on;
    app.settings.save();
    if on {
        if !colors_of(app, which).is_empty() {
            app.palette_expanded = Some(which);
        }
    } else if app.palette_expanded == Some(which) {
        app.palette_expanded = None;
    }
}

fn swatch(
    app: &mut App,
    ui: &mut Ui,
    painter: &egui::Painter,
    cell: Rect,
    entry: Option<&(String, Color)>,
    which: Row,
    index: usize,
    color_index: Option<usize>,
) {
    let id = ui.id().with(("swatch", which.key(), index));
    // Nothing to colour on the Welcome Screen or with no drawing open:
    // the swatches keep their colours and their tooltips but take no
    // clicks or drags (#482, #1082).
    let sense = if app.drawing_shown() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(cell, id, sense);
    match entry {
        None => {
            painter.rect_filled(cell, 0.0, Color32::WHITE);
            painter.line_segment(
                [
                    cell.left_bottom() + vec2(2.5, -2.5),
                    cell.right_top() + vec2(-2.5, 2.5),
                ],
                Stroke::new(1.0, NO_COLOR_LINE),
            );
        }
        Some((_, c)) => {
            painter.rect_filled(cell, 0.0, crate::canvas::to_color32(*c));
            if matches!(c, tracedraw_core::Color::Spot { .. }) {
                spot_mark(painter, cell, *c);
            }
        }
    }
    let current = shows_document(app, which)
        && color_index.is_some()
        && app.doc_palette_current == color_index;
    if resp.hovered() || resp.is_pointer_button_down_on() || current {
        // A white frame around the swatch under the pointer.
        let mut px = Pixels::default();
        let o = cell.expand(1.0);
        px.rect(
            Rect::from_min_size(o.min, vec2(o.width(), 1.0)),
            Color32::WHITE,
        );
        px.rect(
            Rect::from_min_size(pos2(o.left(), o.bottom() - 1.0), vec2(o.width(), 1.0)),
            Color32::WHITE,
        );
        px.rect(
            Rect::from_min_size(o.min, vec2(1.0, o.height())),
            Color32::WHITE,
        );
        px.rect(
            Rect::from_min_size(pos2(o.right() - 1.0, o.top()), vec2(1.0, o.height())),
            Color32::WHITE,
        );
        px.paint(painter);
    }
    let resp = match entry {
        None => resp.rich_tip(tr("palette.no_color_tip")),
        Some((name, c)) => {
            let source = color_index.and_then(|i| palette_value(app, which, i));
            resp.on_hover_ui(|ui| {
                swatch_tip_ui(ui, name, *c);
                // A CMYK palette in an RGB drawing applies RGB: the
                // palette's own values show too, so it is seen as the
                // palette chosen (#4128).
                if let Some(p) = source.filter(|p| p != c) {
                    let size = ui.style().text_styles[&egui::TextStyle::Small].size;
                    ui.label(
                        egui::RichText::new(crate::i18n::trf(
                            "palette.rgb_drawing_source",
                            &[("v", &color_values(p))],
                        ))
                        .size(size)
                        .color(Tokens::text_dim()),
                    );
                }
            })
        }
    };

    // Dragging the colour: inside an object it fills it, on its outline
    // it colours the outline, on the document palette it joins it. A
    // finger sliding the strip along drags no colour, and the swatch it
    // lifts from takes no click (#1997).
    let sliding = || crate::ui::overflow::finger_sliding(ui.ctx());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && app.palette_shades.is_none()
        && !sliding()
    {
        app.palette_drag = Some(entry.map(|(_, c)| *c));
    }
    if app.palette_drag.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.palette_drag = None;
    }
    if resp.dragged() {
        if let (Some(color), Some(pos)) = (app.palette_drag, ui.ctx().pointer_latest_pos()) {
            drag_chip(app, ui.ctx(), color, pos);
        }
    }
    // A press that slipped a few pixels but was let go on the swatch it
    // began on is a click, not a drag: egui counts any move past its
    // click distance as a drag, and the colour went nowhere (#1336).
    // The same for the right button, which sets the outline.
    let on_cell = ui
        .ctx()
        .pointer_latest_pos()
        .is_some_and(|pos| cell.contains(pos));
    let slipped_click = resp.drag_stopped_by(egui::PointerButton::Primary) && on_cell && !sliding();
    let slipped_right = resp.drag_stopped_by(egui::PointerButton::Secondary) && on_cell;
    if resp.drag_stopped() {
        let dragged = app.palette_drag.take();
        if !slipped_click && !slipped_right {
            if let (Some(color), Some(pos)) = (dragged, ui.ctx().pointer_latest_pos()) {
                app.drop_color(color, pos);
            }
        }
    }

    // A finger has no right button: held on the swatch and let go, it
    // sets the outline; held for a second, the shades (#1611, #1707).
    let touch_outline = touch_hold(app, ui, &resp, cell, entry, id);

    // Click and hold: the colour's shades (a finger's are above).
    if let Some((_, c)) = entry {
        if resp.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_down() && !i.any_touches())
            && app.palette_shades.is_none()
        {
            let held = ui.input(|i| {
                i.pointer
                    .press_start_time()
                    .map(|t| i.time - t)
                    .unwrap_or(0.0)
            });
            if held >= HOLD && !resp.dragged() {
                app.palette_shades = Some((*c, cell.center_top()));
                ui.ctx()
                    .data_mut(|d| d.insert_temp(shades_fired_id(), true));
            } else {
                ui.ctx().request_repaint();
            }
        }
    }
    let fired = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(shades_fired_id()))
        .unwrap_or(false);
    if fired && (resp.clicked() || resp.drag_stopped()) {
        // The release that ends a hold does not apply the colour.
        ui.ctx().data_mut(|d| d.remove::<bool>(shades_fired_id()));
        return;
    }
    // Only that release: once the button is up (the hold ended over the
    // shades, or held past a click's time), the mark goes, or it took the
    // next click on any swatch and the colour was not applied (#1336).
    if fired && ui.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
        ui.ctx().data_mut(|d| d.remove::<bool>(shades_fired_id()));
    }

    if (resp.clicked() || slipped_click) && !touch_outline {
        if shows_document(app, which) {
            app.doc_palette_current = color_index;
        }
        match entry {
            _ if alt_click_outline(app, ui.ctx()) => right_click_outline(app, ui, entry),
            _ if app.area_fill_swatch(entry.map(|(_, c)| *c), false) => {}
            None if app.pixel_edit.is_some() => {}
            None => app.apply_fill(Fill::None),
            Some((_, c)) => {
                if ui.input(|i| i.modifiers.ctrl) {
                    app.mix_into_fill(*c);
                } else {
                    app.palette_fill(*c);
                }
            }
        }
    }
    // A double click on a colour edits it in the Palette Editor: its
    // name, value and whether it is a spot ink (#2580). The first click
    // has applied it, as in the reference program.
    if resp.double_clicked() && !touch_outline {
        if let Some(ci) = color_index.filter(|_| entry.is_some()) {
            if shows_document(app, which) {
                app.open_palette_editor_at(crate::ui::palette_editor::DOCUMENT, ci);
            } else if let Some(i) = palette_index_of(app, which) {
                app.open_palette_editor_at(i, ci);
            }
        }
    }
    let scene = if shows_document(app, which) {
        "palette_document_swatch"
    } else {
        "palette_swatch"
    };
    let menu_id = egui::Id::new(("palette_swatch_menu", which.key(), index));
    if app.settings.palette.right_click_outline {
        // A right click sets the outline; held for a second it opens the
        // palette menu instead (the release then does nothing).
        if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.secondary_down()) {
            let held = ui.input(|i| {
                i.pointer
                    .press_start_time()
                    .map(|t| i.time - t)
                    .unwrap_or(0.0)
            });
            let open = egui::Popup::is_id_open(ui.ctx(), menu_id);
            if held >= RIGHT_HOLD && !open {
                ui.ctx().data_mut(|d| d.insert_temp(menu_id, true));
            } else if !open {
                ui.ctx().request_repaint();
            }
        }
        let hold_open = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(menu_id))
            .unwrap_or(false);
        // Not a right click that makes a copy during a drag on the canvas,
        // nor egui's long press of a finger (the hold above sets it).
        if (resp.secondary_clicked() || slipped_right)
            && !resp.long_touched()
            && !hold_open
            && !app.transforming()
        {
            right_click_outline(app, ui, entry);
        }
        crate::ui::context_menus::filter_popup_with(
            egui::Popup::menu(&resp)
                .id(menu_id)
                .open_memory(hold_open.then_some(egui::SetOpenCommand::Bool(true)))
                .at_pointer_fixed()
                .style(crate::ui::menus::menu_popup_style),
            &app.settings.context_menus,
            scene,
            &menu_dynamic_items(app, which, scene),
        )
        .show(|ui| {
            let _scope = crate::ui::context_menus::Scope::new(&app.settings.context_menus, scene);
            crate::ui::menus::body(ui, |ui| swatch_menu(app, ui, which, color_index));
        });
    } else {
        // With the menu on a right click, Ctrl or Alt held sets the
        // outline instead, without the menu (#2132).
        let keyed = ui.input(|i| i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command);
        if keyed && resp.secondary_clicked() && !app.transforming() {
            right_click_outline(app, ui, entry);
            return;
        }
        crate::ui::context_menus::filter_popup_with(
            egui::Popup::context_menu(&resp)
                .id(menu_id)
                .style(crate::ui::menus::menu_popup_style),
            &app.settings.context_menus,
            scene,
            &menu_dynamic_items(app, which, scene),
        )
        .show(|ui| {
            let _scope = crate::ui::context_menus::Scope::new(&app.settings.context_menus, scene);
            crate::ui::menus::body(ui, |ui| swatch_menu(app, ui, which, color_index));
        });
    }
}

/// With Options > Color Palette "Alt+click sets the outline" on (#5906),
/// a click on a swatch with Alt held colours the outline, as a right
/// click does. Off at first: the click colours the fill.
fn alt_click_outline(app: &App, ctx: &egui::Context) -> bool {
    app.settings.palette.alt_click_outline && ctx.input(|i| i.modifiers.alt)
}

/// A right click on a swatch that sets the outline: Ctrl held mixes a
/// tenth of the colour into the outline, as Ctrl+click mixes into the
/// fill; otherwise the outline takes the colour (#2132).
fn right_click_outline(app: &mut App, ui: &Ui, entry: Option<&(String, Color)>) {
    if app.area_fill_swatch(entry.map(|(_, c)| *c), true) {
        return;
    }
    // The image editing mode: the outline colour of the shapes.
    if let Some(pe) = app.pixel_edit.as_mut() {
        if let Some((_, c)) = entry {
            let [r, g, b] = c.to_rgb8();
            pe.opts.outline_color = [r, g, b, 255];
        }
        return;
    }
    match entry {
        Some((_, c)) if ui.input(|i| i.modifiers.ctrl) => app.mix_into_outline(*c),
        _ => app.apply_outline_color(entry.map(|(_, c)| *c)),
    }
}

/// A finger on a swatch (a touch screen, where a press comes with a
/// touch): let go after [`HOLD`] it sets the outline, as a right click
/// does, when Options say a right click sets it; held [`RIGHT_HOLD`] it
/// shows the shades, and the release then does nothing. A tap stays a
/// click (the fill), a slide a drag. The press is followed by hand, as
/// egui hands a finger held past its click time to its own long press
/// (the right click, and the menu when a right click opens it).
/// True on the release that set the outline: that release fills nothing.
fn touch_hold(
    app: &mut App,
    ui: &Ui,
    resp: &egui::Response,
    cell: Rect,
    entry: Option<&(String, Color)>,
    id: egui::Id,
) -> bool {
    let key = id.with("touch_hold");
    let (now, touched, down, start, origin, latest) = ui.input(|i| {
        (
            i.time,
            i.any_touches(),
            i.pointer.primary_down(),
            i.pointer.press_start_time(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
        )
    });
    let mut since = ui.ctx().data(|d| d.get_temp::<f64>(key));
    if since.is_none()
        && touched
        && down
        && resp.is_pointer_button_down_on()
        && origin.is_some_and(|o| cell.contains(o))
    {
        since = start;
        if let Some(t) = since {
            ui.ctx().data_mut(|d| d.insert_temp(key, t));
        }
    }
    let Some(since) = since else {
        return false;
    };
    let slid = match (origin, latest) {
        (Some(o), Some(p)) => o.distance(p) > ui.ctx().options(|o| o.input_options.max_click_dist),
        _ => false,
    };
    if slid || resp.dragged() || app.palette_drag.is_some() {
        ui.ctx().data_mut(|d| d.remove::<f64>(key));
        return false;
    }
    let held = now - since;
    if down {
        if held >= RIGHT_HOLD {
            ui.ctx().data_mut(|d| d.remove::<f64>(key));
            if let Some((_, c)) = entry {
                if app.palette_shades.is_none() {
                    app.palette_shades = Some((*c, cell.center_top()));
                }
            }
        } else {
            ui.ctx().request_repaint();
        }
        return false;
    }
    ui.ctx().data_mut(|d| d.remove::<f64>(key));
    if held < HOLD || !app.settings.palette.right_click_outline || app.transforming() {
        return false;
    }
    app.apply_outline_color(entry.map(|(_, c)| *c));
    true
}

/// The colour under the pointer while it is dragged: a filled chip over
/// a fill, a ring over an outline, and a pointer saying whether letting
/// go changes anything.
fn drag_chip(app: &App, ctx: &egui::Context, color: Option<Color>, pos: Pos2) {
    use crate::color_drop::ColorTarget;
    let target = app.color_target(pos);
    ctx.set_cursor_icon(if target == ColorTarget::Nothing {
        egui::CursorIcon::NoDrop
    } else {
        egui::CursorIcon::Copy
    });
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("palette_drag_chip"),
    ));
    let r = Rect::from_min_size(pos + vec2(12.0, 12.0), vec2(16.0, 16.0));
    let fill = color.map(crate::canvas::to_color32);
    painter.rect_filled(r.expand(1.0), 0.0, Color32::WHITE);
    match (target, fill) {
        (ColorTarget::Outline(_), Some(c)) => {
            painter.rect_stroke(
                r.shrink(2.0),
                0.0,
                Stroke::new(4.0, c),
                egui::StrokeKind::Inside,
            );
        }
        (_, Some(c)) => {
            painter.rect_filled(r, 0.0, c);
        }
        (_, None) => {
            painter.line_segment(
                [r.left_bottom(), r.right_top()],
                Stroke::new(1.5, NO_COLOR_LINE),
            );
        }
    }
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, Color32::from_gray(0x5A)),
        egui::StrokeKind::Outside,
    );
}

fn shades_fired_id() -> egui::Id {
    egui::Id::new("palette_shades_fired")
}

/// A scroll chevron; returns true when clicked while enabled. Holding it
/// keeps scrolling.
#[allow(clippy::too_many_arguments)]
fn chevron(
    app: &App,
    ui: &mut Ui,
    r: Rect,
    dir: i32,
    enabled: bool,
    which: Row,
    vertical: bool,
) -> bool {
    let id = ui.id().with(("palette_chevron", which.key(), dir));
    let key = if dir < 0 {
        "palette.scroll_back"
    } else {
        "palette.scroll_forward"
    };
    let resp = ui
        .interact(r, id, Sense::click())
        .rich_tip(crate::ui::tips::keyed(key));
    let color = if enabled {
        crate::theme::Tokens::text_dim()
    } else {
        crate::theme::Tokens::icon_off()
    };
    let c = r.center();
    let d = dir as f32;
    let at = |along: f32, across: f32| {
        if vertical {
            pos2(c.x + across, c.y + along)
        } else {
            pos2(c.x + along, c.y + across)
        }
    };
    let pts = [at(-2.5 * d, -5.0), at(2.5 * d, 0.0), at(-2.5 * d, 5.0)];
    ui.painter().add(egui::epaint::PathShape::line(
        pts.to_vec(),
        Stroke::new(2.0, color),
    ));
    let _ = app;
    if !enabled {
        return false;
    }
    if resp.clicked() {
        return true;
    }
    // Repeat while held.
    if resp.is_pointer_button_down_on() {
        let held = ui.input(|i| {
            i.pointer
                .press_start_time()
                .map(|t| i.time - t)
                .unwrap_or(0.0)
        });
        ui.ctx().request_repaint();
        if held > 0.4 {
            let step = ui.input(|i| {
                (i.time * 12.0).floor() != ((i.time - i.unstable_dt as f64) * 12.0).floor()
            });
            return step;
        }
    }
    false
}

fn double_chevron(painter: &egui::Painter, c: Pos2, color: Color32, vertical: bool) {
    let at = |along: f32, across: f32| {
        if vertical {
            pos2(c.x + across, c.y + along)
        } else {
            pos2(c.x + along, c.y + across)
        }
    };
    for d in [-2.5f32, 2.5] {
        let pts = vec![at(d - 2.0, -3.5), at(d + 1.5, 0.0), at(d - 2.0, 3.5)];
        painter.add(egui::epaint::PathShape::line(pts, Stroke::new(1.3, color)));
    }
}

/// The settings location shared by a palette's menu button and right click.
pub(crate) fn menu_location(app: &App, which: Row) -> &'static str {
    if shows_document(app, which) {
        "palette_document"
    } else {
        "palette"
    }
}

/// Dynamic rows actually offered by this palette's menu, before it is drawn.
pub(crate) fn menu_dynamic_items(app: &App, which: Row, scene: &str) -> [(&'static str, bool); 2] {
    let strip = which != Row::Document;
    [
        (
            "palette.size",
            strip && crate::settings::swatch_step_of(strip_prefs(app, which).swatch).is_none(),
        ),
        (
            "palette.position",
            strip
                && which != Row::Main
                && app
                    .settings
                    .context_menus
                    .is_visible(scene, "palette.among_toolbars"),
        ),
    ]
}

/// The palette menu (the arrow button, or a right click on the row).
pub fn menu(app: &mut App, ui: &mut Ui, which: Row) {
    menu_of(app, ui, which, None);
}

/// Draw one sibling sequence, including the swatch action when applicable.
/// The default order stays unchanged; customization can move rows across groups.
fn menu_of(app: &mut App, ui: &mut Ui, which: Row, color_index: Option<usize>) {
    use crate::ui::menus::{check, item, item_tip, sep};
    ui.set_min_width(220.0);
    let document = shows_document(app, which);
    let swatch = color_index.is_some();
    let keys = [
        if swatch { "palette.delete_color" } else { "" },
        "menu.window.palette_open",
        "palette.edit",
        "menu.window.palette_manager",
        "palette.auto_update",
        "palette.add_from_selection",
        "palette.add_from_document",
        if document {
            "palette.add_from_bitmap"
        } else {
            ""
        },
        if !swatch && document {
            "palette.delete_color"
        } else {
            ""
        },
        "palette.palette",
        "palette.show_document",
        "palette.show_names",
        "palette.size",
        "palette.rows",
        "palette.position",
        "palette.open_bar",
        "palette.new",
        "palette.fit_selection",
        "palette.add_selection_to_palette",
        if !document {
            "palette.add_from_bitmap"
        } else {
            ""
        },
        "palette.rename",
        "palette.close",
    ];
    for &key in crate::ui::context_menu_filter::ordered_keys(&keys).iter() {
        match key {
            "palette.delete_color" => {
                if let Some(ci) = color_index {
                    if document {
                        let doc = app.has_document() && ci < app.doc().palette.len();
                        if item(ui, key, "", doc) {
                            delete_document_color(app, ci);
                        }
                        sep(ui);
                    } else if let Some(i) = palette_index_of(app, which) {
                        let takes = app.palette_takes_colors(i);
                        let why = if app.palettes.get(i).is_some_and(|p| p.builtin) {
                            tr("dialog.builtin_palette_hint")
                        } else {
                            tr("dialog.locked_palette_hint")
                        };
                        if item_tip(ui, key, "", takes, Some(&why)) {
                            app.delete_palette_color(i, ci);
                        }
                        sep(ui);
                    }
                } else if document {
                    document_item(app, ui, key);
                }
            }
            "menu.window.palette_open" => {
                if which == Row::Main && item(ui, key, "", true) {
                    app.open_palette_file();
                }
            }
            "palette.edit" => {
                if document {
                    if item(ui, key, "", app.has_document()) {
                        app.open_palette_editor(crate::ui::palette_editor::DOCUMENT);
                    }
                } else if let Some(i) = palette_index_of(app, which) {
                    if item(ui, key, "", true) {
                        app.open_palette_editor(i);
                    }
                }
            }
            "menu.window.palette_manager" => {
                if !document {
                    if item(ui, key, "", true) {
                        app.show_dockers = true;
                        app.docker_tab = crate::app::DockerTab::Palettes;
                    }
                    sep(ui);
                }
            }
            "palette.auto_update"
            | "palette.add_from_selection"
            | "palette.add_from_document"
            | "palette.palette" => {
                if document {
                    document_item(app, ui, key);
                }
            }
            "palette.show_document" => {
                if which == Row::Main && check(ui, key, "", app.settings.palette.show_document) {
                    app.settings.palette.show_document = !app.settings.palette.show_document;
                    app.settings.save();
                }
            }
            "palette.show_names" => {
                if check(ui, key, "", app.settings.palette.show_names) {
                    toggle_color_names(app, which);
                }
            }
            "palette.size" | "palette.rows" | "palette.position" => {
                if which != Row::Document {
                    crate::ui::palette_bars::strip_item(app, ui, which, key);
                }
            }
            "palette.open_bar" => crate::ui::palette_bars::open_bar_items(app, ui),
            "palette.new" => {
                if item(ui, key, "", true) {
                    crate::ui::palette_bars::start_new_palette(app);
                }
            }
            "palette.fit_selection" => {
                if let Some(i) = palette_index_of(app, which) {
                    let selection = app.has_document() && !app.selection.is_empty();
                    if item(ui, key, "", selection) {
                        app.fit_selection_to_palette(i);
                    }
                }
            }
            "palette.add_selection_to_palette" => {
                if let Some(i) = user_palette_of(app, which) {
                    let sel = app.has_document() && !app.selection.is_empty();
                    if item(ui, key, "", sel) {
                        app.add_selection_colors_to_palette(i);
                    }
                }
            }
            "palette.add_from_bitmap" => {
                if document {
                    bitmap_colors_items(app, ui, None);
                } else if let Some(i) = user_palette_of(app, which) {
                    bitmap_colors_items(app, ui, Some(i));
                }
            }
            "palette.rename" => {
                if matches!(which, Row::Extra(_)) {
                    sep(ui);
                }
                if which != Row::Document && item(ui, key, "", true) {
                    crate::ui::palette_bars::start_rename(app, which);
                }
            }
            "palette.close" => {
                if let Row::Extra(k) = which {
                    if item(ui, key, "", k < app.settings.palette_bars.len()) {
                        crate::ui::palette_bars::close_bar(app, k);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A swatch's menu: Delete Color for that colour (#2138), then the
/// palette's menu. A built-in or locked palette shows Delete Color
/// greyed, its tooltip saying why.
pub fn swatch_menu(app: &mut App, ui: &mut Ui, which: Row, color_index: Option<usize>) {
    menu_of(app, ui, which, color_index);
}

#[cfg(test)]
mod context_menu_order_tests {
    use super::*;

    #[test]
    fn context_menu_palette_editor_defaults_match_each_real_menu() {
        for (scene, which, swatch) in [
            ("palette", Row::Extra(0), false),
            ("palette_swatch", Row::Extra(0), true),
            ("palette_document", Row::Document, false),
            ("palette_document_swatch", Row::Document, true),
        ] {
            let mut app = App::headless();
            app.palettes.push(crate::palette::Palette {
                name: "Test palette".to_string(),
                key: "",
                colors: Vec::new(),
                builtin: false,
                path: Some(std::path::PathBuf::from("test.tdpal")),
            });
            app.open_palette_bar("test.tdpal");
            let ctx = crate::theme::ui_context();
            crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let _scope =
                    crate::ui::context_menus::Scope::new(&app.settings.context_menus, scene);
                menu_of(&mut app, ui, which, swatch.then_some(0));
            });
            output.textures_delta.clear();
            let actual = crate::ui::menus::ROWS.with(|rows| {
                rows.borrow()
                    .iter()
                    .map(|(key, _)| key.clone())
                    .collect::<Vec<_>>()
            });
            let expected: Vec<_> = crate::ui::context_menu_branches::siblings(scene, &[])
                .into_iter()
                .filter(|key| actual.iter().any(|k| k == key))
                .collect();
            assert_eq!(actual, expected, "{scene}");
        }
    }

    fn frame(
        app: &mut App,
        ctx: &egui::Context,
        scene: &str,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Rect)> {
        crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 900.0))),
                events,
                ..Default::default()
            },
            |ui| {
                let _scope =
                    crate::ui::context_menus::Scope::new(&app.settings.context_menus, scene);
                crate::ui::menus::body(ui, |ui| {
                    if scene == "palette_swatch" {
                        swatch_menu(app, ui, Row::Main, Some(0));
                    } else {
                        menu(app, ui, Row::Main);
                    }
                });
            },
        );
        output.textures_delta.clear();
        crate::ui::menus::ROWS.with(|rows| rows.borrow().clone())
    }

    #[test]
    fn context_menu_palette_root_order_moves_real_rows_and_click_targets() {
        for scene in ["palette", "palette_swatch"] {
            let mut app = App::headless();
            let ctx = crate::theme::ui_context();
            app.settings.context_menus.set_order(
                scene,
                "",
                &["palette.new", "palette.delete_color", "palette.edit"],
            );
            frame(&mut app, &ctx, scene, Vec::new());
            let rows = frame(&mut app, &ctx, scene, Vec::new());
            assert_eq!(rows.first().map(|row| row.0.as_str()), Some("palette.new"));
            if scene == "palette_swatch" {
                assert_eq!(
                    rows.get(1).map(|row| row.0.as_str()),
                    Some("palette.delete_color")
                );
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.0 == "palette.delete_color")
                        .count(),
                    1
                );
            }
            let at = rows.first().expect("new palette row").1.center();
            for pressed in [true, false] {
                frame(
                    &mut app,
                    &ctx,
                    scene,
                    vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert!(
                app.palette_new.is_some(),
                "the moved row still runs its own action"
            );
        }
    }

    #[test]
    fn context_menu_document_submenu_uses_its_own_order() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        app.settings.context_menus.set_order(
            "palette_document",
            "palette.palette",
            &["palette.rename", "palette.reset"],
        );
        crate::ui::menus::replay::start(0);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let _scope = crate::ui::context_menus::Scope::new(
                &app.settings.context_menus,
                "palette_document",
            );
            document_item(&mut app, ui, "palette.palette");
        });
        output.textures_delta.clear();
        let (hit, _) = crate::ui::menus::replay::finish();
        assert_eq!(hit.as_deref(), Some("palette.rename"));
        assert!(app.palette_rename.is_some());
    }
}

/// Colour `i` leaves the document palette (one undo step).
fn delete_document_color(app: &mut App, i: usize) {
    if !app.has_document() || i >= app.doc().palette.len() {
        return;
    }
    let mut colors = app.doc().palette.clone();
    colors.remove(i);
    app.run(Command::SetDocumentPalette { colors });
    if app.doc_palette_current == Some(i) {
        app.doc_palette_current = None;
    }
}

/// How many colours Add Colors from Bitmap offers to take.
pub const BITMAP_COLOR_COUNTS: [u32; 4] = [8, 16, 32, 64];

/// Add Colors from Bitmap (#1840): a submenu of how many colours of the
/// selected picture join the user's palette `palette`, or the document
/// palette when None; greyed without a picture selected.
fn bitmap_colors_items(app: &mut App, ui: &mut Ui, palette: Option<usize>) {
    use crate::ui::menus::{item_label_keyed, sub_if};
    let picture = app.has_document() && app.selected_bitmap().is_some();
    sub_if(ui, "palette.add_from_bitmap", picture, |ui| {
        for n in BITMAP_COLOR_COUNTS {
            let label = crate::i18n::trf("palette.count", &[("n", &n.to_string())]);
            if item_label_keyed(ui, "palette.add_from_bitmap", &label, "", picture) {
                app.add_bitmap_colors_to_palette(palette, n);
            }
        }
    });
}

/// Draw one document action within the surrounding menu's ordered sequence.
fn document_item(app: &mut App, ui: &mut Ui, key: &str) {
    use crate::ui::menus::{check, item, sep, sub};
    let doc = app.has_document();
    match key {
        "palette.auto_update" => {
            if check(ui, key, "", app.settings.palette.auto_update_document) {
                app.settings.palette.auto_update_document =
                    !app.settings.palette.auto_update_document;
                app.settings.save();
            }
            sep(ui);
        }
        "palette.add_from_selection" => {
            if item(ui, key, "", doc && !app.selection.is_empty()) {
                app.palette_from_selection();
            }
        }
        "palette.add_from_document" => {
            if item(ui, key, "", doc) {
                app.add_document_colors_to_palette();
            }
        }
        "palette.delete_color" => {
            let current = if doc {
                app.doc_palette_current
                    .filter(|i| *i < app.doc().palette.len())
            } else {
                None
            };
            if item(ui, key, "", doc && current.is_some()) {
                if let Some(i) = current {
                    delete_document_color(app, i);
                    app.doc_palette_current = None;
                }
            }
        }
        "palette.palette" => {
            sep(ui);
            sub(ui, "palette.palette", |ui| {
                crate::ui::context_menu_filter::ordered_menu! { ui;
                    "palette.reset" => {
                        // Ask before removing colours the drawing does not use.
                        if item(ui, "palette.reset", "", doc) {
                            app.dialog = crate::ui::dialogs::Dialog::ConfirmResetPalette;
                        }
                    },
                    "palette.rename" => {
                        if item(ui, "palette.rename", "", true) {
                            crate::ui::palette_bars::start_rename(app, Row::Document);
                        }
                    }
                }
            });
            sep(ui);
        }
        _ => {}
    }
}

/// Room beside a scrolling table of swatches for its scroll bar.
const SCROLL_ROOM: f32 = 12.0;

/// Pop-ups drawn over the window: a colour's shades and the expanded
/// palette. Called once per frame after the rows.
pub fn popups(app: &mut App, ctx: &egui::Context) {
    let sw = swatch_side(app);
    let st = stride(app);
    if let Some((color, anchor)) = app.palette_shades {
        let id = egui::Id::new("palette_shades");
        let grid = shades(color);
        let side = 5.0 * st + 1.0;
        let screen = ctx.content_rect();
        // Above the swatch, kept on the screen (a palette docked at the
        // top or on a side has no room above some swatches).
        let mut pos = pos2(anchor.x - side / 2.0, anchor.y - side - 6.0);
        if pos.y < screen.top() {
            pos.y = anchor.y + sw + 6.0;
        }
        pos.x = pos.x.clamp(
            screen.left(),
            (screen.right() - side - 4.0).max(screen.left()),
        );
        let mut picked = None;
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(r, 0.0, FRAME);
                for (i, c) in grid.iter().enumerate() {
                    let (col, row) = ((i % 5) as f32, (i / 5) as f32);
                    let cell = Rect::from_min_size(
                        r.min + vec2(1.0 + col * st, 1.0 + row * st),
                        vec2(sw, sw),
                    );
                    painter.rect_filled(cell, 0.0, crate::canvas::to_color32(*c));
                    let resp = ui
                        .interact(cell, id.with(i), Sense::click())
                        .rich_tip(color_values(*c));
                    if resp.hovered() {
                        painter.rect_stroke(
                            cell.expand(1.0),
                            0.0,
                            Stroke::new(1.0, Color32::WHITE),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if resp.clicked() {
                        picked = Some((*c, false));
                    }
                    if resp.secondary_clicked() {
                        picked = Some((*c, true));
                    }
                }
            });
        let alt = alt_click_outline(app, ctx);
        if let Some((c, outline)) = picked.map(|(c, o)| (c, o || alt)) {
            app.palette_shades = None;
            if outline {
                app.apply_outline_color(Some(c));
            } else {
                app.palette_fill(c);
            }
        } else if clicked_outside(ctx, area.response.rect) {
            app.palette_shades = None;
        }
    }
    if let Some(which) = app.palette_expanded {
        let colors = colors_of(app, which);
        let id = egui::Id::new("palette_expanded");
        let screen = ctx.content_rect();
        // Above the row, from its first swatch.
        let strip = ctx
            .data(|d| d.get_temp::<Pos2>(egui::Id::new(("palette_strip", which.key()))))
            .unwrap_or(pos2(
                screen.left() + LEAD,
                screen.bottom() - 3.0 * row_h(app),
            ));
        // Clear of every row of the strip.
        let thick = thickness(app, which);
        let vertical = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new(("palette_strip_vertical", which.key()))))
            .unwrap_or(false);
        let names = app.settings.palette.show_names;
        // A list of names: one line a colour, scrolling past 20 lines.
        let list = vec2(240.0, (colors.len().max(1) as f32 * NAME_LINE).min(20.0 * NAME_LINE) + 8.0);
        let (cols, size, pos, tall) = if vertical {
            // Beside a column: towards the middle of the window.
            let cols = 12usize;
            let rows = colors.len().div_ceil(cols).max(1);
            let size = if names {
                list
            } else {
                vec2(cols as f32 * st + 1.0, rows as f32 * st + 1.0)
            };
            let x = if strip.x > screen.center().x {
                strip.x - size.x - 24.0
            } else {
                strip.x + thick + 8.0
            };
            // No taller than the window: the rest scrolls (#5674).
            let tall = size.y.min((screen.height() - 32.0).max(3.0 * st));
            let y = strip
                .y
                .min(screen.bottom() - tall - 24.0)
                .max(screen.top());
            (cols, size, pos2(x, y), tall)
        } else {
            let cols = (((screen.right() - strip.x - 24.0) / st).floor() as usize).clamp(1, 33);
            let rows = colors.len().div_ceil(cols).max(1);
            let size = if names {
                list
            } else {
                vec2(cols as f32 * st + 1.0, rows as f32 * st + 1.0)
            };
            // Above the row, or below it when it is docked at the top;
            // on the side with more room, and no taller than that room,
            // when neither holds every colour: the rest scrolls (#5674).
            let above = strip.y - size.y - 16.0;
            let room_above = strip.y - 16.0 - screen.top();
            let room_below = screen.bottom() - (strip.y + thick + 8.0) - 16.0;
            let (y, tall) = if above >= screen.top() {
                (above, size.y)
            } else if size.y <= room_below || room_below >= room_above {
                (strip.y + thick + 8.0, size.y.min(room_below.max(3.0 * st)))
            } else {
                let tall = size.y.min(room_above.max(3.0 * st));
                (strip.y - tall - 16.0, tall)
            };
            (cols, size, pos2(strip.x - 7.0, y), tall)
        };
        let mut picked = None;
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    if names {
                        picked = name_list(ui, id, &colors, size);
                        return;
                    }
                    // One swatch of the table, at `cell`.
                    let mut swatch_at = |ui: &mut Ui, i: usize, cell: Rect| {
                        let (name, c) = &colors[i];
                        let painter = ui.painter();
                        painter.rect_filled(cell, 0.0, crate::canvas::to_color32(*c));
                        let resp = ui
                            .interact(cell, id.with(i), Sense::click())
                            .rich_tip(swatch_tip(name, *c));
                        if resp.hovered() {
                            painter.rect_stroke(
                                cell.expand(1.0),
                                0.0,
                                Stroke::new(1.0, Color32::WHITE),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.clicked() {
                            picked = Some((*c, false));
                        }
                        if resp.secondary_clicked() {
                            picked = Some((*c, true));
                        }
                    };
                    if tall < size.y {
                        // More colours than the window has room for (a
                        // colour library of thousands): the table scrolls
                        // and only the rows in sight are drawn (#5674).
                        let rows = colors.len().div_ceil(cols).max(1);
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        egui::ScrollArea::vertical()
                            .id_salt(id.with("table"))
                            .max_height(tall)
                            .min_scrolled_height(tall)
                            .auto_shrink([true, true])
                            .show_rows(ui, st, rows, |ui, range| {
                                for row in range {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(size.x + SCROLL_ROOM, st),
                                        Sense::hover(),
                                    );
                                    let band = Rect::from_min_size(r.min, vec2(size.x, st + 1.0));
                                    ui.painter().rect_filled(band, 0.0, FRAME);
                                    for col in 0..cols {
                                        let i = row * cols + col;
                                        if i >= colors.len() {
                                            break;
                                        }
                                        let cell = Rect::from_min_size(
                                            r.min + vec2(1.0 + col as f32 * st, 1.0),
                                            vec2(sw, sw),
                                        );
                                        swatch_at(ui, i, cell);
                                    }
                                }
                            });
                        return;
                    }
                    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_filled(r, 0.0, FRAME);
                    for i in 0..colors.len() {
                        let (col, row) = ((i % cols) as f32, (i / cols) as f32);
                        let cell = Rect::from_min_size(
                            r.min + vec2(1.0 + col * st, 1.0 + row * st),
                            vec2(sw, sw),
                        );
                        swatch_at(ui, i, cell);
                    }
                });
            });
        let alt = alt_click_outline(app, ctx);
        if let Some((c, outline)) = picked.map(|(c, o)| (c, o || alt)) {
            app.palette_expanded = None;
            if outline {
                app.apply_outline_color(Some(c));
            } else {
                app.palette_fill(c);
            }
        } else if clicked_outside(ctx, area.response.rect) && !on_expand_button(ctx, which) {
            app.palette_expanded = None;
        }
    }
    // The release that ends a click and hold is over.
    if ctx.input(|i| i.pointer.any_released()) {
        ctx.data_mut(|d| d.remove::<bool>(shades_fired_id()));
    }
    crate::ui::palette_bars::rename_window(app, ctx);
    crate::ui::palette_bars::new_palette_window(app, ctx);
}

/// The expand button toggles the pop-up itself.
fn on_expand_button(ctx: &egui::Context, which: Row) -> bool {
    let r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("palette_expand_rect", which.key()))));
    let p = ctx.input(|i| i.pointer.interact_pos());
    matches!((r, p), (Some(r), Some(p)) if r.contains(p))
}

fn clicked_outside(ctx: &egui::Context, r: Rect) -> bool {
    ctx.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p))
    })
}

/// A 5 x 5 grid around a colour: lighter tints upwards, more black
/// downwards, less colourful to the left, more to the right; the colour
/// itself in the middle.
/// A spot ink gives its own tints instead, from full strength down to
/// 4 % in steps of 4 %, row by row: neighbouring colours would be process
/// colours, and picking one lost the ink (D#5379).
pub fn shades(c: Color) -> Vec<Color> {
    if let Color::Spot { ink, c, m, y, k, .. } = c {
        return (0..25)
            .map(|i| Color::Spot {
                ink,
                tint: (100 - 4 * i) as f32 / 100.0,
                c,
                m,
                y,
                k,
            })
            .collect();
    }
    let mut out = Vec::with_capacity(25);
    for row in -2i32..=2 {
        for col in -2i32..=2 {
            out.push(shade(c, row, col));
        }
    }
    out
}

fn shade(c: Color, row: i32, col: i32) -> Color {
    match c {
        Color::Cmyk { c, m, y, k } => {
            let mut v = [c, m, y];
            // Chroma: spread the inks away from (or towards) their mean.
            let mean = (v[0] + v[1] + v[2]) / 3.0;
            let s = 1.0 + 0.25 * col as f32;
            for x in &mut v {
                *x = mean + (*x - mean) * s;
            }
            let mut k = k;
            if row < 0 {
                // Tints: less of every ink.
                let f = 1.0 + 0.3 * row as f32;
                for x in &mut v {
                    *x *= f;
                }
                k *= f;
            } else {
                k += 0.2 * row as f32;
            }
            Color::Cmyk {
                c: round_pct(v[0]),
                m: round_pct(v[1]),
                y: round_pct(v[2]),
                k: round_pct(k),
            }
        }
        other => {
            let (h, s, b) = other.to_hsb();
            let s = (s * (1.0 + 0.25 * col as f64)).clamp(0.0, 1.0);
            let b = if row < 0 {
                b + (1.0 - b) * 0.35 * (-row) as f64
            } else {
                b * (1.0 - 0.25 * row as f64)
            };
            let tint = if row < 0 {
                s * (1.0 + 0.3 * row as f64)
            } else {
                s
            };
            Color::from_hsb(h, tint.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
        }
    }
}

fn round_pct(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// Mix `share` of colour `b` into colour `a`, in `a`'s model when both are
/// CMYK or both RGB, else by way of RGB.
pub fn mix(a: Color, b: Color, share: f32) -> Color {
    let l = |x: f32, y: f32| x + (y - x) * share;
    match (a, b) {
        (
            Color::Cmyk { c, m, y, k },
            Color::Cmyk {
                c: c2,
                m: m2,
                y: y2,
                k: k2,
            },
        ) => Color::Cmyk {
            c: l(c, c2),
            m: l(m, m2),
            y: l(y, y2),
            k: l(k, k2),
        },
        _ => {
            let [r, g, bb] = a.to_rgb_f32();
            let [r2, g2, b2] = b.to_rgb_f32();
            Color::Rgb {
                r: l(r, r2),
                g: l(g, g2),
                b: l(bb, b2),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many circles `paint` draws: each mark of a swatch is made of them.
    fn circles_painted(paint: impl Fn(&egui::Painter)) -> usize {
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 200.0))),
                ..Default::default()
            },
            |ui| paint(ui.painter()),
        );
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter(|s| matches!(s.shape, egui::Shape::Circle(_)))
            .count()
    }

    /// A spot colour's swatch carries its dot and an overprinting one its
    /// ring; a process colour carries neither unless it overprints, and a
    /// swatch too small to hold a mark carries none (#2455).
    #[test]
    fn swatches_carry_the_spot_and_overprint_marks() {
        let cell = Rect::from_min_size(pos2(10.0, 10.0), vec2(24.0, 24.0));
        let spot = crate::palette::spot_color("Gold 871", Color::cmyk_pct(0.0, 20.0, 80.0, 10.0));
        let plain = Color::cmyk_pct(0.0, 100.0, 100.0, 0.0);
        let marks = |c, over| circles_painted(|p| swatch_marks(p, cell, c, over));
        assert_eq!(marks(plain, false), 0);
        assert_eq!(marks(spot, false), 1, "the dot");
        assert_eq!(marks(plain, true), 2, "the ring");
        assert_eq!(marks(spot, true), 3, "the dot and the ring");
        let tiny = Rect::from_min_size(pos2(10.0, 10.0), vec2(4.0, 4.0));
        assert_eq!(circles_painted(|p| swatch_marks(p, tiny, spot, true)), 0);
    }

    /// The ring sits in the lower left corner and the dot in the lower
    /// right, so the two never cover each other; both stay in the swatch.
    #[test]
    fn the_overprint_ring_and_the_spot_dot_keep_apart() {
        let cell = Rect::from_min_size(pos2(0.0, 0.0), vec2(24.0, 24.0));
        let spot = crate::palette::spot_color("Gold 871", Color::BLACK);
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 200.0))),
                ..Default::default()
            },
            |ui| swatch_marks(ui.painter(), cell, spot, true),
        );
        out.textures_delta.clear();
        let circles: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Circle(c) => Some(c.clone()),
                _ => None,
            })
            .collect();
        let dot = circles.first().expect("dot");
        let ring = circles.last().expect("ring");
        assert!(dot.center.x > cell.center().x, "{dot:?}");
        assert!(ring.center.x < cell.center().x, "{ring:?}");
        for c in [dot, ring] {
            assert!(cell.contains(c.center), "{c:?}");
            assert!(c.center.y > cell.center().y, "{c:?}");
        }
    }

    /// A drawing with a picture of four colours (red, green, blue and
    /// white quarters), selected when `select`.
    fn app_with_picture(select: bool) -> App {
        let mut app = App::headless();
        app.show_welcome = false;
        let img = image::RgbaImage::from_fn(40, 40, |x, y| match (x < 20, y < 20) {
            (true, true) => image::Rgba([220, 20, 30, 255]),
            (false, true) => image::Rgba([20, 160, 40, 255]),
            (true, false) => image::Rgba([30, 40, 200, 255]),
            (false, false) => image::Rgba([255, 255, 255, 255]),
        });
        let id = app.place_image(img, None).expect("picture");
        if select {
            app.select(vec![id]);
        } else {
            app.select(Vec::new());
        }
        app
    }

    /// Click the row labelled `label` of the palette menu of `which`, if
    /// it is there and enabled. Says whether it was.
    fn click_label(app: &mut App, make: impl Fn() -> App, which: Row, label: &str) -> bool {
        use crate::ui::menus::replay;
        let ctx = crate::theme::ui_context();
        for target in 0..300 {
            let mut probe = make();
            replay::start(target);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| menu(&mut probe, ui, which));
            out.textures_delta.clear();
            let (hit, shown_label, seen) = replay::finish_labelled();
            if hit.as_deref() == Some(label) || shown_label.as_deref() == Some(label) {
                replay::start(target);
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| menu(app, ui, which));
                out.textures_delta.clear();
                let fired = replay::finish_labelled();
                return fired.0 == hit && fired.1 == shown_label;
            }
            if target >= seen {
                break;
            }
        }
        false
    }

    /// Add Colors from Bitmap (#1840): the palette menu takes the colours
    /// that stand for the selected picture into the document palette
    /// (one undo step) or into a palette of the user's; without a
    /// picture selected the rows are greyed.
    #[test]
    fn colours_come_from_the_selected_picture() {
        let sixteen = crate::i18n::trf("palette.count", &[("n", "16")]);
        let want = [
            Color::rgb8(220, 20, 30),
            Color::rgb8(20, 160, 40),
            Color::rgb8(30, 40, 200),
            Color::rgb8(255, 255, 255),
        ];
        // The document palette.
        let mut app = app_with_picture(true);
        let before = app.doc().palette.clone();
        assert!(click_label(
            &mut app,
            || app_with_picture(true),
            Row::Document,
            &sixteen
        ));
        let after = app.doc().palette.clone();
        assert!(after.starts_with(&before), "the colours there stay first");
        for c in want {
            assert!(after.contains(&c), "{c:?} in {after:?}");
        }
        assert_eq!(after.len(), before.len() + 4, "{after:?}");
        app.undo();
        assert_eq!(app.doc().palette, before, "one undo step");
        // Nothing selected: greyed.
        let mut app = app_with_picture(false);
        assert!(!click_label(
            &mut app,
            || app_with_picture(false),
            Row::Document,
            &sixteen
        ));
        // A palette of the user's, from its own bar's menu.
        let make = || {
            let mut app = app_with_picture(true);
            app.new_palette("Mine").expect("palette");
            app
        };
        let mut app = make();
        let i = app.palettes.len() - 1;
        let k = app
            .extra_palettes
            .iter()
            .position(|r| !r.document && r.index == i)
            .expect("its bar");
        assert!(click_label(&mut app, make, Row::Extra(k), &sixteen));
        let got: Vec<Color> = app.palettes[i].colors.iter().map(|(_, c)| *c).collect();
        assert_eq!(got.len(), 4, "{got:?}");
        for c in want {
            assert!(got.contains(&c), "{c:?} in {got:?}");
        }
    }

    /// Click the row `key` of the menu of swatch `color` of `which`, if it
    /// is there and enabled. Says whether it was.
    fn click_swatch_item(
        app: &mut App,
        make: impl Fn() -> App,
        which: Row,
        color: usize,
        key: &str,
    ) -> bool {
        use crate::ui::menus::replay;
        let ctx = crate::theme::ui_context();
        for target in 0..300 {
            let mut probe = make();
            replay::start(target);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                swatch_menu(&mut probe, ui, which, Some(color))
            });
            out.textures_delta.clear();
            let (hit, seen) = replay::finish();
            if hit.as_deref() == Some(key) {
                replay::start(target);
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    swatch_menu(app, ui, which, Some(color))
                });
                out.textures_delta.clear();
                replay::finish();
                return true;
            }
            if target >= seen {
                break;
            }
        }
        false
    }

    /// Delete Color on a swatch's menu takes that colour out (of the
    /// user's palette; of the document palette as one undo step) and is
    /// greyed on a built-in palette; Edit Palette... opens the editor on
    /// the bar's palette; Reset Palette asks first (#2138).
    #[test]
    fn delete_color_and_edit_palette_in_the_palette_menus() {
        let make = || {
            let mut app = app_with_picture(false);
            let i = app.new_palette("Mine").expect("palette");
            app.palettes[i].colors = vec![
                ("A".into(), Color::rgb8(10, 0, 0)),
                ("B".into(), Color::rgb8(20, 0, 0)),
                ("C".into(), Color::rgb8(30, 0, 0)),
            ];
            app.rebuild_palette();
            app.run(Command::SetDocumentPalette {
                colors: vec![Color::rgb8(1, 2, 3), Color::rgb8(4, 5, 6)],
            });
            app
        };
        let mut app = make();
        let i = app.palettes.len() - 1;
        let k = app
            .extra_palettes
            .iter()
            .position(|r| !r.document && r.index == i)
            .expect("its bar");
        assert!(click_swatch_item(
            &mut app,
            make,
            Row::Extra(k),
            1,
            "palette.delete_color"
        ));
        let names: Vec<&str> = app.palettes[i]
            .colors
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        assert_eq!(names, ["A", "C"]);
        // The document palette: one undo step.
        let mut app = make();
        assert!(click_swatch_item(
            &mut app,
            make,
            Row::Document,
            0,
            "palette.delete_color"
        ));
        assert_eq!(app.doc().palette, vec![Color::rgb8(4, 5, 6)]);
        app.undo();
        assert_eq!(app.doc().palette.len(), 2);
        // The default palette is built in: greyed, nothing goes.
        let mut app = make();
        let main = app.visible_palettes[0];
        let before = app.palettes[main].colors.len();
        assert!(!click_swatch_item(
            &mut app,
            make,
            Row::Main,
            0,
            "palette.delete_color"
        ));
        assert_eq!(app.palettes[main].colors.len(), before);
        // Edit Palette... on the bar's palette.
        let mut app = make();
        assert!(click_label(&mut app, make, Row::Extra(k), "palette.edit"));
        match &app.dialog {
            crate::ui::dialogs::Dialog::PaletteEditor(st) => assert_eq!(st.palette, i),
            d => panic!("{d:?}"),
        }
        let mut app = make();
        assert!(click_label(&mut app, make, Row::Main, "palette.edit"));
        match &app.dialog {
            crate::ui::dialogs::Dialog::PaletteEditor(st) => assert_eq!(st.palette, main),
            d => panic!("{d:?}"),
        }
        // Reset Palette asks first; nothing is reset yet.
        let mut app = make();
        assert!(click_label(&mut app, make, Row::Document, "palette.reset"));
        assert!(matches!(
            app.dialog,
            crate::ui::dialogs::Dialog::ConfirmResetPalette
        ));
        assert_eq!(app.doc().palette.len(), 2);
    }

    #[test]
    fn tooltips_name_the_colour_and_its_values() {
        let c = Color::cmyk_pct(60.0, 0.0, 40.0, 20.0);
        assert_eq!(
            swatch_tip("Light Green", c),
            "Light Green\nC: 60 M: 0 Y: 40 K: 20"
        );
        assert_eq!(swatch_tip("", Color::rgb8(255, 0, 10)), "R: 255 G: 0 B: 10");
        assert_eq!(
            color_lines(Color::cmyk_pct(0.0, 60.0, 100.0, 0.0)),
            "C: 0\nM: 60\nY: 100\nK: 0"
        );
        assert_eq!(color_lines(Color::rgb8(255, 0, 10)), "R: 255\nG: 0\nB: 10");
    }

    #[test]
    fn the_default_palette_has_greys_process_colours_and_tints() {
        let app = App::headless();
        assert_eq!(app.palette.len(), 95);
        assert_eq!(
            app.palette.last().map(|(n, _)| n.as_str()),
            Some(crate::palette::REGISTRATION_BLACK)
        );
        let names: Vec<&str> = app.palette.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(&names[..3], &["Black", "90% Black", "80% Black"]);
        assert_eq!(names[10], "White");
        assert_eq!(
            &names[11..17],
            &["Blue", "Cyan", "Green", "Yellow", "Red", "Magenta"]
        );
        let (_, peach) = app
            .palette
            .iter()
            .find(|(n, _)| n == "Peach")
            .expect("peach tint");
        assert_eq!(*peach, Color::cmyk_pct(0.0, 40.0, 60.0, 0.0));
        let dark = app
            .palette
            .iter()
            .find(|(n, _)| n == "Dark Green")
            .map(|(_, c)| *c);
        assert_eq!(dark, Some(Color::cmyk_pct(20.0, 0.0, 0.0, 80.0)));
    }

    #[test]
    fn shades_keep_the_colour_in_the_middle() {
        let c = Color::cmyk_pct(0.0, 60.0, 100.0, 0.0);
        let g = shades(c);
        assert_eq!(g.len(), 25);
        assert_eq!(g[12], c);
        // Lighter above, darker below.
        assert!(g[2].luminance() > c.luminance());
        assert!(g[22].luminance() < c.luminance());
    }

    /// A spot ink's shades are its own tints, strongest first, all the
    /// same ink (D#5379).
    #[test]
    fn spot_shades_are_tints_of_the_same_ink() {
        let gold = Color::Spot {
            ink: 3,
            tint: 0.6,
            c: 0.0,
            m: 0.2,
            y: 0.8,
            k: 0.1,
        };
        let g = shades(gold);
        assert_eq!(g.len(), 25);
        for (i, s) in g.iter().enumerate() {
            let Color::Spot { ink, tint, c, m, y, k } = *s else {
                panic!("shade {i} is not the spot ink: {s:?}");
            };
            assert_eq!((ink, c, m, y, k), (3, 0.0, 0.2, 0.8, 0.1));
            assert!((tint - (100 - 4 * i) as f32 / 100.0).abs() < 1e-6);
        }
    }

    #[test]
    fn mixing_moves_a_tenth_of_the_way() {
        let a = Color::cmyk_pct(0.0, 0.0, 0.0, 0.0);
        let b = Color::cmyk_pct(100.0, 0.0, 0.0, 50.0);
        assert_eq!(mix(a, b, 0.1), Color::cmyk_pct(10.0, 0.0, 0.0, 5.0));
    }

    /// The eyedropper of the document palette picking a colour it has
    /// already frames that swatch, as the last colour used; a new colour
    /// joins and takes the frame, and applying a palette colour moves it
    /// there (#1125).
    #[test]
    fn a_colour_picked_again_frames_its_swatch() {
        let mut app = App::headless();
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        app.add_to_document_palette(red);
        app.add_to_document_palette(blue);
        let n = app.doc().palette.len();
        let at = |app: &App, c: Color| app.doc().palette.iter().position(|x| *x == c);
        assert_eq!(app.doc_palette_current, at(&app, blue));
        app.add_to_document_palette(red);
        assert_eq!(app.doc().palette.len(), n, "no second red swatch");
        assert_eq!(app.doc_palette_current, at(&app, red));
        app.remember_color(blue);
        assert_eq!(app.doc_palette_current, at(&app, blue));
    }

    #[test]
    fn applying_a_colour_adds_it_to_the_document_palette_in_the_same_step() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let steps = app.engine.history_labels().0.len();
        let green = Color::cmyk_pct(100.0, 0.0, 100.0, 0.0);
        app.apply_fill(Fill::Solid(green));
        assert_eq!(app.doc().palette, vec![green]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        // Applying it again does not add it twice; the outline adds black.
        app.apply_fill(Fill::Solid(green));
        let black = Color::cmyk_pct(0.0, 0.0, 0.0, 100.0);
        app.apply_outline_color(Some(black));
        assert_eq!(app.doc().palette, vec![green, black]);
        app.undo();
        assert_eq!(app.doc().palette, vec![green]);
        // Off in the options: nothing is added.
        app.settings.palette.auto_update_document = false;
        app.apply_fill(Fill::Solid(Color::cmyk_pct(0.0, 100.0, 0.0, 0.0)));
        assert_eq!(app.doc().palette, vec![green]);
    }

    /// A colour applied any other way than from a palette or the colour
    /// panel joins the document palette too, in the step that applied it:
    /// the Color Eyedropper, the Object Properties outline and fill
    /// commands, an outline colour copied over. A colour being dragged in
    /// a picker joins only when it is let go (#2378).
    #[test]
    fn every_colour_applied_joins_the_document_palette() {
        use tracedraw_core::{geometry::Point, geometry::Rect as R, Command, ShapeKind, Stroke};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        assert!(app.doc().palette.is_empty());
        let steps = app.engine.history_labels().0.len();
        // The Color Eyedropper's colour put on the object.
        let picked = Color::rgb8(12, 34, 56);
        assert!(app.apply_color_at(Point::new(5.0, 5.0), picked, false));
        assert_eq!(app.doc().palette, vec![picked]);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1, "one step");
        app.undo();
        assert!(app.doc().palette.is_empty(), "undone with the fill");
        app.redo();
        // An outline given by a command, as the dockers give it.
        let pen = Color::rgb8(200, 100, 0);
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke::new(pen, 0.5)),
        });
        assert_eq!(app.doc().palette, vec![picked, pen]);
        // Only the width copied over: no colour joins.
        let other = Color::rgb8(1, 2, 3);
        app.run(Command::PatchStroke {
            shapes: vec![id],
            stroke: Stroke::new(other, 2.0),
            fields: vec![tracedraw_core::patch::StrokeField::Width],
        });
        assert_eq!(app.doc().palette, vec![picked, pen]);
        // A drag in a colour picker: only the colour let go on joins.
        app.apply_fill_live(Fill::Solid(Color::rgb8(0, 255, 0)));
        app.apply_fill_live(Fill::Solid(Color::rgb8(0, 0, 255)));
        assert_eq!(app.doc().palette, vec![picked, pen]);
        app.end_live_fill();
        assert_eq!(app.doc().palette, vec![picked, pen, Color::rgb8(0, 0, 255)]);
        // Off in the options: nothing joins.
        app.settings.palette.auto_update_document = false;
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(other),
        });
        assert_eq!(app.doc().palette.len(), 3);
    }

    /// With Options > Color Palette "Alt+click sets the outline" on, a
    /// click on a swatch with Alt held colours the outline, as a right
    /// click does, and leaves the fill alone; off (the default) the click
    /// colours the fill as before (#5906).
    #[test]
    fn alt_click_sets_the_outline_when_asked() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind, Stroke};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let white = Color::rgb8(255, 255, 255);
        app.run(tracedraw_core::Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke::new(white, 0.5)),
        });
        app.run(tracedraw_core::Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(white),
        });
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let click = |app: &mut App, x: f32, modifiers: egui::Modifiers| {
            clock.set(clock.get() + 1.0);
            for (i, pressed) in [(0, false), (1, true), (2, false), (3, false)] {
                let mut events = vec![
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::PointerMoved(egui::pos2(x, 10.0)),
                ];
                if i == 1 || i == 2 {
                    events.push(egui::Event::PointerButton {
                        pos: egui::pos2(x, 10.0),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 100.0),
                    )),
                    events,
                    time: Some({
                        clock.set(clock.get() + 0.05);
                        clock.get()
                    }),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
                out.textures_delta.clear();
            }
        };
        let paint = |app: &App| {
            let s = app.doc().find_shape(id).expect("shape");
            (s.fill.clone(), s.stroke.as_ref().map(|s| s.color))
        };
        // A swatch whose click fills with a colour.
        let (x, swatch) = (0..30)
            .map(|k| 30.0 + k as f32 * 21.0)
            .find_map(|x| {
                click(&mut app, x, egui::Modifiers::NONE);
                let now = paint(&app).0;
                if now != Fill::Solid(white) {
                    app.undo();
                }
                match now {
                    Fill::Solid(c) if c != white => Some((x, c)),
                    _ => None,
                }
            })
            .expect("a coloured swatch");
        // Off: Alt+click fills, as a click does.
        click(&mut app, x, egui::Modifiers::ALT);
        assert_eq!(paint(&app), (Fill::Solid(swatch), Some(white)));
        app.undo();
        // On: Alt+click sets the outline only.
        app.settings.palette.alt_click_outline = true;
        click(&mut app, x, egui::Modifiers::ALT);
        assert_eq!(paint(&app), (Fill::Solid(white), Some(swatch)));
        app.undo();
        // A click without Alt still fills.
        click(&mut app, x, egui::Modifiers::NONE);
        assert_eq!(paint(&app), (Fill::Solid(swatch), Some(white)));
    }

    /// A right click with Ctrl held on a palette colour mixes a tenth of
    /// it into the outline, as Ctrl+click mixes into the fill; with the
    /// menu set for a right click, Ctrl or Alt held sets the outline
    /// without the menu (#2132).
    #[test]
    fn ctrl_or_alt_right_click_sets_the_outline_without_the_menu() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind, Stroke};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        let white = Color::rgb8(255, 255, 255);
        app.run(tracedraw_core::Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke::new(white, 0.5)),
        });
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let right_click = |app: &mut App, x: f32, modifiers: egui::Modifiers| {
            clock.set(clock.get() + 1.0);
            for (i, pressed) in [(0, false), (1, true), (2, false), (3, false)] {
                let mut events = vec![
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::PointerMoved(egui::pos2(x, 10.0)),
                ];
                if i == 1 || i == 2 {
                    events.push(egui::Event::PointerButton {
                        pos: egui::pos2(x, 10.0),
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 100.0),
                    )),
                    events,
                    time: Some({
                        clock.set(clock.get() + 0.05);
                        clock.get()
                    }),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
                out.textures_delta.clear();
            }
        };
        let pen = |app: &App| {
            app.doc()
                .find_shape(id)
                .expect("shape")
                .stroke
                .as_ref()
                .map(|s| s.color)
        };
        // A swatch whose right click sets the outline to a colour.
        let (x, swatch) = (0..30)
            .map(|k| 30.0 + k as f32 * 21.0)
            .find_map(|x| {
                right_click(&mut app, x, egui::Modifiers::NONE);
                let now = pen(&app);
                if now != Some(white) {
                    app.undo();
                }
                now.filter(|c| *c != white).map(|c| (x, c))
            })
            .expect("a coloured swatch");
        assert_eq!(pen(&app), Some(white));
        // Ctrl: a tenth of the colour mixes into the outline.
        right_click(&mut app, x, egui::Modifiers::CTRL);
        let mixed = pen(&app).expect("an outline");
        assert_eq!(mixed, mix(white, swatch, 0.1));
        assert_ne!(mixed, swatch);
        assert!(!egui::Popup::is_any_open(&ctx), "no menu");
        app.undo();
        // The menu on a right click: Alt sets the outline, Ctrl mixes,
        // and neither opens the menu.
        app.settings.palette.right_click_outline = false;
        right_click(&mut app, x, egui::Modifiers::ALT);
        assert_eq!(pen(&app), Some(swatch));
        assert!(!egui::Popup::is_any_open(&ctx), "no menu with Alt");
        app.undo();
        right_click(&mut app, x, egui::Modifiers::CTRL);
        assert_eq!(pen(&app), Some(mix(white, swatch, 0.1)));
        assert!(!egui::Popup::is_any_open(&ctx), "no menu with Ctrl");
        app.undo();
        // Without keys the menu opens and the outline stays.
        right_click(&mut app, x, egui::Modifiers::NONE);
        assert_eq!(pen(&app), Some(white));
        assert!(egui::Popup::is_any_open(&ctx), "the menu");
        // Hiding every operation closes an existing popup and suppresses new ones.
        let definition = crate::ui::context_menus::CATALOG
            .iter()
            .find(|menu| menu.id == "palette_swatch")
            .expect("swatch menu");
        for key in definition.items {
            app.settings
                .context_menus
                .set_visible("palette_swatch", key, false);
        }
        right_click(&mut app, x, egui::Modifiers::NONE);
        assert!(!egui::Popup::is_any_open(&ctx), "no empty swatch menu");
        assert_eq!(pen(&app), Some(white));
        // Direct outline gestures retain their behavior with the popup hidden.
        app.settings.palette.right_click_outline = true;
        right_click(&mut app, x, egui::Modifiers::NONE);
        assert_eq!(pen(&app), Some(swatch));
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "outline click opens no menu"
        );
        app.undo();
        assert_eq!(pen(&app), Some(white));
    }

    /// On the Welcome Screen the palette takes no clicks: a click on a
    /// swatch fills the selection of the drawing behind only while the
    /// drawing shows (#482).
    #[test]
    fn the_palette_rests_on_the_welcome_screen() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        // A second apart, so no two clicks make a double click.
        let clock = std::cell::Cell::new(0.0);
        let click = |app: &mut App, x: f32| {
            clock.set(clock.get() + 1.0);
            // Over the swatch first, then pressed and let go.
            for (i, pressed) in [(0, false), (1, true), (2, false), (3, false)] {
                let mut events = vec![egui::Event::PointerMoved(egui::pos2(x, 10.0))];
                if i == 1 || i == 2 {
                    events.push(egui::Event::PointerButton {
                        pos: egui::pos2(x, 10.0),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 100.0),
                    )),
                    events,
                    time: Some({
                        clock.set(clock.get() + 0.05);
                        clock.get()
                    }),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
                out.textures_delta.clear();
            }
        };
        let fill = |app: &App| app.doc().find_shape(id).expect("shape").fill.clone();
        // A swatch that fills while the drawing shows...
        let before = fill(&app);
        let x = (0..30)
            .map(|k| 30.0 + k as f32 * 21.0)
            .find(|x| {
                click(&mut app, *x);
                let changed = fill(&app) != before;
                if changed {
                    app.undo();
                }
                changed
            })
            .expect("a swatch");
        // ...does nothing on the Welcome Screen.
        app.show_welcome = true;
        click(&mut app, x);
        assert_eq!(fill(&app), before);
        app.show_welcome = false;
        click(&mut app, x);
        assert_ne!(fill(&app), before);
        // The swatches keep their full colours on the Welcome Screen
        // (#1082): the row paints the same colours as with the drawing.
        let fills = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 100.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| palette_row(app, ui));
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) => Some(r.fill),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let shown = fills(&mut app);
        app.show_welcome = true;
        let welcome = fills(&mut app);
        assert!(shown.len() > 10, "{shown:?}");
        assert_eq!(welcome, shown);
    }

    /// Every colour at once, for a palette of three rows along the top:
    /// the window opens below all three rows, not over them (#610).
    #[test]
    fn every_colour_opens_clear_of_all_the_rows() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.palette.rows = 3;
        let run = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                palette_row(app, ui);
                popups(app, ui.ctx());
            });
            out.textures_delta.clear();
        };
        run(&mut app);
        app.palette_expanded = Some(Row::Main);
        run(&mut app);
        run(&mut app);
        let area = ctx
            .memory(|m| m.area_rect(egui::Id::new("palette_expanded")))
            .expect("every colour shown");
        assert!(
            area.top() >= thickness(&app, Row::Main),
            "{area:?} over the rows"
        );
    }

    /// A palette of thousands of colours opened out stays inside the
    /// window and scrolls, drawing only the rows in sight; it reached far
    /// past the window's bottom, most of its colours out of reach, with
    /// every swatch drawn on every frame (#5674).
    #[test]
    fn a_huge_palette_opened_out_stays_in_the_window_and_scrolls() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.palette = (0..2600)
            .map(|i| {
                let v = (i % 100) as f32 / 100.0;
                (format!("Ink {i}"), Color::Rgb { r: v, g: 1.0 - v, b: 0.5 })
            })
            .collect();
        app.palette_rgb = as_rgb(&app.palette);
        app.settings.palette.show_names = false;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1366.0, 764.0));
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                palette_row(app, ui);
                popups(app, ui.ctx());
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        run(&mut app, Vec::new());
        app.palette_expanded = Some(Row::Main);
        run(&mut app, Vec::new());
        run(&mut app, Vec::new());
        let drawn = run(&mut app, Vec::new());
        let area = ctx
            .memory(|m| m.area_rect(egui::Id::new("palette_expanded")))
            .expect("the table");
        assert!(
            area.top() >= screen.top() && area.bottom() <= screen.bottom(),
            "{area:?} inside {screen:?}"
        );
        assert!(area.height() > 500.0, "{area:?} uses the room there is");
        assert!(drawn < 2000, "{drawn} shapes: only the rows in sight");
        // The wheel brings the later colours: the last one can be picked.
        let inside = area.center();
        run(&mut app, vec![egui::Event::PointerMoved(inside)]);
        for _ in 0..40 {
            run(
                &mut app,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -400.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                }],
            );
        }
        crate::ui::tips::start_recording();
        run(&mut app, Vec::new());
        let tips = crate::ui::tips::recorded();
        assert!(tips.iter().any(|t| t.starts_with("Ink 2599")), "the last colour is drawn");
        assert!(!tips.iter().any(|t| t.starts_with("Ink 0\n")), "the first rows are not");
        // A palette that fits is drawn whole, as before.
        app.palette.truncate(200);
        app.palette_rgb = as_rgb(&app.palette);
        run(&mut app, Vec::new());
        let whole = run(&mut app, Vec::new());
        assert!(whole > 200, "{whole} shapes: every swatch");
    }

    /// Turning Show Color Names on from a row's menu shows the names at
    /// once: the row opens out as the list; off closes it (#3790).
    #[test]
    fn show_color_names_opens_the_list_at_once() {
        let mut app = App::headless();
        assert!(!colors_of(&app, Row::Main).is_empty());
        toggle_color_names(&mut app, Row::Main);
        assert!(app.settings.palette.show_names);
        assert_eq!(app.palette_expanded, Some(Row::Main));
        toggle_color_names(&mut app, Row::Main);
        assert!(!app.settings.palette.show_names);
        assert_eq!(app.palette_expanded, None);
    }

    /// Show Color Names opens the palette out as a scrolling list of
    /// names, narrow and no taller than 20 lines, clear of the row
    /// (#3512).
    #[test]
    fn show_color_names_opens_the_palette_as_a_list() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.palette.show_names = true;
        let run = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                palette_row(app, ui);
                popups(app, ui.ctx());
            });
            out.textures_delta.clear();
        };
        run(&mut app);
        app.palette_expanded = Some(Row::Main);
        run(&mut app);
        run(&mut app);
        let area = ctx
            .memory(|m| m.area_rect(egui::Id::new("palette_expanded")))
            .expect("the list shown");
        assert!(area.width() < 300.0, "{area:?}");
        assert!(area.height() < 20.0 * NAME_LINE + 40.0, "{area:?}");
        assert!(area.top() >= thickness(&app, Row::Main), "{area:?}");
    }

    /// With two rows the default palette is twice as thick and fills line
    /// by line: Black sits beside the No Color well with 90% Black next to
    /// it, and the second line goes on where the first ends; scrolling
    /// moves one swatch (#610).
    #[test]
    fn the_default_palette_can_show_several_rows() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let height = std::cell::Cell::new(0.0);
        let click = |app: &mut App, p: egui::Pos2| {
            clock.set(clock.get() + 1.0);
            for (i, pressed) in [(0, false), (1, true), (2, false), (3, false)] {
                let mut events = vec![egui::Event::PointerMoved(p)];
                if i == 1 || i == 2 {
                    events.push(egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 100.0),
                    )),
                    events,
                    time: Some({
                        clock.set(clock.get() + 0.05);
                        clock.get()
                    }),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let top = ui.cursor().top();
                    palette_row(app, ui);
                    height.set(ui.cursor().top() - top);
                });
                out.textures_delta.clear();
            }
        };
        let fill = |app: &App| app.doc().find_shape(id).expect("shape").fill.clone();
        let before = fill(&app);
        // The first column, one swatch down.
        let x = LEAD + 1.0 + SWATCH / 2.0;
        let second_line = egui::pos2(x, 3.0 + STRIDE + SWATCH / 2.0);
        click(&mut app, second_line);
        assert_eq!(fill(&app), before, "one row: nothing there");
        assert_eq!(thickness(&app, Row::Main), ROW_H);
        app.settings.palette.rows = 2;
        assert_eq!(thickness(&app, Row::Main), ROW_H + STRIDE);
        assert_eq!(thickness(&app, Row::Document), ROW_H);
        click(&mut app, second_line);
        let solid = |app: &App| match fill(app) {
            Fill::Solid(c) => c,
            other => panic!("{other:?}"),
        };
        // The second line starts with the swatch after the first line's
        // last (the No Color well takes the first slot).
        let cols = visible_slots(800.0, STRIDE);
        assert_eq!(solid(&app), app.palette[cols - 1].1);
        assert!(height.get() >= ROW_H + STRIDE, "{}", height.get());
        click(&mut app, egui::pos2(x + STRIDE, 3.0 + SWATCH / 2.0));
        assert_eq!(solid(&app), Color::cmyk_pct(0.0, 0.0, 0.0, 100.0));
        click(&mut app, egui::pos2(x + 2.0 * STRIDE, 3.0 + SWATCH / 2.0));
        assert_eq!(solid(&app), Color::cmyk_pct(0.0, 0.0, 0.0, 90.0));
        // The scroll arrow moves one swatch: Black comes under the pointer
        // of the first swatch.
        click(&mut app, egui::pos2(800.0 - 49.0 + 8.0, 12.0));
        assert_eq!(app.palette_scroll, 1);
        click(&mut app, egui::pos2(x, 3.0 + SWATCH / 2.0));
        assert_eq!(solid(&app), Color::cmyk_pct(0.0, 0.0, 0.0, 100.0));
        // Up to eight rows; more is not kept.
        app.settings.palette.rows = 5;
        assert_eq!(thickness(&app, Row::Main), ROW_H + 4.0 * STRIDE);
        app.settings.palette.rows = 9;
        assert_eq!(thickness(&app, Row::Main), ROW_H + 7.0 * STRIDE);
    }

    /// The palette's own menu has Rows > 1 Row, 2 Rows, 3 Rows: picking
    /// one changes the strip's rows and keeps it in the preferences
    /// (#610).
    #[test]
    fn the_palette_menu_picks_the_rows() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        App::setup_context(&ctx);
        let clock = std::cell::Cell::new(0.0);
        // One frame with `events`; the place of each text drawn.
        let mut frame = |app: &mut App, events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
            clock.set(clock.get() + 0.1);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.add_space(400.0);
                palette_row(app, ui)
            });
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => texts.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            texts
        };
        let press = |p: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let release = |p: egui::Pos2| {
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        let texts = frame(&mut app, Vec::new());
        assert!(texts.iter().all(|(t, _)| t != &tr("palette.rows")));
        // The menu button at the start of the strip.
        let button = egui::pos2(13.0 + 7.5, 400.0 + 2.0 + 11.0);
        frame(&mut app, press(button));
        frame(&mut app, release(button));
        let mut texts = frame(&mut app, Vec::new());
        let at = |texts: &[(String, egui::Rect)], key: &str| {
            texts
                .iter()
                .find(|(t, _)| t == &tr(key))
                .map(|(_, r)| r.center())
        };
        let rows = at(&texts, "palette.rows").expect("Rows in the palette menu");
        // Hovering Rows opens its submenu.
        for _ in 0..4 {
            texts = frame(&mut app, vec![egui::Event::PointerMoved(rows)]);
        }
        let two = at(&texts, "palette.rows_2").expect("2 Rows in the submenu");
        assert!(at(&texts, "palette.rows_1").is_some());
        assert!(at(&texts, "palette.rows_3").is_some());
        assert_eq!(crate::settings::rows_of(app.settings.palette.rows), Some(1));
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(two.x, rows.y))],
        );
        frame(&mut app, vec![egui::Event::PointerMoved(two)]);
        frame(&mut app, press(two));
        frame(&mut app, release(two));
        frame(&mut app, Vec::new());
        assert_eq!(crate::settings::rows_of(app.settings.palette.rows), Some(2));
        assert_eq!(thickness(&app, Row::Main), ROW_H + STRIDE);
    }

    /// An RGB drawing's palette holds the palette's colours as RGB (named
    /// as before); a CMYK drawing's keeps them CMYK (#483).
    #[test]
    fn an_rgb_drawing_gets_an_rgb_palette() {
        let mut app = App::headless();
        app.palette = vec![
            ("Cyan".into(), Color::cmyk_pct(100.0, 0.0, 0.0, 0.0)),
            ("Mine".into(), Color::rgb8(10, 20, 30)),
        ];
        app.palette_rgb = as_rgb(&app.palette);
        let cmyk = colors_of(&app, Row::Main);
        assert_eq!(cmyk, app.palette);
        let mut metadata = app.doc().metadata.clone();
        metadata.primary_color_mode = tracedraw_core::document::PrimaryColorMode::Rgb;
        app.run(tracedraw_core::Command::SetMetadata { metadata });
        let rgb = colors_of(&app, Row::Main);
        assert_eq!(rgb.len(), 2);
        assert!(rgb.iter().all(|(_, c)| c.model_name() == "RGB"), "{rgb:?}");
        assert_eq!(rgb[0].0, "Cyan");
        assert_eq!(rgb[0].1, Color::rgb8(0, 255, 255));
        assert_eq!(rgb[1].1, Color::rgb8(10, 20, 30));
        // The tooltip names the palette's own CMYK value beside the RGB
        // one applied (#4128); none for the document palette.
        assert_eq!(
            palette_value(&app, Row::Main, 0),
            Some(Color::cmyk_pct(100.0, 0.0, 0.0, 0.0))
        );
        assert_eq!(palette_value(&app, Row::Document, 0), None);
    }

    /// The default palette in an RGB drawing holds clean RGB values: black
    /// 0 0 0, white 255 255 255, the primaries at full, the tints as RGB
    /// tints (#620).
    #[test]
    fn the_default_palette_of_an_rgb_drawing_is_clean_rgb() {
        let mut app = App::headless();
        let mut metadata = app.doc().metadata.clone();
        metadata.primary_color_mode = tracedraw_core::document::PrimaryColorMode::Rgb;
        app.run(tracedraw_core::Command::SetMetadata { metadata });
        let rgb = colors_of(&app, Row::Main);
        let of = |name: &str| {
            rgb.iter()
                .find(|(n, _)| n == name)
                .map(|(_, c)| *c)
                .expect(name)
        };
        assert_eq!(rgb.len(), 95);
        assert_eq!(of("Black"), Color::rgb8(0, 0, 0));
        // Registration Black, an ink mix, is plain black on screen
        // (#3666).
        assert_eq!(of(crate::palette::REGISTRATION_BLACK), Color::rgb8(0, 0, 0));
        assert_eq!(of("White"), Color::rgb8(255, 255, 255));
        assert_eq!(of("50% Black"), Color::rgb8(128, 128, 128));
        assert_eq!(of("Red"), Color::rgb8(255, 0, 0));
        assert_eq!(of("Green"), Color::rgb8(0, 255, 0));
        assert_eq!(of("Blue"), Color::rgb8(0, 0, 255));
        assert_eq!(of("Yellow"), Color::rgb8(255, 255, 0));
        assert_eq!(of("Magenta"), Color::rgb8(255, 0, 255));
        assert_eq!(of("Orange"), Color::rgb8(255, 102, 0));
        assert!(rgb.iter().all(|(_, c)| c.model_name() == "RGB"));
        // The colours with black in them are clean RGB
        // values too (#620).
        assert_eq!(of("Purple"), Color::rgb8(153, 0, 204));
        assert_eq!(of("Dusty Blue"), Color::rgb8(102, 102, 204));
        assert_eq!(of("Sky Blue"), Color::rgb8(0, 204, 255));
        assert_eq!(of("Dark Green"), Color::rgb8(0, 51, 51));
        assert_eq!(of("Powder Blue"), Color::rgb8(204, 204, 255));
        assert_eq!(of("Dark Brown"), Color::rgb8(102, 51, 51));
        assert_eq!(of("90% Black"), Color::rgb8(26, 26, 26));
        // Every channel is a multiple of 17 or a 10% grey.
        for (n, c) in &rgb {
            let [r, g, b] = c.to_rgb8();
            let grey = r == g && g == b;
            assert!(
                grey || [r, g, b].iter().all(|v| v % 17 == 0),
                "{n}: {r} {g} {b}"
            );
        }
    }

    /// A colour added to the default palette in the Palette Editor moves
    /// the others along, and they keep their RGB values; the Palette
    /// Manager's built-in RGB default palette is the same table (#620).
    #[test]
    fn edited_default_palettes_keep_their_rgb_values() {
        let mut palette = crate::palette::default_cmyk();
        palette.insert(0, ("Mine".into(), Color::cmyk_pct(10.0, 0.0, 0.0, 0.0)));
        palette.retain(|(n, _)| n != "Black");
        let rgb = as_rgb(&palette);
        let of = |name: &str| rgb.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
        assert_eq!(of("Hot Pink"), Some(Color::rgb8(255, 51, 153)));
        assert_eq!(of("Dark Green"), Some(Color::rgb8(0, 51, 51)));
        assert_eq!(of("Mine"), Some(Color::rgb8(230, 255, 255)));
        // A default name with another colour is converted from its inks.
        let changed = vec![(
            "Hot Pink".to_string(),
            Color::cmyk_pct(0.0, 100.0, 0.0, 0.0),
        )];
        assert_eq!(as_rgb(&changed)[0].1, Color::rgb8(255, 0, 255));
        let builtin = crate::palette::builtin_palettes()
            .into_iter()
            .find(|p| p.key == "palette.default_rgb")
            .expect("the RGB default palette");
        assert_eq!(builtin.colors, crate::palette::default_rgb());
    }

    /// With the RGB default palette shown beside the CMYK one, an RGB
    /// drawing shows the CMYK palette's own colours: both read as RGB
    /// and looked the same (#5220). Alone, the CMYK palette is shown as
    /// RGB as before (#483).
    #[test]
    fn a_cmyk_palette_beside_an_rgb_one_keeps_its_colours() {
        let mut app = App::headless();
        let mut metadata = app.doc().metadata.clone();
        metadata.primary_color_mode = tracedraw_core::document::PrimaryColorMode::Rgb;
        app.run(tracedraw_core::Command::SetMetadata { metadata });
        let blue = |row: &[(String, Color)]| {
            row.iter()
                .find(|(n, _)| n == "Blue")
                .map(|(_, c)| *c)
                .expect("Blue")
        };
        assert_eq!(blue(&colors_of(&app, Row::Main)), Color::rgb8(0, 0, 255));
        let rgb = app
            .palettes
            .iter()
            .position(|p| p.key == "palette.default_rgb")
            .expect("the RGB default palette");
        app.visible_palettes.push(rgb);
        let main = colors_of(&app, Row::Main);
        assert_eq!(main, app.palette);
        assert_eq!(blue(&main).model_name(), "CMYK");
        assert_eq!(palette_value(&app, Row::Main, 0), None);
    }

    /// A CMYK colour outside the default palette takes 255 (1 - min(1,
    /// ink + K)) per channel in an RGB drawing (#620).
    #[test]
    fn inks_with_black_become_rgb_by_adding_the_black() {
        assert_eq!(
            in_rgb(Color::cmyk_pct(60.0, 40.0, 0.0, 40.0)),
            Color::rgb8(0, 51, 153)
        );
        assert_eq!(
            in_rgb(Color::cmyk_pct(0.0, 20.0, 20.0, 60.0)),
            Color::rgb8(102, 51, 51)
        );
        assert_eq!(
            in_rgb(Color::cmyk_pct(0.0, 0.0, 0.0, 100.0)),
            Color::rgb8(0, 0, 0)
        );
    }

    /// Ctrl+wheel over a palette sizes that palette's swatches alone: the
    /// document palette row kept the default palette's size and changed
    /// with it, both ways (#2900).
    #[test]
    fn ctrl_wheel_sizes_only_the_palette_under_the_pointer() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, which: Row, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.1);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 100.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| row(app, ui, which, false));
            out.textures_delta.clear();
        };
        let over = egui::pos2(LEAD + 60.0, 12.0);
        let wheel = |dy: f32| {
            vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::CTRL,
                },
            ]
        };
        assert_eq!(swatch_side_of(&app, Row::Document), 20.0);
        // Over the default palette: it grows, the document row stays.
        frame(&mut app, Row::Main, vec![egui::Event::PointerMoved(over)]);
        frame(&mut app, Row::Main, wheel(1.0));
        assert_eq!(swatch_side_of(&app, Row::Main), 22.0);
        assert_eq!(swatch_side_of(&app, Row::Document), 20.0);
        assert_eq!(app.doc_palette_scroll, 0);
        // Over the document row: it shrinks, the default palette stays.
        frame(
            &mut app,
            Row::Document,
            vec![egui::Event::PointerMoved(over)],
        );
        frame(&mut app, Row::Document, wheel(-1.0));
        assert_eq!(swatch_side_of(&app, Row::Document), 18.0);
        assert_eq!(swatch_side_of(&app, Row::Main), 22.0);
        assert_eq!(app.palette_scroll, 0);
        // Preferences written before the document row had a size of its
        // own: it shows the default palette's until either is sized.
        let mut old = crate::settings::PalettePrefs {
            swatch_size: 24,
            document_swatch_size: 0,
            ..Default::default()
        };
        assert_eq!(old.document_swatch(), 24);
        old.document_swatch_size = 30;
        assert_eq!(old.document_swatch(), 30);
    }

    /// Ctrl+wheel over a palette row sizes its swatches (up larger, down
    /// smaller, 2 px a notch, 8 to 48 px) and scrolls nothing; the
    /// plain wheel scrolls it and sizes nothing.
    #[test]
    fn ctrl_wheel_sizes_the_swatches_and_the_plain_wheel_scrolls() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.1);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 100.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
            out.textures_delta.clear();
        };
        let over = egui::pos2(LEAD + 60.0, 12.0);
        let wheel = |dy: f32, modifiers: egui::Modifiers| {
            vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers,
                },
            ]
        };
        frame(&mut app, Vec::new());
        frame(&mut app, vec![egui::Event::PointerMoved(over)]);
        assert_eq!(swatch_side(&app), 20.0);
        frame(&mut app, wheel(-1.0, egui::Modifiers::CTRL));
        assert_eq!(app.settings.palette.swatch_size, 18);
        assert_eq!(app.palette_scroll, 0, "Ctrl+wheel scrolls nothing");
        frame(&mut app, Vec::new());
        assert_eq!(thickness(&app, Row::Main), 23.0);
        frame(&mut app, wheel(1.0, egui::Modifiers::CTRL));
        frame(&mut app, wheel(1.0, egui::Modifiers::CTRL));
        assert_eq!(app.settings.palette.swatch_size, 22);
        for _ in 0..40 {
            frame(&mut app, wheel(1.0, egui::Modifiers::CTRL));
        }
        assert_eq!(
            app.settings.palette.swatch_size,
            crate::settings::SWATCH_MAX
        );
        frame(&mut app, Vec::new());
        assert_eq!(thickness(&app, Row::Main), 48.0 + 5.0);
        assert_eq!(app.palette_scroll, 0);
        // The plain wheel scrolls, a swatch a notch, and sizes nothing.
        frame(&mut app, wheel(-1.0, egui::Modifiers::NONE));
        assert_eq!(app.palette_scroll, 1);
        frame(&mut app, wheel(-1.0, egui::Modifiers::NONE));
        assert_eq!(app.palette_scroll, 2);
        frame(&mut app, wheel(1.0, egui::Modifiers::NONE));
        assert_eq!(app.palette_scroll, 1);
        assert_eq!(
            app.settings.palette.swatch_size,
            crate::settings::SWATCH_MAX
        );
    }

    /// In the browser a wheel notch comes as three lines (Firefox) or as
    /// 100 pixels (Chromium): the plain wheel scrolls a palette row one
    /// swatch a notch and Ctrl+wheel sizes its swatches one size a notch,
    /// as on the desktop (#1406). Parts of a notch from a touchpad add
    /// up to one step; each half of a browser notch scrolled a whole one.
    #[test]
    fn a_browser_wheel_notch_steps_a_palette_row_once() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.1);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 100.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
            out.textures_delta.clear();
        };
        let over = egui::pos2(LEAD + 60.0, 12.0);
        let turn = |unit, dy: f32, modifiers| {
            vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers,
                },
            ]
        };
        use egui::MouseWheelUnit::{Line, Point};
        let none = egui::Modifiers::NONE;
        frame(&mut app, Vec::new());
        frame(&mut app, vec![egui::Event::PointerMoved(over)]);
        crate::ui::field::set_web_wheel(true);
        let mut scroll = 0i64;
        for (unit, dy, step) in [
            (Line, -3.0, 1),
            (Point, -100.0, 1),
            (Line, 3.0, -1),
            (Point, -50.0, 0),
            (Point, -50.0, 1),
            (Point, -40.0, 0),
            (Point, 40.0, 0),
        ] {
            frame(&mut app, turn(unit, dy, none));
            scroll += step;
            assert_eq!(app.palette_scroll as i64, scroll, "{unit:?} {dy}");
        }
        assert_eq!(swatch_side(&app), 20.0);
        frame(&mut app, turn(Line, 3.0, egui::Modifiers::CTRL));
        assert_eq!(app.settings.palette.swatch_size, 22);
        frame(&mut app, turn(Point, -100.0, egui::Modifiers::CTRL));
        assert_eq!(app.settings.palette.swatch_size, 20);
        assert_eq!(
            app.palette_scroll as i64, scroll,
            "Ctrl+wheel scrolls nothing"
        );
        crate::ui::field::set_web_wheel(false);
    }

    #[test]
    fn rows_fit_whole_swatches() {
        assert_eq!(visible_slots(LEAD + TAIL + 1.0 + 21.0 * 10.0, STRIDE), 10);
        assert_eq!(visible_slots(10.0, STRIDE), 1);
    }

    /// What a finger on a swatch does, with the events a touch screen
    /// sends (a touch and the pointer it moves): a tap fills, a hold of
    /// half a second let go sets the outline, a hold of a second shows
    /// the shades and the release then changes nothing (#1611, #1707).
    /// The mouse keeps its own: a held left button shows the shades.
    #[test]
    fn a_finger_held_on_a_swatch_sets_the_outline() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind};
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>, dt: f64| {
            clock.set(clock.get() + dt);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 100.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
            out.textures_delta.clear();
        };
        let at = egui::pos2(LEAD + 6.5 * STRIDE, 12.0);
        let touch = |phase: egui::TouchPhase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(7),
            phase,
            pos: at,
            force: None,
        };
        let press = |pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // A finger down for `secs`, then lifted; frames every 50 ms.
        let finger = |app: &mut App, secs: f64| {
            frame(
                app,
                vec![
                    touch(egui::TouchPhase::Start),
                    egui::Event::PointerMoved(at),
                    press(true),
                ],
                0.05,
            );
            let mut held = 0.0;
            while held + 0.05 < secs {
                frame(app, Vec::new(), 0.05);
                held += 0.05;
            }
            frame(
                app,
                vec![
                    touch(egui::TouchPhase::End),
                    press(false),
                    egui::Event::PointerGone,
                ],
                0.05,
            );
            frame(app, Vec::new(), 0.05);
        };
        let mut app = App::headless();
        app.show_welcome = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let look = |app: &App| {
            let s = app.doc().find_shape(id).expect("rect");
            (s.fill.clone(), s.stroke.as_ref().map(|k| k.color))
        };
        frame(&mut app, Vec::new(), 0.05);
        let (fill0, outline0) = look(&app);
        // A tap fills.
        finger(&mut app, 0.1);
        let (fill, outline) = look(&app);
        assert_ne!(fill, fill0, "a tap fills");
        assert_eq!(outline, outline0, "a tap leaves the outline");
        let Fill::Solid(color) = fill.clone() else {
            panic!("a solid fill: {fill:?}");
        };
        app.undo();
        assert_eq!(look(&app), (fill0.clone(), outline0));
        // Held, let go: the outline takes the colour, the fill stays.
        finger(&mut app, 0.6);
        assert_eq!(
            look(&app),
            (fill0.clone(), Some(color)),
            "a hold sets the outline"
        );
        assert!(app.palette_shades.is_none());
        app.undo();
        assert_eq!(look(&app), (fill0.clone(), outline0));
        // Held for a second: the shades, and the release changes nothing.
        finger(&mut app, 1.2);
        assert_eq!(
            look(&app),
            (fill0.clone(), outline0),
            "the long hold shows the shades"
        );
        assert!(app.palette_shades.is_some());
        app.palette_shades = None;
        frame(&mut app, Vec::new(), 0.05);
        // The mouse: the left button held shows the shades at once.
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(at), press(true)],
            0.05,
        );
        for _ in 0..12 {
            frame(&mut app, Vec::new(), 0.05);
        }
        assert!(
            app.palette_shades.is_some(),
            "a held button shows the shades"
        );
        frame(&mut app, vec![press(false)], 0.05);
        assert_eq!(look(&app), (fill0, outline0));
    }

    /// A finger dragged along a palette row longer than its room scrolls
    /// the row with the finger, a swatch for every swatch's width, and
    /// fills nothing when it lifts; a finger dragged off the row drags
    /// its colour as before; the mouse dragged along the row scrolls
    /// nothing (#1997).
    #[test]
    fn a_finger_dragged_along_the_palette_scrolls_it() {
        use tracedraw_core::{geometry::Rect as R, ShapeKind};
        let ctx = crate::theme::ui_context();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.02);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 40.0),
                )),
                events,
                time: Some(clock.get()),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| palette_row(app, ui));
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

        let mut app = App::headless();
        app.show_welcome = false;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: R::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        let fill = |app: &App| app.doc().find_shape(id).expect("rect").fill.clone();
        for _ in 0..3 {
            frame(&mut app, Vec::new());
        }
        assert_eq!(app.palette_scroll, 0);
        assert!(
            swatch_count(&app, Row::Main) > visible_slots(300.0, STRIDE),
            "the row is longer than its room"
        );
        let fill0 = fill(&app);
        // The fifth swatch, dragged 80 px along the row: the first 10
        // decide the slide, the 70 after it scroll three swatches.
        let at = egui::pos2(LEAD + 1.0 + 4.0 * STRIDE + 10.0, 13.0);
        drag(&mut app, at, at - egui::vec2(80.0, 0.0), 8, true, true);
        assert_eq!(app.palette_scroll, 3);
        assert_eq!(fill(&app), fill0, "the slide filled nothing");
        assert_eq!(app.palette_drag, None);
        // Off the row: the colour comes along.
        drag(&mut app, at, at - egui::vec2(0.0, 30.0), 3, true, false);
        assert!(
            app.palette_drag.is_some(),
            "a finger dragged off the row drags the colour"
        );
        assert_eq!(app.palette_scroll, 3);
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut app,
            vec![
                touch(egui::TouchPhase::End, at - egui::vec2(0.0, 30.0)),
                press(at - egui::vec2(0.0, 30.0), false),
                egui::Event::PointerGone,
            ],
        );
        frame(&mut app, Vec::new());
        // The mouse along the row scrolls nothing (it drags the colour).
        drag(&mut app, at, at - egui::vec2(80.0, 0.0), 8, false, false);
        assert_eq!(app.palette_scroll, 3, "the mouse scrolls nothing");
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut app,
            vec![
                press(at - egui::vec2(80.0, 0.0), false),
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.palette_scroll, 3);
        assert_eq!(fill(&app), fill0);
    }
}

#[cfg(test)]
mod dynamic_root_menu_tests {
    use super::*;

    fn keep_only(app: &mut App, scene: &str, visible: &[&str]) {
        let menu = crate::ui::context_menus::CATALOG
            .iter()
            .find(|menu| menu.id == scene)
            .expect("palette scene");
        for item in menu.items {
            app.settings
                .context_menus
                .set_visible(scene, item, visible.contains(item));
        }
    }

    fn has_items(app: &App, which: Row, scene: &str) -> bool {
        crate::ui::context_menus::has_visible_items_with(
            &app.settings.context_menus,
            scene,
            &menu_dynamic_items(app, which, scene),
        )
    }

    #[test]
    fn a_custom_size_keeps_the_root_only_when_its_dynamic_row_exists() {
        let mut app = App::headless();
        for scene in ["palette", "palette_swatch"] {
            keep_only(&mut app, scene, &["palette.size"]);
            app.settings.palette.swatch_size = 20;
            assert!(
                !has_items(&app, Row::Main, scene),
                "named size has no dynamic row"
            );
            app.settings.palette.swatch_size = 22;
            assert!(
                has_items(&app, Row::Main, scene),
                "custom size is still shown"
            );
            app.settings
                .context_menus
                .set_visible(scene, "palette.size", false);
            assert!(
                !has_items(&app, Row::Main, scene),
                "hidden parent hides the custom row"
            );
        }
        keep_only(&mut app, "palette_document", &["palette.size"]);
        app.settings.palette.document_swatch_size = 22;
        assert!(!has_items(&app, Row::Document, "palette_document"));
    }

    #[test]
    fn among_toolbars_keeps_only_a_palette_bar_root_with_a_visible_parent() {
        let mut app = App::headless();
        app.settings
            .palette_bars
            .push(crate::settings::PaletteBarPrefs::default());
        for scene in ["palette", "palette_swatch"] {
            keep_only(
                &mut app,
                scene,
                &["palette.position", "palette.among_toolbars"],
            );
            assert!(
                !has_items(&app, Row::Main, scene),
                "main strip has no among-toolbars row"
            );
            assert!(
                has_items(&app, Row::Extra(0), scene),
                "extra bar offers the row"
            );
            app.settings
                .context_menus
                .set_visible(scene, "palette.position", false);
            assert!(
                !has_items(&app, Row::Extra(0), scene),
                "hidden parent hides its dynamic choice"
            );
        }
        keep_only(
            &mut app,
            "palette_document",
            &["palette.position", "palette.among_toolbars"],
        );
        assert!(!has_items(&app, Row::Document, "palette_document"));
    }
}
