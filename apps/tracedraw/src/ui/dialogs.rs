//! Dialogs: pages, layers, Options (multi-page), Document Info,
//! Export, Print, Print Merge, Find and Replace, tables, QR codes,
//! bitmaps (convert, straighten, resample, inflate, trace),
//! text (tabs, columns, bullets, drop cap, statistics, spell check),
//! colour management, font manager, palette editor, confirmations.

use crate::app::{App, Units};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::btn_icons::IconUi;
use crate::ui::tips::RichTip;
use egui::{Context, Ui};
use tracedraw_core::{
    document::ShapeKind,
    geometry::{Rect, Size},
    Color, Command,
};

pub use crate::ui::options::OptionsPage;

/// The lowest export resolution: an A4 page comes out 9 x 12 pixels.
pub const MIN_EXPORT_DPI: f64 = 1.0;

/// Square icon sizes offered to users, in pixels.
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
pub const DEFAULT_ICO_SIZE: u32 = 256;

pub(crate) fn ico_size_combo(ui: &mut Ui, size: &mut u32, width: f32) -> egui::Response {
    let label = |px| format!("{px} × {px} px");
    crate::ui::keynav::ComboBox::from_id_salt("ico_size")
        .field_arrow()
        .selected_text(label(*size))
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for px in ICO_SIZES {
                ui.selectable_value(size, px, label(px));
            }
        })
        .response
}

/// The pixel size a raster export of `w_mm` by `h_mm` has at `dpi` (the
/// renderer rounds up).
pub fn export_pixels(w_mm: f64, h_mm: f64, dpi: f64) -> (u32, u32) {
    let px = |mm: f64| {
        tracedraw_render::whole_pixels(mm / 25.4 * dpi).clamp(1.0, f64::from(u32::MAX)) as u32
    };
    (px(w_mm), px(h_mm))
}

/// The resolution that makes `mm` come out `px` pixels wide, within the
/// export range; `None` for an empty side.
pub fn dpi_for_pixels(mm: f64, px: u32) -> Option<f64> {
    if !(mm > 0.0 && mm.is_finite()) {
        return None;
    }
    // A hair under, so rounding up gives exactly `px`.
    let dpi = f64::from(px) * 25.4 / mm * (1.0 - 1e-9);
    Some(dpi.clamp(MIN_EXPORT_DPI, 2400.0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportState {
    /// File > Export opened it: exporting keeps the choices for the next
    /// export (`App::keep_export_choices`).
    pub remember: bool,
    pub format: usize,
    pub dpi: f64,
    /// ICO: the side of the square output in pixels.
    pub ico_size: u32,
    /// More than the current page: every page, or with `page_list` the
    /// pages listed in `pages` (#1382).
    pub all_pages: bool,
    /// With `all_pages`: only the pages of `pages`, a list such as
    /// "1-3, 5" (#1382).
    pub page_list: bool,
    pub pages: String,
    /// With facing pages: each spread of the chosen pages as one page as
    /// wide as both (#1972); else every page on its own.
    pub spreads: bool,
    /// A format one file holds every page in (PDF, PostScript...): each
    /// page to a file of its own instead, numbered (#4875).
    pub separate_pages: bool,
    /// One file per page: each file named with its page's name, where
    /// the page has one, instead of the drawing's name and the page's
    /// number (#4674).
    pub page_names: bool,
    pub selection_only: bool,
    /// Every shown object of the current page, those off the page too,
    /// in a picture sized to fit them (#5524; the choice shows with
    /// Options > Export `export_all_objects_choice`).
    pub all_objects: bool,
    /// Plain PDF: convert process colours to CMYK for print.
    pub pdf_cmyk: bool,
    pub transparent: bool,
    /// Bitmaps: edges smoothed (on), or hard pixels all in or all out of
    /// a shape (#3807).
    pub anti_alias: bool,
    pub quality: u8,
    pub web: bool,
    /// PDF: every text as curves, so the file needs no fonts (#1382).
    pub text_as_curves: bool,
    /// SVG: how text goes in (#2289): 0 as curves, 1 as text naming its
    /// fonts, 2 as text with the fonts inside the file.
    pub svg_text: usize,
    /// PDF only: 0 plain, 1 X-1a, 2 X-3, 3 X-4.
    pub pdf_standard: usize,
    /// AI only: an index into [`AI_VERSIONS`], 0 the PDF-compatible
    /// file, 1 the classic version 8 file (#1728).
    pub ai_version: usize,
    pub bleed_mm: f64,
    /// PDF: colour and gray pictures JPEG compressed at `pdf_quality`
    /// (1 to 100), for smaller files to share (#4265).
    pub pdf_compress: bool,
    pub pdf_quality: u8,
    /// PDF: the pictures compressed harder, and downsampled if need be,
    /// until the file fits in `pdf_target_mb` megabytes (#4265).
    pub pdf_target: bool,
    pub pdf_target_mb: f64,
    /// The target size shown in kilobytes (#4452).
    pub pdf_target_kb: bool,
    /// PDF: the page size the pages are fitted to while compressing
    /// (#4617), an index in [`crate::export::PDF_PAGE_SIZES`] (0 keeps
    /// the document's), with `pdf_page_mm` for a custom size.
    pub pdf_page: usize,
    pub pdf_page_mm: (f64, f64),
    pub output_condition: String,
    /// An installed script filter chosen instead of `format`, by name.
    pub script: Option<String>,
    /// The file's title and tags (keywords), for formats that keep them.
    pub title: String,
    pub tags: String,
    /// WebP without loss (else lossy at the quality, #592).
    pub webp_lossless: bool,
    /// PNG, JPEG and TIFF in RGB, and a plain PDF, carry the RGB colour
    /// profile their colours are in (#6566). Off at first: no profile.
    pub embed_profile: bool,
    /// TIFF: how the pixels are compressed, an index (0 none, 1 LZW,
    /// 2 ZIP; #4802).
    pub tiff_compression: usize,
    /// The export preset chosen (its name), empty for none (#547).
    pub preset: String,
    /// A name being typed for a new preset (false) or for renaming the
    /// chosen one (true).
    pub preset_name: Option<(String, bool)>,
    /// The preset whose delete button was pressed: the dialog asks
    /// whether to delete it before it does (#1816).
    pub preset_delete: Option<String>,
    /// The unit the bitmap size is typed in: an index into
    /// [`EXPORT_SIZE_UNITS`] (#617).
    pub size_unit: usize,
    /// Bitmaps: the artwork's printed size against the page's, the same
    /// across and down (1 = as drawn, #617).
    pub scale: f64,
    /// JPEG and TIFF: the colours written, an index into
    /// [`EXPORT_COLOR_MODES`] (0 RGB, 1 CMYK, 2 Grayscale; #1763).
    pub color_mode: usize,
    /// An area of the current page (page millimetres) exported with
    /// everything that shows in it, cut to it: a slice of the Export
    /// docker.
    pub area: Option<tracedraw_core::geometry::Rect>,
    /// The file chosen in the Save dialog before the options were shown
    /// (File > Export on the desktop): OK writes it, its extension
    /// following the format chosen. `None`: OK asks where to save (the
    /// presets for the web and office, the browser, Android).
    pub target: Option<std::path::PathBuf>,
    /// "Do not show this dialog again" as ticked in the dialog: it
    /// becomes Options > Global > File Formats' setting on OK only, so
    /// Cancel leaves the setting as it was.
    pub dont_show: bool,
    /// PLT: the drawing's size in the file against the page's (1 =
    /// 100 %), the plotter's origin at the page's middle (else its
    /// bottom left corner), plotter units per inch, HPGL/2 pen colours
    /// and widths (else plain HP-GL), one pen for every outline and how
    /// closely curves are followed, mm (#2652).
    pub plt_scale: f64,
    pub plt_centre: bool,
    pub plt_units: f64,
    pub plt_hpgl2: bool,
    pub plt_one_pen: bool,
    pub plt_resolution: f64,
    /// DXF: the drawing unit, an index into
    /// [`tracedraw_io::dxf::DxfUnits::ALL`] (#3583).
    pub dxf_units: usize,
    /// DXF: how curves are written, an index into
    /// [`tracedraw_io::dxf::DxfCurves::ALL`] (#4012).
    pub dxf_curves: usize,
    /// WMF: dashed outlines written as solid lines (#3819).
    pub wmf_solid_dashes: bool,
}

impl Default for ExportState {
    fn default() -> Self {
        ExportState {
            remember: false,
            format: 0,
            dpi: 300.0,
            ico_size: DEFAULT_ICO_SIZE,
            all_pages: false,
            page_list: false,
            pages: String::new(),
            spreads: false,
            separate_pages: false,
            page_names: false,
            selection_only: false,
            all_objects: false,
            pdf_cmyk: false,
            transparent: true,
            anti_alias: true,
            quality: 90,
            web: false,
            text_as_curves: false,
            svg_text: 0,
            pdf_standard: 0,
            ai_version: 0,
            bleed_mm: 0.0,
            pdf_compress: false,
            pdf_quality: 75,
            pdf_target: false,
            pdf_target_mb: 5.0,
            pdf_target_kb: false,
            pdf_page: 0,
            pdf_page_mm: (210.0, 297.0),
            // Empty: the drawing's CMYK profile (#3829).
            output_condition: String::new(),
            script: None,
            title: String::new(),
            tags: String::new(),
            webp_lossless: false,
            embed_profile: false,
            tiff_compression: 1,
            preset: String::new(),
            preset_name: None,
            preset_delete: None,
            size_unit: 0,
            scale: 1.0,
            color_mode: 0,
            area: None,
            target: None,
            dont_show: false,
            plt_scale: 1.0,
            plt_centre: false,
            plt_units: 1016.0,
            plt_hpgl2: true,
            plt_one_pen: false,
            plt_resolution: 0.02,
            dxf_units: 0,
            dxf_curves: 0,
            wmf_solid_dashes: false,
        }
    }
}

impl ExportState {
    pub(crate) fn set_selection_only(&mut self, selected: bool) {
        self.selection_only = selected;
        if selected {
            self.all_objects = false;
        }
    }

    fn set_all_objects(&mut self, all: bool) {
        self.all_objects = all;
        if all {
            self.selection_only = false;
        }
    }
}

#[cfg(test)]
mod export_scope_tests {
    use super::ExportState;

    #[test]
    fn changing_the_export_scope_clears_the_other_choice() {
        let mut st = ExportState::default();
        st.set_selection_only(true);
        st.set_all_objects(true);
        assert!(!st.selection_only && st.all_objects);

        st.set_selection_only(true);
        assert!(st.selection_only && !st.all_objects);

        st.set_selection_only(false);
        assert!(!st.selection_only && !st.all_objects);

        st.set_all_objects(true);
        st.set_all_objects(false);
        assert!(!st.selection_only && !st.all_objects);
    }
}

/// The colour modes of a JPEG or TIFF export (#1763): RGB as drawn on
/// screen, CMYK inks for print, or one channel of grey.
pub const EXPORT_COLOR_MODES: [ExportColorMode; 5] = [
    ExportColorMode::Rgb,
    ExportColorMode::Cmyk,
    ExportColorMode::Gray,
    ExportColorMode::Paletted,
    ExportColorMode::BlackWhite,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportColorMode {
    Rgb,
    Cmyk,
    Gray,
    /// Indexed: a PNG with a palette of at most 256 colours (#4314).
    Paletted,
    /// Black and white: a 1-bit PNG (#4314).
    BlackWhite,
}

impl ExportColorMode {
    /// The name shown in the Export dialog.
    pub fn label(self) -> String {
        match self {
            ExportColorMode::Rgb => "RGB".into(),
            ExportColorMode::Cmyk => "CMYK".into(),
            ExportColorMode::Gray => tr("palette.model_gray"),
            ExportColorMode::Paletted => tr("dialog.convert_mode_paletted"),
            ExportColorMode::BlackWhite => tr("dialog.black_and_white"),
        }
    }

    /// Whether the format `ext` can be written in this mode: JPEG and
    /// TIFF in RGB, CMYK or grey; PNG in RGB, grey, indexed or black and
    /// white (#4314).
    pub fn offered_for(self, ext: &str) -> bool {
        match ext {
            "jpg" | "tif" => matches!(
                self,
                ExportColorMode::Rgb | ExportColorMode::Cmyk | ExportColorMode::Gray
            ),
            "png" => self != ExportColorMode::Cmyk,
            _ => self == ExportColorMode::Rgb,
        }
    }

    /// The bitmap formats (by extension) that take a colour mode.
    pub fn applies_to(ext: &str) -> bool {
        matches!(ext, "jpg" | "tif" | "png")
    }
}

impl ExportState {
    /// TIFF: the compression and the resolution the file records (#4802).
    pub fn tiff(&self) -> (usize, f64) {
        (self.tiff_compression, self.dpi)
    }
}

impl ExportState {
    /// The colour mode the export writes: the one chosen for JPEG and
    /// TIFF, RGB for every other format.
    pub fn color_mode_for(&self, ext: &str) -> ExportColorMode {
        if ExportColorMode::applies_to(ext) {
            EXPORT_COLOR_MODES
                .get(self.color_mode)
                .copied()
                .filter(|m| m.offered_for(ext))
                .unwrap_or(ExportColorMode::Rgb)
        } else {
            ExportColorMode::Rgb
        }
    }
}

/// The units a bitmap export's size is shown and typed in, with their
/// length in mm (pixels have none: they follow the resolution).
pub const EXPORT_SIZE_UNITS: [(&str, f64); 4] =
    [("px", 0.0), ("mm", 1.0), ("cm", 10.0), ("in", 25.4)];

/// The smallest and largest bitmap export scale.
pub const EXPORT_SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.01..=100.0;

/// What the bitmap size fields show for an artwork `w_mm` by `h_mm` with
/// `st`'s scale, resolution and unit.
pub fn export_size_in_unit(w_mm: f64, h_mm: f64, st: &ExportState) -> (f64, f64) {
    let unit = EXPORT_SIZE_UNITS[st.size_unit.min(EXPORT_SIZE_UNITS.len() - 1)].1;
    if unit > 0.0 {
        let s = st.scale_or_one();
        (w_mm * s / unit, h_mm * s / unit)
    } else {
        let (w, h) = export_pixels(w_mm, h_mm, st.render_dpi());
        (f64::from(w), f64::from(h))
    }
}

/// A size typed in a bitmap size field: `typed` (in `st`'s unit) for the
/// side that is `side_mm` long on the page. It sets the scale of the
/// artwork, the resolution staying: in pixels the scale that gives that
/// many pixels at the resolution, in a length the printed size. The
/// other side follows (#617). Pixels set the resolution before, so a
/// size typed changed the resolution (#2640).
pub fn set_export_size(st: &mut ExportState, side_mm: f64, typed: f64) {
    if !(side_mm > 0.0 && side_mm.is_finite() && typed > 0.0 && typed.is_finite()) {
        return;
    }
    let unit = EXPORT_SIZE_UNITS[st.size_unit.min(EXPORT_SIZE_UNITS.len() - 1)].1;
    let dpi = st.dpi.max(MIN_EXPORT_DPI);
    let scale = if unit > 0.0 {
        typed * unit / side_mm
    } else {
        let px = typed.round().clamp(1.0, 200_000.0) as u32;
        let Some(render) = dpi_for_pixels(side_mm, px) else {
            return;
        };
        render / dpi
    };
    // Not past what the highest resolution can draw.
    let most = (2400.0 / dpi).min(*EXPORT_SCALE_RANGE.end());
    let least = EXPORT_SCALE_RANGE.start().min(most);
    st.scale = scale.clamp(least, most);
}

/// A resolution typed or picked in the Export dialog. The size stays as
/// shown: in pixels the scale makes up for it, so as many pixels come
/// out, recorded at the new resolution; in a length the printed size
/// stays and the pixels follow the resolution (#2640: a resolution
/// changed the pixel size).
pub fn set_export_dpi(st: &mut ExportState, dpi: f64) {
    if !(dpi.is_finite() && dpi > 0.0) {
        return;
    }
    let dpi = dpi.clamp(MIN_EXPORT_DPI, 2400.0);
    let unit = EXPORT_SIZE_UNITS[st.size_unit.min(EXPORT_SIZE_UNITS.len() - 1)].1;
    if unit <= 0.0 {
        let render = st.render_dpi();
        let most = (2400.0 / dpi).min(*EXPORT_SCALE_RANGE.end());
        let least = EXPORT_SCALE_RANGE.start().min(most);
        st.scale = (render / dpi).clamp(least, most);
    }
    st.dpi = dpi;
}

/// Where a `.cdr` file that does not open right is sent in.
pub const CDR_ISSUE: &str =
    "https://github.com/mxl2498/fangcun-draw/issues/new?template=cdr_file.yml";

pub const PDF_STANDARDS: [&str; 4] = ["PDF 1.4", "PDF/X-1a:2003", "PDF/X-3:2003", "PDF/X-4"];

impl ExportState {
    /// The scale, 1 when it is not a usable number.
    pub fn scale_or_one(&self) -> f64 {
        if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
                .clamp(*EXPORT_SCALE_RANGE.start(), *EXPORT_SCALE_RANGE.end())
        } else {
            1.0
        }
    }

    /// The resolution bitmaps are drawn at: the one the file records,
    /// times the scale.
    pub fn render_dpi(&self) -> f64 {
        (self.dpi * self.scale_or_one()).clamp(MIN_EXPORT_DPI, 2400.0)
    }

    /// The indexes of the pages to export among `count` pages, the
    /// current one being `current`: that page alone, every page, or the
    /// pages listed, in the order listed (every page when the list names
    /// none of them, as Print does). The selection is exported from the
    /// current page (#1382).
    pub fn page_indexes(&self, count: usize, current: usize) -> Vec<usize> {
        let current = vec![current.min(count.saturating_sub(1))];
        if self.selection_only || self.all_objects || !self.all_pages {
            return current;
        }
        if self.page_list {
            let picked = parse_page_list(&self.pages, count);
            if !picked.is_empty() {
                return picked;
            }
        }
        (0..count).collect()
    }

    /// The export format `ext` writes one file holding every page; the
    /// others write one file per page (#1382).
    pub fn one_file_for_all_pages(ext: &str) -> bool {
        matches!(ext, "pdf" | "ai" | "ps" | "prn" | "html")
    }

    /// The SVG export's choices (#2289).
    pub fn svg_options(&self) -> tracedraw_io::svg::SvgOptions {
        use tracedraw_io::svg::SvgText;
        tracedraw_io::svg::SvgOptions {
            text: match self.svg_text {
                1 => SvgText::Text,
                2 => SvgText::TextWithFonts,
                _ => SvgText::Curves,
            },
        }
    }

    /// The DXF export's choices (#3583).
    pub fn dxf_options(&self) -> tracedraw_io::dxf::DxfOptions {
        use tracedraw_io::dxf::{DxfCurves, DxfUnits};
        tracedraw_io::dxf::DxfOptions {
            units: DxfUnits::ALL
                .get(self.dxf_units)
                .copied()
                .unwrap_or_default(),
            curves: DxfCurves::ALL
                .get(self.dxf_curves)
                .copied()
                .unwrap_or_default(),
            text_as_curves: self.text_as_curves,
        }
    }

    /// The WMF export's choices (#3819).
    pub fn wmf_options(&self) -> tracedraw_io::emf::WmfOptions {
        tracedraw_io::emf::WmfOptions {
            solid_dashes: self.wmf_solid_dashes,
        }
    }

    /// The PLT export's choices (#2652), each within its range.
    pub fn plt_options(&self) -> tracedraw_io::plt::PltOptions {
        tracedraw_io::plt::PltOptions {
            scale: self.plt_scale,
            origin: if self.plt_centre {
                tracedraw_io::plt::PltOrigin::PageCentre
            } else {
                tracedraw_io::plt::PltOrigin::BottomLeft
            },
            units_per_inch: self.plt_units,
            hpgl2: self.plt_hpgl2,
            one_pen: self.plt_one_pen,
            curve_resolution: self.plt_resolution,
        }
        .sane()
    }

    /// The AI export writes the classic version 8 file (PostScript, one
    /// artboard), not the PDF-compatible one (#1728).
    pub fn classic_ai(&self) -> bool {
        self.ai_version == 1
    }

    /// [`Self::one_file_for_all_pages`] with the choices made: a classic
    /// AI file holds one page.
    pub fn one_file_holds_the_pages(&self, ext: &str) -> bool {
        self.one_file_can_hold_the_pages(ext) && !self.separate_pages
    }

    /// Whether a file of `ext` can hold every page with the choices made
    /// (a classic AI file holds one page), whether or not
    /// [`Self::separate_pages`] asks for a file a page (#4875).
    pub fn one_file_can_hold_the_pages(&self, ext: &str) -> bool {
        Self::one_file_for_all_pages(ext) && !(ext == "ai" && self.classic_ai())
    }

    /// The formats one file holds every page in (PDF, PostScript, PRN):
    /// they export the whole document unless their last export, or the
    /// person, chose the current page alone (#1161).
    pub fn pages_by_default(format: usize) -> bool {
        matches!(
            EXPORT_FORMATS.get(format).map(|f| f.1),
            Some("pdf" | "ps" | "prn")
        )
    }

    pub fn web() -> Self {
        ExportState {
            format: 2,
            dpi: 96.0,
            web: true,
            ..Default::default()
        }
    }
    /// Export for Web for a drawing in `units` whose pixels are `dpi`
    /// dots per inch: a drawing measured in pixels comes out at its own
    /// resolution, so a 1280 by 720 px page is 1280 by 720 pixels; at
    /// 96 dpi a page of 72 dpi pixels came out a third larger (#5766).
    pub fn web_for(units: crate::app::Units, dpi: f64) -> Self {
        let mut st = Self::web();
        if units == crate::app::Units::Pixels && dpi.is_finite() && dpi > 0.0 {
            st.dpi = dpi.clamp(MIN_EXPORT_DPI, 2400.0);
        }
        st
    }
    pub fn office() -> Self {
        ExportState {
            format: 2,
            dpi: 150.0,
            ..Default::default()
        }
    }
}

/// The choices of SVG's Text list, in [`ExportState::svg_text`] order.
pub const SVG_TEXT_KEYS: [&str; 3] = [
    "dialog.svg_text_curves",
    "dialog.svg_text_text",
    "dialog.svg_text_fonts",
];

pub const EXPORT_FORMATS: [(&str, &str); 20] = [
    ("SVG", "svg"),
    ("PDF", "pdf"),
    ("PNG", "png"),
    ("JPEG", "jpg"),
    ("BMP", "bmp"),
    ("TIFF", "tif"),
    ("WebP", "webp"),
    ("GIF", "gif"),
    ("EPS", "eps"),
    ("AI", "ai"),
    ("DXF", "dxf"),
    ("HTML", "html"),
    ("EMF", "emf"),
    ("WMF", "wmf"),
    ("PLT", "plt"),
    ("PSD", "psd"),
    ("PostScript", "ps"),
    ("PRN", "prn"),
    ("JPEG XL", "jxl"),
    ("ICO", "ico"),
];

/// The kinds of AI file the export writes, as translation keys: the
/// PDF-compatible file (the default, as before) and the classic
/// PostScript-based file of version 8 that programs reading only older
/// `.ai` files need (#1728).
pub const AI_VERSIONS: [&str; 2] = ["export.ai_pdf", "export.ai_classic"];

/// The formats the Export list offers first, by index into
/// [`EXPORT_FORMATS`]: JPG, PDF, AI and PNG.
pub const EXPORT_COMMON: [usize; 4] = [3, 1, 9, 2];

/// The file name patterns of an export format.
pub fn export_patterns(ext: &str) -> &'static str {
    match ext {
        "jpg" => "*.jpg;*.jpeg",
        "tif" => "*.tif;*.tiff",
        "svg" => "*.svg",
        "pdf" => "*.pdf",
        "png" => "*.png",
        "bmp" => "*.bmp",
        "webp" => "*.webp",
        "jxl" => "*.jxl",
        "ico" => "*.ico",
        "gif" => "*.gif",
        "eps" => "*.eps",
        "ai" => "*.ai",
        "dxf" => "*.dxf",
        "html" => "*.html;*.htm",
        "emf" => "*.emf",
        "wmf" => "*.wmf",
        "plt" => "*.plt",
        "psd" => "*.psd",
        "ps" => "*.ps",
        "prn" => "*.prn",
        _ => "*.*",
    }
}

/// "JPG - JPEG Bitmaps (*.jpg;*.jpeg)": the Export list's line for the
/// format at `i`.
pub fn export_format_label(i: usize) -> String {
    let (_, ext) = EXPORT_FORMATS[i.min(EXPORT_FORMATS.len() - 1)];
    format!(
        "{} - {} ({})",
        ext.to_ascii_uppercase(),
        tr(&format!("export.fmt_{ext}")),
        export_patterns(ext)
    )
}

/// The Export list: the common formats, then every format by extension.
/// `None` marks the separator.
pub fn export_format_order() -> Vec<Option<usize>> {
    let mut all: Vec<usize> = (0..EXPORT_FORMATS.len()).collect();
    all.sort_by_key(|i| EXPORT_FORMATS[*i].1);
    let mut out: Vec<Option<usize>> = EXPORT_COMMON.iter().map(|i| Some(*i)).collect();
    out.push(None);
    out.extend(all.into_iter().map(Some));
    out
}

/// Formats whose files keep a title and keywords (tags).
pub fn export_keeps_properties(ext: &str) -> bool {
    matches!(ext, "pdf" | "ai")
}

/// What Print's layout fields ask for besides the settings (#1796).
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutPresetRequest {
    /// Keep the layout as a preset of this name (replacing one).
    Save(String),
    /// Forget the preset of this name.
    Delete(String),
    /// Write the layout to a file the user names.
    SaveFile,
    /// Read a layout from a file the user picks.
    OpenFile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintState {
    /// With Print separations: the plates (in `export::plates` order)
    /// unticked in Print Preview, which do not print (#846).
    pub plates_off: Vec<usize>,
    /// Separations leave out each sheet's plate that takes no ink.
    pub skip_empty_plates: bool,
    /// Separations to a file: each plate in a file of its own.
    pub plate_files: bool,
    /// Manual two-sided printing: the fronts first, then the backs once
    /// the stack is turned over (`export::print_duplex_side`).
    pub manual_duplex: bool,
    /// The backs from the last sheet (the stack comes out face up).
    pub duplex_reverse: bool,
    pub copies: u32,
    pub all_pages: bool,
    pub scale: f64,
    pub fit_to_page: bool,
    pub separations: bool,
    pub crop_marks: bool,
    /// The crop marks' length, gap from the page and width (mm), and
    /// whether they also go between the pages.
    pub crop_length: f64,
    pub crop_offset: f64,
    pub crop_width: f64,
    pub crop_between: bool,
    pub registration_marks: bool,
    pub bleed: bool,
    pub mirror: bool,
    /// Back side of double-sided sheets: columns right to left (#387).
    pub back_side: bool,
    /// Pages keep their size on a fixed sheet: never shrunk to make room
    /// for the marks (#388).
    pub keep_size: bool,
    /// Print range Selection: the selected objects keep their place on
    /// the drawing's page, printed on a page of its size, instead of the
    /// area they cover becoming the page (#3806).
    pub selection_on_page: bool,
    /// Where the page information sits, moved from its place (mm, x and
    /// y) by a drag in Print Preview (#388).
    pub info_offset: (f64, f64),
    /// The artwork moved on its page before printing (mm, x and y up),
    /// by a drag in Print Preview or its fields (#536).
    pub art_offset: (f64, f64),
    /// The paper's margins kept clear (mm: left, right, top, bottom), set
    /// in Print Preview by value or by dragging their lines (#580, #582).
    pub margins: [f64; 4],
    /// Every page stretched on the sheet about its middle (x, y; 1 for
    /// none) by Print Preview's Transform (#595).
    pub art_stretch: (f64, f64),
    /// Every page turned on the sheet about its middle, degrees
    /// counter-clockwise (0 for none), by Print Preview's Rotation.
    pub art_rotation: f64,
    /// A further turn of the page in each place of the sheet, by the
    /// place's number: Print Preview's Rotation for the page chosen on
    /// the sheet (#2587).
    pub cell_rotation: Vec<f64>,
    /// The pages moved between the places of the sheet in Print Preview
    /// (`imposition::Options::cell_order`).
    pub cell_order: Vec<usize>,
    /// The pages stretch to fill the sheet inside the margins (#591).
    pub stretch_fit: bool,
    /// The Custom sheet's size, mm (#591).
    pub custom_sheet: Size,
    /// The name typed to save the Custom size, and a size saved that the
    /// preferences take (#591).
    pub sheet_name_typed: String,
    pub sheet_to_save: Option<(String, Size)>,
    pub invert: bool,
    pub color_bars: bool,
    pub densitometer: bool,
    pub page_info: bool,
    /// Layout: 0 as in the document, 1 n-up, 2 booklet, 3 step and repeat.
    pub layout_kind: usize,
    pub cols: u32,
    pub rows: u32,
    /// The sheet: an index into [`SHEETS`] (0 fits the sheet to the pages).
    pub sheet: usize,
    pub landscape: bool,
    /// Space between pages side by side on the sheet, mm.
    pub gutter: f64,
    /// Space between the rows of pages on the sheet, mm (#1795).
    pub gutter_y: f64,
    /// The two gaps linked: typing one sets the other too (#2162).
    pub gaps_linked: bool,
    /// The order of several pages per sheet: 0 across, 1 down the
    /// columns of each sheet, 2 down each column through every sheet
    /// (#1658), 3 cut and stack ([`crate::imposition::PageOrder`]).
    pub page_order: usize,
    /// Several pages per sheet: the pages run again from the first until
    /// the sheet is full (#4806).
    pub repeat_sequence: bool,
    /// The layout preset chosen (#1796), empty for none.
    pub layout_preset: String,
    /// The name being typed for a preset to save, while "+" is open.
    pub layout_preset_typed: Option<String>,
    /// A preset whose deletion is being asked.
    pub layout_preset_delete: Option<String>,
    /// What the layout fields asked of the preferences or the files,
    /// done by [`take_saved_sheet`] (the fields only read the app).
    pub layout_preset_request: Option<LayoutPresetRequest>,
    /// Booklet binding: 0 saddle stitch, 1 perfect bound (#788).
    pub booklet_binding: usize,
    /// Sheets in each signature of a perfect-bound booklet.
    pub signature_sheets: u32,
    /// Booklet pages on each side of a sheet: 0 two, 1 four, 2 eight,
    /// 3 sixteen (#3380, #4279).
    pub booklet_up: usize,
    /// Creep compensation at the innermost leaf, mm (saddle stitch, or
    /// any folded signature).
    pub creep: f64,
    /// Space between the two pages of a booklet spread, mm (#947).
    pub booklet_gap: f64,
    /// The booklet bound at the top, a spread's pages one above the
    /// other (#4515).
    pub booklet_top: bool,
    /// The booklet read right to left (#5592).
    pub booklet_rtl: bool,
    /// What the preflight found when the dialog opened.
    pub preflight: Option<Vec<crate::preflight::Issue>>,
    /// The dialog's tab: 0 General, 1 Color, 2 Composite, 3 Layout,
    /// 4 Prepress, 5 PostScript, 6 Issues.
    pub tab: usize,
    /// 0 a printer (`printer`, else the system viewer, which prints),
    /// 1 a PDF file, 2 a PostScript file.
    pub destination: usize,
    /// The system printer the print goes to (a name from `printers`),
    /// `None` for the system PDF viewer.
    pub printer: Option<String>,
    /// The printers the system has, as the dialog opened.
    pub printers: Vec<crate::printers::Printer>,
    /// The printer list is still being read (#614).
    pub looking_for_printers: bool,
    /// A destination was chosen in the dialog: the list read later keeps
    /// it (#614).
    pub printer_picked: bool,
    /// 0 as the pages are, 1 portrait, 2 landscape (fixed sheets).
    pub orientation: usize,
    /// 0 the whole drawing, 1 the current page, 2 the pages in `pages`,
    /// 3 the selection.
    pub range: usize,
    /// Pages to print, e.g. "1-3, 5".
    pub pages: String,
    /// Of the whole drawing or the pages listed: 0 every page, 1 the odd
    /// pages only, 2 the even ones (#951).
    pub parity: usize,
    /// Copies of a file come out as whole sets (on) or page by page.
    pub collate: bool,
    /// Composite output in grays: every colour and picture as its grey
    /// (#1657).
    pub grayscale: bool,
    /// The sheets in reverse order, the last first (#1394, #1571).
    pub reverse_order: bool,
    /// Every sheet printed as one picture of `bitmap_dpi`.
    pub as_bitmap: bool,
    pub bitmap_dpi: f64,
    /// Spot inks printed as their CMYK mix.
    pub spot_to_cmyk: bool,
    /// Text in black, whatever its colour.
    pub text_black: bool,
    /// The pages' background colour prints; off, it shows on screen only
    /// (#1651).
    pub page_background: bool,
    /// Black fills and outlines overprint what lies below.
    pub overprint_black: bool,
    /// How far beyond the page objects print, mm (with Bleed on).
    pub bleed_limit: f64,
    /// The page information's text; empty = the drawing's name.
    pub info_text: String,
    pub page_numbers: bool,
    /// Booklets: an arrow and the fold's number at each fold of the
    /// sheet, outside the pages (#5052).
    pub fold_arrows: bool,
    /// The fold marks go on the pages, taking no room round them (#5245).
    pub fold_arrows_inside: bool,
    /// PostScript language level of a PostScript file (2 or 3).
    pub ps_level: u8,
    /// Printing on a PostScript printer (Windows) sends it PostScript,
    /// whose colours keep their CMYK values, instead of pictures of the
    /// sheets in RGB, which its driver turns back into other CMYK values
    /// (#4052).
    pub ps_to_printer: bool,
    /// Separations to a PostScript file set each plate's halftone screen:
    /// `screen_lpi` lines per inch at the plate's angle.
    pub screens: bool,
    pub screen_lpi: f64,
    /// Angles set by hand, by ink name; the others take
    /// `export::default_screen_angle`.
    pub screen_angles: Vec<(String, f64)>,
    /// Each sheet printed in tiles of the chosen paper, a poster: the
    /// sheet fits the pages and the paper is the Sheet field's size.
    pub tile: bool,
    /// How much each tile overlaps its neighbours, mm.
    pub tile_overlap: f64,
    /// Trim marks and each tile's name in the paper's margins.
    pub tile_marks: bool,
    /// The tiles drawn on the page in the drawing window, where each
    /// one's part of the poster falls (#4562).
    pub show_tiles: bool,
    /// The printer's colour profile (a file's path) the composite
    /// output is converted to, and the intent; `None` prints the colours
    /// as they are (#3374).
    pub output_profile: Option<String>,
    pub output_intent: tracedraw_core::icc::Intent,
    /// The RGB and CMYK profiles found here, read when the Color tab
    /// first shows.
    pub output_profiles: Option<Vec<crate::color_policy::FoundProfile>>,
}

/// The sheets the Print dialog offers: fitted to the pages, then paper
/// sizes (portrait, mm).
/// The sheet index of the Custom size (after the named ones, #591).
pub const CUSTOM_SHEET: usize = SHEETS.len();

pub const SHEETS: [(&str, Option<Size>); 10] = [
    ("print.sheet_fit", None),
    (
        "A5",
        Some(Size {
            width: 148.0,
            height: 210.0,
        }),
    ),
    (
        "A4",
        Some(Size {
            width: 210.0,
            height: 297.0,
        }),
    ),
    (
        "A3",
        Some(Size {
            width: 297.0,
            height: 420.0,
        }),
    ),
    (
        "SRA3",
        Some(Size {
            width: 320.0,
            height: 450.0,
        }),
    ),
    (
        "A2",
        Some(Size {
            width: 420.0,
            height: 594.0,
        }),
    ),
    (
        "Letter",
        Some(Size {
            width: 215.9,
            height: 279.4,
        }),
    ),
    (
        "Legal",
        Some(Size {
            width: 215.9,
            height: 355.6,
        }),
    ),
    (
        "Tabloid",
        Some(Size {
            width: 279.4,
            height: 431.8,
        }),
    ),
    // 16:9, 53.33 x 30 in, wide as it comes (#591).
    (
        "Smart Board 16:9",
        Some(Size {
            width: 1354.582,
            height: 762.0,
        }),
    ),
];

/// The name of the Print dialog's sheet `i` (the first one fits the
/// sheet to the pages).
pub fn sheet_name(i: usize) -> String {
    if i >= CUSTOM_SHEET {
        return tr("print.sheet_custom");
    }
    let (n, _) = SHEETS[i];
    if i == 0 {
        tr(n)
    } else {
        n.to_string()
    }
}

impl PrintState {
    /// The imposition chosen.
    pub fn layout(&self) -> crate::imposition::Layout {
        use crate::imposition::Layout;
        let max = crate::imposition::MAX_GRID;
        let (cols, rows) = (self.cols.clamp(1, max), self.rows.clamp(1, max));
        match self.layout_kind {
            1 => Layout::NUp { cols, rows },
            2 => Layout::Booklet,
            3 => Layout::Repeat { cols, rows },
            _ => Layout::AsIs,
        }
    }

    /// The booklet's binding, creep and gap.
    pub fn booklet(&self) -> crate::imposition::Booklet {
        use crate::imposition::{Binding, Booklet};
        Booklet {
            binding: if self.booklet_binding == 1 {
                Binding::PerfectBound
            } else {
                Binding::SaddleStitch
            },
            signature_sheets: self.signature_sheets,
            creep: self.creep,
            gap: self.booklet_gap,
            up: match self.booklet_up {
                1 => 4,
                2 => 8,
                3 => 16,
                4 => 32,
                5 => 64,
                _ => 2,
            },
            top_bound: self.booklet_top,
            right_to_left: self.booklet_rtl,
        }
    }

    /// The sheet for pages like `page`: portrait or landscape as the
    /// General tab's Orientation says, or as the Layout tab's Landscape box
    /// when it matches the layout.
    pub fn sheet_size_for(&self, page: Size) -> Option<Size> {
        let s = if self.sheet >= CUSTOM_SHEET {
            let c = self.custom_sheet;
            (c.width.is_finite() && c.height.is_finite() && c.width >= 1.0 && c.height >= 1.0)
                .then_some(c)?
        } else {
            SHEETS.get(self.sheet).and_then(|(_, s)| *s)?
        };
        let _ = page;
        let landscape = match self.orientation {
            1 => false,
            2 => true,
            _ => self.landscape,
        };
        Some(if landscape {
            Size::new(s.height, s.width)
        } else {
            s
        })
    }

    /// The paper chosen in the printer's own settings (Properties) as the
    /// sheet, when that printer is the one printed to: the Custom sheet of
    /// its size, turned as chosen there (#5812).
    pub fn take_printer_paper(&mut self, paper: &crate::printers::ChosenPaper) {
        let ours = self.destination == 0 && self.printer.as_deref() == Some(paper.printer.as_str());
        let (w, h) = (paper.size.width, paper.size.height);
        if !ours || !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) {
            return;
        }
        self.sheet = CUSTOM_SHEET;
        self.custom_sheet = Size::new(w.min(h), w.max(h));
        match paper.landscape {
            Some(true) => self.orientation = 2,
            Some(false) => self.orientation = 1,
            None => {}
        }
    }

    /// The tiles' paper with Tile on: the Sheet field's size, or A4 when
    /// the sheet fits the pages; and the margins and overlap.
    pub fn tiling(&self) -> crate::imposition::Tiling {
        let paper = self
            .sheet_size_for(Size::new(210.0, 297.0))
            .unwrap_or_else(|| {
                let a4 = Size::new(210.0, 297.0);
                let landscape = match self.orientation {
                    1 => false,
                    2 => true,
                    _ => self.landscape,
                };
                if landscape {
                    Size::new(a4.height, a4.width)
                } else {
                    a4
                }
            });
        crate::imposition::Tiling {
            paper,
            margins: self.margins,
            overlap: if self.tile_overlap.is_finite() {
                self.tile_overlap.clamp(0.0, 100.0)
            } else {
                0.0
            },
            marks: self.tile_marks,
        }
    }

    /// The indexes of the pages to print among `count` pages, the current
    /// one being `current`.
    pub fn page_indexes(&self, count: usize, current: usize) -> Vec<usize> {
        let picked = self.range_indexes(count, current);
        // Odd or even pages of the drawing or of the list; the current
        // page and the selection stay as they are, and a choice that
        // leaves no page is let go rather than printing nothing (#951).
        if self.parity == 0 || matches!(self.range, 1 | 3) || self.range == 0 && !self.all_pages {
            return picked;
        }
        let odd = self.parity == 1;
        let kept: Vec<usize> = picked
            .iter()
            .copied()
            .filter(|i| (i % 2 == 0) == odd)
            .collect();
        if kept.is_empty() {
            picked
        } else {
            kept
        }
    }

    /// The pages of the range, before the odd or even choice.
    fn range_indexes(&self, count: usize, current: usize) -> Vec<usize> {
        match self.range {
            1 | 3 => vec![current.min(count.saturating_sub(1))],
            2 => {
                let picked = parse_page_list(&self.pages, count);
                if picked.is_empty() {
                    (0..count).collect()
                } else {
                    picked
                }
            }
            _ if !self.all_pages => vec![current.min(count.saturating_sub(1))],
            _ => (0..count).collect(),
        }
    }
}

/// Page numbers from a list like "1-3, 5, 8-" (1-based, ranges with a
/// dash, an open end running to the last page), as 0-based indexes below
/// `count`, in order, each once.
pub fn parse_page_list(text: &str, count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.split([',', ';', ' ']).filter(|p| !p.trim().is_empty()) {
        let part = part.trim();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (
                a.trim().parse::<usize>().unwrap_or(1),
                b.trim().parse::<usize>().unwrap_or(count),
            ),
            None => match part.parse::<usize>() {
                Ok(n) => (n, n),
                Err(_) => continue,
            },
        };
        for n in a.max(1)..=b.min(count) {
            if !out.contains(&(n - 1)) {
                out.push(n - 1);
            }
        }
    }
    out
}

impl Default for PrintState {
    fn default() -> Self {
        PrintState {
            plates_off: Vec::new(),
            skip_empty_plates: false,
            plate_files: false,
            manual_duplex: false,
            duplex_reverse: false,
            copies: 1,
            all_pages: true,
            scale: 100.0,
            fit_to_page: false,
            separations: false,
            crop_marks: false,
            registration_marks: false,
            bleed: false,
            mirror: false,
            back_side: false,
            keep_size: false,
            selection_on_page: false,
            info_offset: (0.0, 0.0),
            art_offset: (0.0, 0.0),
            margins: [0.0; 4],
            art_stretch: (1.0, 1.0),
            art_rotation: 0.0,
            cell_rotation: Vec::new(),
            cell_order: Vec::new(),
            stretch_fit: false,
            custom_sheet: Size::new(210.0, 297.0),
            sheet_name_typed: String::new(),
            sheet_to_save: None,
            invert: false,
            color_bars: false,
            densitometer: false,
            page_info: false,
            layout_kind: 0,
            cols: 2,
            rows: 2,
            sheet: 0,
            landscape: false,
            gutter: 5.0,
            gutter_y: 5.0,
            gaps_linked: false,
            page_order: 0,
            repeat_sequence: false,
            layout_preset: String::new(),
            layout_preset_typed: None,
            layout_preset_delete: None,
            layout_preset_request: None,
            booklet_binding: 0,
            signature_sheets: 4,
            booklet_up: 0,
            creep: 0.0,
            booklet_gap: 0.0,
            booklet_top: false,
            booklet_rtl: false,
            preflight: None,
            tab: 0,
            destination: 0,
            printer: None,
            printers: Vec::new(),
            looking_for_printers: false,
            printer_picked: false,
            orientation: 0,
            range: 0,
            pages: String::new(),
            parity: 0,
            collate: true,
            grayscale: false,
            reverse_order: false,
            as_bitmap: false,
            bitmap_dpi: 300.0,
            spot_to_cmyk: false,
            text_black: false,
            page_background: true,
            overprint_black: false,
            bleed_limit: 4.0,
            info_text: String::new(),
            page_numbers: false,
            fold_arrows: false,
            fold_arrows_inside: false,
            ps_level: 2,
            ps_to_printer: false,
            screens: false,
            screen_lpi: 150.0,
            screen_angles: Vec::new(),
            tile: false,
            tile_overlap: 10.0,
            tile_marks: true,
            show_tiles: false,
            output_profile: None,
            output_intent: tracedraw_core::icc::Intent::Perceptual,
            output_profiles: None,
            crop_length: crate::imposition::CropStyle::default().length,
            crop_offset: crate::imposition::CropStyle::default().offset,
            crop_width: crate::imposition::CropStyle::default().width,
            crop_between: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrintMergeState {
    pub csv: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub path: Option<std::path::PathBuf>,
    /// What each field holds, by field; missing ones are text.
    pub kinds: Vec<crate::print_merge::FieldKind>,
    /// The record the navigation is on (0-based).
    pub current: usize,
    /// View Single Record: one record as a form instead of the grid.
    pub single: bool,
    /// Configure Columns: names, kinds and counter settings shown.
    pub configure: bool,
    /// The Add Column form while it is open: name and kind (0 text,
    /// 1 number, 2 picture, 3 QR code).
    pub adding: Option<(String, usize)>,
    /// The Add Column form's counter settings for a number field: start,
    /// step (0 when "continually increment" is off), digits, and the end
    /// value when one is set (#791).
    pub adding_number: NumberForm,
    /// The Add Column form's settings for a random number field.
    pub adding_random: RandomForm,
    /// The Go to Record field.
    pub go_to: String,
    /// The folder picture cells are looked for in first (the Print Merge
    /// docker's Pictures folder, #460).
    pub pictures: Option<std::path::PathBuf>,
    /// The block of cells selected in the grid (#501).
    pub cells: Option<crate::print_merge::CellRange>,
    /// A drag selecting in the grid: what it selects and where it began.
    pub grid_drag: Option<(crate::print_merge::GridDrag, (usize, usize))>,
}

/// The settings of a random number field being added (see
/// [`PrintMergeState::adding_random`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RandomForm {
    pub min: i64,
    pub max: i64,
    pub digits: u32,
    pub prefix: String,
    pub unique: bool,
    /// Records to make when there are fewer (0: none), so random numbers
    /// merge without a data file.
    pub records: usize,
}

impl Default for RandomForm {
    fn default() -> Self {
        RandomForm {
            min: 1,
            max: 1000,
            digits: 1,
            prefix: String::new(),
            unique: true,
            records: 0,
        }
    }
}

/// The counter of a number field being added (see
/// [`PrintMergeState::adding_number`]).
#[derive(Debug, Clone, PartialEq)]
pub struct NumberForm {
    pub start: i64,
    pub increment: bool,
    pub step: i64,
    pub digits: u32,
    pub use_end: bool,
    pub end: i64,
    /// How the counter is written: numbers, letters or custom text around
    /// the number (#930).
    pub format: crate::print_merge::NumberFormat,
}

impl Default for NumberForm {
    fn default() -> Self {
        NumberForm {
            start: 1,
            increment: true,
            step: 1,
            digits: 1,
            use_end: false,
            end: 1,
            format: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FindReplaceState {
    pub find: String,
    pub replace: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub kind: usize,
    pub results: Vec<tracedraw_core::ShapeId>,
    pub cursor: usize,
    /// Find by properties (kind 2).
    pub props: PropertyFind,
}

/// Find and Replace by properties: what to look for, where, and what to
/// put in its place. Each criterion is used only while ticked.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyFind {
    /// Every page and the master layers instead of the current page.
    pub whole_drawing: bool,
    pub use_type: bool,
    /// Index into `ObjectType::ALL`.
    pub object_type: usize,
    pub use_fill: bool,
    pub fill_none: bool,
    pub fill: tracedraw_core::Color,
    pub use_outline: bool,
    pub outline_none: bool,
    pub outline: tracedraw_core::Color,
    pub use_width: bool,
    /// Millimetres.
    pub width: f64,
    pub use_font: bool,
    pub font: String,
    pub set_fill: bool,
    pub new_fill: tracedraw_core::Color,
    pub set_outline: bool,
    pub new_outline: tracedraw_core::Color,
    pub set_width: bool,
    /// Millimetres.
    pub new_width: f64,
    pub set_font: bool,
    pub new_font: String,
    /// The replaced text takes a new size too (#5597).
    pub set_size: bool,
    /// Points.
    pub new_size: f64,
    /// The characters the new font goes to: all, numbers or letters
    /// (#2585).
    pub font_chars: tracedraw_core::find::CharClass,
    /// Write the digits of every script as 0 to 9 (#2585).
    pub western_digits: bool,
    /// The objects found last, page by page.
    pub hits: Vec<tracedraw_core::find::Hit>,
}

impl Default for PropertyFind {
    fn default() -> Self {
        let black = tracedraw_core::Color::cmyk_pct(0.0, 0.0, 0.0, 100.0);
        PropertyFind {
            whole_drawing: false,
            use_type: false,
            object_type: 0,
            use_fill: true,
            fill_none: false,
            fill: black,
            use_outline: false,
            outline_none: false,
            outline: black,
            use_width: false,
            width: 0.2,
            use_font: false,
            font: String::new(),
            set_fill: false,
            new_fill: black,
            set_outline: false,
            new_outline: black,
            set_width: false,
            new_width: 0.2,
            set_font: false,
            new_font: String::new(),
            set_size: false,
            new_size: 12.0,
            font_chars: Default::default(),
            western_digits: false,
            hits: Vec::new(),
        }
    }
}

/// Paste Special: the system clipboard is read once when the dialog opens.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PasteSpecialState {
    pub loaded: bool,
    pub has_text: bool,
    pub is_svg: bool,
    pub has_image: bool,
    /// 0 objects, 1 svg, 2 text, 3 bitmap.
    pub choice: u8,
}

pub use crate::ui::barcode_wizard::BarcodeState;

pub use crate::ui::trace_dialog::TraceState;

/// What the message after opening a drawing says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OpenNotes {
    /// The drawing's file name.
    pub name: String,
    /// Objects left out because they could not be read (0: none, or the
    /// warning is off).
    pub unread: usize,
    /// Fonts the drawing uses that are not installed (empty: none, or the
    /// warning is off).
    pub fonts: Vec<String>,
    /// Pictures read smaller than the file holds them, each "from to" in
    /// pixels (#1835); told whatever the warnings say.
    pub shrunk: Vec<String>,
    /// What the file's format could not give (a desktop publishing
    /// file's layout, #2822); told whatever the warnings say.
    pub limits: Option<String>,
    pub dont_show: bool,
}

/// The sizes of pictures shrunk on reading, as the message gives them:
/// "11160 x 14794 to 5580 x 7397".
pub fn shrunk_sizes(pictures: &[tracedraw_io::pdf_import::ShrunkPicture]) -> Vec<String> {
    pictures
        .iter()
        .map(|p| {
            trf(
                "notes.shrunk_size",
                &[
                    ("w", &p.width.to_string()),
                    ("h", &p.height.to_string()),
                    ("nw", &p.new_width.to_string()),
                    ("nh", &p.new_height.to_string()),
                ],
            )
        })
        .collect()
}

impl OpenNotes {
    /// The message: one paragraph per part.
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.unread > 0 {
            parts.push(trf(
                "notes.unread_objects",
                &[("n", &self.unread.to_string()), ("name", &self.name)],
            ));
        }
        if !self.fonts.is_empty() {
            parts.push(trf(
                "notes.missing_fonts",
                &[
                    ("name", &self.name),
                    ("fonts", &crate::ops2::with_stand_ins(&self.fonts)),
                ],
            ));
        }
        if !self.shrunk.is_empty() {
            let mut sizes: Vec<String> = self.shrunk.iter().take(5).cloned().collect();
            if self.shrunk.len() > 5 {
                sizes.push("...".into());
            }
            parts.push(trf(
                "notes.shrunk_pictures",
                &[
                    ("n", &self.shrunk.len().to_string()),
                    ("name", &self.name),
                    ("sizes", &sizes.join("; ")),
                ],
            ));
        }
        if let Some(l) = &self.limits {
            parts.push(l.clone());
        }
        parts.join("\n\n")
    }
}

/// Text > Encode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EncodeState {
    pub from: crate::encode::Encoding,
    pub to: crate::encode::Encoding,
}

pub use crate::ui::font_manager::FontManagerState;

pub use crate::ui::palette_editor::PaletteEditorState;

/// The answer to File > Revert's question (#5442): yes reads the saved
/// drawing again, dropping the changes; no keeps them. The question goes
/// either way.
pub fn answer_revert(app: &mut App, yes: bool) {
    app.dialog = Dialog::None;
    if yes {
        app.revert();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    None,
    /// The window of a trace running off the interface thread
    /// (`ui/trace_progress.rs`); the trace itself is `App::trace_job`.
    Tracing,
    /// Text > Curves to Text reading the curve (`curves_to_text.rs`);
    /// the reading itself is `App::curves_job`.
    CurvesToText,
    /// How Text > Curves to Text went: done, or why not.
    CurvesToTextResult {
        ok: bool,
        message: String,
    },
    /// Edit Line Style: custom dash patterns.
    LineStyle(crate::ui::line_style::State),
    /// File > New From Template.
    NewFromTemplate(Box<crate::ui::template_dialog::TemplateState>),
    /// Image > Mode > Black and White, Duotone and Paletted.
    BitmapBw(crate::bitmap_modes::BwSettings),
    BitmapDuotone(crate::ui::bitmap_dialogs::DuotoneState),
    BitmapPaletted(crate::bitmap_modes::PalettedSettings),
    /// Image > Remove Background (on this computer, no AI service).
    RemoveBackground(crate::ui::bitmap_dialogs::BgRemoveState),
    /// The Shape tool's Align Nodes: on a common horizontal and/or
    /// vertical.
    NodeAlign {
        horizontal: bool,
        vertical: bool,
    },
    RenamePage {
        name: String,
    },
    GoToPage {
        page: usize,
    },
    /// Page > Page Spacing > Custom: the space between the pages of the
    /// Multipage View, in the document's units.
    PageSpacing {
        value: f64,
    },
    /// Layout > Gather Pages on Page 1 (#2098): the gap between the
    /// pages' objects in the drawing's units, whether the first page
    /// grows to hold them and whether the other pages go.
    GatherPages {
        gap: f64,
        resize: bool,
        delete: bool,
    },
    /// Object > Align and Distribute > Arrange in Grid (#3489): how many
    /// objects go in a row and the gaps between the cells, in the
    /// drawing's units.
    ArrangeGrid {
        columns: usize,
        gap_x: f64,
        gap_y: f64,
        /// Fill the cells as text reads where the objects are now,
        /// instead of in the order they were selected.
        by_position: bool,
        /// Columns and rows each as large as their largest object.
        compact: bool,
        /// Where an object sits in its cell (0, 1, 2: left, centre,
        /// right; top, middle, bottom).
        align_x: u8,
        align_y: u8,
    },
    /// Object > Align and Distribute > Fill With Copies (#3834): the gaps
    /// between the copies, in the drawing's units.
    FillWithCopies {
        gap_x: f64,
        gap_y: f64,
        /// Honeycomb rows (#4962).
        stagger: bool,
        /// Room kept clear along the larger object's edge.
        margin: f64,
    },
    /// Text > Text Height (#4094): the height of the text's capitals, in
    /// the drawing's units.
    TextHeight { height: f64 },
    /// Text > Number in Sequence (D#4344).
    NumberTexts(crate::number_texts::NumberTexts),
    /// Object > Outline Offset (#2622): the distance, in the drawing's
    /// units, and whether the new outline goes outside or inside.
    /// Bitmaps > Scale to Known Size (#4215).
    ScaleKnown(crate::scale_known::ScaleKnown),
    /// Object > Insert > Shapes from Spreadsheet (#4270).
    TableShapes(Box<crate::table_shapes::TableShapes>),
    OutlineOffset {
        distance: f64,
        outside: bool,
        /// How the new outline turns its corners.
        join: tracedraw_core::shaping::Join,
        /// How many outlines, each `distance` beyond the one before.
        steps: u32,
    },
    /// View > Pages in Multipage View (#1440): every page, or the pages
    /// of `range` ("1-3, 7").
    MultipagePages {
        all: bool,
        range: String,
    },
    InsertPage {
        count: u32,
        after: bool,
    },
    /// Page > Delete Page: the page (1 = the first) and, with `through`,
    /// the last one of a range to delete with it (#500).
    DeletePage {
        from: usize,
        to: usize,
        through: bool,
    },
    /// Page > Duplicate Page and the page tab menu: where the copy goes
    /// and whether the layers keep their objects.
    DuplicatePage {
        before: bool,
        contents: bool,
    },
    PageSize {
        width: f64,
        height: f64,
        all_pages: bool,
    },
    /// Object > Transformations > Object Size: the selection's width and
    /// height typed in a small box, the lock keeping them in proportion
    /// (#3799).
    ObjectSize {
        width: f64,
        height: f64,
        locked: bool,
        /// The box just opened: the Width box takes the keyboard, its
        /// number selected to be typed over, so a shortcut, the numbers
        /// and Enter resize without the mouse (#3890).
        fresh: bool,
    },
    Options,
    PageNumberSettings,
    RenameLayer {
        layer: tracedraw_core::LayerId,
        name: String,
    },
    /// A layer's Properties from its menu in the Objects docker (#1477).
    LayerProperties(crate::ui::objects_docker::LayerProps),
    NewRangeLayer(crate::ui::objects_docker::NewRangeLayer),
    RenameObject {
        shape: tracedraw_core::ShapeId,
        name: String,
    },
    /// Layout > Nudge Distance (#4659): a field focused at once, so a
    /// shortcut, a number and Enter set the distance the arrow keys move
    /// the selection by. `text` is in the drawing's units.
    NudgeDistance {
        text: String,
        focused: bool,
    },
    /// A symbol just made from the selection asks for its name (#4643).
    NameSymbol {
        index: usize,
        name: String,
    },
    /// A guideline's Rename from its menu in the Objects docker (#3574):
    /// its index among the guidelines being edited.
    RenameGuide {
        index: usize,
        name: String,
    },
    /// How a PDF's text is read in (#386).
    PdfText(crate::ui::pdf_import_dialog::PdfTextState),
    /// Which pages of a PDF of several pages File > Import brings in,
    /// and where.
    PdfPages(crate::ui::pdf_pages::PdfPagesState),
    /// The Edit Fill dialog (F11, #361).
    EditFill(Box<crate::ui::edit_fill::EditFillState>),
    /// The Outline Pen dialog (F12, #357).
    OutlinePen(Box<crate::ui::outline_pen::OutlinePenState>),
    /// The Arrowhead editor: one end's head, size, offset, mirror and
    /// rotation (#1210).
    ArrowheadEditor(Box<crate::ui::arrowhead_editor::ArrowheadEditorState>),
    /// Text > Edit Text: the text of a text object in a box of its own
    /// (#355).
    EditText {
        shape: tracedraw_core::ShapeId,
        text: String,
        /// The characters with their formatting, kept in step with
        /// `text` and shown as they look (#2366).
        spans: Vec<tracedraw_core::TextSpan>,
        /// The object's own solid fill: the colour of characters that
        /// have none of their own.
        ink: Option<tracedraw_core::Color>,
        /// The text's alignment, set in the box and kept on OK (#3270).
        align: tracedraw_core::TextAlign,
    },
    DocumentProperties(Box<crate::ui::doc_properties::DocPropsState>),
    /// Save on a drawing opened from a `.cdr` version TraceDraw does not
    /// save in: choose another version first.
    OldCdrVersion {
        version: u16,
    },
    ConfirmClose,
    /// The actual encoded bytes await approval before any file is touched.
    ConfirmCdrTextLoss {
        path: std::path::PathBuf,
        version: u16,
        bytes: Vec<u8>,
        meshes: Option<usize>,
        options: Option<Box<crate::ui::save_as::SaveAsState>>,
        overwrite: bool,
        text_loss: bool,
        state: (u64, u64),
    },
    /// The original CDR contains details this drawing could not keep.
    ConfirmCdrOverwrite {
        path: std::path::PathBuf,
    },
    /// A drawing could not be read, including from the Welcome Screen.
    OpenDrawingError(String),
    /// A `.cdr` file refused as damaged (#4332): said plainly, with an
    /// offer to open it anyway, reading what can be read.
    DamagedFile {
        path: std::path::PathBuf,
        reason: String,
    },
    /// A font or size picked with no text selected: make it the default
    /// of new text? (as the reference program asks)
    /// Edit > Copy Properties From (Ctrl+Shift+A): what to copy.
    CopyProperties(crate::ops2::CopyProperties),
    TextDefaults {
        font: Option<String>,
        style: Option<(bool, bool)>,
        size: Option<f64>,
    },
    /// Reset every preference to the defaults? (F8 while TraceDraw
    /// starts, Options > Global.)
    ConfirmResetSettings,
    /// File > Revert asks first: it drops every change since the drawing
    /// was saved, and Undo cannot bring them back (#5442).
    ConfirmRevert,
    /// TraceDraw stopped responding (this run, or the last one, which was
    /// ended) or the last run ended with an error: send the report?
    /// (hang_watch.rs)
    #[cfg(not(target_arch = "wasm32"))]
    ProblemReport(crate::hang_watch::Offer),
    /// At start-up: drawings a session that ended without closing left in
    /// the auto-backup folder (see `recovery.rs`).
    Recover(Vec<crate::recovery::Found>),
    /// Help > Updates: where the check stands, and a newer release.
    Updates,
    /// First start: check for updates once a day, or never?
    UpdatePolicy,
    /// After a drawing opens: objects that could not be read, fonts that
    /// are not installed (Options > Global > Warnings).
    OpenNotes(OpenNotes),
    /// Frames slow on the CPU with hardware acceleration off and a
    /// graphics card idle: turn it on? (`ui::gpu_hint`, Options > Global
    /// > Warnings.)
    HardwareAccelerationHint {
        card: String,
        dont_show: bool,
    },
    /// Help > Benchmark: a score of this computer (`ui::benchmark`).
    Benchmark,
    /// Tools > Sizes and Areas: the selected objects' and the pages'
    /// sizes and areas (`ui::sizes`, #2098).
    SizesAreas(crate::ui::sizes::SizesTab),
    /// The image editing mode's Finish puts the layers together for good:
    /// go on? (Options > Global > Warnings, #4112.)
    ConfirmPixelFlatten {
        dont_ask: bool,
    },
    /// Take an item off the Shelf? (Options > Global > Warnings.)
    ConfirmShelfRemove {
        uid: u64,
        name: String,
        dont_ask: bool,
    },
    Export(ExportState),
    Print(PrintState),
    PrintMerge(PrintMergeState),
    /// Object > Create > Pattern Fill: a vector or a bitmap pattern.
    CreatePattern {
        vector: bool,
    },
    /// Table > Insert > Rows / Columns, Split into Rows / Columns: how many.
    TableCount(crate::ui::table_bar::TableCountState),
    /// Table > Convert Text to Table: the column separator (#1276).
    TextToTable(crate::table::TextToTable),
    CreateTable {
        rows: u32,
        cols: u32,
        /// The table's size in millimetres.
        width: f64,
        height: f64,
    },
    /// Object > Symbol > Stretch Zones.
    StretchZones(crate::ui::stretch_zones_dialog::StretchZonesState),
    PasteSpecial(PasteSpecialState),
    /// Bitmaps > Picture Captions (#2180).
    PictureCaptions(crate::captions::Captions),
    /// Image > Turn Object in 3D with AI (`ai_photo.rs`).
    AiTurn(crate::ai_photo::TurnState),
    /// Image > Sketch to Curves with AI.
    AiSketch(crate::ai_photo::SketchState),
    /// Image > Remove Object with AI.
    AiRemove(crate::ai_photo::RemoveState),
    /// Photo editor > Edit Selection with AI (`ai_photo.rs`, #4171).
    AiEditArea(crate::ai_photo::EditAreaState),
    Barcode(BarcodeState),
    /// Object > Insert > Formula (#2183).
    Formula(crate::ui::formula_dialog::FormulaState),
    /// Object > Transformations > Transform Each.
    TransformEach(crate::ui::transform_each::TransformEach),
    /// Object > Insert > Light Flare.
    Flare(crate::ui::flare::Flare),
    /// Object > Insert > Calendar (#4662).
    Calendar(Box<crate::ui::calendar::Calendar>),
    /// Object > Insert > Impact Lines (#4850).
    Impact(crate::ui::impact::Impact),
    /// File > Import as Contact Sheet (#4977).
    ContactSheet(crate::ui::contact_sheet::ContactSheet),
    /// Object > Clip Frame > Photo Collage (#4903).
    Collage(crate::ui::collage::Collage),
    /// Object > Insert > Serial Numbers.
    Serials(Box<crate::ui::serials::Serials>),
    /// Object > Insert > Chart from Data.
    Chart(crate::ui::chart_dialog::ChartState),
    QrMerge(Box<crate::ui::qr_merge::State>),
    /// Effects > Bend with Pins.
    Pins(crate::ui::pins_dialog::PinsState),
    ConvertToBitmap(crate::bitmap_modes::ConvertOptions),
    StraightenImage(crate::ui::straighten_dialog::StraightenState),
    Resample(crate::resample::ResampleState),
    InflateBitmap(InflateState),
    Trace(TraceState),
    /// A bitmap effect's settings (Effects menu, FX section).
    Effect(crate::ui::effect_dialog::EffectState),
    TextTabs,
    TextColumns,
    TextBullets,
    TextDropCap,
    TextStatistics,
    /// Text > Change Case: the case picked, applied on OK.
    ChangeCase(crate::ops2::CaseMode),
    WritingTools(crate::ui::writing_tools::WritingToolsState),
    CustomHyphens(crate::ui::writing_tools::CustomHyphensState),
    Encode(EncodeState),
    /// Tools > Plugins > Plugin Manager (#1802).
    Plugins,
    BorderGrommet(crate::border_grommet::BorderGrommetState),
    ColorManagement(Box<crate::ui::color_management::ColorManagementState>),
    /// Tools > Convert Colors (#972).
    ConvertColors(crate::ui::convert_colors::ConvertColorsState),
    /// Tools > Recolor.
    Recolor(crate::ui::recolor::RecolorState),
    /// Tools > Replace Color (#2858).
    ReplaceColor(crate::ui::replace_color::ReplaceColorState),
    FontManager(FontManagerState),
    /// Launch > TraceCut, Tools > TraceCut.
    TraceCut(Box<crate::tracecut::TraceCutState>),
    PaletteEditor(PaletteEditorState),
    /// A picture dropped on a palette bar: how many of its colours go
    /// to that palette (#2137).
    PictureColors(Box<crate::ui::picture_colors::PictureColorsState>),
    /// Reset Palette of the document palette: keep only the colours the
    /// drawing uses?
    ConfirmResetPalette,
    NewDocument(crate::new_document::NewDocState),
    /// The image editing mode's New Bitmap, Export Image and Batch boxes.
    PixelFiles(Box<crate::ui::pixel_lotc::FilesDialog>),
    About,
    /// File > GitHub.
    GithubOpen(crate::github::GithubForm),
    GithubSave(crate::github::GithubForm),
    GithubHistory,
    /// The browser version, each time the page opens: the same program
    /// compiled for the browser, what is slower there, the desktop app.
    WebNotice,
    /// The browser version, at any macro command: macros run in the
    /// desktop app only, with a button to its downloads.
    MacrosDesktopOnly,
    /// The browser version: the browser did not keep the shelf, the
    /// settings or an auto-backup (#1414).
    StorageRefused(crate::storage_full::Refusal),
    TimeTracker(crate::ui::time_tracker::TrackerDialog),
    Preflight(crate::ui::preflight_dialog::PreflightState),
    PublishPdf(Box<crate::ui::publish_pdf::PublishState>),
    PdfPassword(crate::ui::pdf_password::PdfPasswordState),
    ChangeDefaults(crate::ui::defaults_dialog::State),
    /// File > Save As: folder, name, type, `.cdr` version, properties.
    SaveAs(crate::ui::save_as::SaveAsState),
    /// File > Package: the drawing, its pictures and fonts in a folder.
    Package(crate::ui::package_dialog::PackageState),
    /// After opening a drawing with fonts that are not installed: the
    /// font drawing each, to choose (#936).
    MissingFonts(crate::ui::missing_fonts::MissingFontsState),
}

/// What a button of a browser-version message about the desktop app does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DesktopChoice {
    Close,
    /// The release downloads on GitHub.
    Downloads,
    /// TraceDraw in the Microsoft Store, offered on Windows only.
    Store,
}

/// The buttons of a browser-version message about the desktop app, with
/// their labels: OK, the downloads and, when the browser runs on Windows,
/// the Microsoft Store.
fn desktop_choices(windows: bool) -> Vec<(String, DesktopChoice)> {
    let mut choices = vec![
        (tr("dialog.ok"), DesktopChoice::Close),
        (tr("web.notice_download"), DesktopChoice::Downloads),
    ];
    if windows {
        choices.push((tr("web.notice_store"), DesktopChoice::Store));
    }
    choices
}

/// Whether the browser version runs on Windows; never in the desktop app.
fn browser_on_windows() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::on_windows()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

/// The text of a browser-version message about the desktop app: on
/// Windows a last paragraph says the Microsoft Store version may trail
/// the latest download while the Store certifies each version.
fn desktop_message_text(text: &str, windows: bool) -> String {
    if windows {
        format!("{text}\n\n{}", tr("web.notice_store_note"))
    } else {
        text.to_string()
    }
}

/// A browser-version message about the desktop app: OK closes it, the
/// other buttons open the downloads or, on Windows, the Microsoft Store.
/// Its close button and Esc only close it.
fn desktop_app_message(app: &mut App, ctx: &egui::Context, text: &str, close: &mut bool) {
    let windows = browser_on_windows();
    let choices = desktop_choices(windows);
    let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
    let Some(i) = crate::ui::chrome::message_box_closing_with(
        ctx,
        crate::ui::chrome::MessageIcon::Info,
        &desktop_message_text(text, windows),
        &labels,
        0,
    ) else {
        return;
    };
    match choices.get(i).map(|(_, c)| *c) {
        Some(DesktopChoice::Downloads) => app.open_url(crate::updates::RELEASES_PAGE),
        Some(DesktopChoice::Store) => app.open_url(crate::updates::MICROSOFT_STORE_PAGE),
        Some(DesktopChoice::Close) | None => {}
    }
    *close = true;
}

/// The size of the bitmap Convert to Bitmap makes (#5989): whole KB under
/// a megabyte, then MB with two decimals (1 MB is 1024 KB, as the KB are
/// counted).
fn uncompressed_size_text(bytes: u64) -> String {
    let kb = bytes.div_ceil(1024);
    if kb < 1024 {
        format!("{kb} KB")
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Convert to Bitmap: Resolution (a list and a value), Color mode,
/// Dithered (256 colours or fewer), Always overprint black,
/// Anti-aliasing, Transparent background and the uncompressed size.
fn convert_fields(app: &App, ui: &mut Ui, o: &mut crate::bitmap_modes::ConvertOptions) {
    use crate::bitmap_modes::ConvertMode;
    egui::Grid::new("convert_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("dialog.resolution"));
            ui.horizontal(|ui| {
                let tip = crate::ui::tips::pair("dialog.resolution", "dialog.convert_dpi_desc");
                crate::ui::keynav::ComboBox::from_id_salt("convert_dpi")
                    .selected_text(format!("{:.0}", o.dpi))
                    .width(70.0)
                    .show_ui(ui, |ui| {
                        for d in [72.0, 96.0, 150.0, 200.0, 300.0, 400.0, 600.0] {
                            ui.selectable_value(&mut o.dpi, d, format!("{d:.0}"));
                        }
                    })
                    .response
                    .rich_tip(&tip);
                ui.add(
                    crate::ui::field::NumField::new(&mut o.dpi)
                        .range(36.0..=2400.0)
                        .suffix(" dpi"),
                )
                .rich_tip(&tip);
            });
            ui.end_row();
            ui.label(tr("dialog.color_mode"));
            crate::ui::keynav::ComboBox::from_id_salt("convert_mode")
                .selected_text(tr(o.mode.key()))
                .width(190.0)
                .show_ui(ui, |ui| {
                    for m in ConvertMode::ALL {
                        ui.selectable_value(&mut o.mode, m, tr(m.key()));
                    }
                })
                .response
                .rich_tip(crate::ui::tips::pair(
                    "dialog.color_mode",
                    "dialog.convert_mode_desc",
                ));
            ui.end_row();
        });
    ui.add_space(4.0);
    let tip = crate::ui::tips::pair("dialog.dithered", "dialog.convert_dithered_desc");
    ui.add_enabled(
        o.mode.can_dither(),
        egui::Checkbox::new(&mut o.dithered, tr("dialog.dithered")),
    )
    .rich_tip(&tip)
    .rich_disabled_tip(&tip);
    ui.checkbox(&mut o.overprint_black, tr("dialog.overprint_black"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.overprint_black",
            "dialog.convert_overprint_desc",
        ));
    ui.checkbox(&mut o.anti_alias, tr("dialog.anti_aliasing"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.anti_aliasing",
            "dialog.convert_anti_alias_desc",
        ));
    // Black and white is 1-bit and has no alpha: the box shows off and
    // can't be ticked (#3204).
    let tip = crate::ui::tips::pair(
        "dialog.transparent_background",
        "dialog.convert_transparent_desc",
    );
    let can_see_through = o.mode != ConvertMode::BlackWhite;
    let mut shown = o.keeps_transparency();
    let r = ui
        .add_enabled(
            can_see_through,
            egui::Checkbox::new(&mut shown, tr("dialog.transparent_background")),
        )
        .rich_tip(&tip)
        .rich_disabled_tip(&tip);
    if can_see_through && r.changed() {
        o.transparent = shown;
    }
    // The size of the bitmap made: drop shadows and outlines count (#2351).
    if let Some(b) = app.convert_to_bitmap_area() {
        let w = (b.width() / 25.4 * o.dpi).ceil().max(1.0) as u64;
        let h = (b.height() / 25.4 * o.dpi).ceil().max(1.0) as u64;
        let size = if app.settings.bitmap_size_in_mb {
            uncompressed_size_text(o.bytes(w, h))
        } else {
            format!("{} KB", o.bytes(w, h).div_ceil(1024))
        };
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(trf(
                "dialog.uncompressed_size",
                &[
                    ("size", &size),
                    ("w", &w.to_string()),
                    ("h", &h.to_string()),
                ],
            ))
            .color(Tokens::text_dim()),
        );
    }
}

/// Bitmap Padding > Custom: the first selected bitmap's pixel size and
/// the new size as percentages (Inflate by), shown in pixels too
/// (Inflate to).
#[derive(Debug, Clone, PartialEq)]
pub struct InflateState {
    pub base: (u32, u32),
    pub pw: f64,
    pub ph: f64,
    /// Maintain aspect ratio: both percentages move together.
    pub keep: bool,
}

impl InflateState {
    pub fn for_app(app: &App) -> Self {
        let base = app
            .selected_shapes()
            .into_iter()
            .find_map(|s| match s.kind {
                ShapeKind::Bitmap {
                    width_px,
                    height_px,
                    ..
                } => Some((width_px.max(1), height_px.max(1))),
                _ => None,
            })
            .unwrap_or((1, 1));
        InflateState {
            base,
            pw: 100.0,
            ph: 100.0,
            keep: true,
        }
    }

    /// Set the width percentage (the height follows when keeping the
    /// aspect ratio); at least 100.
    pub fn set_width(&mut self, pct: f64) {
        self.pw = pct.clamp(100.0, 1000.0);
        if self.keep {
            self.ph = self.pw;
        }
    }

    pub fn set_height(&mut self, pct: f64) {
        self.ph = pct.clamp(100.0, 1000.0);
        if self.keep {
            self.pw = self.ph;
        }
    }

    /// The new size in pixels.
    pub fn pixels(&self) -> (u32, u32) {
        (
            (self.base.0 as f64 * self.pw / 100.0).round() as u32,
            (self.base.1 as f64 * self.ph / 100.0).round() as u32,
        )
    }
}

/// The Width and Height rows (Inflate to pixels, Inflate by percent) and
/// Maintain aspect ratio.
fn inflate_fields(ui: &mut Ui, st: &mut InflateState) {
    let (px_w, px_h) = st.pixels();
    egui::Grid::new("inflate_grid")
        .num_columns(5)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(tr("dialog.inflate_to"));
            ui.label("");
            ui.label(tr("dialog.inflate_by"));
            ui.label("");
            ui.end_row();
            for (row, px, base) in [(0, px_w, st.base.0), (1, px_h, st.base.1)] {
                ui.label(tr(if row == 0 {
                    "dialog.width"
                } else {
                    "dialog.height"
                }));
                let mut p = px as f64;
                if ui
                    .add(
                        crate::ui::field::NumField::new(&mut p)
                            .range(base as f64..=base as f64 * 10.0)
                            .speed(1.0),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.inflate_to",
                        "dialog.inflate_to_desc",
                    ))
                    .changed()
                {
                    let pct = p / base.max(1) as f64 * 100.0;
                    if row == 0 {
                        st.set_width(pct);
                    } else {
                        st.set_height(pct);
                    }
                }
                ui.label(tr("dialog.pixels"));
                let mut pct = if row == 0 { st.pw } else { st.ph };
                if ui
                    .add(
                        crate::ui::field::NumField::new(&mut pct)
                            .range(100.0..=1000.0)
                            .speed(0.5)
                            .max_decimals(1),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.inflate_by",
                        "dialog.inflate_by_desc",
                    ))
                    .changed()
                {
                    if row == 0 {
                        st.set_width(pct);
                    } else {
                        st.set_height(pct);
                    }
                }
                ui.label("%");
                ui.end_row();
            }
        });
    if ui
        .checkbox(&mut st.keep, tr("dialog.maintain_aspect"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.maintain_aspect",
            "dialog.keep_aspect_desc",
        ))
        .changed()
        && st.keep
    {
        st.ph = st.pw;
    }
}

impl Dialog {
    /// The Duplicate Page dialog with its defaults: after the selected
    /// page, layers with their contents.
    pub fn duplicate_page() -> Dialog {
        Dialog::DuplicatePage {
            before: false,
            contents: true,
        }
    }
}

/// A dialog window in the dialogs' chrome (white title bar with a close
/// button, grey body), sized to its content and centred.
pub(crate) fn window(_ctx: &Context, title: String) -> crate::ui::chrome::Window {
    crate::ui::chrome::window(title)
}

/// Where an object sits in its cell, picked on a square of nine places:
/// `x` 0 left, 1 centre, 2 right and `y` 0 top, 1 middle, 2 bottom.
fn cell_align_picker(ui: &mut Ui, x: &mut u8, y: &mut u8) {
    let cell = 15.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(cell * 3.0, cell * 3.0), egui::Sense::hover());
    let ink = crate::theme::Tokens::icon();
    ui.painter()
        .rect_stroke(rect, 2.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
    for j in 0..3u8 {
        for i in 0..3u8 {
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(cell * f32::from(i), cell * f32::from(j)),
                egui::vec2(cell, cell),
            );
            let resp = ui
                .interact(r, ui.id().with(("cell_align", i, j)), egui::Sense::click())
                .rich_tip(crate::ui::tips::pair(
                    "dialog.arrange_grid_align",
                    "dialog.arrange_grid_align_desc",
                ));
            let on = *x == i && *y == j;
            if on {
                ui.painter()
                    .rect_filled(r.shrink(3.0), 1.5, crate::theme::Tokens::SELECTION);
            } else {
                let radius = if resp.hovered() { 2.6 } else { 1.6 };
                ui.painter().circle_filled(r.center(), radius, ink);
            }
            if resp.clicked() {
                *x = i;
                *y = j;
            }
        }
    }
}

/// A number typed in a field, with a comma or a point for decimals.
pub(crate) fn parse_number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// OK and Cancel, 100 x 27 and aligned right; OK is the default button.
/// Enter presses OK (unless a multi-line field has the focus); Esc is
/// handled by the keyboard handler, which closes any dialog.
pub(crate) fn ok_cancel(ui: &mut Ui, close: &mut bool) -> bool {
    ok_cancel_placed(ui, close, None)
}

/// [`ok_cancel`] at the right end of a row of other buttons (a dialog
/// the user sizes, with "?" and more at the left): the row's room left
/// over goes before OK, so OK and Cancel sit in the bottom right corner
/// whatever the dialog's width.
pub(crate) fn ok_cancel_at_right(ui: &mut Ui, close: &mut bool) -> bool {
    // The row adds 10 points before the buttons, and the spacing of the
    // row they are in before and after that.
    let gaps = 10.0 + 2.0 * ui.spacing().item_spacing.x;
    let left = (ui.available_width() - crate::ui::chrome::row_width(2) - gaps).max(0.0);
    ok_cancel_placed(ui, close, Some(left))
}

fn ok_cancel_placed(ui: &mut Ui, close: &mut bool, left: Option<f32>) -> bool {
    let mut ok = false;
    let ok_label = tr("dialog.ok");
    let cancel_label = tr("dialog.cancel");
    let labels = [ok_label.as_str(), cancel_label.as_str()];
    let picked = match left {
        Some(left) => crate::ui::chrome::button_row_after(ui, &labels, false, left),
        None => crate::ui::chrome::button_row(ui, &labels, false),
    };
    match picked {
        Some(0) => {
            ok = true;
            *close = true;
        }
        Some(_) => *close = true,
        None => {}
    }
    if !ok && enter_pressed(ui) {
        ok = true;
        *close = true;
    }
    ok
}

/// "?" on the left, OK and Cancel on the right, as dialogs with help
/// have them. Returns (OK pressed, "?" pressed).
pub(crate) fn help_ok_cancel(ui: &mut Ui, close: &mut bool) -> (bool, bool) {
    let mut help = false;
    let mut ok = false;
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        help = ui
            .add_sized([27.0, 27.0], egui::Button::new("?"))
            .rich_tip(crate::ui::tips::keyed("dialog.help_button"))
            .clicked();
        ok = ok_cancel(ui, close);
    });
    (ok, help)
}

/// The keyboard in the Change Case dialog's choices (#2304): the dialog
/// opens with the chosen one focused, so the arrows pick another at once
/// (Up and Left the one before, Down and Right the one after, going round
/// at the ends), S/L/U/T jump directly to Sentence, Lower, Upper and Title
/// case, and Enter applies the chosen option.
fn case_radio_keys(
    ui: &mut Ui,
    ids: &[egui::Id],
    mode: &mut crate::ops2::CaseMode,
    modes: &[crate::ops2::CaseMode],
) {
    let seen_id = egui::Id::new("change_case_seen_pass");
    let pass = ui.ctx().cumulative_pass_nr();
    let last = ui.data(|d| d.get_temp::<u64>(seen_id));
    ui.data_mut(|d| d.insert_temp(seen_id, pass));
    let chosen = modes.iter().position(|m| m == mode).unwrap_or(0);
    let Some(&chosen_id) = ids.get(chosen) else {
        return;
    };
    // Shown for the first time since it opened: the chosen option takes
    // the focus, not OK.
    if last.is_none_or(|l| l + 1 < pass) {
        ui.memory_mut(|m| m.request_focus(chosen_id));
        return;
    }
    let letter = ui.input_mut(|i| {
        if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt {
            return None;
        }
        [
            (egui::Key::S, crate::ops2::CaseMode::Sentence),
            (egui::Key::L, crate::ops2::CaseMode::Lower),
            (egui::Key::U, crate::ops2::CaseMode::Upper),
            (egui::Key::T, crate::ops2::CaseMode::Title),
        ]
        .into_iter()
        .find_map(|(key, m)| i.consume_key(egui::Modifiers::NONE, key).then_some(m))
    });
    if let Some(target) = letter {
        if let Some(next) = modes.iter().position(|&m| m == target) {
            *mode = target;
            if let Some(&next_id) = ids.get(next) {
                ui.memory_mut(|m| {
                    m.request_focus(next_id);
                    m.move_focus(egui::FocusDirection::None);
                });
            }
            ui.ctx().request_repaint();
            return;
        }
    }
    let focused = ui.memory(|m| m.focused());
    if !ids.iter().any(|id| Some(*id) == focused) {
        return;
    }
    let step = ui.input_mut(|i| {
        let mut step = 0i32;
        for (key, d) in [
            (egui::Key::ArrowUp, -1),
            (egui::Key::ArrowLeft, -1),
            (egui::Key::ArrowDown, 1),
            (egui::Key::ArrowRight, 1),
        ] {
            if i.consume_key(egui::Modifiers::NONE, key) {
                step += d;
            }
        }
        step
    });
    if step == 0 {
        return;
    }
    let n = modes.len() as i32;
    let next = (chosen as i32 + step).rem_euclid(n) as usize;
    *mode = modes[next];
    let next_id = ids[next];
    // The arrows move the focus to the next option only, not on to OK as
    // egui's own arrow navigation would.
    ui.memory_mut(|m| {
        m.request_focus(next_id);
        m.move_focus(egui::FocusDirection::None);
    });
    ui.ctx().request_repaint();
}

/// Names of the dialogs' multi-line fields, where Enter inserts a line.
/// The multi-line fields of dialogs, where Enter starts a new line and
/// does not press OK; the box of Text > Edit Text is one (#3370).
const MULTILINE_NAMES: [&str; 3] = [
    "dialog_multiline_qr",
    "dialog_multiline_notes",
    "edit_text_dialog_box",
];

pub(crate) fn multiline_id(i: usize) -> egui::Id {
    egui::Id::new(MULTILINE_NAMES[i.min(1)])
}

/// Enter was pressed this frame and no multi-line text field holds it.
pub(crate) fn enter_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift)
        && !ui.memory(|m| {
            m.focused()
                .is_some_and(|id| MULTILINE_NAMES.iter().any(|n| egui::Id::new(n) == id))
        })
}

fn unit_value(ui: &mut Ui, label: &str, tip: &str, mm: &mut f64, units: Units) -> bool {
    unit_value_focus(ui, label, tip, mm, units, false)
}

/// [`unit_value`] whose box takes the keyboard focus now when `focus`.
fn unit_value_focus(
    ui: &mut Ui,
    label: &str,
    tip: &str,
    mm: &mut f64,
    units: Units,
    focus: bool,
) -> bool {
    let mut v = units.from_mm(*mm);
    let r = crate::ui::tips::tip_over(ui, tip, |ui| {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(
                crate::ui::field::NumField::new(&mut v)
                    .speed(0.5)
                    .focus(focus)
                    .suffix(format!(" {}", units.short())),
            )
            .changed()
        })
        .inner
    });
    if r {
        *mm = units.to_mm(v);
    }
    r
}

pub fn show(app: &mut App, ctx: &Context) {
    // A plotter job sent on a thread of its own tells how it went.
    crate::tracecut_send::poll(app);
    // Manual two-sided printing: the fronts went out, the backs wait for
    // the stack to be turned over.
    duplex_backs_prompt(app, ctx);
    // A large drawing being opened: how far it got, and Cancel (#2849).
    crate::opening::window(app, ctx);
    // The pages of a PDF opened as pictures being made (#5126).
    crate::ui::pdf_import_dialog::page_pictures_window(app, ctx);
    crate::saving::window(app, ctx);
    crate::exporting::window(app, ctx);
    crate::exporting::opening_notice(app, ctx);
    // A shape of My shapes asks for its name (#2360).
    crate::ui::toolbar::my_shape_name_dialog(app, ctx);
    crate::ui::chrome::set_center_dialogs(ctx, app.settings.center_dialogs);
    // An options dialog replaced by another dialog keeps its changes.
    if !matches!(app.dialog, Dialog::Options) {
        app.options_snapshot = None;
        app.shortcut_editor.capture = None;
    }
    crate::ui::line_style::apply_units_request(app, ctx);
    let line_style = crate::ui::line_style::take_request(ctx);
    if let (true, Dialog::OutlinePen(pen)) = (line_style, &app.dialog) {
        // Edit Line Style from the Outline Pen dialog: back to it after.
        // It opens on the style picked there (#4288).
        let st = crate::ui::line_style::State::for_dash(&pen.stroke.dash, &app.settings.custom_dashes);
        let back = std::mem::replace(&mut app.dialog, Dialog::LineStyle(st));
        app.dialog_return = Some(Box::new(back));
    } else if line_style && matches!(app.dialog, Dialog::None) {
        // From a panel or a bar: on the selection's style (#4288).
        let dash = app
            .selection
            .first()
            .and_then(|id| app.doc().find_shape(*id))
            .and_then(|s| s.stroke.as_ref())
            .map(|st| st.dash.clone())
            .unwrap_or_default();
        app.dialog = Dialog::LineStyle(crate::ui::line_style::State::for_dash(
            &dash,
            &app.settings.custom_dashes,
        ));
    } else if matches!(app.dialog, Dialog::None) {
        if let Some(back) = app.dialog_return.take() {
            app.dialog = *back;
        }
    }
    // The Arrowhead editor asked for beside an arrowhead list: on the
    // Outline Pen dialog's outline when that dialog is open (it comes
    // back after), else on the selection's.
    if let Some(end) = crate::ui::arrowhead_editor::take_request(ctx) {
        app.open_arrowhead_editor(end);
    }
    // The Edit Fill dialog closed some other way (Esc): its preview goes.
    if app.fill_preview && !matches!(app.dialog, Dialog::EditFill(_)) {
        app.end_edit_fill_preview();
    }
    // The same for the Outline Pen dialog's (#741); Edit Line Style opened
    // from it takes the preview back, which comes again on the return.
    if app.outline_preview && !matches!(app.dialog, Dialog::OutlinePen(_)) {
        app.end_outline_pen_preview();
    }
    // And for the Recolor dialog's.
    if app.recolor_preview && !matches!(app.dialog, Dialog::Recolor(_)) {
        app.end_recolor_preview();
    }
    // And for Bend with Pins' (#5184).
    if app.pins_preview && !matches!(app.dialog, Dialog::Pins(_)) {
        app.end_pins_preview();
    }
    // The Trace dialog's live preview goes with the dialog.
    if !matches!(app.dialog, Dialog::Trace(_)) && app.trace_live.is_active() {
        app.trace_live.clear();
    }
    // And for a bitmap effect's dialog: the effect leaves the drawing,
    // unless the Effects docker holds its settings now (#4253).
    crate::ui::fx_panel::watch(app);
    crate::ui::fx_panel::window(app, ctx);
    if (app.fx_preview.shown.is_some() || app.fx_preview.busy())
        && !matches!(app.dialog, Dialog::Effect(_))
        && app.fx_panel.is_none()
    {
        app.end_bitmap_effect_preview();
    }
    // A trace running shows its window, whatever closed it.
    if app.trace_job.is_some() && matches!(app.dialog, Dialog::None) {
        app.dialog = Dialog::Tracing;
    }
    if app.curves_job.is_some() && matches!(app.dialog, Dialog::None) {
        app.dialog = Dialog::CurvesToText;
    }
    let mut dialog = std::mem::replace(&mut app.dialog, Dialog::None);
    app.dialog_help = crate::help::dialog_topic(&dialog, app.options_page);
    if !matches!(dialog, Dialog::None) {
        // The Customization options leave the toolbars whose buttons they
        // let move open (#563).
        let holes: Vec<egui::Rect> = if matches!(dialog, Dialog::Options)
            && app.options_page.set() == crate::ui::options::OptionsSet::Customization
        {
            app.shown_bar_slots
                .iter()
                .map(|s| s.rect.expand(2.0))
                .collect()
        } else {
            Vec::new()
        };
        crate::ui::chrome::modal_blocker_except(ctx, &holes);
    }
    let mut close = false;
    match &mut dialog {
        Dialog::None => {}
        Dialog::Tracing => crate::ui::trace_progress::dialog(app, ctx, &mut close),
        Dialog::CurvesToText => crate::curves_to_text::progress_window(app, ctx, &mut close),
        Dialog::CurvesToTextResult { message, .. } => {
            if crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                message,
                &[&tr("dialog.ok")],
            )
            .is_some()
            {
                close = true;
            }
        }
        Dialog::LineStyle(st) => crate::ui::line_style::dialog(app, ctx, st, &mut close),
        Dialog::BitmapBw(s) => crate::ui::bitmap_dialogs::bw_dialog(app, ctx, s, &mut close),
        Dialog::RemoveBackground(st) => {
            crate::ui::bitmap_dialogs::remove_background_dialog(app, ctx, st, &mut close)
        }
        Dialog::TimeTracker(st) => crate::ui::time_tracker::dialog(app, ctx, st, &mut close),
        Dialog::TableCount(st) => crate::ui::table_bar::count_dialog(app, ctx, st, &mut close),
        Dialog::Preflight(st) => crate::ui::preflight_dialog::dialog(app, ctx, st, &mut close),
        Dialog::PublishPdf(st) => crate::ui::publish_pdf::dialog(app, ctx, st, &mut close),
        Dialog::PdfPassword(st) => crate::ui::pdf_password::dialog(app, ctx, st, &mut close),
        Dialog::ChangeDefaults(st) => crate::ui::defaults_dialog::dialog(app, ctx, st, &mut close),
        Dialog::SaveAs(st) => crate::ui::save_as::dialog(app, ctx, st, &mut close),
        Dialog::Package(st) => crate::ui::package_dialog::dialog(app, ctx, st, &mut close),
        Dialog::MissingFonts(st) => crate::ui::missing_fonts::dialog(app, ctx, st, &mut close),
        Dialog::BitmapDuotone(st) => {
            crate::ui::bitmap_dialogs::duotone_dialog(app, ctx, st, &mut close)
        }
        Dialog::BitmapPaletted(s) => {
            crate::ui::bitmap_dialogs::paletted_dialog(app, ctx, s, &mut close)
        }
        Dialog::NodeAlign {
            horizontal,
            vertical,
        } => {
            window(ctx, tr("dialog.node_align")).show(ctx, |ui| {
                ui.checkbox(horizontal, tr("dialog.align_horizontal"))
                    .rich_tip(crate::ui::tips::keyed("dialog.align_horizontal"));
                ui.checkbox(vertical, tr("dialog.align_vertical"))
                    .rich_tip(crate::ui::tips::keyed("dialog.align_vertical"));
                if ok_cancel(ui, &mut close) && (*horizontal || *vertical) {
                    let (h, v) = (*horizontal, *vertical);
                    app.align_selected_nodes(h, v);
                }
            });
        }
        Dialog::RenamePage { name } => {
            window(ctx, tr("dialog.rename_page")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.page_name"));
                    // Opens with the name selected, as Rename Layer does,
                    // so a new name is typed straight over it (#6636).
                    selected_name_field(ui, name)
                        .rich_tip(crate::ui::tips::keyed("dialog.page_name"));
                });
                if ok_cancel(ui, &mut close) {
                    let page = app.page;
                    app.run(Command::RenamePage {
                        page,
                        name: name.clone(),
                    });
                }
            });
        }
        Dialog::GoToPage { page } => {
            let n = app.doc().pages.len();
            window(ctx, tr("dialog.go_to_page")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(trf("dialog.go_to_page_range", &[("n", &n.to_string())]));
                    ui.add(crate::ui::field::NumField::new(page).range(1..=n.max(1)))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.go_to_page",
                            "dialog.go_to_page_desc",
                        ));
                });
                if ok_cancel(ui, &mut close) {
                    app.goto_page(page.saturating_sub(1));
                }
            });
        }
        Dialog::PageSpacing { value } => {
            let u = app.units;
            window(ctx, tr("dialog.page_spacing")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.page_spacing_label"));
                    ui.add(
                        crate::ui::field::NumField::new(value)
                            .range(0.0..=u.from_mm(tracedraw_core::document::MAX_PAGE_SPACING))
                            .speed(0.1)
                            .suffix(format!(" {}", u.short())),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.page_spacing_label",
                        "dialog.page_spacing_desc",
                    ));
                });
                if ok_cancel(ui, &mut close) {
                    app.set_page_spacing(u.to_mm(*value));
                }
            });
        }
        Dialog::GatherPages {
            gap,
            resize,
            delete,
        } => {
            let u = app.units;
            window(ctx, tr("dialog.gather_pages")).show(ctx, |ui| {
                ui.label(tr("dialog.gather_pages_intro"));
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.gather_pages_gap"));
                    ui.add(
                        crate::ui::field::NumField::new(gap)
                            .range(0.0..=u.from_mm(crate::gather_pages::GAP_MAX))
                            .speed(0.1)
                            .suffix(format!(" {}", u.short())),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.gather_pages_gap",
                        "dialog.gather_pages_gap_desc",
                    ));
                });
                ui.checkbox(resize, tr("dialog.gather_pages_resize"))
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.gather_pages_resize",
                        "dialog.gather_pages_resize_desc",
                    ));
                ui.checkbox(delete, tr("dialog.gather_pages_delete"))
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.gather_pages_delete",
                        "dialog.gather_pages_delete_desc",
                    ));
                if ok_cancel(ui, &mut close) {
                    app.gather_pages(u.to_mm(*gap), *resize, *delete);
                }
            });
        }
        Dialog::ArrangeGrid {
            columns,
            gap_x,
            gap_y,
            by_position,
            compact,
            align_x,
            align_y,
        } => {
            let u = app.units;
            let mut preview = app.dialog_preview;
            window(ctx, tr("dialog.arrange_grid"))
                .beside_drawing()
                .show(ctx, |ui| {
                    egui::Grid::new("arrange_grid_fields")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(tr("dialog.arrange_grid_columns"));
                            ui.add(
                                crate::ui::field::NumField::new(columns)
                                    .range(1..=1000)
                                    .speed(0.1),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.arrange_grid_columns",
                                "dialog.arrange_grid_columns_desc",
                            ));
                            ui.end_row();
                            for (label, desc, gap) in [
                                (
                                    "dialog.arrange_grid_gap_h",
                                    "dialog.arrange_grid_gap_h_desc",
                                    &mut *gap_x,
                                ),
                                (
                                    "dialog.arrange_grid_gap_v",
                                    "dialog.arrange_grid_gap_v_desc",
                                    &mut *gap_y,
                                ),
                            ] {
                                ui.label(tr(label));
                                ui.add(
                                    crate::ui::field::NumField::new(gap)
                                        .range(0.0..=u.from_mm(1000.0))
                                        .speed(0.1)
                                        .suffix(format!(" {}", u.short())),
                                )
                                .rich_tip(crate::ui::tips::pair(label, desc));
                                ui.end_row();
                            }
                            ui.label(tr("dialog.arrange_grid_order"));
                            crate::ui::keynav::ComboBox::from_id_salt("arrange_grid_order")
                                .selected_text(tr(if *by_position {
                                    "dialog.arrange_grid_order_position"
                                } else {
                                    "dialog.arrange_grid_order_selected"
                                }))
                                .width(170.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        by_position,
                                        false,
                                        tr("dialog.arrange_grid_order_selected"),
                                    );
                                    ui.selectable_value(
                                        by_position,
                                        true,
                                        tr("dialog.arrange_grid_order_position"),
                                    );
                                })
                                .response
                                .rich_tip(crate::ui::tips::pair(
                                    "dialog.arrange_grid_order",
                                    "dialog.arrange_grid_order_desc",
                                ));
                            ui.end_row();
                            ui.label(tr("dialog.arrange_grid_cells"));
                            crate::ui::keynav::ComboBox::from_id_salt("arrange_grid_cells")
                                .selected_text(tr(if *compact {
                                    "dialog.arrange_grid_cells_fitted"
                                } else {
                                    "dialog.arrange_grid_cells_same"
                                }))
                                .width(170.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        compact,
                                        false,
                                        tr("dialog.arrange_grid_cells_same"),
                                    );
                                    ui.selectable_value(
                                        compact,
                                        true,
                                        tr("dialog.arrange_grid_cells_fitted"),
                                    );
                                })
                                .response
                                .rich_tip(crate::ui::tips::pair(
                                    "dialog.arrange_grid_cells",
                                    "dialog.arrange_grid_cells_desc",
                                ));
                            ui.end_row();
                            ui.label(tr("dialog.arrange_grid_align"));
                            cell_align_picker(ui, align_x, align_y);
                            ui.end_row();
                        });
                    ui.add_space(4.0);
                    ui.checkbox(&mut preview, tr("dialog.preview"))
                        .rich_tip(crate::ui::tips::pair("dialog.preview", "dialog.preview_desc"));
                    let n = app.selection.len();
                    let cols = (*columns).clamp(1, n.max(1));
                    ui.weak(crate::i18n::trf(
                        "dialog.arrange_grid_info",
                        &[
                            ("n", &n.to_string()),
                            ("rows", &n.div_ceil(cols).to_string()),
                            ("cols", &cols.to_string()),
                        ],
                    ));
                    ui.add_space(4.0);
                    if ok_cancel(ui, &mut close) {
                        app.arrange_in_grid_with(&crate::ops::GridArrange {
                            columns: *columns,
                            gap_x: u.to_mm(*gap_x),
                            gap_y: u.to_mm(*gap_y),
                            by_position: *by_position,
                            compact: *compact,
                            align_x: *align_x,
                            align_y: *align_y,
                        });
                    }
                });
            app.dialog_preview = preview;
        }
        Dialog::FillWithCopies {
            gap_x,
            gap_y,
            stagger,
            margin,
        } => {
            let u = app.units;
            let mut preview = app.dialog_preview;
            window(ctx, tr("dialog.fill_with_copies"))
                .beside_drawing()
                .show(ctx, |ui| {
                    egui::Grid::new("fill_with_copies_fields")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            for (label, desc, gap) in [
                                (
                                    "dialog.arrange_grid_gap_h",
                                    "dialog.fill_with_copies_gap_desc",
                                    &mut *gap_x,
                                ),
                                (
                                    "dialog.arrange_grid_gap_v",
                                    "dialog.fill_with_copies_gap_desc",
                                    &mut *gap_y,
                                ),
                            ] {
                                ui.label(tr(label));
                                ui.add(
                                    crate::ui::field::NumField::new(gap)
                                        .range(0.0..=u.from_mm(1000.0))
                                        .speed(0.1)
                                        .suffix(format!(" {}", u.short())),
                                )
                                .rich_tip(crate::ui::tips::pair(label, desc));
                                ui.end_row();
                            }
                            ui.label(tr("dialog.fill_with_copies_margin"));
                            ui.add(
                                crate::ui::field::NumField::new(margin)
                                    .range(0.0..=u.from_mm(1000.0))
                                    .speed(0.1)
                                    .suffix(format!(" {}", u.short())),
                            )
                            .rich_tip(crate::ui::tips::keyed("dialog.fill_with_copies_margin"));
                            ui.end_row();
                        });
                    ui.checkbox(stagger, tr("dialog.fill_with_copies_stagger"))
                        .rich_tip(crate::ui::tips::keyed("dialog.fill_with_copies_stagger"));
                    ui.add_space(4.0);
                    ui.checkbox(&mut preview, tr("dialog.preview"))
                        .rich_tip(crate::ui::tips::pair("dialog.preview", "dialog.preview_desc"));
                    let l = crate::ops::CopiesLayout {
                        gap_x: u.to_mm(*gap_x),
                        gap_y: u.to_mm(*gap_y),
                        stagger: *stagger,
                        margin: u.to_mm(*margin),
                    };
                    // How many copies OK makes, counted as the settings change.
                    let n = app
                        .fill_with_copies_layout_plan(&l)
                        .map_or(0, |(_, _, places)| places.len());
                    ui.weak(crate::i18n::trf(
                        "status.fill_with_copies",
                        &[("n", &n.to_string())],
                    ));
                    ui.add_space(4.0);
                    if ok_cancel(ui, &mut close) {
                        app.fill_with_copies_layout(&l);
                    }
                });
            app.dialog_preview = preview;
        }
        Dialog::OutlineOffset {
            distance,
            outside,
            join,
            steps,
        } => {
            use tracedraw_core::shaping::Join;
            let u = app.units;
            let mut preview = app.dialog_preview;
            window(ctx, tr("dialog.outline_offset"))
                .beside_drawing()
                .show(ctx, |ui| {
                    egui::Grid::new("outline_offset_fields")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(tr("dialog.outline_offset_distance"));
                            ui.add(
                                crate::ui::field::NumField::new(distance)
                                    .range(0.0..=u.from_mm(1000.0))
                                    .speed(0.1)
                                    .suffix(format!(" {}", u.short())),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.outline_offset_distance",
                                "dialog.outline_offset_distance_desc",
                            ));
                            ui.end_row();
                            ui.label(tr("dialog.outline_offset_side"));
                            ui.horizontal(|ui| {
                                ui.radio_value(outside, true, tr("dialog.outline_offset_outside"))
                                    .rich_tip(crate::ui::tips::pair(
                                        "dialog.outline_offset_outside",
                                        "dialog.outline_offset_outside_desc",
                                    ));
                                ui.radio_value(outside, false, tr("dialog.outline_offset_inside"))
                                    .rich_tip(crate::ui::tips::pair(
                                        "dialog.outline_offset_inside",
                                        "dialog.outline_offset_inside_desc",
                                    ));
                            });
                            ui.end_row();
                            ui.label(tr("dialog.outline_offset_corners"));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                use crate::ui::outline_pen::{pic_button_tipped, Pic};
                                for (j, pic, name) in [
                                    (Join::Miter, Pic::JoinMiter, "docker.join_miter"),
                                    (Join::Round, Pic::JoinRound, "docker.join_round"),
                                    (Join::Bevel, Pic::JoinBevel, "docker.join_bevel"),
                                ] {
                                    let tip = format!(
                                        "{}\n{}",
                                        tr(name),
                                        tr("dialog.outline_offset_corners_desc")
                                    );
                                    if pic_button_tipped(ui, pic, *join == j, true, &tip) {
                                        *join = j;
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label(tr("dialog.outline_offset_steps"));
                            ui.add(
                                crate::ui::field::NumField::new(steps)
                                    .range(1..=crate::tools2::OUTLINE_OFFSET_STEPS)
                                    .speed(0.1),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.outline_offset_steps",
                                "dialog.outline_offset_steps_desc",
                            ));
                            ui.end_row();
                        });
                    ui.add_space(4.0);
                    ui.checkbox(&mut preview, tr("dialog.preview"))
                        .rich_tip(crate::ui::tips::pair("dialog.preview", "dialog.preview_desc"));
                    ui.add_space(4.0);
                    if ok_cancel(ui, &mut close) {
                        let mm = u.to_mm(*distance);
                        app.outline_offset_mm = mm;
                        app.outline_offset_join = *join;
                        app.outline_offset_steps = *steps;
                        app.outline_offset_with(mm, *outside, *join, *steps);
                    }
                });
            app.dialog_preview = preview;
        }
        Dialog::MultipagePages { all, range } => {
            let count = app.doc().pages.len();
            window(ctx, tr("dialog.multipage_pages")).show(ctx, |ui| {
                ui.radio_value(all, true, tr("dialog.multipage_all_pages"))
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.multipage_all_pages",
                        "dialog.multipage_all_pages_desc",
                    ));
                ui.horizontal(|ui| {
                    ui.radio_value(all, false, tr("dialog.multipage_some_pages"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.multipage_some_pages",
                            "dialog.multipage_some_pages_desc",
                        ));
                    let field = ui
                        .add(
                            egui::TextEdit::singleline(range)
                                .hint_text("1-3, 7")
                                .desired_width(140.0),
                        )
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.multipage_some_pages",
                            "dialog.multipage_some_pages_desc",
                        ));
                    if field.changed() {
                        *all = false;
                    }
                });
                let shown = tracedraw_core::document::parse_page_range(range, count).len();
                let bad = !*all && shown == 0;
                ui.label(
                    egui::RichText::new(if bad {
                        tr("dialog.multipage_no_page")
                    } else if *all {
                        trf("dialog.multipage_n_pages", &[("n", &count.to_string())])
                    } else {
                        trf("dialog.multipage_n_pages", &[("n", &shown.to_string())])
                    })
                    .size(12.0)
                    .color(Tokens::text_dim()),
                );
                if ok_cancel(ui, &mut close) {
                    if bad {
                        // Nothing to show: the dialog stays open.
                        close = false;
                    } else {
                        let r = if *all { String::new() } else { range.clone() };
                        app.set_multipage_pages(&r);
                        if !app.multipage {
                            app.set_multipage(true);
                        }
                    }
                }
            });
        }
        Dialog::InsertPage { count, after } => {
            window(ctx, tr("dialog.insert_page")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.number_of_pages"));
                    ui.add(crate::ui::field::NumField::new(count).range(1..=999))
                        .rich_tip(crate::ui::tips::keyed("dialog.number_of_pages"));
                });
                ui.horizontal(|ui| {
                    ui.radio_value(after, false, tr("dialog.before")).rich_tip(
                        crate::ui::tips::pair("dialog.before", "dialog.insert_before_desc"),
                    );
                    ui.radio_value(after, true, tr("dialog.after")).rich_tip(
                        crate::ui::tips::pair("dialog.after", "dialog.insert_after_desc"),
                    );
                });
                let s = app.page_size();
                ui.label(format!(
                    "{} x {} {}",
                    app.units.from_mm(s.width).round(),
                    app.units.from_mm(s.height).round(),
                    app.units.short()
                ));
                if ok_cancel(ui, &mut close) {
                    let size = app.page_size();
                    let idx = app.page_index();
                    let base = app.doc().pages.len();
                    let cmds: Vec<Command> = (0..*count)
                        .map(|k| Command::AddPage {
                            name: Some(trf(
                                "doc.page_n",
                                &[("n", &(base + k as usize + 1).to_string())],
                            )),
                            size,
                            layer: Some(trf("docker.layer_n", &[("n", "1")])),
                        })
                        .collect();
                    let _ = app.engine.run_batch("Insert Page", &cmds);
                    // Move the new pages next to the current one.
                    let total = app.doc().pages.len();
                    let target = if *after { idx + 1 } else { idx };
                    for k in 0..*count as usize {
                        let pid = app.doc().pages[total - *count as usize + k].id;
                        app.run(Command::MovePage {
                            page: pid,
                            to: target + k,
                        });
                    }
                    app.goto_page(target);
                }
            });
        }
        Dialog::DeletePage { from, to, through } => {
            let n = app.doc().pages.len();
            window(ctx, tr("dialog.delete_page")).show(ctx, |ui| {
                egui::Grid::new("delete_page")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(tr("dialog.delete_page_from"));
                        ui.add(crate::ui::field::NumField::new(from).range(1..=n.max(1)))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.delete_page_from",
                                "dialog.delete_from_desc",
                            ));
                        ui.end_row();
                        ui.checkbox(through, tr("dialog.delete_through"))
                            .rich_tip(crate::ui::tips::keyed("dialog.delete_through"));
                        let tip =
                            crate::ui::tips::pair("dialog.delete_through", "dialog.delete_to_desc");
                        ui.add_enabled(
                            *through,
                            crate::ui::field::NumField::new(to).range(1..=n.max(1)),
                        )
                        .rich_tip(&tip)
                        .rich_disabled_tip(&tip);
                        ui.end_row();
                    });
                let (a, b) = delete_page_range(*from, *to, *through, n);
                let all = b + 1 - a >= n;
                if all {
                    ui.colored_label(Tokens::text_dim(), tr("dialog.delete_keeps_one"));
                }
                if ok_cancel(ui, &mut close) && !all {
                    app.delete_pages(a, b);
                }
            });
        }
        Dialog::DuplicatePage { before, contents } => {
            let mut help = false;
            window(ctx, tr("dialog.duplicate_page")).show(ctx, |ui| {
                ui.label(tr("dialog.insert_new_page"));
                ui.indent("duplicate_page_where", |ui| {
                    ui.radio_value(before, true, tr("dialog.before_selected_page"))
                        .rich_tip(crate::ui::tips::keyed("dialog.before_selected_page"));
                    ui.radio_value(before, false, tr("dialog.after_selected_page"))
                        .rich_tip(crate::ui::tips::keyed("dialog.after_selected_page"));
                });
                ui.add_space(6.0);
                ui.radio_value(contents, false, tr("dialog.copy_layers_only"))
                    .rich_tip(crate::ui::tips::keyed("dialog.copy_layers_only"));
                ui.radio_value(contents, true, tr("dialog.copy_layers_and_contents"))
                    .rich_tip(crate::ui::tips::keyed("dialog.copy_layers_and_contents"));
                let (ok, h) = help_ok_cancel(ui, &mut close);
                help = h;
                if ok {
                    let (b, c) = (*before, *contents);
                    app.duplicate_page(b, c);
                }
            });
            if help {
                app.open_dialog_help();
            }
        }
        Dialog::PageSize {
            width,
            height,
            all_pages,
        } => {
            window(ctx, tr("dialog.page_size")).show(ctx, |ui| {
                let u = app.units;
                let tip = crate::ui::tips::pair("dialog.width", "dialog.page_width_desc");
                unit_value(ui, &tr("dialog.width"), &tip, width, u);
                let tip = crate::ui::tips::pair("dialog.height", "dialog.page_height_desc");
                unit_value(ui, &tr("dialog.height"), &tip, height, u);
                ui.horizontal(|ui| {
                    let saved = &app.settings.page_sizes;
                    let current = paper_name(Size::new(*width, *height), saved)
                        .unwrap_or_else(|| tr("toolbar.custom"));
                    crate::ui::tips::tip_over(
                        ui,
                        crate::ui::tips::pair("dialog.page_size", "toolbar.page_size_desc"),
                        |ui| {
                            crate::ui::keynav::ComboBox::from_id_salt("page_size_dialog_preset")
                                .selected_text(current.clone())
                                .width(200.0)
                                .height(400.0)
                                .show_ui(ui, |ui| {
                                    if let Some((_, s)) = paper_preset_menu(ui, &current, saved) {
                                        *width = s.width;
                                        *height = s.height;
                                    }
                                });
                        },
                    );
                    if ui
                        .ibutton("dialog.swap")
                        .rich_tip(crate::ui::tips::keyed("dialog.swap"))
                        .clicked()
                    {
                        std::mem::swap(width, height);
                    }
                });
                ui.checkbox(all_pages, tr("dialog.apply_all_pages"))
                    .rich_tip(crate::ui::tips::keyed("dialog.apply_all_pages"));
                if ok_cancel(ui, &mut close) {
                    apply_page_size(app, Size::new(*width, *height), *all_pages);
                }
            });
        }
        Dialog::ObjectSize {
            width,
            height,
            locked,
            fresh,
        } => {
            window(ctx, tr("dialog.object_size")).show(ctx, |ui| {
                let u = app.units;
                let (w0, h0) = (*width, *height);
                let tip = crate::ui::tips::pair("dialog.width", "toolbar.object_width_desc");
                let focus = std::mem::take(fresh);
                if unit_value_focus(ui, &tr("dialog.width"), &tip, width, u, focus)
                    && *locked
                    && w0 > 1e-9
                {
                    *height = h0 * *width / w0;
                }
                let tip = crate::ui::tips::pair("dialog.height", "toolbar.object_height_desc");
                if unit_value(ui, &tr("dialog.height"), &tip, height, u) && *locked && h0 > 1e-9 {
                    *width = w0 * *height / h0;
                }
                ui.checkbox(locked, tr("toolbar.lock_ratio"))
                    .rich_tip(crate::ui::tips::pair(
                        "toolbar.lock_ratio",
                        "toolbar.lock_ratio_desc",
                    ));
                // The size shown on the selection as it is typed (#3799).
                let mut live = app.settings.object_size_live;
                if ui
                    .checkbox(&mut live, tr("dialog.object_size_live"))
                    .rich_tip(crate::ui::tips::pair(
                        "dialog.object_size_live",
                        "dialog.object_size_live_tip",
                    ))
                    .changed()
                {
                    app.settings.object_size_live = live;
                    app.save_settings();
                }
                if ok_cancel(ui, &mut close) {
                    object_size_ok(app, *width, *height, *locked);
                } else if !close {
                    object_size_live(app, *width, *height, live);
                }
            });
        }
        Dialog::RenameLayer { layer, name } => {
            window(ctx, tr("dialog.rename_layer")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.layer_name"));
                    selected_name_field(ui, name)
                        .rich_tip(crate::ui::tips::keyed("dialog.layer_name"));
                });
                if ok_cancel(ui, &mut close) {
                    app.run(Command::RenameLayer {
                        layer: *layer,
                        name: name.clone(),
                    });
                }
            });
        }
        Dialog::LayerProperties(st) => {
            window(ctx, tr("docker.layer_properties")).show(ctx, |ui| {
                crate::ui::objects_docker::layer_properties_fields(ui, st, app.doc().pages.len());
                if ok_cancel(ui, &mut close) {
                    if !st.valid() {
                        close = false;
                    } else {
                        let cmds = st.commands(app);
                        if !cmds.is_empty() {
                            if cmds.iter().any(|command| {
                                matches!(
                                    command,
                                    Command::SetLayerScope { .. }
                                        | Command::SetLayerPageRange { .. }
                                )
                            }) {
                                app.prepare_layer_range_change(st.layer);
                            }
                            if let Err(e) = app.engine.run_batch("Layer Properties", &cmds) {
                                app.status = e.to_string();
                                close = false;
                            } else {
                                app.sync_layer_range(st.layer);
                            }
                        }
                    }
                }
            });
        }
        Dialog::NewRangeLayer(st) => {
            window(ctx, tr("docker.new_range_layer")).show(ctx, |ui| {
                crate::ui::objects_docker::new_range_layer_fields(ui, st, app.doc().pages.len());
                if ok_cancel(ui, &mut close)
                    && !crate::ui::objects_docker::create_range_layer(app, st)
                {
                    close = false;
                }
            });
        }
        Dialog::RenameObject { shape, name } => {
            window(ctx, tr("dialog.rename_object")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.object_name"));
                    selected_name_field(ui, name);
                });
                if ok_cancel(ui, &mut close) {
                    let trimmed = name.trim();
                    app.run(Command::SetShapeName {
                        shape: *shape,
                        name: (!trimmed.is_empty()).then(|| trimmed.to_string()),
                    });
                }
            });
        }
        Dialog::NudgeDistance { text, focused } => {
            let u = app.units;
            window(ctx, tr("dialog.nudge_distance")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("options.nudge_label"));
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(90.0));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    ui.label(u.short());
                });
                if ok_cancel(ui, &mut close) {
                    if let Some(v) = parse_number(text).filter(|v| *v > 0.0) {
                        app.nudge_mm = u.world_to_mm(v);
                    }
                }
            });
        }
        Dialog::NameSymbol { index, name } => {
            window(ctx, tr("dialog.name_symbol")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.object_name"));
                    selected_name_field(ui, name);
                });
                if ok_cancel(ui, &mut close) {
                    app.rename_symbol(*index, name.clone());
                }
            });
        }
        Dialog::RenameGuide { index, name } => {
            window(ctx, tr("guides.rename_title")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.object_name"));
                    ui.text_edit_singleline(name);
                });
                if ok_cancel(ui, &mut close) {
                    app.rename_guide(*index, name);
                }
            });
        }
        Dialog::EditText {
            shape,
            text,
            spans,
            ink,
            align,
        } => {
            let title = tr("menu.text.edit_text");
            let title = title
                .trim_end_matches("...")
                .trim_end_matches('\u{2026}')
                .trim()
                .to_string();
            // Alt+O is OK, as the access key of the button is in other
            // programs; it neither opens the Object menu nor types an
            // "o" into the text (#3370).
            let alt_ok = ctx.input_mut(|i| {
                let hit = i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: egui::Key::O, pressed: true, modifiers, .. }
                        if modifiers.alt && !modifiers.ctrl && !modifiers.shift)
                });
                if hit {
                    i.events.retain(|e| {
                        !matches!(e, egui::Event::Text(_) | egui::Event::Key { key: egui::Key::O, .. })
                    });
                }
                hit
            });
            let mut asked = EditTextAsk::Nothing;
            // The box is sized by the user (#3270).
            window(ctx, title)
                .resizable(egui::vec2(640.0, 440.0), egui::vec2(460.0, 300.0))
                .show(ctx, |ui| {
                asked = edit_text_box(app, ui, text, spans, *ink, align);
                if ok_cancel(ui, &mut close) || alt_ok {
                    close = true;
                    app.set_edit_text(*shape, spans.clone(), *align);
                }
            });
            match asked {
                EditTextAsk::Nothing => {}
                // Import Text: a text file's characters go in at the end
                // of the box, in the look of the character before them.
                EditTextAsk::Import => crate::files::Dialog::new()
                    .add_filter("Text (*.txt, *.rtf, *.docx)", &["txt", "rtf", "docx"])
                    .pick_file(app, |app, path| {
                        match crate::app::App::parse_text_file(&path) {
                            Ok(t) => {
                                if let Dialog::EditText { text, .. } = &mut app.dialog {
                                    text.push_str(&t.text());
                                }
                            }
                            Err(e) => {
                                app.status =
                                    crate::i18n::trf("status.import_failed", &[("e", &e)])
                            }
                        }
                    }),
                // Spell Check: the text as it stands in the box, then
                // Writing Tools on its Spell Check page.
                EditTextAsk::Spell => {
                    app.set_edit_text(*shape, spans.clone(), *align);
                    app.dialog =
                        Dialog::WritingTools(crate::ui::writing_tools::WritingToolsState::on_tab(0));
                    return;
                }
            }
        }
        Dialog::Options => crate::ui::options::options_dialog(app, ctx, &mut close),
        Dialog::OutlinePen(st) => crate::ui::outline_pen::dialog(app, ctx, st, &mut close),
        Dialog::ArrowheadEditor(st) => {
            crate::ui::arrowhead_editor::dialog(app, ctx, st, &mut close)
        }
        Dialog::EditFill(st) => crate::ui::edit_fill::dialog(app, ctx, st, &mut close),
        Dialog::TextHeight { height } => crate::text_height::dialog(app, ctx, height, &mut close),
        Dialog::NumberTexts(st) => crate::number_texts::dialog(app, ctx, st, &mut close),
        Dialog::PdfText(st) => crate::ui::pdf_import_dialog::dialog(app, ctx, st, &mut close),
        Dialog::PdfPages(st) => crate::ui::pdf_pages::dialog(app, ctx, st, &mut close),
        Dialog::OldCdrVersion { version } => {
            let mut choose = false;
            window(ctx, tr("dialog.old_cdr_title")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(trf(
                    "dialog.old_cdr_text",
                    &[
                        ("version", &version.to_string()),
                        ("oldest", &tracedraw_cdr::write::CHECKED_SINCE.to_string()),
                        ("newest", &tracedraw_cdr::write::CHECKED_UNTIL.to_string()),
                    ],
                ));
                let a = tr("dialog.old_cdr_choose");
                let b = tr("dialog.cancel");
                match crate::ui::chrome::button_row(ui, &[&a, &b], false) {
                    Some(0) => choose = true,
                    Some(_) => close = true,
                    None => {}
                }
                if enter_pressed(ui) {
                    choose = true;
                }
            });
            if choose {
                app.save_as_from_old_cdr();
                return;
            }
        }
        Dialog::DocumentProperties(st) => {
            crate::ui::doc_properties::dialog(app, ctx, st, &mut close)
        }
        Dialog::ConfirmCdrTextLoss {
            path,
            version,
            bytes,
            meshes,
            options,
            overwrite,
            text_loss,
            state,
        } => {
            let mut warnings = Vec::new();
            if *overwrite {
                warnings.push(tr("dialog.replace_incomplete_cdr"));
            }
            if *text_loss {
                warnings.push(tr("dialog.cdr_text_loss"));
            }
            // Holding Enter in Save As must not approve a second question.
            let repeated = ctx.input(|i| i.events.iter().any(|event| matches!(
                event, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: true, .. }
            )));
            if *state != (app.engine.instance(), app.engine.revision()) {
                app.status = tr("status.cancelled");
                close = true;
            } else if let Some(answer) = crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &warnings.join("\n\n"),
                &[&tr("dialog.save"), &tr("dialog.cancel")],
            ) {
                if answer != 0 {
                    close = true;
                } else if !repeated {
                    app.write_cdr_output(path.clone(), *version, bytes, *meshes, options.as_deref());
                    close = true;
                }
            }
        }
        Dialog::ConfirmCdrOverwrite { path } => {
            let (replace, cancel) = (tr("dialog.replace"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("dialog.replace_incomplete_cdr"),
                &[&replace, &cancel],
            ) {
                Some(0) => {
                    app.save_to_confirmed(path.clone(), false);
                    close = true;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::OpenDrawingError(message) => {
            if crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                message,
                &[&tr("dialog.ok")],
            )
            .is_some()
            {
                close = true;
            }
        }
        Dialog::DamagedFile { path, reason } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let text = trf(
                "dialog.damaged_file_text",
                &[("name", &name), ("reason", reason.as_str())],
            );
            let (anyway, cancel) = (tr("dialog.damaged_open_anyway"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                &text,
                &[&anyway, &cancel],
            ) {
                Some(0) => {
                    let path = path.clone();
                    app.dialog = Dialog::None;
                    app.open_damaged_anyway = true;
                    app.open_path(path);
                    // A large file is read a frame later, after its
                    // notice shows: the answer waits for it (#4525).
                    if app.open_notice.is_none() {
                        app.open_damaged_anyway = false;
                    }
                    return;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::ConfirmClose => {
            let text = trf("dialog.save_changes_to", &[("name", &app.document_name())]);
            let (yes, no, cancel) = (tr("dialog.yes"), tr("dialog.no"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &text,
                &[&yes, &no, &cancel],
            ) {
                Some(0) => {
                    app.save(false);
                    let saved = !app.engine.is_dirty();
                    if saved {
                        app.close_active_document();
                    }
                    close = true;
                    app.after_close_question(saved);
                }
                Some(1) => {
                    app.close_active_document();
                    close = true;
                    app.after_close_question(true);
                }
                Some(_) => {
                    close = true;
                    app.after_close_question(false);
                }
                None => {}
            }
        }
        Dialog::Updates => {
            use crate::updates::UpdateState;
            let version = env!("CARGO_PKG_VERSION");
            let close_label = tr("dialog.close");
            let install = app.installer.get();
            match app.updates.get() {
                UpdateState::Available(r) if install != crate::updates::InstallState::Idle => {
                    use crate::ui::update_progress::{self, Action};
                    let phase = update_progress::phase(&install, app.installer.progress());
                    let picked = phase
                        .as_ref()
                        .and_then(|p| update_progress::dialog(ctx, version, &r.version, p));
                    match picked {
                        // Back to Idle: the box offers Install again.
                        Some(Action::Cancel) => {
                            app.installer.cancel();
                        }
                        // Restart: exit the usual way (asking about unsaved
                        // drawings); the new version starts when the
                        // program has exited.
                        Some(Action::Restart) => {
                            if app.installer.arm() {
                                app.request_exit();
                            }
                            close = true;
                        }
                        Some(Action::TryAgain) => {
                            match r.installer.clone().zip(crate::updates::install_target()) {
                                Some((package, target)) => app.installer.start(
                                    r.version.clone(),
                                    package,
                                    target,
                                    Some(ctx.clone()),
                                ),
                                None => {
                                    let url = r.download.clone().unwrap_or_else(|| r.page.clone());
                                    app.open_url(&url);
                                    close = true;
                                }
                            }
                        }
                        Some(Action::Website) => {
                            let url = r.download.clone().unwrap_or_else(|| r.page.clone());
                            app.open_url(&url);
                            close = true;
                        }
                        // A download goes on behind the card.
                        Some(Action::Later | Action::Close) => close = true,
                        None => {}
                    }
                }
                UpdateState::Idle | UpdateState::Checking => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    if crate::ui::chrome::message_box(
                        ctx,
                        crate::ui::chrome::MessageIcon::Busy,
                        &tr("updates.checking"),
                        &[&tr("dialog.cancel")],
                    )
                    .is_some()
                    {
                        close = true;
                    }
                }
                UpdateState::Latest => {
                    let text = trf("updates.latest", &[("version", version)]);
                    if crate::ui::chrome::message_box(
                        ctx,
                        crate::ui::chrome::MessageIcon::Info,
                        &text,
                        &[&close_label],
                    )
                    .is_some()
                    {
                        close = true;
                    }
                }
                UpdateState::Available(r) => {
                    let text = trf(
                        "updates.available",
                        &[("new", &r.version), ("version", version)],
                    );
                    let (download, notes, skip) = (
                        tr("updates.download"),
                        tr("updates.notes"),
                        tr("updates.skip"),
                    );
                    // An AppImage, a Windows setup copy and a macOS app
                    // update themselves in place.
                    let in_place = r.installer.clone().zip(crate::updates::install_target());
                    let install_label = tr("updates.install");
                    let mut labels: Vec<&str> = Vec::new();
                    if in_place.is_some() {
                        labels.push(&install_label);
                    }
                    labels.extend([download.as_str(), &notes, &skip, &close_label]);
                    let first = usize::from(in_place.is_some());
                    match crate::ui::chrome::message_box(
                        ctx,
                        crate::ui::chrome::MessageIcon::Info,
                        &text,
                        &labels,
                    )
                    .map(|i| {
                        if in_place.is_some() && i == 0 {
                            usize::MAX
                        } else {
                            i - first
                        }
                    }) {
                        Some(usize::MAX) => {
                            if let Some((package, target)) = in_place {
                                app.installer.start(
                                    r.version.clone(),
                                    package,
                                    target,
                                    Some(ctx.clone()),
                                );
                            }
                        }
                        Some(0) => {
                            let url = r.download.clone().unwrap_or_else(|| r.page.clone());
                            app.open_url(&url);
                            close = true;
                        }
                        Some(1) => app.open_url(&r.page),
                        Some(2) => {
                            app.settings.skipped_update = r.version.clone();
                            close = true;
                        }
                        Some(_) => close = true,
                        None => {}
                    }
                }
                UpdateState::Failed(e) => {
                    let text = trf("updates.failed", &[("error", &e)]);
                    let open = tr("updates.open_releases");
                    match crate::ui::chrome::message_box(
                        ctx,
                        crate::ui::chrome::MessageIcon::Info,
                        &text,
                        &[&open, &close_label],
                    ) {
                        Some(0) => {
                            app.open_url(crate::updates::RELEASES_PAGE);
                            close = true;
                        }
                        Some(_) => close = true,
                        None => {}
                    }
                }
            }
        }
        Dialog::Recover(found) => {
            let n = found.iter().map(|f| f.backups.len()).sum::<usize>();
            let names: Vec<String> = found
                .iter()
                .flat_map(|f| &f.backups)
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
                .map(|s| s.trim_start_matches("AutoBackup_of_").to_string())
                .collect();
            let text = trf(
                "dialog.recover_question",
                &[("n", &n.to_string()), ("names", &names.join(", "))],
            );
            let (recover, discard) = (tr("dialog.recover"), tr("dialog.discard"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &text,
                &[&recover, &discard],
            ) {
                Some(0) => {
                    let found = found.clone();
                    app.recover(&found);
                    close = true;
                }
                Some(_) => {
                    // A browser's backups cannot be reached outside the
                    // page: they go with the marker.
                    crate::recovery::dismiss(found, crate::files::WEB);
                    close = true;
                }
                None => {}
            }
        }
        Dialog::TextDefaults { font, style, size } => {
            let (ok, cancel) = (tr("dialog.ok"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("dialog.text_defaults_question"),
                &[&ok, &cancel],
            ) {
                Some(0) => {
                    app.set_text_defaults(font.take(), *style, *size);
                    close = true;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::UpdatePolicy => {
            let (always, never) = (tr("updates.policy_always"), tr("updates.policy_never"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("updates.policy_question"),
                &[&always, &never],
            ) {
                Some(0) => {
                    app.set_update_policy(true);
                    close = true;
                }
                Some(_) => {
                    app.set_update_policy(false);
                    close = true;
                }
                None => {}
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Dialog::ProblemReport(offer) => {
            use crate::hang_watch::Problem;
            let what = match offer.problem {
                Problem::CrashLast => tr("report.crash_last"),
            };
            let text = format!("{what}\n\n{}", tr("report.body"));
            let (send, show, later) = (tr("report.send"), tr("report.show"), tr("report.not_now"));
            match crate::ui::chrome::message_box_closing_with(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                &text,
                &[&send, &show, &later],
                2,
            ) {
                Some(0) => {
                    let url = crate::hang_watch::issue_url(offer);
                    let folder = offer.path.parent().map(std::path::Path::to_path_buf);
                    app.open_url(&url);
                    if let Some(folder) = folder {
                        if let Err(e) = crate::export::open_with_system(&folder) {
                            app.status = e;
                        }
                    }
                    close = true;
                }
                Some(1) => {
                    let path = offer.path.clone();
                    if let Err(e) = crate::export::open_with_system(&path) {
                        app.status = e;
                    }
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::ConfirmRevert => {
            let text = trf("dialog.revert_question", &[("name", &app.document_name())]);
            let (revert, cancel) = (tr("menu.file.revert"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &text,
                &[&revert, &cancel],
            ) {
                Some(pick) => {
                    answer_revert(app, pick == 0);
                    return;
                }
                None => {}
            }
        }
        Dialog::ConfirmResetSettings => {
            let (reset, cancel) = (tr("dialog.reset"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("dialog.reset_settings_question"),
                &[&reset, &cancel],
            ) {
                Some(0) => {
                    app.reset_settings();
                    close = true;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::OpenNotes(notes) => {
            let ok = tr("dialog.ok");
            let report = tr("notes.report");
            // Unread objects: a way to send the file in.
            let buttons: Vec<&str> = if notes.unread > 0 {
                vec![&ok, &report]
            } else {
                vec![&ok]
            };
            let text = notes.text();
            // Shrunk pictures alone: no warning to turn off.
            let picked = if notes.unread == 0 && notes.fonts.is_empty() {
                crate::ui::chrome::message_box(
                    ctx,
                    crate::ui::chrome::MessageIcon::Info,
                    &text,
                    &buttons,
                )
            } else {
                crate::ui::chrome::message_box_check(
                    ctx,
                    crate::ui::chrome::MessageIcon::Info,
                    &text,
                    &buttons,
                    &tr("notes.dont_show"),
                    &mut notes.dont_show,
                )
            };
            if let Some(i) = picked {
                if notes.dont_show {
                    if notes.unread > 0 {
                        app.settings.warnings.unread_objects = false;
                    }
                    if !notes.fonts.is_empty() {
                        app.settings.warnings.missing_fonts = false;
                    }
                    app.settings.save();
                }
                if i == 1 && notes.unread > 0 {
                    app.open_url(crate::ui::dialogs::CDR_ISSUE);
                }
                close = true;
            }
        }
        Dialog::HardwareAccelerationHint { card, dont_show } => {
            let (on, options, later) = (
                tr("gpu_hint.turn_on"),
                tr("menu.tools.options"),
                tr("gpu_hint.not_now"),
            );
            if let Some(i) = crate::ui::chrome::message_box_check(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                &trf("gpu_hint.text", &[("card", card)]),
                &[&on, &options, &later],
                &tr("notes.dont_show"),
                dont_show,
            ) {
                let dont_show = *dont_show;
                crate::ui::gpu_hint::answer(
                    app,
                    crate::ui::gpu_hint::Answer::from_button(i),
                    dont_show,
                );
                close = true;
            }
        }
        Dialog::ConfirmPixelFlatten { dont_ask } => {
            let (flatten, keep, back) = (
                tr("pixel.flatten_ask.flatten"),
                tr("pixel.flatten_ask.keep"),
                tr("pixel.flatten_ask.back"),
            );
            if let Some(i) = crate::ui::chrome::message_box_check(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("pixel.flatten_ask.text"),
                &[&flatten, &keep, &back],
                &tr("shelf.dont_ask"),
                dont_ask,
            ) {
                if *dont_ask && i < 2 {
                    app.settings.warnings.pixel_flatten = false;
                    app.settings.save();
                }
                match i {
                    0 => app.finish_pixel_edit_now(),
                    1 => {
                        app.settings.pixel_keep_layers = true;
                        app.settings.save();
                        app.finish_pixel_edit_now();
                    }
                    _ => {}
                }
                close = true;
            }
        }
        Dialog::ConfirmShelfRemove {
            uid,
            name,
            dont_ask,
        } => {
            let (remove, cancel) = (tr("shelf.remove"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box_check(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &trf("shelf.confirm_remove", &[("name", name)]),
                &[&remove, &cancel],
                &tr("shelf.dont_ask"),
                dont_ask,
            ) {
                Some(0) => {
                    if *dont_ask {
                        app.settings.warnings.shelf_remove = false;
                        app.settings.save();
                    }
                    let uid = *uid;
                    crate::ui::shelf_docker::remove_now(app, uid);
                    close = true;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::Export(st) => export_dialog(app, ctx, st, &mut close),
        Dialog::Print(st) => print_dialog(app, ctx, st, &mut close),
        Dialog::PrintMerge(st) => print_merge_dialog(app, ctx, st, &mut close),
        Dialog::GithubOpen(f) => crate::ui::github_dialogs::open_dialog(app, ctx, f, &mut close),
        Dialog::GithubSave(f) => crate::ui::github_dialogs::save_dialog(app, ctx, f, &mut close),
        Dialog::GithubHistory => crate::ui::github_dialogs::history_dialog(app, ctx, &mut close),
        Dialog::CreatePattern { vector } => {
            window(ctx, tr("dialog.create_pattern")).show(ctx, |ui| {
                ui.label(tr("dialog.create_pattern_type"));
                ui.radio_value(vector, true, tr("dialog.create_pattern_vector"))
                    .rich_tip(crate::ui::tips::keyed("dialog.create_pattern_vector"));
                ui.radio_value(vector, false, tr("dialog.create_pattern_bitmap"))
                    .rich_tip(crate::ui::tips::keyed("dialog.create_pattern_bitmap"));
                if ok_cancel(ui, &mut close) {
                    if *vector {
                        app.create_vector_pattern_from_selection();
                    } else {
                        app.create_pattern_from_selection();
                    }
                }
            });
        }
        Dialog::TextToTable(st) => {
            use crate::table::TextSeparator;
            let text = app.selected_text_for_table().unwrap_or_default();
            let mut help = false;
            let mut ok = false;
            window(ctx, tr("dialog.text_to_table")).show(ctx, |ui| {
                ui.label(tr("dialog.text_to_table_separator"));
                for (sep, key) in [
                    (TextSeparator::Commas, "dialog.text_to_table_commas"),
                    (TextSeparator::Tabs, "dialog.text_to_table_tabs"),
                    (TextSeparator::Paragraphs, "dialog.text_to_table_paragraphs"),
                ] {
                    ui.radio_value(&mut st.separator, sep, tr(key))
                        .rich_tip(crate::ui::tips::keyed(key));
                }
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut st.separator,
                        TextSeparator::Custom,
                        tr("dialog.text_to_table_custom"),
                    )
                    .rich_tip(crate::ui::tips::keyed("dialog.text_to_table_custom"));
                    let field = ui
                        .add(egui::TextEdit::singleline(&mut st.custom).desired_width(60.0))
                        .rich_tip(crate::ui::tips::keyed("dialog.text_to_table_custom"));
                    // Typing a separator of one's own chooses it.
                    if field.changed() {
                        st.separator = TextSeparator::Custom;
                    }
                });
                ui.separator();
                ui.label(tr("dialog.text_to_table_rows"));
                let (rows, cols) = st.shape_of(&text);
                ui.label(trf(
                    "dialog.text_to_table_shape",
                    &[("rows", &rows.to_string()), ("cols", &cols.to_string())],
                ));
                let (o, h) = help_ok_cancel(ui, &mut close);
                ok = o;
                help = h;
            });
            if ok {
                let st = st.clone();
                app.convert_text_to_table_with(&st);
            }
            if help {
                app.open_dialog_help();
            }
        }
        Dialog::CreateTable {
            rows,
            cols,
            width,
            height,
        } => {
            let units = app.units;
            let mut help = false;
            window(ctx, tr("dialog.create_table")).show(ctx, |ui| {
                egui::Grid::new("create_table")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        let label = |ui: &mut Ui, key: &str| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(tr(key));
                                },
                            );
                        };
                        label(ui, "dialog.table_rows");
                        ui.add_sized(
                            [120.0, 22.0],
                            crate::ui::field::NumField::new(rows).range(1..=200),
                        )
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.table_rows",
                            "dialog.new_table_rows_desc",
                        ));
                        ui.end_row();
                        label(ui, "dialog.table_columns");
                        ui.add_sized(
                            [120.0, 22.0],
                            crate::ui::field::NumField::new(cols).range(1..=200),
                        )
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.table_columns",
                            "dialog.new_table_columns_desc",
                        ));
                        ui.end_row();
                        for (key, mm) in [
                            ("dialog.height", &mut *height),
                            ("dialog.width", &mut *width),
                        ] {
                            label(ui, key);
                            let mut v = units.from_mm(*mm);
                            if ui
                                .add_sized(
                                    [120.0, 22.0],
                                    crate::ui::field::NumField::new(&mut v)
                                        .speed(0.1)
                                        .max_decimals(3)
                                        .range(units.from_mm(1.0)..=units.from_mm(5000.0))
                                        .suffix(format!(" {}", units.short())),
                                )
                                .rich_tip_with(|| {
                                    crate::ui::tips::pair(key, "dialog.new_table_size_desc")
                                })
                                .changed()
                            {
                                *mm = units.to_mm(v);
                            }
                            ui.end_row();
                        }
                    });
                let (ok, h) = help_ok_cancel(ui, &mut close);
                help = h;
                if ok {
                    app.table_rows = *rows;
                    app.table_cols = *cols;
                    app.table_size = (*width, *height);
                    let page = app.page_rect();
                    let (w, h) = (*width, *height);
                    let c = page.center();
                    let rect =
                        Rect::new(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0);
                    let table = tracedraw_core::Table::new(
                        rect,
                        *rows,
                        *cols,
                        Some(tracedraw_core::Stroke::hairline(Color::BLACK)),
                    );
                    if let Some(id) = app.new_shape(ShapeKind::Table(table)) {
                        app.select(vec![id]);
                    }
                }
            });
            if help {
                app.open_dialog_help();
            }
        }
        Dialog::StretchZones(st) => {
            crate::ui::stretch_zones_dialog::dialog(app, ctx, st, &mut close)
        }
        Dialog::PasteSpecial(st) => {
            if !st.loaded {
                let c = crate::clipboard::read_system();
                st.has_text = c.text.is_some();
                st.is_svg = c.is_svg();
                st.has_image = c.image.is_some();
                st.choice = if app.clipboard.is_some() {
                    0
                } else if st.is_svg {
                    1
                } else if st.has_image {
                    3
                } else {
                    2
                };
                st.loaded = true;
            }
            window(ctx, tr("dialog.paste_special")).show(ctx, |ui| {
                ui.label(tr("dialog.paste_as"));
                let options: [(u8, String, bool); 4] = [
                    (0, tr("dialog.paste_objects"), app.clipboard.is_some()),
                    (1, tr("dialog.paste_svg"), st.is_svg),
                    (2, tr("dialog.paste_text"), st.has_text),
                    (3, tr("dialog.paste_bitmap"), st.has_image),
                ];
                let any = options.iter().any(|(_, _, ok)| *ok);
                for (v, label, ok) in &options {
                    ui.add_enabled_ui(*ok, |ui| {
                        ui.radio_value(&mut st.choice, *v, label);
                    });
                }
                if !any {
                    ui.label(
                        egui::RichText::new(tr("dialog.clipboard_empty")).color(Tokens::text_dim()),
                    );
                }
                if ok_cancel(ui, &mut close) && any {
                    let c = crate::clipboard::read_system();
                    match st.choice {
                        0 => app.paste(),
                        1 => {
                            if let Some(t) = c.text {
                                app.paste_as_svg(&t);
                            }
                        }
                        2 => {
                            if let Some(t) = c.text {
                                app.paste_as_text(&t);
                            }
                        }
                        _ => {
                            if let Some(img) = c.image {
                                app.paste_as_bitmap(img);
                            }
                        }
                    }
                }
            });
        }
        Dialog::Barcode(st) => crate::ui::barcode_wizard::dialog(app, ctx, st, &mut close),
        Dialog::Formula(st) => crate::ui::formula_dialog::dialog(app, ctx, st, &mut close),
        Dialog::TransformEach(st) => crate::ui::transform_each::dialog(app, ctx, st, &mut close),
        Dialog::Flare(st) => crate::ui::flare::dialog(app, ctx, st, &mut close),
        Dialog::Calendar(st) => crate::ui::calendar::dialog(app, ctx, st, &mut close),
        Dialog::Impact(st) => crate::ui::impact::dialog(app, ctx, st, &mut close),
        Dialog::ContactSheet(st) => crate::ui::contact_sheet::dialog(app, ctx, st, &mut close),
        Dialog::Collage(st) => crate::ui::collage::dialog(app, ctx, st, &mut close),
        Dialog::Serials(st) => crate::ui::serials::dialog(app, ctx, st, &mut close),
        Dialog::QrMerge(st) => crate::ui::qr_merge::dialog(app, ctx, st, &mut close),
        Dialog::Chart(st) => crate::ui::chart_dialog::dialog(app, ctx, st, &mut close),
        Dialog::Pins(st) => crate::ui::pins_dialog::dialog(app, ctx, st, &mut close),
        Dialog::CopyProperties(c) => {
            window(ctx, tr("dialog.copy_properties")).show(ctx, |ui| {
                ui.checkbox(&mut c.outline_pen, tr("dialog.copy_outline_pen"));
                ui.checkbox(&mut c.outline_color, tr("dialog.copy_outline_color"));
                ui.checkbox(&mut c.fill, tr("dialog.copy_fill"));
                ui.checkbox(&mut c.text, tr("dialog.copy_text_properties"));
                // The size of the object clicked (#3825).
                ui.checkbox(&mut c.width, tr("dialog.copy_width"));
                ui.checkbox(&mut c.height, tr("dialog.copy_height"));
                // The drop shadow and the effects (#4492).
                ui.checkbox(&mut c.effects, tr("dialog.copy_effects"))
                    .rich_tip(tr("dialog.copy_effects_tip"));
                ui.add_space(6.0);
                if ok_cancel(ui, &mut close) {
                    app.start_copy_properties(*c);
                }
            });
        }
        Dialog::ConvertToBitmap(o) => {
            window(ctx, tr("dialog.convert_to_bitmap")).show(ctx, |ui| {
                convert_fields(app, ui, o);
                if ok_cancel(ui, &mut close) {
                    app.convert_to_bitmap_with(o);
                }
            });
        }
        Dialog::StraightenImage(st) => {
            crate::ui::straighten_dialog::straighten_dialog(app, ctx, st, &mut close)
        }
        Dialog::Resample(st) => {
            let mut apply = false;
            window(ctx, tr("dialog.resample")).show(ctx, |ui| {
                use crate::ui::field::NumField;
                egui::Grid::new("resample_grid")
                    .num_columns(3)
                    .min_col_width(96.0)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("");
                        ui.label(tr("resample.width"));
                        ui.label(tr("resample.height"));
                        ui.end_row();
                        ui.label(tr("resample.pixels_row"));
                        let (mut w, mut h) = (st.w as f64, st.h as f64);
                        if ui
                            .add(
                                NumField::new(&mut w)
                                    .range(1.0..=20000.0)
                                    .fixed_decimals(0)
                                    .suffix(" px")
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.width",
                                "resample.width_px_desc",
                            ))
                            .changed()
                        {
                            st.set_w(w.round() as u32);
                        }
                        if ui
                            .add(
                                NumField::new(&mut h)
                                    .range(1.0..=20000.0)
                                    .fixed_decimals(0)
                                    .suffix(" px")
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.height",
                                "resample.height_px_desc",
                            ))
                            .changed()
                        {
                            st.set_h(h.round() as u32);
                        }
                        ui.end_row();
                        ui.label(tr("resample.percent_row"));
                        let (mut px, mut py) = st.percent();
                        let cx = ui
                            .add(
                                NumField::new(&mut px)
                                    .range(0.1..=10000.0)
                                    .fixed_decimals(1)
                                    .suffix(" %")
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.width",
                                "resample.width_pct_desc",
                            ))
                            .changed();
                        let cy = ui
                            .add(
                                NumField::new(&mut py)
                                    .range(0.1..=10000.0)
                                    .fixed_decimals(1)
                                    .suffix(" %")
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.height",
                                "resample.height_pct_desc",
                            ))
                            .changed();
                        if cx {
                            st.set_percent(px, if st.keep_aspect { px } else { py });
                        } else if cy {
                            if st.keep_aspect {
                                st.set_percent(py, py);
                            } else {
                                st.set_percent(px, py);
                            }
                        }
                        ui.end_row();
                        ui.label(tr("dialog.resolution"));
                        let mut dpi = st.dpi();
                        if ui
                            .add(
                                NumField::new(&mut dpi)
                                    .range(1.0..=4800.0)
                                    .fixed_decimals(0)
                                    .suffix(" dpi")
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.resolution",
                                "resample.dpi_desc",
                            ))
                            .changed()
                        {
                            st.set_dpi(dpi);
                        }
                        ui.end_row();
                        // The size on the page, in the unit chosen below (#3138).
                        ui.label(tr("resample.size_row"));
                        let u = st.unit;
                        let suffix = format!(" {}", u.label());
                        let (mut sw, mut sh) = (u.from_mm(st.size_to.0), u.from_mm(st.size_to.1));
                        if ui
                            .add(
                                NumField::new(&mut sw)
                                    .range(0.001..=1.0e7)
                                    .fixed_decimals(2)
                                    .suffix(&suffix)
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.width",
                                "resample.size_w_desc",
                            ))
                            .changed()
                        {
                            st.set_size_w(u.to_mm(sw));
                        }
                        if ui
                            .add(
                                NumField::new(&mut sh)
                                    .range(0.001..=1.0e7)
                                    .fixed_decimals(2)
                                    .suffix(&suffix)
                                    .width(90.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "resample.height",
                                "resample.size_h_desc",
                            ))
                            .changed()
                        {
                            st.set_size_h(u.to_mm(sh));
                        }
                        ui.end_row();
                    });
                ui.horizontal(|ui| {
                    ui.label(tr("resample.units"));
                    crate::ui::keynav::ComboBox::from_id_salt("resample_units")
                        .selected_text(st.unit.label())
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            for u in crate::app::Units::ALL {
                                ui.selectable_value(&mut st.unit, u, u.label());
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::keyed("resample.units"));
                    ui.label(tr("resample.fit_to"));
                    let mut papers = vec![(tr("resample.fit_page"), app.page_size())];
                    let presets = paper_presets();
                    for name in FAVOURITE_PAPERS {
                        if let Some((_, size)) = presets.iter().find(|(n, _)| *n == name) {
                            papers.push((name.to_string(), *size));
                        }
                    }
                    // The paper chosen shows in the list while the size
                    // is still the one it gave (#4880).
                    let same = |a: (f64, f64), b: (f64, f64)| {
                        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
                    };
                    let chosen = st.fitted_paper().and_then(|p| {
                        papers
                            .iter()
                            .position(|(_, size)| same((size.width, size.height), p))
                    });
                    let shown = chosen
                        .map(|i| papers[i].0.clone())
                        .unwrap_or_else(|| tr("resample.fit_pick"));
                    crate::ui::keynav::ComboBox::from_id_salt("resample_fit")
                        .selected_text(shown)
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for (i, (name, size)) in papers.iter().enumerate() {
                                if ui.selectable_label(chosen == Some(i), name).clicked() {
                                    st.fit_paper((size.width, size.height));
                                }
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::keyed("resample.fit_to"));
                });
                // Back to the first settings; the ones kept from the last
                // time are forgotten (#4184).
                if ui
                    .ibutton("dialog.reset")
                    .rich_tip(crate::ui::tips::pair("dialog.reset", "resample.reset_tip"))
                    .clicked()
                {
                    let mut fresh = crate::resample::ResampleState::new(st.orig, st.size_mm);
                    fresh.unit = st.unit;
                    *st = fresh;
                    app.settings.resample_last = None;
                    app.settings.save();
                }
                ui.checkbox(&mut st.keep_aspect, tr("resample.keep_aspect"))
                    .rich_tip(crate::ui::tips::pair(
                        "resample.keep_aspect",
                        "dialog.keep_aspect_desc",
                    ));
                ui.horizontal(|ui| {
                    ui.label(tr("resample.method"));
                    crate::ui::keynav::ComboBox::from_id_salt("resample_method")
                        .selected_text(tr(st.method.key()))
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for m in crate::resample::Method::ALL {
                                ui.selectable_value(&mut st.method, m, tr(m.key()))
                                    .rich_tip_with(|| {
                                        crate::ui::tips::pair(m.key(), &format!("{}_tip", m.key()))
                                    });
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::keyed("resample.method"));
                });
                ui.label(
                    egui::RichText::new(tr(&format!("{}_tip", st.method.key())))
                        .color(Tokens::text_dim())
                        .size(11.0),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(trf(
                        "resample.sizes",
                        &[
                            ("ow", &st.orig.0.to_string()),
                            ("oh", &st.orig.1.to_string()),
                            ("w", &st.w.to_string()),
                            ("h", &st.h.to_string()),
                            ("mb", &format!("{:.1}", st.bytes() as f64 / 1_048_576.0)),
                        ],
                    ))
                    .color(Tokens::text_dim())
                    .size(11.0),
                );
                resample_file_section(app, ui, st);
                apply = ok_cancel(ui, &mut close);
            });
            if apply {
                let st = st.clone();
                app.resample_bitmaps(&st);
            }
        }
        Dialog::InflateBitmap(st) => {
            window(ctx, tr("dialog.inflate_bitmap")).show(ctx, |ui| {
                inflate_fields(ui, st);
                if ok_cancel(ui, &mut close) {
                    app.inflate_bitmaps_by(st.pw, st.ph);
                }
            });
        }
        Dialog::Trace(st) => crate::ui::trace_dialog::trace_dialog(app, ctx, st, &mut close),
        Dialog::NewFromTemplate(st) => crate::ui::template_dialog::dialog(app, ctx, st, &mut close),
        Dialog::Effect(st) => crate::ui::effect_dialog::effect_dialog(app, ctx, st, &mut close),
        Dialog::TextTabs | Dialog::TextColumns | Dialog::TextBullets | Dialog::TextDropCap => {
            paragraph_dialog(app, ctx, &dialog, &mut close)
        }
        Dialog::ChangeCase(mode) => {
            let title = tr("menu.text.change_case");
            let title = title.trim_end_matches(['.', '\u{2026}']).to_string();
            let mut apply = false;
            window(ctx, title).show(ctx, |ui| {
                use crate::ops2::CaseMode;
                let modes = [
                    ("menu.text.case_sentence", CaseMode::Sentence),
                    ("menu.text.case_lower", CaseMode::Lower),
                    ("menu.text.case_upper", CaseMode::Upper),
                    ("menu.text.case_title", CaseMode::Title),
                    ("menu.text.case_toggle", CaseMode::Toggle),
                ];
                let mut ids = Vec::with_capacity(modes.len());
                for (key, m) in modes {
                    let r = ui
                        .radio_value(mode, m, tr(key))
                        .rich_tip_with(|| crate::ui::tips::keyed(key));
                    ids.push(r.id);
                }
                case_radio_keys(ui, &ids, mode, &modes.map(|(_, m)| m));
                ui.add_space(8.0);
                apply = ok_cancel(ui, &mut close);
            });
            if apply {
                app.change_case(*mode);
            }
        }
        Dialog::TextStatistics => {
            window(ctx, tr("dialog.text_statistics")).show(ctx, |ui| {
                let shapes = if app.selection.is_empty() {
                    app.doc()
                        .page(app.page)
                        .map(|p| {
                            p.layers
                                .iter()
                                .flat_map(|l| l.shapes.clone())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                } else {
                    app.selected_shapes()
                };
                let (mut objects, mut chars, mut words, mut lines, mut fonts) =
                    (0, 0, 0, 0, std::collections::BTreeSet::new());
                for s in &shapes {
                    if let ShapeKind::Text { spans, .. } = &s.kind {
                        objects += 1;
                        let t: String = spans.iter().map(|x| x.text.as_str()).collect();
                        chars += t.chars().count();
                        words += t.split_whitespace().count();
                        lines += t.lines().count().max(1);
                        for sp in spans {
                            fonts.insert(sp.font_family.clone());
                        }
                    }
                }
                ui.label(trf("dialog.stats_objects", &[("n", &objects.to_string())]));
                ui.label(trf("dialog.stats_lines", &[("n", &lines.to_string())]));
                ui.label(trf("dialog.stats_words", &[("n", &words.to_string())]));
                ui.label(trf("dialog.stats_chars", &[("n", &chars.to_string())]));
                ui.label(trf(
                    "dialog.stats_fonts",
                    &[("n", &fonts.iter().cloned().collect::<Vec<_>>().join(", "))],
                ));
                if crate::ui::chrome::button_row(ui, &[&tr("dialog.close")], false).is_some() {
                    close = true;
                }
            });
        }
        Dialog::WritingTools(st) => crate::ui::writing_tools::dialog(app, ctx, st, &mut close),
        Dialog::CustomHyphens(st) => {
            crate::ui::writing_tools::custom_hyphens_dialog(app, ctx, st, &mut close)
        }
        Dialog::Encode(st) => encode_dialog(app, ctx, st, &mut close),
        Dialog::PictureCaptions(st) => crate::captions::dialog(app, ctx, st, &mut close),
        Dialog::ScaleKnown(st) => crate::scale_known::dialog(app, ctx, st, &mut close),
        Dialog::TableShapes(st) => crate::table_shapes::dialog(app, ctx, st, &mut close),
        Dialog::AiTurn(st) => crate::ai_photo::turn_dialog(app, ctx, st, &mut close),
        Dialog::AiSketch(st) => crate::ai_photo::sketch_dialog(app, ctx, st, &mut close),
        Dialog::AiRemove(st) => crate::ai_photo::remove_dialog(app, ctx, st, &mut close),
        Dialog::AiEditArea(st) => crate::ai_photo::edit_area_dialog(app, ctx, st, &mut close),
        Dialog::BorderGrommet(st) => border_grommet_dialog(app, ctx, st, &mut close),
        Dialog::ConvertColors(st) => crate::ui::convert_colors::dialog(app, ctx, st, &mut close),
        Dialog::Recolor(st) => crate::ui::recolor::dialog(app, ctx, st, &mut close),
        Dialog::ReplaceColor(st) => crate::ui::replace_color::dialog(app, ctx, st, &mut close),
        Dialog::ColorManagement(st) => {
            crate::ui::color_management::dialog(app, ctx, st, &mut close)
        }
        Dialog::FontManager(st) => font_manager_dialog(app, ctx, st, &mut close),
        Dialog::TraceCut(st) => crate::ui::tracecut::dialog(app, ctx, st, &mut close),
        Dialog::PaletteEditor(st) => crate::ui::palette_editor::dialog(app, ctx, st, &mut close),
        Dialog::PictureColors(st) => crate::ui::picture_colors::dialog(app, ctx, st, &mut close),
        Dialog::ConfirmResetPalette => {
            let (reset, cancel) = (tr("palette.reset"), tr("dialog.cancel"));
            match crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Question,
                &tr("palette.reset_question"),
                &[&reset, &cancel],
            ) {
                Some(0) => {
                    if app.has_document() {
                        app.reset_document_palette();
                    }
                    close = true;
                }
                Some(_) => close = true,
                None => {}
            }
        }
        Dialog::NewDocument(st) => {
            crate::new_document::new_document_dialog(app, ctx, st, &mut close)
        }
        Dialog::PixelFiles(st) => crate::ui::pixel_lotc::dialog(app, ctx, st, &mut close),
        Dialog::PageNumberSettings => {
            window(ctx, tr("dialog.page_number_settings")).show(ctx, |ui| {
                let pn = &mut app.page_numbers;
                egui::Grid::new("page_number_settings")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label(tr("dialog.start_at"));
                        ui.add(
                            crate::ui::field::NumField::new(&mut pn.start_at).range(-999..=9999),
                        )
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.start_at",
                            "dialog.pn_start_desc",
                        ));
                        ui.end_row();
                        ui.label(tr("dialog.pn_first_page"));
                        ui.add(crate::ui::field::NumField::new(&mut pn.first_page).range(1..=9999))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.pn_first_page",
                                "dialog.pn_first_page_desc",
                            ));
                        ui.end_row();
                        // Pages left without a number, the numbering going
                        // on after them (#3789).
                        ui.label(tr("dialog.pn_skip_last"));
                        ui.add(crate::ui::field::NumField::new(&mut pn.skip_last).range(0..=9999))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.pn_skip_last",
                                "dialog.pn_skip_last_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.pn_skip"));
                        ui.text_edit_singleline(&mut pn.skip)
                            .rich_tip(crate::ui::tips::pair("dialog.pn_skip", "dialog.pn_skip_desc"));
                        ui.end_row();
                        ui.label(tr("dialog.prefix"));
                        ui.text_edit_singleline(&mut pn.prefix)
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.prefix",
                                "dialog.pn_prefix_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.suffix"));
                        ui.text_edit_singleline(&mut pn.suffix)
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.suffix",
                                "dialog.pn_suffix_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.number_style"));
                        let styles = [
                            tr("dialog.style_arabic"),
                            tr("dialog.style_roman_upper"),
                            tr("dialog.style_roman_lower"),
                            tr("dialog.style_alpha_upper"),
                            tr("dialog.style_alpha_lower"),
                        ];
                        crate::ui::keynav::ComboBox::from_id_salt("pn_style")
                            .selected_text(styles[(pn.style as usize).min(4)].clone())
                            .show_ui(ui, |ui| {
                                for (i, s) in styles.iter().enumerate() {
                                    ui.selectable_value(&mut pn.style, i as u8, s);
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.number_style",
                                "dialog.pn_style_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.page_number_position"));
                        let positions = [
                            tr("dialog.pos_bottom_center"),
                            tr("dialog.pos_bottom_outer"),
                            tr("dialog.pos_top_center"),
                            tr("dialog.pos_top_outer"),
                        ];
                        crate::ui::keynav::ComboBox::from_id_salt("pn_pos")
                            .selected_text(positions[(pn.position as usize).min(3)].clone())
                            .show_ui(ui, |ui| {
                                for (i, s) in positions.iter().enumerate() {
                                    ui.selectable_value(&mut pn.position, i as u8, s);
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.page_number_position",
                                "dialog.pn_position_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.size"));
                        ui.add(
                            crate::ui::field::NumField::new(&mut pn.size_pt)
                                .range(4.0..=200.0)
                                .suffix(" pt"),
                        )
                        .rich_tip(crate::ui::tips::pair("dialog.size", "dialog.pn_size_desc"));
                        ui.end_row();
                    });
                ui.label(
                    egui::RichText::new({
                        let f = pn.first_page.max(1) - 1;
                        format!("{}  {}", pn.label(f), pn.label(f + 1))
                    })
                    .color(Tokens::text_dim()),
                );
                if crate::ui::chrome::button_row(ui, &[&tr("dialog.close")], false).is_some() {
                    close = true;
                }
            });
        }
        Dialog::About => crate::ui::about::about_dialog(app, ctx, &mut close),
        Dialog::Benchmark => crate::ui::benchmark::dialog(app, ctx, &mut close),
        Dialog::Plugins => crate::plugins::manager(app, ctx, &mut close),
        Dialog::SizesAreas(tab) => crate::ui::sizes::dialog(app, ctx, tab, &mut close),
        Dialog::WebNotice => {
            let text = format!("{}\n\n{}", tr("web.notice_title"), tr("web.notice_text"));
            desktop_app_message(app, ctx, &text, &mut close);
        }
        Dialog::StorageRefused(r) => {
            let text = crate::storage_full::message(*r);
            if crate::ui::chrome::message_box(
                ctx,
                crate::ui::chrome::MessageIcon::Info,
                &text,
                &[&tr("dialog.ok")],
            )
            .is_some()
            {
                close = true;
            }
        }
        Dialog::MacrosDesktopOnly => {
            let text = format!(
                "{}\n\n{}",
                tr("macros.desktop_only"),
                tr("macros.desktop_only_text")
            );
            desktop_app_message(app, ctx, &text, &mut close);
        }
    }
    // A dialog's close button closes it like Esc.
    if crate::ui::chrome::take_close_request(ctx) {
        close = true;
    }
    if close {
        end_object_size_preview(app);
        app.end_edit_fill_preview();
        app.end_outline_pen_preview();
        app.end_recolor_preview();
        app.end_pins_preview();
    }
    // A closing dialog may have opened the next one (the next unsaved
    // drawing's question); keep that.
    if !close {
        app.dialog = dialog;
    }
}

/// Inches to millimetres.
fn inch(w: f64, h: f64) -> Size {
    Size::new(w * 25.4, h * 25.4)
}

/// Screen pixels (96 per inch) to millimetres.
fn px(w: f64, h: f64) -> Size {
    Size::new(w * 25.4 / 96.0, h * 25.4 / 96.0)
}

/// Centimetres to millimetres.
fn cm(w: f64, h: f64) -> Size {
    Size::new(w * 10.0, h * 10.0)
}

/// The sizes listed first in every page size list, the most used ones.
pub const FAVOURITE_PAPERS: [&str; 5] = ["A4", "Letter", "A5", "A3", "Legal"];

/// The page size presets under their group headings (i18n keys), in the
/// order the page size lists show them. No two presets share a size in
/// either orientation, so a page's size always finds one name. The names
/// of the presets that came first (A4 ... Square 1080) are kept: saved
/// New Document settings refer to them.
pub fn paper_preset_groups() -> Vec<(&'static str, Vec<(&'static str, Size)>)> {
    use tracedraw_core::document::paper;
    vec![
        (
            "paper.group_iso_a",
            vec![
                ("A0", Size::new(841.0, 1189.0)),
                ("A1", Size::new(594.0, 841.0)),
                ("A2", Size::new(420.0, 594.0)),
                ("A3", paper::A3),
                ("A4", paper::A4),
                ("A5", Size::new(148.0, 210.0)),
                ("A6", Size::new(105.0, 148.0)),
                ("A7", Size::new(74.0, 105.0)),
                ("RA2", Size::new(430.0, 610.0)),
                ("RA3", Size::new(305.0, 430.0)),
                ("RA4", Size::new(215.0, 305.0)),
                ("SRA2", Size::new(450.0, 640.0)),
                ("SRA3", Size::new(320.0, 450.0)),
                ("SRA4", Size::new(225.0, 320.0)),
                ("F4", Size::new(210.0, 330.0)),
            ],
        ),
        (
            "paper.group_iso_b",
            vec![
                ("B0", Size::new(1000.0, 1414.0)),
                ("B1", Size::new(707.0, 1000.0)),
                ("B2", Size::new(500.0, 707.0)),
                ("B3", Size::new(353.0, 500.0)),
                ("B4", Size::new(250.0, 353.0)),
                ("B5", Size::new(176.0, 250.0)),
                ("B6", Size::new(125.0, 176.0)),
                ("B0 (JIS)", Size::new(1030.0, 1456.0)),
                ("B1 (JIS)", Size::new(728.0, 1030.0)),
                ("B2 (JIS)", Size::new(515.0, 728.0)),
                ("B3 (JIS)", Size::new(364.0, 515.0)),
                ("B4 (JIS)", Size::new(257.0, 364.0)),
                ("B5 (JIS)", Size::new(182.0, 257.0)),
                ("B6 (JIS)", Size::new(128.0, 182.0)),
            ],
        ),
        (
            "paper.group_north_america",
            vec![
                ("Letter", paper::LETTER),
                ("Legal", Size::new(215.9, 355.6)),
                ("Tabloid", Size::new(279.4, 431.8)),
                ("Executive", inch(7.25, 10.5)),
                ("Half Letter", inch(5.5, 8.5)),
                ("Government Letter", inch(8.0, 10.5)),
                ("ANSI C", inch(17.0, 22.0)),
                ("ANSI D", inch(22.0, 34.0)),
                ("ANSI E", inch(34.0, 44.0)),
                ("Arch A", inch(9.0, 12.0)),
                ("Arch B", inch(12.0, 18.0)),
                ("Arch C", inch(18.0, 24.0)),
                ("Arch D", inch(24.0, 36.0)),
                ("Fanfold", inch(14.875, 11.0)),
                ("German Fanfold", inch(8.5, 12.0)),
            ],
        ),
        (
            "paper.group_print_shop",
            vec![
                ("Ofício 2", Size::new(216.0, 330.0)),
                ("2A 64x88 cm", cm(64.0, 88.0)),
                ("BB 66x96 cm", cm(66.0, 96.0)),
                ("AA 76x112 cm", cm(76.0, 112.0)),
                ("Flyer 15x21 cm", cm(15.0, 21.0)),
                ("Flyer 10x14 cm", cm(10.0, 14.0)),
                ("Folder 30x21 cm", cm(30.0, 21.0)),
                ("Menu 23x33 cm", cm(23.0, 33.0)),
                ("Sticker 5x5 cm", cm(5.0, 5.0)),
                ("Sticker 10x10 cm", cm(10.0, 10.0)),
            ],
        ),
        (
            "paper.group_posters",
            vec![
                ("Poster 30x40 cm", cm(30.0, 40.0)),
                ("Poster 50x70 cm", cm(50.0, 70.0)),
                ("Poster 70x100 cm", cm(70.0, 100.0)),
                ("Banner 60x90 cm", cm(60.0, 90.0)),
                ("Banner 90x120 cm", cm(90.0, 120.0)),
                ("Banner 100x200 cm", cm(100.0, 200.0)),
                ("Roll-up 85x200 cm", cm(85.0, 200.0)),
            ],
        ),
        (
            "paper.group_envelopes",
            vec![
                ("DL", Size::new(110.0, 220.0)),
                ("C3", Size::new(324.0, 458.0)),
                ("C4", Size::new(229.0, 324.0)),
                ("C5", Size::new(162.0, 229.0)),
                ("C6", Size::new(114.0, 162.0)),
                ("Envelope #9", inch(3.875, 8.875)),
                ("Envelope #10", inch(4.125, 9.5)),
                ("Envelope #11", inch(4.5, 10.375)),
                ("Envelope #12", inch(4.75, 11.0)),
                ("Envelope #14", inch(5.0, 11.5)),
                ("Envelope Monarch", inch(3.875, 7.5)),
                ("Envelope 11.4x22.9 cm", cm(11.4, 22.9)),
                ("Envelope 24x34 cm", cm(24.0, 34.0)),
            ],
        ),
        (
            "paper.group_cards",
            vec![
                ("Business card", Size::new(90.0, 50.0)),
                ("Business card 85x55 mm", Size::new(85.0, 55.0)),
                ("Business card 3.5x2 in", inch(3.5, 2.0)),
                ("Business card 91x55 mm", Size::new(91.0, 55.0)),
                ("ID card", Size::new(85.6, 53.98)),
                ("Postcard 4.25x6 in", inch(4.25, 6.0)),
                ("Postcard 6x9 in", inch(6.0, 9.0)),
                ("Postcard 100x148 mm", Size::new(100.0, 148.0)),
                ("Double postcard 200x148 mm", Size::new(200.0, 148.0)),
            ],
        ),
        (
            "paper.group_photo",
            vec![
                ("Photo 3.5x5 in", inch(3.5, 5.0)),
                ("Photo 4x6 in", inch(4.0, 6.0)),
                ("Photo 5x7 in", inch(5.0, 7.0)),
                ("Photo 8x10 in", inch(8.0, 10.0)),
                ("Photo 10x15 cm", cm(10.0, 15.0)),
                ("Photo 13x18 cm", cm(13.0, 18.0)),
                ("Photo 20x30 cm", cm(20.0, 30.0)),
            ],
        ),
        (
            "paper.group_screen",
            vec![
                ("Web 1280x720", px(1280.0, 720.0)),
                ("Web 1366x768", px(1366.0, 768.0)),
                ("Web 1920x1080", px(1920.0, 1080.0)),
                ("Web 2560x1440", px(2560.0, 1440.0)),
                ("4K 3840x2160", px(3840.0, 2160.0)),
                ("Web page 960x960", px(960.0, 960.0)),
                ("Square 1080", px(1080.0, 1080.0)),
                ("Social post 1080x1350", px(1080.0, 1350.0)),
                ("Social cover 820x312", px(820.0, 312.0)),
                ("Social banner 1500x500", px(1500.0, 500.0)),
                ("Slide 16:9", inch(10.0, 5.625)),
                ("Slide 4:3", inch(10.0, 7.5)),
            ],
        ),
        (
            "paper.group_web_ads",
            vec![
                ("Ad 120x60", px(120.0, 60.0)),
                ("Ad 120x90", px(120.0, 90.0)),
                ("Ad 125x125", px(125.0, 125.0)),
                ("Ad 250x250", px(250.0, 250.0)),
                ("Ad 468x60", px(468.0, 60.0)),
                ("Skyscraper 120x600", px(120.0, 600.0)),
                ("Wide skyscraper 160x600", px(160.0, 600.0)),
                ("Medium rectangle 300x250", px(300.0, 250.0)),
                ("Large rectangle 336x280", px(336.0, 280.0)),
                ("Leaderboard 728x90", px(728.0, 90.0)),
                ("Billboard 970x250", px(970.0, 250.0)),
            ],
        ),
    ]
}

/// Every built-in page size preset, in list order.
pub fn paper_presets() -> Vec<(&'static str, Size)> {
    paper_preset_groups()
        .into_iter()
        .flat_map(|(_, sizes)| sizes)
        .collect()
}

/// The sizes are the same in either orientation (to 0.05 mm).
fn same_size(a: Size, b: Size) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() < 0.05;
    (close(a.width, b.width) && close(a.height, b.height))
        || (close(a.width, b.height) && close(a.height, b.width))
}

/// The Page Size dialog as it opens: the current page's size, and Apply
/// to all pages as it was last left, off until it is ticked (#2696).
pub fn page_size_dialog(app: &App) -> Dialog {
    let s = app.page_size();
    Dialog::PageSize {
        width: s.width,
        height: s.height,
        all_pages: app.settings.page_size_all,
    }
}

/// The Object Size dialog as it opens: the size of the selection, and
/// the lock as the property bar has it (#3799).
pub fn object_size_dialog(app: &App) -> Option<Dialog> {
    let b = app.selection_bounds()?;
    Some(Dialog::ObjectSize {
        width: b.width(),
        height: b.height(),
        locked: app.scale_locked,
        fresh: true,
    })
}

thread_local! {
    /// The size the Object Size box shows on the selection meanwhile
    /// (#3799).
    static OBJECT_SIZE_SHOWN: std::cell::Cell<Option<(f64, f64)>> =
        const { std::cell::Cell::new(None) };
}

/// With "Show on the selection" ticked, the Object Size box's width and
/// height go onto the selection as they are typed, as a preview that OK
/// keeps as one step and Cancel takes back (#3799); unticked, the
/// selection keeps its size until OK.
pub fn object_size_live(app: &mut App, width: f64, height: f64, live: bool) {
    let shown = OBJECT_SIZE_SHOWN.with(|c| c.get());
    if !live {
        end_object_size_preview(app);
        return;
    }
    if shown == Some((width, height)) {
        return;
    }
    end_object_size_preview(app);
    app.engine.begin_preview();
    // The lock stays as the bar has it until OK.
    let locked = app.scale_locked;
    apply_object_size(app, width, height, locked);
    app.scale_locked = locked;
    OBJECT_SIZE_SHOWN.with(|c| c.set(Some((width, height))));
}

/// Take back the size the Object Size box shows on the selection.
pub fn end_object_size_preview(app: &mut App) {
    if OBJECT_SIZE_SHOWN.with(|c| c.take()).is_some() {
        app.engine.withdraw_preview();
    }
}

/// The Object Size box's OK: what it shows kept as one step, else the
/// size applied.
pub fn object_size_ok(app: &mut App, width: f64, height: f64, locked: bool) {
    if OBJECT_SIZE_SHOWN.with(|c| c.get()) == Some((width, height)) {
        OBJECT_SIZE_SHOWN.with(|c| c.set(None));
        app.engine.keep_preview();
        app.scale_locked = locked;
    } else {
        end_object_size_preview(app);
        apply_object_size(app, width, height, locked);
    }
}

/// The Object Size dialog's OK: the selection stretched to `width` x
/// `height` about the property bar's reference point, as typing the size
/// on the bar does; the lock is kept for the bar too.
pub fn apply_object_size(app: &mut App, width: f64, height: f64, locked: bool) {
    app.scale_locked = locked;
    let Some(b) = app.selection_bounds() else {
        return;
    };
    let refp = crate::ui::propbar::origin_point(b, app.object_origin);
    let to = (width.max(0.001), height.max(0.001));
    if let Some((sx, sy)) = crate::ui::propbar::size_scale((b.width(), b.height()), to) {
        app.transform_selection(
            tracedraw_core::geometry::Affine::translate(refp.to_vec2())
                * tracedraw_core::geometry::Affine::scale_non_uniform(sx, sy)
                * tracedraw_core::geometry::Affine::translate(-refp.to_vec2()),
        );
    }
}

/// The Page Size dialog's OK: resizes the current page, or every page
/// when Apply to all pages is ticked, and remembers that choice for the
/// next time the dialog opens and for the page bar (#2696).
pub fn apply_page_size(app: &mut App, size: Size, all_pages: bool) {
    app.settings.page_size_all = all_pages;
    let size = Size::new(size.width.max(1.0), size.height.max(1.0));
    let pages: Vec<_> = if all_pages {
        app.doc().pages.iter().map(|p| p.id).collect()
    } else {
        vec![app.page]
    };
    app.resize_pages_about_centre(&pages, size, "Page Size");
    app.fit_pending = true;
}

/// The name of the preset a page of `size` matches, the user's saved
/// sizes first, or None (a custom size).
pub fn paper_name(size: Size, saved: &[crate::settings::PageSizePreset]) -> Option<String> {
    saved
        .iter()
        .find(|p| same_size(Size::new(p.width_mm, p.height_mm), size))
        .map(|p| p.name.clone())
        .or_else(|| {
            paper_presets()
                .into_iter()
                .find(|(_, s)| same_size(*s, size))
                .map(|(n, _)| n.to_string())
        })
}

/// The page size presets as a dropdown's rows: the favourites, the
/// user's saved sizes, then every group under its heading; `ticked`
/// names the row shown selected. Returns the clicked one.
pub fn paper_preset_menu(
    ui: &mut Ui,
    ticked: &str,
    saved: &[crate::settings::PageSizePreset],
) -> Option<(String, Size)> {
    let mut pick = None;
    let groups = paper_preset_groups();
    let heading = |ui: &mut Ui, key: &str| {
        ui.label(
            egui::RichText::new(tr(key))
                .small()
                .color(Tokens::text_dim()),
        );
    };
    let mut row = |ui: &mut Ui, n: &str, s: Size| {
        if ui.selectable_label(ticked == n, n).clicked() {
            pick = Some((n.to_string(), s));
        }
    };
    for fav in FAVOURITE_PAPERS {
        if let Some(s) = groups
            .iter()
            .flat_map(|(_, sizes)| sizes)
            .find(|(n, _)| *n == fav)
            .map(|(_, s)| *s)
        {
            row(ui, fav, s);
        }
    }
    if !saved.is_empty() {
        ui.separator();
        heading(ui, "paper.group_saved");
        for p in saved {
            row(ui, &p.name, Size::new(p.width_mm, p.height_mm));
        }
    }
    for (group, sizes) in &groups {
        ui.separator();
        heading(ui, group);
        for (n, s) in sizes {
            row(ui, n, *s);
        }
    }
    pick
}

/// A QR code as one path: the outlines of its dark modules.
pub(crate) fn qr_path(text: &str, size_mm: f64) -> Result<tracedraw_core::BezPath, String> {
    qr_path_at(text, size_mm, 0)
}

/// [`qr_path`] at least at QR code version `min_version` (0 for the
/// smallest that holds the text), as a merge makes every record's code
/// (#4585).
pub(crate) fn qr_path_at(
    text: &str,
    size_mm: f64,
    min_version: u8,
) -> Result<tracedraw_core::BezPath, String> {
    if text.trim().is_empty() {
        return Err(tr("dialog.qr_empty"));
    }
    let g = crate::qr::code_modules(&tracedraw_core::QrCode {
        symbol: tracedraw_core::QrSymbol::Qr,
        kind: tracedraw_core::QrKind::Text,
        fields: vec![text.to_string()],
        min_version,
        ..Default::default()
    })?;
    let module = size_mm / g.cols.max(1) as f64;
    // The dark pixels as outlines with a node only where they turn, not
    // a square of four nodes for each pixel (#4398).
    Ok(crate::qr::grid_outline(
        g.cols,
        g.rows,
        &g.dark,
        module,
        tracedraw_core::geometry::Point::new(0.0, size_mm),
    ))
}

// ----- Options ---------------------------------------------------------------

/// Label sheet presets: (name, sheet size, columns, rows, label size,
/// left/top margin, horizontal/vertical pitch), all in millimetres.
const LABEL_PRESETS: [(&str, Size, u32, u32, Size, f64, f64, f64, f64); 4] = [
    (
        "A4 3 x 7 (63.5 x 38.1 mm)",
        Size::new(210.0, 297.0),
        3,
        7,
        Size::new(63.5, 38.1),
        7.2,
        15.1,
        66.0,
        38.1,
    ),
    (
        "A4 2 x 4 (99.1 x 67.7 mm)",
        Size::new(210.0, 297.0),
        2,
        4,
        Size::new(99.1, 67.7),
        4.7,
        13.1,
        101.6,
        67.7,
    ),
    (
        "A4 2 x 8 (99.1 x 33.9 mm)",
        Size::new(210.0, 297.0),
        2,
        8,
        Size::new(99.1, 33.9),
        4.7,
        12.9,
        101.6,
        33.9,
    ),
    (
        "Letter 3 x 10 (66.7 x 25.4 mm)",
        Size::new(215.9, 279.4),
        3,
        10,
        Size::new(66.7, 25.4),
        4.8,
        12.7,
        69.9,
        25.4,
    ),
];

/// Saves the page size under `name` (replacing a saved size of that
/// name) so every page size list offers it.
pub(crate) fn save_page_size(app: &mut App, name: &str, size: Size) {
    let preset = crate::settings::PageSizePreset {
        name: name.to_string(),
        width_mm: size.width,
        height_mm: size.height,
    };
    match app.settings.page_sizes.iter_mut().find(|p| p.name == name) {
        Some(p) => *p = preset,
        None => app.settings.page_sizes.push(preset),
    }
    app.save_settings();
}

/// Forgets the saved page size `name`.
pub(crate) fn delete_page_size(app: &mut App, name: &str) {
    app.settings.page_sizes.retain(|p| p.name != name);
    app.save_settings();
}

/// Document Setup > Page Size, laid out.
pub(crate) fn page_size_page(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.radio_value(
            &mut app.options_labels,
            false,
            tr("options.page_size_radio"),
        )
        .rich_tip(crate::ui::tips::pair(
            "options.page_size_radio",
            "options.page_size_radio_tip",
        ));
        ui.radio_value(&mut app.options_labels, true, tr("options.label_presets"))
            .rich_tip(crate::ui::tips::pair(
                "options.label_presets",
                "options.label_presets_tip",
            ));
    });
    ui.add_space(4.0);
    if app.options_labels {
        ui.label(tr("options.size_and_orientation"));
        ui.separator();
        ui.label(
            egui::RichText::new(tr("options.label_hint"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        ui.add_space(4.0);
        crate::ui::keynav::ComboBox::from_id_salt("label_preset")
            .selected_text(LABEL_PRESETS[app.options_label_index.min(3)].0)
            .width(260.0)
            .show_ui(ui, |ui| {
                for (i, p) in LABEL_PRESETS.iter().enumerate() {
                    ui.selectable_value(&mut app.options_label_index, i, p.0);
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "options.label_presets",
                "options.label_preset_tip",
            ));
        if ui
            .ibutton("options.apply_labels")
            .rich_tip(crate::ui::tips::pair(
                "options.apply_labels",
                "options.apply_labels_tip",
            ))
            .clicked()
        {
            let (_, sheet, cols, rows, label, left, top, px, py) =
                LABEL_PRESETS[app.options_label_index.min(3)];
            let page = app.page;
            app.run(Command::ResizePage { page, size: sheet });
            for c in 0..cols {
                let x0 = left + c as f64 * px;
                app.add_guide(tracedraw_core::document::Guide::vertical(x0));
                app.add_guide(tracedraw_core::document::Guide::vertical(x0 + label.width));
            }
            for r in 0..rows {
                let y1 = sheet.height - (top + r as f64 * py);
                app.add_guide(tracedraw_core::document::Guide::horizontal(y1));
                app.add_guide(tracedraw_core::document::Guide::horizontal(
                    y1 - label.height,
                ));
            }
            app.fit_pending = true;
        }
        return;
    }
    ui.label(tr("options.size_and_orientation"));
    ui.separator();
    let s = app.page_size();
    let (mut w, mut h) = (s.width, s.height);
    let mut changed = false;
    let saved = app.settings.page_sizes.clone();
    let named = paper_name(s, &saved);
    let current = named.clone().unwrap_or_else(|| tr("options.custom_size"));
    egui::Grid::new("page_size_grid")
        .num_columns(3)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tr("options.size"));
            });
            crate::ui::keynav::ComboBox::from_id_salt("page_size_preset")
                .selected_text(current.clone())
                .width(230.0)
                .height(400.0)
                .show_ui(ui, |ui| {
                    if let Some((_, ps)) = paper_preset_menu(ui, &current, &saved) {
                        let landscape = w > h;
                        if landscape {
                            w = ps.width.max(ps.height);
                            h = ps.width.min(ps.height);
                        } else {
                            w = ps.width;
                            h = ps.height;
                        }
                        changed = true;
                    }
                })
                .response
                .rich_tip(crate::ui::tips::pair("options.size", "options.size_tip"));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(named.is_none(), egui::Button::new("\u{1f4be}"))
                    .rich_tip_always(crate::ui::tips::pair(
                        "options.save_page_size",
                        "options.save_page_size_tip",
                    ))
                    .clicked()
                {
                    app.options_page_size_name = Some(String::new());
                }
                let user_size = saved.iter().any(|p| Some(&p.name) == named.as_ref());
                if ui
                    .add_enabled(user_size, egui::Button::new("\u{1f5d1}"))
                    .rich_tip_always(crate::ui::tips::pair(
                        "options.delete_page_size",
                        "options.delete_page_size_tip",
                    ))
                    .clicked()
                {
                    if let Some(n) = &named {
                        delete_page_size(app, n);
                    }
                }
            });
            ui.end_row();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tr("dialog.width"));
            });
            let mut wv = app.units.from_mm(w);
            if ui
                .add_sized(
                    [100.0, 22.0],
                    crate::ui::field::NumField::new(&mut wv)
                        .speed(0.5)
                        .max_decimals(3),
                )
                .rich_tip(crate::ui::tips::pair(
                    "dialog.width",
                    "dialog.page_width_desc",
                ))
                .changed()
            {
                w = app.units.to_mm(wv);
                changed = true;
            }
            crate::ui::keynav::ComboBox::from_id_salt("page_units")
                .selected_text(app.units.label())
                .width(120.0)
                .show_ui(ui, |ui| {
                    for u in Units::ALL {
                        if ui.selectable_label(app.units == u, u.label()).clicked() {
                            app.units = u;
                        }
                    }
                })
                .response
                .rich_tip(crate::ui::tips::pair(
                    "options.page_units",
                    "options.page_units_tip",
                ));
            ui.end_row();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tr("dialog.height"));
            });
            let mut hv = app.units.from_mm(h);
            if ui
                .add_sized(
                    [100.0, 22.0],
                    crate::ui::field::NumField::new(&mut hv)
                        .speed(0.5)
                        .max_decimals(3),
                )
                .rich_tip(crate::ui::tips::pair(
                    "dialog.height",
                    "dialog.page_height_desc",
                ))
                .changed()
            {
                h = app.units.to_mm(hv);
                changed = true;
            }
            ui.horizontal(|ui| {
                let portrait = h >= w;
                if page_button(ui, true, portrait)
                    .rich_tip(crate::ui::tips::pair(
                        "options.portrait",
                        "options.portrait_tip",
                    ))
                    .clicked()
                    && !portrait
                {
                    std::mem::swap(&mut w, &mut h);
                    changed = true;
                }
                if page_button(ui, false, !portrait)
                    .rich_tip(crate::ui::tips::pair(
                        "options.landscape",
                        "options.landscape_tip",
                    ))
                    .clicked()
                    && portrait
                {
                    std::mem::swap(&mut w, &mut h);
                    changed = true;
                }
            });
            ui.end_row();
        });
    if let Some(mut name) = app.options_page_size_name.take() {
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.label(tr("options.page_size_name"));
            let r = ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(180.0))
                .rich_tip(crate::ui::tips::pair(
                    "options.page_size_name",
                    "options.page_size_name_tip",
                ));
            if name.is_empty() && !r.has_focus() {
                r.request_focus();
            }
            let enter =
                (r.lost_focus() || r.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .button(tr("dialog.ok"))
                .rich_tip(crate::ui::tips::keyed("dialog.ok"))
                .clicked()
                || enter)
                && !name.trim().is_empty()
            {
                save_page_size(app, name.trim(), Size::new(w, h));
                keep = false;
            }
            if ui
                .button(tr("dialog.cancel"))
                .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                .clicked()
            {
                keep = false;
            }
        });
        if keep {
            app.options_page_size_name = Some(name);
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(tr("options.fit_page"));
        if ui
            .add_enabled(
                !app.selection.is_empty(),
                crate::ui::btn_icons::Ib::new("options.fit_page_selection"),
            )
            .rich_tip_always(crate::ui::tips::pair(
                "options.fit_page_selection",
                "options.fit_page_selection_tip",
            ))
            .clicked()
        {
            app.fit_page_to_selection();
        }
        if ui
            .add_enabled(
                app.drawing_bounds().is_some(),
                crate::ui::btn_icons::Ib::new("options.fit_page_drawing"),
            )
            .rich_tip_always(crate::ui::tips::pair(
                "options.fit_page_drawing",
                "options.fit_page_drawing_tip",
            ))
            .clicked()
        {
            app.fit_page_to_drawing();
        }
    });
    ui.add_space(4.0);
    ui.indent("page_size_checks", |ui| {
        ui.checkbox(
            &mut app.options_current_only,
            tr("options.apply_current_only"),
        )
        .rich_tip(crate::ui::tips::pair(
            "options.apply_current_only",
            "options.apply_current_only_tip",
        ));
        ui.checkbox(&mut app.show_page_border, tr("options.show_page_border"))
            .rich_tip(crate::ui::tips::pair(
                "options.show_page_border",
                "options.show_page_border_tip",
            ));
        ui.checkbox(&mut app.show_page_shadow, tr("options.show_page_shadow"))
            .rich_tip(crate::ui::tips::pair(
                "options.show_page_shadow",
                "options.show_page_shadow_tip",
            ));
        page_look_editor(ui, &mut app.settings.page_look);
        ui.add_space(6.0);
        if ui
            .add_sized(
                [150.0, 26.0],
                crate::ui::btn_icons::Ib::new("options.add_page_frame"),
            )
            .rich_tip(crate::ui::tips::pair(
                "options.add_page_frame",
                "options.add_page_frame_tip",
            ))
            .clicked()
        {
            let r = app.page_rect();
            if let Some(id) = app.new_shape(ShapeKind::Rect {
                rect: r,
                radius: 0.0,
                corners: None,
            }) {
                app.select(vec![id]);
            }
        }
    });
    if changed {
        let size = Size::new(w.max(1.0), h.max(1.0));
        let pages: Vec<tracedraw_core::PageId> = if app.options_current_only {
            vec![app.page]
        } else {
            app.doc().pages.iter().map(|p| p.id).collect()
        };
        app.resize_pages_about_centre(&pages, size, "Page Size");
        app.fit_pending = true;
    }
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.label(tr("options.rendering_resolution"));
        let mut md = app.doc().metadata.clone();
        let mut dpi = md.resolution_dpi;
        crate::ui::keynav::ComboBox::from_id_salt("render_dpi")
            .selected_text(format!("{}", dpi.round() as i64))
            .width(70.0)
            .show_ui(ui, |ui| {
                for d in [72.0, 96.0, 150.0, 200.0, 300.0, 600.0] {
                    if ui
                        .selectable_label((dpi - d).abs() < 0.5, format!("{}", d as i64))
                        .clicked()
                    {
                        dpi = d;
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "options.rendering_resolution",
                "options.rendering_resolution_tip",
            ));
        ui.label("dpi");
        if (dpi - md.resolution_dpi).abs() > 0.5 {
            md.resolution_dpi = dpi;
            app.run(Command::SetMetadata { metadata: md });
        }
    });
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.label(tr("options.bleed"));
        let mut md = app.doc().metadata.clone();
        let mut b = app.units.from_mm(md.bleed);
        if ui
            .add_sized(
                [100.0, 22.0],
                crate::ui::field::NumField::new(&mut b)
                    .speed(0.1)
                    .max_decimals(2),
            )
            .rich_tip(crate::ui::tips::pair("options.bleed", "options.bleed_tip"))
            .changed()
        {
            md.bleed = app.units.to_mm(b).max(0.0);
            app.run(Command::SetMetadata { metadata: md });
        }
    });
    ui.indent("bleed_checks", |ui| {
        ui.add_space(2.0);
        ui.checkbox(&mut app.show_bleed, tr("options.show_bleed"))
            .rich_tip(crate::ui::tips::pair(
                "options.show_bleed",
                "options.show_bleed_tip",
            ));
    });
}

// ----- Export ------------------------------------------------------------------

/// The export preview, cached until the drawing or the export settings
/// change, with the estimated file size.
#[derive(Clone)]
struct ExportPreview {
    key: u64,
    texture: Option<egui::TextureHandle>,
    size: (u32, u32),
    bytes: Option<usize>,
}

/// What the export preview depends on.
fn export_preview_key(app: &App, st: &ExportState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    app.engine.revision().hash(&mut h);
    app.page.raw().hash(&mut h);
    st.format.hash(&mut h);
    st.transparent.hash(&mut h);
    st.anti_alias.hash(&mut h);
    st.selection_only.hash(&mut h);
    st.all_objects.hash(&mut h);
    st.all_pages.hash(&mut h);
    st.page_list.hash(&mut h);
    st.pages.hash(&mut h);
    st.spreads.hash(&mut h);
    st.text_as_curves.hash(&mut h);
    st.svg_text.hash(&mut h);
    st.ai_version.hash(&mut h);
    st.quality.hash(&mut h);
    st.dpi.to_bits().hash(&mut h);
    st.ico_size.hash(&mut h);
    st.scale_or_one().to_bits().hash(&mut h);
    st.webp_lossless.hash(&mut h);
    st.embed_profile.hash(&mut h);
    st.tiff_compression.hash(&mut h);
    st.color_mode.hash(&mut h);
    format!("{:?}", st.plt_options()).hash(&mut h);
    if st.selection_only {
        for id in &app.selection {
            id.raw().hash(&mut h);
        }
    }
    h.finish()
}

/// What a PDF's estimated size depends on besides the preview: the
/// picture compression and the target size (#4452).
fn pdf_estimate_key(preview_key: u64, st: &ExportState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    preview_key.hash(&mut h);
    st.pdf_compress.hash(&mut h);
    st.pdf_quality.hash(&mut h);
    st.pdf_target.hash(&mut h);
    st.pdf_target_mb.to_bits().hash(&mut h);
    crate::export::pdf_page_size("pdf", st)
        .map(|s| (s.width.to_bits(), s.height.to_bits()))
        .hash(&mut h);
    st.bleed_mm.to_bits().hash(&mut h);
    st.pdf_standard.hash(&mut h);
    h.finish()
}

/// The Export dialog's PDF size: the one shown and the key it was made
/// for, and the one being made on a worker thread.
#[derive(Clone, Default)]
struct PdfEstimate {
    shown: Option<(u64, Option<usize>)>,
    making: Option<(u64, PdfEstimateSlot)>,
}

type PdfEstimateSlot = std::sync::Arc<std::sync::Mutex<Option<Option<usize>>>>;

/// The estimated size of the PDF export, made again when its settings
/// change but not while a slider or field is being dragged, so the
/// Compress pictures slider moves smoothly (#4452). The PDF is written on
/// a worker thread (#4748): with Compress pictures or a target size on a
/// large drawing it took long enough for the system to call the window
/// not responding. `None` until the size for the settings shown is
/// known; one size is made at a time.
fn pdf_estimate(app: &App, ui: &Ui, st: &ExportState, preview_key: u64) -> Option<usize> {
    let id = egui::Id::new("export_pdf_estimate");
    let key = pdf_estimate_key(preview_key, st);
    let mut est = ui
        .ctx()
        .data(|d| d.get_temp::<PdfEstimate>(id))
        .unwrap_or_default();
    if let Some((k, slot)) = est.making.clone() {
        let done = slot.lock().ok().and_then(|mut s| s.take());
        if let Some(bytes) = done {
            est.shown = Some((k, bytes));
            est.making = None;
        }
    }
    let answer = match est.shown {
        Some((k, bytes)) if k == key => Some(bytes),
        _ => None,
    };
    let dragging = ui.input(|i| i.pointer.any_down());
    if answer.is_none() && est.making.is_none() && !dragging {
        est.making = Some((key, start_pdf_estimate(app, st)));
    }
    if est.making.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, est));
    answer.flatten()
}

/// The PDF size of `st` made on a worker thread, landing in the slot
/// returned (on the browser, which has no threads, at once).
fn start_pdf_estimate(app: &App, st: &ExportState) -> PdfEstimateSlot {
    let slot: PdfEstimateSlot = Default::default();
    let job = crate::export::pdf_size_job(app, st);
    let out = slot.clone();
    let put = move || {
        let bytes = job();
        if let Ok(mut s) = out.lock() {
            *s = Some(bytes);
        }
    };
    #[cfg(target_arch = "wasm32")]
    put();
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = std::thread::Builder::new()
        .name("pdf-estimate".into())
        .spawn(put)
    {
        log::warn!("PDF size estimate: {e}");
        if let Ok(mut s) = slot.lock() {
            *s = Some(None);
        }
    }
    slot
}

/// Draw the preview box (`size` points) and return the estimated size.
fn export_preview_box(app: &App, ui: &mut Ui, st: &ExportState, size: egui::Vec2) -> Option<usize> {
    let id = egui::Id::new("export_preview");
    let key = export_preview_key(app, st);
    let pdf = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1 == "pdf";
    let cached = ui
        .ctx()
        .data(|d| d.get_temp::<ExportPreview>(id))
        .filter(|p| p.key == key);
    let preview = match cached {
        Some(p) => p,
        None => {
            let px = (size.x.max(size.y) * ui.ctx().pixels_per_point()).round() as u32;
            let pm = crate::export::preview(app, st, px);
            // A PDF's size is estimated apart, below.
            let bytes = pm
                .as_ref()
                .filter(|_| !pdf)
                .and_then(|pm| crate::export::estimated_size(app, st, pm));
            let texture = pm.as_ref().map(|pm| {
                let pixels: Vec<egui::Color32> = pm
                    .pixels()
                    .iter()
                    .map(|p| {
                        egui::Color32::from_rgba_premultiplied(
                            p.red(),
                            p.green(),
                            p.blue(),
                            p.alpha(),
                        )
                    })
                    .collect();
                let image = egui::ColorImage {
                    size: [pm.width() as usize, pm.height() as usize],
                    source_size: egui::vec2(pm.width() as f32, pm.height() as f32),
                    pixels,
                };
                ui.ctx()
                    .load_texture("export_preview", image, egui::TextureOptions::LINEAR)
            });
            let p = ExportPreview {
                key,
                texture,
                size: pm
                    .as_ref()
                    .map(|pm| (pm.width(), pm.height()))
                    .unwrap_or((1, 1)),
                bytes,
            };
            ui.ctx().data_mut(|d| d.insert_temp(id, p.clone()));
            p
        }
    };
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, crate::theme::Tokens::panel_dark());
    if let Some(tex) = &preview.texture {
        let (w, h) = (preview.size.0.max(1) as f32, preview.size.1.max(1) as f32);
        let scale = ((rect.width() - 16.0) / w).min((rect.height() - 16.0) / h);
        let img = egui::Rect::from_center_size(rect.center(), egui::vec2(w * scale, h * scale));
        // A checkerboard behind a transparent export.
        let (_, ext) = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)];
        if st.transparent && crate::export::keeps_alpha(ext) {
            let cell = 8.0;
            let mut y = img.top();
            let mut row = 0;
            while y < img.bottom() {
                let mut x = img.left();
                let mut col = row % 2;
                while x < img.right() {
                    let c = if col % 2 == 0 { 0xFF } else { 0xD9 };
                    let r = egui::Rect::from_min_max(
                        egui::pos2(x, y),
                        egui::pos2((x + cell).min(img.right()), (y + cell).min(img.bottom())),
                    );
                    painter.rect_filled(r, 0.0, egui::Color32::from_gray(c));
                    x += cell;
                    col += 1;
                }
                y += cell;
                row += 1;
            }
        }
        painter.add(egui::epaint::RectShape::filled(
            img.translate(egui::vec2(2.0, 3.0)),
            0.0,
            egui::Color32::from_black_alpha(40),
        ));
        painter.image(
            tex.id(),
            img,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(0xC8)),
        egui::StrokeKind::Inside,
    );
    if pdf {
        pdf_estimate(app, ui, st, key)
    } else {
        preview.bytes
    }
}

/// File > Export asks for the file before the options (the folder, the
/// name and the format, from the extension), as on every desktop; in a
/// browser, which has no Save dialog (the file is downloaded under the
/// name given), and on Android, whose picker makes the document as soon
/// as it is chosen, the options come first and OK asks for the file.
pub const EXPORT_FILE_FIRST: bool = !crate::files::WEB && !crate::files::ANDROID;

/// The extensions a file of the export format `ext` takes, the usual one
/// first: "jpg" and "jpeg" for JPEG, "tif" and "tiff" for TIFF, "html"
/// and "htm" for HTML.
pub fn export_extensions(ext: &'static str) -> Vec<&'static str> {
    match export_patterns(ext) {
        "*.*" => vec![ext],
        patterns => patterns
            .split(';')
            .map(|p| p.trim_start_matches("*."))
            .collect(),
    }
}

/// The export format (an index into [`EXPORT_FORMATS`]) whose extension
/// `path` has, in any case; `None` for a name without one of them.
pub fn export_format_of(path: &std::path::Path) -> Option<usize> {
    let typed = path.extension()?.to_str()?.to_ascii_lowercase();
    EXPORT_FORMATS
        .iter()
        .position(|(_, e)| export_extensions(e).contains(&typed.as_str()))
}

/// The Save dialog of an export with `st`: every format, the one of `st`
/// (the last one used) first, so the extension of the name typed decides
/// (live test of 0.41: only the format of Options > File Formats was
/// offered); the drawing's name with that format's extension; the folder
/// exported to last, else the drawing's own (#1817).
fn export_save_dialog(app: &App, st: &ExportState, stem: Option<&str>) -> crate::files::Dialog {
    let (name, ext) = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)];
    let stem = stem.map_or_else(|| app.export_stem(), str::to_owned);
    let mut dialog = crate::files::Dialog::new()
        .set_title(crate::files::Dialog::command_title("menu.file.export"))
        .add_filter(name, &export_extensions(ext));
    for (other, e) in EXPORT_FORMATS.iter() {
        if *e != ext {
            dialog = dialog.add_filter(*other, &export_extensions(e));
        }
    }
    let folder = app
        .settings
        .last_export_dir
        .clone()
        .filter(|d| crate::files::is_dir(d))
        .or_else(|| {
            app.file
                .as_ref()
                .and_then(|f| f.parent())
                .map(|p| p.to_path_buf())
        })
        .or_else(|| app.settings.last_dir.clone());
    if let Some(dir) = folder {
        dialog = dialog.set_directory(dir);
    }
    dialog.set_file_name(format!("{stem}.{ext}"))
}

/// The file `path` chosen in an export's Save dialog: its folder is the
/// next export's, its extension picks the format (with the choices that
/// format was exported with last), and a name without an export format's
/// extension gets the extension of `st`'s format. Returns the path to
/// write.
pub fn export_chosen_file(
    app: &mut App,
    st: &mut ExportState,
    path: std::path::PathBuf,
) -> std::path::PathBuf {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        app.settings.last_export_dir = Some(dir.to_path_buf());
    }
    match export_format_of(&path) {
        Some(i) => {
            if i != st.format || st.script.is_some() {
                app.recall_export_format(st, i);
            }
            path
        }
        None => {
            let ext = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1;
            match path.extension().filter(|e| !e.is_empty()) {
                // "Poster.v2": the extension is added, not put instead.
                Some(_) => {
                    let mut name = path.into_os_string();
                    name.push(".");
                    name.push(ext);
                    name.into()
                }
                None => path.with_extension(ext),
            }
        }
    }
}

/// Write the export of `st` to `path` and say so on the status line.
/// With `last_options` (the options dialog was not shown) the status line
/// says the last options were used and how to see them, and a click on it
/// opens Options > Global > File Formats, where the setting is.
pub fn write_export(app: &mut App, path: &std::path::Path, st: &ExportState, last_options: bool) {
    // Script > Record keeps the export (#5134).
    app.note_recorded_line(&crate::scripting::export_script_line(path, st.selection_only));
    let work = crate::export::prepare_export(app, path, st);
    write_prepared_export(app, work, last_options);
}

pub(crate) fn write_prepared_export(
    app: &mut App,
    work: crate::export::ExportWork,
    last_options: bool,
) {
    // Off the interface's thread, with a window that shows how far it
    // got: a long export no longer stops the program with nothing on
    // screen.
    if app.save_on_worker {
        app.wait_for_exporting();
        match crate::exporting::Exporting::start(work, last_options) {
            Ok(job) => {
                app.status = trf(
                    "status.exporting",
                    &[("p", &job.path.display().to_string())],
                );
                app.exporting = Some(job);
            }
            Err(e) => export_done(app, Err(e), last_options),
        }
        return;
    }
    let result = work.run(&std::sync::atomic::AtomicUsize::new(0));
    export_done(app, result, last_options);
}

/// An export is over: its outcome on the status line (see
/// [`write_export`]).
pub fn export_done(app: &mut App, result: Result<String, String>, last_options: bool) {
    match result {
        Ok(msg) if last_options => {
            log::info!("{msg}");
            app.status = tr("status.exported_last_options");
            app.status_opens_options = Some((app.status.clone(), OptionsPage::FileFormats));
        }
        Ok(msg) => app.status = msg,
        Err(e) => app.status = format!("{}: {e}", tr("dialog.export_failed")),
    }
}

/// Ask for the file and export to it with `st`'s choices: the options
/// were chosen first (the presets for the web and office, the browser,
/// Android) or are not shown (`last_options`).
pub fn export_with_file_dialog(
    app: &mut App,
    st: &ExportState,
    last_options: bool,
    stem: Option<&str>,
) {
    let st = st.clone();
    export_save_dialog(app, &st, stem).save_file(app, move |app, path| {
        let mut st = st;
        let path = export_chosen_file(app, &mut st, path);
        write_export(app, &path, &st, last_options);
    });
}

/// File > Export on the desktop: the Save dialog with every format, then
/// the Export dialog with the options of the format chosen and the file
/// in its title; OK writes it, Cancel writes nothing. With `skip` ("Do not
/// show this dialog again" on, Shift not held) the file is written right
/// after the Save dialog with the last options instead.
pub fn choose_export_file(app: &mut App, st: ExportState, skip: bool) {
    export_save_dialog(app, &st, None).save_file(app, move |app, path| {
        let mut st = st;
        let path = export_chosen_file(app, &mut st, path);
        if skip {
            write_export(app, &path, &st, true);
            app.keep_export_choices(&st);
        } else {
            st.target = Some(path);
            st.dont_show = app.settings.formats.skip_export_dialog;
            app.dialog = Dialog::Export(st);
        }
    });
}

/// The file chosen before the options takes the extension of the format
/// chosen in them (a script filter's first one): "Graphic1.svg" becomes
/// "Graphic1.png" when PNG is chosen. An extension the format already
/// takes ("photo.jpeg" for JPEG) stays.
pub fn sync_export_target(app: &App, st: &mut ExportState) {
    let Some(path) = st.target.as_mut() else {
        return;
    };
    let wanted: Vec<String> = match &st.script {
        Some(name) => app
            .settings
            .script_filters
            .iter()
            .find(|f| &f.name == name && f.export)
            .map(|f| f.extensions.clone())
            .unwrap_or_default(),
        None => export_extensions(EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1)
            .into_iter()
            .map(str::to_string)
            .collect(),
    };
    let Some(first) = wanted.first() else {
        return;
    };
    let has = path.extension().and_then(|e| e.to_str());
    if has.is_some_and(|h| wanted.iter().any(|w| w.eq_ignore_ascii_case(h))) {
        return;
    }
    path.set_extension(first);
}

/// The Export dialog's presets (#547): a list of every saved one, each
/// with its format, "+" to save the choices under a name, rename and
/// delete for the chosen one, which asks first (#1816). Choosing a preset brings its format along;
/// changing the format leaves the preset unchosen while the whole list
/// stays (#612).
fn export_presets_row(app: &mut App, ui: &mut Ui, st: &mut ExportState) {
    // A preset of another format no longer describes the choices.
    if !st.preset.is_empty()
        && !app
            .settings
            .formats
            .export_presets
            .iter()
            .any(|p| p.name == st.preset && preset_fits(p, st))
    {
        st.preset.clear();
    }
    ui.horizontal(|ui| {
        ui.label(tr("dialog.export_preset"));
        let presets = presets_for(&app.settings.formats.export_presets, st);
        let label = preset_label;
        let shown = presets
            .iter()
            .find(|p| p.name == st.preset && preset_fits(p, st))
            .map(label)
            .unwrap_or_else(|| tr("dialog.export_preset_none"));
        crate::ui::keynav::ComboBox::from_id_salt("export_preset")
            .selected_text(shown)
            .width(170.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(st.preset.is_empty(), tr("dialog.export_preset_none"))
                    .clicked()
                {
                    st.preset.clear();
                }
                for p in &presets {
                    let chosen = p.name == st.preset && preset_fits(p, st);
                    if ui.selectable_label(chosen, label(p)).clicked() {
                        p.apply(st);
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair(
                "dialog.export_preset",
                "dialog.export_preset_desc",
            ));
        // A script filter has no presets: "+" would save under the last
        // built-in format, out of sight.
        if ui
            .add_enabled(st.script.is_none(), egui::Button::new("+").small())
            .rich_tip(crate::ui::tips::keyed("dialog.export_preset_add"))
            .clicked()
        {
            st.preset_name = Some((String::new(), false));
            st.preset_delete = None;
        }
        let chosen = !st.preset.is_empty();
        if ui
            .add_enabled(chosen, egui::Button::new("\u{270F}").small())
            .rich_tip(crate::ui::tips::keyed("dialog.export_preset_rename"))
            .clicked()
        {
            st.preset_name = Some((st.preset.clone(), true));
            st.preset_delete = None;
        }
        if ui
            .add_enabled(chosen, egui::Button::new("\u{2212}").small())
            .rich_tip(crate::ui::tips::keyed("dialog.export_preset_delete"))
            .clicked()
        {
            st.preset_name = None;
            st.preset_delete = Some(st.preset.clone());
        }
    });
    // Delete asks first, in a row of its own under the list, as naming
    // a preset does: one click lost a preset for good (#1816).
    if st
        .preset_delete
        .as_ref()
        .is_some_and(|name| *name != st.preset || st.script.is_some())
    {
        st.preset_delete = None;
    }
    if let Some(name) = st.preset_delete.clone() {
        let mut answer: Option<bool> = None;
        ui.horizontal(|ui| {
            ui.label(trf(
                "dialog.export_preset_delete_question",
                &[("name", &name)],
            ));
            if ui
                .small_button(tr("dialog.yes"))
                .rich_tip(crate::ui::tips::keyed("dialog.yes"))
                .clicked()
            {
                answer = Some(true);
            }
            if ui
                .small_button(tr("dialog.no"))
                .rich_tip(crate::ui::tips::keyed("dialog.no"))
                .clicked()
            {
                answer = Some(false);
            }
        });
        match answer {
            Some(true) => {
                app.settings.formats.delete_preset(&name, st.format);
                st.preset.clear();
                st.preset_delete = None;
            }
            Some(false) => st.preset_delete = None,
            None => {}
        }
    }
    let mut done: Option<bool> = None;
    if let Some((name, _)) = st.preset_name.as_mut() {
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(name)
                    .desired_width(170.0)
                    .hint_text(tr("dialog.export_preset_name")),
            );
            if !r.has_focus() && name.is_empty() {
                r.request_focus();
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .small_button(tr("dialog.ok"))
                .rich_tip(crate::ui::tips::keyed("dialog.ok"))
                .clicked()
                || enter
            {
                done = Some(true);
            }
            if ui
                .small_button(tr("dialog.cancel"))
                .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                .clicked()
            {
                done = Some(false);
            }
        });
    }
    // A script filter chosen while a name was being typed: nothing to save.
    if st.script.is_some() {
        st.preset_name = None;
        done = None;
    }
    if let Some(ok) = done {
        if let (true, Some((name, renaming))) = (ok, st.preset_name.clone()) {
            let name = name.trim().to_string();
            let saved = if renaming {
                app.settings
                    .formats
                    .rename_preset(&st.preset, &name, st.format)
            } else {
                app.settings.formats.save_preset(&name, st)
            };
            if saved {
                st.preset = name;
            }
        }
        st.preset_name = None;
    }
}

/// Whether the preset `p` describes the dialog's format: it was saved
/// for the format chosen (a script filter fits none). The list shows
/// every preset; this says which one can be the chosen one.
fn preset_fits(p: &crate::prefs::ExportPreset, st: &ExportState) -> bool {
    st.script.is_none() && p.fits(st.format)
}

/// The presets the Export dialog lists: every saved one, whatever its
/// format, so they are all in sight from the start and choosing one
/// of another format switches to it (#612).
pub(crate) fn presets_for(
    all: &[crate::prefs::ExportPreset],
    _st: &ExportState,
) -> Vec<crate::prefs::ExportPreset> {
    all.to_vec()
}

/// A preset as the list shows it: its name and, in brackets, the format
/// it was saved for (a format this version does not know: the name).
pub(crate) fn preset_label(p: &crate::prefs::ExportPreset) -> String {
    match EXPORT_FORMATS.get(p.format) {
        Some((name, _)) => format!("{} ({name})", p.name),
        None => p.name.clone(),
    }
}

/// The Export dialog's title: the file chosen before it ("Export
/// Graphic1.png"), else Export, or Export for Web for that preset.
pub fn export_dialog_title(st: &ExportState) -> String {
    if st.web {
        return tr("menu.file.export_for_web");
    }
    match st.target.as_ref().and_then(|p| p.file_name()) {
        Some(name) => trf(
            "dialog.export_file_title",
            &[("name", &name.to_string_lossy())],
        ),
        None => tr("dialog.export"),
    }
}

fn export_dialog(app: &mut App, ctx: &Context, st: &mut ExportState, close: &mut bool) {
    // The file chosen follows the format chosen in the dialog.
    sync_export_target(app, st);
    // Named apart from its title, which follows the file chosen.
    let win = window(ctx, export_dialog_title(st)).id_salt("export_dialog");
    win.show(ctx, |ui| {
        ui.horizontal_top(|ui| {
            let estimate = export_preview_box(app, ui, st, egui::vec2(260.0, 300.0));
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.set_width(300.0);
                export_presets_row(app, ui, st);
                ui.horizontal(|ui| {
                    ui.label(tr("dialog.format"));
                    let scripted: Vec<crate::scripting::ScriptFilter> = app
                        .settings
                        .script_filters
                        .iter()
                        .filter(|f| f.export)
                        .cloned()
                        .collect();
                    if st
                        .script
                        .as_ref()
                        .is_some_and(|n| !scripted.iter().any(|f| &f.name == n))
                    {
                        st.script = None;
                    }
                    let shown = match &st.script {
                        Some(n) => n.clone(),
                        None => export_format_label(st.format),
                    };
                    crate::ui::keynav::ComboBox::from_id_salt("exp_fmt")
                        .selected_text(shown)
                        .width(300.0)
                        .height(520.0)
                        .show_ui(ui, |ui| {
                            for entry in export_format_order() {
                                let Some(i) = entry else {
                                    ui.separator();
                                    continue;
                                };
                                if ui
                                    .selectable_label(
                                        st.script.is_none() && st.format == i,
                                        export_format_label(i),
                                    )
                                    .clicked()
                                    && (st.format != i || st.script.is_some())
                                {
                                    app.recall_export_format(st, i);
                                }
                            }
                            if !scripted.is_empty() {
                                ui.separator();
                            }
                            for f in &scripted {
                                let on = st.script.as_ref() == Some(&f.name);
                                if ui.selectable_label(on, f.label()).clicked() {
                                    st.script = Some(f.name.clone());
                                }
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.format",
                            "dialog.export_format_desc",
                        ));
                });
                let scripted = st.script.is_some();
                let (_, ext) = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)];
                let raster = !scripted && ((2..=7).contains(&st.format) || st.format == 15);
                if !scripted && ext == "psd" {
                    ui.label(tr("dialog.psd_raster_layers"));
                }
                if !scripted && ext == "ico" {
                    ui.horizontal(|ui| {
                        let label = ui.label(tr("docker.size"));
                        ico_size_combo(ui, &mut st.ico_size, 108.0).labelled_by(label.id);
                    });
                    ui.checkbox(&mut st.transparent, tr("dialog.transparent_background"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.transparent_background",
                            "dialog.export_transparent_desc",
                        ));
                    ui.checkbox(&mut st.anti_alias, tr("dialog.anti_aliasing"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.anti_aliasing",
                            "dialog.export_anti_alias_desc",
                        ));
                }
                if raster {
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.resolution"));
                        // The size shown stays when the resolution
                        // changes (#2640).
                        let mut dpi = st.dpi;
                        if ui
                            .add(
                                crate::ui::field::NumField::new(&mut dpi)
                                    .range(MIN_EXPORT_DPI..=2400.0)
                                    .suffix(" dpi"),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.resolution",
                                "dialog.export_dpi_desc",
                            ))
                            .changed()
                        {
                            set_export_dpi(st, dpi);
                        }
                        for d in [72.0, 96.0, 150.0, 300.0] {
                            if ui
                                .small_button(format!("{d:.0}"))
                                .rich_tip_with(|| {
                                    format!("{d:.0} dpi\n{}", tr("dialog.export_dpi_preset_desc"))
                                })
                                .clicked()
                            {
                                set_export_dpi(st, d);
                            }
                        }
                    });
                    if st.format != 15 {
                        ui.checkbox(&mut st.anti_alias, tr("dialog.anti_aliasing"))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.anti_aliasing",
                                "dialog.export_anti_alias_desc",
                            ));
                    }
                    // TIFF keeps transparency too (#4802).
                    if st.format == 2 || st.format == 5 || st.format == 6 || st.format == 7 {
                        ui.checkbox(&mut st.transparent, tr("dialog.transparent_background"))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.transparent_background",
                                "dialog.export_transparent_desc",
                            ));
                    }
                    if st.format == 6 {
                        ui.checkbox(&mut st.webp_lossless, tr("dialog.webp_lossless"))
                            .rich_tip(crate::ui::tips::keyed("dialog.webp_lossless"));
                    }
                    if st.format == 5 {
                        // TIFF compression (#4802).
                        ui.horizontal(|ui| {
                            ui.label(tr("dialog.tiff_compression"))
                                .rich_tip(crate::ui::tips::keyed("dialog.tiff_compression"));
                            crate::ui::keynav::ComboBox::from_id_salt("exp_tiff_compression")
                                .selected_text(crate::export::tiff_compression_label(st.tiff_compression))
                                .show_ui(ui, |ui| {
                                    for i in 0..crate::export::TIFF_COMPRESSIONS {
                                        ui.selectable_value(
                                            &mut st.tiff_compression,
                                            i,
                                            crate::export::tiff_compression_label(i),
                                        );
                                    }
                                });
                        });
                    }
                    if st.format == 3 || st.format == 6 {
                        ui.add(
                            crate::ui::Slider::new(&mut st.quality, 1..=100)
                                .text(tr("dialog.quality")),
                        )
                        .rich_tip(crate::ui::tips::keyed("dialog.quality"));
                    }
                    if ExportColorMode::applies_to(ext) {
                        // RGB, CMYK inks for print or grey (#1763).
                        ui.horizontal(|ui| {
                            ui.label(tr("dialog.color_mode"));
                            crate::ui::keynav::ComboBox::from_id_salt("exp_color_mode")
                                .selected_text(st.color_mode_for(ext).label())
                                .show_ui(ui, |ui| {
                                    for (i, m) in EXPORT_COLOR_MODES.iter().enumerate() {
                                        if m.offered_for(ext) {
                                            ui.selectable_value(&mut st.color_mode, i, m.label());
                                        }
                                    }
                                })
                                .response
                                .rich_tip(crate::ui::tips::pair(
                                    "dialog.color_mode",
                                    "dialog.export_color_mode_desc",
                                ));
                        });
                    }
                    if crate::icc_embed::holds_profile(ext)
                        && st.color_mode_for(ext) == ExportColorMode::Rgb
                    {
                        // The RGB profile goes into the file (#6566).
                        ui.checkbox(&mut st.embed_profile, tr("dialog.embed_profile"))
                            .rich_tip(crate::ui::tips::keyed("dialog.embed_profile"));
                    }
                    let b = if st.selection_only {
                        app.selection_bounds().unwrap_or(app.page_rect())
                    } else {
                        app.page_rect()
                    };
                    // The size in the chosen unit: typing either side sets
                    // the scale that gives it, the resolution staying, the
                    // other side following (#617, #2640).
                    let (mut w, mut h) = export_size_in_unit(b.width(), b.height(), st);
                    let unit = st.size_unit.min(EXPORT_SIZE_UNITS.len() - 1);
                    let (decimals, step) = if unit == 0 { (0, 1.0) } else { (2, 0.1) };
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.export_size"));
                        let wc = ui
                            .add(
                                crate::ui::field::NumField::new(&mut w)
                                    .range(0.01..=200_000.0)
                                    .max_decimals(decimals)
                                    .speed(step)
                                    .width(70.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.width",
                                "dialog.export_width_desc",
                            ))
                            .changed();
                        ui.label("x");
                        let hc = ui
                            .add(
                                crate::ui::field::NumField::new(&mut h)
                                    .range(0.01..=200_000.0)
                                    .max_decimals(decimals)
                                    .speed(step)
                                    .width(70.0),
                            )
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.height",
                                "dialog.export_height_desc",
                            ))
                            .changed();
                        if wc {
                            set_export_size(st, b.width(), w);
                        } else if hc {
                            set_export_size(st, b.height(), h);
                        }
                        crate::ui::keynav::ComboBox::from_id_salt("exp_size_unit")
                            .selected_text(EXPORT_SIZE_UNITS[unit].0)
                            .width(50.0)
                            .show_ui(ui, |ui| {
                                for (i, (name, _)) in EXPORT_SIZE_UNITS.iter().enumerate() {
                                    ui.selectable_value(&mut st.size_unit, i, *name);
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::keyed("dialog.export_size_unit"));
                        let scale = st.scale_or_one();
                        if (scale - 1.0).abs() > 1e-9
                            && ui
                                .small_button(format!("{:.0} %", scale * 100.0))
                                .rich_tip(crate::ui::tips::keyed("dialog.export_scale_reset"))
                                .clicked()
                        {
                            st.scale = 1.0;
                        }
                    });
                    // What comes out: pixels, the resolution the file
                    // records and its colours.
                    let (pw, ph) = export_pixels(b.width(), b.height(), st.render_dpi());
                    let alpha = st.transparent && crate::export::keeps_alpha(ext);
                    let mode = match st.color_mode_for(ext) {
                        ExportColorMode::Rgb if alpha => "sRGB + alpha".to_string(),
                        ExportColorMode::Rgb => "sRGB".to_string(),
                        other => other.label(),
                    };
                    ui.label(
                        egui::RichText::new(trf(
                            "dialog.export_output",
                            &[
                                ("w", &pw.to_string()),
                                ("h", &ph.to_string()),
                                ("dpi", &format!("{:.0}", st.dpi)),
                                ("mode", &mode),
                            ],
                        ))
                        .color(Tokens::text_dim()),
                    );
                    // Too many pixels a side for the format (#3039,
                    // #3803): said here, before anything is drawn, with
                    // the highest resolution that fits.
                    if let Some(most) = crate::export::most_dpi_for(ext, pw.max(ph), st.dpi) {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            trf(
                                "dialog.export_too_wide",
                                &[
                                    ("side", &crate::export::max_side(ext).to_string()),
                                    ("dpi", &format!("{most:.0}")),
                                ],
                            ),
                        );
                    }
                }
                if !scripted && st.format == 0 {
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.svg_text"));
                        crate::ui::keynav::ComboBox::from_id_salt("svg_text")
                            .selected_text(tr(SVG_TEXT_KEYS[st.svg_text.min(2)]))
                            .show_ui(ui, |ui| {
                                for (i, k) in SVG_TEXT_KEYS.iter().enumerate() {
                                    ui.selectable_value(&mut st.svg_text, i, tr(k));
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.svg_text",
                                "dialog.svg_text_desc",
                            ));
                    });
                }
                if !scripted && st.format == 1 {
                    ui.checkbox(&mut st.text_as_curves, tr("publish.text_as_curves"))
                        .rich_tip(crate::ui::tips::pair(
                            "publish.text_as_curves",
                            "dialog.export_text_as_curves_desc",
                        ));
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.pdf_standard"));
                        crate::ui::keynav::ComboBox::from_id_salt("pdf_standard")
                            .selected_text(PDF_STANDARDS[st.pdf_standard.min(3)])
                            .show_ui(ui, |ui| {
                                for (i, n) in PDF_STANDARDS.iter().enumerate() {
                                    ui.selectable_value(&mut st.pdf_standard, i, *n);
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::keyed("dialog.pdf_standard"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.bleed"));
                        ui.add(
                            crate::ui::field::NumField::new(&mut st.bleed_mm)
                                .range(0.0..=50.0)
                                .speed(0.5)
                                .suffix(" mm"),
                        )
                        .rich_tip(crate::ui::tips::keyed("dialog.bleed"));
                    });
                    pdf_compression_rows(ui, st);
                    if st.pdf_standard == 0 {
                        // A plain PDF carries its colour profile (#6566).
                        ui.checkbox(&mut st.embed_profile, tr("dialog.embed_profile"))
                            .rich_tip(crate::ui::tips::keyed("dialog.embed_profile"));
                    }
                    if st.pdf_standard > 0 {
                        ui.horizontal(|ui| {
                            ui.label(tr("dialog.output_condition"));
                            ui.add(
                                egui::TextEdit::singleline(&mut st.output_condition)
                                    .hint_text(crate::export::drawing_output_condition(app)),
                            )
                            .rich_tip(crate::ui::tips::keyed("dialog.output_condition"));
                        });
                        ui.label(
                            egui::RichText::new(tr("dialog.pdfx_profile_note"))
                                .color(Tokens::text_dim())
                                .size(11.0),
                        );
                    }
                    // Picture resolution and compression, printers' marks
                    // and colour bars, passwords and the rest (#2197):
                    // the PDF Settings dialog, for the same file.
                    if ui
                        .ibutton("dialog.export_pdf_settings")
                        .rich_tip(crate::ui::tips::keyed("dialog.export_pdf_settings"))
                        .clicked()
                    {
                        open_pdf_settings(app, st);
                        *close = true;
                    }
                }
                if !scripted && EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1 == "ai" {
                    // Which AI file: PDF-compatible or classic (#1728).
                    ui.horizontal(|ui| {
                        ui.label(tr("dialog.pdf_standard"));
                        let v = st.ai_version.min(AI_VERSIONS.len() - 1);
                        crate::ui::keynav::ComboBox::from_id_salt("ai_version")
                            .selected_text(tr(AI_VERSIONS[v]))
                            .show_ui(ui, |ui| {
                                for (i, k) in AI_VERSIONS.iter().enumerate() {
                                    ui.selectable_value(&mut st.ai_version, i, tr(k));
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.pdf_standard",
                                "dialog.ai_version_desc",
                            ));
                    });
                }
                if !scripted && EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1 == "plt" {
                    plt_export_fields(ui, st);
                }
                if !scripted && EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1 == "dxf" {
                    dxf_export_fields(ui, st);
                }
                // WMF: dashes as solid lines (#3819).
                if !scripted && EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1 == "wmf" {
                    ui.checkbox(&mut st.wmf_solid_dashes, tr("dialog.wmf_solid_dashes"))
                        .rich_tip(crate::ui::tips::keyed("dialog.wmf_solid_dashes"));
                }
                ui.horizontal(|ui| {
                    let mut selected = st.selection_only;
                    if ui
                        .checkbox(&mut selected, tr("dialog.selected_only"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.selected_only",
                            "dialog.export_selected_desc",
                        ))
                        .changed()
                    {
                        st.set_selection_only(selected);
                        ui.ctx().request_repaint();
                    }
                    // Selected only from the start of every export with
                    // objects selected (#3208).
                    let mut always = app.settings.formats.export_selected_only;
                    if ui
                        .checkbox(&mut always, tr("dialog.selected_only_default"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.selected_only_default",
                            "dialog.selected_only_default_tip",
                        ))
                        .changed()
                    {
                        app.settings.formats.export_selected_only = always;
                        if always {
                            st.set_selection_only(true);
                            ui.ctx().request_repaint();
                        }
                        app.settings.save();
                    }
                });
                if app.settings.export_all_objects_choice {
                    let mut all = st.all_objects;
                    if ui
                        .checkbox(&mut all, tr("dialog.export_all_objects"))
                        .rich_tip(crate::ui::tips::pair(
                            "dialog.export_all_objects",
                            "dialog.export_all_objects_tip",
                        ))
                        .changed()
                    {
                        st.set_all_objects(all);
                        ui.ctx().request_repaint();
                    }
                } else {
                    st.set_all_objects(false);
                }
                if !st.selection_only && !st.all_objects {
                    export_range_fields(app, ui, st);
                }
                if !scripted && export_keeps_properties(EXPORT_FORMATS[st.format].1) {
                    egui::Grid::new("exp_props").num_columns(2).show(ui, |ui| {
                        ui.label(tr("dialog.title"));
                        ui.add_sized([200.0, 20.0], egui::TextEdit::singleline(&mut st.title))
                            .rich_tip(crate::ui::tips::pair(
                                "dialog.title",
                                "dialog.export_title_desc",
                            ));
                        ui.end_row();
                        ui.label(tr("dialog.tags"));
                        ui.add_sized([200.0, 20.0], egui::TextEdit::singleline(&mut st.tags))
                            .rich_tip(crate::ui::tips::pair("dialog.tags", "dialog.tags_tip"));
                        ui.end_row();
                    });
                }
                if let Some(bytes) = estimate.filter(|_| !scripted) {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(trf(
                            "dialog.export_estimate",
                            &[("size", &crate::export::human_size(bytes))],
                        ))
                        .color(Tokens::text_dim()),
                    );
                }
            });
        });
        // File > Export's own setting, in sight where it takes effect; it
        // is kept on OK only (it was the preference itself, so a tick
        // undone by Cancel stayed, and every export after went straight
        // to the file).
        if st.remember {
            ui.add_space(4.0);
            ui.checkbox(&mut st.dont_show, tr("dialog.skip_export_dialog"))
                .rich_tip(crate::ui::tips::pair(
                    "dialog.skip_export_dialog",
                    "dialog.skip_export_dialog_tip",
                ));
        }
        if ok_cancel(ui, close) {
            export_dialog_ok(app, st);
        }
    });
}

/// The names of the DXF export's units, in the order of
/// [`tracedraw_io::dxf::DxfUnits::ALL`].
pub const DXF_UNIT_KEYS: [&str; 5] = [
    "units.millimeters",
    "units.centimeters",
    "units.meters",
    "units.inches",
    "units.feet",
];

/// The names of the DXF export's ways to write curves, in the order of
/// [`tracedraw_io::dxf::DxfCurves::ALL`] (#4012).
pub const DXF_CURVE_KEYS: [&str; 3] = [
    "export.dxf_curves_arcs",
    "export.dxf_curves_splines",
    "export.dxf_curves_lines",
];

/// The DXF export's choices in the Export dialog: the drawing unit the
/// file's lengths are written in (millimetres unless chosen, #3583) and
/// how curves are written (smooth arcs unless chosen, #4012).
fn dxf_export_fields(ui: &mut Ui, st: &mut ExportState) {
    use crate::ui::tips::RichTip;
    ui.horizontal(|ui| {
        ui.label(tr("options.units"));
        let k = st.dxf_units.min(DXF_UNIT_KEYS.len() - 1);
        crate::ui::keynav::ComboBox::from_id_salt("exp_dxf_units")
            .selected_text(tr(DXF_UNIT_KEYS[k]))
            .show_ui(ui, |ui| {
                for (i, key) in DXF_UNIT_KEYS.iter().enumerate() {
                    ui.selectable_value(&mut st.dxf_units, i, tr(key));
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("export.dxf_curves"));
        let k = st.dxf_curves.min(DXF_CURVE_KEYS.len() - 1);
        crate::ui::keynav::ComboBox::from_id_salt("exp_dxf_curves")
            .selected_text(tr(DXF_CURVE_KEYS[k]))
            .show_ui(ui, |ui| {
                for (i, key) in DXF_CURVE_KEYS.iter().enumerate() {
                    ui.selectable_value(&mut st.dxf_curves, i, tr(key))
                        .rich_tip(crate::ui::tips::keyed(key));
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("export.dxf_curves"));
    });
    // Text as its letters' curves, for machines that read no text
    // (#4807).
    ui.checkbox(&mut st.text_as_curves, tr("publish.text_as_curves"))
        .rich_tip(crate::ui::tips::pair(
            "publish.text_as_curves",
            "dialog.export_text_as_curves_desc",
        ));
}

/// The PLT export's choices in the Export dialog (#2652): the scale,
/// the plotter's origin, its units, how closely curves are followed,
/// HPGL/2 pen colours and widths, one pen for every outline.
fn plt_export_fields(ui: &mut Ui, st: &mut ExportState) {
    egui::Grid::new("exp_plt").num_columns(2).show(ui, |ui| {
        ui.label(tr("dialog.plt_scale"));
        let mut pct = st.plt_scale * 100.0;
        if ui
            .add(
                crate::ui::field::NumField::new(&mut pct)
                    .range(1.0..=10_000.0)
                    .speed(1.0)
                    .suffix(" %"),
            )
            .rich_tip(crate::ui::tips::keyed("dialog.plt_scale"))
            .changed()
        {
            st.plt_scale = pct / 100.0;
        }
        ui.end_row();
        ui.label(tr("dialog.plt_origin"));
        let shown = if st.plt_centre {
            tr("dialog.plt_origin_centre")
        } else {
            tr("dialog.plt_origin_corner")
        };
        crate::ui::keynav::ComboBox::from_id_salt("exp_plt_origin")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut st.plt_centre, false, tr("dialog.plt_origin_corner"));
                ui.selectable_value(&mut st.plt_centre, true, tr("dialog.plt_origin_centre"));
            })
            .response
            .rich_tip(crate::ui::tips::keyed("dialog.plt_origin"));
        ui.end_row();
        ui.label(tr("dialog.plt_units"));
        ui.horizontal(|ui| {
            ui.add(
                crate::ui::field::NumField::new(&mut st.plt_units)
                    .range(100.0..=100_000.0)
                    .max_decimals(0)
                    .speed(1.0),
            )
            .rich_tip(crate::ui::tips::keyed("dialog.plt_units"));
            ui.label(tr("dialog.plt_per_inch"));
        });
        ui.end_row();
        ui.label(tr("dialog.plt_resolution"));
        ui.add(
            crate::ui::field::NumField::new(&mut st.plt_resolution)
                .range(0.001..=5.0)
                .max_decimals(3)
                .speed(0.01)
                .suffix(" mm"),
        )
        .rich_tip(crate::ui::tips::keyed("dialog.plt_resolution"));
        ui.end_row();
    });
    ui.checkbox(&mut st.plt_hpgl2, tr("dialog.plt_hpgl2"))
        .rich_tip(crate::ui::tips::keyed("dialog.plt_hpgl2"));
    ui.checkbox(&mut st.plt_one_pen, tr("dialog.plt_one_pen"))
        .rich_tip(crate::ui::tips::keyed("dialog.plt_one_pen"));
}

/// The Export dialog's PDF compression (#4265): Compress pictures with
/// its quality slider, and a target file size.
fn pdf_compression_rows(ui: &mut Ui, st: &mut ExportState) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.pdf_compress, tr("dialog.pdf_compress"))
            .rich_tip(crate::ui::tips::keyed("dialog.pdf_compress"));
        ui.add_enabled_ui(st.pdf_compress, |ui| {
            ui.add(crate::ui::Slider::new(&mut st.pdf_quality, 1..=100))
                .rich_tip(crate::ui::tips::keyed("dialog.pdf_compress"));
        });
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.pdf_target, tr("publish.target_size"))
            .rich_tip(crate::ui::tips::keyed("publish.target_size"));
        ui.add_enabled_ui(st.pdf_target, |ui| {
            crate::ui::publish_pdf::target_size_field(
                ui,
                "export_target_unit",
                &mut st.pdf_target_mb,
                &mut st.pdf_target_kb,
            );
        });
    });
    // The page size the pages are fitted to (#4617): with Compress
    // pictures or Target file size only.
    let tip = crate::ui::tips::keyed("dialog.pdf_page");
    ui.add_enabled_ui(st.pdf_compress || st.pdf_target, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("dialog.pdf_page")).rich_tip(tip.clone());
            let name = |i: usize| match i {
                0 => tr("dialog.pdf_page_same"),
                i if i == crate::export::PDF_PAGE_CUSTOM => tr("dialog.pdf_page_custom"),
                i => crate::export::PDF_PAGE_SIZES[i].0.to_string(),
            };
            egui::ComboBox::from_id_salt("export_pdf_page")
                .selected_text(name(st.pdf_page))
                .show_ui(ui, |ui| {
                    for i in 0..crate::export::PDF_PAGE_SIZES.len() {
                        ui.selectable_value(&mut st.pdf_page, i, name(i));
                    }
                })
                .response
                .rich_tip(tip.clone());
            if st.pdf_page == crate::export::PDF_PAGE_CUSTOM {
                for v in [&mut st.pdf_page_mm.0, &mut st.pdf_page_mm.1] {
                    ui.add(
                        crate::ui::field::NumField::new(v)
                            .range(10.0..=5000.0)
                            .speed(1.0)
                            .suffix(" mm"),
                    )
                    .rich_tip(tip.clone());
                }
            }
        });
    });
}

/// The Export dialog's PDF Settings button (#2197): the PDF Settings
/// dialog in its place, writing to the file the Export dialog chose and
/// keeping its text as curves, standard and bleed.
pub fn open_pdf_settings(app: &mut App, st: &ExportState) {
    app.publish_pdf_dialog();
    if let Dialog::PublishPdf(p) = &mut app.dialog {
        if let Some(t) = &st.target {
            p.file = t.with_extension("pdf");
        }
        p.prefs.text_as_curves = st.text_as_curves;
        p.bleed_mm = st.bleed_mm.max(0.0);
        if st.pdf_compress {
            p.prefs.bitmaps.jpeg = true;
            p.prefs.bitmaps.jpeg_quality = st.pdf_quality.clamp(1, 100);
        }
        p.prefs.bitmaps.target_size = st.pdf_target;
        p.prefs.bitmaps.target_mb = st.pdf_target_mb;
        p.prefs.bitmaps.target_kb = st.pdf_target_kb;
        if st.pdf_standard < PDF_STANDARDS.len() {
            p.prefs.standard = st.pdf_standard;
        }
        if !st.output_condition.trim().is_empty() {
            p.prefs.output_condition = st.output_condition.clone();
        }
    }
}

/// OK in the Export dialog: "Do not show this dialog again" becomes the
/// preference (File > Export only), then the file chosen before the
/// dialog is written, or, without one, the Save dialog asks for it.
pub fn export_dialog_ok(app: &mut App, st: &ExportState) {
    if st.remember && app.settings.formats.skip_export_dialog != st.dont_show {
        app.settings.formats.skip_export_dialog = st.dont_show;
        app.settings.save();
    }
    let filter = st.script.as_ref().and_then(|n| {
        app.settings
            .script_filters
            .iter()
            .find(|f| &f.name == n && f.export)
            .cloned()
    });
    if let Some(filter) = filter {
        let (label, exts) = (filter.label(), filter.extensions.clone());
        let write = move |app: &mut App, path: std::path::PathBuf, st: &ExportState| match app
            .export_with_script(&path, &filter, st)
        {
            Ok(msg) => app.status = msg,
            Err(e) => app.status = format!("{}: {e}", tr("dialog.export_failed")),
        };
        if let Some(path) = st.target.clone() {
            write(app, path, st);
            return;
        }
        let stem = app.export_stem();
        let ext = exts.first().cloned().unwrap_or_default();
        let patterns: Vec<&str> = exts.iter().map(String::as_str).collect();
        let st2 = st.clone();
        crate::files::Dialog::new()
            .add_filter(label, &patterns)
            .set_file_name(format!("{stem}.{ext}"))
            .save_file(app, move |app, path| write(app, path, &st2));
        return;
    }
    match st.target.clone() {
        Some(path) => write_export(app, &path, st, false),
        None => export_with_file_dialog(app, st, false, None),
    }
    app.keep_export_choices(st);
}

/// Export: the pages to export (the current page, every page or a list
/// of them) and what that writes: one numbered file per page, or one file
/// holding them all for the formats that keep pages (#1382).
fn export_range_fields(app: &App, ui: &mut Ui, st: &mut ExportState) {
    use crate::ui::tips::pair;
    let count = app.doc().pages.len();
    let mut range = match (st.all_pages, st.page_list) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("dialog.export_range"));
        ui.radio_value(&mut range, 0, tr("print.range_page"))
            .rich_tip(pair("print.range_page", "dialog.export_current_page_desc"));
        ui.radio_value(&mut range, 1, tr("dialog.all_pages"))
            .rich_tip(pair("dialog.all_pages", "dialog.export_every_page_desc"));
    });
    ui.horizontal(|ui| {
        ui.radio_value(&mut range, 2, tr("print.range_pages"))
            .rich_tip(pair("print.range_pages", "dialog.export_page_list_desc"));
        let field = ui.add_enabled(
            range == 2,
            egui::TextEdit::singleline(&mut st.pages)
                .hint_text(format!("1-{count}"))
                .desired_width(110.0),
        );
        field
            .rich_tip(pair("print.range_pages", "dialog.export_page_list_desc"))
            .rich_disabled_tip(pair("print.range_pages", "dialog.export_page_list_desc"));
    });
    st.all_pages = range != 0;
    st.page_list = range == 2;
    // Facing pages: the spreads as pages of their own (#1972).
    if app.doc().facing().is_some() && !st.selection_only {
        ui.checkbox(&mut st.spreads, tr("dialog.export_spreads"))
            .rich_tip(pair("dialog.export_spreads", "dialog.export_spreads_desc"));
    }
    let current = app
        .doc()
        .pages
        .iter()
        .position(|p| p.id == app.page)
        .unwrap_or(0);
    let n = st.page_indexes(count, current).len();
    if n > 1 && st.script.is_none() {
        let ext = EXPORT_FORMATS[st.format.min(EXPORT_FORMATS.len() - 1)].1;
        // A file a page for the formats that hold them all (#4875).
        if st.one_file_can_hold_the_pages(ext) {
            ui.checkbox(&mut st.separate_pages, tr("dialog.export_separate_pages"))
                .rich_tip(pair(
                    "dialog.export_separate_pages",
                    "dialog.export_separate_pages_desc",
                ));
        }
        let key = if st.one_file_holds_the_pages(ext) {
            "dialog.export_pages_in_one_file"
        } else {
            "dialog.export_file_per_page"
        };
        ui.label(
            egui::RichText::new(trf(key, &[("count", &n.to_string())])).color(Tokens::text_dim()),
        );
        if !st.one_file_holds_the_pages(ext) {
            ui.checkbox(&mut st.page_names, tr("dialog.export_page_names"))
                .rich_tip(pair("dialog.export_page_names", "dialog.export_page_names_desc"));
        }
    }
}

/// The pages Delete Page deletes, as indices (0 = the first): `from`
/// alone, or `from` through `to` in either order, kept to the `n` pages.
pub(crate) fn delete_page_range(from: usize, to: usize, through: bool, n: usize) -> (usize, usize) {
    let last = n.saturating_sub(1);
    let a = from.saturating_sub(1).min(last);
    let b = if through {
        to.saturating_sub(1).min(last)
    } else {
        a
    };
    (a.min(b), a.max(b))
}

/// Print > Layout: the imposition, the sheet and the gap between pages,
/// with a sketch of the first sheet.
/// A Custom sheet size saved in the layout fields goes into the
/// preferences (replacing one of that name, #591).
/// A layout preset saved, deleted, written to or read from a file in
/// the layout fields is done here (#1796).
pub(crate) fn take_saved_sheet(app: &mut App, st: &mut PrintState) {
    if let Some(paper) = crate::printers::take_chosen_paper() {
        st.take_printer_paper(&paper);
    }
    if let Some((name, size)) = st.sheet_to_save.take() {
        let list = &mut app.settings.printing.sheet_presets;
        list.retain(|(n, _)| *n != name);
        list.push((name, size));
    }
    use crate::prefs::LayoutPreset;
    match st.layout_preset_request.take() {
        Some(LayoutPresetRequest::Save(name)) => {
            let list = &mut app.settings.printing.layout_presets;
            list.retain(|p| p.name != name);
            list.push(LayoutPreset::from_state(&name, st));
            st.layout_preset = name;
        }
        Some(LayoutPresetRequest::Delete(name)) => {
            app.settings
                .printing
                .layout_presets
                .retain(|p| p.name != name);
            if st.layout_preset == name {
                st.layout_preset.clear();
            }
        }
        Some(LayoutPresetRequest::SaveFile) => {
            let name = if st.layout_preset.trim().is_empty() {
                tr("print.layout_file_default")
            } else {
                st.layout_preset.trim().to_string()
            };
            let text = LayoutPreset::from_state(&name, st).to_file();
            crate::files::Dialog::new()
                .add_filter(tr("print.layout_file"), &[LAYOUT_EXTENSION])
                .set_file_name(format!(
                    "{}.{LAYOUT_EXTENSION}",
                    crate::files::safe_file_name(&name)
                ))
                .save_bytes(app, text.into_bytes());
        }
        Some(LayoutPresetRequest::OpenFile) => {
            crate::files::Dialog::new()
                .add_filter(tr("print.layout_file"), &[LAYOUT_EXTENSION, "json"])
                .pick_file(app, |app, path| match crate::files::read(&path) {
                    Ok(bytes) => match LayoutPreset::from_file(&String::from_utf8_lossy(&bytes)) {
                        Some(p) => load_layout(app, &p),
                        None => app.status = tr("print.layout_file_bad"),
                    },
                    Err(e) => app.status = e.to_string(),
                });
        }
        None => {}
    }
}

/// The extension of print layout files (#1796).
pub const LAYOUT_EXTENSION: &str = "tdlayout";

/// A layout read from a file goes into the open Print Preview, else the
/// open Print dialog, and is kept as a preset of its name (#1796).
pub(crate) fn load_layout(app: &mut App, p: &crate::prefs::LayoutPreset) {
    let mut p = p.clone();
    if p.name.trim().is_empty() {
        p.name = tr("print.layout_file_default");
    }
    let list = &mut app.settings.printing.layout_presets;
    list.retain(|x| x.name != p.name);
    list.push(p.clone());
    if let Some(pv) = app.print_preview.as_mut() {
        p.apply(&mut pv.st);
    } else if let Dialog::Print(st) = &mut app.dialog {
        p.apply(st);
    }
    app.status = trf("print.layout_loaded", &[("name", &p.name)]);
}

/// The layout presets' rows at the top of the layout fields (#1796): the
/// list, "+" to keep the layout under a name, "-" to delete the chosen
/// preset (asked first), and the layout written to or read from a file.
/// The layout presets on their own, in a grid of their own: Print
/// Preview's first tab shows them with the option to put its sections in
/// tabs (#4531).
pub(crate) fn layout_presets(app: &App, ui: &mut Ui, st: &mut PrintState) {
    egui::Grid::new("print_layout_presets_tab")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| layout_preset_rows(app, ui, st));
}

fn layout_preset_rows(app: &App, ui: &mut Ui, st: &mut PrintState) {
    let presets = &app.settings.printing.layout_presets;
    // A preset whose settings were changed since is no longer chosen.
    let current = crate::prefs::LayoutPreset::from_state("", st);
    if !st.layout_preset.is_empty()
        && !presets
            .iter()
            .any(|p| p.name == st.layout_preset && p.same_layout(&current))
    {
        st.layout_preset.clear();
    }
    ui.label(tr("print.layout_preset"))
        .rich_tip(crate::ui::tips::keyed("print.layout_preset"));
    ui.horizontal(|ui| {
        let shown = if st.layout_preset.is_empty() {
            tr("print.layout_preset_none")
        } else {
            st.layout_preset.clone()
        };
        crate::ui::keynav::ComboBox::from_id_salt("print_layout_preset")
            .selected_text(shown)
            .width(130.0)
            .show_ui(ui, |ui| {
                if presets.is_empty() {
                    ui.label(tr("print.layout_preset_empty"));
                }
                for p in presets {
                    if ui
                        .selectable_label(p.name == st.layout_preset, &p.name)
                        .clicked()
                    {
                        p.apply(st);
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("print.layout_preset"));
        if ui
            .add(egui::Button::new("+").small())
            .rich_tip(crate::ui::tips::keyed("print.layout_preset_add"))
            .clicked()
        {
            st.layout_preset_typed = Some(st.layout_preset.clone());
            st.layout_preset_delete = None;
        }
        if ui
            .add_enabled(
                !st.layout_preset.is_empty(),
                egui::Button::new("\u{2212}").small(),
            )
            .rich_tip(crate::ui::tips::keyed("print.layout_preset_delete"))
            .clicked()
        {
            st.layout_preset_delete = Some(st.layout_preset.clone());
            st.layout_preset_typed = None;
        }
    });
    ui.end_row();
    // Naming the preset to save, in a row of its own.
    if let Some(mut name) = st.layout_preset_typed.take() {
        let mut keep = true;
        ui.label("");
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .desired_width(120.0)
                    .hint_text(tr("print.sheet_name")),
            );
            let typed = name.trim().to_string();
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .add_enabled(
                    !typed.is_empty(),
                    egui::Button::new(tr("dialog.ok")).small(),
                )
                .rich_tip(crate::ui::tips::keyed("print.layout_preset_add"))
                .clicked()
                || enter)
                && !typed.is_empty()
            {
                st.layout_preset_request = Some(LayoutPresetRequest::Save(typed));
                keep = false;
            }
            if ui
                .small_button(tr("dialog.cancel"))
                .rich_tip(tr("dialog.cancel"))
                .clicked()
            {
                keep = false;
            }
        });
        ui.end_row();
        if keep {
            st.layout_preset_typed = Some(name);
        }
    }
    if let Some(name) = st.layout_preset_delete.clone() {
        ui.label("");
        ui.horizontal(|ui| {
            ui.label(trf(
                "print.layout_preset_delete_question",
                &[("name", &name)],
            ));
            if ui
                .small_button(tr("dialog.yes"))
                .rich_tip(crate::ui::tips::keyed("dialog.yes"))
                .clicked()
            {
                st.layout_preset_request = Some(LayoutPresetRequest::Delete(name.clone()));
                st.layout_preset_delete = None;
            }
            if ui
                .small_button(tr("dialog.no"))
                .rich_tip(crate::ui::tips::keyed("dialog.no"))
                .clicked()
            {
                st.layout_preset_delete = None;
            }
        });
        ui.end_row();
    }
    ui.label("");
    ui.horizontal(|ui| {
        if ui
            .small_button(tr("print.layout_save_file"))
            .rich_tip(crate::ui::tips::keyed("print.layout_save_file"))
            .clicked()
        {
            st.layout_preset_request = Some(LayoutPresetRequest::SaveFile);
        }
        if ui
            .small_button(tr("print.layout_open_file"))
            .rich_tip(crate::ui::tips::keyed("print.layout_open_file"))
            .clicked()
        {
            st.layout_preset_request = Some(LayoutPresetRequest::OpenFile);
        }
    });
    ui.end_row();
}

/// The paper's margins kept clear (left, right, top, bottom, mm), in a
/// row: the Print dialog's Layout and Print Preview share them.
pub(crate) fn margin_fields(ui: &mut Ui, margins: &mut [f64; 4]) {
    ui.horizontal(|ui| {
        for (m, key) in margins.iter_mut().zip([
            "print.margin_left",
            "print.margin_right",
            "print.margin_top",
            "print.margin_bottom",
        ]) {
            ui.add(
                crate::ui::field::NumField::new(m)
                    .range(0.0..=200.0)
                    .speed(0.5)
                    .suffix(" mm")
                    .width(62.0),
            )
            .rich_tip(tr(key));
        }
    });
}

/// The crop marks' length, gap from the page and width, and the marks
/// between the pages, under Crop marks (Print dialog and Print Preview).
pub(crate) fn crop_mark_fields(ui: &mut Ui, st: &mut PrintState) {
    if !st.crop_marks {
        return;
    }
    let field = |ui: &mut Ui, key: &str, v: &mut f64, lo: f64, hi: f64| {
        ui.label(tr(key));
        ui.add(
            crate::ui::field::NumField::new(v)
                .range(lo..=hi)
                .speed(0.1)
                .suffix(" mm")
                .width(52.0),
        )
        .rich_tip(crate::ui::tips::keyed(key));
    };
    ui.horizontal_wrapped(|ui| {
        field(ui, "print.crop_length", &mut st.crop_length, 1.0, 10.0);
        field(ui, "print.crop_offset", &mut st.crop_offset, 0.0, 6.0);
        field(ui, "print.crop_width", &mut st.crop_width, 0.02, 1.0);
    });
    ui.checkbox(&mut st.crop_between, tr("print.crop_between"))
        .rich_tip(crate::ui::tips::keyed("print.crop_between"));
}

/// Tile (a poster): the sheet printed in tiles of the Sheet field's
/// paper, their overlap, the tiles across (which sets the scale) and the
/// trim marks with each tile's name.
fn tile_rows(app: &App, ui: &mut Ui, st: &mut PrintState) {
    ui.label(tr("print.tile"))
        .rich_tip(crate::ui::tips::keyed("print.tile"));
    ui.checkbox(&mut st.tile, tr("print.tile_on"))
        .rich_tip(crate::ui::tips::keyed("print.tile"));
    ui.end_row();
    if !st.tile {
        return;
    }
    let t = st.tiling();
    // The first page printed at the print scale, for the tiles' count.
    let page = app
        .doc()
        .pages
        .first()
        .map(|p| p.size)
        .unwrap_or(Size::new(210.0, 297.0));
    let k = if st.fit_to_page {
        1.0
    } else {
        st.scale / 100.0
    };
    let size = Size::new(page.width * k, page.height * k);
    let (nx, ny) = t.count(size);
    ui.label("");
    ui.horizontal(|ui| {
        ui.label(tr("print.tile_overlap"));
        ui.add(
            crate::ui::field::NumField::new(&mut st.tile_overlap)
                .range(0.0..=100.0)
                .suffix(" mm")
                .width(60.0),
        )
        .rich_tip(crate::ui::tips::keyed("print.tile_overlap"));
    });
    ui.end_row();
    ui.label("");
    ui.horizontal(|ui| {
        ui.label(tr("print.tile_across"));
        let mut across = nx as u32;
        let r = ui
            .add(crate::ui::field::NumField::new(&mut across).range(1..=50))
            .rich_tip(crate::ui::tips::keyed("print.tile_across"));
        if r.changed() && across as usize != nx {
            // The scale that makes the page that many tiles wide.
            let a = t.area();
            let o = t.overlap.min(a.width().min(a.height()) / 2.0);
            let want = f64::from(across) * (a.width() - o) + o - 0.5;
            st.fit_to_page = false;
            st.scale = (want / page.width.max(1e-6) * 100.0).clamp(1.0, 1000.0);
        }
        ui.label(trf(
            "print.tile_count",
            &[("x", &nx.to_string()), ("y", &ny.to_string())],
        ));
    });
    ui.end_row();
    ui.label("");
    ui.checkbox(&mut st.tile_marks, tr("print.tile_marks"))
        .rich_tip(crate::ui::tips::keyed("print.tile_marks"));
    ui.end_row();
    ui.label("");
    ui.checkbox(&mut st.show_tiles, tr("print.tile_show"))
        .rich_tip(crate::ui::tips::keyed("print.tile_show"));
    ui.end_row();
}

/// The Pages per sheet menu beside the grid (#4735): 2 up to 128 up,
/// each laid out as the grid that prints the pages largest on the sheet,
/// and Most that fit, the grid that holds the most pages at their own
/// size (the pages then keep their size).
fn pages_per_sheet_menu(app: &App, ui: &mut Ui, st: &mut PrintState) {
    use crate::imposition::{grid_for_count, most_that_fit, UP_PRESETS};
    let doc = app.doc();
    let page = doc
        .page(app.page)
        .map(|p| p.size)
        .ok()
        .or_else(|| doc.pages.first().map(|p| p.size))
        .unwrap_or(Size::new(210.0, 297.0));
    let sheet = st.sheet_size_for(page);
    let n = st.cols * st.rows;
    let shown = if UP_PRESETS.contains(&n) {
        trf("print.up_n", &[("n", &n.to_string())])
    } else {
        tr("print.up_menu")
    };
    crate::ui::keynav::ComboBox::from_id_salt("print_up_presets")
        .selected_text(shown)
        .width(110.0)
        .show_ui(ui, |ui| {
            for up in UP_PRESETS {
                let label = trf("print.up_n", &[("n", &up.to_string())]);
                if ui.selectable_label(n == up, label).clicked() {
                    let (c, r) = grid_for_count(up, page, sheet, st.gutter);
                    st.cols = c;
                    st.rows = r;
                    st.keep_size = false;
                }
            }
            ui.separator();
            let fits = ui
                .add_enabled(
                    sheet.is_some(),
                    crate::ui::btn_icons::Ib::new("print.up_most").frame(false),
                )
                .rich_tip(crate::ui::tips::keyed("print.up_most"));
            if fits.clicked() {
                if let Some(s) = sheet {
                    let [ml, mr, mt, mb] = st.margins;
                    let marks = if st.crop_marks || st.registration_marks || st.color_bars {
                        2.0 * crate::imposition::MARK_MARGIN
                    } else {
                        0.0
                    };
                    let room = Size::new(
                        s.width - ml.max(0.0) - mr.max(0.0) - marks,
                        s.height - mt.max(0.0) - mb.max(0.0) - marks,
                    );
                    let bleed = if st.bleed { st.bleed_limit.clamp(0.0, 50.0) } else { 0.0 };
                    let (c, r) = most_that_fit(page, room, st.gutter, bleed);
                    st.cols = c;
                    st.rows = r;
                    st.keep_size = true;
                    st.fit_to_page = false;
                    st.stretch_fit = false;
                }
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed("print.up_menu"));
}

/// Linked gaps (#2162): the one typed sets the other.
fn link_gaps(st: &mut PrintState, across_changed: bool, down_changed: bool) {
    if across_changed {
        st.gutter_y = st.gutter;
    } else if down_changed {
        st.gutter = st.gutter_y;
    }
}

pub(crate) fn print_layout_fields(app: &App, ui: &mut Ui, st: &mut PrintState) {
    ui.strong(tr("print.layout"));
    super::imposition_wizard::show(app, ui, st);
    ui.vertical(|ui| {
        ui.vertical(|ui| {
            egui::Grid::new("print_layout")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    layout_preset_rows(app, ui, st);
                    ui.label(tr("print.imposition"));
                    let kinds = [
                        "print.layout_as_is",
                        "print.layout_n_up",
                        "print.layout_booklet",
                        "print.layout_repeat",
                    ];
                    crate::ui::keynav::ComboBox::from_id_salt("print_layout_kind")
                        .selected_text(tr(kinds[st.layout_kind.min(3)]))
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            for (i, k) in kinds.iter().enumerate() {
                                ui.selectable_value(&mut st.layout_kind, i, tr(k));
                            }
                        });
                    ui.end_row();
                    if matches!(st.layout_kind, 1 | 3) {
                        ui.label(tr("print.grid"));
                        ui.horizontal(|ui| {
                            ui.add(crate::ui::field::NumField::new(&mut st.cols).range(1..=99));
                            ui.label("x");
                            ui.add(crate::ui::field::NumField::new(&mut st.rows).range(1..=99));
                            pages_per_sheet_menu(app, ui, st);
                        });
                        ui.end_row();
                    }
                    // Several pages per sheet: across, or down the
                    // columns (#1658).
                    if st.layout_kind == 1 {
                        let orders = [
                            "print.order_across",
                            "print.order_down",
                            "print.order_down_sheets",
                            "print.order_cut_stack",
                        ];
                        ui.label(tr("print.page_order"))
                            .rich_tip(crate::ui::tips::keyed("print.page_order"));
                        crate::ui::keynav::ComboBox::from_id_salt("print_page_order")
                            .selected_text(tr(orders[st.page_order.min(orders.len() - 1)]))
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                for (i, k) in orders.iter().enumerate() {
                                    ui.selectable_value(&mut st.page_order, i, tr(k))
                                        .rich_tip(crate::ui::tips::pair(k, &format!("{k}_desc")));
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::pair(
                                orders[st.page_order.min(orders.len() - 1)],
                                &format!("{}_desc", orders[st.page_order.min(orders.len() - 1)]),
                            ));
                        ui.end_row();
                        // Run the pages again until the sheet is full
                        // (#4806).
                        ui.label("");
                        ui.checkbox(&mut st.repeat_sequence, tr("print.repeat_sequence"))
                            .rich_tip(crate::ui::tips::keyed("print.repeat_sequence"));
                        ui.end_row();
                    }
                    ui.label(tr("print.sheet"));
                    ui.horizontal(|ui| {
                        let name = sheet_name;
                        crate::ui::keynav::ComboBox::from_id_salt("print_sheet")
                            .selected_text(name(st.sheet))
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for i in 0..=CUSTOM_SHEET {
                                    ui.selectable_value(&mut st.sheet, i, name(i));
                                }
                                // Custom sizes saved before (#591).
                                let saved = app.settings.printing.sheet_presets.clone();
                                if !saved.is_empty() {
                                    ui.separator();
                                }
                                for (n, size) in saved {
                                    let on = st.sheet == CUSTOM_SHEET && st.custom_sheet == size;
                                    if ui.selectable_label(on, n).clicked() {
                                        st.sheet = CUSTOM_SHEET;
                                        st.custom_sheet = size;
                                    }
                                }
                            });
                        ui.add_enabled(
                            st.sheet > 0,
                            egui::Checkbox::new(&mut st.landscape, tr("print.landscape")),
                        );
                    });
                    ui.end_row();
                    tile_rows(app, ui, st);
                    // The Custom size, and saving it under a name (#591).
                    if st.sheet >= CUSTOM_SHEET {
                        ui.label("");
                        ui.horizontal(|ui| {
                            ui.add(
                                crate::ui::field::NumField::new(&mut st.custom_sheet.width)
                                    .range(10.0..=5000.0)
                                    .speed(1.0)
                                    .suffix(" mm")
                                    .width(80.0),
                            );
                            ui.label("x");
                            ui.add(
                                crate::ui::field::NumField::new(&mut st.custom_sheet.height)
                                    .range(10.0..=5000.0)
                                    .speed(1.0)
                                    .suffix(" mm")
                                    .width(80.0),
                            );
                        });
                        ui.end_row();
                        ui.label("");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut st.sheet_name_typed)
                                    .desired_width(120.0)
                                    .hint_text(tr("print.sheet_name")),
                            );
                            let name = st.sheet_name_typed.trim().to_string();
                            if ui
                                .add_enabled(
                                    !name.is_empty(),
                                    crate::ui::btn_icons::Ib::new("print.sheet_save"),
                                )
                                .clicked()
                            {
                                st.sheet_to_save = Some((name, st.custom_sheet));
                                st.sheet_name_typed.clear();
                            }
                        });
                        ui.end_row();
                    }
                    if st.sheet > 0 {
                        ui.label("");
                        ui.checkbox(&mut st.stretch_fit, tr("print.stretch_fit"))
                            .rich_tip(tr("print.stretch_fit_tip"));
                        ui.end_row();
                    }
                    if matches!(st.layout_kind, 1 | 3) {
                        // Across and down, each its own (#1795), or
                        // linked by the lock so one value sets both
                        // (#2162).
                        ui.label(tr("print.gutter"));
                        let mut across_changed = false;
                        let mut down_changed = false;
                        ui.horizontal(|ui| {
                            across_changed = ui
                                .add(
                                    crate::ui::field::NumField::new(&mut st.gutter)
                                        .range(0.0..=50.0)
                                        .speed(0.5)
                                        .suffix(" mm"),
                                )
                                .rich_tip(crate::ui::tips::pair(
                                    "print.gap_across",
                                    "print.gap_across_tip",
                                ))
                                .changed();
                            ui.label(tr("print.gap_across"));
                            if crate::ui::propbar::pic_button(
                                ui,
                                crate::ui::propbar::Pic::Lock(st.gaps_linked),
                                &tr("print.gaps_linked_tip"),
                                true,
                                st.gaps_linked,
                            )
                            .clicked()
                            {
                                st.gaps_linked = !st.gaps_linked;
                                if st.gaps_linked {
                                    st.gutter_y = st.gutter;
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.horizontal(|ui| {
                            down_changed = ui
                                .add(
                                    crate::ui::field::NumField::new(&mut st.gutter_y)
                                        .range(0.0..=50.0)
                                        .speed(0.5)
                                        .suffix(" mm"),
                                )
                                .rich_tip(crate::ui::tips::pair(
                                    "print.gap_down",
                                    "print.gap_down_tip",
                                ))
                                .changed();
                            ui.label(tr("print.gap_down"));
                        });
                        ui.end_row();
                        if st.gaps_linked {
                            link_gaps(st, across_changed, down_changed);
                        }
                        ui.label("");
                        ui.checkbox(&mut st.back_side, tr("print.back_side"))
                            .rich_tip(tr("print.back_side_tip"));
                        ui.end_row();
                    }
                    if st.sheet > 0 {
                        ui.label("");
                        ui.checkbox(&mut st.keep_size, tr("print.keep_size"))
                            .rich_tip(tr("print.keep_size_tip"));
                        ui.end_row();
                    }
                    // The paper's margins kept clear: typed here, or in
                    // Print Preview their dashed lines dragged on the
                    // sheet (#580, #582, #909).
                    ui.label(tr("print.paper_margins"))
                        .rich_tip(tr("print.margins"));
                    margin_fields(ui, &mut st.margins);
                    ui.end_row();
                });
            if st.layout_kind == 2 {
                ui.add_space(6.0);
                booklet_fields(ui, st);
            }
        });
        ui.add_space(8.0);
        // A sketch of the first sheet and the sheet count, for the pages
        // the print puts on the sheets.
        let doc_pages = printed_page_sizes(app, st);
        let options = crate::export::print_layout(app, st, app.doc());
        let plan = crate::imposition::plan(&doc_pages, &options);
        // Tiled, each sheet prints as tiles of the paper (#5746: the
        // sketch showed one sheet and "Sheets: 1" whatever the tiles).
        let tiling = st.tile.then(|| st.tiling());
        let sheet_count: usize = match &tiling {
            Some(t) => plan
                .iter()
                .map(|s| {
                    let (nx, ny) = t.count(s.size);
                    nx * ny
                })
                .sum(),
            None => plan.len(),
        };
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(220.0, 180.0), egui::Sense::hover());
            if let Some(sheet) = plan.first() {
                let k = (r.width() / sheet.size.width as f32)
                    .min(r.height() / sheet.size.height as f32);
                let w = sheet.size.width as f32 * k;
                let h = sheet.size.height as f32 * k;
                let o = r.center() - egui::vec2(w / 2.0, h / 2.0);
                // Pages kept at their size may run off the sheet: the
                // sketch shows the sheet's part of them.
                let p = ui
                    .painter()
                    .with_clip_rect(egui::Rect::from_min_size(o, egui::vec2(w, h)).expand(1.0));
                p.rect(
                    egui::Rect::from_min_size(o, egui::vec2(w, h)),
                    0.0,
                    crate::theme::Tokens::field(),
                    egui::Stroke::new(1.0, Tokens::control_border()),
                    egui::StrokeKind::Inside,
                );
                for c in &sheet.cells {
                    // Sheet y runs up; the sketch's down.
                    let cell = egui::Rect::from_min_max(
                        egui::pos2(o.x + c.trim.x0 as f32 * k, o.y + h - c.trim.y1 as f32 * k),
                        egui::pos2(o.x + c.trim.x1 as f32 * k, o.y + h - c.trim.y0 as f32 * k),
                    );
                    let fill = if c.page.is_some() {
                        egui::Color32::from_rgb(0xDD, 0xEB, 0xF7)
                    } else {
                        crate::theme::Tokens::control_fill()
                    };
                    p.rect(
                        cell,
                        0.0,
                        fill,
                        egui::Stroke::new(1.0, Tokens::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                    if let Some(n) = c.page {
                        p.text(
                            cell.center(),
                            egui::Align2::CENTER_CENTER,
                            (n + 1).to_string(),
                            egui::FontId::proportional(11.0),
                            Tokens::text(),
                        );
                    }
                }
                // The tiles over the sheet, each with its name, as they
                // print (overlapping by the overlap).
                if let Some(t) = &tiling {
                    let parts = crate::imposition::tile_parts(t, sheet.size);
                    if parts.len() > 1 {
                        for (part, name) in parts {
                            let tile = egui::Rect::from_min_max(
                                egui::pos2(
                                    o.x + part.x0 as f32 * k,
                                    o.y + h - part.y1 as f32 * k,
                                ),
                                egui::pos2(
                                    o.x + part.x1 as f32 * k,
                                    o.y + h - part.y0 as f32 * k,
                                ),
                            );
                            p.rect_stroke(
                                tile,
                                0.0,
                                egui::Stroke::new(1.0, Tokens::text_dim()),
                                egui::StrokeKind::Inside,
                            );
                            p.text(
                                tile.left_top() + egui::vec2(3.0, 2.0),
                                egui::Align2::LEFT_TOP,
                                name,
                                egui::FontId::proportional(9.0),
                                Tokens::text_dim(),
                            );
                        }
                    }
                }
            }
            ui.label(
                egui::RichText::new(trf("print.sheets", &[("n", &sheet_count.to_string())]))
                    .color(Tokens::text_dim()),
            );
            if st.layout_kind == 2 {
                ui.label(
                    egui::RichText::new(booklet_summary(doc_pages.len(), &st.booklet()))
                        .color(Tokens::text_dim()),
                );
            }
            if crate::imposition::overflows(&plan) {
                ui.colored_label(ui.visuals().warn_fg_color, tr("print.keep_size_overflow"));
            }
        });
    });
}

/// The sizes of the pages the print puts on the sheets, in printing
/// order: the pages of the chosen range, list or odd or even choice
/// (`export::printed_pages`, the same set `export::print_sheets`
/// imposes), or the selection as one page the size of the area it covers
/// (#1001). The Layout sketch, its sheet count and the booklet summary
/// count these, so a booklet of pages 1 to 20 of a hundred reports twenty
/// pages, not a hundred (#788).
pub(crate) fn printed_page_sizes(app: &App, st: &PrintState) -> Vec<Size> {
    if st.range == 3 && !st.selection_on_page {
        if let Some(size) = selection_print_size(app) {
            return vec![size];
        }
    }
    let pages = &app.doc().pages;
    crate::export::printed_pages(app, st)
        .into_iter()
        .filter_map(|i| pages.get(i).map(|p| p.size))
        .collect()
}

/// The Booklet layout's fields under the layout grid: the binding (two
/// pictured choices), sheets per signature or creep, and the gap between
/// the pages of a spread (#788, #947).
fn booklet_fields(ui: &mut Ui, st: &mut PrintState) {
    ui.label(tr("print.binding"));
    ui.horizontal(|ui| {
        for (i, key) in ["print.saddle_stitch", "print.perfect_bound"]
            .iter()
            .enumerate()
        {
            if binding_choice(ui, st.booklet_binding == i, i == 1, &tr(key))
                .rich_tip(crate::ui::tips::keyed(key))
                .clicked()
            {
                st.booklet_binding = i;
            }
        }
    });
    egui::Grid::new("print_booklet")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| booklet_rows(ui, st));
    // The fold arrows here too, beside the signature settings, not only
    // on the Prepress tab (#5232).
    ui.checkbox(&mut st.fold_arrows, tr("print.fold_arrows"))
        .rich_tip(crate::ui::tips::pair("print.fold_arrows", "print.fold_arrows_tip"));
    fold_arrows_inside_box(ui, st);
}

/// "On the pages" under Fold arrows (#5245): offered while the arrows
/// are on.
fn fold_arrows_inside_box(ui: &mut Ui, st: &mut PrintState) {
    if st.fold_arrows {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.checkbox(&mut st.fold_arrows_inside, tr("print.fold_arrows_inside"))
                .rich_tip(crate::ui::tips::pair(
                    "print.fold_arrows_inside",
                    "print.fold_arrows_inside_tip",
                ));
        });
    }
}

fn booklet_rows(ui: &mut Ui, st: &mut PrintState) {
    // Pages on each side of the sheet: one fold, or a large sheet folded
    // into a signature of 8 to 128 pages (#3380, #4279, #4877).
    let ups = [
        "print.booklet_up_2",
        "print.booklet_up_4",
        "print.booklet_up_8",
        "print.booklet_up_16",
        "print.booklet_up_32",
        "print.booklet_up_64",
    ];
    ui.label(tr("print.booklet_up"))
        .rich_tip(crate::ui::tips::keyed("print.booklet_up"));
    egui::ComboBox::from_id_salt("print_booklet_up")
        .selected_text(tr(ups[st.booklet_up.min(ups.len() - 1)]))
        .show_ui(ui, |ui| {
            for (i, key) in ups.iter().enumerate() {
                ui.selectable_value(&mut st.booklet_up, i, tr(key));
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed("print.booklet_up"));
    ui.end_row();
    // Where the booklet is bound: at the side, or at the top for a
    // landscape booklet (#4515).
    ui.label(tr("print.booklet_bound"))
        .rich_tip(crate::ui::tips::keyed("print.booklet_bound"));
    ui.horizontal(|ui| {
        ui.radio_value(&mut st.booklet_top, false, tr("print.booklet_bound_side"))
            .rich_tip(crate::ui::tips::keyed("print.booklet_bound"));
        ui.radio_value(&mut st.booklet_top, true, tr("print.booklet_bound_top"))
            .rich_tip(crate::ui::tips::keyed("print.booklet_bound"));
    });
    ui.end_row();
    // Which way the pages turn: left to right, or right to left for
    // Arabic, Hebrew and Urdu (#5592).
    ui.label(tr("print.booklet_direction"))
        .rich_tip(crate::ui::tips::keyed("print.booklet_direction"));
    ui.horizontal(|ui| {
        ui.radio_value(&mut st.booklet_rtl, false, tr("print.booklet_ltr"))
            .rich_tip(crate::ui::tips::keyed("print.booklet_direction"));
        ui.radio_value(&mut st.booklet_rtl, true, tr("print.booklet_rtl"))
            .rich_tip(crate::ui::tips::keyed("print.booklet_direction"));
    });
    ui.end_row();
    if st.booklet_binding == 1 && st.booklet_up == 0 {
        ui.label(tr("print.signature_sheets"))
            .rich_tip(crate::ui::tips::keyed("print.signature_sheets"));
        ui.add(crate::ui::field::NumField::new(&mut st.signature_sheets).range(1..=32))
            .rich_tip(crate::ui::tips::keyed("print.signature_sheets"));
        ui.end_row();
    } else {
        // Creep: saddle stitch, or any folded signature (#4280).
        ui.label(tr("print.creep"))
            .rich_tip(crate::ui::tips::keyed("print.creep"));
        ui.add(
            crate::ui::field::NumField::new(&mut st.creep)
                .range(0.0..=20.0)
                .speed(0.05)
                .max_decimals(2)
                .suffix(" mm"),
        )
        .rich_tip(crate::ui::tips::keyed("print.creep"));
        ui.end_row();
    }
    ui.label(tr("print.booklet_gap"))
        .rich_tip(crate::ui::tips::keyed("print.booklet_gap"));
    ui.add(
        crate::ui::field::NumField::new(&mut st.booklet_gap)
            .range(0.0..=100.0)
            .speed(0.5)
            .suffix(" mm"),
    )
    .rich_tip(crate::ui::tips::keyed("print.booklet_gap"));
    ui.end_row();
}

/// A binding choice: a small picture of the folded sheets seen from the
/// top, the spine at the bottom, and its name under it. Saddle stitch
/// nests the sheets inside one another with a staple through the fold;
/// perfect bound stacks separate folded signatures on a glued spine.
fn binding_choice(ui: &mut Ui, on: bool, perfect: bool, label: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(96.0, 62.0), egui::Sense::click());
    let p = ui.painter();
    let fill = if on {
        Tokens::ACCENT.gamma_multiply(0.18)
    } else if resp.hovered() {
        Tokens::control_fill()
    } else {
        egui::Color32::TRANSPARENT
    };
    let border = if on {
        Tokens::ACCENT
    } else {
        Tokens::control_border()
    };
    p.rect(
        r,
        3.0,
        fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let ink = egui::Stroke::new(1.3, Tokens::text());
    let (top, spine_y) = (r.top() + 8.0, r.top() + 38.0);
    if perfect {
        // Three signatures side by side, each folded on its own, on a
        // glued spine.
        for k in 0..3 {
            let x = r.center().x + (k as f32 - 1.0) * 16.0;
            for a in [5.0, 8.0] {
                p.line_segment([egui::pos2(x, spine_y), egui::pos2(x - a, top)], ink);
                p.line_segment([egui::pos2(x, spine_y), egui::pos2(x + a, top)], ink);
            }
        }
        p.line_segment(
            [
                egui::pos2(r.center().x - 22.0, spine_y + 2.5),
                egui::pos2(r.center().x + 22.0, spine_y + 2.5),
            ],
            egui::Stroke::new(2.0, Tokens::text()),
        );
    } else {
        // Sheets nested in one another, stapled through the fold.
        let x = r.center().x;
        for k in 0..3 {
            let y = spine_y - 5.0 * k as f32;
            p.line_segment([egui::pos2(x, y), egui::pos2(x - 22.0, top)], ink);
            p.line_segment([egui::pos2(x, y), egui::pos2(x + 22.0, top)], ink);
        }
        p.line_segment(
            [egui::pos2(x, spine_y - 9.0), egui::pos2(x, spine_y + 3.0)],
            egui::Stroke::new(2.0, Tokens::text()),
        );
    }
    p.text(
        egui::pos2(r.center().x, r.bottom() - 4.0),
        egui::Align2::CENTER_BOTTOM,
        label,
        egui::FontId::proportional(11.0),
        Tokens::text(),
    );
    resp
}

/// The booklet's page count, the blanks added and the sheets it takes.
pub fn booklet_summary(pages: usize, b: &crate::imposition::Booklet) -> String {
    let info = crate::imposition::booklet_info(pages, b);
    let mut s = trf(
        "print.booklet_pages",
        &[
            ("n", &info.pages.to_string()),
            ("blanks", &info.blanks.to_string()),
            ("sheets", &info.sheets.to_string()),
        ],
    );
    if b.binding == crate::imposition::Binding::PerfectBound {
        s.push('\n');
        s.push_str(&trf(
            "print.booklet_signatures",
            &[("n", &info.signatures.to_string())],
        ));
    }
    s
}

/// A titled frame around a group of the Print dialog's options.
fn print_group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.strong(title);
        add(ui);
    });
}

fn print_dialog(app: &mut App, ctx: &Context, st: &mut PrintState, close: &mut bool) {
    take_saved_sheet(app, st);
    if app.poll_printers(st) {
        // Look again shortly while the list is read.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let preview_was = app.settings.printing.inline_preview;
    window(ctx, tr("dialog.print")).show(ctx, |ui| {
        let issues = if app.settings.printing.preflight {
            st.preflight
                .get_or_insert_with(|| crate::ui::preflight_dialog::issues_of(app))
                .clone()
        } else {
            Vec::new()
        };
        let issues_tab = if issues.is_empty() {
            tr("print.tab_no_issues")
        } else {
            trf("print.tab_issues", &[("n", &issues.len().to_string())])
        };
        let tabs = [
            tr("print.tab_general"),
            tr("print.tab_color"),
            tr("print.tab_composite"),
            tr("print.tab_layout"),
            tr("print.tab_prepress"),
            tr("print.tab_postscript"),
            issues_tab,
        ];
        const TAB_DESCS: [&str; 7] = [
            "print.tab_general_desc",
            "print.tab_color_desc",
            "print.tab_composite_desc",
            "print.tab_layout_desc",
            "print.tab_prepress_desc",
            "print.tab_postscript_desc",
            "print.tab_issues_desc",
        ];
        ui.horizontal_wrapped(|ui| {
            for (i, t) in tabs.iter().enumerate() {
                if i == 6 && !app.settings.printing.preflight {
                    continue;
                }
                ui.selectable_value(&mut st.tab, i, t.as_str())
                    .rich_tip_with(|| format!("{t}\n{}", tr(TAB_DESCS[i])));
            }
            if matches!(
                crate::files::FolderUse::ExportAssets.action(),
                crate::files::FolderAction::PickFolder(_)
            ) {
                ui.selectable_value(&mut st.tab, 7, tr("p07.title"))
                    .rich_tip(crate::ui::tips::pair("p07.title", "p07.hint"));
            }
        });
        ui.separator();
        if st.tab == 7 {
            ui.set_min_width(520.0);
            crate::batch_output::show(app, ui, st, close);
            return;
        }
        ui.horizontal_top(|ui| {
            egui::Frame::new().show(ui, |ui| {
                ui.set_min_size(egui::vec2(560.0, 380.0));
                ui.set_max_width(560.0);
                // Top down, as before the pane stood beside it.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| match st.tab {
                    1 => print_tab_color(ui, st),
                    2 => print_tab_composite(ui, st),
                    3 => print_tab_layout(app, ui, st),
                    4 => print_tab_prepress(app, ui, st),
                    5 => print_tab_postscript(app, ui, st),
                    6 => print_tab_issues(app, ui, &issues, close),
                    _ => {
                        if let Some(p) = print_tab_general(app, ui, st) {
                            if let Err(e) = crate::printers::open_properties(&p) {
                                app.status = e;
                            }
                        }
                    }
                });
            });
            // The sheets as they print, beside the settings (#4837).
            if app.settings.printing.inline_preview {
                // Space, not a separator: one stands as tall as the
                // room the dialog may grow to.
                ui.add_space(12.0);
                crate::ui::print_preview::inline_preview(app, ui, st);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .ibutton("menu.file.print_preview")
                .rich_tip(crate::ui::tips::pair(
                    "menu.file.print_preview",
                    "print.preview_desc",
                ))
                .clicked()
            {
                app.print_preview(Some(st.clone()));
                if let Some(pv) = app.print_preview.as_mut() {
                    pv.back_to_print = true;
                }
                *close = true;
            }
            // The preview beside the settings, on or off, kept for the
            // next Print dialog (#4837).
            if ui
                .itoggle(&mut app.settings.printing.inline_preview, "print.inline_preview")
                .rich_tip(crate::ui::tips::pair(
                    "print.inline_preview",
                    "print.inline_preview_desc",
                ))
                .changed()
            {
                app.settings.save();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .ibutton("print.apply")
                    .rich_tip(crate::ui::tips::keyed("print.apply"))
                    .clicked()
                {
                    app.settings.printing.remember(st);
                    app.settings.save();
                    // The range is the session's: the next Print dialog
                    // starts with it (#4531).
                    app.print_range_applied =
                        Some((st.range, st.pages.clone(), st.parity, st.copies));
                }
                if ui
                    .button(tr("dialog.cancel"))
                    .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                    .clicked()
                {
                    *close = true;
                }
                // While the first printer list is read, a print to a
                // printer waits for it (#614).
                let waiting =
                    st.destination == 0 && st.looking_for_printers && st.printers.is_empty();
                // Enter prints, as Print is the dialog's default button
                // (Ctrl+P then Enter, #3337), unless a box being typed in
                // or an open list takes it.
                let enter = !waiting
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none())
                    && !ui.memory(|m| m.focused().is_some())
                    && !egui::Popup::is_any_open(ui.ctx());
                if ui
                    .add_enabled(!waiting, crate::ui::btn_icons::Ib::new("dialog.print"))
                    .rich_tip(crate::ui::tips::pair("dialog.print", "print.print_desc"))
                    .rich_disabled_tip(crate::ui::tips::pair("dialog.print", "print.print_desc"))
                    .clicked()
                    || enter
                {
                    match crate::export::print(app, st) {
                        Ok(msg) if !msg.is_empty() => app.status = msg,
                        Ok(_) => {}
                        Err(e) => app.status = format!("{}: {e}", tr("dialog.print_failed")),
                    }
                    if st.destination == 0 {
                        app.printer_last = st.printer.clone();
                    }
                    if app.settings.printing.remember_last {
                        app.settings.printing.remember(st);
                        app.settings.save();
                    }
                    *close = true;
                }
            });
        });
    });
    if *close || st.tab != 7 {
        crate::batch_output::clear(ctx);
    }
    if *close || !app.settings.printing.inline_preview {
        app.print_inline = None;
    }
    // The preview pane turned off: the dialog fits the settings again
    // instead of keeping the room the pane took (#5124).
    if preview_was && !app.settings.printing.inline_preview {
        crate::ui::chrome::forget_widest(ctx, tr("dialog.print"));
    }
    // The tiles on the page stay after the dialog closes, until turned
    // off here (#4562).
    app.print_tiles = (st.tile && st.show_tiles).then(|| {
        let k = if st.fit_to_page {
            1.0
        } else {
            st.scale / 100.0
        };
        (st.tiling(), k)
    });
}

/// The prompt between the two sides of a manual two-sided print: turn
/// the printed stack over and put it back, then Print backs (with the
/// backs from the last sheet when ticked) or Cancel.
fn duplex_backs_prompt(app: &mut App, ctx: &Context) {
    let Some(mut st) = app.duplex_backs.take() else {
        return;
    };
    let (backs, cancel) = (tr("print.duplex_print_backs"), tr("dialog.cancel"));
    match crate::ui::chrome::message_box_check(
        ctx,
        crate::ui::chrome::MessageIcon::Info,
        &tr("print.duplex_turn"),
        &[&backs, &cancel],
        &tr("print.duplex_reverse"),
        &mut st.duplex_reverse,
    ) {
        Some(0) => match crate::export::print_duplex_side(app, &st, true) {
            Ok(msg) if !msg.is_empty() => app.status = msg,
            Ok(_) => {}
            Err(e) => app.status = format!("{}: {e}", tr("dialog.print_failed")),
        },
        Some(_) => {}
        None => app.duplex_backs = Some(st),
    }
}

/// The name of the destination that leaves the printer to the system:
/// the PDF viewer, or on Android the system's print service (#1398).
pub fn print_service_key() -> &'static str {
    if crate::files::ANDROID {
        "print.dest_android"
    } else {
        "print.dest_viewer"
    }
}

/// The destination list (the system's printers in name order, then the
/// PDF viewer and the file destinations), `width` wide, and the button
/// of the chosen printer's own settings; the printer whose Properties
/// button was clicked. The Print dialog's General tab and Print Preview
/// show it (#614, #792).
pub fn destination_row(ui: &mut Ui, st: &mut PrintState, width: f32) -> Option<String> {
    let mut properties = None;
    let dests = [print_service_key(), "print.dest_pdf", "print.dest_ps"];
    let on_printer = st.destination == 0 && st.printer.is_some();
    let selected = match (&st.printer, st.destination) {
        (Some(p), 0) => p.clone(),
        _ => tr(dests[st.destination.min(2)]),
    };
    ui.horizontal(|ui| {
        // A long name (Android's print service) is cut with an ellipsis
        // so the list keeps its width: it widened Print Preview's bar
        // past a phone's screen (#2666). The room is the list's width:
        // in a wrapping row the row's whole width would be offered.
        ui.set_max_width(width + ui.spacing().item_spacing.x + 24.0);
        crate::ui::keynav::ComboBox::from_id_salt("print_destination")
            .selected_text(selected)
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                if st.looking_for_printers && st.printers.is_empty() {
                    ui.add_enabled(false, egui::Label::new(tr("print.looking")));
                }
                for p in st.printers.clone() {
                    let is = on_printer && st.printer.as_deref() == Some(p.name.as_str());
                    if ui.selectable_label(is, &p.name).clicked() {
                        st.destination = 0;
                        st.printer = Some(p.name.clone());
                        st.printer_picked = true;
                    }
                }
                for (i, d) in dests.iter().enumerate() {
                    let is = st.destination == i && (i != 0 || !on_printer);
                    if ui.selectable_label(is, tr(d)).clicked() {
                        st.destination = i;
                        st.printer_picked = true;
                        if i == 0 {
                            st.printer = None;
                        }
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("print.printer"));
        // The printer's own settings (#614).
        let gear = ui
            .add_enabled(
                on_printer,
                egui::Button::new("").min_size(egui::vec2(24.0, 22.0)),
            )
            .rich_tip(crate::ui::tips::keyed("print.properties"))
            .rich_disabled_tip(crate::ui::tips::keyed("print.properties"));
        crate::ui::icons::draw_action(
            ui.painter(),
            egui::Rect::from_center_size(gear.rect.center(), egui::vec2(16.0, 16.0)),
            crate::ui::icons::Action::Options,
            if on_printer {
                Tokens::icon()
            } else {
                Tokens::icon_off()
            },
        );
        if gear.clicked() {
            properties = st.printer.clone();
        }
    });
    properties
}

/// The choice of every page, the odd ones or the even ones, for the
/// whole drawing or the pages listed (greyed out for the current page
/// and the selection), as wide as its longest choice (#951).
pub fn parity_combo(ui: &mut Ui, st: &mut PrintState, id: &str) {
    let keys = [
        "print.odd_and_even",
        "options.scope_odd",
        "options.scope_even",
    ];
    let names = keys.map(tr);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = names
        .iter()
        .map(|n| {
            ui.fonts_mut(|f| f.layout_no_wrap(n.clone(), font.clone(), egui::Color32::WHITE))
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    ui.add_enabled_ui(matches!(st.range, 0 | 2), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt(id)
            .selected_text(names[st.parity.min(2)].clone())
            .width(widest + 2.0 * ui.spacing().button_padding.x + ui.spacing().icon_width)
            .show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    ui.selectable_value(&mut st.parity, i, n.clone());
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair("print.parity", "print.parity_desc"))
            .rich_disabled_tip(crate::ui::tips::pair("print.parity", "print.parity_desc"));
    });
}

/// The General tab; the printer whose Properties button was clicked.
fn print_tab_general(app: &App, ui: &mut Ui, st: &mut PrintState) -> Option<String> {
    let mut properties = None;
    print_group(ui, &tr("print.destination"), |ui| {
        egui::Grid::new("print_dest")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("print.printer"));
                if let Some(p) = destination_row(ui, st, 300.0) {
                    properties = Some(p);
                }
                ui.end_row();
                ui.label(tr("print.orientation"));
                let ors = [
                    "print.orient_match",
                    "print.orient_portrait",
                    "print.orient_landscape",
                ];
                crate::ui::keynav::ComboBox::from_id_salt("print_orientation")
                    .selected_text(tr(ors[st.orientation.min(2)]))
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        for (i, o) in ors.iter().enumerate() {
                            if ui.selectable_value(&mut st.orientation, i, tr(o)).clicked() && i > 0
                            {
                                st.landscape = i == 2;
                            }
                        }
                    })
                    .response
                    .rich_tip(crate::ui::tips::keyed("print.orientation"));
                ui.end_row();
                // What the system says of the printer chosen (#614).
                let on_printer = st.destination == 0 && st.printer.is_some();
                let chosen = st
                    .printers
                    .iter()
                    .find(|p| on_printer && st.printer.as_deref() == Some(p.name.as_str()));
                let rows = [
                    ("print.status", chosen.map(|p| tr(p.state.key()))),
                    ("print.location", chosen.map(|p| p.location.clone())),
                    ("print.comment", chosen.map(|p| p.comment.clone())),
                ];
                for (key, value) in rows {
                    ui.label(tr(key));
                    ui.label(value.unwrap_or_default());
                    ui.end_row();
                }
            });
    });
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(270.0);
            print_group(ui, &tr("print.range"), |ui| {
                ui.radio_value(&mut st.range, 0, tr("print.range_document"))
                    .rich_tip(crate::ui::tips::keyed("print.range_document"));
                ui.radio_value(&mut st.range, 1, tr("print.range_page"))
                    .rich_tip(crate::ui::tips::keyed("print.range_page"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut st.range, 2, tr("print.range_pages"))
                        .rich_tip(crate::ui::tips::keyed("print.range_pages"));
                    ui.add_enabled(
                        st.range == 2,
                        egui::TextEdit::singleline(&mut st.pages)
                            .hint_text(format!("1-{}", app.doc().pages.len()))
                            .desired_width(110.0),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "print.page_list",
                        "print.page_list_desc",
                    ))
                    .rich_disabled_tip(crate::ui::tips::pair(
                        "print.page_list",
                        "print.page_list_desc",
                    ));
                });
                ui.add_enabled_ui(!app.selection.is_empty(), |ui| {
                    ui.radio_value(&mut st.range, 3, tr("print.range_selection"))
                        .rich_tip(crate::ui::tips::keyed("print.range_selection"))
                        .rich_disabled_tip(crate::ui::tips::keyed("print.range_selection"));
                });
                if st.range == 3 {
                    ui.indent("print_selection_on_page", |ui| {
                        ui.checkbox(&mut st.selection_on_page, tr("print.selection_on_page"))
                            .rich_tip(crate::ui::tips::keyed("print.selection_on_page"));
                    });
                }
                parity_combo(ui, st, "print_parity");
            });
        });
        ui.vertical(|ui| {
            print_group(ui, &tr("print.copies"), |ui| {
                crate::ui::tips::tip_over(
                    ui,
                    crate::ui::tips::keyed("print.number_of_copies"),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr("print.number_of_copies"));
                            ui.add(crate::ui::field::NumField::new(&mut st.copies).range(1..=999));
                        })
                    },
                );
                ui.add_enabled(
                    st.copies > 1,
                    egui::Checkbox::new(&mut st.collate, tr("print.collate")),
                )
                .rich_tip(crate::ui::tips::keyed("print.collate"))
                .rich_disabled_tip(crate::ui::tips::keyed("print.collate"));
                ui.checkbox(&mut st.reverse_order, tr("print.reverse_order"))
                    .rich_tip(tr("print.reverse_order_tip"));
                ui.checkbox(&mut st.manual_duplex, tr("print.manual_duplex"))
                    .rich_tip(crate::ui::tips::keyed("print.manual_duplex"));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut st.as_bitmap, tr("print.as_bitmap"))
                    .rich_tip(crate::ui::tips::keyed("print.as_bitmap"));
                ui.add_enabled(
                    st.as_bitmap,
                    crate::ui::field::NumField::new(&mut st.bitmap_dpi)
                        .range(36.0..=1200.0)
                        .suffix(" dpi"),
                )
                .rich_tip(crate::ui::tips::pair(
                    "print.bitmap_dpi",
                    "print.bitmap_dpi_desc",
                ))
                .rich_disabled_tip(crate::ui::tips::pair(
                    "print.bitmap_dpi",
                    "print.bitmap_dpi_desc",
                ));
            });
        });
    });
    // Keep the older "all pages" choice in step with the range.
    st.all_pages = st.range != 1;
    properties
}

/// The printer's colour profile and its intent, on the Color tab (#3374):
/// None, then the RGB and CMYK profiles found on this computer; composite
/// output only.
fn print_profile_row(ui: &mut Ui, st: &mut PrintState) {
    use crate::color_policy::Space;
    use tracedraw_core::icc::Intent;
    let found = st
        .output_profiles
        .get_or_insert_with(|| {
            crate::color_policy::system_profiles()
                .into_iter()
                .filter(|p| matches!(p.space, Space::Rgb | Space::Cmyk))
                .collect()
        })
        .clone();
    let on = !st.separations && !st.grayscale;
    ui.label(tr("print.profile"));
    ui.add_enabled_ui(on, |ui| {
        ui.horizontal(|ui| {
            let shown = match &st.output_profile {
                None => tr("print.profile_none"),
                Some(path) => found
                    .iter()
                    .find(|p| &p.path == path)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| {
                        std::path::Path::new(path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.clone())
                    }),
            };
            crate::ui::keynav::ComboBox::from_id_salt("print_profile")
                .selected_text(shown)
                .width(220.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.output_profile, None, tr("print.profile_none"));
                    for p in &found {
                        ui.selectable_value(&mut st.output_profile, Some(p.path.clone()), &p.name);
                    }
                })
                .response
                .rich_tip(crate::ui::tips::keyed("print.profile"))
                .rich_disabled_tip(crate::ui::tips::keyed("print.profile"));
            let intent_key = |i: Intent| match i {
                Intent::Perceptual => "color_mgmt.intent_perceptual",
                Intent::RelativeColorimetric => "color_mgmt.intent_relative",
                Intent::Saturation => "color_mgmt.intent_saturation",
                Intent::AbsoluteColorimetric => "color_mgmt.intent_absolute",
            };
            ui.add_enabled_ui(st.output_profile.is_some(), |ui| {
                crate::ui::keynav::ComboBox::from_id_salt("print_profile_intent")
                    .selected_text(tr(intent_key(st.output_intent)))
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        for i in [
                            Intent::Perceptual,
                            Intent::RelativeColorimetric,
                            Intent::Saturation,
                            Intent::AbsoluteColorimetric,
                        ] {
                            ui.selectable_value(&mut st.output_intent, i, tr(intent_key(i)));
                        }
                    })
                    .response
                    .rich_tip(crate::ui::tips::keyed("print.profile_intent"));
            });
        });
    });
    ui.end_row();
}

fn print_tab_color(ui: &mut Ui, st: &mut PrintState) {
    egui::Grid::new("print_color")
        .num_columns(2)
        .spacing([24.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("print.color"));
            ui.vertical(|ui| {
                ui.radio_value(&mut st.separations, false, tr("print.composite_output"));
                ui.indent("print_gray", |ui| {
                    ui.add_enabled(
                        !st.separations,
                        egui::Checkbox::new(&mut st.grayscale, tr("print.grayscale")),
                    )
                    .rich_tip(tr("print.grayscale_tip"))
                    .rich_disabled_tip(tr("print.grayscale_tip"));
                });
                ui.radio_value(&mut st.separations, true, tr("print.separations_output"));
                ui.indent("print_skip_empty", |ui| {
                    ui.add_enabled(
                        st.separations,
                        egui::Checkbox::new(
                            &mut st.skip_empty_plates,
                            tr("print.skip_empty_plates"),
                        ),
                    )
                    .rich_tip(crate::ui::tips::keyed("print.skip_empty_plates"));
                    ui.add_enabled(
                        st.separations && matches!(st.destination, 1 | 2),
                        egui::Checkbox::new(&mut st.plate_files, tr("print.plate_files")),
                    )
                    .rich_tip(crate::ui::tips::keyed("print.plate_files"))
                    .rich_disabled_tip(crate::ui::tips::keyed("print.plate_files"));
                });
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut st.spot_to_cmyk, tr("print.spot_to_cmyk"));
            ui.end_row();
            print_profile_row(ui, st);
        });
    ui.add_space(8.0);
    ui.label(egui::RichText::new(tr("print.color_hint")).color(Tokens::text_dim()));
}

fn print_tab_composite(ui: &mut Ui, st: &mut PrintState) {
    print_group(ui, &tr("print.options"), |ui| {
        ui.checkbox(&mut st.text_black, tr("print.text_black"));
        ui.checkbox(&mut st.overprint_black, tr("print.overprint_black"));
        ui.checkbox(&mut st.page_background, tr("print.page_background"));
    });
}

pub(crate) fn print_tab_layout(app: &App, ui: &mut Ui, st: &mut PrintState) {
    print_group(ui, &tr("print.position_size"), |ui| {
        let mut mode = if st.fit_to_page {
            1
        } else if (st.scale - 100.0).abs() > 1e-9 {
            2
        } else {
            0
        };
        ui.radio_value(&mut mode, 0, tr("print.as_in_document"));
        ui.radio_value(&mut mode, 1, tr("dialog.fit_to_page"));
        ui.horizontal(|ui| {
            ui.radio_value(&mut mode, 2, tr("print.scale"));
            ui.add_enabled(
                mode == 2,
                crate::ui::field::NumField::new(&mut st.scale)
                    .range(1.0..=1000.0)
                    .suffix(" %"),
            );
        });
        match mode {
            0 => {
                st.fit_to_page = false;
                st.scale = 100.0;
            }
            1 => {
                // Chosen: a page moved or stretched in Print Preview
                // comes back onto the sheet, fitted (#1577).
                if !st.fit_to_page {
                    st.art_offset = (0.0, 0.0);
                    st.art_stretch = (1.0, 1.0);
                    st.art_rotation = 0.0;
                    st.cell_rotation.clear();
                }
                st.fit_to_page = true;
            }
            _ => {
                st.fit_to_page = false;
                if (st.scale - 100.0).abs() < 1e-9 {
                    st.scale = 99.0;
                }
            }
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.bleed, tr("print.bleed_limit"));
        ui.add_enabled(
            st.bleed,
            crate::ui::field::NumField::new(&mut st.bleed_limit)
                .range(0.0..=50.0)
                .speed(0.5)
                .suffix(" mm"),
        );
    });
    ui.add_space(6.0);
    print_layout_fields(app, ui, st);
}

fn print_tab_prepress(app: &App, ui: &mut Ui, st: &mut PrintState) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(270.0);
            print_group(ui, &tr("print.paper_film"), |ui| {
                ui.checkbox(&mut st.invert, tr("dialog.invert"));
                ui.checkbox(&mut st.mirror, tr("dialog.mirror"));
            });
            ui.add_space(6.0);
            print_group(ui, &tr("print.file_info"), |ui| {
                ui.checkbox(&mut st.page_info, tr("print.print_file_info"));
                ui.add_enabled(
                    st.page_info,
                    egui::TextEdit::singleline(&mut st.info_text)
                        .hint_text(app.document_name())
                        .desired_width(240.0),
                );
                ui.checkbox(&mut st.page_numbers, tr("print.page_numbers"));
            });
            ui.add_space(6.0);
            print_group(ui, &tr("print.finishing"), |ui| {
                ui.checkbox(&mut st.crop_marks, tr("print.crop_fold_marks"));
                crop_mark_fields(ui, st);
                // Which way and in what order a booklet's sheet folds (#5052).
                ui.checkbox(&mut st.fold_arrows, tr("print.fold_arrows"))
                    .rich_tip(crate::ui::tips::pair("print.fold_arrows", "print.fold_arrows_tip"));
                fold_arrows_inside_box(ui, st);
            });
        });
        ui.vertical(|ui| {
            print_group(ui, &tr("print.registration"), |ui| {
                ui.checkbox(&mut st.registration_marks, tr("dialog.registration_marks"));
            });
            ui.add_space(6.0);
            print_group(ui, &tr("print.calibration"), |ui| {
                ui.checkbox(&mut st.color_bars, tr("print.color_bars"));
                ui.checkbox(&mut st.densitometer, tr("print.densitometer"));
            });
        });
    });
}

fn print_tab_postscript(app: &App, ui: &mut Ui, st: &mut PrintState) {
    // Windows hands a printer pictures of the sheets in RGB; a PostScript
    // printer can take PostScript instead, its colours kept in CMYK
    // (#4052). Elsewhere the printer takes the print PDF as it is.
    if cfg!(target_os = "windows") || st.ps_to_printer {
        print_group(ui, &tr("print.ps_to_printer_group"), |ui| {
            ui.add_enabled(
                st.destination == 0 && !st.as_bitmap,
                egui::Checkbox::new(&mut st.ps_to_printer, tr("print.ps_to_printer")),
            )
            .rich_tip(crate::ui::tips::keyed("print.ps_to_printer"))
            .rich_disabled_tip(crate::ui::tips::keyed("print.ps_to_printer"));
        });
        ui.add_space(6.0);
    }
    if st.destination != 2 {
        ui.label(egui::RichText::new(tr("print.postscript_hint")).color(Tokens::text_dim()));
        ui.add_space(6.0);
    }
    ui.add_enabled_ui(st.destination == 2, |ui| {
        print_group(ui, &tr("print.compatibility"), |ui| {
            crate::ui::keynav::ComboBox::from_id_salt("print_ps_level")
                .selected_text(trf("print.ps_level", &[("n", &st.ps_level.to_string())]))
                .show_ui(ui, |ui| {
                    for l in [2u8, 3] {
                        ui.selectable_value(
                            &mut st.ps_level,
                            l,
                            trf("print.ps_level", &[("n", &l.to_string())]),
                        );
                    }
                });
        });
        print_group(ui, &tr("print.screens"), |ui| {
            ui.add_enabled(
                st.separations,
                egui::Checkbox::new(&mut st.screens, tr("print.screens_set")),
            )
            .rich_tip(crate::ui::tips::keyed("print.screens_set"))
            .rich_disabled_tip(crate::ui::tips::keyed("print.screens_set"));
            ui.add_enabled_ui(st.separations && st.screens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("print.screen_lpi"));
                    ui.add(
                        crate::ui::field::NumField::new(&mut st.screen_lpi)
                            .range(10.0..=600.0)
                            .suffix(" lpi"),
                    );
                });
                egui::Grid::new("print_screen_angles")
                    .num_columns(2)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        for (i, (_, name)) in crate::export::plates(app.doc()).iter().enumerate() {
                            ui.label(name);
                            let mut a = crate::export::screen_angle(st, i, name);
                            let before = a;
                            ui.add(
                                crate::ui::field::NumField::new(&mut a)
                                    .range(0.0..=180.0)
                                    .suffix("°"),
                            )
                            .rich_tip(tr("print.screen_angle"));
                            if (a - before).abs() > 1e-9 {
                                st.screen_angles.retain(|(n, _)| n != name);
                                st.screen_angles.push((name.clone(), a));
                            }
                            ui.end_row();
                        }
                    });
            });
        });
    });
}

fn print_tab_issues(
    app: &mut App,
    ui: &mut Ui,
    issues: &[crate::preflight::Issue],
    close: &mut bool,
) {
    ui.label(crate::ui::preflight_dialog::summary(issues));
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .max_height(300.0)
        .show(ui, |ui| {
            for issue in issues {
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    crate::ui::preflight_dialog::paint_icon(
                        ui.painter(),
                        r.center(),
                        issue.check.severity(),
                    );
                    let mut text = tr(&issue.check.key());
                    if !issue.detail.is_empty() {
                        text = format!("{text}: {}", issue.detail);
                    }
                    ui.label(text);
                });
            }
        });
    ui.add_space(6.0);
    if ui.ibutton("preflight.open").clicked() {
        app.dialog = Dialog::Preflight(Default::default());
        *close = true;
    }
}

fn merge_kind_names() -> [String; 5] {
    [
        tr("merge.kind_text"),
        tr("merge.kind_number"),
        tr("merge.kind_image"),
        tr("merge.kind_qr"),
        tr("merge.kind_random"),
    ]
}

fn merge_kind_of(index: usize) -> crate::print_merge::FieldKind {
    use crate::print_merge::FieldKind;
    match index {
        1 => FieldKind::Number {
            start: 1,
            step: 1,
            digits: 1,
            format: Default::default(),
        },
        2 => FieldKind::Image,
        3 => FieldKind::Qr,
        4 => {
            let f = RandomForm::default();
            FieldKind::Random {
                min: f.min,
                max: f.max,
                digits: f.digits,
                prefix: f.prefix,
                unique: f.unique,
                seed: crate::print_merge::new_seed(),
            }
        }
        _ => FieldKind::Text,
    }
}

/// A random number field's range, digits, text before and No repeats.
fn merge_random_fields(
    ui: &mut egui::Ui,
    min: &mut i64,
    max: &mut i64,
    digits: &mut u32,
    prefix: &mut String,
    unique: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.add(crate::ui::field::NumField::new(min).prefix(tr("merge.random_min")))
            .rich_tip(crate::ui::tips::keyed("merge.random_min"));
        ui.add(crate::ui::field::NumField::new(max).prefix(tr("merge.random_max")))
            .rich_tip(crate::ui::tips::keyed("merge.random_max"));
    });
    ui.horizontal(|ui| {
        ui.add(
            crate::ui::field::NumField::new(digits)
                .range(1..=12)
                .prefix(tr("merge.digits")),
        )
        .rich_tip(crate::ui::tips::keyed("merge.digits"));
        ui.label(tr("merge.prefix"));
        ui.add(egui::TextEdit::singleline(prefix).desired_width(90.0))
            .rich_tip(crate::ui::tips::keyed("merge.prefix"));
    });
    ui.checkbox(unique, tr("merge.random_unique"))
        .rich_tip(crate::ui::tips::keyed("merge.random_unique"));
}

/// A number field's Format: 1, 2, 3 / A, B, C / a, b, c / Custom, and for
/// Custom the texts before and after the number (#930).
fn merge_number_format(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    format: &mut crate::print_merge::NumberFormat,
) {
    use crate::print_merge::NumberFormat;
    let cur = format.index();
    let mut pick = cur;
    ui.horizontal(|ui| {
        ui.label(tr("merge.format"));
        crate::ui::keynav::ComboBox::from_id_salt(("merge_format", salt))
            .selected_text(tr(NumberFormat::KEYS[cur]))
            .width(110.0)
            .show_ui(ui, |ui| {
                for (i, key) in NumberFormat::KEYS.iter().enumerate() {
                    ui.selectable_value(&mut pick, i, tr(key));
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("merge.format"));
    });
    if pick != cur {
        *format = NumberFormat::from_index(pick);
    }
    if let NumberFormat::Custom { prefix, suffix } = format {
        ui.horizontal(|ui| {
            ui.label(tr("merge.prefix"));
            ui.add(egui::TextEdit::singleline(prefix).desired_width(90.0))
                .rich_tip(crate::ui::tips::keyed("merge.prefix"));
        });
        ui.horizontal(|ui| {
            ui.label(tr("merge.suffix"));
            ui.add(egui::TextEdit::singleline(suffix).desired_width(90.0))
                .rich_tip(crate::ui::tips::keyed("merge.suffix"));
        });
    }
}

/// Whether a number format pads with zeros (letters have no digits).
fn merge_format_has_digits(format: &crate::print_merge::NumberFormat) -> bool {
    use crate::print_merge::NumberFormat;
    !matches!(format, NumberFormat::Upper | NumberFormat::Lower)
}

fn print_merge_dialog(app: &mut App, ctx: &Context, st: &mut PrintMergeState, close: &mut bool) {
    use crate::print_merge::{self as pm, FieldKind};
    window(ctx, tr("dialog.print_merge")).show(ctx, |ui| {
        ui.set_width(720.0);
        if st.kinds.len() < st.headers.len() {
            st.kinds.resize(st.headers.len(), FieldKind::Text);
        }
        ui.horizontal(|ui| {
            ui.label(tr("merge.hint"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .ibutton("merge.import_file")
                    .rich_tip(crate::ui::tips::keyed("merge.import_file"))
                    .clicked()
                {
                    crate::files::Dialog::new()
                        .add_filter("CSV, Excel", &["csv", "txt", "xlsx"])
                        .add_filter("Excel", &["xlsx"])
                        .add_filter("CSV", &["csv", "txt"])
                        .pick_into("print_merge_csv");
                }
            });
        });
        if let Some(p) = crate::files::take_picked("print_merge_csv") {
            match crate::print_merge::read_data(&p) {
                Ok((h, r)) => {
                    st.kinds = crate::print_merge::guess_kinds(&h, &r);
                    st.headers = h;
                    st.rows = r;
                    st.current = 0;
                    st.path = Some(p);
                    // The fields' types show at once, to set each one.
                    st.configure = true;
                }
                Err(e) => app.status = e,
            }
        }
        ui.add_space(4.0);
        ui.strong(tr("merge.add_or_edit"));
        ui.horizontal(|ui| {
            if ui
                .ibutton("merge.add_column")
                .rich_tip(crate::ui::tips::keyed("merge.add_column"))
                .clicked()
            {
                st.adding = Some((String::new(), 0));
                ui.memory_mut(|m| m.request_focus(egui::Id::new("merge_add_name")));
            }
            if ui
                .add_enabled(
                    !st.headers.is_empty(),
                    crate::ui::btn_icons::Ib::new("merge.configure").selected(st.configure),
                )
                .rich_tip_always(crate::ui::tips::keyed("merge.configure"))
                .clicked()
            {
                st.configure = !st.configure;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if st.single {
                    tr("merge.view_all")
                } else {
                    tr("merge.view_single")
                };
                let tip = if st.single {
                    crate::ui::tips::keyed("merge.view_all")
                } else {
                    crate::ui::tips::keyed("merge.view_single")
                };
                if ui
                    .add_enabled(
                        !st.rows.is_empty(),
                        crate::ui::btn_icons::Ib::with_text("merge.view_all", label),
                    )
                    .rich_tip_always(tip)
                    .clicked()
                {
                    st.single = !st.single;
                }
            });
        });
        // Add Column: name and type.
        let mut add_done = None;
        if let Some((name, kind)) = &mut st.adding {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(tr("merge.add_column_title"));
                ui.label(tr("merge.name"));
                ui.add(
                    egui::TextEdit::singleline(name)
                        .id(egui::Id::new("merge_add_name"))
                        .desired_width(320.0),
                )
                .rich_tip(crate::ui::tips::pair("merge.name", "merge.new_name_desc"));
                ui.label(tr("merge.type"));
                ui.horizontal(|ui| {
                    for (i, n) in merge_kind_names().iter().enumerate() {
                        ui.radio_value(kind, i, n.as_str())
                            .rich_tip(crate::ui::tips::pair("merge.type", "merge.type_desc"));
                    }
                });
                // A number field: its counter, and an end value that makes
                // the records from the start to it (#791).
                if *kind == 1 {
                    let f = &mut st.adding_number;
                    merge_number_format(ui, "add", &mut f.format);
                    ui.horizontal(|ui| {
                        ui.add_enabled(
                            merge_format_has_digits(&f.format),
                            crate::ui::field::NumField::new(&mut f.digits)
                                .range(1..=12)
                                .prefix(tr("merge.digits")),
                        )
                        .rich_tip_always(crate::ui::tips::keyed("merge.digits"));
                        ui.add(
                            crate::ui::field::NumField::new(&mut f.start).prefix(tr("merge.start")),
                        )
                        .rich_tip(crate::ui::tips::keyed("merge.start"));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut f.increment, tr("merge.increment"))
                            .rich_tip(crate::ui::tips::keyed("merge.increment"));
                        ui.add_enabled(
                            f.increment,
                            crate::ui::field::NumField::new(&mut f.step).prefix(tr("merge.step")),
                        )
                        .rich_tip_always(crate::ui::tips::keyed("merge.step"));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut f.use_end, tr("merge.end_value"))
                            .rich_tip(crate::ui::tips::keyed("merge.end_value"));
                        ui.add_enabled(
                            f.use_end && f.increment,
                            crate::ui::field::NumField::new(&mut f.end),
                        )
                        .rich_tip_always(crate::ui::tips::keyed("merge.end_value"));
                    });
                }
                // A random number field: its range and, with no data
                // file, how many records to make.
                if *kind == 4 {
                    let f = &mut st.adding_random;
                    merge_random_fields(
                        ui,
                        &mut f.min,
                        &mut f.max,
                        &mut f.digits,
                        &mut f.prefix,
                        &mut f.unique,
                    );
                    ui.add(
                        crate::ui::field::NumField::new(&mut f.records)
                            .range(0..=crate::print_merge::MAX_RANGE_RECORDS)
                            .prefix(tr("merge.random_records")),
                    )
                    .rich_tip(crate::ui::tips::keyed("merge.random_records"));
                }
                ui.horizontal(|ui| {
                    let ok = !name.trim().is_empty();
                    if ui
                        .add_enabled(ok, crate::ui::btn_icons::Ib::new("merge.add"))
                        .rich_tip_always(crate::ui::tips::keyed("merge.add"))
                        .clicked()
                    {
                        add_done = Some(Some((name.trim().to_string(), *kind)));
                    }
                    if ui
                        .button(tr("dialog.cancel"))
                        .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                        .clicked()
                    {
                        add_done = Some(None);
                    }
                });
            });
        }
        if let Some(done) = add_done {
            if let Some((name, kind)) = done {
                if kind == 1 {
                    let f = st.adding_number.clone();
                    pm::add_number_field(
                        st,
                        &name,
                        f.start,
                        if f.increment { f.step } else { 0 },
                        f.digits,
                        f.format,
                        (f.use_end && f.increment).then_some(f.end),
                    );
                } else if kind == 4 {
                    let f = st.adding_random.clone();
                    pm::add_random_field(
                        st,
                        &name,
                        f.min,
                        f.max,
                        f.digits,
                        &f.prefix,
                        f.unique,
                        pm::new_seed(),
                        f.records,
                    );
                } else {
                    pm::add_field(st, &name);
                    if let Some(k) = st.kinds.last_mut() {
                        *k = merge_kind_of(kind);
                    }
                }
                if st.rows.is_empty() {
                    pm::add_record(st);
                }
            }
            st.adding = None;
        }
        // Configure Columns: name, kind and counter settings of each field.
        let mut remove_field = None;
        if st.configure && !st.headers.is_empty() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("merge_cfg")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for i in 0..st.headers.len() {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut st.headers[i])
                                                .desired_width(110.0),
                                        )
                                        .rich_tip(
                                            crate::ui::tips::pair(
                                                "merge.name",
                                                "merge.field_name_desc",
                                            ),
                                        );
                                        if ui
                                            .small_button("x")
                                            .rich_tip(crate::ui::tips::keyed("merge.delete_field"))
                                            .clicked()
                                        {
                                            remove_field = Some(i);
                                        }
                                    });
                                    let names = merge_kind_names();
                                    let cur = match st.kinds[i] {
                                        FieldKind::Text => 0,
                                        FieldKind::Number { .. } => 1,
                                        FieldKind::Image => 2,
                                        FieldKind::Qr => 3,
                                        FieldKind::Random { .. } => 4,
                                    };
                                    let mut pick = cur;
                                    crate::ui::keynav::ComboBox::from_id_salt(("merge_kind", i))
                                        .selected_text(names[cur].clone())
                                        .width(110.0)
                                        .show_ui(ui, |ui| {
                                            for (k, n) in names.iter().enumerate() {
                                                ui.selectable_value(&mut pick, k, n.as_str());
                                            }
                                        })
                                        .response
                                        .rich_tip(crate::ui::tips::pair(
                                            "merge.type",
                                            "merge.type_desc",
                                        ));
                                    if pick != cur {
                                        st.kinds[i] = merge_kind_of(pick);
                                    }
                                    if let FieldKind::Number {
                                        start,
                                        step,
                                        digits,
                                        format,
                                    } = &mut st.kinds[i]
                                    {
                                        merge_number_format(ui, ("cfg", i), format);
                                        ui.add(
                                            crate::ui::field::NumField::new(start)
                                                .prefix(tr("merge.start")),
                                        )
                                        .rich_tip(crate::ui::tips::keyed("merge.start"));
                                        ui.add(
                                            crate::ui::field::NumField::new(step)
                                                .prefix(tr("merge.step")),
                                        )
                                        .rich_tip(crate::ui::tips::keyed("merge.step"));
                                        ui.add_enabled(
                                            merge_format_has_digits(format),
                                            crate::ui::field::NumField::new(digits)
                                                .range(1..=12)
                                                .prefix(tr("merge.digits")),
                                        )
                                        .rich_tip_always(crate::ui::tips::keyed("merge.digits"));
                                    }
                                    if let FieldKind::Random {
                                        min,
                                        max,
                                        digits,
                                        prefix,
                                        unique,
                                        seed,
                                    } = &mut st.kinds[i]
                                    {
                                        merge_random_fields(ui, min, max, digits, prefix, unique);
                                        if ui
                                            .ibutton("merge.random_draw")
                                            .rich_tip(crate::ui::tips::keyed("merge.random_draw"))
                                            .clicked()
                                        {
                                            *seed = pm::new_seed();
                                        }
                                    }
                                });
                                ui.separator();
                            }
                        });
                    });
            });
        }
        if let Some(i) = remove_field {
            pm::remove_field(st, i);
        }
        // A range without repeats too small for the records: said here,
        // and the merge is not made.
        if let Err(why) = pm::check(st) {
            ui.label(egui::RichText::new(why).color(egui::Color32::from_rgb(0xC4, 0x2B, 0x1C)));
        }
        st.current = st.current.min(st.rows.len().saturating_sub(1));
        // The records: a grid, or the current one as a form.
        let values = pm::values(st);
        egui::Frame::new()
            .fill(Tokens::field())
            .stroke(egui::Stroke::new(1.0, Tokens::control_border()))
            .inner_margin(4.0)
            .show(ui, |ui| {
                ui.set_min_size(egui::vec2(700.0, 300.0));
                egui::ScrollArea::both()
                    .max_height(300.0)
                    .id_salt("merge_grid")
                    .show(ui, |ui| {
                        if st.headers.is_empty() {
                            return;
                        }
                        let cell = |ui: &mut Ui,
                                    st: &mut PrintMergeState,
                                    r: usize,
                                    c: usize,
                                    w: f32|
                         -> Option<egui::Response> {
                            if pm::kind_of(st, c).is_generated() {
                                let v = values
                                    .get(r)
                                    .and_then(|row| row.get(c))
                                    .cloned()
                                    .unwrap_or_default();
                                Some(
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(v).color(Tokens::text_dim()),
                                        )
                                        .sense(egui::Sense::click_and_drag()),
                                    ),
                                )
                            } else {
                                st.rows
                                    .get_mut(r)
                                    .and_then(|row| row.get_mut(c))
                                    .map(|text| {
                                        ui.add(egui::TextEdit::singleline(text).desired_width(w))
                                    })
                            }
                        };
                        for row in st.rows.iter_mut() {
                            row.resize(st.headers.len(), String::new());
                        }
                        if st.single {
                            let r = st.current;
                            egui::Grid::new("merge_single")
                                .num_columns(2)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for c in 0..st.headers.len() {
                                        ui.label(st.headers[c].clone());
                                        let _ = cell(ui, st, r, c, 420.0);
                                        ui.end_row();
                                    }
                                });
                        } else {
                            // Where each cell, record number and field name
                            // is, to select by dragging over them (#501).
                            let mut cells: Vec<((usize, usize), egui::Rect)> = Vec::new();
                            let mut heads: Vec<(pm::GridDrag, usize, egui::Rect)> = Vec::new();
                            let shift = ui.input(|i| i.modifiers.shift);
                            let last_col = st.headers.len() - 1;
                            egui::Grid::new("merge_grid")
                                .striped(true)
                                .spacing([6.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label("");
                                    for c in 0..st.headers.len() {
                                        let h = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(st.headers[c].as_str())
                                                    .strong(),
                                            )
                                            .sense(egui::Sense::click_and_drag()),
                                        );
                                        heads.push((pm::GridDrag::Fields, c, h.rect));
                                        if h.drag_started() || h.clicked() {
                                            st.grid_drag = Some((pm::GridDrag::Fields, (0, c)));
                                            let rows = st.rows.len().saturating_sub(1);
                                            st.cells = Some(((0, c), (rows, c)));
                                        }
                                    }
                                    ui.end_row();
                                    for r in 0..st.rows.len() {
                                        let mark = if r == st.current { "\u{25b6}" } else { "" };
                                        let n = ui.add(
                                            egui::Button::selectable(
                                                r == st.current,
                                                format!("{mark}{}", r + 1),
                                            )
                                            .sense(egui::Sense::click_and_drag()),
                                        );
                                        heads.push((pm::GridDrag::Records, r, n.rect));
                                        if n.drag_started() || n.clicked() {
                                            st.current = r;
                                            st.grid_drag = Some((pm::GridDrag::Records, (r, 0)));
                                            st.cells = Some(((r, 0), (r, last_col)));
                                        }
                                        for c in 0..st.headers.len() {
                                            let Some(resp) = cell(ui, st, r, c, 130.0) else {
                                                continue;
                                            };
                                            cells.push(((r, c), resp.rect));
                                            if resp.drag_started() {
                                                st.grid_drag = Some((pm::GridDrag::Cells, (r, c)));
                                            }
                                            if resp.clicked() || resp.gained_focus() {
                                                let from = match st.cells {
                                                    Some((from, _)) if shift => from,
                                                    _ => (r, c),
                                                };
                                                st.cells = Some((from, (r, c)));
                                            }
                                        }
                                        ui.end_row();
                                    }
                                });
                            // A drag carried over other cells selects the
                            // block between and leaves the text alone.
                            let pointer = ui.input(|i| i.pointer.interact_pos());
                            let down = ui.input(|i| i.pointer.primary_down());
                            if let (Some((kind, from)), Some(p)) = (st.grid_drag, pointer) {
                                let to = match kind {
                                    pm::GridDrag::Cells => cells
                                        .iter()
                                        .find(|(_, rect)| rect.contains(p))
                                        .map(|(rc, _)| *rc),
                                    _ => heads
                                        .iter()
                                        .find(|(k, _, rect)| *k == kind && rect.contains(p))
                                        .map(|(_, i, _)| *i)
                                        .map(|i| match kind {
                                            pm::GridDrag::Records => (i, last_col),
                                            _ => (st.rows.len().saturating_sub(1), i),
                                        }),
                                };
                                if let Some(to) = to {
                                    if kind == pm::GridDrag::Cells && to != from {
                                        ui.memory_mut(|m| m.stop_text_input());
                                    }
                                    if kind != pm::GridDrag::Cells || to != from {
                                        st.cells = Some((from, to));
                                    }
                                }
                            }
                            if !down {
                                st.grid_drag = None;
                            }
                            // The block selected, tinted over its cells.
                            if let Some(sel) = st.cells {
                                let (rows, cols) = pm::range_bounds(sel);
                                let several =
                                    rows.end() > rows.start() || cols.end() > cols.start();
                                if several {
                                    let tint = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
                                    for ((r, c), rect) in &cells {
                                        if rows.contains(r) && cols.contains(c) {
                                            ui.painter().rect_filled(rect.expand(1.0), 0.0, tint);
                                        }
                                    }
                                }
                            }
                        }
                    });
            });
        // Records: add and remove, and the navigation.
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!st.headers.is_empty(), egui::Button::new("+"))
                .rich_tip_always(crate::ui::tips::keyed("merge.add_record"))
                .clicked()
            {
                pm::add_record(st);
                st.current = st.rows.len() - 1;
            }
            if ui
                .add_enabled(!st.rows.is_empty(), egui::Button::new("\u{2212}"))
                .rich_tip_always(crate::ui::tips::keyed("merge.delete_record"))
                .clicked()
                && st.current < st.rows.len()
            {
                st.rows.remove(st.current);
                st.current = st.current.min(st.rows.len().saturating_sub(1));
                st.cells = None;
            }
            // The block selected in the grid: records added after it,
            // its records deleted, its cells emptied (#501).
            let sel = st.cells.filter(|_| !st.single && !st.rows.is_empty());
            ui.separator();
            if ui
                .add_enabled(sel.is_some(), crate::ui::btn_icons::Ib::new("merge.sel_add"))
                .rich_tip_always(crate::ui::tips::pair("merge.sel_add", "merge.sel_add_tip"))
                .clicked()
            {
                if let Some(sel) = sel {
                    let (rows, cols) = pm::range_bounds(sel);
                    let n = rows.end() + 1 - rows.start();
                    pm::insert_records(st, rows.end() + 1, n);
                    let a = rows.end() + 1;
                    st.cells = Some(((a, *cols.start()), (a + n - 1, *cols.end())));
                    st.current = a;
                }
            }
            if ui
                .add_enabled(sel.is_some(), crate::ui::btn_icons::Ib::new("merge.sel_delete"))
                .rich_tip_always(crate::ui::tips::pair(
                    "merge.sel_delete",
                    "merge.sel_delete_tip",
                ))
                .clicked()
            {
                if let Some(sel) = sel {
                    pm::delete_records(st, pm::range_bounds(sel).0);
                    st.cells = None;
                }
            }
            let clear_key = ui.memory(|m| m.focused().is_none())
                && ui.input(|i| i.key_pressed(egui::Key::Delete));
            if ui
                .add_enabled(sel.is_some(), crate::ui::btn_icons::Ib::new("merge.sel_clear"))
                .rich_tip_always(crate::ui::tips::pair(
                    "merge.sel_clear",
                    "merge.sel_clear_tip",
                ))
                .clicked()
                || (clear_key && sel.is_some())
            {
                if let Some(sel) = sel {
                    pm::clear_cells(st, sel);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = st.rows.len();
                if ui
                    .add_enabled(n > 0, crate::ui::btn_icons::Ib::new("merge.go_to"))
                    .rich_tip_always(crate::ui::tips::keyed("merge.go_to"))
                    .clicked()
                {
                    if let Ok(k) = st.go_to.trim().parse::<usize>() {
                        st.current = k.clamp(1, n.max(1)) - 1;
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut st.go_to)
                        .desired_width(60.0)
                        .hint_text(format!("{}", st.current + 1)),
                )
                .rich_tip(crate::ui::tips::pair(
                    "merge.go_to",
                    "merge.go_to_field_desc",
                ));
                if ui
                    .add_enabled(n > 0 && st.current + 1 < n, egui::Button::new(">|"))
                    .rich_tip_always(crate::ui::tips::keyed("merge.last_record"))
                    .clicked()
                {
                    st.current = n - 1;
                }
                if ui
                    .add_enabled(n > 0 && st.current + 1 < n, egui::Button::new(">"))
                    .rich_tip_always(crate::ui::tips::keyed("merge.next_record"))
                    .clicked()
                {
                    st.current += 1;
                }
                if ui
                    .add_enabled(st.current > 0, egui::Button::new("<"))
                    .rich_tip_always(crate::ui::tips::keyed("merge.previous_record"))
                    .clicked()
                {
                    st.current -= 1;
                }
                if ui
                    .add_enabled(st.current > 0, egui::Button::new("|<"))
                    .rich_tip_always(crate::ui::tips::keyed("merge.first_record"))
                    .clicked()
                {
                    st.current = 0;
                }
            });
        });
        if !st.headers.is_empty() {
            ui.label(
                egui::RichText::new(tr("dialog.print_merge_fields_hint"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
            ui.horizontal_wrapped(|ui| {
                for h in st.headers.clone() {
                    if ui
                        .small_button(format!("<{h}>"))
                        .rich_tip_with(|| format!("<{h}>\n{}", tr("merge.insert_field_desc")))
                        .clicked()
                    {
                        app.insert_text(&format!("<{h}>"));
                    }
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !st.headers.is_empty(),
                    crate::ui::btn_icons::Ib::new("merge.save_data"),
                )
                .rich_tip_always(crate::ui::tips::keyed("merge.save_data"))
                .clicked()
            {
                let text = pm::to_csv(st);
                crate::files::Dialog::new()
                    .add_filter("CSV", &["csv"])
                    .set_file_name("merge.csv")
                    .save_file(app, move |app, path| {
                        if let Err(e) = crate::files::write(&path, text.into_bytes()) {
                            app.status = e.to_string();
                        }
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("dialog.cancel"))
                    .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                    .clicked()
                {
                    *close = true;
                }
                // Continue keeps the data source and opens the Print Merge
                // docker, where the fields are put on the page and the
                // merge is made (#437); it read Finish, though the merge
                // is still to be made (#3183).
                if ui
                    .add_enabled(
                        !st.headers.is_empty(),
                        crate::ui::btn_icons::Ib::new("merge.finish"),
                    )
                    .rich_tip_always(crate::ui::tips::keyed("merge.finish"))
                    .clicked()
                {
                    app.merge_state = Some(st.clone());
                    app.open_docker(crate::app::DockerTab::PrintMerge);
                    *close = true;
                }
            });
        });
        if !st.headers.is_empty() {
            app.merge_state = Some(st.clone());
        }
    });
}

/// The name of a tab kind, as the Tabs dialog and the tab ruler show it.
pub(crate) fn tab_kind_name(k: tracedraw_core::TabKind) -> String {
    tr(tab_kind_key(k))
}

/// The i18n key of a tab kind's name.
pub(crate) fn tab_kind_key(k: tracedraw_core::TabKind) -> &'static str {
    use tracedraw_core::TabKind;
    match k {
        TabKind::Left => "text.tab_left",
        TabKind::Center => "text.tab_center",
        TabKind::Right => "text.tab_right",
        TabKind::Decimal => "text.tab_decimal",
    }
}

/// `v` with at most three decimals and no trailing zeros.
pub(crate) fn trim_number(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Where Add tab puts a new stop: 10 mm past the last one (the first at
/// 10 mm).
pub(crate) fn next_tab_position(tabs: &[tracedraw_core::TabStop]) -> f64 {
    tabs.iter().map(|t| t.pos).fold(0.0, f64::max) + 10.0
}

/// Text > Columns: how many, the gutter, and with Equal column width off
/// each column's width and the gap after it (#2192); Right to left flows
/// the text from the right-hand column.
fn columns_settings(ui: &mut Ui, p: &mut tracedraw_core::ParagraphStyle, u: Units) -> bool {
    let mut changed = false;
    // Columns and Gutter: the labels as wide as the wider, so the two
    // boxes line up (#3590).
    let label_w = [tr("dialog.columns"), tr("dialog.gutter")]
        .iter()
        .map(|t| {
            ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    t.clone(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    egui::Color32::WHITE,
                )
                .size()
                .x
            })
        })
        .fold(0.0, f32::max);
    let label = |ui: &mut Ui, text: String| {
        ui.allocate_ui_with_layout(
            egui::vec2(label_w, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(label_w);
                ui.label(text);
            },
        );
    };
    crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.columns"), |ui| {
        ui.horizontal(|ui| {
            label(ui, tr("dialog.columns"));
            changed |= ui
                .add(crate::ui::field::NumField::new(&mut p.columns).range(1..=8))
                .changed();
        })
    });
    let n = p.columns.max(1) as usize;
    let mut equal = !p.uneven_columns();
    if n > 1
        && ui
            .checkbox(&mut equal, tr("dialog.equal_columns"))
            .rich_tip(crate::ui::tips::keyed("dialog.equal_columns"))
            .changed()
    {
        changed = true;
        if equal {
            p.column_widths.clear();
            p.column_gutters.clear();
        } else {
            // Start from the equal columns of a frame 100 mm wide.
            let boxes = p.column_boxes(100.0);
            p.column_widths = boxes.iter().map(|b| b.1).collect();
            p.column_gutters = vec![p.gutter; n - 1];
        }
    }
    if n > 1 && !equal {
        // A column added or taken away keeps the others' widths.
        if p.column_widths.len() != n {
            let last = p.column_widths.last().copied().unwrap_or(30.0);
            p.column_widths.resize(n, last);
            changed = true;
        }
        p.column_gutters.resize(n - 1, p.gutter);
        for i in 0..n {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::trf(
                    "dialog.column_n",
                    &[("n", &(i + 1).to_string())],
                ));
                let tip = crate::ui::tips::keyed("dialog.column_width");
                changed |= unit_value(
                    ui,
                    &tr("dialog.column_width"),
                    &tip,
                    &mut p.column_widths[i],
                    u,
                );
                if i + 1 < n {
                    let tip = crate::ui::tips::keyed("dialog.column_gap");
                    changed |= unit_value(
                        ui,
                        &tr("dialog.column_gap"),
                        &tip,
                        &mut p.column_gutters[i],
                        u,
                    );
                }
            });
        }
        for v in p
            .column_widths
            .iter_mut()
            .chain(p.column_gutters.iter_mut())
        {
            *v = v.max(0.0);
        }
    } else {
        let tip = crate::ui::tips::keyed("dialog.gutter");
        let mut v = u.from_mm(p.gutter);
        let r = crate::ui::tips::tip_over(ui, &tip, |ui| {
            ui.horizontal(|ui| {
                label(ui, tr("dialog.gutter"));
                ui.add(
                    crate::ui::field::NumField::new(&mut v)
                        .speed(0.5)
                        .suffix(format!(" {}", u.short())),
                )
                .changed()
            })
            .inner
        });
        if r {
            p.gutter = u.to_mm(v);
            changed = true;
        }
    }
    if n > 1 && !p.vertical {
        changed |= ui
            .checkbox(&mut p.columns_right_to_left, tr("dialog.columns_rtl"))
            .rich_tip(crate::ui::tips::keyed("dialog.columns_rtl"))
            .changed();
    }
    changed
}

/// Text > Bullets beyond the symbol (#1443): numbers in its place with
/// what goes before and after them and where they start, the bullet's
/// font, size and baseline shift, its distance from the frame, the indent
/// to the text and the hanging indent.
fn bullet_settings(
    app: &mut App,
    ui: &mut Ui,
    p: &mut tracedraw_core::ParagraphStyle,
    u: Units,
) -> bool {
    use tracedraw_core::Numbering;
    let mut changed = false;
    let name = |k: Numbering| match k {
        Numbering::Symbol => tr("dialog.numbering_symbol"),
        k => (1..=3).map(|n| k.format(n)).collect::<Vec<_>>().join(", "),
    };
    crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.numbering"), |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("dialog.numbering"));
            egui::ComboBox::from_id_salt("bullet_numbering")
                .selected_text(name(p.bullet.numbering))
                .show_ui(ui, |ui| {
                    for k in Numbering::ALL {
                        changed |= ui
                            .selectable_value(&mut p.bullet.numbering, k, name(k))
                            .changed();
                    }
                });
        })
    });
    if p.bullet.numbering == Numbering::Symbol {
        ui.horizontal(|ui| {
            ui.label(tr("dialog.bullet_symbol"));
            for b in [
                "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{2013}", "\u{2713}", "\u{27A4}",
            ] {
                if ui
                    .selectable_label(p.bullet_char == b, b)
                    .rich_tip(crate::ui::tips::keyed("dialog.bullet_symbol"))
                    .clicked()
                {
                    p.bullet_char = b.to_string();
                    changed = true;
                }
            }
            // Any other character typed.
            let mut own = p.bullet_char.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut own).desired_width(28.0))
                .rich_tip(crate::ui::tips::keyed("dialog.bullet_symbol"))
                .changed()
            {
                if let Some(c) = own.chars().last() {
                    p.bullet_char = c.to_string();
                    changed = true;
                }
            }
        });
    } else {
        ui.horizontal(|ui| {
            for (key, v) in [
                ("dialog.bullet_prefix", &mut p.bullet.prefix),
                ("dialog.bullet_suffix", &mut p.bullet.suffix),
            ] {
                ui.label(tr(key));
                changed |= ui
                    .add(egui::TextEdit::singleline(v).desired_width(36.0))
                    .rich_tip(crate::ui::tips::keyed(key))
                    .changed();
            }
            ui.label(tr("dialog.bullet_start"));
            changed |= ui
                .add(crate::ui::field::NumField::new(&mut p.bullet.start).range(1..=9999))
                .rich_tip(crate::ui::tips::keyed("dialog.bullet_start"))
                .changed();
        });
    }
    // The bullet's own font, else the text's.
    let mut own_font = p.bullet.font.is_some();
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut own_font, tr("dialog.bullet_font"))
            .rich_tip(crate::ui::tips::keyed("dialog.bullet_font"))
            .changed()
        {
            p.bullet.font = own_font.then(|| app.text_settings_shown().0);
            changed = true;
        }
        if let Some(f) = p.bullet.font.clone() {
            let (pick, _) = crate::ui::font_list::font_list_live(app, ui, "bullet_font", &f, 170.0);
            if let Some(pick) = pick {
                p.bullet.font = Some(pick.family);
                changed = true;
            }
        }
    });
    crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.bullet_size"), |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("dialog.bullet_size"));
            changed |= ui
                .add(
                    crate::ui::field::NumField::new(&mut p.bullet.size_pct)
                        .range(1.0..=1000.0)
                        .suffix(" %"),
                )
                .changed();
        })
    });
    for (key, v) in [
        ("dialog.bullet_shift", &mut p.bullet.baseline_shift),
        ("dialog.bullet_offset", &mut p.bullet.offset),
        ("dialog.bullet_indent", &mut p.bullet_indent),
    ] {
        let tip = crate::ui::tips::keyed(key);
        changed |= unit_value(ui, &tr(key), &tip, v, u);
    }
    p.bullet.offset = p.bullet.offset.max(0.0);
    let mut hanging = !p.bullet.no_hanging;
    if ui
        .checkbox(&mut hanging, tr("dialog.bullet_hanging"))
        .rich_tip(crate::ui::tips::keyed("dialog.bullet_hanging"))
        .changed()
    {
        p.bullet.no_hanging = !hanging;
        changed = true;
    }
    // The bullet's or number's own colour, bold and italic (#3682).
    let mut own_color = p.bullet.color.is_some();
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut own_color, tr("dialog.bullet_color"))
            .rich_tip(crate::ui::tips::keyed("dialog.bullet_color"))
            .changed()
        {
            p.bullet.color = own_color.then_some(tracedraw_core::Color::BLACK);
            changed = true;
        }
        if let Some(c) = p.bullet.color.as_mut() {
            changed |= crate::ui::color_picker::color_button(ui, c);
        }
    });
    let mut own_style = p.bullet.bold.is_some() || p.bullet.italic.is_some();
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut own_style, tr("dialog.bullet_style"))
            .rich_tip(crate::ui::tips::keyed("dialog.bullet_style"))
            .changed()
        {
            p.bullet.bold = own_style.then_some(false);
            p.bullet.italic = own_style.then_some(false);
            changed = true;
        }
        if own_style {
            for (key, v) in [
                ("dialog.bullet_bold", &mut p.bullet.bold),
                ("dialog.bullet_italic", &mut p.bullet.italic),
            ] {
                let mut on = v.unwrap_or(false);
                if ui
                    .checkbox(&mut on, tr(key))
                    .rich_tip(crate::ui::tips::keyed(key))
                    .changed()
                {
                    *v = Some(on);
                    changed = true;
                }
            }
        }
    });
    // The list level, from 1 for the top (#3685).
    crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.bullet_level"), |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("dialog.bullet_level"));
            let mut shown = p.bullet.level + 1;
            if ui
                .add(
                    crate::ui::field::NumField::new(&mut shown)
                        .range(1..=tracedraw_core::MAX_LIST_LEVEL + 1),
                )
                .changed()
            {
                p.bullet.level = shown.saturating_sub(1).min(tracedraw_core::MAX_LIST_LEVEL);
                changed = true;
            }
        })
    });
    let tip = crate::ui::tips::keyed("dialog.bullet_level_indent");
    changed |= unit_value(
        ui,
        &tr("dialog.bullet_level_indent"),
        &tip,
        &mut p.bullet.level_indent,
        u,
    );
    p.bullet.level_indent = p.bullet.level_indent.max(0.0);
    if p.bullet.numbering != Numbering::Symbol {
        for (key, v) in [
            ("dialog.bullet_restart", &mut p.bullet.restart),
            ("dialog.bullet_continue", &mut p.bullet.continue_list),
        ] {
            changed |= ui
                .checkbox(v, tr(key))
                .rich_tip(crate::ui::tips::keyed(key))
                .changed();
        }
    }
    changed
}

fn paragraph_dialog(app: &mut App, ctx: &Context, which: &Dialog, close: &mut bool) {
    let title = match which {
        Dialog::TextTabs => tr("menu.text.tabs"),
        Dialog::TextColumns => tr("menu.text.columns"),
        Dialog::TextBullets => tr("menu.text.bullets"),
        _ => tr("menu.text.drop_cap"),
    };
    let title = title.trim_end_matches(['.', '\u{2026}']).to_string();
    // The selected text's paragraph, or with no text selected the
    // defaults new paragraph text gets.
    let target = app
        .selected_shapes()
        .into_iter()
        .find_map(|s| app.paragraph_style_of(&s).map(|(_, p)| (Some(s.id), p)));
    let (target, mut p) = target.unwrap_or_else(|| (None, app.doc().defaults.paragraph.clone()));
    let mut changed = false;
    let u = app.units;
    window(ctx, title).show(ctx, |ui| {
        match which {
            Dialog::TextTabs => {
                use tracedraw_core::{TabKind, TabStop};
                ui.label(tr("dialog.tab_stops"));
                if p.tabs.is_empty() {
                    ui.label(
                        egui::RichText::new(crate::i18n::trf(
                            "dialog.tab_default_grid",
                            &[(
                                "step",
                                &format!(
                                    "{} {}",
                                    trim_number(u.from_mm(tracedraw_core::default_tab_step())),
                                    u.short()
                                ),
                            )],
                        ))
                        .color(Tokens::text_dim()),
                    );
                }
                let mut remove = None;
                // The list scrolls in a room of its own, so the window keeps
                // its size as tabs are added or removed (#4551).
                let row_h = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
                egui::ScrollArea::vertical()
                    .id_salt("tab_stops_list")
                    .min_scrolled_height(row_h * 6.0)
                    .max_height(row_h * 6.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                for (i, t) in p.tabs.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let tip = crate::ui::tips::pair("dialog.tab_stop", "dialog.tab_stop_desc");
                        changed |= unit_value(ui, &format!("{}", i + 1), &tip, &mut t.pos, u);
                        egui::ComboBox::from_id_salt(("tab_kind", i))
                            .selected_text(tab_kind_name(t.kind))
                            .show_ui(ui, |ui| {
                                for k in TabKind::ALL {
                                    changed |= ui
                                        .selectable_value(&mut t.kind, k, tab_kind_name(k))
                                        .changed();
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::keyed("dialog.tab_kind"));
                        let leader_name = |l: Option<char>| match l {
                            None => tr("dialog.tab_leader_none"),
                            Some(c) => format!("{c}{c}{c}"),
                        };
                        egui::ComboBox::from_id_salt(("tab_leader", i))
                            .selected_text(leader_name(t.leader))
                            .show_ui(ui, |ui| {
                                for l in [None, Some('.'), Some('-'), Some('_')] {
                                    changed |= ui
                                        .selectable_value(&mut t.leader, l, leader_name(l))
                                        .changed();
                                }
                            })
                            .response
                            .rich_tip(crate::ui::tips::keyed("dialog.tab_leader"));
                        if ui
                            .small_button("x")
                            .rich_tip(crate::ui::tips::keyed("dialog.remove_tab"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                    });
                if let Some(i) = remove {
                    p.tabs.remove(i);
                    changed = true;
                }
                // A leader fills the gap a Tab typed in the text leaves:
                // with none typed there is nothing to fill (#4366).
                let no_tab_typed = target
                    .and_then(|id| app.doc().find_shape(id))
                    .is_some_and(|s| match &s.kind {
                        tracedraw_core::ShapeKind::Text { spans, .. } => {
                            !tracedraw_core::document::spans_text(spans).contains('\t')
                        }
                        _ => false,
                    });
                if no_tab_typed && p.tabs.iter().any(|t| t.leader.is_some()) {
                    ui.label(
                        egui::RichText::new(tr("dialog.tab_leader_needs_tab"))
                            .color(Tokens::text_dim()),
                    );
                }
                if ui
                    .ibutton("dialog.add_tab")
                    .rich_tip(crate::ui::tips::keyed("dialog.add_tab"))
                    .clicked()
                {
                    p.tabs.push(TabStop::left(next_tab_position(&p.tabs)));
                    changed = true;
                }
                // Every tab stop at once (#4551).
                if ui
                    .add_enabled(
                        !p.tabs.is_empty(),
                        crate::ui::btn_icons::Ib::new("dialog.remove_all_tabs"),
                    )
                    .rich_tip(crate::ui::tips::keyed("dialog.remove_all_tabs"))
                    .clicked()
                {
                    p.tabs.clear();
                    changed = true;
                }
            }
            Dialog::TextColumns => {
                changed |= columns_settings(ui, &mut p, u);
            }
            Dialog::TextBullets => {
                changed |= ui
                    .checkbox(&mut p.bullets, tr("dialog.use_bullets"))
                    .rich_tip(crate::ui::tips::keyed("dialog.use_bullets"))
                    .changed();
                changed |= bullet_settings(app, ui, &mut p, u);
            }
            _ => {
                let mut on = p.drop_cap_lines > 1;
                if ui
                    .checkbox(&mut on, tr("dialog.use_drop_cap"))
                    .rich_tip(crate::ui::tips::keyed("dialog.use_drop_cap"))
                    .changed()
                {
                    p.drop_cap_lines = if on { 3 } else { 0 };
                    changed = true;
                }
                if on {
                    crate::ui::tips::tip_over(
                        ui,
                        crate::ui::tips::keyed("dialog.lines_dropped"),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.label(tr("dialog.lines_dropped"));
                                changed |= ui
                                    .add(
                                        crate::ui::field::NumField::new(&mut p.drop_cap_lines)
                                            .range(2..=10),
                                    )
                                    .changed();
                            })
                        },
                    );
                }
            }
        }
        if crate::ui::chrome::button_row(ui, &[&tr("dialog.close")], false).is_some() {
            *close = true;
        }
    });
    if changed {
        match target {
            Some(id) => app.set_paragraph_style(id, p),
            None => app.set_default_paragraph(p),
        }
    }
}

fn encode_dialog(app: &mut App, ctx: &Context, st: &mut EncodeState, close: &mut bool) {
    use crate::encode::Encoding;
    let original = app.selected_text_content();
    let mut apply = false;
    window(ctx, tr("dialog.encode")).show(ctx, |ui| {
        ui.set_min_width(420.0);
        ui.label(egui::RichText::new(tr("dialog.encode_hint")).color(Tokens::text_dim()));
        ui.add_space(4.0);
        let combo = |ui: &mut Ui, id: &str, id_key: &str, v: &mut Encoding| {
            ui.horizontal(|ui| {
                ui.label(tr(id_key));
                crate::ui::keynav::ComboBox::from_id_salt(id)
                    .selected_text(v.name())
                    .show_ui(ui, |ui| {
                        for e in Encoding::ALL {
                            ui.selectable_value(v, e, e.name());
                        }
                    })
                    .response
                    .rich_tip(crate::ui::tips::keyed(id_key));
            });
        };
        combo(ui, "encode_from", "dialog.encode_from", &mut st.from);
        combo(ui, "encode_to", "dialog.encode_to", &mut st.to);
        ui.separator();
        ui.label(tr("dialog.preview"));
        let preview = crate::encode::reinterpret(&original, st.from, st.to);
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut preview.clone())
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let can = !original.is_empty() && st.from != st.to;
            if ui
                .add_enabled(can, egui::Button::new(tr("dialog.ok")))
                .rich_tip_always(crate::ui::tips::keyed("dialog.ok"))
                .clicked()
                || (can && enter_pressed(ui))
            {
                apply = true;
                *close = true;
            }
            if ui
                .button(tr("dialog.cancel"))
                .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                .clicked()
            {
                *close = true;
            }
        });
    });
    if apply {
        app.reencode_selected_text(st.from, st.to);
    }
}

fn border_grommet_dialog(
    app: &mut App,
    ctx: &Context,
    st: &mut crate::border_grommet::BorderGrommetState,
    close: &mut bool,
) {
    use crate::border_grommet::{BorderKind, GrommetLook, Source};
    let units = app.units;
    let has_selection = crate::border_grommet::source_area(app, Source::Selection).is_some();
    if !has_selection {
        st.source = Source::Page;
    }
    let area = crate::border_grommet::source_area(app, st.source).map(|a| st.design_area(a));
    let mut ok = false;
    let mut help = false;
    let length = |ui: &mut Ui, mm: &mut f64, min: f64, tip: &str| {
        let mut v = units.from_mm(*mm);
        if ui
            .add_sized(
                [90.0, 22.0],
                crate::ui::field::NumField::new(&mut v)
                    .speed(0.1)
                    .max_decimals(3)
                    .suffix(format!(" {}", units.short())),
            )
            .rich_tip_always(tip)
            .changed()
        {
            *mm = units.to_mm(v).max(min);
        }
    };
    window(ctx, tr("border_grommet.title")).show(ctx, |ui| {
        ui.horizontal_top(|ui| {
            border_grommet_preview(ui, st, area, units);
            ui.vertical(|ui| {
                ui.set_width(250.0);
                // The banner's whole set-up in one click (#4811).
                if ui
                    .add_sized(
                        [ui.available_width(), 26.0],
                        crate::ui::btn_icons::Ib::new("border_grommet.banner"),
                    )
                    .rich_tip(crate::ui::tips::keyed("border_grommet.banner"))
                    .clicked()
                {
                    *st = st.banner();
                }
                ui.add_space(4.0);
                group(ui, &tr("border_grommet.source"), |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(
                            &mut st.source,
                            Source::Page,
                            tr("border_grommet.source_page"),
                        )
                        .rich_tip(crate::ui::tips::keyed("border_grommet.source_page"));
                        ui.add_enabled_ui(has_selection, |ui| {
                            ui.radio_value(
                                &mut st.source,
                                Source::Selection,
                                tr("border_grommet.source_selection"),
                            )
                            .rich_tip_always(crate::ui::tips::keyed(
                                "border_grommet.source_selection",
                            ));
                        });
                    });
                    // A finished size typed in: the page takes it (#4811).
                    ui.checkbox(&mut st.set_size, tr("border_grommet.set_size"))
                        .rich_tip(crate::ui::tips::keyed("border_grommet.set_size"));
                    ui.add_enabled_ui(st.set_size, |ui| {
                        ui.horizontal(|ui| {
                            let tip = crate::ui::tips::keyed("border_grommet.set_size");
                            length(ui, &mut st.size.width, 1.0, &tip);
                            ui.label("x");
                            length(ui, &mut st.size.height, 1.0, &tip);
                        });
                    });
                });
                group(ui, &tr("border_grommet.border"), |ui| {
                    ui.checkbox(&mut st.add_border, tr("border_grommet.add_border"))
                        .rich_tip(crate::ui::tips::keyed("border_grommet.add_border"));
                    ui.add_enabled_ui(st.add_border, |ui| {
                        egui::Grid::new("bg_border").num_columns(2).show(ui, |ui| {
                            ui.label(tr("border_grommet.type"));
                            crate::ui::keynav::ComboBox::from_id_salt("bg_kind")
                                .selected_text(tr(st.border.key()))
                                .show_ui(ui, |ui| {
                                    for k in BorderKind::ALL {
                                        ui.selectable_value(&mut st.border, k, tr(k.key()));
                                    }
                                })
                                .response
                                .rich_tip_always(crate::ui::tips::pair(
                                    "border_grommet.type",
                                    "border_grommet.border_type_desc",
                                ));
                            ui.end_row();
                            ui.label(tr("border_grommet.size"));
                            let tip = crate::ui::tips::pair(
                                "border_grommet.size",
                                "border_grommet.border_size_desc",
                            );
                            length(ui, &mut st.width_mm, 0.0, &tip);
                            ui.end_row();
                            if st.border == BorderKind::Solid {
                                ui.label(tr("border_grommet.border_color"));
                                crate::ui::color_picker::color_button(ui, &mut st.color);
                                ui.end_row();
                            }
                        });
                    });
                });
                // Named guides for the print set-up (#4811).
                group(ui, &tr("border_grommet.guides"), |ui| {
                    ui.checkbox(&mut st.guides, tr("border_grommet.add_guides"))
                        .rich_tip(crate::ui::tips::keyed("border_grommet.add_guides"));
                    ui.add_enabled_ui(st.guides, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr("border_grommet.safe"));
                            let tip = crate::ui::tips::keyed("border_grommet.safe");
                            length(ui, &mut st.safe_mm, 0.0, &tip);
                        });
                    });
                    ui.checkbox(&mut st.dimensions, tr("border_grommet.dimensions"))
                        .rich_tip(crate::ui::tips::keyed("border_grommet.dimensions"));
                });
                group(ui, &tr("border_grommet.grommet"), |ui| {
                    ui.checkbox(&mut st.grommets, tr("border_grommet.add_grommets"))
                        .rich_tip(crate::ui::tips::keyed("border_grommet.add_grommets"));
                    ui.add_enabled_ui(st.grommets, |ui| {
                        let g = &mut st.grommet;
                        ui.add_enabled_ui(st.add_border, |ui| {
                            ui.checkbox(&mut g.use_border, tr("border_grommet.use_border"))
                                .rich_tip_always(crate::ui::tips::keyed(
                                    "border_grommet.use_border",
                                ));
                        });
                        egui::Grid::new("bg_grommet").num_columns(2).show(ui, |ui| {
                            ui.label(tr("border_grommet.size"));
                            let tip = crate::ui::tips::pair(
                                "border_grommet.size",
                                "border_grommet.grommet_size_desc",
                            );
                            length(ui, &mut g.diameter_mm, 0.1, &tip);
                            ui.end_row();
                            ui.label(tr("border_grommet.margin"));
                            ui.add_enabled_ui(!(g.use_border && st.add_border), |ui| {
                                let tip = crate::ui::tips::keyed("border_grommet.margin");
                                length(ui, &mut g.margin_mm, 0.0, &tip);
                            });
                            ui.end_row();
                            ui.label("");
                            ui.add_enabled_ui(!(g.use_border && st.add_border), |ui| {
                                ui.checkbox(
                                    &mut g.from_finished,
                                    tr("border_grommet.from_finished"),
                                )
                                .rich_tip_always(crate::ui::tips::keyed(
                                    "border_grommet.from_finished",
                                ));
                            });
                            ui.end_row();
                            // Rings round a printed dot (#4811).
                            ui.label(tr("border_grommet.look"));
                            crate::ui::keynav::ComboBox::from_id_salt("bg_look")
                                .selected_text(tr(g.look.key()))
                                .show_ui(ui, |ui| {
                                    for k in GrommetLook::ALL {
                                        ui.selectable_value(&mut g.look, k, tr(k.key()))
                                            .rich_tip(crate::ui::tips::pair(
                                                k.key(),
                                                &format!("{}_desc", k.key()),
                                            ));
                                    }
                                })
                                .response
                                .rich_tip_always(crate::ui::tips::pair(
                                    g.look.key(),
                                    &format!("{}_desc", g.look.key()),
                                ));
                            ui.end_row();
                            if g.look == GrommetLook::Ring {
                                ui.label(tr("border_grommet.hole"));
                                let tip = crate::ui::tips::keyed("border_grommet.hole");
                                length(ui, &mut g.hole_mm, 0.0, &tip);
                                ui.end_row();
                                ui.label(tr("border_grommet.dot"));
                                ui.horizontal(|ui| {
                                    let tip = crate::ui::tips::keyed("border_grommet.dot");
                                    length(ui, &mut g.dot_mm, 0.1, &tip);
                                    ui.checkbox(&mut g.dot_white, tr("border_grommet.dot_white"))
                                        .rich_tip(crate::ui::tips::keyed(
                                            "border_grommet.dot_white",
                                        ));
                                });
                                ui.end_row();
                            }
                        });
                        ui.separator();
                        ui.label(egui::RichText::new(tr("border_grommet.placement")).strong());
                        ui.horizontal(|ui| {
                            for (i, (on, key)) in [
                                (&mut g.corners, "border_grommet.place_corners"),
                                (&mut g.top, "border_grommet.place_top"),
                                (&mut g.bottom, "border_grommet.place_bottom"),
                                (&mut g.left, "border_grommet.place_left"),
                                (&mut g.right, "border_grommet.place_right"),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if placement_button(ui, i, *on)
                                    .rich_tip_always(crate::ui::tips::keyed(key))
                                    .clicked()
                                {
                                    *on = !*on;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut g.by_count, true, tr("border_grommet.number"))
                                .rich_tip_always(crate::ui::tips::keyed("border_grommet.number"));
                            ui.add_enabled_ui(g.by_count, |ui| {
                                ui.add(
                                    crate::ui::field::NumField::new(&mut g.count_per_edge)
                                        .range(2..=200),
                                )
                                .rich_tip_always(crate::ui::tips::keyed("border_grommet.number"));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut g.by_count, false, tr("border_grommet.spacing"))
                                .rich_tip_always(crate::ui::tips::keyed("border_grommet.spacing"));
                            ui.add_enabled_ui(!g.by_count, |ui| {
                                let tip = crate::ui::tips::keyed("border_grommet.spacing");
                                length(ui, &mut g.spacing_mm, 1.0, &tip);
                            });
                        });
                        ui.add_enabled_ui(!g.by_count, |ui| {
                            ui.checkbox(&mut g.at_most, tr("border_grommet.at_most"))
                                .rich_tip_always(crate::ui::tips::keyed("border_grommet.at_most"));
                        });
                    });
                });
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            help = ui
                .add_sized([27.0, 27.0], egui::Button::new("?"))
                .rich_tip(crate::ui::tips::keyed("dialog.help_button"))
                .clicked();
            if ui
                .add_sized([100.0, 27.0], crate::ui::btn_icons::Ib::new("dialog.reset"))
                .rich_tip(crate::ui::tips::keyed("dialog.reset"))
                .clicked()
            {
                *st = Default::default();
            }
            let can = st.does_something() && area.is_some();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_sized([100.0, 27.0], egui::Button::new(tr("dialog.cancel")))
                    .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
                    .clicked()
                {
                    *close = true;
                }
                if ui
                    .add_enabled(
                        can,
                        egui::Button::new(tr("dialog.ok")).min_size(egui::vec2(100.0, 27.0)),
                    )
                    .rich_tip_always(crate::ui::tips::keyed("dialog.ok"))
                    .clicked()
                    || (can && enter_pressed(ui))
                {
                    ok = true;
                    *close = true;
                }
            });
        });
    });
    if help {
        app.open_dialog_help();
    }
    if ok {
        let n = crate::border_grommet::apply(app, st);
        // Grommets on but none placed: the reason, not "0 marks" (#1332).
        let no_room =
            n == 0 && area.is_some_and(|a| !st.grommets_have_room(st.final_size(a.size())));
        app.status = if no_room {
            tr("border_grommet.no_room")
        } else {
            trf("border_grommet.done", &[("n", &n.to_string())])
        };
    }
}

/// A titled box around a group of fields.
fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(0xC8)))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong());
            add(ui);
        });
    ui.add_space(4.0);
}

/// One of the placement buttons: a page with its corners (0), or its
/// top (1), bottom (2), left (3) or right (4) edge marked; pressed when on.
pub(crate) fn placement_button(ui: &mut Ui, which: usize, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    let p = ui.painter();
    let fill = if on {
        crate::theme::Tokens::tool_hover()
    } else {
        egui::Color32::TRANSPARENT
    };
    let edge = if on || resp.hovered() {
        Tokens::ACCENT
    } else {
        egui::Color32::from_gray(0xB0)
    };
    p.rect(
        rect,
        2.0,
        fill,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let page = rect.shrink(6.0);
    p.rect_stroke(
        page,
        0.0,
        egui::Stroke::new(1.0, Tokens::text()),
        egui::StrokeKind::Inside,
    );
    let dot = |p: &egui::Painter, x: f32, y: f32| {
        p.circle_filled(egui::pos2(x, y), 1.4, Tokens::text());
    };
    let (l, r, t, b) = (
        page.left() + 2.0,
        page.right() - 2.0,
        page.top() + 2.0,
        page.bottom() - 2.0,
    );
    let mid_x = (l + r) / 2.0;
    let mid_y = (t + b) / 2.0;
    match which {
        0 => [(l, t), (r, t), (l, b), (r, b)]
            .iter()
            .for_each(|&(x, y)| dot(p, x, y)),
        1 => [l, mid_x, r].iter().for_each(|&x| dot(p, x, t)),
        2 => [l, mid_x, r].iter().for_each(|&x| dot(p, x, b)),
        3 => [t, mid_y, b].iter().for_each(|&y| dot(p, l, y)),
        _ => [t, mid_y, b].iter().for_each(|&y| dot(p, r, y)),
    }
    resp
}

/// The preview: the final page, its border, the original area dashed and
/// the grommets, with the final size under it.
fn border_grommet_preview(
    ui: &mut Ui,
    st: &crate::border_grommet::BorderGrommetState,
    area: Option<Rect>,
    units: Units,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(560.0, 440.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect(
        rect,
        0.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, egui::Color32::BLACK),
        egui::StrokeKind::Inside,
    );
    let Some(area) = area else {
        return;
    };
    let b = st.border_mm();
    let size = st.final_size(area.size());
    let room = rect.shrink2(egui::vec2(30.0, 40.0));
    let scale = (room.width() as f64 / size.width.max(1e-6))
        .min(room.height() as f64 / size.height.max(1e-6)) as f32;
    let outer = egui::Rect::from_center_size(
        room.center(),
        egui::vec2(size.width as f32 * scale, size.height as f32 * scale),
    );
    // Final page millimetres (y up) to the preview.
    let at = |x: f64, y: f64| {
        egui::pos2(
            outer.left() + x as f32 * scale,
            outer.bottom() - y as f32 * scale,
        )
    };
    let band = match st.border {
        crate::border_grommet::BorderKind::Solid => {
            let [r, g, bl] = st.color.to_rgb8();
            egui::Color32::from_rgb(r, g, bl)
        }
        _ => egui::Color32::from_gray(0xE4),
    };
    p.rect(
        outer,
        0.0,
        if b > 0.0 { band } else { egui::Color32::WHITE },
        egui::Stroke::new(1.0, egui::Color32::from_gray(0x80)),
        egui::StrokeKind::Inside,
    );
    let inner = egui::Rect::from_two_pos(at(b, b), at(b + area.width(), b + area.height()));
    p.rect_filled(inner, 0.0, egui::Color32::WHITE);
    // Mirrored and stretched edges drawn apart: hatching for the design
    // flipped over the edge, streaks for the edge drawn outwards; the
    // same grey band stood for both (#1332).
    let step = (b / 2.0).max(size.width.max(size.height) / 80.0);
    for (a, c) in crate::border_grommet::band_marks(st.border, size, b, step) {
        p.line_segment(
            [at(a.x, a.y), at(c.x, c.y)],
            egui::Stroke::new(1.0, egui::Color32::from_gray(0xB4)),
        );
    }
    let blue = egui::Color32::from_rgb(0x33, 0x33, 0xFF);
    for (a, c) in [
        (inner.left_top(), inner.right_top()),
        (inner.right_top(), inner.right_bottom()),
        (inner.right_bottom(), inner.left_bottom()),
        (inner.left_bottom(), inner.left_top()),
    ] {
        p.extend(egui::Shape::dashed_line(
            &[a, c],
            egui::Stroke::new(1.0, blue),
            4.0,
            3.0,
        ));
    }
    // The finished edge and the safe area (#4811).
    if st.guides {
        let (finished, safe) = st.finished_rects(size);
        let frame = |r: Rect| egui::Rect::from_two_pos(at(r.x0, r.y0), at(r.x1, r.y1));
        p.rect_stroke(
            frame(finished),
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0xE0, 0, 0x80)),
            egui::StrokeKind::Middle,
        );
        if let Some(safe) = safe {
            let r = frame(safe);
            for (a, c) in [
                (r.left_top(), r.right_top()),
                (r.right_top(), r.right_bottom()),
                (r.right_bottom(), r.left_bottom()),
                (r.left_bottom(), r.left_top()),
            ] {
                p.extend(egui::Shape::dashed_line(
                    &[a, c],
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(0, 0x80, 0xE0)),
                    4.0,
                    3.0,
                ));
            }
        }
    }
    let g = &st.grommet;
    let radius = (g.diameter_mm as f32 * scale / 2.0).max(2.0);
    let ring = g.look == crate::border_grommet::GrommetLook::Ring;
    for c in st.grommets_on(size) {
        let at_c = at(c.x, c.y);
        if ring {
            let (r, gr, bl) = crate::border_grommet::RING_COLOR;
            p.circle(
                at_c,
                radius,
                egui::Color32::from_rgb(r, gr, bl),
                egui::Stroke::new(1.0, egui::Color32::BLACK),
            );
            let hole = (g.hole_mm.clamp(0.0, g.diameter_mm) as f32 * scale / 2.0).max(1.0);
            p.circle(
                at_c,
                hole,
                egui::Color32::WHITE,
                egui::Stroke::new(1.0, egui::Color32::BLACK),
            );
            p.circle_filled(at_c, 1.5, egui::Color32::BLACK);
        } else {
            p.circle_stroke(at_c, radius, egui::Stroke::new(1.0, egui::Color32::BLACK));
        }
    }
    let fmt = |mm: f64| format!("{:.2} {}", units.from_mm(mm), units.short());
    p.text(
        rect.left_bottom() + egui::vec2(10.0, -8.0),
        egui::Align2::LEFT_BOTTOM,
        trf(
            "border_grommet.size_text",
            &[("h", &fmt(size.height)), ("w", &fmt(size.width))],
        ),
        egui::FontId::proportional(12.0),
        Tokens::text(),
    );
    // Grommets on but without room on the page: say so, where the
    // marks would be; nothing was placed with no word why (#1332).
    if !st.grommets_have_room(size) {
        p.text(
            rect.left_top() + egui::vec2(10.0, 8.0),
            egui::Align2::LEFT_TOP,
            tr("border_grommet.no_room"),
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(0xC0, 0x20, 0x20),
        );
    }
}

fn font_manager_dialog(app: &mut App, ctx: &Context, st: &mut FontManagerState, close: &mut bool) {
    crate::ui::font_manager::dialog(app, ctx, st, close);
}

/// A palette editor entry's colour: a spot colour when `spot` (its ink
/// named after the entry, the colour as its process stand-in; a spot
/// colour keeps its stand-in and tint under the new name), otherwise the
/// colour itself (a spot colour's process colour at its tint when it was
/// one).
pub(crate) fn palette_entry_color(name: &str, c: Color, spot: bool) -> Color {
    match (spot, c) {
        (
            true,
            Color::Spot {
                tint, c, m, y, k, ..
            },
        ) => Color::Spot {
            ink: crate::palette::spot_ink_id(name),
            tint,
            c,
            m,
            y,
            k,
        },
        (true, other) => crate::palette::spot_color(name, other),
        (false, s @ Color::Spot { .. }) => s.process(),
        (false, other) => other,
    }
}

/// A name box that opens with the focus and its text selected, so a
/// new name is typed straight over the old one (#4472): fresh when it was
/// not shown the frame before.
fn selected_name_field(ui: &mut egui::Ui, name: &mut String) -> egui::Response {
    let out = egui::TextEdit::singleline(name).show(ui);
    let id = out.response.id;
    let nr = ui.ctx().cumulative_frame_nr();
    let seen = id.with("shown_frame");
    let last = ui.ctx().data(|d| d.get_temp::<u64>(seen));
    ui.ctx().data_mut(|d| d.insert_temp(seen, nr));
    if last.is_none_or(|f| f + 1 < nr) {
        out.response.request_focus();
        let mut state = out.state.clone();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(name.chars().count()),
        )));
        state.store(ui.ctx(), id);
    }
    out.response.response
}

#[cfg(test)]
pub(crate) mod tests {

    /// #5989: Convert to Bitmap's size estimate is in KB under a
    /// megabyte and in MB with two decimals from there.
    #[test]
    fn the_bitmap_size_shows_megabytes_from_one_megabyte() {
        use super::uncompressed_size_text as text;
        assert_eq!(text(1), "1 KB");
        assert_eq!(text(7934 * 1024), "7.75 MB");
        assert_eq!(text(1023 * 1024), "1023 KB");
        assert_eq!(text(1024 * 1024), "1.00 MB");
        assert_eq!(text(1024 * 1024 + 1), "1.00 MB");
        assert_eq!(text(3 * 1024 * 1024 + 512 * 1024), "3.50 MB");
    }

    /// #4837: the Print dialog's Preview pane button shows the sheets as
    /// they print beside the settings, a sheet at a time, built again
    /// when the drawing changes; turned off, the pane and its sheets go.
    #[test]
    fn the_print_dialog_shows_the_sheets_beside_its_settings() {
        fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
            fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => {
                        out.push((t.galley.text().to_string(), t.visual_bounding_rect()))
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for c in shapes {
                walk(&c.shape, &mut out);
            }
            out
        }
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.add_page();
        app.add_page();
        app.dialog = Dialog::Print(PrintState::default());
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
            out.shapes
        };
        let click = |app: &mut App, text: &str| {
            let mut at = None;
            for _ in 0..4 {
                let shapes = run(app, Vec::new());
                at = texts(&shapes).into_iter().find(|(t, _)| t == text);
                if at.is_some() {
                    break;
                }
            }
            let at = at.unwrap_or_else(|| panic!("{text:?} is drawn")).1.center();
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run(app, vec![egui::Event::PointerMoved(at)]);
            run(app, vec![button(true)]);
            run(app, vec![button(false)]);
        };
        let sheet = |n: usize| {
            crate::i18n::trf(
                "print.sheet_of",
                &[("n", &n.to_string()), ("total", "3")],
            )
        };
        assert!(!app.settings.printing.inline_preview);
        run(&mut app, Vec::new());
        assert!(app.print_inline.is_none(), "off: no pane");
        click(&mut app, &tr("print.inline_preview"));
        assert!(app.settings.printing.inline_preview, "the button turns it on");
        let shapes = run(&mut app, Vec::new());
        assert!(
            texts(&shapes).iter().any(|(t, _)| *t == sheet(1)),
            "a sheet per page, the first shown"
        );
        assert!(matches!(app.dialog, Dialog::Print(_)), "the dialog stays");
        click(&mut app, ">");
        assert_eq!(app.print_inline.as_ref().map(|p| p.sheet), Some(1));
        let shapes = run(&mut app, Vec::new());
        assert!(texts(&shapes).iter().any(|(t, _)| *t == sheet(2)));
        // A page more: the sheets are built again.
        app.add_page();
        let shapes = run(&mut app, Vec::new());
        let four = crate::i18n::trf("print.sheet_of", &[("n", "2"), ("total", "4")]);
        assert!(texts(&shapes).iter().any(|(t, _)| *t == four), "rebuilt");
        click(&mut app, &tr("print.inline_preview"));
        assert!(!app.settings.printing.inline_preview);
        run(&mut app, Vec::new());
        assert!(app.print_inline.is_none(), "off again: the sheets go");
    }

    /// #4562: the Print dialog's tiles of a poster can show on the page
    /// in the drawing window, named, and stay there after the dialog
    /// closes until turned off in it.
    #[test]
    fn the_poster_tiles_show_on_the_page() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let run = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
            let mut texts = Vec::new();
            fn walk(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for c in &out.shapes {
                walk(&c.shape, &mut texts);
            }
            texts
        };
        let mut st = PrintState::default();
        st.tile = true;
        st.fit_to_page = false;
        st.scale = 300.0;
        app.dialog = Dialog::Print(st.clone());
        run(&mut app);
        assert!(app.print_tiles.is_none(), "off unless asked");
        st.show_tiles = true;
        app.dialog = Dialog::Print(st.clone());
        run(&mut app);
        let (t, k) = app.print_tiles.expect("the tiles to show");
        assert_eq!((t, k), (st.tiling(), 3.0));
        app.dialog = Dialog::None;
        let texts = run(&mut app);
        assert!(texts.iter().any(|t| t == "A1") && texts.iter().any(|t| t == "B2"));
        // Opened again, the box is still ticked; unticked, they go.
        app.print();
        let Dialog::Print(st) = &mut app.dialog else {
            panic!("print dialog");
        };
        assert!(st.show_tiles);
        st.show_tiles = false;
        run(&mut app);
        assert!(app.print_tiles.is_none());
        app.dialog = Dialog::None;
        let texts = run(&mut app);
        assert!(!texts.iter().any(|t| t == "A1"));
    }

    /// #3183: the Data Merge dialog's button that opens the docker reads
    /// Continue, as the merge is still to be made there.
    #[test]
    fn the_data_merge_dialog_goes_on_with_continue() {
        assert_eq!(crate::i18n::tr("merge.finish"), "Continue");
    }

    /// Every page size preset has its own name and size (in either
    /// orientation), so a page's size names one preset; the favourites
    /// and the names saved settings refer to are all there.
    #[test]
    fn page_size_presets_are_distinct_and_keep_their_names() {
        use std::collections::HashSet;
        let all = paper_presets();
        assert!(all.len() > 100, "{}", all.len());
        let names: HashSet<_> = all.iter().map(|(n, _)| *n).collect();
        assert_eq!(names.len(), all.len(), "duplicate names");
        for (i, (a, sa)) in all.iter().enumerate() {
            assert!(sa.width > 0.0 && sa.height > 0.0, "{a}");
            for (b, sb) in &all[i + 1..] {
                assert!(!same_size(*sa, *sb), "{a} and {b} share a size");
            }
        }
        for n in FAVOURITE_PAPERS.iter().chain(&[
            "Tabloid",
            "Business card",
            "Web 1920x1080",
            "Web 1280x720",
            "Square 1080",
        ]) {
            assert!(names.contains(n), "{n}");
        }
        for (key, _) in paper_preset_groups() {
            assert_ne!(crate::i18n::tr(key), key.rsplit('.').next().unwrap_or(key));
        }
    }

    #[test]
    fn object_size_dialog_stretches_the_selection_to_the_size_typed() {
        let mut app = App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        let Some(Dialog::ObjectSize { width, height, .. }) = object_size_dialog(&app) else {
            panic!("not the Object Size dialog");
        };
        assert!((width - 40.0).abs() < 0.5 && (height - 20.0).abs() < 0.5);
        apply_object_size(&mut app, 80.0, 10.0, false);
        let b = app.selection_bounds().expect("bounds");
        assert!((b.width() - 80.0).abs() < 0.5, "{b:?}");
        assert!((b.height() - 10.0).abs() < 0.5, "{b:?}");
        app.select(vec![]);
        assert!(object_size_dialog(&app).is_none());
    }

    /// #3799: with "Show on the selection" ticked the size typed goes
    /// onto the selection at once; Cancel puts it back, OK keeps it as
    /// one undo step. Off by default.
    #[test]
    fn object_size_box_shows_the_size_on_the_selection_when_ticked() {
        assert!(!crate::settings::Settings::default().object_size_live);
        let mut app = App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        let steps = app.engine.history_labels().0.len();
        let width = |app: &App| app.selection_bounds().expect("bounds").width();
        object_size_live(&mut app, 80.0, 20.0, false);
        assert!((width(&app) - 40.0).abs() < 0.5, "unticked: no change");
        object_size_live(&mut app, 80.0, 20.0, true);
        assert!((width(&app) - 80.0).abs() < 0.5, "ticked: shown at once");
        object_size_live(&mut app, 60.0, 20.0, true);
        assert!((width(&app) - 60.0).abs() < 0.5, "follows the typing");
        end_object_size_preview(&mut app);
        assert!((width(&app) - 40.0).abs() < 0.5, "Cancel puts it back");
        assert_eq!(app.engine.history_labels().0.len(), steps);
        object_size_live(&mut app, 70.0, 20.0, true);
        object_size_ok(&mut app, 70.0, 20.0, false);
        assert!((width(&app) - 70.0).abs() < 0.5);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1, "one step");
        app.undo();
        assert!((width(&app) - 40.0).abs() < 0.5);
    }

    /// The Object Size box opens with the Width box taking the keyboard,
    /// its number selected: the numbers typed and Enter resize without
    /// the mouse (#3890).
    #[test]
    fn object_size_box_takes_the_width_typed_and_enter() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        app.units = Units::Millimeters;
        app.scale_locked = true;
        app.dialog = object_size_dialog(&app).expect("the Object Size dialog");
        frame(&ctx, &mut app, false);
        assert!(ctx.memory(|m| m.focused()).is_some(), "the Width box has the keyboard");
        assert!(matches!(app.dialog, Dialog::ObjectSize { fresh: false, .. }));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events: vec![egui::Event::Text("70".into())],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show(&mut app, &ui.ctx().clone()));
        out.textures_delta.clear();
        frame(&ctx, &mut app, true);
        frame(&ctx, &mut app, false);
        assert!(matches!(app.dialog, Dialog::None), "Enter applies and closes");
        let b = app.selection_bounds().expect("bounds");
        assert!((b.width() - 70.0).abs() < 0.5, "{b:?}");
        assert!((b.height() - 35.0).abs() < 0.5, "kept in proportion: {b:?}");
    }

    /// The Page Size dialog opens with Apply to all pages off, so a new
    /// size changes only the current page; once ticked and confirmed, it
    /// opens ticked the next time, and unticked again after that (#2696).
    #[test]
    fn page_size_dialog_applies_to_one_page_unless_all_was_chosen() {
        let mut app = App::headless();
        app.add_page();
        assert_eq!(app.doc().pages.len(), 2);
        let all = |d: Dialog| match d {
            Dialog::PageSize { all_pages, .. } => all_pages,
            _ => panic!("not the Page Size dialog"),
        };
        assert!(!all(page_size_dialog(&app)));
        let first = app.doc().pages[0].size;
        apply_page_size(&mut app, Size::new(100.0, 50.0), false);
        let sizes: Vec<Size> = app.doc().pages.iter().map(|p| p.size).collect();
        assert_eq!(
            sizes
                .iter()
                .filter(|s| **s == Size::new(100.0, 50.0))
                .count(),
            1
        );
        assert!(sizes.contains(&first));
        assert!(!all(page_size_dialog(&app)));
        apply_page_size(&mut app, Size::new(80.0, 80.0), true);
        assert!(app
            .doc()
            .pages
            .iter()
            .all(|p| p.size == Size::new(80.0, 80.0)));
        assert!(all(page_size_dialog(&app)));
        apply_page_size(&mut app, Size::new(60.0, 40.0), false);
        assert!(!all(page_size_dialog(&app)));
        assert!(!crate::settings::Settings::default().page_size_all);
    }

    /// A page size finds its preset in either orientation, a saved size
    /// first, and a size no preset has is custom.
    #[test]
    fn a_page_size_finds_its_name() {
        let none: &[crate::settings::PageSizePreset] = &[];
        assert_eq!(
            paper_name(Size::new(210.0, 297.0), none).as_deref(),
            Some("A4")
        );
        assert_eq!(
            paper_name(Size::new(1189.0, 841.0), none).as_deref(),
            Some("A0")
        );
        assert_eq!(
            paper_name(Size::new(104.775, 241.3), none).as_deref(),
            Some("Envelope #10")
        );
        assert_eq!(paper_name(Size::new(123.0, 45.0), none), None);
        let saved = vec![crate::settings::PageSizePreset {
            name: "My label".into(),
            width_mm: 45.0,
            height_mm: 123.0,
        }];
        assert_eq!(
            paper_name(Size::new(123.0, 45.0), &saved).as_deref(),
            Some("My label")
        );
    }

    #[test]
    fn a_pixel_size_sets_the_resolution_that_gives_it() {
        // A 10 mm square at 300 dpi.
        assert_eq!(export_pixels(10.0, 10.0, 300.0), (119, 119));
        for px in [1u32, 16, 32, 48, 256, 900] {
            let dpi = dpi_for_pixels(10.0, px).expect("dpi");
            assert_eq!(export_pixels(10.0, 5.0, dpi).0, px, "{px}");
        }
        // An A4 page down to a few pixels: the lowest resolution.
        let dpi = dpi_for_pixels(210.0, 2).expect("dpi");
        assert_eq!(dpi, MIN_EXPORT_DPI);
        assert_eq!(export_pixels(210.0, 297.0, dpi), (9, 12));
        assert_eq!(dpi_for_pixels(0.0, 32), None);
        assert_eq!(dpi_for_pixels(f64::NAN, 32), None);
        assert_eq!(dpi_for_pixels(1.0, 1_000_000), Some(2400.0));
    }

    /// #5766: a page of 1280 by 720 pixels of 72 dpi, kept in millimetres,
    /// comes out 1280 by 720 at 72 dpi, not 1281 by 721; a size really a
    /// little over a pixel still rounds up.
    #[test]
    fn a_page_measured_in_pixels_exports_at_its_pixel_size() {
        let mm = |px: f64, dpi: f64| px * 25.4 / dpi;
        for dpi in [72.0, 96.0, 150.0, 300.0] {
            for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1707.0, 961.0), (3.0, 7.0)] {
                assert_eq!(
                    export_pixels(mm(w, dpi), mm(h, dpi), dpi),
                    (w as u32, h as u32),
                    "{w}x{h} at {dpi}"
                );
                let (pw, ph, _) = tracedraw_render::ViewTransform::whole_page(
                    mm(w, dpi),
                    mm(h, dpi),
                    dpi / 25.4,
                );
                assert_eq!((pw, ph), (w as u32, h as u32), "{w}x{h} at {dpi}");
            }
        }
        assert_eq!(export_pixels(mm(1280.01, 72.0), 10.0, 72.0).0, 1281);
        // Export for Web takes the drawing's own pixels when it is
        // measured in them, 96 dpi otherwise.
        use crate::app::Units;
        assert_eq!(ExportState::web_for(Units::Pixels, 72.0).dpi, 72.0);
        assert_eq!(ExportState::web_for(Units::Millimeters, 300.0).dpi, 96.0);
        assert_eq!(ExportState::web_for(Units::Pixels, f64::NAN).dpi, 96.0);
        let st = ExportState::web_for(Units::Pixels, 72.0);
        assert_eq!(export_pixels(mm(1280.0, 72.0), mm(720.0, 72.0), st.render_dpi()), (1280, 720));
    }
    use super::*;

    #[test]
    fn palette_entries_turn_into_spot_colours_and_back() {
        let cmyk = Color::cmyk_pct(10.0, 20.0, 30.0, 40.0);
        let spot = palette_entry_color("Spot_2_L", cmyk, true);
        assert_eq!(spot, crate::palette::spot_color("Spot_2_L", cmyk));
        // Renaming the entry renames its ink, the stand-in stays.
        let renamed = palette_entry_color("Spot_4_F", spot, true);
        let (Color::Spot { ink: a, c: ca, .. }, Color::Spot { ink: b, c: cb, .. }) =
            (spot, renamed)
        else {
            panic!("not spot colours");
        };
        assert_ne!(a, b);
        assert_eq!(b, crate::palette::spot_ink_id("Spot_4_F"));
        assert!((ca - cb).abs() < 1e-6);
        // A tint is kept under the new name.
        let half = Color::Spot {
            ink: 3,
            tint: 0.5,
            c: 0.0,
            m: 1.0,
            y: 0.0,
            k: 0.0,
        };
        let Color::Spot { ink, tint, m, .. } = palette_entry_color("Rose", half, true) else {
            panic!("not a spot colour");
        };
        assert_eq!(ink, crate::palette::spot_ink_id("Rose"));
        assert_eq!((tint, m), (0.5, 1.0));
        // Unticked, the entry is its process colour at its tint.
        assert_eq!(
            palette_entry_color("Rose", half, false),
            Color::Cmyk {
                c: 0.0,
                m: 0.5,
                y: 0.0,
                k: 0.0
            }
        );
        let back = palette_entry_color("Spot_4_F", renamed, false);
        let Color::Cmyk { c, m, y, k } = back else {
            panic!("not CMYK: {back:?}");
        };
        assert!((c - 0.1).abs() < 1e-3 && (m - 0.2).abs() < 1e-3);
        assert!((y - 0.3).abs() < 1e-3 && (k - 0.4).abs() < 1e-3);
        assert_eq!(palette_entry_color("Plain", cmyk, false), cmyk);
    }

    /// Every dialog, as the menus open it.
    pub(crate) fn all_dialogs(app: &App) -> Vec<Dialog> {
        let layer = app.active_layer().unwrap_or(tracedraw_core::LayerId(1));
        vec![
            Dialog::NodeAlign {
                horizontal: true,
                vertical: false,
            },
            Dialog::BitmapBw(Default::default()),
            Dialog::BitmapDuotone(Default::default()),
            Dialog::BitmapPaletted(Default::default()),
            Dialog::RemoveBackground(Default::default()),
            Dialog::RenamePage {
                name: "Page".into(),
            },
            Dialog::GoToPage { page: 1 },
            Dialog::PageSpacing { value: 30.0 },
            Dialog::OutlineOffset {
                distance: 2.0,
                outside: true,
                join: Default::default(),
                steps: 1,
            },
            Dialog::ArrangeGrid {
                columns: 3,
                gap_x: 2.0,
                gap_y: 2.0,
                by_position: false,
                compact: false,
                align_x: 1,
                align_y: 1,
            },
            Dialog::GatherPages {
                gap: 5.0,
                resize: true,
                delete: true,
            },
            Dialog::MultipagePages {
                all: false,
                range: "1-2".into(),
            },
            Dialog::InsertPage {
                count: 1,
                after: true,
            },
            Dialog::DeletePage {
                from: 1,
                to: 1,
                through: true,
            },
            Dialog::duplicate_page(),
            Dialog::PageSize {
                width: 210.0,
                height: 297.0,
                all_pages: false,
            },
            Dialog::Options,
            Dialog::PageNumberSettings,
            Dialog::RenameLayer {
                layer,
                name: "Layer".into(),
            },
            Dialog::LayerProperties(crate::ui::objects_docker::LayerProps {
                layer,
                name: "Layer".into(),
                visible: true,
                printable: true,
                locked: false,
                master: true,
                desktop: false,
                scope: tracedraw_core::MasterScope::All,
                use_page_range: false,
                page_range: "1".into(),
                in_front: false,
                color: None,
            }),
            Dialog::DocumentProperties(Box::default()),
            Dialog::OldCdrVersion { version: 9 },
            Dialog::OpenDrawingError("Could not open a drawing".into()),
            Dialog::ConfirmClose,
            Dialog::ConfirmCdrOverwrite {
                path: "/nowhere/art.cdr".into(),
            },
            Dialog::DamagedFile {
                path: "/nowhere/art.cdr".into(),
                reason: "content/riffData.cdr: Invalid checksum".into(),
            },
            Dialog::ConfirmResetSettings,
            Dialog::ConfirmRevert,
            Dialog::Updates,
            Dialog::Benchmark,
            Dialog::Plugins,
            Dialog::SizesAreas(Default::default()),
            Dialog::SizesAreas(crate::ui::sizes::SizesTab::Pages),
            Dialog::UpdatePolicy,
            Dialog::Recover(vec![crate::recovery::Found {
                marker: "/nowhere/session-x.json".into(),
                backups: vec!["/nowhere/AutoBackup_of_art.tdraw".into()],
            }]),
            Dialog::Export(ExportState::default()),
            Dialog::Print(PrintState::default()),
            Dialog::PrintMerge(PrintMergeState::default()),
            Dialog::CreateTable {
                rows: 3,
                cols: 4,
                width: 75.0,
                height: 100.0,
            },
            Dialog::TextToTable(crate::table::TextToTable::detect("a, b")),
            Dialog::TableCount(crate::ui::table_bar::TableCountState {
                kind: crate::ui::table_bar::TableCountKind::InsertRows,
                count: 2,
                after: true,
            }),
            Dialog::TableCount(crate::ui::table_bar::TableCountState {
                kind: crate::ui::table_bar::TableCountKind::SplitCols,
                count: 3,
                after: false,
            }),
            Dialog::CreatePattern { vector: true },
            Dialog::CreatePattern { vector: false },
            Dialog::StretchZones(Default::default()),
            Dialog::PasteSpecial(PasteSpecialState::default()),
            Dialog::Barcode(BarcodeState::default()),
            Dialog::Formula(Default::default()),
            Dialog::TransformEach(Default::default()),
            Dialog::Flare(Default::default()),
            Dialog::Calendar(Default::default()),
            Dialog::Impact(Default::default()),
            Dialog::ContactSheet(Default::default()),
            Dialog::Collage(Default::default()),
            Dialog::Serials(Default::default()),
            Dialog::NumberTexts(Default::default()),
            Dialog::Chart(Default::default()),
            Dialog::QrMerge(Default::default()),
            Dialog::Pins(Default::default()),
            Dialog::ConvertToBitmap(crate::bitmap_modes::ConvertOptions {
                dpi: 150.0,
                mode: crate::bitmap_modes::ConvertMode::BlackWhite,
                dithered: true,
                ..Default::default()
            }),
            Dialog::StraightenImage(crate::ui::straighten_dialog::StraightenState {
                s: crate::straighten::Straighten {
                    angle: 5.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
            Dialog::Resample(crate::resample::ResampleState::new(
                (400, 300),
                (100.0, 75.0),
            )),
            Dialog::InflateBitmap(InflateState {
                base: (40, 30),
                pw: 120.0,
                ph: 110.0,
                keep: false,
            }),
            Dialog::Trace(TraceState::new(
                crate::trace::Preset::Logo,
                &Default::default(),
            )),
            Dialog::Effect(crate::ui::effect_dialog::EffectState::new("emboss")),
            Dialog::Effect(crate::ui::effect_dialog::EffectState::new("tone_curve")),
            Dialog::Effect(crate::ui::effect_dialog::EffectState::new(
                "image_adjustments",
            )),
            Dialog::TextTabs,
            Dialog::TextColumns,
            Dialog::TextBullets,
            Dialog::TextDropCap,
            Dialog::TextStatistics,
            Dialog::ChangeCase(crate::ops2::CaseMode::Sentence),
            Dialog::WritingTools(Default::default()),
            Dialog::WritingTools(crate::ui::writing_tools::WritingToolsState::on_tab(1)),
            Dialog::WritingTools(crate::ui::writing_tools::WritingToolsState::on_tab(2)),
            Dialog::CustomHyphens(Default::default()),
            Dialog::Encode(EncodeState::default()),
            Dialog::PictureCaptions(Default::default()),
            Dialog::ScaleKnown(Default::default()),
            Dialog::TableShapes(Default::default()),
            Dialog::AiTurn(Default::default()),
            Dialog::AiSketch(Default::default()),
            Dialog::AiRemove(Default::default()),
            Dialog::AiEditArea(Default::default()),
            Dialog::BorderGrommet(crate::border_grommet::BorderGrommetState::default()),
            Dialog::ColorManagement(Default::default()),
            Dialog::FontManager(FontManagerState::default()),
            Dialog::TraceCut(Box::default()),
            Dialog::PaletteEditor(PaletteEditorState::default()),
            Dialog::PictureColors(Box::new(
                crate::ui::picture_colors::PictureColorsState::new(
                    crate::ui::picture_colors::PaletteTarget::Document,
                    vec![[200, 20, 20], [20, 20, 200], [250, 250, 250]],
                ),
            )),
            Dialog::ConfirmResetPalette,
            Dialog::NewDocument(crate::new_document::NewDocState::from_settings(
                &Default::default(),
                "n".into(),
            )),
            Dialog::About,
            Dialog::WebNotice,
            Dialog::MacrosDesktopOnly,
            Dialog::StorageRefused(crate::storage_full::Refusal {
                what: crate::storage_full::Kept::Shelf,
                full: true,
            }),
            Dialog::GithubOpen(Default::default()),
            Dialog::GithubSave(Default::default()),
        ]
    }

    fn frame(ctx: &Context, app: &mut App, enter: bool) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        if enter {
            input.events.push(egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut out = ctx.run_ui(input, |ui| show(app, &ui.ctx().clone()));
        out.textures_delta.clear();
    }

    /// One frame of `show` with `events`; where each text was drawn.
    fn frame_texts(
        ctx: &Context,
        app: &mut App,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Pos2)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show(app, &ui.ctx().clone()));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        fn walk(s: &egui::Shape, texts: &mut Vec<(String, egui::Pos2)>) {
            match s {
                egui::Shape::Text(t) => texts.push((
                    t.galley.text().to_string(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        for c in &out.shapes {
            walk(&c.shape, &mut texts);
        }
        texts
    }

    /// #2304: Change Case opens with its chosen option focused, not OK;
    /// the arrows pick the option before or after (going round at the
    /// ends) and Enter applies the one picked.
    #[test]
    fn change_case_opens_on_its_options_and_the_arrows_pick_one() {
        use crate::ops2::CaseMode;
        let ctx = Context::default();
        let mut app = App::headless();
        app.dialog = Dialog::ChangeCase(CaseMode::Sentence);
        let mode = |app: &App| match app.dialog {
            Dialog::ChangeCase(m) => Some(m),
            _ => None,
        };
        let press = |key: egui::Key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        for _ in 0..3 {
            frame_texts(&ctx, &mut app, Vec::new());
        }
        let first = ctx
            .memory(|m| m.focused())
            .expect("an option has the focus");
        frame_texts(&ctx, &mut app, press(egui::Key::ArrowDown));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Lower));
        let second = ctx
            .memory(|m| m.focused())
            .expect("the focus stays on them");
        assert_ne!(first, second, "the focus moved with the choice");
        frame_texts(&ctx, &mut app, press(egui::Key::ArrowRight));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Upper));
        for _ in 0..3 {
            frame_texts(&ctx, &mut app, press(egui::Key::ArrowUp));
            frame_texts(&ctx, &mut app, Vec::new());
        }
        assert_eq!(mode(&app), Some(CaseMode::Toggle), "Up goes round");
        frame_texts(&ctx, &mut app, press(egui::Key::ArrowDown));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Sentence), "Down goes round");
        frame_texts(&ctx, &mut app, press(egui::Key::Enter));
        assert!(mode(&app).is_none(), "Enter applies and closes");
    }

    /// Pressing T, U, L or S in Change Case switches to Title, Upper,
    /// Lower or Sentence case and moves focus to that choice; Enter then
    /// applies it to the selected text.
    #[test]
    fn change_case_letter_keys_pick_the_case_and_enter_applies() {
        use crate::ops2::CaseMode;
        use tracedraw_core::document::ShapeKind;
        let ctx = Context::default();
        let mut app = App::headless();
        tracedraw_text::install();
        app.start_text(tracedraw_core::Point::new(20.0, 100.0), None);
        app.text_insert("hello world");
        let id = app.text_edit.as_ref().expect("editing").shape;
        app.finish_text();
        app.select(vec![id]);
        app.dialog = Dialog::ChangeCase(CaseMode::Sentence);
        let mode = |app: &App| match app.dialog {
            Dialog::ChangeCase(m) => Some(m),
            _ => None,
        };
        let press = |key: egui::Key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        for _ in 0..3 {
            frame_texts(&ctx, &mut app, Vec::new());
        }
        frame_texts(&ctx, &mut app, press(egui::Key::U));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Upper));
        frame_texts(&ctx, &mut app, press(egui::Key::L));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Lower));
        frame_texts(&ctx, &mut app, press(egui::Key::S));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Sentence));
        frame_texts(&ctx, &mut app, press(egui::Key::T));
        frame_texts(&ctx, &mut app, Vec::new());
        assert_eq!(mode(&app), Some(CaseMode::Title));
        frame_texts(&ctx, &mut app, press(egui::Key::Enter));
        assert!(mode(&app).is_none(), "Enter applies and closes");
        let text = match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { spans, .. } => tracedraw_core::spans_text(spans),
            _ => String::new(),
        };
        assert_eq!(text, "Hello World");
    }

    /// Text > Tabs on a paragraph frame just drawn (no text yet, being
    /// edited with the Text tool): Add tab puts a stop on that frame, the
    /// dialog lists it, and a second click adds the next one (#1852).
    #[test]
    fn add_tab_works_on_a_new_empty_paragraph_frame() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.start_text(
            tracedraw_core::Point::new(20.0, 20.0),
            Some(tracedraw_core::Size::new(100.0, 60.0)),
        );
        let id = app.text_edit.as_ref().expect("editing").shape;
        app.dialog = Dialog::TextTabs;
        let tabs = |app: &App| {
            let s = app.doc().find_shape(id).expect("frame").clone();
            app.paragraph_style_of(&s).expect("text").1.tabs
        };
        let click = |ctx: &Context, app: &mut App, t: &str| {
            let mut texts = Vec::new();
            for _ in 0..2 {
                texts = frame_texts(ctx, app, Vec::new());
            }
            let p = texts
                .iter()
                .find(|(s, _)| s == t)
                .map(|(_, p)| *p)
                .unwrap_or_else(|| panic!("{t} not drawn: {texts:?}"));
            let press = |pressed| Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame_texts(ctx, app, vec![Event::PointerMoved(p)]);
            frame_texts(ctx, app, vec![press(true)]);
            frame_texts(ctx, app, vec![press(false)]);
        };
        assert!(tabs(&app).is_empty());
        click(&ctx, &mut app, &tr("dialog.add_tab"));
        assert_eq!(tabs(&app).len(), 1, "{:?}", tabs(&app));
        click(&ctx, &mut app, &tr("dialog.add_tab"));
        assert_eq!(tabs(&app).len(), 2, "{:?}", tabs(&app));
        assert!(tabs(&app)[1].pos > tabs(&app)[0].pos);
        // The rows show each stop with its kind; text typed afterwards
        // keeps the stops.
        let texts = frame_texts(&ctx, &mut app, Vec::new());
        let left = tr("text.tab_left");
        assert_eq!(texts.iter().filter(|(t, _)| *t == left).count(), 2);
        // One undo step per click.
        app.undo();
        assert_eq!(tabs(&app).len(), 1, "{:?}", tabs(&app));
        app.insert_text("Mango\t89,-");
        assert_eq!(tabs(&app).len(), 1, "{:?}", tabs(&app));
    }

    /// Add Column with Random number makes the field and, with Records,
    /// the records, with no data file; the grid shows the numbers drawn,
    /// Configure Columns edits the field and Draw Again draws new ones; a
    /// range too small for No repeats is said in the dialog.
    #[test]
    fn the_merge_dialog_adds_a_random_number_field() {
        use crate::print_merge::FieldKind;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let mut st = PrintMergeState {
            adding: Some(("Ticket".into(), 4)),
            ..Default::default()
        };
        st.adding_random = RandomForm {
            min: 1,
            max: 50,
            digits: 3,
            prefix: "T".into(),
            unique: true,
            records: 20,
        };
        app.dialog = Dialog::PrintMerge(st);
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = frame_texts(&ctx, &mut app, Vec::new());
        }
        let add = texts
            .iter()
            .find(|(t, _)| *t == tr("merge.add"))
            .map(|(_, p)| *p)
            .expect("Add is drawn");
        let press = |pressed| egui::Event::PointerButton {
            pos: add,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame_texts(&ctx, &mut app, vec![egui::Event::PointerMoved(add)]);
        frame_texts(&ctx, &mut app, vec![press(true)]);
        frame_texts(&ctx, &mut app, vec![press(false)]);
        let texts = frame_texts(&ctx, &mut app, Vec::new());
        let Dialog::PrintMerge(st) = &mut app.dialog else {
            panic!("the dialog closed");
        };
        assert_eq!(st.headers, ["Ticket"]);
        assert_eq!(st.rows.len(), 20);
        assert!(matches!(
            st.kinds[0],
            FieldKind::Random {
                min: 1,
                max: 50,
                digits: 3,
                unique: true,
                ..
            }
        ));
        let drawn = crate::print_merge::values(st);
        assert!(drawn
            .iter()
            .all(|r| r[0].starts_with('T') && r[0].len() == 4));
        assert!(
            texts.iter().any(|(t, _)| *t == drawn[0][0]),
            "the grid shows them"
        );
        // Too small a range for No repeats: said in the dialog.
        if let FieldKind::Random { max, .. } = &mut st.kinds[0] {
            *max = 10;
        }
        st.configure = true;
        let why = crate::print_merge::check(st).expect_err("too small");
        let texts = frame_texts(&ctx, &mut app, Vec::new());
        assert!(texts.iter().any(|(t, _)| *t == why), "{why}");
        assert!(texts.iter().any(|(t, _)| *t == tr("merge.random_draw")));
        assert!(texts.iter().any(|(t, _)| *t == tr("merge.random_unique")));
    }

    /// A drag from one cell of the Print Merge grid to another selects the
    /// block between; Delete empties it, Delete (the button) removes its
    /// records and Add puts as many empty ones after it (#501).
    #[test]
    fn the_merge_grid_selects_a_block_of_cells_by_dragging() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.dialog = Dialog::PrintMerge(PrintMergeState {
            headers: vec!["Name".into(), "City".into()],
            rows: vec![
                vec!["a1".into(), "b1".into()],
                vec!["a2".into(), "b2".into()],
                vec!["a3".into(), "b3".into()],
            ],
            ..Default::default()
        });
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = frame_texts(&ctx, &mut app, Vec::new());
        }
        let at = |texts: &[(String, egui::Pos2)], t: &str| {
            texts
                .iter()
                .find(|(s, _)| s == t)
                .map(|(_, p)| *p)
                .unwrap_or_else(|| panic!("{t} not drawn"))
        };
        let (from, to) = (at(&texts, "a1"), at(&texts, "b2"));
        let press = |p, pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame_texts(&ctx, &mut app, vec![Event::PointerMoved(from)]);
        frame_texts(&ctx, &mut app, vec![press(from, true)]);
        for i in 1..=6 {
            let p = from + (to - from) * (i as f32 / 6.0);
            frame_texts(&ctx, &mut app, vec![Event::PointerMoved(p)]);
        }
        frame_texts(&ctx, &mut app, vec![press(to, false)]);
        frame_texts(&ctx, &mut app, Vec::new());
        let st = |app: &App| match &app.dialog {
            Dialog::PrintMerge(st) => st.clone(),
            _ => panic!("the dialog closed"),
        };
        assert_eq!(st(&app).cells, Some(((0, 0), (1, 1))));
        let key = Event::Key {
            key: egui::Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame_texts(&ctx, &mut app, vec![key]);
        assert_eq!(
            st(&app).rows,
            vec![
                vec![String::new(), String::new()],
                vec![String::new(), String::new()],
                vec!["a3".to_string(), "b3".to_string()],
            ]
        );
        // The helpers the buttons run.
        let mut m = st(&app);
        crate::print_merge::insert_records(&mut m, 2, 2);
        assert_eq!(m.rows.len(), 5);
        assert_eq!(m.rows[4], vec!["a3".to_string(), "b3".to_string()]);
        crate::print_merge::delete_records(&mut m, 0..=3);
        assert_eq!(m.rows, vec![vec!["a3".to_string(), "b3".to_string()]]);
        crate::print_merge::delete_records(&mut m, 5..=9);
        assert_eq!(m.rows.len(), 1, "past the end deletes nothing");
    }

    /// Page > Page Spacing > Custom: the value is in the drawing's units
    /// and OK sets the drawing's page spacing in mm, one undo step.
    #[test]
    fn the_page_spacing_dialog_sets_the_drawing_s_spacing() {
        let mut app = App::headless();
        app.units = crate::app::Units::Centimeters;
        app.dialog = Dialog::PageSpacing { value: 1.5 };
        let ctx = crate::theme::ui_context();
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert!(matches!(app.dialog, Dialog::None));
        assert!((app.page_spacing() - 15.0).abs() < 1e-9);
        assert_eq!(app.doc().metadata.page_spacing, Some(15.0));
        app.undo();
        assert_eq!(app.page_spacing(), 30.0);
    }

    /// Object > Outline Offset (#2622): OK draws a curve the typed distance
    /// outside (or inside) each selected object, keeping the object, in
    /// one undo step; the dialog remembers the distance.
    #[test]
    fn outline_offset_draws_a_curve_outside_or_inside() {
        use tracedraw_core::geometry::Shape as _;
        let mut app = App::headless();
        app.units = crate::app::Units::Millimeters;
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        app.select(vec![id]);
        let before = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        let ctx = crate::theme::ui_context();
        for (outside, size) in [(true, 14.0), (false, 6.0)] {
            app.select(vec![id]);
            app.dialog = Dialog::OutlineOffset {
                distance: 2.0,
                outside,
                join: Default::default(),
                steps: 1,
            };
            frame(&ctx, &mut app, false);
            frame(&ctx, &mut app, true);
            assert!(matches!(app.dialog, Dialog::None));
            assert_eq!(
                app.doc()
                    .all_layers()
                    .map(|l| l.shapes.len())
                    .sum::<usize>(),
                before + 1
            );
            let made = app.selection[0];
            assert_ne!(made, id, "the new curve is selected");
            let s = app.doc().find_shape(made).expect("the offset curve");
            let b = (s.transform * s.local_path()).bounding_box();
            assert!(
                (b.width() - size).abs() < 0.05 && (b.height() - size).abs() < 0.05,
                "outside {outside}: {b:?}"
            );
            assert!(app.doc().find_shape(id).is_some(), "the object stays");
            assert_eq!(app.outline_offset_mm, 2.0);
            app.undo();
            assert_eq!(
                app.doc()
                    .all_layers()
                    .map(|l| l.shapes.len())
                    .sum::<usize>(),
                before
            );
        }
    }

    /// View > Pages in Multipage View: OK keeps the range in the drawing
    /// (one undo step) and turns the view on; a range naming no page of
    /// the drawing keeps the dialog open; All pages clears it (#1440).
    #[test]
    fn the_multipage_pages_dialog_keeps_the_range_and_shows_the_view() {
        let mut app = App::headless();
        for _ in 0..4 {
            app.insert_page(true);
        }
        assert_eq!(app.doc().pages.len(), 5);
        let ctx = crate::theme::ui_context();
        app.dialog = Dialog::MultipagePages {
            all: false,
            range: "9-12".into(),
        };
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert!(
            matches!(app.dialog, Dialog::MultipagePages { .. }),
            "no page in the range: the dialog stays"
        );
        app.dialog = Dialog::MultipagePages {
            all: false,
            range: "2-3, 5".into(),
        };
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert!(matches!(app.dialog, Dialog::None));
        assert!(app.multipage);
        assert_eq!(app.doc().metadata.multipage_pages, "2-3, 5");
        assert_eq!(app.multipage_page_indices(), vec![1, 2, 4]);
        assert_eq!(app.multipage_layout().len(), 3);
        app.dialog = Dialog::MultipagePages {
            all: true,
            range: "2-3, 5".into(),
        };
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert_eq!(app.doc().metadata.multipage_pages, "");
        assert_eq!(app.multipage_layout().len(), 5);
        app.undo();
        assert_eq!(app.doc().metadata.multipage_pages, "2-3, 5");
    }

    #[test]
    fn create_new_table_takes_rows_columns_and_size() {
        let mut app = App::headless();
        app.dialog = Dialog::CreateTable {
            rows: 5,
            cols: 2,
            width: 80.0,
            height: 50.0,
        };
        let ctx = crate::theme::ui_context();
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert!(matches!(app.dialog, Dialog::None));
        let table = app
            .selection
            .first()
            .and_then(|id| app.doc().find_shape(*id))
            .and_then(|s| match &s.kind {
                ShapeKind::Table(t) => Some(t.clone()),
                _ => None,
            })
            .expect("a table");
        assert_eq!((table.row_heights.len(), table.col_widths.len()), (5, 2));
        let r = table.rect;
        assert!(
            (r.width() - 80.0).abs() < 1e-6 && (r.height() - 50.0).abs() < 1e-6,
            "{r:?}"
        );
        assert_eq!(app.table_size, (80.0, 50.0));
    }

    /// #1276: the dialog's separator of the user's own cuts the text.
    #[test]
    fn convert_text_to_table_takes_the_chosen_separator() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new(
                    "ABHISHEK, RAKESH, RAMESH",
                    "Arial",
                    24.0,
                )],
                origin: tracedraw_core::geometry::Point::new(20.0, 100.0),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("a text");
        app.select(vec![id]);
        app.dialog = Dialog::TextToTable(crate::table::TextToTable {
            separator: crate::table::TextSeparator::Custom,
            custom: ",".into(),
        });
        let ctx = crate::theme::ui_context();
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, true);
        assert!(matches!(app.dialog, Dialog::None));
        let (_, t) = app.selected_table().expect("a table");
        assert_eq!((t.rows(), t.cols()), (1, 3));
        let text = |c: u32| {
            t.cells
                .iter()
                .find(|cell| cell.row == 0 && cell.col == c)
                .map(|cell| {
                    cell.text
                        .iter()
                        .map(|s| s.text.as_str())
                        .collect::<String>()
                })
                .unwrap_or_default()
        };
        assert_eq!(
            (text(0), text(1), text(2)),
            ("ABHISHEK".into(), "RAKESH".into(), "RAMESH".into())
        );
    }

    #[test]
    fn an_open_dialog_takes_the_clicks_outside_it() {
        let mut app = App::headless();
        app.dialog = Dialog::CreateTable {
            rows: 3,
            cols: 4,
            width: 75.0,
            height: 100.0,
        };
        let ctx = crate::theme::ui_context();
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, false);
        let blocker = egui::LayerId::new(egui::Order::Middle, egui::Id::new("modal_blocker"));
        assert_eq!(ctx.layer_id_at(egui::pos2(5.0, 5.0)), Some(blocker));
        assert_eq!(ctx.layer_id_at(egui::pos2(1390.0, 890.0)), Some(blocker));
        // The dialog itself is above it.
        let centre = ctx.layer_id_at(egui::pos2(700.0, 450.0)).expect("a layer");
        assert_eq!(centre.order, egui::Order::Foreground);
        app.dialog = Dialog::None;
        frame(&ctx, &mut app, false);
        frame(&ctx, &mut app, false);
        assert_ne!(ctx.layer_id_at(egui::pos2(5.0, 5.0)), Some(blocker));
    }

    /// The Export dialog's PDF Settings button (#2197) opens the PDF
    /// Settings dialog, with its picture, marks and password choices, for
    /// the file the Export dialog chose and with its PDF choices.
    #[test]
    fn export_pdf_settings_opens_for_the_same_file() {
        let mut app = App::headless();
        let st = ExportState {
            format: 1,
            target: Some(std::path::PathBuf::from("out/card.pdf")),
            text_as_curves: true,
            pdf_standard: 3,
            bleed_mm: 3.0,
            ..ExportState::default()
        };
        open_pdf_settings(&mut app, &st);
        let Dialog::PublishPdf(p) = &app.dialog else {
            panic!("{:?}", app.dialog);
        };
        assert_eq!(p.file, std::path::PathBuf::from("out/card.pdf"));
        assert!(p.prefs.text_as_curves);
        assert_eq!(p.prefs.standard, 3);
        assert_eq!(p.bleed_mm, 3.0);
    }

    /// SVG's Text choice reaches the writer and the presets (#2289).
    #[test]
    fn svg_text_choice_goes_to_the_writer_and_presets() {
        use tracedraw_io::svg::SvgText;
        let mut st = ExportState::default();
        assert_eq!(st.svg_options().text, SvgText::Curves);
        st.svg_text = 2;
        assert_eq!(st.svg_options().text, SvgText::TextWithFonts);
        let p = crate::prefs::ExportPreset::from_state("svg", &st);
        let mut back = ExportState::default();
        p.apply(&mut back);
        assert_eq!(back.svg_text, 2);
    }

    /// The file chosen in the Save dialog picks the export format by its
    /// extension, in any case and with the other spellings ("jpeg",
    /// "TIFF"); a name without an export format's extension gets the
    /// format's; and a format chosen in the options afterwards changes
    /// the extension, one the format takes staying as typed.
    #[test]
    fn the_exported_file_follows_the_format() {
        use std::path::{Path, PathBuf};
        let at = |ext: &str| EXPORT_FORMATS.iter().position(|f| f.1 == ext).expect(ext);
        assert_eq!(export_format_of(Path::new("a/photo.JPEG")), Some(at("jpg")));
        assert_eq!(export_format_of(Path::new("scan.TIFF")), Some(at("tif")));
        assert_eq!(export_format_of(Path::new("page.htm")), Some(at("html")));
        assert_eq!(export_format_of(Path::new("logo.svg")), Some(at("svg")));
        assert_eq!(export_format_of(Path::new("Poster.v2")), None);
        assert_eq!(export_format_of(Path::new("Poster")), None);
        assert_eq!(export_extensions("jpg"), ["jpg", "jpeg"]);
        assert_eq!(export_extensions("svg"), ["svg"]);
        let mut app = App::headless();
        let mut st = ExportState {
            format: at("svg"),
            remember: true,
            ..ExportState::default()
        };
        // The extension typed picks the format.
        let p = export_chosen_file(&mut app, &mut st, PathBuf::from("/x/photo.jpeg"));
        assert_eq!((p, st.format), (PathBuf::from("/x/photo.jpeg"), at("jpg")));
        assert_eq!(app.settings.last_export_dir, Some(PathBuf::from("/x")));
        // None, or one of no export format: the format's is added.
        let p = export_chosen_file(&mut app, &mut st, PathBuf::from("/x/Poster"));
        assert_eq!(p, PathBuf::from("/x/Poster.jpg"));
        let p = export_chosen_file(&mut app, &mut st, PathBuf::from("/x/Poster.v2"));
        assert_eq!(p, PathBuf::from("/x/Poster.v2.jpg"));
        assert_eq!(st.format, at("jpg"));
        // The options' format decides the extension.
        st.target = Some(PathBuf::from("/x/photo.jpeg"));
        sync_export_target(&app, &mut st);
        assert_eq!(st.target, Some(PathBuf::from("/x/photo.jpeg")), "kept");
        st.format = at("png");
        sync_export_target(&app, &mut st);
        assert_eq!(st.target, Some(PathBuf::from("/x/photo.png")));
        st.format = at("tif");
        sync_export_target(&app, &mut st);
        assert_eq!(st.target, Some(PathBuf::from("/x/photo.tif")));
        assert!(export_dialog_title(&st).contains("photo.tif"));
        // An installed script filter: its own extension.
        app.settings
            .script_filters
            .push(crate::scripting::ScriptFilter {
                name: "Plotter".into(),
                extensions: vec!["hpgl".into()],
                import: false,
                export: true,
                source: String::new(),
            });
        st.script = Some("Plotter".into());
        sync_export_target(&app, &mut st);
        assert_eq!(st.target, Some(PathBuf::from("/x/photo.hpgl")));
        // No file chosen yet (the browser, Android, the presets): the
        // dialog keeps its plain title.
        let plain = ExportState::default();
        assert_eq!(export_dialog_title(&plain), tr("dialog.export"));
        assert_eq!(
            export_dialog_title(&ExportState::web()),
            tr("menu.file.export_for_web")
        );
    }

    #[test]
    fn the_export_list_puts_the_common_formats_first() {
        let order = export_format_order();
        let ext = |i: Option<usize>| i.map(|i| EXPORT_FORMATS[i].1);
        let head: Vec<_> = order.iter().take(5).map(|i| ext(*i)).collect();
        assert_eq!(
            head,
            vec![Some("jpg"), Some("pdf"), Some("ai"), Some("png"), None]
        );
        let rest: Vec<&str> = order[5..].iter().filter_map(|i| ext(*i)).collect();
        let mut sorted = rest.clone();
        sorted.sort();
        assert_eq!(rest, sorted);
        assert_eq!(rest.len(), EXPORT_FORMATS.len());
        let jpg = export_format_label(3);
        assert!(
            jpg.starts_with("JPG - ") && jpg.ends_with("(*.jpg;*.jpeg)"),
            "{jpg}"
        );
        assert!(export_keeps_properties("pdf") && !export_keeps_properties("png"));
    }

    /// Every dialog can be drawn with a rectangle, text and a bitmap in the
    /// document, and Enter (OK) applies it without a panic.
    #[test]
    fn every_dialog_draws_and_accepts_enter() {
        let mut app = App::headless();
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.start_text(tracedraw_core::geometry::Point::new(20.0, 80.0), None);
        app.text_insert("Dialog test");
        app.finish_text();
        app.select(vec![r]);
        app.convert_to_bitmap(100.0, true);
        app.select_all();
        let ctx = crate::theme::ui_context();
        for dialog in all_dialogs(&app) {
            let name = format!("{dialog:?}");
            app.dialog = dialog;
            frame(&ctx, &mut app, false);
            frame(&ctx, &mut app, false);
            frame(&ctx, &mut app, true);
            frame(&ctx, &mut app, false);
            assert!(!app.doc().pages.is_empty(), "{name}: the document survived");
            app.dialog = Dialog::None;
            app.select_all();
        }
    }

    /// The Updates dialog draws in every state of a check and of an
    /// install in place.
    #[test]
    fn the_updates_dialog_draws_every_state() {
        use crate::updates::{InstallState, Package, Release, UpdateState};
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let release = Release {
            version: "9.0.0".into(),
            page: "https://example.org/r".into(),
            download: None,
            installer: Some(Package {
                url: "https://example.org/a.AppImage".into(),
                sha256: "0".repeat(64),
                size: 3 << 20,
            }),
        };
        let checks = [
            UpdateState::Idle,
            UpdateState::Checking,
            UpdateState::Latest,
            UpdateState::Available(release),
            UpdateState::Failed("offline".into()),
        ];
        let installs = [
            InstallState::Idle,
            InstallState::Downloading {
                done: 1 << 20,
                total: 3 << 20,
            },
            InstallState::Installed("9.0.0".into()),
            InstallState::Ready("9.0.0".into()),
            InstallState::Failed("digest".into()),
        ];
        for check in &checks {
            for install in &installs {
                *app.updates.state.lock().expect("lock") = check.clone();
                *app.installer.state.lock().expect("lock") = install.clone();
                app.dialog = Dialog::Updates;
                frame(&ctx, &mut app, false);
                frame(&ctx, &mut app, false);
                assert!(
                    matches!(app.dialog, Dialog::Updates),
                    "{check:?} {install:?}: still open"
                );
            }
        }
    }

    /// One frame of `show` with `events`, as the accessibility tree sees
    /// it: each widget's role, label, whether it is enabled and its id.
    fn frame_widgets(
        ctx: &Context,
        app: &mut App,
        events: Vec<egui::Event>,
    ) -> Vec<(egui::accesskit::Role, String, bool, egui::accesskit::NodeId)> {
        ctx.enable_accesskit();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show(app, &ui.ctx().clone()));
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .map(|u| {
                u.nodes
                    .iter()
                    .map(|(id, n)| {
                        (
                            n.role(),
                            n.label().unwrap_or_default().to_string(),
                            !n.is_disabled(),
                            *id,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn click(id: egui::accesskit::NodeId) -> egui::Event {
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_node: id,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        })
    }

    /// Help > Benchmark: Options opens the Options window at the page with
    /// hardware acceleration, instead of the Benchmark window putting
    /// itself back over it (#3351).
    #[test]
    fn benchmark_options_opens_the_options_window() {
        use egui::accesskit::Role;
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        app.dialog = Dialog::Benchmark;
        frame_widgets(&ctx, &mut app, Vec::new());
        let w = frame_widgets(&ctx, &mut app, Vec::new());
        let options = tr("menu.tools.options");
        let (_, _, enabled, id) = w
            .iter()
            .find(|(r, l, _, _)| *r == Role::Button && *l == options)
            .cloned()
            .expect("an Options button");
        assert!(enabled);
        frame_widgets(&ctx, &mut app, vec![click(id)]);
        assert!(matches!(app.dialog, Dialog::Options), "{:?}", app.dialog);
        assert_eq!(app.options_page, OptionsPage::General);
    }

    /// The update progress dialog: a progress bar and Cancel while the
    /// file downloads, Cancel greyed while it is checked, Restart Now and
    /// Later when the update is ready, Try Again and the website after a
    /// failure. Cancel stops the download and the box offers Install
    /// again.
    #[test]
    fn the_update_dialog_shows_the_progress_and_the_buttons_of_each_step() {
        use crate::updates::{InstallState, Package, Release, UpdateState};
        use egui::accesskit::{NodeId, Role};
        type Widgets = [(Role, String, bool, NodeId)];
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        let release = Release {
            version: "9.0.0".into(),
            page: "https://example.org/r".into(),
            download: None,
            installer: Some(Package {
                url: "https://example.org/a.AppImage".into(),
                sha256: "0".repeat(64),
                size: 3 << 20,
            }),
        };
        *app.updates.state.lock().expect("lock") = UpdateState::Available(release);
        app.dialog = Dialog::Updates;
        let shown = |app: &mut App, install: InstallState| {
            *app.installer.state.lock().expect("lock") = install;
            frame_widgets(&ctx, app, Vec::new());
            frame_widgets(&ctx, app, Vec::new())
        };
        let button = |w: &Widgets, label: &str| {
            w.iter()
                .find(|(r, l, _, _)| *r == Role::Button && l == label)
                .map(|(_, _, enabled, id)| (*enabled, *id))
        };
        let bar = |w: &Widgets| w.iter().any(|(r, _, _, _)| *r == Role::ProgressIndicator);
        let downloading = InstallState::Downloading {
            done: 1 << 20,
            total: 3 << 20,
        };
        let w = shown(&mut app, downloading.clone());
        assert!(bar(&w), "a progress bar: {w:?}");
        assert_eq!(button(&w, "Cancel").map(|b| b.0), Some(true), "{w:?}");
        assert!(button(&w, "Restart Now").is_none());
        let w = shown(&mut app, InstallState::Checking);
        assert_eq!(button(&w, "Cancel").map(|b| b.0), Some(false), "greyed");
        assert!(!bar(&w), "a moving bar, not a share");
        let w = shown(&mut app, InstallState::Installing);
        assert_eq!(button(&w, "Cancel").map(|b| b.0), Some(false), "greyed");
        let w = shown(&mut app, InstallState::Installed("9.0.0".into()));
        assert!(button(&w, "Restart Now").is_some_and(|b| b.0), "{w:?}");
        assert!(button(&w, "Later").is_some_and(|b| b.0));
        assert!(button(&w, "Cancel").is_none() && !bar(&w));
        let w = shown(&mut app, InstallState::Ready("9.0.0".into()));
        assert!(button(&w, "Restart Now").is_some() && button(&w, "Later").is_some());
        let w = shown(
            &mut app,
            InstallState::Failed("the download answered 404".into()),
        );
        assert!(button(&w, "Try Again").is_some(), "{w:?}");
        assert!(button(&w, "Download from the website").is_some());
        // Later closes the box.
        let w = shown(&mut app, InstallState::Installed("9.0.0".into()));
        let (_, later) = button(&w, "Later").expect("Later");
        frame_widgets(&ctx, &mut app, vec![click(later)]);
        assert!(matches!(app.dialog, Dialog::None), "Later closed it");
        // Cancel: the download stops, the box stays and offers Install.
        app.dialog = Dialog::Updates;
        let w = shown(&mut app, downloading);
        let (_, cancel) = button(&w, "Cancel").expect("Cancel");
        frame_widgets(&ctx, &mut app, vec![click(cancel)]);
        assert_eq!(app.installer.get(), InstallState::Idle);
        assert!(matches!(app.dialog, Dialog::Updates), "still open");
        let w = frame_widgets(&ctx, &mut app, Vec::new());
        assert!(!bar(&w));
        assert!(button(&w, "Install").is_some() || button(&w, "Download").is_some());
    }
}

/// The size of the area the selection prints on (#1001), worked out once
/// for a drawing, its revision and the selection (the Print dialog's
/// sketch asks every frame, and text has to be laid out for it).
fn selection_print_size(app: &App) -> Option<Size> {
    type Key = (u64, u64, Vec<tracedraw_core::ShapeId>);
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(Key, Option<Size>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let key: Key = (
        app.engine.instance(),
        app.engine.revision(),
        app.selection.clone(),
    );
    CACHE.with(|c| {
        if let Some((k, size)) = c.borrow().as_ref() {
            if *k == key {
                return *size;
            }
        }
        let selected = app.selected_rc();
        let size = crate::export::print_area(selected.iter()).map(|r| r.size());
        *c.borrow_mut() = Some((key, size));
        size
    })
}

/// A button showing a page upright (`tall`) or on its side, drawn as a
/// rectangle: no bundled font has the rectangle characters (#1780).
fn page_button(ui: &mut Ui, tall: bool, selected: bool) -> egui::Response {
    let resp = ui.add(
        egui::Button::new("")
            .min_size(egui::vec2(24.0, 20.0))
            .selected(selected),
    );
    let size = if tall {
        egui::vec2(8.0, 12.0)
    } else {
        egui::vec2(12.0, 8.0)
    };
    ui.painter().rect_stroke(
        egui::Rect::from_center_size(resp.rect.center(), size),
        1.0,
        egui::Stroke::new(1.2, ui.style().interact(&resp).fg_stroke.color),
        egui::StrokeKind::Inside,
    );
    resp
}

#[cfg(test)]
mod booklet_fields_tests {
    use super::*;

    /// The Layout fields of a booklet: clicking the Perfect bound picture
    /// chooses it and shows Sheets per signature instead of Creep; the
    /// summary under the sketch counts the pages, the blanks added and the
    /// sheets (#788, #947).
    #[test]
    fn the_binding_pictures_choose_and_the_summary_counts() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for _ in 0..5 {
            app.add_page();
        }
        assert_eq!(app.doc().pages.len(), 6);
        let mut st = PrintState {
            layout_kind: 2,
            all_pages: true,
            ..Default::default()
        };
        let run = |st: &mut PrintState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(420.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| print_layout_fields(&app, ui, st));
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_string(), t.visual_bounding_rect()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        run(&mut st, Vec::new());
        let texts = run(&mut st, Vec::new());
        let has = |texts: &[(String, egui::Rect)], t: &str| texts.iter().any(|(x, _)| x == t);
        assert!(has(&texts, &tr("print.creep")), "saddle stitch: creep");
        assert!(!has(&texts, &tr("print.signature_sheets")));
        // The fold arrows beside the signature settings (#5232).
        assert!(has(&texts, &tr("print.fold_arrows")), "fold arrows");
        let summary = booklet_summary(6, &st.booklet());
        assert!(has(&texts, &summary), "{summary}");
        assert!(summary.contains('6') && summary.contains('2'), "{summary}");
        let at = texts
            .iter()
            .find(|(t, _)| *t == tr("print.perfect_bound"))
            .map(|(_, r)| r.center())
            .expect("Perfect bound shown");
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut st, vec![egui::Event::PointerMoved(at)]);
        run(&mut st, vec![button(true)]);
        run(&mut st, vec![button(false)]);
        assert_eq!(st.booklet_binding, 1);
        let texts = run(&mut st, Vec::new());
        assert!(has(&texts, &tr("print.signature_sheets")));
        assert!(!has(&texts, &tr("print.creep")));
        let summary = booklet_summary(6, &st.booklet());
        assert!(has(&texts, &summary), "{summary}");
        // The layout the print uses has the binding.
        let o = crate::export::print_layout(&app, &st, app.doc());
        assert_eq!(o.booklet.binding, crate::imposition::Binding::PerfectBound);
        assert_eq!(o.layout, crate::imposition::Layout::Booklet);
        // Pages per side (#3380): 4 a side folds a sheet into a signature
        // of 8 pages, so 6 pages take one sheet; sheets per signature do
        // not apply, creep does (#4280).
        assert!(has(&texts, &tr("print.booklet_up")));
        assert!(has(&texts, &tr("print.booklet_up_2")));
        st.booklet_up = 1;
        let texts = run(&mut st, Vec::new());
        assert!(has(&texts, &tr("print.booklet_up_4")));
        assert!(!has(&texts, &tr("print.signature_sheets")));
        assert!(has(&texts, &tr("print.creep")));
        let o = crate::export::print_layout(&app, &st, app.doc());
        assert_eq!(o.booklet.up, 4);
        // 16 a side (#4279).
        st.booklet_up = 3;
        let texts = run(&mut st, Vec::new());
        assert!(has(&texts, &tr("print.booklet_up_16")));
        let o = crate::export::print_layout(&app, &st, app.doc());
        assert_eq!(o.booklet.up, 16);
        assert_eq!(crate::imposition::booklet_info(6, &o.booklet).sheets, 1);
        // 32 and 64 a side (#4877).
        for (i, up, key) in [(4, 32, "print.booklet_up_32"), (5, 64, "print.booklet_up_64")] {
            st.booklet_up = i;
            let texts = run(&mut st, Vec::new());
            assert!(has(&texts, &tr(key)), "{key}");
            let o = crate::export::print_layout(&app, &st, app.doc());
            assert_eq!(o.booklet.up, up);
        }
    }

    /// #5746: tiled, the sketch counts the tiles that print, as many as
    /// the print makes (it said "Sheets: 1" whatever the tiles), and
    /// draws them with their names.
    #[test]
    fn the_sketch_counts_the_tiles_of_a_poster() {
        let ctx = crate::theme::ui_context();
        let app = App::headless();
        let mut st = PrintState::default();
        st.tile = true;
        st.fit_to_page = false;
        st.scale = 300.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 1400.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| print_layout_fields(&app, ui, &mut st));
        out.textures_delta.clear();
        let shown: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        let printed = crate::export::print_sheets(&app, &st).pages.len();
        assert!(printed > 1, "{printed}");
        assert!(
            shown.contains(&trf("print.sheets", &[("n", &printed.to_string())])),
            "{printed}: {shown:?}"
        );
        assert!(shown.iter().any(|t| t == "A1") && shown.iter().any(|t| t == "B2"), "{shown:?}");
    }

    /// The summary under the sketch counts the pages that print, not the
    /// whole drawing: a booklet of pages 1 to 3 of six reports three
    /// pages, one blank and one sheet, as the print makes; the sketch's
    /// sheet count is the print's for a page list, odd pages only, the
    /// current page and the selection (#788).
    #[test]
    fn the_summary_counts_the_pages_of_the_range() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for _ in 0..5 {
            app.add_page();
        }
        assert_eq!(app.doc().pages.len(), 6);
        let mut st = PrintState {
            layout_kind: 2,
            all_pages: true,
            range: 2,
            pages: "1-3".into(),
            ..Default::default()
        };
        let texts = |st: &mut PrintState| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(420.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| print_layout_fields(&app, ui, st));
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let shown = texts(&mut st);
        let of_range = booklet_summary(3, &st.booklet());
        let of_drawing = booklet_summary(6, &st.booklet());
        assert_ne!(of_range, of_drawing);
        assert!(shown.contains(&of_range), "{shown:?}");
        assert!(!shown.contains(&of_drawing), "{shown:?}");
        let info = crate::imposition::booklet_info(3, &st.booklet());
        assert_eq!((info.pages, info.blanks, info.sheets), (3, 1, 1));
        // The sketch's sheet count is the print's.
        let printed = crate::export::print_sheets(&app, &st).pages.len();
        assert_eq!(printed, 2, "two sides of one sheet");
        assert!(shown.contains(&trf("print.sheets", &[("n", &printed.to_string())])));
        // The sketch and the print share their page set whatever the
        // range: odd pages of the drawing, the current page, a list of
        // even pages, the selection.
        let id = app
            .new_shape(tracedraw_core::document::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.selection = vec![id];
        for (range, pages, parity, expect) in [
            (0, "", 1, 3),
            (1, "", 0, 1),
            (2, "2, 5, 6", 2, 2),
            (3, "", 0, 1),
        ] {
            st.range = range;
            st.pages = pages.into();
            st.parity = parity;
            let sizes = printed_page_sizes(&app, &st);
            assert_eq!(
                sizes.len(),
                expect,
                "range {range} {pages:?} parity {parity}"
            );
            let plan =
                crate::imposition::plan(&sizes, &crate::export::print_layout(&app, &st, app.doc()));
            let printed = crate::export::print_sheets(&app, &st);
            assert_eq!(plan.len(), printed.pages.len(), "range {range}");
            assert_eq!(
                plan.first().map(|s| s.size),
                printed.pages.first().map(|p| p.size),
                "range {range}"
            );
        }
        // The selection prints as a page the size of the area it covers
        // (the outline included), not the page's.
        let area = crate::export::print_area(app.selected_rc().iter())
            .map(|r| r.size())
            .expect("the selection prints");
        assert_eq!(printed_page_sizes(&app, &st), vec![area]);
        assert!(area.width < app.page_size().width);
    }
}

#[cfg(test)]
mod desktop_message_tests {
    use super::*;

    /// OK and the downloads everywhere; the Microsoft Store button only
    /// on Windows, last, named in every language.
    #[test]
    fn the_store_button_is_offered_on_windows_only() {
        let kinds = |w| {
            desktop_choices(w)
                .into_iter()
                .map(|(_, c)| c)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(false),
            [DesktopChoice::Close, DesktopChoice::Downloads]
        );
        assert_eq!(
            kinds(true),
            [
                DesktopChoice::Close,
                DesktopChoice::Downloads,
                DesktopChoice::Store
            ]
        );
        for (code, _) in crate::i18n::LANGUAGES {
            crate::i18n::with_thread_language(code, || {
                let choices = desktop_choices(true);
                let store = &choices[2].0;
                assert!(store.contains("Microsoft Store"), "{code}: {store}");
                assert_ne!(store, &choices[1].0, "{code}");
            });
        }
    }

    /// On Windows the message ends with a paragraph saying the Store
    /// version may trail the latest download; elsewhere it is unchanged.
    #[test]
    fn the_store_note_is_added_on_windows_only() {
        for (code, _) in crate::i18n::LANGUAGES {
            crate::i18n::with_thread_language(code, || {
                let text = tr("web.notice_text");
                assert_eq!(desktop_message_text(&text, false), text, "{code}");
                let with = desktop_message_text(&text, true);
                let note = tr("web.notice_store_note");
                assert!(note.contains("Microsoft Store"), "{code}: {note}");
                assert!(!note.contains("**"), "{code}: {note}");
                assert_eq!(with, format!("{text}\n\n{note}"), "{code}");
            });
        }
    }

    /// The close button of the message only closes it: it answers OK,
    /// never a button that opens a page.
    #[test]
    fn closing_the_message_answers_ok() {
        let ctx = crate::theme::ui_context();
        let labels = ["OK", "Downloads", "Store"];
        let mut picked = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::ui::chrome::request_close(ui.ctx());
            picked = crate::ui::chrome::message_box_closing_with(
                ui.ctx(),
                crate::ui::chrome::MessageIcon::Info,
                "text",
                &labels,
                0,
            );
        });
        out.textures_delta.clear();
        assert_eq!(picked, Some(0));
    }
}

#[cfg(test)]
mod layout_preset_tests {
    use super::*;

    fn run(
        ctx: &egui::Context,
        app: &App,
        st: &mut PrintState,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(480.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| print_layout_fields(app, ui, st));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_string(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    }

    fn click(ctx: &egui::Context, app: &App, st: &mut PrintState, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(ctx, app, st, vec![egui::Event::PointerMoved(at)]);
        run(ctx, app, st, vec![button(true)]);
        run(ctx, app, st, vec![button(false)]);
    }

    fn at(texts: &[(String, egui::Rect)], label: &str) -> egui::Pos2 {
        texts
            .iter()
            .find(|(t, _)| t == label)
            .map(|(_, r)| r.center())
            .unwrap_or_else(|| panic!("{label} shown"))
    }

    /// #2162: with the gaps linked, the one typed sets the other, and
    /// the link is remembered for the next print.
    #[test]
    fn linked_gaps_follow_each_other() {
        let mut st = PrintState {
            layout_kind: 1,
            gutter: 4.0,
            gutter_y: 7.0,
            gaps_linked: true,
            ..Default::default()
        };
        link_gaps(&mut st, true, false);
        assert_eq!((st.gutter, st.gutter_y), (4.0, 4.0));
        st.gutter_y = 9.0;
        link_gaps(&mut st, false, true);
        assert_eq!((st.gutter, st.gutter_y), (9.0, 9.0));
        let mut prefs = crate::prefs::PrintPrefs::default();
        prefs.remember(&st);
        assert!(prefs.gaps_linked);
        assert!(prefs.state().gaps_linked);
    }

    /// #1796, #1795, #1658: the layout fields of several pages per sheet
    /// show the page order and the two gaps; "+" names a preset and OK
    /// keeps it in the preferences, chosen; changing a setting leaves it
    /// unchosen, choosing it again puts its settings back; "-" asks
    /// before deleting it.
    #[test]
    fn a_layout_is_kept_as_a_preset_and_chosen_again() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let mut st = PrintState {
            layout_kind: 1,
            gutter: 4.0,
            gutter_y: 7.0,
            page_order: 1,
            ..Default::default()
        };
        run(&ctx, &app, &mut st, Vec::new());
        let texts = run(&ctx, &app, &mut st, Vec::new());
        for key in [
            "print.page_order",
            "print.order_down",
            "print.gap_across",
            "print.gap_down",
            "print.layout_preset",
            "print.layout_save_file",
            "print.layout_open_file",
        ] {
            at(&texts, &tr(key));
        }
        let o = crate::export::print_layout(&app, &st, app.doc());
        assert_eq!(o.gutter, 4.0);
        assert_eq!(o.gutter_y, Some(7.0));
        assert_eq!(o.order, crate::imposition::PageOrder::Down);
        // "+" opens the name field; OK keeps the preset.
        click(&ctx, &app, &mut st, at(&texts, "+"));
        assert!(st.layout_preset_typed.is_some());
        st.layout_preset_typed = Some("Cards".into());
        let texts = run(&ctx, &app, &mut st, Vec::new());
        click(&ctx, &app, &mut st, at(&texts, &tr("dialog.ok")));
        assert_eq!(
            st.layout_preset_request,
            Some(LayoutPresetRequest::Save("Cards".into()))
        );
        take_saved_sheet(&mut app, &mut st);
        assert_eq!(app.settings.printing.layout_presets.len(), 1);
        assert_eq!(st.layout_preset, "Cards");
        let texts = run(&ctx, &app, &mut st, Vec::new());
        at(&texts, "Cards");
        // Changed, the preset is no longer the chosen one; chosen again
        // it puts its settings back.
        st.gutter_y = 12.0;
        run(&ctx, &app, &mut st, Vec::new());
        assert!(st.layout_preset.is_empty());
        app.settings.printing.layout_presets[0]
            .clone()
            .apply(&mut st);
        assert_eq!((st.gutter, st.gutter_y, st.page_order), (4.0, 7.0, 1));
        assert_eq!(st.layout_preset, "Cards");
        // "-" asks first; Yes deletes.
        let texts = run(&ctx, &app, &mut st, Vec::new());
        click(&ctx, &app, &mut st, at(&texts, "\u{2212}"));
        assert_eq!(st.layout_preset_delete.as_deref(), Some("Cards"));
        assert!(st.layout_preset_request.is_none(), "not before the answer");
        let texts = run(&ctx, &app, &mut st, Vec::new());
        click(&ctx, &app, &mut st, at(&texts, &tr("dialog.yes")));
        take_saved_sheet(&mut app, &mut st);
        assert!(app.settings.printing.layout_presets.is_empty());
        assert!(st.layout_preset.is_empty());
    }

    /// A layout file read in goes into the open Print Preview and is kept
    /// as a preset.
    #[test]
    fn a_layout_file_loads_into_print_preview() {
        let mut app = App::headless();
        app.print_preview(None);
        let st = PrintState {
            layout_kind: 3,
            cols: 4,
            rows: 6,
            gutter: 2.0,
            gutter_y: 3.0,
            ..Default::default()
        };
        let text = crate::prefs::LayoutPreset::from_state("Labels", &st).to_file();
        let p = crate::prefs::LayoutPreset::from_file(&text).expect("a layout");
        load_layout(&mut app, &p);
        let pv = app.print_preview.as_ref().expect("the preview");
        assert_eq!(
            (pv.st.layout_kind, pv.st.cols, pv.st.rows, pv.st.gutter_y),
            (3, 4, 6, 3.0)
        );
        assert_eq!(pv.st.layout_preset, "Labels");
        assert_eq!(app.settings.printing.layout_presets.len(), 1);
    }
}

/// The Edit Text box (#2366): the characters drawn with their own
/// weight, slant, size, colour, underline and strike line, and a row
/// that sets those for the selected characters (all of them when none
/// are selected).
fn edit_text_box(
    app: &mut App,
    ui: &mut Ui,
    text: &mut String,
    spans: &mut Vec<tracedraw_core::TextSpan>,
    ink: Option<tracedraw_core::Color>,
    align: &mut tracedraw_core::TextAlign,
) -> EditTextAsk {
    let mut asked = EditTextAsk::Nothing;
    use tracedraw_core::{spans_apply, spans_char_count, LineStyle};
    let id = egui::Id::new("edit_text_dialog_box");
    crate::ops2::retext_keeping_styles(spans, text);
    let total = spans_char_count(spans);
    let live = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|s| s.cursor.char_range())
        .map(|r| {
            let (a, b) = (r.primary.index.0, r.secondary.index.0);
            (a.min(b).min(total), a.max(b).min(total))
        })
        .filter(|(a, b)| a < b);
    let focused = ui.memory(|m| m.has_focus(id));
    let (from, to) = edit_text_range(ui.ctx(), id, live, focused, total);
    if let Some(first) = span_at(spans, from).cloned() {
        ui.horizontal_wrapped(|ui| {
            let b = egui::RichText::new("B").font(crate::theme::bold(15.0));
            if ui
                .selectable_label(first.bold, b)
                .on_hover_text(tr("toolbar.bold"))
                .clicked()
            {
                let on = !first.bold;
                spans_apply(spans, from, to, |s| s.bold = on);
            }
            let i = egui::RichText::new("I").size(15.0).italics();
            if ui
                .selectable_label(first.italic, i)
                .on_hover_text(tr("toolbar.italic"))
                .clicked()
            {
                let on = !first.italic;
                spans_apply(spans, from, to, |s| s.italic = on);
            }
            let under = first.underline != LineStyle::None;
            let u = egui::RichText::new("U").size(15.0).underline();
            if ui
                .selectable_label(under, u)
                .on_hover_text(tr("toolbar.underline"))
                .clicked()
            {
                let line = if under {
                    LineStyle::None
                } else {
                    LineStyle::SingleThin
                };
                spans_apply(spans, from, to, |s| s.underline = line);
            }
            let strike = first.strikethrough != LineStyle::None;
            let st = egui::RichText::new("S").size(15.0).strikethrough();
            if ui
                .selectable_label(strike, st)
                .on_hover_text(tr("toolbar.strikethrough"))
                .clicked()
            {
                let line = if strike {
                    LineStyle::None
                } else {
                    LineStyle::SingleThin
                };
                spans_apply(spans, from, to, |s| s.strikethrough = line);
            }
            ui.separator();
            let mut size = first.size_pt;
            if ui
                .add(
                    egui::DragValue::new(&mut size)
                        .range(0.5..=3000.0)
                        .speed(0.1)
                        .max_decimals(2)
                        .suffix(" pt"),
                )
                .on_hover_text(tr("toolbar.font_size"))
                .changed()
            {
                spans_apply(spans, from, to, |s| s.size_pt = size);
            }
            // The colour as it is defined (a CMYK or spot colour stays
            // one), in the program's own picker.
            let mut color = span_ink(&first, ink);
            if crate::ui::color_picker::color_button(ui, &mut color) {
                spans_apply(spans, from, to, |s| {
                    s.fill = Some(tracedraw_core::Fill::Solid(color))
                });
            }
            ui.separator();
            // The font of the selected characters, changed from the list.
            let (pick, _) = crate::ui::font_list::font_list_live(
                app,
                ui,
                "edit_text_font",
                &first.font_family,
                180.0,
            );
            if let Some(pick) = pick {
                spans_apply(spans, from, to, |s| {
                    s.font_family = pick.family.clone();
                    if let Some((bold, italic)) = pick.style {
                        s.bold = bold;
                        s.italic = italic;
                    }
                });
            }
            // The character outline beside the other character settings,
            // as the property bar of the text being edited has it.
            ui.separator();
            let outline = first.outline.clone().filter(|o| o.width > 0.0);
            let mut pt = outline.as_ref().map_or(0.0, |o| o.width * 72.0 / 25.4);
            if ui
                .add(
                    egui::DragValue::new(&mut pt)
                        .range(0.0..=40.0)
                        .speed(0.05)
                        .max_decimals(2)
                        .suffix(" pt"),
                )
                .on_hover_text(tr("docker.text_outline_width_desc"))
                .changed()
            {
                let mm = pt * 25.4 / 72.0;
                spans_apply(spans, from, to, |s| {
                    let mut st = s
                        .outline
                        .clone()
                        .filter(|o| o.width > 0.0)
                        .unwrap_or_else(|| tracedraw_core::Stroke::new(app.current_colors.1, 0.2));
                    st.width = mm;
                    s.outline = Some(st);
                });
            }
            let mut color = outline.as_ref().map_or(app.current_colors.1, |o| o.color);
            if crate::ui::color_picker::color_button(ui, &mut color) {
                spans_apply(spans, from, to, |s| {
                    let mut st = s
                        .outline
                        .clone()
                        .filter(|o| o.width > 0.0)
                        .unwrap_or_else(|| tracedraw_core::Stroke::new(app.current_colors.1, 0.2));
                    st.color = color;
                    s.outline = Some(st);
                });
            }
            ui.separator();
            let sups = first.position == tracedraw_core::TextPosition::Superscript;
            if ui
                .selectable_label(sups, "x\u{00b2}")
                .on_hover_text(tr("docker.superscript"))
                .clicked()
            {
                let target = if sups {
                    tracedraw_core::TextPosition::Normal
                } else {
                    tracedraw_core::TextPosition::Superscript
                };
                spans_apply(spans, from, to, |s| s.position = target);
            }
            let subs = first.position == tracedraw_core::TextPosition::Subscript;
            if ui
                .selectable_label(subs, "x\u{2082}")
                .on_hover_text(tr("docker.subscript"))
                .clicked()
            {
                let target = if subs {
                    tracedraw_core::TextPosition::Normal
                } else {
                    tracedraw_core::TextPosition::Subscript
                };
                spans_apply(spans, from, to, |s| s.position = target);
            }
            if ui
                .selectable_label(first.all_caps, "AB")
                .on_hover_text(tr("docker.all_caps"))
                .clicked()
            {
                let on = !first.all_caps;
                spans_apply(spans, from, to, |s| s.all_caps = on);
            }
            ui.separator();
            let mut tracking = first.tracking_pct;
            if ui
                .add(
                    egui::DragValue::new(&mut tracking)
                        .range(-50.0..=200.0)
                        .speed(0.5)
                        .max_decimals(1)
                        .suffix(" %"),
                )
                .on_hover_text(tr("docker.tracking"))
                .changed()
            {
                spans_apply(spans, from, to, |s| s.tracking_pct = tracking);
            }
            let mut width = first.width_pct;
            if ui
                .add(
                    egui::DragValue::new(&mut width)
                        .range(1.0..=1000.0)
                        .speed(1.0)
                        .max_decimals(1)
                        .suffix(" %"),
                )
                .on_hover_text(tr("docker.char_width"))
                .changed()
            {
                spans_apply(spans, from, to, |s| s.width_pct = width);
            }
            let has_bg = first.background.is_some();
            if ui
                .selectable_label(has_bg, "ab")
                .on_hover_text(tr("docker.text_background"))
                .clicked()
            {
                let bg = if has_bg {
                    None
                } else {
                    Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(
                        255, 255, 160,
                    )))
                };
                spans_apply(spans, from, to, |s| s.background = bg.clone());
            }
            if has_bg {
                let mut bg_c = first
                    .background
                    .as_ref()
                    .and_then(|f| f.preview_color())
                    .unwrap_or(tracedraw_core::Color::WHITE);
                if crate::ui::color_picker::color_button(ui, &mut bg_c) {
                    spans_apply(spans, from, to, |s| {
                        s.background = Some(tracedraw_core::Fill::Solid(bg_c));
                    });
                }
            }
        });
    }
    // The second row (#3270): the text's alignment, the case of the
    // selected characters, the box's zoom, the marks of spaces and tabs,
    // Import Text and Spell Check.
    let zoom_id = egui::Id::new("edit_text_dialog_zoom");
    let marks_id = egui::Id::new("edit_text_dialog_marks");
    let mut zoom = ui.ctx().data(|d| d.get_temp::<f32>(zoom_id)).unwrap_or(1.0);
    let mut marks = ui.ctx().data(|d| d.get_temp::<bool>(marks_id)).unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        use tracedraw_core::TextAlign as A;
        for (a, key) in [
            (A::None, "edit_text.align_none"),
            (A::Left, "edit_text.align_left"),
            (A::Center, "edit_text.align_center"),
            (A::Right, "edit_text.align_right"),
            (A::Justify, "edit_text.align_justify"),
        ] {
            if ui
                .selectable_label(*align == a, tr(key))
                .rich_tip(crate::ui::tips::pair(key, "edit_text.align_tip"))
                .clicked()
            {
                *align = a;
            }
        }
        ui.separator();
        let mut case = None;
        crate::ui::keynav::ComboBox::from_id_salt("edit_text_case")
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
                        case = Some(m);
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::pair("edit_text.case", "edit_text.case_tip"));
        if let Some(m) = case {
            edit_text_change_case(spans, from, to, m);
            *text = tracedraw_core::spans_text(spans);
        }
        ui.separator();
        if ui
            .add_enabled(zoom > 0.51, egui::Button::new("\u{2212}"))
            .rich_tip(crate::ui::tips::pair("edit_text.zoom_out", "edit_text.zoom_tip"))
            .clicked()
        {
            zoom = (zoom / 1.25).max(0.5);
        }
        ui.label(format!("{:.0} %", zoom * 100.0));
        if ui
            .add_enabled(zoom < 3.99, egui::Button::new("+"))
            .rich_tip(crate::ui::tips::pair("edit_text.zoom_in", "edit_text.zoom_tip"))
            .clicked()
        {
            zoom = (zoom * 1.25).min(4.0);
        }
        ui.separator();
        ui.checkbox(&mut marks, tr("edit_text.marks"))
            .rich_tip(crate::ui::tips::pair("edit_text.marks", "edit_text.marks_tip"));
        ui.separator();
        if ui
            .ibutton("edit_text.import")
            .rich_tip(crate::ui::tips::pair("edit_text.import", "edit_text.import_tip"))
            .clicked()
        {
            asked = EditTextAsk::Import;
        }
        if ui
            .ibutton("edit_text.spell")
            .rich_tip(crate::ui::tips::pair("edit_text.spell", "edit_text.spell_tip"))
            .clicked()
        {
            asked = EditTextAsk::Spell;
        }
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(zoom_id, zoom);
        d.insert_temp(marks_id, marks);
    });
    let shown = spans.clone();
    // The text in its own fonts, as on the page (#4553).
    let mut faces = crate::theme::DocumentFonts::new();
    for sp in &shown {
        let k = (sp.font_family.clone(), sp.bold, sp.italic);
        if !faces.contains_key(&k) {
            if let Some(f) = crate::theme::document_font(ui.ctx(), &k.0, k.1, k.2) {
                faces.insert(k, f);
            }
        }
    }
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let mut sp = shown.clone();
        crate::ops2::retext_keeping_styles(&mut sp, buf.as_str());
        let mut job = edit_text_job_zoomed(&sp, ink, zoom, marks, &faces);
        job.wrap.max_width = wrap;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    // The text fills the box as the user sizes it.
    let width = ui.available_width().max(300.0);
    egui::ScrollArea::vertical()
        .id_salt("edit_text_scroll")
        .max_height((ui.available_height() - 40.0).max(120.0))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(id)
                    .desired_width(width)
                    .desired_rows(10)
                    // Tab types a tab into the text, as on the page, and
                    // does not move to the OK button (#3372).
                    .lock_focus(true)
                    // A white page: dark characters stay readable in the
                    // dark theme; mostly white or pale characters get a
                    // dark grey one, or they could not be seen (#5449).
                    .background_color(edit_text_paper(&shown, ink))
                    .layouter(&mut layouter),
            );
        });
    crate::ops2::retext_keeping_styles(spans, text);
    asked
}

/// The characters the Edit Text box's row acts on. The selection in the
/// box (`live`) while there is one; it is also remembered, because the
/// box drops its selection as soon as another control takes the keys
/// (the size box, the colour picker, the font list), and the row then
/// changed every character instead of the selected ones (#2366). A click
/// in the box that selects nothing forgets it; with no selection at all,
/// every character.
fn edit_text_range(
    ctx: &Context,
    id: egui::Id,
    live: Option<(usize, usize)>,
    focused: bool,
    total: usize,
) -> (usize, usize) {
    let kept_id = id.with("kept_selection");
    let kept = ctx.data(|d| d.get_temp::<(usize, usize)>(kept_id));
    let range = match live {
        Some(r) => Some(r),
        None if focused => None,
        None => kept.filter(|(a, b)| a < b && *b <= total),
    };
    ctx.data_mut(|d| match range {
        Some(r) => {
            d.insert_temp(kept_id, r);
        }
        None => {
            d.remove::<(usize, usize)>(kept_id);
        }
    });
    range.unwrap_or((0, total))
}

/// What the Edit Text box asks of the program (#3270).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditTextAsk {
    Nothing,
    /// Import Text: a text file's characters into the box.
    Import,
    /// Spell Check: keep the text and open Writing Tools.
    Spell,
}

/// Change Case on characters `from..to` of the Edit Text box's spans.
fn edit_text_change_case(
    spans: &mut [tracedraw_core::TextSpan],
    from: usize,
    to: usize,
    mode: crate::ops2::CaseMode,
) {
    crate::ops2::change_case_in_range(spans, from, to, mode);
}

/// [`edit_text_job`] at the box's zoom (#3270), with spaces drawn as
/// middle dots and tabs as arrows when the marks are on: one character
/// for one, so the cursor keeps its place.
fn edit_text_job_zoomed(
    spans: &[tracedraw_core::TextSpan],
    ink: Option<tracedraw_core::Color>,
    zoom: f32,
    marks: bool,
    faces: &crate::theme::DocumentFonts,
) -> egui::text::LayoutJob {
    let mut job = edit_text_job(spans, ink, faces);
    if (zoom - 1.0).abs() > 1e-3 {
        for s in &mut job.sections {
            s.format.font_id.size *= zoom;
        }
    }
    if marks {
        let grey = egui::Color32::from_gray(150);
        let mut text = String::with_capacity(job.text.len());
        let mut sections = Vec::new();
        for s in &job.sections {
            let part = &job.text[s.byte_range.start.0..s.byte_range.end.0];
            let mut run = String::new();
            let flush = |run: &mut String, text: &mut String, fmt: &egui::TextFormat, sections: &mut Vec<egui::text::LayoutSection>| {
                if run.is_empty() {
                    return;
                }
                let start = text.len();
                text.push_str(run);
                sections.push(egui::text::LayoutSection {
                    leading_space: 0.0,
                    byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(text.len()),
                    format: fmt.clone(),
                });
                run.clear();
            };
            for c in part.chars() {
                let mark = match c {
                    ' ' => Some('\u{00B7}'),
                    '\t' => Some('\u{2192}'),
                    _ => None,
                };
                match mark {
                    Some(m) => {
                        flush(&mut run, &mut text, &s.format, &mut sections);
                        run.push(m);
                        let fmt = egui::TextFormat {
                            color: grey,
                            ..s.format.clone()
                        };
                        flush(&mut run, &mut text, &fmt, &mut sections);
                    }
                    None => run.push(c),
                }
            }
            flush(&mut run, &mut text, &s.format, &mut sections);
        }
        job.text = text;
        job.sections = sections;
    }
    job
}

/// The span holding character `at` (the last one at the end).
fn span_at(spans: &[tracedraw_core::TextSpan], at: usize) -> Option<&tracedraw_core::TextSpan> {
    let mut seen = 0;
    for s in spans {
        let n = s.text.chars().count();
        if at < seen + n {
            return Some(s);
        }
        seen += n;
    }
    spans.last()
}

/// The colour of a span's characters as it is defined: their own solid
/// fill, else the object's (`ink`), else black.
fn span_ink(
    span: &tracedraw_core::TextSpan,
    ink: Option<tracedraw_core::Color>,
) -> tracedraw_core::Color {
    match &span.fill {
        Some(tracedraw_core::Fill::Solid(c)) => *c,
        Some(_) => tracedraw_core::Color::BLACK,
        None => ink.unwrap_or(tracedraw_core::Color::BLACK),
    }
}

/// The Edit Text box's background: white, or dark grey when most of the
/// characters are so pale that they would not show on white (#5449).
fn edit_text_paper(
    spans: &[tracedraw_core::TextSpan],
    ink: Option<tracedraw_core::Color>,
) -> egui::Color32 {
    let (mut pale, mut all) = (0usize, 0usize);
    for sp in spans {
        let n = sp.text.chars().filter(|c| !c.is_whitespace()).count();
        let c = span_color(sp, ink);
        let luma = 0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b());
        if luma > 0.8 * 255.0 {
            pale += n;
        }
        all += n;
    }
    if all > 0 && pale * 2 > all {
        egui::Color32::from_gray(110)
    } else {
        egui::Color32::WHITE
    }
}

/// The colour a span's characters show in the Edit Text box.
fn span_color(
    span: &tracedraw_core::TextSpan,
    ink: Option<tracedraw_core::Color>,
) -> egui::Color32 {
    let color = match &span.fill {
        Some(tracedraw_core::Fill::Solid(c)) => Some(*c),
        Some(_) => None,
        None => ink,
    };
    match color {
        Some(c) => {
            let [r, g, b] = c.to_rgb8();
            egui::Color32::from_rgb(r, g, b)
        }
        None => egui::Color32::BLACK,
    }
}

/// The Edit Text box's lines: each span with its own look. Sizes are
/// shown relative to the largest so one huge letter does not fill the
/// box: the largest at 28 px, none under 9 px.
fn edit_text_job(
    spans: &[tracedraw_core::TextSpan],
    ink: Option<tracedraw_core::Color>,
    faces: &crate::theme::DocumentFonts,
) -> egui::text::LayoutJob {
    use tracedraw_core::LineStyle;
    let largest = spans.iter().map(|s| s.size_pt).fold(0.0_f64, f64::max);
    let scale = if largest > 28.0 { 28.0 / largest } else { 1.0 };
    let mut job = egui::text::LayoutJob::default();
    for span in spans {
        let px = (span.size_pt * scale).clamp(9.0, 28.0) as f32;
        // The span's own font when it is installed (#4553); the
        // interface font otherwise.
        let own = faces.get(&(span.font_family.clone(), span.bold, span.italic));
        let font = match own {
            Some((family, _)) => egui::FontId::new(px, family.clone()),
            None if span.bold => crate::theme::bold(px),
            None => egui::FontId::proportional(px),
        };
        let slant = span.italic && !own.is_some_and(|(_, own_italic)| *own_italic);
        let color = span_color(span, ink);
        let line = egui::Stroke::new(1.0, color);
        let format = egui::TextFormat {
            font_id: font,
            color,
            italics: slant,
            underline: if span.underline != LineStyle::None {
                line
            } else {
                egui::Stroke::NONE
            },
            strikethrough: if span.strikethrough != LineStyle::None {
                line
            } else {
                egui::Stroke::NONE
            },
            ..Default::default()
        };
        job.append(&span.text, 0.0, format);
    }
    job
}

/// Resample's "Save as file" part (#1901): the format, a quality slider
/// that sets the file size, the size the file would have, a target size
/// to fit it under, and Save As. The drawing does not change.
fn resample_file_section(
    app: &mut App,
    ui: &mut egui::Ui,
    st: &mut crate::resample::ResampleState,
) {
    use crate::resample::{size_text, FileFormat};
    use crate::ui::field::NumField;
    ui.add_space(6.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("resample.save_file")).strong());
    ui.horizontal(|ui| {
        ui.label(tr("resample.format"));
        for f in FileFormat::ALL {
            ui.selectable_value(&mut st.format, f, f.name())
                .rich_tip(crate::ui::tips::pair(
                    "resample.format",
                    "resample.save_as_desc",
                ));
        }
    });
    if st.format.lossy() {
        let mut q = st.quality as f64;
        ui.horizontal(|ui| {
            ui.label(tr("resample.quality"));
            if ui
                .add(egui::Slider::new(&mut q, 1.0..=100.0).fixed_decimals(0))
                .rich_tip(crate::ui::tips::pair(
                    "resample.quality",
                    "resample.quality_desc",
                ))
                .changed()
            {
                st.quality = q.round() as u8;
            }
        });
    }
    // The size is worked out again once the settings rest (not while a
    // slider is dragged: a big picture takes a moment to encode).
    let key = st.estimate_key();
    let dragging = ui.ctx().input(|i| i.pointer.any_down());
    if st.estimate.as_ref().map(|(k, _)| *k) != Some(key) && !dragging {
        st.estimate = Some((key, app.resample_file_size(st)));
    }
    let size = match &st.estimate {
        Some((k, Some(b))) if *k == key => size_text(*b),
        _ => "...".into(),
    };
    ui.label(
        egui::RichText::new(trf("resample.file_size", &[("size", &size)]))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    ui.horizontal(|ui| {
        ui.label(tr("resample.target"));
        ui.add(
            NumField::new(&mut st.target_kb)
                .range(0.0..=1_000_000.0)
                .fixed_decimals(0)
                .suffix(" KB")
                .width(90.0),
        )
        .rich_tip(crate::ui::tips::pair(
            "resample.target",
            "resample.target_desc",
        ));
        if ui
            .add_enabled(st.target_kb > 0.0, crate::ui::btn_icons::Ib::new("resample.fit"))
            .rich_tip(crate::ui::tips::pair(
                "resample.fit",
                "resample.target_desc",
            ))
            .clicked()
            && !app.resample_fit_target(st)
        {
            app.status = trf(
                "resample.cannot_fit",
                &[("kb", &format!("{:.0}", st.target_kb))],
            );
        }
    });
    if ui
        .ibutton("resample.save_as")
        .rich_tip(crate::ui::tips::pair(
            "resample.save_as",
            "resample.save_as_desc",
        ))
        .clicked()
    {
        app.resample_save_as(st);
    }
}

/// How the page's shadow and border look (#3078): the shadow's colour
/// and opacity, offset and softness, the border's colour and width, and
/// a button back to the theme's look. Only the screen changes.
pub(crate) fn page_look_editor(ui: &mut egui::Ui, look: &mut crate::settings::PageLook) {
    use crate::settings::PageLook;
    let tip = |key: &str| crate::ui::tips::pair(key, "options.page_look_tip");
    egui::CollapsingHeader::new(tr("options.page_look"))
        .id_salt("options_page_look")
        .show(ui, |ui| {
            ui.label(egui::RichText::new(tr("options.page_look_tip")).weak());
            let theme = |c: egui::Color32| c.to_srgba_unmultiplied();
            egui::Grid::new("options_page_look_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(tr("options.page_shadow_color"));
                    let mut c = look
                        .shadow_color
                        .unwrap_or_else(|| theme(crate::theme::Tokens::page_shadow()));
                    if ui
                        .color_edit_button_srgba_unmultiplied(&mut c)
                        .rich_tip(tip("options.page_shadow_color"))
                        .changed()
                    {
                        look.shadow_color = Some(c);
                    }
                    ui.end_row();
                    ui.label(tr("options.page_shadow_offset"));
                    ui.horizontal(|ui| {
                        for v in look.shadow_offset.iter_mut() {
                            ui.add(
                                egui::DragValue::new(v)
                                    .range(-PageLook::MAX_OFFSET..=PageLook::MAX_OFFSET)
                                    .speed(0.25)
                                    .suffix(" px"),
                            )
                            .rich_tip(tip("options.page_shadow_offset"));
                        }
                    });
                    ui.end_row();
                    ui.label(tr("options.page_shadow_softness"));
                    ui.add(
                        egui::Slider::new(&mut look.shadow_softness, 0.0..=PageLook::MAX_SOFTNESS)
                            .suffix(" px"),
                    )
                    .rich_tip(tip("options.page_shadow_softness"));
                    ui.end_row();
                    ui.label(tr("options.page_border_color"));
                    let mut c = look
                        .border_color
                        .unwrap_or_else(|| theme(crate::theme::Tokens::page_border()));
                    if ui
                        .color_edit_button_srgba_unmultiplied(&mut c)
                        .rich_tip(tip("options.page_border_color"))
                        .changed()
                    {
                        look.border_color = Some(c);
                    }
                    ui.end_row();
                    ui.label(tr("options.page_border_width"));
                    ui.add(
                        egui::DragValue::new(&mut look.border_width)
                            .range(0.5..=PageLook::MAX_BORDER)
                            .speed(0.1)
                            .suffix(" px"),
                    )
                    .rich_tip(tip("options.page_border_width"));
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !look.is_default(),
                        crate::ui::btn_icons::Ib::new("options.page_look_reset"),
                    )
                    .rich_tip(tip("options.page_look_reset"))
                    .clicked()
                {
                    *look = PageLook::default();
                }
                // A light, soft shadow in one click, one that reads as a
                // shadow and not as a dark object behind the page (#5260).
                let soft = PageLook::soft();
                if ui
                    .add_enabled(
                        *look != soft,
                        crate::ui::btn_icons::Ib::new("options.page_look_soft"),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "options.page_look_soft",
                        "options.page_look_soft_tip",
                    ))
                    .clicked()
                {
                    *look = soft;
                }
            });
        })
        .header_response
        .rich_tip(tip("options.page_look"));
    *look = look.sanitized();
}

#[cfg(test)]
mod edit_text_tests {
    use super::*;
    use tracedraw_core::{Point, ShapeKind, TextAlign, TextSpan};

    fn text_app(spans: Vec<TextSpan>) -> (App, tracedraw_core::ShapeId) {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans,
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        (app, id)
    }

    /// OK with a new alignment sets it with the characters, as one undo
    /// step "Edit Text" (#3270).
    #[test]
    fn ok_keeps_the_alignment_set_in_the_box() {
        let (mut app, id) = text_app(vec![TextSpan::new("Hello", "Sans", 12.0)]);
        app.select(vec![id]);
        app.open_edit_text_dialog();
        let Dialog::EditText { align, .. } = &app.dialog else {
            panic!("no dialog");
        };
        assert_eq!(*align, TextAlign::Left);
        let depth = app.engine.history_labels().0.len();
        app.set_edit_text(id, vec![TextSpan::new("Hello!", "Sans", 12.0)], TextAlign::Center);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        assert_eq!(app.engine.undo_label(), Some("Edit Text"));
        let ShapeKind::Text { spans, align, .. } = app.doc().find_shape(id).expect("text").kind.clone()
        else {
            panic!("text");
        };
        assert_eq!((tracedraw_core::spans_text(&spans), align), ("Hello!".to_string(), TextAlign::Center));
        app.undo();
        let ShapeKind::Text { spans, align, .. } = app.doc().find_shape(id).expect("text").kind.clone()
        else {
            panic!("text");
        };
        assert_eq!((tracedraw_core::spans_text(&spans), align), ("Hello".to_string(), TextAlign::Left));
    }

    /// The row of the Edit Text box acts on the characters selected in
    /// the box also after the box gave its selection up to the size box,
    /// the colour picker or the font list: every character took the new
    /// colour (#2366). A click in the box that selects nothing forgets
    /// them.
    #[test]
    fn the_edit_text_row_keeps_the_selection_the_box_dropped() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("edit_text_range_test");
        // Nothing selected yet: every character.
        assert_eq!(edit_text_range(&ctx, id, None, false, 10), (0, 10));
        // Characters 2 to 5 selected in the box.
        assert_eq!(edit_text_range(&ctx, id, Some((2, 5)), true, 10), (2, 5));
        // Another control has the keys: the box shows no selection.
        assert_eq!(edit_text_range(&ctx, id, None, false, 10), (2, 5));
        assert_eq!(edit_text_range(&ctx, id, None, false, 10), (2, 5));
        // Characters deleted meanwhile: a range past the end is dropped.
        assert_eq!(edit_text_range(&ctx, id, None, false, 4), (0, 4));
        // Back in the box with only a caret: every character again.
        assert_eq!(edit_text_range(&ctx, id, Some((1, 3)), true, 10), (1, 3));
        assert_eq!(edit_text_range(&ctx, id, None, true, 10), (0, 10));
        assert_eq!(edit_text_range(&ctx, id, None, false, 10), (0, 10));
    }

    /// The colour the Edit Text box's picker starts from is the one the
    /// characters have, in its own model: a CMYK colour came up as RGB
    /// (#2366).
    #[test]
    fn the_edit_text_colour_keeps_its_model() {
        let cmyk = tracedraw_core::Color::cmyk_pct(0.0, 100.0, 100.0, 0.0);
        let mut span = TextSpan::new("a", "Sans", 12.0);
        assert_eq!(span_ink(&span, None), tracedraw_core::Color::BLACK);
        assert_eq!(span_ink(&span, Some(cmyk)), cmyk);
        span.fill = Some(tracedraw_core::Fill::Solid(cmyk));
        assert_eq!(span_ink(&span, None), cmyk);
    }

    /// White or pale text shows on a dark grey box, so it can be read;
    /// dark text, and text mostly dark, keeps the white one (#5449).
    #[test]
    fn white_text_gets_a_dark_edit_text_box() {
        let white = Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::WHITE));
        let mut a = TextSpan::new("White words", "Sans", 12.0);
        a.fill = white.clone();
        assert_ne!(edit_text_paper(&[a.clone()], None), egui::Color32::WHITE);
        // The text's own colour unset, the object's white ink.
        let plain = TextSpan::new("White words", "Sans", 12.0);
        assert_ne!(
            edit_text_paper(&[plain.clone()], Some(tracedraw_core::Color::WHITE)),
            egui::Color32::WHITE
        );
        assert_eq!(edit_text_paper(&[plain.clone()], None), egui::Color32::WHITE);
        // Mostly black: white stays.
        let black = TextSpan::new("a long black sentence", "Sans", 12.0);
        let mut w = TextSpan::new("hi", "Sans", 12.0);
        w.fill = white;
        assert_eq!(edit_text_paper(&[black, w], None), egui::Color32::WHITE);
        assert_eq!(edit_text_paper(&[], None), egui::Color32::WHITE);
    }

    /// Change Case in the box changes only the selected characters, each
    /// keeping its look, across spans (#3270).
    #[test]
    fn change_case_in_the_box_keeps_each_look() {
        let mut bold = TextSpan::new("hello ", "Sans", 20.0);
        bold.bold = true;
        let mut spans = vec![bold, TextSpan::new("world", "Sans", 12.0)];
        edit_text_change_case(&mut spans, 3, 8, crate::ops2::CaseMode::Upper);
        let got: Vec<(&str, bool)> = spans.iter().map(|s| (s.text.as_str(), s.bold)).collect();
        assert_eq!(got, vec![("helLO ", true), ("WOrld", false)]);
    }

    /// The Edit Text box draws the text in its own font when that font
    /// is installed (#4553): the face is added to the interface's fonts,
    /// and from the next frame the box's characters use it; a font that
    /// is not installed keeps the interface font.
    #[test]
    fn the_edit_text_box_shows_the_texts_own_font() {
        let quicksand = include_bytes!("../../../../crates/text/testdata/Quicksand-VF.ttf");
        let _ = tracedraw_text::fonts().add_fonts(vec![quicksand.to_vec()]);
        let ctx = egui::Context::default();
        let mut got = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                got = crate::theme::document_font(ui.ctx(), "Quicksand", false, false);
            });
            out.textures_delta.clear();
        }
        let (family, own_italic) = got.expect("the face is in the interface's fonts");
        assert!(!own_italic);
        let mut faces = crate::theme::DocumentFonts::new();
        faces.insert(("Quicksand".into(), false, false), (family.clone(), false));
        let mut other = TextSpan::new(" b", "No Such Font 4553", 12.0);
        other.italic = true;
        let spans = vec![TextSpan::new("a", "Quicksand", 12.0), other];
        let job = edit_text_job_zoomed(&spans, None, 1.0, false, &faces);
        assert_eq!(job.sections[0].format.font_id.family, family);
        assert_eq!(
            job.sections[1].format.font_id.family,
            egui::FontFamily::Proportional
        );
        assert!(job.sections[1].format.italics, "a slant for a font not installed");
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(crate::theme::document_font(ui.ctx(), "No Such Font 4553", false, false).is_none());
            // Laid out without a missing family.
            ui.fonts_mut(|f| f.layout_job(job.clone()));
        });
        out.textures_delta.clear();
    }

    /// The zoom scales the box's characters only; the marks draw spaces
    /// and tabs one character for one, so the cursor keeps its place
    /// (#3270).
    #[test]
    fn zoom_and_marks_keep_the_characters_in_place() {
        let spans = vec![
            TextSpan::new("a b", "Sans", 10.0),
            TextSpan::new("\tc", "Sans", 20.0),
        ];
        let plain = edit_text_job_zoomed(&spans, None, 1.0, false, &Default::default());
        let big = edit_text_job_zoomed(&spans, None, 2.0, false, &Default::default());
        let size = |j: &egui::text::LayoutJob| -> Vec<f32> {
            j.sections.iter().map(|s| s.format.font_id.size).collect()
        };
        let doubled: Vec<f32> = size(&plain).iter().map(|s| s * 2.0).collect();
        assert_eq!(size(&big), doubled);
        let marked = edit_text_job_zoomed(&spans, None, 1.0, true, &Default::default());
        assert_eq!(marked.text, "a\u{00B7}b\u{2192}c");
        assert_eq!(marked.text.chars().count(), plain.text.chars().count());
        for s in &marked.sections {
            assert!(marked.text.is_char_boundary(s.byte_range.start.0));
            assert!(marked.text.is_char_boundary(s.byte_range.end.0));
        }
        assert_eq!(marked.sections.last().map(|s| s.byte_range.end.0), Some(marked.text.len()));
    }

    /// The box draws with its second row at any zoom and with the marks
    /// on (#3270).
    #[test]
    fn the_box_draws_with_zoom_and_marks() {
        let (mut app, id) = text_app(vec![TextSpan::new("One two\tthree", "Sans", 12.0)]);
        app.select(vec![id]);
        app.open_edit_text_dialog();
        app.show_welcome = false;
        let ctx = crate::theme::ui_context();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("edit_text_dialog_zoom"), 2.0f32);
            d.insert_temp(egui::Id::new("edit_text_dialog_marks"), true);
        });
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(&mut app, ui));
            out.textures_delta.clear();
        }
        let Dialog::EditText { text, .. } = &app.dialog else {
            panic!("no dialog");
        };
        // The marks are drawn, never typed into the text.
        assert_eq!(text, "One two\tthree");
    }
}

#[cfg(test)]
mod printer_paper_tests {
    use super::*;
    use crate::printers::ChosenPaper;

    /// The paper chosen in the printer's Properties becomes the sheet of
    /// the print and its preview, for that printer only (#5812).
    #[test]
    fn the_printers_chosen_paper_becomes_the_sheet() {
        let roll = ChosenPaper {
            printer: "Plotter".into(),
            size: Size::new(1067.0, 3000.0),
            landscape: Some(false),
        };
        let mut other = PrintState {
            printer: Some("Office".into()),
            ..Default::default()
        };
        let before = (other.sheet, other.custom_sheet, other.orientation);
        other.take_printer_paper(&roll);
        assert_eq!((other.sheet, other.custom_sheet, other.orientation), before);

        let mut st = PrintState {
            printer: Some("Plotter".into()),
            orientation: 2,
            ..Default::default()
        };
        st.take_printer_paper(&roll);
        assert_eq!(st.sheet, CUSTOM_SHEET);
        assert_eq!(st.orientation, 1);
        assert_eq!(
            st.sheet_size_for(Size::new(210.0, 297.0)),
            Some(Size::new(1067.0, 3000.0))
        );

        st.take_printer_paper(&ChosenPaper {
            landscape: Some(true),
            ..roll
        });
        assert_eq!(
            st.sheet_size_for(Size::new(210.0, 297.0)),
            Some(Size::new(3000.0, 1067.0))
        );
    }
}
