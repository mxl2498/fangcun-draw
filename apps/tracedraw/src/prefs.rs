//! The preferences of Options > Global > Printing, File Formats, Bitmap
//! Tracing and Warnings: what the Print and Export dialogs start with,
//! where imported objects go, what every trace starts with, and which
//! messages show. See docs/behavior/options.md.

use crate::ui::dialogs::{
    ExportState, PrintState, AI_VERSIONS, EXPORT_COLOR_MODES, EXPORT_FORMATS, EXPORT_SCALE_RANGE,
    EXPORT_SIZE_UNITS, ICO_SIZES, PDF_STANDARDS,
};
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

/// TIFF exports start LZW-compressed (#4802).
fn lzw() -> usize {
    1
}

/// Options > Global > Printing: what the Print dialog starts with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintPrefs {
    pub fit_to_page: bool,
    pub separations: bool,
    pub bleed: bool,
    pub crop_marks: bool,
    pub registration_marks: bool,
    pub color_bars: bool,
    pub densitometer: bool,
    pub page_info: bool,
    /// The Print dialog and Print Preview start with Current page as the
    /// pages to print, not the whole drawing (#4957).
    pub current_page: bool,
    /// An index into the Print dialog's sheets (0 fits the sheet to the
    /// pages).
    pub sheet: usize,
    pub landscape: bool,
    /// Space between pages side by side on the sheet, mm.
    pub gutter: f64,
    /// Space between the rows of pages, mm (#1795); preferences saved
    /// before have none and take `gutter`.
    pub gutter_y: Option<f64>,
    /// The gaps across and down linked (#2162).
    pub gaps_linked: bool,
    /// Layout presets saved in Print and Print Preview, by name (#1796).
    pub layout_presets: Vec<LayoutPreset>,
    /// Printing keeps the dialog's choices here for the next time.
    pub remember_last: bool,
    /// The Print dialog runs the preflight checks and shows what they find.
    #[serde(default = "yes")]
    pub preflight: bool,
    pub destination: usize,
    /// The system printer printed to last (`destination` 0), `None` for
    /// the PDF viewer.
    pub printer: Option<String>,
    pub orientation: usize,
    #[serde(default = "yes")]
    pub collate: bool,
    /// Grayscale composite output (#1657).
    pub grayscale: bool,
    /// The sheets printed last first (#1394).
    pub reverse_order: bool,
    pub spot_to_cmyk: bool,
    pub text_black: bool,
    /// The pages' background colour prints (#1651).
    #[serde(default = "yes")]
    pub page_background: bool,
    pub overprint_black: bool,
    pub bleed_limit: f64,
    pub page_numbers: bool,
    /// Booklet fold arrows (#5052).
    pub fold_arrows: bool,
    /// The fold marks on the pages (#5245).
    pub fold_arrows_inside: bool,
    pub ps_level: u8,
    /// PostScript to a PostScript printer (#4052).
    pub ps_to_printer: bool,
    /// Pages keep their size on a fixed sheet when marks need room (#388).
    pub keep_size: bool,
    /// Custom sheet sizes saved with a name in Print (#591), and the
    /// Custom size last used.
    pub sheet_presets: Vec<(String, tracedraw_core::geometry::Size)>,
    pub custom_sheet: tracedraw_core::geometry::Size,
    /// The printer's colour profile file and the intent by name (#3374).
    pub output_profile: Option<String>,
    pub output_intent: String,
    /// The Print dialog shows its preview beside the settings (#4837).
    pub inline_preview: bool,
}

impl Default for PrintPrefs {
    fn default() -> Self {
        let st = PrintState::default();
        PrintPrefs {
            sheet_presets: Vec::new(),
            custom_sheet: st.custom_sheet,
            fit_to_page: st.fit_to_page,
            separations: st.separations,
            bleed: st.bleed,
            crop_marks: st.crop_marks,
            registration_marks: st.registration_marks,
            color_bars: st.color_bars,
            densitometer: st.densitometer,
            current_page: false,
            page_info: st.page_info,
            sheet: st.sheet,
            landscape: st.landscape,
            gutter: st.gutter,
            gutter_y: None,
            gaps_linked: false,
            layout_presets: Vec::new(),
            remember_last: false,
            preflight: true,
            destination: st.destination,
            printer: st.printer.clone(),
            orientation: st.orientation,
            collate: st.collate,
            grayscale: st.grayscale,
            reverse_order: st.reverse_order,
            spot_to_cmyk: st.spot_to_cmyk,
            text_black: st.text_black,
            page_background: st.page_background,
            overprint_black: st.overprint_black,
            bleed_limit: st.bleed_limit,
            page_numbers: st.page_numbers,
            fold_arrows: st.fold_arrows,
            fold_arrows_inside: st.fold_arrows_inside,
            ps_level: st.ps_level,
            ps_to_printer: st.ps_to_printer,
            keep_size: st.keep_size,
            output_profile: None,
            output_intent: st.output_intent.name().to_string(),
            inline_preview: false,
        }
    }
}

impl PrintPrefs {
    /// A Print dialog starting with these choices (the rest as always:
    /// one copy, all pages, 100 %, as in the document).
    pub fn state(&self) -> PrintState {
        PrintState {
            fit_to_page: self.fit_to_page,
            separations: self.separations,
            bleed: self.bleed,
            crop_marks: self.crop_marks,
            registration_marks: self.registration_marks,
            color_bars: self.color_bars,
            densitometer: self.densitometer,
            page_info: self.page_info,
            range: if self.current_page { 1 } else { 0 },
            all_pages: !self.current_page,
            sheet: if self.sheet <= crate::ui::dialogs::CUSTOM_SHEET {
                self.sheet
            } else {
                0
            },
            custom_sheet: if self.custom_sheet.width >= 10.0 && self.custom_sheet.height >= 10.0 {
                self.custom_sheet
            } else {
                PrintState::default().custom_sheet
            },
            landscape: self.landscape,
            destination: self.destination.min(2),
            printer: self.printer.clone(),
            orientation: self.orientation.min(2),
            collate: self.collate,
            grayscale: self.grayscale,
            reverse_order: self.reverse_order,
            spot_to_cmyk: self.spot_to_cmyk,
            text_black: self.text_black,
            page_background: self.page_background,
            overprint_black: self.overprint_black,
            bleed_limit: if self.bleed_limit.is_finite() && self.bleed_limit > 0.0 {
                self.bleed_limit.min(50.0)
            } else {
                PrintState::default().bleed_limit
            },
            page_numbers: self.page_numbers,
            fold_arrows: self.fold_arrows,
            fold_arrows_inside: self.fold_arrows_inside,
            ps_level: self.ps_level.clamp(2, 3),
            ps_to_printer: self.ps_to_printer,
            keep_size: self.keep_size,
            gutter: gap_or(self.gutter, PrintState::default().gutter),
            gutter_y: gap_or(
                self.gutter_y.unwrap_or(self.gutter),
                PrintState::default().gutter_y,
            ),
            gaps_linked: self.gaps_linked,
            output_profile: self.output_profile.clone(),
            output_intent: tracedraw_core::icc::Intent::from_name(&self.output_intent)
                .unwrap_or(tracedraw_core::icc::Intent::Perceptual),
            ..PrintState::default()
        }
    }

    /// Keep the choices of a print for the next one.
    pub fn remember(&mut self, st: &PrintState) {
        self.custom_sheet = st.custom_sheet;
        self.fit_to_page = st.fit_to_page;
        self.separations = st.separations;
        self.bleed = st.bleed;
        self.crop_marks = st.crop_marks;
        self.registration_marks = st.registration_marks;
        self.color_bars = st.color_bars;
        self.densitometer = st.densitometer;
        self.page_info = st.page_info;
        self.sheet = st.sheet;
        self.landscape = st.landscape;
        self.gutter = st.gutter;
        self.gutter_y = Some(st.gutter_y);
        self.gaps_linked = st.gaps_linked;
        self.destination = st.destination;
        self.printer = st.printer.clone();
        self.orientation = st.orientation;
        self.collate = st.collate;
        self.grayscale = st.grayscale;
        self.reverse_order = st.reverse_order;
        self.spot_to_cmyk = st.spot_to_cmyk;
        self.text_black = st.text_black;
        self.page_background = st.page_background;
        self.overprint_black = st.overprint_black;
        self.bleed_limit = st.bleed_limit;
        self.page_numbers = st.page_numbers;
        self.fold_arrows = st.fold_arrows;
        self.fold_arrows_inside = st.fold_arrows_inside;
        self.ps_level = st.ps_level;
        self.ps_to_printer = st.ps_to_printer;
        self.keep_size = st.keep_size;
        self.output_profile = st.output_profile.clone();
        self.output_intent = st.output_intent.name().to_string();
    }
}

/// Where imported objects go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportPlace {
    /// Where the file has them.
    #[default]
    AsInFile,
    /// Centred in the middle of the view.
    ViewCenter,
}

/// Options > Global > File Formats: what File > Export starts with,
/// where imported objects go and the `.cdr` version of new drawings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatPrefs {
    /// Export presets saved in the Export dialog, by name (#547).
    pub export_presets: Vec<ExportPreset>,
    /// An index into the export formats.
    pub export_format: usize,
    /// Bitmap formats, dots per inch.
    pub export_dpi: f64,
    /// JPEG and WebP quality, 1 to 100.
    pub export_quality: u8,
    /// WebP without loss.
    pub export_webp_lossless: bool,
    /// PNG, JPEG, TIFF and plain PDF carry the colour profile (#6566).
    pub export_embed_profile: bool,
    /// TIFF: the compression, an index (0 none, 1 LZW, 2 ZIP; #4802).
    #[serde(default = "lzw")]
    pub export_tiff_compression: usize,
    /// PNG, WebP and GIF.
    pub export_transparent: bool,
    /// PDF: 0 plain, 1 X-1a, 2 X-3, 3 X-4.
    pub pdf_standard: usize,
    /// PDF/X output condition.
    pub output_condition: String,
    /// PDF bleed, mm.
    pub pdf_bleed_mm: f64,
    /// PDF picture compression and target size (#4265).
    pub pdf_compress: bool,
    pub pdf_quality: u8,
    pub pdf_target: bool,
    pub pdf_target_mb: f64,
    /// The target size in kilobytes (#4452).
    pub pdf_target_kb: bool,
    /// The PDF page size while compressing, and the custom one (#4617).
    pub pdf_page: usize,
    pub pdf_page_mm: (f64, f64),
    /// The unit of the bitmap size fields (#617).
    pub export_size_unit: usize,
    /// Bitmaps: the scale of the artwork (1 = as drawn, #617).
    pub export_scale: f64,
    /// JPEG and TIFF colour mode (#1763).
    pub export_color_mode: usize,
    /// The choices of the last export of each format (the preset name
    /// unused), so choosing a format in the Export dialog brings back how
    /// it was exported last (#617).
    pub export_by_format: Vec<ExportPreset>,
    /// Exporting keeps the dialog's choices here for the next time.
    pub remember_last: bool,
    pub import_place: ImportPlace,
    /// File > Import waits for a click, a drag or Space to place what
    /// came (#1936); off, it comes in at once where `import_place` says.
    pub import_with_cursor: bool,
    /// Files dropped on the drawing each come in as a group of their
    /// own, several dropped at once side by side from the pointer
    /// (#5261). Off at first.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drop_files_grouped: bool,
    /// A picture File > Import brings in stays linked to its file (Image >
    /// Update from Link, read again when the file changes); off (the
    /// default), it is embedded only (#3089).
    pub import_link_pictures: bool,
    /// The `.cdr` version Save As starts at (#613).
    pub cdr_version: u16,
    /// Save As starts at `.cdr` rather than TraceDraw for a drawing
    /// without a file (#613).
    pub save_new_as_cdr: bool,
    /// Save As brings back the options last saved with each format (the
    /// colour profile and fonts of a `.cdr` file, the fonts and version
    /// of a `.tdraw` file, #5334). Off at first: every save starts at the
    /// usual choices.
    pub remember_save_options: bool,
    /// The `.cdr` options of the last save (profile, fonts) while
    /// `remember_save_options` is on.
    pub saved_cdr_options: Option<(bool, bool)>,
    /// The `.tdraw` options of the last save (fonts, format version).
    pub saved_tdraw_options: Option<(bool, u32)>,
    /// Opening a `.cdr` file: an embedded spreadsheet comes in as an
    /// editable table made from the workbook kept with it, in place of
    /// its picture (#5375). Off at first: the picture, as drawn.
    pub cdr_workbook_tables: bool,
    /// File > Export goes straight to the file with the last choices
    /// ("Do not show filter dialog").
    pub skip_export_dialog: bool,
    /// File > Export starts with Selected only ticked when objects are
    /// selected (#3208).
    pub export_selected_only: bool,
    /// PDF and AI files: text read in as curves from the fonts the file
    /// embeds (else as editable text, #386).
    pub pdf_text_as_curves: bool,
    /// PDF and AI files read as text: lines one under another in the same
    /// font come in as paragraph text frames, linked where the text goes
    /// on in the next column or page (#2323).
    pub pdf_text_paragraphs: bool,
    /// Ask how to read a PDF's text each time one is opened or imported.
    pub pdf_ask_text: bool,
    /// PDF and AI files: pictures larger than 80 megapixels come in
    /// shrunk (Reduce very large pictures). Off: they come in at their
    /// own size, unless the memory guard says otherwise (#1835). The
    /// browser and Android always reduce them.
    pub pdf_reduce_pictures: bool,
    /// File > Import of a PDF or AI file: each page comes in as one
    /// picture (Import as Picture, #1916), at `pdf_picture_dpi`.
    pub pdf_as_picture: bool,
    pub pdf_picture_dpi: f64,
}

impl Default for FormatPrefs {
    fn default() -> Self {
        let st = ExportState::default();
        FormatPrefs {
            export_format: st.format,
            export_dpi: st.dpi,
            export_quality: st.quality,
            export_webp_lossless: st.webp_lossless,
            export_embed_profile: st.embed_profile,
            export_tiff_compression: st.tiff_compression,
            export_transparent: st.transparent,
            pdf_standard: st.pdf_standard,
            output_condition: st.output_condition,
            pdf_bleed_mm: st.bleed_mm,
            pdf_compress: st.pdf_compress,
            pdf_quality: st.pdf_quality,
            pdf_target: st.pdf_target,
            pdf_target_mb: st.pdf_target_mb,
            pdf_target_kb: st.pdf_target_kb,
            pdf_page: st.pdf_page,
            pdf_page_mm: st.pdf_page_mm,
            export_size_unit: st.size_unit,
            export_scale: st.scale,
            export_color_mode: st.color_mode,
            export_by_format: Vec::new(),
            remember_last: true,
            import_place: ImportPlace::AsInFile,
            import_with_cursor: true,
            drop_files_grouped: false,
            import_link_pictures: false,
            cdr_version: tracedraw_cdr::write::NEWEST_VERSION,
            save_new_as_cdr: false,
            remember_save_options: false,
            saved_cdr_options: None,
            saved_tdraw_options: None,
            cdr_workbook_tables: false,
            skip_export_dialog: false,
            export_selected_only: false,
            pdf_text_as_curves: false,
            pdf_text_paragraphs: true,
            pdf_ask_text: true,
            pdf_reduce_pictures: false,
            pdf_as_picture: false,
            pdf_picture_dpi: 300.0,
            export_presets: Vec::new(),
        }
    }
}

/// A gap between pages kept to 0..=100 mm (`default` when not a number).
fn gap_or(v: f64, default: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 100.0)
    } else {
        default
    }
}

/// What a print layout file starts with, so another JSON file is not
/// taken for one (#1796).
pub const LAYOUT_FILE_FORMAT: &str = "tracedraw-print-layout";

/// A named print layout (#1796): the imposition, the sheet, the gaps
/// and margins, the booklet's binding, the bleed and the printers'
/// marks; what Print and Print Preview save as a preset or a file and
/// load again. Values read from a file are kept in range on loading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutPreset {
    pub name: String,
    /// 0 as in the document, 1 several pages per sheet, 2 booklet,
    /// 3 repeat on the sheet.
    pub layout_kind: usize,
    pub cols: u32,
    pub rows: u32,
    pub page_order: usize,
    /// The pages run again until the sheet is full (#4806).
    #[serde(default)]
    pub repeat_sequence: bool,
    /// The sheet by name: "fit" (fitted to the pages), "custom", or a
    /// paper size's name ("A4"); `sheet_size` is the Custom size.
    pub sheet: String,
    pub sheet_size: tracedraw_core::geometry::Size,
    pub landscape: bool,
    pub stretch_fit: bool,
    pub keep_size: bool,
    pub back_side: bool,
    pub gutter: f64,
    pub gutter_y: f64,
    /// Left, right, top, bottom, mm.
    pub margins: [f64; 4],
    pub booklet_binding: usize,
    pub signature_sheets: u32,
    /// Booklet pages per sheet side: 0 two, 1 four, 2 eight (#3380).
    #[serde(default)]
    pub booklet_up: usize,
    pub creep: f64,
    pub booklet_gap: f64,
    /// The booklet bound at the top (#4515).
    #[serde(default)]
    pub booklet_top: bool,
    /// The booklet read right to left (#5592).
    #[serde(default)]
    pub booklet_rtl: bool,
    pub bleed: bool,
    pub bleed_limit: f64,
    pub crop_marks: bool,
    pub registration_marks: bool,
    pub color_bars: bool,
    pub densitometer: bool,
    pub page_info: bool,
    pub page_numbers: bool,
    /// The rest of the print settings, so that a preset is a whole print
    /// style; presets and files saved before have none and leave those
    /// settings as they are.
    #[serde(default)]
    pub style: Option<PrintStyle>,
}

/// The print settings a preset keeps besides the layout: the artwork's
/// size and place on the sheet, the copies, the colour output and the
/// file's PostScript level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintStyle {
    pub fit_to_page: bool,
    /// Percent.
    pub scale: f64,
    pub art_offset: (f64, f64),
    pub art_stretch: (f64, f64),
    pub art_rotation: f64,
    pub cell_rotation: Vec<f64>,
    pub cell_order: Vec<usize>,
    /// The sheets' orientation: 0 as the pages are, 1 portrait, 2
    /// landscape (#2795).
    pub orientation: usize,
    pub info_offset: (f64, f64),
    pub copies: u32,
    pub collate: bool,
    pub reverse_order: bool,
    pub separations: bool,
    pub skip_empty_plates: bool,
    pub plate_files: bool,
    pub manual_duplex: bool,
    pub duplex_reverse: bool,
    pub screens: bool,
    pub screen_lpi: f64,
    pub screen_angles: Vec<(String, f64)>,
    pub grayscale: bool,
    pub mirror: bool,
    pub invert: bool,
    pub spot_to_cmyk: bool,
    pub text_black: bool,
    pub overprint_black: bool,
    pub page_background: bool,
    pub as_bitmap: bool,
    pub bitmap_dpi: f64,
    pub ps_level: u8,
    pub tile: bool,
    pub tile_overlap: f64,
    pub tile_marks: bool,
    pub crop_length: f64,
    pub crop_offset: f64,
    pub crop_width: f64,
    pub crop_between: bool,
}

impl Default for PrintStyle {
    fn default() -> Self {
        PrintStyle::from_state(&PrintState::default())
    }
}

impl PrintStyle {
    /// These settings of `st`.
    pub fn from_state(st: &PrintState) -> Self {
        PrintStyle {
            fit_to_page: st.fit_to_page,
            scale: st.scale,
            art_offset: st.art_offset,
            art_stretch: st.art_stretch,
            art_rotation: st.art_rotation,
            cell_rotation: st.cell_rotation.clone(),
            cell_order: st.cell_order.clone(),
            orientation: st.orientation,
            info_offset: st.info_offset,
            copies: st.copies,
            collate: st.collate,
            reverse_order: st.reverse_order,
            separations: st.separations,
            skip_empty_plates: st.skip_empty_plates,
            plate_files: st.plate_files,
            manual_duplex: st.manual_duplex,
            duplex_reverse: st.duplex_reverse,
            screens: st.screens,
            screen_lpi: st.screen_lpi,
            screen_angles: st.screen_angles.clone(),
            grayscale: st.grayscale,
            mirror: st.mirror,
            invert: st.invert,
            spot_to_cmyk: st.spot_to_cmyk,
            text_black: st.text_black,
            overprint_black: st.overprint_black,
            page_background: st.page_background,
            as_bitmap: st.as_bitmap,
            bitmap_dpi: st.bitmap_dpi,
            ps_level: st.ps_level,
            tile: st.tile,
            tile_overlap: st.tile_overlap,
            tile_marks: st.tile_marks,
            crop_length: st.crop_length,
            crop_offset: st.crop_offset,
            crop_width: st.crop_width,
            crop_between: st.crop_between,
        }
    }

    /// Put these settings into `st`, each number kept in its field's
    /// range.
    pub fn apply(&self, st: &mut PrintState) {
        let d = PrintState::default();
        let num = |v: f64, lo: f64, hi: f64, d: f64| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                d
            }
        };
        let pair =
            |v: (f64, f64), lo: f64, hi: f64, d: f64| (num(v.0, lo, hi, d), num(v.1, lo, hi, d));
        st.fit_to_page = self.fit_to_page;
        st.scale = num(self.scale, 1.0, 1000.0, d.scale);
        st.art_offset = pair(self.art_offset, -5000.0, 5000.0, 0.0);
        st.art_stretch = pair(self.art_stretch, 0.01, 10.0, 1.0);
        st.art_rotation = num(self.art_rotation, -360.0, 360.0, 0.0);
        st.cell_rotation = self
            .cell_rotation
            .iter()
            .take(9999)
            .map(|v| num(*v, -360.0, 360.0, 0.0))
            .collect();
        // An arrangement of the places, or none.
        st.cell_order = if self.cell_order.len() <= 9999
            && crate::imposition::place_order(&self.cell_order, self.cell_order.len())
                == self.cell_order
        {
            self.cell_order.clone()
        } else {
            Vec::new()
        };
        st.orientation = self.orientation.min(2);
        st.info_offset = pair(self.info_offset, -5000.0, 5000.0, 0.0);
        st.copies = self.copies.clamp(1, 999);
        st.collate = self.collate;
        st.reverse_order = self.reverse_order;
        st.separations = self.separations;
        st.skip_empty_plates = self.skip_empty_plates;
        st.plate_files = self.plate_files;
        st.manual_duplex = self.manual_duplex;
        st.duplex_reverse = self.duplex_reverse;
        st.screens = self.screens;
        st.screen_lpi = self.screen_lpi;
        st.screen_angles = self.screen_angles.clone();
        st.grayscale = self.grayscale;
        st.mirror = self.mirror;
        st.invert = self.invert;
        st.spot_to_cmyk = self.spot_to_cmyk;
        st.text_black = self.text_black;
        st.overprint_black = self.overprint_black;
        st.page_background = self.page_background;
        st.as_bitmap = self.as_bitmap;
        st.bitmap_dpi = num(self.bitmap_dpi, 36.0, 1200.0, d.bitmap_dpi);
        st.ps_level = self.ps_level.clamp(2, 3);
        st.tile = self.tile;
        st.tile_overlap = num(self.tile_overlap, 0.0, 100.0, d.tile_overlap);
        st.tile_marks = self.tile_marks;
        let crop = crate::imposition::CropStyle {
            length: self.crop_length,
            offset: self.crop_offset,
            width: self.crop_width,
            between: self.crop_between,
        }
        .clamped();
        st.crop_length = crop.length;
        st.crop_offset = crop.offset;
        st.crop_width = crop.width;
        st.crop_between = crop.between;
    }
}

impl Default for LayoutPreset {
    fn default() -> Self {
        LayoutPreset::from_state("", &PrintState::default())
    }
}

/// A print layout file: its format, version and layout (#1796).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LayoutFile {
    format: String,
    version: u32,
    layout: LayoutPreset,
}

impl LayoutPreset {
    /// The layout of the Print settings `st`, named `name`.
    pub fn from_state(name: &str, st: &PrintState) -> Self {
        use crate::ui::dialogs::{CUSTOM_SHEET, SHEETS};
        let sheet = if st.sheet == 0 {
            "fit".to_string()
        } else if st.sheet >= CUSTOM_SHEET {
            "custom".to_string()
        } else {
            SHEETS
                .get(st.sheet)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| "fit".into())
        };
        LayoutPreset {
            name: name.to_string(),
            layout_kind: st.layout_kind,
            cols: st.cols,
            rows: st.rows,
            page_order: st.page_order,
            repeat_sequence: st.repeat_sequence,
            sheet,
            sheet_size: st.custom_sheet,
            landscape: st.landscape,
            stretch_fit: st.stretch_fit,
            keep_size: st.keep_size,
            back_side: st.back_side,
            gutter: st.gutter,
            gutter_y: st.gutter_y,
            margins: st.margins,
            booklet_binding: st.booklet_binding,
            signature_sheets: st.signature_sheets,
            booklet_up: st.booklet_up,
            creep: st.creep,
            booklet_gap: st.booklet_gap,
            booklet_top: st.booklet_top,
            booklet_rtl: st.booklet_rtl,
            bleed: st.bleed,
            bleed_limit: st.bleed_limit,
            crop_marks: st.crop_marks,
            registration_marks: st.registration_marks,
            color_bars: st.color_bars,
            densitometer: st.densitometer,
            page_info: st.page_info,
            page_numbers: st.page_numbers,
            style: Some(PrintStyle::from_state(st)),
        }
    }

    /// Put the layout into the Print settings `st`, each value kept in
    /// the range its field allows; the preset becomes the chosen one.
    pub fn apply(&self, st: &mut PrintState) {
        use crate::ui::dialogs::{CUSTOM_SHEET, SHEETS};
        let num = |v: f64, lo: f64, hi: f64, d: f64| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                d
            }
        };
        let d = PrintState::default();
        st.layout_kind = self.layout_kind.min(3);
        st.cols = self.cols.clamp(1, 99);
        st.rows = self.rows.clamp(1, 99);
        st.page_order = self.page_order.min(3);
        st.repeat_sequence = self.repeat_sequence;
        let size_ok = |s: tracedraw_core::geometry::Size| {
            s.width.is_finite()
                && s.height.is_finite()
                && (10.0..=5000.0).contains(&s.width)
                && (10.0..=5000.0).contains(&s.height)
        };
        st.sheet = match self.sheet.as_str() {
            "fit" => 0,
            "custom" if size_ok(self.sheet_size) => CUSTOM_SHEET,
            name => SHEETS
                .iter()
                .position(|(n, _)| *n == name)
                .filter(|&i| i > 0)
                .unwrap_or(if size_ok(self.sheet_size) {
                    CUSTOM_SHEET
                } else {
                    0
                }),
        };
        if size_ok(self.sheet_size) {
            st.custom_sheet = self.sheet_size;
        }
        st.landscape = self.landscape;
        st.stretch_fit = self.stretch_fit;
        st.keep_size = self.keep_size;
        st.back_side = self.back_side;
        st.gutter = num(self.gutter, 0.0, 100.0, d.gutter);
        st.gutter_y = num(self.gutter_y, 0.0, 100.0, d.gutter_y);
        for (m, v) in st.margins.iter_mut().zip(self.margins) {
            *m = num(v, 0.0, 200.0, 0.0);
        }
        st.booklet_binding = self.booklet_binding.min(1);
        st.signature_sheets = self.signature_sheets.clamp(1, 32);
        st.booklet_up = self.booklet_up.min(5);
        st.creep = num(self.creep, 0.0, 20.0, 0.0);
        st.booklet_gap = num(self.booklet_gap, 0.0, 100.0, 0.0);
        st.booklet_top = self.booklet_top;
        st.booklet_rtl = self.booklet_rtl;
        st.bleed = self.bleed;
        st.bleed_limit = num(self.bleed_limit, 0.0, 50.0, d.bleed_limit);
        st.crop_marks = self.crop_marks;
        st.registration_marks = self.registration_marks;
        st.color_bars = self.color_bars;
        st.densitometer = self.densitometer;
        st.page_info = self.page_info;
        st.page_numbers = self.page_numbers;
        if let Some(style) = &self.style {
            style.apply(st);
        }
        st.layout_preset = self.name.clone();
    }

    /// The preset as the text of a print layout file.
    pub fn to_file(&self) -> String {
        let file = LayoutFile {
            format: LAYOUT_FILE_FORMAT.into(),
            version: 1,
            layout: self.clone(),
        };
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    /// The preset in the text of a print layout file; `None` for any
    /// other text.
    pub fn from_file(text: &str) -> Option<Self> {
        let file: LayoutFile = serde_json::from_str(text).ok()?;
        (file.format == LAYOUT_FILE_FORMAT).then_some(file.layout)
    }

    /// The same layout as `other`, the names aside; a preset saved
    /// before presets kept the whole style matches on its layout alone.
    pub fn same_layout(&self, other: &LayoutPreset) -> bool {
        let style = |p: &LayoutPreset| {
            if self.style.is_some() {
                p.style.clone()
            } else {
                None
            }
        };
        LayoutPreset {
            name: String::new(),
            style: style(self),
            ..self.clone()
        } == LayoutPreset {
            name: String::new(),
            style: style(other),
            ..other.clone()
        }
    }
}

/// A named set of export choices (#547): the format and its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportPreset {
    pub name: String,
    pub format: usize,
    pub dpi: f64,
    /// ICO side length in pixels.
    pub ico_size: u32,
    pub quality: u8,
    pub transparent: bool,
    pub selection_only: bool,
    pub all_pages: bool,
    pub pdf_standard: usize,
    /// AI: PDF-compatible (0) or classic version 8 (1, #1728).
    pub ai_version: usize,
    pub bleed_mm: f64,
    pub output_condition: String,
    pub webp_lossless: bool,
    pub embed_profile: bool,
    /// TIFF: the compression (#4802).
    #[serde(default = "lzw")]
    pub tiff_compression: usize,
    /// The bitmap size's unit and the scale (#617).
    pub size_unit: usize,
    pub scale: f64,
    /// JPEG and TIFF colour mode (0 RGB, 1 CMYK, 2 Grayscale; #1763);
    /// presets saved before have none and stay RGB.
    pub color_mode: usize,
    /// PLT's choices (#2652): scale, origin at the page's middle,
    /// units per inch, HPGL/2, one pen, curve resolution (mm).
    pub plt_scale: f64,
    pub plt_centre: bool,
    pub plt_units: f64,
    pub plt_hpgl2: bool,
    pub plt_one_pen: bool,
    pub plt_resolution: f64,
    /// SVG's text: as curves, as text, as text with its fonts (#2289).
    pub svg_text: usize,
    /// DXF's drawing unit (#3583); presets saved before have none and
    /// stay in millimetres.
    pub dxf_units: usize,
    /// WMF: dashes as solid lines (#3819).
    pub wmf_solid_dashes: bool,
    /// Bitmaps: anti-aliasing (#3807); presets saved before have none
    /// and keep it on.
    pub anti_alias: bool,
}

impl Default for ExportPreset {
    fn default() -> Self {
        let d = ExportState::default();
        ExportPreset::from_state("", &d)
    }
}

impl ExportPreset {
    /// The preset belongs to the export format `format`: it was saved for
    /// it, or for a format this version does not know, which every format
    /// lists so it can still be deleted (#612).
    pub fn fits(&self, format: usize) -> bool {
        self.fits_only(format) || self.format >= EXPORT_FORMATS.len()
    }

    /// The preset was saved for `format` itself.
    fn fits_only(&self, format: usize) -> bool {
        self.format == format
    }

    /// The choices of the Export dialog as they stand, named `name`.
    pub fn from_state(name: &str, st: &ExportState) -> ExportPreset {
        ExportPreset {
            name: name.trim().to_string(),
            format: st.format,
            dpi: st.dpi,
            ico_size: st.ico_size,
            quality: st.quality,
            transparent: st.transparent,
            selection_only: st.selection_only,
            all_pages: st.all_pages,
            pdf_standard: st.pdf_standard,
            ai_version: st.ai_version,
            bleed_mm: st.bleed_mm,
            output_condition: st.output_condition.clone(),
            webp_lossless: st.webp_lossless,
            embed_profile: st.embed_profile,
            tiff_compression: st.tiff_compression,
            size_unit: st.size_unit,
            scale: st.scale,
            color_mode: st.color_mode,
            plt_scale: st.plt_scale,
            plt_centre: st.plt_centre,
            plt_units: st.plt_units,
            plt_hpgl2: st.plt_hpgl2,
            plt_one_pen: st.plt_one_pen,
            plt_resolution: st.plt_resolution,
            svg_text: st.svg_text,
            dxf_units: st.dxf_units,
            wmf_solid_dashes: st.wmf_solid_dashes,
            anti_alias: st.anti_alias,
        }
    }

    /// Put the preset's choices into the dialog (values out of range
    /// leave the dialog's own).
    pub fn apply(&self, st: &mut ExportState) {
        self.apply_format_options(st);
        st.set_selection_only(self.selection_only);
        st.preset = self.name.clone();
    }

    fn apply_format_options(&self, st: &mut ExportState) {
        if self.format < EXPORT_FORMATS.len() {
            st.format = self.format;
            st.script = None;
        }
        if self.dpi.is_finite() {
            st.dpi = self.dpi.clamp(crate::ui::dialogs::MIN_EXPORT_DPI, 2400.0);
        }
        if ICO_SIZES.contains(&self.ico_size) {
            st.ico_size = self.ico_size;
        }
        st.quality = self.quality.clamp(1, 100);
        st.transparent = self.transparent;
        st.all_pages = self.all_pages;
        if self.pdf_standard < PDF_STANDARDS.len() {
            st.pdf_standard = self.pdf_standard;
        }
        if self.ai_version < AI_VERSIONS.len() {
            st.ai_version = self.ai_version;
        }
        if self.bleed_mm.is_finite() {
            st.bleed_mm = self.bleed_mm.clamp(0.0, 50.0);
        }
        if !self.output_condition.trim().is_empty() {
            st.output_condition = self.output_condition.chars().take(64).collect();
        }
        st.webp_lossless = self.webp_lossless;
        st.embed_profile = self.embed_profile;
        st.tiff_compression = self.tiff_compression.min(crate::export::TIFF_COMPRESSIONS - 1);
        if self.svg_text < crate::ui::dialogs::SVG_TEXT_KEYS.len() {
            st.svg_text = self.svg_text;
        }
        if self.color_mode < EXPORT_COLOR_MODES.len() {
            st.color_mode = self.color_mode;
        }
        if self.dxf_units < crate::ui::dialogs::DXF_UNIT_KEYS.len() {
            st.dxf_units = self.dxf_units;
        }
        st.wmf_solid_dashes = self.wmf_solid_dashes;
        st.anti_alias = self.anti_alias;
        self.apply_plt(st);
        self.apply_size(st);
    }

    /// PLT's choices into the dialog, each brought into its range.
    fn apply_plt(&self, st: &mut ExportState) {
        let o = tracedraw_io::plt::PltOptions {
            scale: self.plt_scale,
            units_per_inch: self.plt_units,
            curve_resolution: self.plt_resolution,
            ..Default::default()
        }
        .sane();
        st.plt_scale = o.scale;
        st.plt_units = o.units_per_inch;
        st.plt_resolution = o.curve_resolution;
        st.plt_centre = self.plt_centre;
        st.plt_hpgl2 = self.plt_hpgl2;
        st.plt_one_pen = self.plt_one_pen;
    }

    /// The bitmap size's unit and scale into the dialog, when usable.
    fn apply_size(&self, st: &mut ExportState) {
        if self.size_unit < EXPORT_SIZE_UNITS.len() {
            st.size_unit = self.size_unit;
        }
        if self.scale.is_finite() && EXPORT_SCALE_RANGE.contains(&self.scale) {
            st.scale = self.scale;
        }
    }

    /// The last export's choices of this format back into the dialog,
    /// which has just been switched to it (#617): like [`Self::apply`],
    /// but the object scope and the preset stay as the dialog has them.
    pub fn recall(&self, st: &mut ExportState) {
        self.apply_format_options(st);
    }
}

/// Keep `st`'s choices as the last export of its format in `list`,
/// replacing the one kept before (#617).
pub fn keep_format_choices(list: &mut Vec<ExportPreset>, st: &ExportState) {
    if st.script.is_some() {
        return;
    }
    let kept = ExportPreset::from_state("", st);
    match list.iter_mut().find(|p| p.format == st.format) {
        Some(p) => *p = kept,
        None => list.push(kept),
    }
}

impl FormatPrefs {
    /// Save the dialog's choices as the preset `name`, replacing one of
    /// that name and format (presets of other formats are left alone,
    /// #612); false for an empty name.
    pub fn save_preset(&mut self, name: &str, st: &ExportState) -> bool {
        let p = ExportPreset::from_state(name, st);
        if p.name.is_empty() {
            return false;
        }
        match self
            .export_presets
            .iter_mut()
            .find(|q| q.name == p.name && q.fits(p.format))
        {
            Some(q) => *q = p,
            None => self.export_presets.push(p),
        }
        true
    }

    /// Rename the preset `from` of the export format `format` to `to`;
    /// false when `to` is empty or taken by another preset of that format.
    pub fn rename_preset(&mut self, from: &str, to: &str, format: usize) -> bool {
        let to = to.trim();
        let Some(i) = self.preset_index(from, format) else {
            return false;
        };
        // A preset of an unknown format shows with every format, so its
        // name must be free in all of them.
        let unknown = !self.export_presets[i].fits_only(format);
        if to.is_empty()
            || (to != from
                && self
                    .export_presets
                    .iter()
                    .any(|q| q.name == to && (unknown || q.fits(format))))
        {
            return false;
        }
        match self.export_presets.get_mut(i) {
            Some(q) => {
                q.name = to.to_string();
                true
            }
            None => false,
        }
    }

    /// Delete the preset `name` of the export format `format`.
    pub fn delete_preset(&mut self, name: &str, format: usize) -> bool {
        match self.preset_index(name, format) {
            Some(i) => {
                self.export_presets.remove(i);
                true
            }
            None => false,
        }
    }

    /// The preset `name` the Export dialog lists for `format`: the one
    /// saved for that format, else one of an unknown format.
    fn preset_index(&self, name: &str, format: usize) -> Option<usize> {
        let at = |exact: bool| {
            self.export_presets.iter().position(|q| {
                q.name == name
                    && if exact {
                        q.fits_only(format)
                    } else {
                        q.fits(format)
                    }
            })
        };
        at(true).or_else(|| at(false))
    }

    /// The Export dialog starting with these choices; values out of range
    /// fall back to the usual ones.
    pub fn state(&self) -> ExportState {
        let d = ExportState::default();
        let format = if self.export_format < EXPORT_FORMATS.len() {
            self.export_format
        } else {
            d.format
        };
        // A remembered export of this format keeps its page choice.
        let last = self
            .export_by_format
            .iter()
            .find(|p| self.remember_last && p.format == format);
        let all_pages = last.map_or(ExportState::pages_by_default(format), |p| p.all_pages);
        let ico_size = last
            .map(|p| p.ico_size)
            .filter(|size| ICO_SIZES.contains(size))
            .unwrap_or(d.ico_size);
        ExportState {
            format,
            all_pages,
            ico_size,
            dpi: if self.export_dpi.is_finite() {
                self.export_dpi
                    .clamp(crate::ui::dialogs::MIN_EXPORT_DPI, 2400.0)
            } else {
                d.dpi
            },
            quality: self.export_quality.clamp(1, 100),
            transparent: self.export_transparent,
            webp_lossless: self.export_webp_lossless,
            embed_profile: self.export_embed_profile,
            tiff_compression: self.export_tiff_compression.min(crate::export::TIFF_COMPRESSIONS - 1),
            pdf_standard: if self.pdf_standard < PDF_STANDARDS.len() {
                self.pdf_standard
            } else {
                0
            },
            output_condition: if self.output_condition.trim().is_empty() {
                d.output_condition.clone()
            } else {
                self.output_condition.chars().take(64).collect()
            },
            bleed_mm: if self.pdf_bleed_mm.is_finite() {
                self.pdf_bleed_mm.clamp(0.0, 50.0)
            } else {
                d.bleed_mm
            },
            // Compress pictures and the target file size start off at
            // each export, whatever the last one used: a compression
            // left on from before shrank the pictures of the next PDF
            // unasked (#4749). Their quality and size are kept.
            pdf_compress: false,
            pdf_quality: self.pdf_quality.clamp(1, 100),
            pdf_target: false,
            pdf_target_mb: if self.pdf_target_mb.is_finite() && self.pdf_target_mb > 0.0 {
                self.pdf_target_mb.min(10_000.0)
            } else {
                d.pdf_target_mb
            },
            pdf_target_kb: self.pdf_target_kb,
            pdf_page: if self.pdf_page < crate::export::PDF_PAGE_SIZES.len() {
                self.pdf_page
            } else {
                0
            },
            pdf_page_mm: {
                let ok = |v: f64| v.is_finite() && (10.0..=5000.0).contains(&v);
                if ok(self.pdf_page_mm.0) && ok(self.pdf_page_mm.1) {
                    self.pdf_page_mm
                } else {
                    d.pdf_page_mm
                }
            },
            remember: self.remember_last,
            size_unit: if self.export_size_unit < EXPORT_SIZE_UNITS.len() {
                self.export_size_unit
            } else {
                d.size_unit
            },
            scale: if self.export_scale.is_finite()
                && EXPORT_SCALE_RANGE.contains(&self.export_scale)
            {
                self.export_scale
            } else {
                d.scale
            },
            color_mode: if self.export_color_mode < EXPORT_COLOR_MODES.len() {
                self.export_color_mode
            } else {
                d.color_mode
            },
            ..d
        }
    }

    /// Keep the choices of an export for the next one (not the presets for
    /// the web and office, which have their own).
    pub fn remember(&mut self, st: &ExportState) {
        self.export_format = st.format;
        self.export_dpi = st.dpi;
        self.export_quality = st.quality;
        self.export_webp_lossless = st.webp_lossless;
        self.export_embed_profile = st.embed_profile;
        self.export_tiff_compression = st.tiff_compression;
        self.export_transparent = st.transparent;
        self.pdf_standard = st.pdf_standard;
        self.output_condition = st.output_condition.clone();
        self.pdf_bleed_mm = st.bleed_mm;
        self.pdf_compress = st.pdf_compress;
        self.pdf_quality = st.pdf_quality;
        self.pdf_target = st.pdf_target;
        self.pdf_target_mb = st.pdf_target_mb;
        self.pdf_target_kb = st.pdf_target_kb;
        self.pdf_page = st.pdf_page;
        self.pdf_page_mm = st.pdf_page_mm;
        self.export_size_unit = st.size_unit;
        self.export_scale = st.scale;
        self.export_color_mode = st.color_mode;
        keep_format_choices(&mut self.export_by_format, st);
    }
}

/// Options > Global > Bitmap Tracing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TracePrefs {
    /// The preset Image > Trace > Automatic uses.
    pub quick_preset: crate::trace::Preset,
    /// Every trace starts with these.
    pub remove_background: bool,
    pub delete_original: bool,
    /// The Trace dialog's "Enlarge small pictures first": a small
    /// picture is traced enlarged (see `upscale.rs`).
    pub enlarge: bool,
}

impl Default for TracePrefs {
    fn default() -> Self {
        // The automatic trace draws the picture as it is in the fewest nodes it
        // can.
        let s = crate::trace::Preset::Optimized.settings();
        TracePrefs {
            quick_preset: crate::trace::Preset::Optimized,
            remove_background: s.removes_background(),
            delete_original: s.delete_original,
            enlarge: false,
        }
    }
}

impl TracePrefs {
    /// The settings of `preset` with the choices every trace starts with.
    pub fn settings(&self, preset: crate::trace::Preset) -> crate::trace::Settings {
        crate::trace::Settings {
            remove: if self.remove_background {
                crate::trace::Remove::Background
            } else {
                crate::trace::Remove::None
            },
            delete_original: self.delete_original,
            ..preset.settings()
        }
    }
}

/// Options > Global > Warnings: the messages that show (each also has
/// "Do not show this message again").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WarningPrefs {
    /// When objects of an opened file could not be read.
    pub unread_objects: bool,
    /// When an opened drawing uses fonts that are not installed: the
    /// plain note naming them.
    pub missing_fonts: bool,
    /// The Missing Fonts dialog (#936) after such a drawing opens, which
    /// asks which installed font draws each missing one. A choice of its
    /// own, so "Do not show this message again" ticked on the plain note
    /// before the dialog existed does not silence the dialog (#1243).
    pub ask_missing_fonts: bool,
    /// Take the automatic font for each missing one without asking
    /// (#3725): the Missing Fonts dialog's choices made at once, as OK
    /// with the automatic fonts would, when every missing family has one.
    pub accept_missing_fonts: bool,
    /// With [`Self::accept_missing_fonts`]: replace the families in the
    /// drawing (saved with it) rather than for this session only.
    pub accept_missing_fonts_keep: bool,
    /// Before an item is taken off the Shelf.
    pub shelf_remove: bool,
    /// The hint to turn on hardware acceleration when the window is
    /// drawn on the CPU and slow while a graphics card is idle
    /// (`ui::gpu_hint`); desktop only.
    pub hardware_acceleration: bool,
    /// Before the image editing mode's Finish puts a picture's layers
    /// together for good (they are kept neither in memory nor in the
    /// file, #4112).
    pub pixel_flatten: bool,
    /// When a Duotone Photoshop file is opened or imported: the status
    /// line says it came in as its grey picture, its inks and their
    /// curves not read (#3025). Off at first.
    pub psd_duotone: bool,
}

impl Default for WarningPrefs {
    fn default() -> Self {
        WarningPrefs {
            unread_objects: true,
            missing_fonts: true,
            ask_missing_fonts: true,
            accept_missing_fonts: false,
            accept_missing_fonts_keep: true,
            shelf_remove: true,
            hardware_acceleration: true,
            pixel_flatten: true,
            psd_duotone: false,
        }
    }
}

/// Options > Tools > Curves: how the Freehand stroke is smoothed, how
/// near an end node a new line must start to continue that curve, and the
/// Pen's preview and automatic adding and deleting of nodes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurvePrefs {
    /// Freehand smoothing, 0 (keeps every wobble) to 100.
    pub smoothing: u32,
    /// Screen pixels within which a new line joins an end node of the
    /// selected curve (and a curve closes on its first node).
    pub join_px: f32,
    /// Pen: a dashed segment runs from the last node to the pointer while
    /// the button is up, showing the next segment before the click.
    pub pen_preview: bool,
    /// Pen: a click on a segment (of the curve being drawn or of the
    /// selected curve) adds a node there, a click on a node deletes it.
    pub pen_auto_add_delete: bool,
    /// 3-Point Curve: a curve whose chord starts away from the selected
    /// curve and ends on one of its end nodes joins it too, as one that
    /// starts there does (#5342). Off at first: only a chord started on
    /// an end node goes on from it.
    pub three_point_join_any_end: bool,
    /// 3-Point Curve: the handles follow the circle through the three
    /// points and the curve passes through the third one, so the bend is
    /// shared evenly along the span (#5381). Off at first: the usual
    /// curve, its bend gathered where the third point is.
    pub three_point_round: bool,
    /// 3-Point Curve: the chord is two clicks instead of a drag, the
    /// third click bends the curve (#6287). Off at first: the chord is
    /// dragged. A drag still draws the chord either way.
    #[serde(default)]
    pub three_point_clicks: bool,
    /// The key held to keep the next segment (and a pulled handle) to
    /// steps of the constrain angle while a curve is drawn.
    #[serde(default)]
    pub constrain_key: ConstrainKey,
    /// Shift keeps the next segment straight (level, upright or at 45
    /// degrees from the last node), and the constrain key steps the angle
    /// only once a base line exists: the curve has a segment already, or
    /// a 3-point tool has its base (#5774). Off at first: the constrain
    /// key alone holds the segment, from the first one on.
    #[serde(default)]
    pub shift_straight: bool,
    /// A graphics tablet's pen: its pressure along a Freehand or Brush
    /// Strokes drag sets the stroke's width (#850). The mouse, and a pen
    /// whose platform gives no pressure, draw an even width either way.
    #[serde(default = "yes")]
    pub pen_pressure: bool,
    /// Android: while a pen touches the screen or hovers over it, the
    /// hand's touches are ignored (palm rejection, #1832, `palm.rs`).
    #[serde(default = "yes")]
    pub pen_ignores_hand: bool,
    /// Freehand corner threshold, 0 (off) to 10 (#1436): a node where
    /// the stroke turns by more than `180 - 12 x` degrees becomes a cusp,
    /// so higher values make more corners.
    #[serde(default)]
    pub corner_threshold: u32,
    /// Freehand straight line threshold, screen pixels, 0 (off) to 10
    /// (#1436): a stretch between two nodes at least 20 pixels long whose
    /// stroke stays this near the line between them becomes a straight
    /// segment, so higher values make more lines.
    #[serde(default)]
    pub straight_threshold: u32,
    /// Freehand: a line of clicks ends at the second click, one straight
    /// segment (#3848). Off at first: each click adds a node and the line
    /// goes on until a double-click, Space or Enter (#2339).
    #[serde(default)]
    pub freehand_click_ends: bool,
    /// Freehand: a stroke from a point of the one selected curve to
    /// another point of it changes that curve between them instead of
    /// drawing a new line (#4852). Off at first.
    #[serde(default)]
    pub freehand_edit_selected: bool,
    /// Freehand, Change selected curve also changes a rectangle, ellipse
    /// or polygon, which becomes a curve in the same step (#5368). Off at
    /// first: only curves are changed.
    #[serde(default)]
    pub freehand_edit_shapes: bool,
    /// Parallel Lines on the curve tools' property bar (#3626): lines
    /// drawn alongside each new curve. Off at first.
    #[serde(default)]
    pub parallel: ParallelLines,
}

/// Lines drawn alongside each curve made with the Freehand, Bezier, Pen,
/// Polyline, 2-Point Line and 3-Point Curve tools (`parallel_lines.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParallelLines {
    pub on: bool,
    /// Lines on each side drawn on, 1 to 10.
    pub count: u32,
    /// The distance from one line to the next, mm.
    pub gap: f64,
    /// Lines on both sides of the curve, else on its left only.
    pub both_sides: bool,
}

impl Default for ParallelLines {
    fn default() -> Self {
        ParallelLines {
            on: false,
            count: 1,
            gap: 5.0,
            both_sides: false,
        }
    }
}

impl ParallelLines {
    /// The distances of the lines from the curve, left positive, nearest
    /// first: none while off.
    pub fn distances(&self) -> Vec<f64> {
        if !self.on || !self.gap.is_finite() || self.gap <= 0.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for k in 1..=self.count.clamp(1, 10) {
            let d = f64::from(k) * self.gap;
            out.push(d);
            if self.both_sides {
                out.push(-d);
            }
        }
        out
    }
}

/// The modifier key that constrains the angle while drawing curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConstrainKey {
    Ctrl,
    #[default]
    Shift,
    Alt,
}

impl ConstrainKey {
    pub const ALL: [ConstrainKey; 3] = [ConstrainKey::Ctrl, ConstrainKey::Shift, ConstrainKey::Alt];

    /// True when this key is among the modifiers held.
    pub fn held(self, mods: &egui::Modifiers) -> bool {
        match self {
            ConstrainKey::Ctrl => mods.ctrl,
            ConstrainKey::Shift => mods.shift,
            ConstrainKey::Alt => mods.alt,
        }
    }

    pub fn i18n_key(self) -> &'static str {
        match self {
            ConstrainKey::Ctrl => "options.key_ctrl",
            ConstrainKey::Shift => "options.key_shift",
            ConstrainKey::Alt => "options.key_alt",
        }
    }
}

impl Default for CurvePrefs {
    fn default() -> Self {
        CurvePrefs {
            smoothing: 50,
            join_px: 5.0,
            pen_preview: true,
            pen_auto_add_delete: true,
            three_point_join_any_end: false,
            three_point_round: false,
            three_point_clicks: false,
            constrain_key: ConstrainKey::Shift,
            shift_straight: false,
            pen_pressure: true,
            pen_ignores_hand: true,
            corner_threshold: 0,
            straight_threshold: 0,
            freehand_click_ends: false,
            freehand_edit_selected: false,
            freehand_edit_shapes: false,
            parallel: ParallelLines::default(),
        }
    }
}

impl CurvePrefs {
    /// The join distance, kept sensible.
    pub fn join_px(&self) -> f64 {
        if self.join_px.is_finite() {
            f64::from(self.join_px.clamp(1.0, 50.0))
        } else {
            5.0
        }
    }

    /// The simplification tolerance of a freehand stroke in screen
    /// pixels: 0.2 at no smoothing, 1.3 at the default 50, then faster
    /// up to 4 at 100, where the stroke is fitted with long smooth
    /// curves (#4068; it stopped at 2.4, still showing the hand's
    /// wobbles at the top of the scale).
    pub fn freehand_tolerance_px(&self) -> f64 {
        let s = f64::from(self.smoothing.min(100));
        if s <= 50.0 {
            0.2 + s / 100.0 * 2.2
        } else {
            1.3 + (s - 50.0) / 50.0 * 2.7
        }
    }

    /// Above 50, how far (screen pixels, the spread of a Gaussian along
    /// the stroke) the drawn points are evened out before the stroke is
    /// fitted: 0 up to 50, 6 at 100 (#4068). `None` when they are not.
    pub fn freehand_presmooth_px(&self) -> Option<f64> {
        let s = f64::from(self.smoothing.min(100));
        (s > 50.0).then(|| (s - 50.0) / 50.0 * 6.0)
    }

    /// The turn, degrees, past which a freehand node is a cusp; `None`
    /// with the corner threshold off.
    pub fn corner_turn_deg(&self) -> Option<f64> {
        match self.corner_threshold.min(10) {
            0 => None,
            t => Some(180.0 - 12.0 * f64::from(t)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Export presets keep the format and its settings under a name;
    /// choosing one puts them back; they can be renamed and deleted, and
    /// last in the preferences (#547).
    #[test]
    fn export_presets_keep_the_colour_mode() {
        // A CMYK JPEG preset comes back CMYK, through the preferences
        // file too (#1763).
        let st = ExportState {
            format: 3,
            color_mode: 1,
            ..ExportState::default()
        };
        let mut prefs = FormatPrefs::default();
        assert!(prefs.save_preset("Print JPEG", &st));
        let json = serde_json::to_string(&prefs).expect("json");
        let back: FormatPrefs = serde_json::from_str(&json).expect("back");
        let mut d = ExportState::default();
        back.export_presets[0].apply(&mut d);
        assert_eq!((d.format, d.color_mode), (3, 1));
        // The last export's colour mode is remembered with the rest.
        prefs.remember(&st);
        assert_eq!(prefs.state().color_mode, 1);
        // Presets and preferences from before have none: RGB, as before;
        // a mode this version does not know is ignored.
        let old: ExportPreset =
            serde_json::from_str(r#"{"name":"x","format":3,"quality":80}"#).expect("old");
        assert_eq!(old.color_mode, 0);
        let mut d = ExportState::default();
        old.apply(&mut d);
        assert_eq!((d.color_mode, d.quality), (0, 80));
        let old: FormatPrefs = serde_json::from_str(r#"{"export_format":3}"#).expect("old");
        assert_eq!(old.state().color_mode, 0);
        let odd = ExportPreset {
            color_mode: 9,
            ..ExportPreset::from_state("y", &st)
        };
        odd.apply(&mut d);
        assert_eq!(d.color_mode, 0);
        assert_eq!(
            d.color_mode_for("jpg"),
            crate::ui::dialogs::ExportColorMode::Rgb
        );
        // Only JPEG and TIFF take a colour mode.
        let cmyk = ExportState {
            color_mode: 1,
            ..ExportState::default()
        };
        assert_eq!(
            cmyk.color_mode_for("tif"),
            crate::ui::dialogs::ExportColorMode::Cmyk
        );
        assert_eq!(
            cmyk.color_mode_for("png"),
            crate::ui::dialogs::ExportColorMode::Rgb
        );
    }

    #[test]
    fn export_presets_save_apply_rename_and_delete() {
        let mut f = FormatPrefs::default();
        let mut st = ExportState {
            format: 6,
            dpi: 96.0,
            quality: 80,
            transparent: false,
            ..Default::default()
        };
        assert!(f.save_preset("WebP Web 80%", &st));
        assert!(!f.save_preset("  ", &st), "a name is needed");
        st.format = 3;
        st.quality = 40;
        assert!(f.save_preset("jpeg web 40%", &st));
        let mut other = ExportState::default();
        f.export_presets[0].apply(&mut other);
        assert_eq!((other.format, other.dpi, other.quality), (6, 96.0, 80));
        assert!(!other.transparent);
        assert_eq!(other.preset, "WebP Web 80%");
        // Saved again under its name: replaced, not doubled.
        st.quality = 45;
        assert!(f.save_preset("jpeg web 40%", &st));
        assert_eq!(f.export_presets.len(), 2);
        assert_eq!(f.export_presets[1].quality, 45);
        // A name is taken only by a preset of the same format.
        assert!(f.save_preset("jpeg other", &st));
        assert!(!f.rename_preset("jpeg web 40%", "jpeg other", 3), "taken");
        assert!(f.delete_preset("jpeg other", 3));
        assert!(f.rename_preset("jpeg web 40%", "JPEG 45", 3));
        let json = serde_json::to_string(&f).expect("json");
        let back: FormatPrefs = serde_json::from_str(&json).expect("back");
        assert_eq!(back.export_presets, f.export_presets);
        assert!(!f.delete_preset("JPEG 45", 6), "another format's");
        assert!(f.delete_preset("JPEG 45", 3));
        assert_eq!(f.export_presets.len(), 1);
        // The same name in two formats: two presets, each saved, renamed
        // and deleted on its own (#612).
        let mut g = FormatPrefs::default();
        let jpeg = ExportState {
            format: 3,
            quality: 70,
            ..Default::default()
        };
        let png = ExportState {
            format: 2,
            dpi: 72.0,
            ..Default::default()
        };
        assert!(g.save_preset("Web", &jpeg));
        assert!(g.save_preset("Web", &png));
        assert_eq!(g.export_presets.len(), 2, "the JPEG one is kept");
        assert_eq!(g.export_presets[0].quality, 70);
        assert!(g.rename_preset("Web", "Web small", 2));
        assert_eq!(g.export_presets[0].name, "Web");
        assert!(g.rename_preset("Web", "Web small", 3), "free in JPEG");
        assert!(g.delete_preset("Web small", 2));
        assert_eq!(g.export_presets.len(), 1);
        assert_eq!(g.export_presets[0].format, 3);
        // A preset of a format this version does not know shows with every
        // format and can be deleted.
        let mut unknown = g.export_presets[0].clone();
        unknown.format = 999;
        unknown.name = "Future".into();
        g.export_presets.push(unknown);
        assert!(g.export_presets[1].fits(2) && g.export_presets[1].fits(3));
        // Its name must be free in every format.
        assert!(!g.rename_preset("Future", "Web small", 2), "a JPEG name");
        // Saving under its name in a format replaces it, as the list shows.
        assert!(g.save_preset("Future", &png));
        assert_eq!(g.export_presets.len(), 2);
        assert_eq!(g.export_presets[1].format, 2);
        assert!(!g.delete_preset("Future", 3), "now a PNG preset");
        assert!(g.delete_preset("Future", 2));
        assert_eq!(g.export_presets.len(), 1);
        // Preferences from before have none.
        let old: FormatPrefs = serde_json::from_str("{}").expect("old");
        assert!(old.export_presets.is_empty());
    }

    /// #4957: with Current page only on, Print starts on the current page.
    #[test]
    fn print_can_start_with_the_current_page_only() {
        let st = PrintPrefs::default().state();
        assert_eq!((st.range, st.all_pages), (0, true));
        let p = PrintPrefs {
            current_page: true,
            ..PrintPrefs::default()
        };
        let st = p.state();
        assert_eq!((st.range, st.all_pages), (1, false));
        let mut app = crate::app::App::headless();
        app.settings.printing.current_page = true;
        app.print();
        let crate::ui::dialogs::Dialog::Print(st) = &app.dialog else {
            panic!("no Print dialog");
        };
        assert_eq!(st.range, 1);
    }

    #[test]
    fn print_preferences_start_the_print_dialog() {
        let mut p = PrintPrefs::default();
        // The defaults change nothing.
        let st = p.state();
        let d = PrintState::default();
        assert_eq!(
            (st.crop_marks, st.sheet, st.gutter),
            (d.crop_marks, d.sheet, d.gutter)
        );
        p.crop_marks = true;
        p.page_info = true;
        p.sheet = 2;
        p.landscape = true;
        p.gutter = 8.0;
        let st = p.state();
        assert!(st.crop_marks && st.page_info && st.landscape);
        assert_eq!((st.sheet, st.gutter, st.copies), (2, 8.0, 1));
        // Nonsense from a file falls back.
        p.sheet = 99;
        p.gutter = f64::NAN;
        let st = p.state();
        assert_eq!((st.sheet, st.gutter), (0, d.gutter));
        // A print remembered.
        let mut q = PrintPrefs::default();
        let printed = PrintState {
            bleed: true,
            color_bars: true,
            sheet: 3,
            ..PrintState::default()
        };
        q.remember(&printed);
        assert!(q.bleed && q.color_bars);
        assert_eq!(q.state().sheet, 3);
    }

    #[test]
    fn format_preferences_start_the_export_dialog() {
        let mut f = FormatPrefs::default();
        let d = ExportState::default();
        let st = f.state();
        assert_eq!(
            (st.format, st.dpi, st.quality),
            (d.format, d.dpi, d.quality)
        );
        f.export_format = 3;
        f.export_dpi = 150.0;
        f.export_quality = 70;
        f.pdf_standard = 2;
        f.output_condition = "GRACoL".into();
        let st = f.state();
        assert_eq!(
            (st.format, st.dpi, st.quality, st.pdf_standard),
            (3, 150.0, 70, 2)
        );
        assert_eq!(st.output_condition, "GRACoL");
        // Out of range values from a file.
        f.export_format = 999;
        f.export_dpi = 1.0e9;
        f.export_quality = 0;
        f.pdf_standard = 9;
        f.output_condition = "  ".into();
        f.pdf_bleed_mm = -3.0;
        let st = f.state();
        assert_eq!(st.format, d.format);
        assert_eq!(st.dpi, 2400.0);
        assert_eq!((st.quality, st.pdf_standard), (1, 0));
        assert_eq!(st.output_condition, d.output_condition);
        assert_eq!(st.bleed_mm, 0.0);
        // An export remembered.
        let mut g = FormatPrefs::default();
        g.remember(&ExportState {
            format: 1,
            pdf_standard: 3,
            ..ExportState::default()
        });
        assert_eq!((g.state().format, g.state().pdf_standard), (1, 3));
    }

    /// PDF and PostScript export every page unless that format was last
    /// exported with the current page alone; other formats start with the
    /// current page (#1161).
    #[test]
    fn pdf_exports_every_page_by_default() {
        use crate::ui::dialogs::EXPORT_FORMATS;
        let at = |ext: &str| EXPORT_FORMATS.iter().position(|f| f.1 == ext).expect(ext);
        let (pdf, png) = (at("pdf"), at("png"));
        assert!(ExportState::pages_by_default(pdf));
        assert!(ExportState::pages_by_default(at("ps")));
        assert!(!ExportState::pages_by_default(png));
        let mut app = crate::app::App::headless();
        app.settings.formats.remember_last = false;
        app.settings.formats.export_format = pdf;
        assert!(app.settings.formats.state().all_pages);
        let mut st = app.settings.formats.state();
        st.remember = true;
        app.recall_export_format(&mut st, png);
        assert!(!st.all_pages);
        app.recall_export_format(&mut st, pdf);
        assert!(st.all_pages);
        // The current page alone, once chosen, is what PDF comes back with.
        st.all_pages = false;
        app.keep_export_choices(&st);
        app.recall_export_format(&mut st, png);
        app.recall_export_format(&mut st, pdf);
        assert!(!st.all_pages);
    }

    #[test]
    fn ico_export_size_is_kept_in_presets_and_remembered_choices() {
        let st = ExportState {
            format: crate::quick_export::format_index("ico"),
            ico_size: 48,
            ..ExportState::default()
        };
        let mut prefs = FormatPrefs::default();
        prefs.remember(&st);
        let json = serde_json::to_string(&prefs).unwrap();
        let saved: FormatPrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(saved.state().ico_size, 48);
        let mut restored = ExportState::default();
        saved.export_by_format[0].apply(&mut restored);
        assert_eq!(restored.ico_size, 48);
        let old: ExportPreset = serde_json::from_str(r#"{"name":"old"}"#).unwrap();
        old.apply(&mut restored);
        assert_eq!(restored.ico_size, crate::ui::dialogs::DEFAULT_ICO_SIZE);
    }

    /// The DXF export's unit is kept in a preset and comes back, and the
    /// export writes it; presets from before and unknown units stay in
    /// millimetres (#3583).
    #[test]
    fn a_preset_keeps_the_dxf_unit() {
        use tracedraw_io::dxf::DxfUnits;
        let st = ExportState {
            dxf_units: 3,
            ..ExportState::default()
        };
        assert_eq!(st.dxf_options().units, DxfUnits::Inches);
        let p = ExportPreset::from_state("inches", &st);
        let json = serde_json::to_string(&p).unwrap();
        let back: ExportPreset = serde_json::from_str(&json).unwrap();
        let mut fresh = ExportState::default();
        back.apply(&mut fresh);
        assert_eq!(fresh.dxf_options().units, DxfUnits::Inches);
        let old: ExportPreset = serde_json::from_str(r#"{"name": "x"}"#).unwrap();
        let mut fresh = ExportState::default();
        old.apply(&mut fresh);
        assert_eq!(fresh.dxf_options().units, DxfUnits::Millimeters);
        let bad = ExportPreset {
            dxf_units: 9,
            ..ExportPreset::default()
        };
        bad.apply(&mut fresh);
        assert_eq!(fresh.dxf_units, 0);
    }

    /// The AI export's kind (PDF-compatible or classic version 8) is
    /// kept in a preset and comes back; an unknown one is ignored (#1728).
    #[test]
    fn a_preset_keeps_the_ai_version() {
        let st = ExportState {
            ai_version: 1,
            ..ExportState::default()
        };
        let p = ExportPreset::from_state("old ai", &st);
        let json = serde_json::to_string(&p).unwrap();
        let back: ExportPreset = serde_json::from_str(&json).unwrap();
        let mut fresh = ExportState::default();
        back.apply(&mut fresh);
        assert!(fresh.classic_ai());
        // Presets saved before the choice existed: PDF-compatible.
        let old: ExportPreset = serde_json::from_str(r#"{"name": "x"}"#).unwrap();
        let mut fresh = ExportState::default();
        old.apply(&mut fresh);
        assert!(!fresh.classic_ai());
        let bad = ExportPreset {
            ai_version: 9,
            ..ExportPreset::default()
        };
        bad.apply(&mut fresh);
        assert_eq!(fresh.ai_version, 0);
    }

    #[test]
    fn applying_a_preset_can_change_the_export_scope() {
        let preset = ExportPreset {
            name: "Selection".into(),
            selection_only: true,
            ..ExportPreset::default()
        };
        let mut st = ExportState {
            all_objects: true,
            ..ExportState::default()
        };

        preset.recall(&mut st);
        assert!(!st.selection_only && st.all_objects);
        assert!(st.preset.is_empty());

        preset.apply(&mut st);
        assert!(st.selection_only && !st.all_objects);
        assert_eq!(st.preset, "Selection");
    }

    /// Choosing a format in the Export dialog brings back how that format
    /// was exported last: in this session, and with Remember the settings
    /// of the last export on, in the next one too (#617).
    #[test]
    fn each_export_format_comes_back_as_it_was_last_exported() {
        let mut app = crate::app::App::headless();
        app.settings.formats.remember_last = false;
        let jpeg = ExportState {
            remember: true,
            format: 3,
            quality: 100,
            dpi: 150.0,
            size_unit: 3,
            scale: 0.5,
            ..ExportState::default()
        };
        app.keep_export_choices(&jpeg);
        let png = ExportState {
            format: 2,
            quality: 60,
            dpi: 72.0,
            size_unit: 0,
            scale: 1.0,
            transparent: false,
            ..jpeg.clone()
        };
        app.keep_export_choices(&png);
        let mut st = ExportState {
            selection_only: true,
            ..png.clone()
        };
        app.recall_export_format(&mut st, 3);
        assert_eq!(
            (st.format, st.quality, st.dpi, st.size_unit, st.scale),
            (3, 100, 150.0, 3, 0.5)
        );
        assert!(
            st.selection_only,
            "Selected only stays as the dialog has it"
        );
        app.recall_export_format(&mut st, 2);
        assert_eq!((st.format, st.quality, st.dpi), (2, 60, 72.0));
        assert!(!st.transparent);
        // A format not exported yet keeps the dialog's choices.
        app.recall_export_format(&mut st, 5);
        assert_eq!((st.format, st.quality, st.dpi), (5, 60, 72.0));
        assert!(
            app.settings.formats.export_by_format.is_empty(),
            "Remember off"
        );
        // With Remember on the next session gets them too.
        app.settings.formats.remember_last = true;
        app.keep_export_choices(&jpeg);
        let json = serde_json::to_string(&app.settings.formats).expect("json");
        let mut later = crate::app::App::headless();
        later.settings.formats = serde_json::from_str(&json).expect("back");
        let mut st = later.settings.formats.state();
        assert_eq!((st.format, st.size_unit, st.scale), (3, 3, 0.5));
        st.quality = 5;
        later.recall_export_format(&mut st, 2);
        later.recall_export_format(&mut st, 3);
        assert_eq!((st.quality, st.dpi), (100, 150.0));
        // Export for Web keeps to its own choices.
        let mut web = ExportState::web();
        later.recall_export_format(&mut web, 3);
        assert_eq!((web.format, web.quality, web.dpi), (3, 90, 96.0));
        // Preferences from before have no size: as drawn, in pixels.
        let old: ExportPreset = serde_json::from_str(r#"{"name":"x","format":2}"#).expect("old");
        assert_eq!((old.size_unit, old.scale), (0, 1.0));
    }

    #[test]
    fn the_print_range_applied_stays_for_the_session() {
        // #4531: Apply keeps the print range; the next Print dialog starts
        // with it.
        use crate::ui::dialogs::Dialog;
        let mut app = crate::app::App::headless();
        app.print_range_applied = Some((2, "2-3".into(), 1, 4));
        app.print();
        let Dialog::Print(st) = &app.dialog else {
            panic!("print dialog");
        };
        assert_eq!((st.range, st.pages.as_str(), st.parity, st.copies), (2, "2-3", 1, 4));
        assert!(st.all_pages);
    }

    #[test]
    fn the_dialogs_start_with_the_preferences_and_remember() {
        use crate::ui::dialogs::Dialog;
        let mut app = crate::app::App::headless();
        app.settings.printing.crop_marks = true;
        app.print();
        assert!(matches!(&app.dialog, Dialog::Print(st) if st.crop_marks));
        app.settings.formats.export_format = 1;
        app.settings.formats.remember_last = true;
        // The Save dialog first; a name without an extension keeps PDF.
        crate::files::test_save::answer(Some(std::env::temp_dir().join("td-prefs")));
        app.export();
        crate::files::test_save::finish(&mut app);
        assert!(matches!(&app.dialog, Dialog::Export(st) if st.format == 1 && st.remember));
        // The presets for the web and office never overwrite the choices.
        assert!(!ExportState::web().remember && !ExportState::office().remember);
        app.dialog = Dialog::None;
    }

    #[test]
    fn imported_objects_can_go_to_the_middle_of_the_view() {
        let dir = std::env::temp_dir().join(format!("tracedraw-import-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let svg = dir.join("box.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><rect x="0" y="0" width="10" height="10" fill="red"/></svg>"#,
        )
        .expect("svg");
        let mut app = crate::app::App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let count = |app: &crate::app::App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        // As in the file.
        app.import_path(&svg);
        let as_in_file = app.selection_bounds().expect("imported");
        let n = count(&app);
        assert!(n > 0);
        // Centred in the view, in the same undo step as the import.
        app.settings.formats.import_place = ImportPlace::ViewCenter;
        app.import_path(&svg);
        let centred = app.selection_bounds().expect("imported");
        let view = app.view.visible_page_rect(app.canvas_rect).center();
        assert!((centred.center().x - view.x).abs() < 1e-6);
        assert!((centred.center().y - view.y).abs() < 1e-6);
        assert!((centred.width() - as_in_file.width()).abs() < 1e-6);
        app.undo();
        assert_eq!(count(&app), n);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_tells_what_was_left_out_as_the_warnings_say() {
        use crate::ui::dialogs::Dialog;
        let mut app = crate::app::App::headless();
        app.missing_fonts = vec!["Nowhere Sans".into()];
        app.show_open_notes("a.cdr".into(), 3);
        let Dialog::OpenNotes(notes) = &app.dialog else {
            panic!("no message");
        };
        assert_eq!((notes.unread, notes.fonts.len()), (3, 1));
        let text = notes.text();
        assert!(
            text.contains("a.cdr") && text.contains("Nowhere Sans"),
            "{text}"
        );
        // With the font that draws its text in the meantime.
        if let Some(s) = tracedraw_text::fonts().substitute("Nowhere Sans") {
            assert!(text.contains(&format!("Nowhere Sans ({s})")), "{text}");
        }
        // Nothing to say, or the warnings turned off: no message.
        app.dialog = Dialog::None;
        app.missing_fonts.clear();
        app.show_open_notes("b.tdraw".into(), 0);
        assert!(matches!(app.dialog, Dialog::None));
        app.settings.warnings.unread_objects = false;
        app.show_open_notes("c.cdr".into(), 5);
        assert!(matches!(app.dialog, Dialog::None));
        // Another dialog is never replaced.
        app.settings.warnings = WarningPrefs::default();
        app.dialog = Dialog::About;
        app.show_open_notes("d.cdr".into(), 5);
        assert!(matches!(app.dialog, Dialog::About));
    }

    #[test]
    fn the_shelf_asks_before_removing_unless_told_not_to() {
        use crate::ui::dialogs::Dialog;
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 5.0, 5.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        assert!(app.shelf_add_selection());
        let uid = app.shelf.items[0].uid;
        crate::ui::shelf_docker::ask_to_remove(&mut app, uid);
        assert!(matches!(app.dialog, Dialog::ConfirmShelfRemove { .. }));
        assert_eq!(app.shelf.items.len(), 1);
        // Remove, with "Do not ask again".
        if let Dialog::ConfirmShelfRemove { dont_ask, .. } = &mut app.dialog {
            *dont_ask = true;
        }
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![enter],
                ..Default::default()
            },
            |ui| crate::ui::dialogs::show(&mut app, ui.ctx()),
        );
        out.textures_delta.clear();
        assert!(app.shelf.items.is_empty());
        assert!(!app.settings.warnings.shelf_remove);
        // Now it goes at once.
        app.select(vec![id]);
        assert!(app.shelf_add_selection());
        let uid = app.shelf.items[0].uid;
        crate::ui::shelf_docker::ask_to_remove(&mut app, uid);
        assert!(app.shelf.items.is_empty());
        assert!(matches!(app.dialog, Dialog::None));
    }

    #[test]
    fn trace_preferences_apply_to_every_preset() {
        let t = TracePrefs {
            quick_preset: crate::trace::Preset::Logo,
            remove_background: false,
            delete_original: true,
            enlarge: false,
        };
        let s = t.settings(crate::trace::Preset::HighQualityImage);
        let p = crate::trace::Preset::HighQualityImage.settings();
        assert!(s.remove == crate::trace::Remove::None && s.delete_original);
        assert_eq!((s.detail, s.colors), (p.detail, p.colors));
        // Preferences written before these existed read as the defaults.
        let old: crate::settings::Settings = serde_json::from_str("{}").expect("settings");
        assert_eq!(old.tracing, TracePrefs::default());
        assert_eq!(old.warnings, WarningPrefs::default());
        assert!(old.printing.preflight);
        assert_eq!(old.formats.import_place, ImportPlace::AsInFile);
    }
    /// The Custom sheet size and the sheet chosen last; a size too small
    /// to print on falls back to the default (#591).
    #[test]
    fn the_custom_sheet_is_remembered() {
        use crate::ui::dialogs::CUSTOM_SHEET;
        use tracedraw_core::geometry::Size;
        let mut p = PrintPrefs::default();
        let mut st = p.state();
        st.sheet = CUSTOM_SHEET;
        st.custom_sheet = Size::new(320.0, 450.0);
        p.remember(&st);
        let back = p.state();
        assert_eq!(back.custom_sheet, Size::new(320.0, 450.0));
        assert_eq!(
            back.sheet_size_for(Size::new(1.0, 1.0)),
            Some(Size::new(320.0, 450.0))
        );
        p.custom_sheet = Size::new(0.0, 450.0);
        assert_eq!(p.state().custom_sheet, PrintState::default().custom_sheet);
    }

    /// A preset keeps every print setting: the artwork's size and place,
    /// the copies and the colour output come back with the layout.
    #[test]
    fn a_preset_keeps_the_whole_print_style() {
        let st = PrintState {
            separations: true,
            mirror: true,
            invert: true,
            grayscale: true,
            copies: 4,
            collate: false,
            fit_to_page: false,
            scale: 150.0,
            art_offset: (12.0, -3.0),
            art_stretch: (1.5, 0.5),
            art_rotation: 90.0,
            cell_rotation: vec![0.0, 180.0],
            cell_order: vec![2, 0, 1],
            orientation: 2,
            as_bitmap: true,
            bitmap_dpi: 600.0,
            ps_level: 3,
            ..PrintState::default()
        };
        let p = LayoutPreset::from_state("Film", &st);
        let back = LayoutPreset::from_file(&p.to_file()).expect("read back");
        assert_eq!(back, p);
        let mut fresh = PrintState::default();
        back.apply(&mut fresh);
        assert_eq!(PrintStyle::from_state(&fresh), PrintStyle::from_state(&st));
        assert!(back.same_layout(&LayoutPreset::from_state("", &fresh)));
        // A setting changed afterwards: the preset is no longer the one.
        fresh.copies = 5;
        assert!(!back.same_layout(&LayoutPreset::from_state("", &fresh)));
        // Out of range values come back into range.
        let wild = r#"{"format":"tracedraw-print-layout","version":1,"layout":{
            "name":"w","style":{"scale":0.0,"copies":0,"bitmap_dpi":1e9,
            "ps_level":9,"art_stretch":[0.0,99.0],"art_rotation":1000.0,
            "cell_order":[1,1,5]}}}"#;
        let p = LayoutPreset::from_file(wild).expect("a layout");
        let mut st = PrintState::default();
        p.apply(&mut st);
        assert_eq!(st.scale, 1.0);
        assert_eq!(st.copies, 1);
        assert!(st.cell_order.is_empty(), "not an arrangement");
        assert_eq!(st.bitmap_dpi, 1200.0);
        assert_eq!(st.ps_level, 3);
        assert_eq!(st.art_stretch, (0.01, 10.0));
        assert_eq!(st.art_rotation, 360.0);
        // A preset from before keeps its layout only: the colour settings
        // stay, and it still shows chosen.
        let old = r#"{"format":"tracedraw-print-layout","version":1,"layout":{
            "name":"old","cols":2}}"#;
        let p = LayoutPreset::from_file(old).expect("a layout");
        assert!(p.style.is_none());
        let mut st = PrintState {
            separations: true,
            copies: 3,
            ..PrintState::default()
        };
        p.apply(&mut st);
        assert!(st.separations);
        assert_eq!(st.copies, 3);
        assert_eq!(st.cols, 2);
        assert!(p.same_layout(&LayoutPreset::from_state("", &st)));
    }

    /// #1796: a layout saved as a preset or a file and loaded again puts
    /// back the imposition, the sheet, the gaps, the margins and the
    /// marks; another file is refused; values out of range are kept in
    /// range on loading.
    #[test]
    fn layout_presets_round_trip_through_a_file() {
        use crate::ui::dialogs::CUSTOM_SHEET;
        let st = PrintState {
            layout_kind: 1,
            cols: 2,
            rows: 3,
            page_order: 2,
            sheet: 2,
            landscape: true,
            gutter: 4.0,
            gutter_y: 9.0,
            margins: [1.0, 2.0, 3.0, 4.0],
            crop_marks: true,
            bleed: true,
            bleed_limit: 3.0,
            ..PrintState::default()
        };
        let p = LayoutPreset::from_state("ID cards", &st);
        assert_eq!(p.sheet, "A4");
        let text = p.to_file();
        assert!(text.contains(LAYOUT_FILE_FORMAT));
        let back = LayoutPreset::from_file(&text).expect("read back");
        assert_eq!(back, p);
        let mut fresh = PrintState::default();
        back.apply(&mut fresh);
        assert_eq!(LayoutPreset::from_state("ID cards", &fresh), p);
        assert_eq!(fresh.layout_preset, "ID cards");
        assert_eq!((fresh.gutter, fresh.gutter_y), (4.0, 9.0));
        assert_eq!(fresh.page_order, 2);
        assert_eq!(fresh.sheet, 2);
        // Not a layout file.
        assert!(
            LayoutPreset::from_file("{\"format\":\"other\",\"version\":1,\"layout\":{}}").is_none()
        );
        assert!(LayoutPreset::from_file("not json").is_none());
        // Out of range, and a Custom size; a file from before presets
        // kept the whole style leaves the other settings alone.
        let wild = r#"{"format":"tracedraw-print-layout","version":1,"layout":{
            "name":"x","layout_kind":9,"cols":0,"rows":500,"page_order":7,
            "sheet":"custom","sheet_size":{"width":300.0,"height":400.0},
            "gutter":-3.0,"gutter_y":1e9,"margins":[-1.0,999.0,5.0,5.0],
            "signature_sheets":0,"creep":50.0}}"#;
        let w = LayoutPreset::from_file(wild).expect("a layout");
        let mut st = PrintState::default();
        w.apply(&mut st);
        assert_eq!(
            (st.layout_kind, st.cols, st.rows, st.page_order),
            (3, 1, 99, 3)
        );
        assert_eq!(st.sheet, CUSTOM_SHEET);
        assert_eq!(
            st.custom_sheet,
            tracedraw_core::geometry::Size::new(300.0, 400.0)
        );
        assert_eq!((st.gutter, st.gutter_y), (0.0, 100.0));
        assert_eq!(st.margins, [0.0, 200.0, 5.0, 5.0]);
        assert_eq!((st.signature_sheets, st.creep), (1, 20.0));
        // Presets last in the preferences.
        let mut prefs = PrintPrefs::default();
        prefs.layout_presets.push(p.clone());
        let json = serde_json::to_string(&prefs).expect("written");
        let read: PrintPrefs = serde_json::from_str(&json).expect("read");
        assert_eq!(read.layout_presets, vec![p]);
    }

    /// #1795: the row gap is remembered apart from the column gap;
    /// preferences saved before it existed take the column gap for both.
    #[test]
    fn the_row_gap_is_remembered_and_old_preferences_take_the_column_gap() {
        let mut p = PrintPrefs::default();
        let st = PrintState {
            gutter: 3.0,
            gutter_y: 8.0,
            ..PrintState::default()
        };
        p.remember(&st);
        let back = p.state();
        assert_eq!((back.gutter, back.gutter_y), (3.0, 8.0));
        let old: PrintPrefs = serde_json::from_str(r#"{"gutter": 6.0}"#).expect("read");
        assert_eq!(old.gutter_y, None);
        let st = old.state();
        assert_eq!((st.gutter, st.gutter_y), (6.0, 6.0));
    }
}
