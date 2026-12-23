//! File > Import as Contact Sheet (#4977): many files, pictures or
//! drawings, brought in at once and laid out in a grid on the page, each
//! fitted in its cell with its proportions kept, optionally with its file
//! name under it. For contact sheets, catalogues and proof pages.
//!
//! The files can be every picture and drawing of a folder, its
//! subfolders too; the cells can have a set size and a set number of
//! rows, the files a page cannot hold going on to new pages; each cell
//! can have a frame, and each picture can be made a bitmap (#5063).
//!
//! With "All pages of the active document" (#5234) the cells hold the
//! drawing's own pages instead of files: a copy of each page as it shows
//! (its master layers too, hidden layers left out) on a white page with a
//! thin edge, fitted in its cell, on a new page added after the last one.

use crate::app::App;
use crate::bitmap_modes::{ConvertMode, ConvertOptions};
use crate::i18n::tr;
use crate::import_place::CellJob;
use crate::ui::dialogs::{ok_cancel, window};
use crate::ui::field::NumField;
use crate::ui::tips::RichTip;
use egui::Context;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::{Point, Rect};
use tracedraw_core::style::{Fill, Stroke};
use tracedraw_core::{Color, Command, TextAlign, TextSpan};
use tracedraw_io::pdf_import::ImportedPdf;

/// The dialog's settings, kept for the next sheet. Lengths in mm.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactSheet {
    /// Cells across.
    pub columns: u32,
    /// Rows on each page; 0 follows from the number of files, all on
    /// the page (#5063).
    pub rows: u32,
    /// Room between neighbouring cells.
    pub gap: f64,
    /// Room kept clear along the page's left and right edges.
    pub margin_x: f64,
    /// Room kept clear along the page's top and bottom edges.
    pub margin_y: f64,
    /// Each picture's box; 0 shares the page out (#5063).
    pub thumb_w: f64,
    pub thumb_h: f64,
    /// Each file's name under its picture.
    pub captions: bool,
    /// Size of the names, points.
    pub caption_pt: f64,
    /// The names' font; empty for the font new text takes.
    pub caption_font: String,
    pub caption_color: Color,
    /// Room between a picture and its name.
    pub caption_gap: f64,
    /// A frame around each picture's box, of this colour and width.
    pub frame: bool,
    pub frame_color: Color,
    pub frame_width: f64,
    /// The frame's fill, behind the picture.
    pub frame_fill: Option<Color>,
    /// Every picture and drawing of a chosen folder instead of picked
    /// files, with those of its subfolders.
    pub from_folder: bool,
    pub subfolders: bool,
    /// The pages of the active drawing instead of files (#5234).
    pub doc_pages: bool,
    /// With `doc_pages`: each page's design comes at its own size (its
    /// objects, not scaled to the cell), the cells as large as the
    /// largest design and as many across as the page holds (#5321). Off:
    /// each page is fitted to its cell.
    pub keep_size: bool,
    /// The kinds of file a folder gives, by extension ("cdr; jpg",
    /// "*.cdr;*.jpg"); empty for every kind File > Import reads (#5230).
    pub types: String,
    /// Each name with its folders below the folder all the files share
    /// (#5230).
    pub caption_folders: bool,
    /// Each file's objects made one bitmap of this resolution and mode.
    pub rasterize: bool,
    pub raster_dpi: f64,
    pub raster_mode: ConvertMode,
}

impl Default for ContactSheet {
    fn default() -> Self {
        ContactSheet {
            columns: 4,
            rows: 0,
            gap: 5.0,
            margin_x: 10.0,
            margin_y: 10.0,
            thumb_w: 0.0,
            thumb_h: 0.0,
            captions: true,
            caption_pt: 8.0,
            caption_font: String::new(),
            caption_color: Color::BLACK,
            caption_gap: 1.0,
            frame: false,
            frame_color: Color::BLACK,
            frame_width: Stroke::HAIRLINE,
            frame_fill: None,
            from_folder: false,
            subfolders: false,
            doc_pages: false,
            keep_size: false,
            types: String::new(),
            caption_folders: false,
            rasterize: false,
            raster_dpi: 150.0,
            raster_mode: ConvertMode::Rgb,
        }
    }
}

/// Most cells across, and most rows.
pub const MAX_COLUMNS: u32 = 50;

/// Most files a folder gives one sheet (#6677: 2000 cut a folder of
/// 4176 icons at the 20th page).
pub const MAX_FOLDER_FILES: usize = 20_000;

/// One cell of the sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// The box the picture is fitted in, and its frame.
    pub pic: Rect,
    /// The point the name is centred on.
    pub caption: Point,
    /// The page it is on, counted from the current one.
    pub page: usize,
}

fn fin(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

impl ContactSheet {
    /// For `n` files on pages of bounds `page`: each one's cell (top row
    /// first, left to right; page space has y up). With a set number of
    /// rows, or a set picture height, what a page cannot hold goes on to
    /// the next.
    pub fn cells(&self, n: usize, page: Rect) -> Vec<Cell> {
        if n == 0 {
            return Vec::new();
        }
        let cols = (self.columns.clamp(1, MAX_COLUMNS) as usize).min(n);
        let gap = fin(self.gap);
        let (mx, my) = (fin(self.margin_x), fin(self.margin_y));
        let area = Rect::new(
            page.x0 + mx,
            page.y0 + my,
            (page.x1 - mx).max(page.x0 + mx + 1.0),
            (page.y1 - my).max(page.y0 + my + 1.0),
        );
        let size = fin(self.caption_pt) * 25.4 / 72.0;
        // A line of the name's size and the room above it.
        let band = if self.captions {
            size * 1.25 + fin(self.caption_gap)
        } else {
            0.0
        };
        let (tw, th) = (fin(self.thumb_w), fin(self.thumb_h));
        let rows = if self.rows > 0 {
            self.rows.min(MAX_COLUMNS) as usize
        } else if th > 0.0 {
            (((area.height() + gap) / (th + band + gap)).floor() as usize).max(1)
        } else {
            n.div_ceil(cols)
        };
        let w = if tw > 0.0 {
            tw
        } else {
            ((area.width() - gap * (cols - 1) as f64) / cols as f64).max(0.1)
        };
        let (h, band) = if th > 0.0 {
            (th + band, band)
        } else {
            let h = ((area.height() - gap * (rows - 1) as f64) / rows as f64).max(0.1);
            (h, band.min(h * 0.5))
        };
        let per = cols * rows;
        (0..n)
            .map(|i| {
                let (page, j) = (i / per, i % per);
                let (row, col) = (j / cols, j % cols);
                let x = area.x0 + col as f64 * (w + gap);
                let top = area.y1 - row as f64 * (h + gap);
                let pic = Rect::new(x, top - h + band, x + w, top);
                // The name's baseline under the picture, the room asked
                // for and most of a line below it.
                let base = if self.captions {
                    (pic.y0 - fin(self.caption_gap).min(band) - size * 0.85).max(top - h)
                } else {
                    pic.y0
                };
                Cell {
                    pic,
                    caption: Point::new(x + w / 2.0, base),
                    page,
                }
            })
            .collect()
    }

    /// How each picture is made a bitmap, when it is.
    pub fn convert(&self) -> Option<ConvertOptions> {
        self.rasterize.then(|| ConvertOptions {
            dpi: if self.raster_dpi.is_finite() {
                self.raster_dpi.clamp(36.0, 2400.0)
            } else {
                150.0
            },
            mode: self.raster_mode,
            transparent: false,
            ..Default::default()
        })
    }

    /// The objects a cell has besides its picture: the frame (its fill
    /// behind the picture) and `name` as the caption.
    fn cell_shapes_named(&self, app: &mut App, cell: &Cell, name: &str) -> Vec<Shape> {
        let mut out = Vec::new();
        if self.frame {
            let mut f = Shape::new(
                app.engine.new_shape_id(),
                ShapeKind::Rect {
                    rect: cell.pic,
                    radius: 0.0,
                    corners: None,
                },
            );
            f.fill = self.frame_fill.map_or(Fill::None, Fill::Solid);
            f.stroke = Some(Stroke {
                color: self.frame_color,
                width: fin(self.frame_width).clamp(Stroke::HAIRLINE, 20.0),
                ..Default::default()
            });
            out.push(f);
        }
        if self.captions {
            let pt = self.caption_pt.clamp(2.0, 72.0);
            let font = if self.caption_font.trim().is_empty() {
                app.text_font.clone()
            } else {
                self.caption_font.clone()
            };
            let mut s = Shape::new(
                app.engine.new_shape_id(),
                ShapeKind::Text {
                    spans: vec![TextSpan::new(name.to_string(), font, pt)],
                    origin: cell.caption,
                    frame: None,
                    align: TextAlign::Center,
                    para: Default::default(),
                    on_path: None,
                },
            );
            s.fill = Fill::Solid(self.caption_color);
            s.stroke = None;
            out.push(s);
        }
        out
    }
}

/// `path`'s file name without its folders, for the caption.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The folder every one of `paths` lies in, the deepest such.
fn shared_folder(paths: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let mut base = paths.first()?.parent()?.to_path_buf();
    for p in paths {
        while !p.starts_with(&base) {
            base = base.parent()?.to_path_buf();
        }
    }
    Some(base)
}

/// `path`'s name with its folders below `base` ("trips/rome.jpg").
fn name_below(path: &std::path::Path, base: &std::path::Path) -> String {
    path.strip_prefix(base)
        .map(|r| {
            r.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_else(|_| file_name(path))
}

/// Whether File > Import reads `path`, by its extension.
fn importable(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| crate::app::IMPORT_EXTENSIONS.contains(&e.as_str()))
}

/// The files File > Import reads in `dir`, and in its subfolders when
/// `subfolders` says, sorted by path, at most [`MAX_FOLDER_FILES`].
/// Hidden files and folders are passed over, and so are folders deeper
/// than 16.
#[cfg(test)]
pub fn folder_files(dir: &std::path::Path, subfolders: bool) -> Vec<std::path::PathBuf> {
    folder_files_of(dir, subfolders, "")
}

/// The extensions a list of kinds such as "cdr; jpg" or "*.cdr;*.jpg"
/// names, lower case; empty for any kind.
pub fn type_list(types: &str) -> Vec<String> {
    types
        .split(|c: char| c == ';' || c == ',' || c.is_whitespace())
        .map(|t| t.trim().trim_start_matches('*').trim_start_matches('.').to_ascii_lowercase())
        .filter(|t| !t.is_empty() && t != "*")
        .collect()
}

/// [`folder_files`] of the kinds `types` lists only ([`type_list`]).
pub fn folder_files_of(dir: &std::path::Path, subfolders: bool, types: &str) -> Vec<std::path::PathBuf> {
    let kinds = type_list(types);
    let wanted = |p: &std::path::Path| {
        kinds.is_empty()
            || p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| kinds.contains(&e.to_ascii_lowercase()))
    };
    let mut out = Vec::new();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut todo = vec![(dir.to_path_buf(), 0u32)];
        while let Some((d, depth)) = todo.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if e.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let Ok(kind) = e.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    if subfolders && depth < 16 {
                        todo.push((p, depth + 1));
                    }
                } else if importable(&p) && wanted(&p) {
                    out.push(p);
                }
            }
            if out.len() > MAX_FOLDER_FILES * 4 {
                break;
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (dir, subfolders, &wanted);
    out.sort();
    out.truncate(MAX_FOLDER_FILES);
    out
}

impl App {
    pub fn open_contact_sheet_dialog(&mut self) {
        self.dialog = crate::ui::dialogs::Dialog::ContactSheet(self.last_contact_sheet.clone());
    }

    /// Choose the files, or the folder, then lay them out with `cs`.
    pub fn pick_contact_sheet_files(&mut self, cs: ContactSheet) {
        if cs.from_folder {
            if let crate::files::FolderAction::PickFolder(token) =
                crate::files::FolderUse::ContactSheet.action()
            {
                crate::files::pick_folder_with(token, None, move |app, dir| {
                    let paths = folder_files_of(&dir, cs.subfolders, &cs.types);
                    if paths.is_empty() {
                        app.status = tr("contact_sheet.folder_empty");
                    } else {
                        app.import_contact_sheet(&cs, paths);
                    }
                });
                return;
            }
        }
        crate::files::Dialog::new()
            .add_filter(tr("file.all_importable"), crate::app::IMPORT_EXTENSIONS)
            .add_filter(
                tr("file.images"),
                &[
                    "png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff", "jxl",
                ],
            )
            .set_title(crate::files::Dialog::command_title("menu.file.import_contact_sheet"))
            .pick_files(self, move |app, paths| {
                app.import_contact_sheet(&cs, paths);
            });
    }

    /// Bring `paths` in on the current page in a grid as `cs` says, and on
    /// new pages after it, of its size, for the files it cannot hold: the
    /// pages, frames and names first, as one undo step, then each file
    /// fitted in its cell, one after the other as File > Import brings
    /// several files. All the files' objects are selected at the end. The
    /// number of files.
    pub fn import_contact_sheet(&mut self, cs: &ContactSheet, paths: Vec<std::path::PathBuf>) -> usize {
        self.last_contact_sheet = cs.clone();
        let Some(layer) = self.active_layer() else {
            return 0;
        };
        // A PDF of several pages: a cell for each page (#5511: the
        // pages all came on the file's one cell, on top of each other).
        let entries = self.contact_sheet_entries(paths);
        let paths: Vec<std::path::PathBuf> = entries.iter().map(|e| e.0.clone()).collect();
        let cells = cs.cells(paths.len(), self.page_rect());
        if cells.is_empty() {
            return 0;
        }
        let pages = cells.iter().map(|c| c.page).max().unwrap_or(0);
        let at = self
            .doc()
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .map_or(self.doc().pages.len(), |i| i + 1);
        let mut cmds: Vec<Command> = Vec::new();
        let mut extra: Vec<Vec<Shape>> = vec![Vec::new(); pages];
        let base = cs.caption_folders.then(|| shared_folder(&paths)).flatten();
        for ((p, page), cell) in entries.iter().zip(&cells) {
            let mut name = match &base {
                Some(b) => name_below(p, b),
                None => file_name(p),
            };
            if let Some((_, i)) = page {
                name = format!(
                    "{name} ({})",
                    crate::i18n::trf("doc.page_n", &[("n", &(i + 1).to_string())])
                );
            }
            let shapes = cs.cell_shapes_named(self, cell, &name);
            if cell.page == 0 {
                cmds.extend(shapes.into_iter().map(|shape| Command::AddShape { layer, shape }));
            } else {
                extra[cell.page - 1].extend(shapes);
            }
        }
        let size = self.page_size();
        for (i, shapes) in extra.into_iter().enumerate() {
            cmds.push(Command::InsertPage {
                at: at + i,
                name: None,
                size,
                layer: None,
                shapes,
            });
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Import as Contact Sheet", &cmds) {
                self.status = e.to_string();
                return 0;
            }
        }
        let mut page_ids = vec![self.page];
        page_ids.extend((0..pages).filter_map(|i| self.doc().pages.get(at + i).map(|p| p.id)));
        let rasterize = cs.convert();
        let n = paths.len();
        self.import_cell_jobs = cells
            .iter()
            .zip(entries)
            .map(|(c, (_, pdf_page))| CellJob {
                page: page_ids.get(c.page).copied(),
                rasterize,
                pdf_page,
            })
            .collect();
        self.import_cells = cells.into_iter().map(|c| c.pic).collect();
        self.import_picked_many(paths);
        n
    }
}

impl App {
    /// The contact sheet's cells: each file, or each page of a PDF of
    /// several pages, read here with the import options the preferences
    /// give. A PDF that cannot be read so (a password) keeps one cell
    /// and asks as File > Import does.
    fn contact_sheet_entries(&self, paths: Vec<std::path::PathBuf>) -> Vec<ContactEntry> {
        let mut out = Vec::with_capacity(paths.len());
        for path in paths {
            match self.pdf_of_several_pages(&path) {
                Some(pdf) => {
                    let pdf = std::sync::Arc::new(pdf);
                    for i in 0..pdf.pages.len() {
                        out.push((path.clone(), Some((pdf.clone(), i))));
                    }
                }
                None => out.push((path, None)),
            }
        }
        out
    }

    /// `path` read as a PDF when it is one of more than one page.
    fn pdf_of_several_pages(&self, path: &std::path::Path) -> Option<ImportedPdf> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        if ext != "pdf" && ext != "ai" {
            return None;
        }
        let bytes = crate::files::read(path).ok()?;
        if !tracedraw_io::pdf_import::is_pdf(&bytes) {
            return None;
        }
        let options = self.pdf_options();
        let mut pdf = tracedraw_io::pdf_import::parse_with_options(
            &bytes,
            &mut tracedraw_core::id::IdSource::default(),
            "",
            options,
        )
        .ok()?;
        if pdf.pages.len() < 2 {
            return None;
        }
        if options.text_as_curves {
            crate::ui::pdf_import_dialog::remaining_text_to_curves(&mut pdf.pages);
        }
        Some(pdf)
    }
}

/// A contact sheet's cell: the file, and for a PDF of several pages the
/// file as read and the page.
type ContactEntry = (std::path::PathBuf, Option<(std::sync::Arc<ImportedPdf>, usize)>);

/// A copy of page `idx` of `doc` as it shows, on a white sheet of its
/// size with a thin grey edge, fitted in `cell` with its proportions kept
/// and centred there; none for a page that is not there.
/// The visible objects of page `idx` (not the desktop's).
fn page_objects(app: &App, idx: usize) -> Option<(Rect, Vec<Shape>)> {
    let doc = app.doc();
    let page = doc.pages.get(idx)?;
    let shapes = doc
        .layers_for_page(page.id)
        .ok()?
        .into_iter()
        .filter(|l| l.visible && !l.desktop)
        .flat_map(|l| l.shapes.iter().filter(|s| s.visible).cloned())
        .collect();
    Some((page.rect(), shapes))
}

/// The box of `shapes` on the page.
fn design_box(shapes: &[Shape]) -> Option<Rect> {
    shapes
        .iter()
        .map(Shape::bounds)
        .filter(|r| [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()))
        .reduce(|a, b| a.union(b))
}

/// Page `idx`'s design at its own size, its box centred in `cell`
/// (#5321): its objects only, without the page's sheet.
fn page_design(app: &mut App, idx: usize, cell: Rect) -> Option<Shape> {
    let (_, mut children) = page_objects(app, idx)?;
    let b = design_box(&children)?;
    let kids: Vec<Shape> = children
        .drain(..)
        .map(|c| {
            let id = app.engine.new_shape_id();
            crate::app::reid_pub(c, id, &mut app.engine)
        })
        .collect();
    let mut g = Shape::new(app.engine.new_shape_id(), ShapeKind::Group { children: kids });
    g.fill = Fill::None;
    g.stroke = None;
    g.transform_by(tracedraw_core::geometry::Affine::translate(cell.center() - b.center()));
    Some(g)
}

fn page_thumbnail(
    app: &mut App,
    idx: usize,
    cell: Rect,
) -> Option<Shape> {
    let (pr, mut children) = page_objects(app, idx)?;
    let mut sheet = Shape::new(
        app.engine.new_shape_id(),
        ShapeKind::Rect {
            rect: pr,
            radius: 0.0,
            corners: None,
        },
    );
    sheet.fill = Fill::Solid(Color::WHITE);
    sheet.stroke = Some(Stroke {
        color: Color::rgb8(160, 160, 160),
        width: Stroke::HAIRLINE,
        ..Default::default()
    });
    let mut kids = Vec::with_capacity(children.len() + 1);
    kids.push(sheet);
    for c in children.drain(..) {
        let id = app.engine.new_shape_id();
        kids.push(crate::app::reid_pub(c, id, &mut app.engine));
    }
    let (w, h) = (pr.width(), pr.height());
    if !(w > 1e-9 && h > 1e-9) {
        return None;
    }
    let k = (cell.width() / w).min(cell.height() / h);
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let fit = tracedraw_core::geometry::Affine::translate((
        cell.center().x - pr.center().x * k,
        cell.center().y - pr.center().y * k,
    )) * tracedraw_core::geometry::Affine::scale(k);
    let mut g = Shape::new(app.engine.new_shape_id(), ShapeKind::Group { children: kids });
    g.fill = Fill::None;
    g.stroke = None;
    g.transform_by(fit);
    Some(g)
}

impl App {
    /// Import as Contact Sheet with "All pages of the active document"
    /// (#5234): every page of the drawing laid out as `cs` says on a new
    /// page after the last one (more pages when set rows or sizes cannot
    /// hold them all), with frames and names ("Page n" or the page's
    /// name), one undo step; the new page is shown. The number of pages
    /// laid out.
    pub fn contact_sheet_of_pages(&mut self, cs: &ContactSheet) -> usize {
        self.last_contact_sheet = cs.clone();
        let n = self.doc().pages.len();
        let page = self.page_rect();
        // Keep each design's size (#5321): cells of the largest design,
        // as many across as fit inside the margins.
        let cells = if cs.keep_size {
            let (mut w, mut h) = (0.0f64, 0.0f64);
            for idx in 0..n {
                if let Some(b) = page_objects(self, idx).and_then(|(_, s)| design_box(&s)) {
                    w = w.max(b.width());
                    h = h.max(b.height());
                }
            }
            let mut sized = cs.clone();
            sized.thumb_w = w.max(1.0);
            sized.thumb_h = h.max(1.0);
            let room = page.width() - 2.0 * fin(cs.margin_x) + fin(cs.gap);
            let across = (room / (sized.thumb_w + fin(cs.gap))).floor().max(1.0) as u32;
            sized.columns = across.min(cs.columns.max(1));
            sized.rows = 0;
            sized.cells(n, page)
        } else {
            cs.cells(n, page)
        };
        if cells.is_empty() {
            return 0;
        }
        let sheets = cells.iter().map(|c| c.page).max().unwrap_or(0) + 1;
        let mut shapes: Vec<Vec<Shape>> = vec![Vec::new(); sheets];
        for (idx, cell) in cells.iter().enumerate() {
            let name = self
                .doc()
                .pages
                .get(idx)
                .map(|p| p.name.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| crate::i18n::trf("contact_sheet.page_n", &[("n", &(idx + 1).to_string())]));
            let mut extra = cs.cell_shapes_named(self, cell, &name);
            // The frame's fill goes behind the page, the name in front.
            let frame = cs.frame.then(|| extra.remove(0));
            if let Some(f) = frame {
                shapes[cell.page].push(f);
            }
            let pic = if cs.keep_size {
                page_design(self, idx, cell.pic)
            } else {
                page_thumbnail(self, idx, cell.pic)
            };
            if let Some(t) = pic {
                shapes[cell.page].push(t);
            }
            shapes[cell.page].extend(extra);
        }
        let size = self.page_size();
        let at = self.doc().pages.len();
        let title = crate::i18n::tr("contact_sheet.sheet_page");
        let cmds: Vec<Command> = shapes
            .into_iter()
            .enumerate()
            .map(|(k, shapes)| Command::InsertPage {
                at: at + k,
                name: Some(if sheets > 1 {
                    format!("{title} {}", k + 1)
                } else {
                    title.clone()
                }),
                size,
                layer: None,
                shapes,
            })
            .collect();
        if let Err(e) = self.engine.run_batch("Contact Sheet of Pages", &cmds) {
            self.status = e.to_string();
            return 0;
        }
        self.goto_page(at);
        n
    }
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut ContactSheet, close: &mut bool) {
    let units = app.units;
    window(ctx, tr("contact_sheet.title")).show(ctx, |ui| {
        ui.set_width(340.0);
        let length = |ui: &mut egui::Ui, v: &mut f64, key: &str| {
            let mut u = units.from_mm(*v);
            if ui
                .add(
                    NumField::new(&mut u)
                        .range(0.0..=units.from_mm(1000.0))
                        .speed(0.2)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::keyed(key))
                .changed()
            {
                *v = units.to_mm(u);
            }
        };
        let count = |ui: &mut egui::Ui, v: &mut u32, min: f64, key: &str| {
            let mut n = f64::from(*v);
            if ui
                .add(
                    NumField::new(&mut n)
                        .range(min..=f64::from(MAX_COLUMNS))
                        .speed(1.0)
                        .max_decimals(0),
                )
                .rich_tip(crate::ui::tips::keyed(key))
                .changed()
            {
                *v = n.round().clamp(min, f64::from(MAX_COLUMNS)) as u32;
            }
        };
        ui.checkbox(&mut st.doc_pages, tr("contact_sheet.doc_pages"))
            .rich_tip(crate::ui::tips::keyed("contact_sheet.doc_pages"));
        // Each page's design at its own size (#5321).
        if st.doc_pages {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.checkbox(&mut st.keep_size, tr("contact_sheet.keep_size"))
                    .rich_tip(crate::ui::tips::keyed("contact_sheet.keep_size"));
            });
        }
        ui.add_enabled_ui(!st.doc_pages, |ui| ui.horizontal(|ui| {
            ui.checkbox(&mut st.from_folder, tr("contact_sheet.from_folder"))
                .rich_tip(match crate::files::FolderUse::ContactSheet.tip() {
                    Some(why) => format!("{}\n{}", tr("contact_sheet.from_folder_desc"), tr(why)),
                    None => tr("contact_sheet.from_folder_desc"),
                });
            ui.add_enabled_ui(st.from_folder, |ui| {
                ui.checkbox(&mut st.subfolders, tr("contact_sheet.subfolders"))
                    .rich_tip(crate::ui::tips::keyed("contact_sheet.subfolders"));
            });
        }));
        if st.from_folder && !st.doc_pages {
            ui.horizontal(|ui| {
                ui.label(tr("contact_sheet.types"));
                ui.add(egui::TextEdit::singleline(&mut st.types).desired_width(150.0).hint_text("*.cdr; *.svg; *.jpg"))
                    .rich_tip(crate::ui::tips::keyed("contact_sheet.types"));
            });
        }
        ui.separator();
        egui::Grid::new("contact_sheet").num_columns(2).show(ui, |ui| {
            ui.label(tr("contact_sheet.columns"));
            count(ui, &mut st.columns, 1.0, "contact_sheet.columns");
            ui.end_row();
            ui.label(tr("contact_sheet.rows"));
            count(ui, &mut st.rows, 0.0, "contact_sheet.rows");
            ui.end_row();
            ui.label(tr("contact_sheet.thumb_size"));
            ui.horizontal(|ui| {
                length(ui, &mut st.thumb_w, "contact_sheet.thumb_size");
                ui.label("×");
                length(ui, &mut st.thumb_h, "contact_sheet.thumb_size");
            });
            ui.end_row();
            ui.label(tr("contact_sheet.gap"));
            length(ui, &mut st.gap, "contact_sheet.gap");
            ui.end_row();
            ui.label(tr("contact_sheet.margin_x"));
            length(ui, &mut st.margin_x, "contact_sheet.margin_x");
            ui.end_row();
            ui.label(tr("contact_sheet.margin_y"));
            length(ui, &mut st.margin_y, "contact_sheet.margin_y");
            ui.end_row();
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.frame, tr("contact_sheet.frame"))
                .rich_tip(crate::ui::tips::keyed("contact_sheet.frame"));
            if st.frame {
                crate::ui::color_picker::color_button(ui, &mut st.frame_color);
                length(ui, &mut st.frame_width, "contact_sheet.frame_width");
                let mut filled = st.frame_fill.is_some();
                if ui
                    .checkbox(&mut filled, tr("contact_sheet.frame_fill"))
                    .rich_tip(crate::ui::tips::keyed("contact_sheet.frame_fill"))
                    .changed()
                {
                    st.frame_fill = filled.then_some(Color::WHITE);
                }
                if let Some(c) = st.frame_fill.as_mut() {
                    crate::ui::color_picker::color_button(ui, c);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.captions, tr("contact_sheet.captions"))
                .rich_tip(crate::ui::tips::keyed("contact_sheet.captions"));
            if st.captions {
                ui.add(
                    NumField::new(&mut st.caption_pt)
                        .range(2.0..=72.0)
                        .speed(0.2)
                        .suffix(" pt"),
                )
                .rich_tip(crate::ui::tips::keyed("contact_sheet.caption_size"));
                crate::ui::color_picker::color_button(ui, &mut st.caption_color);
            }
        });
        if st.captions {
            ui.horizontal(|ui| {
                let current = if st.caption_font.is_empty() {
                    app.text_font.clone()
                } else {
                    st.caption_font.clone()
                };
                let (pick, _) =
                    crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("contact_sheet.caption_font"), |ui| {
                        crate::ui::font_list::font_list_live(app, ui, "contact_sheet_font", &current, 170.0)
                    });
                if let Some(p) = pick {
                    st.caption_font = p.family;
                }
                ui.label(tr("contact_sheet.caption_gap"));
                length(ui, &mut st.caption_gap, "contact_sheet.caption_gap");
            });
            if !st.doc_pages {
                ui.checkbox(&mut st.caption_folders, tr("contact_sheet.caption_folders"))
                    .rich_tip(crate::ui::tips::keyed("contact_sheet.caption_folders"));
            }
        }
        ui.add_enabled_ui(!st.doc_pages, |ui| ui.horizontal(|ui| {
            ui.checkbox(&mut st.rasterize, tr("contact_sheet.rasterize"))
                .rich_tip(crate::ui::tips::keyed("contact_sheet.rasterize"));
            if st.rasterize {
                ui.add(
                    NumField::new(&mut st.raster_dpi)
                        .range(36.0..=2400.0)
                        .speed(1.0)
                        .max_decimals(0)
                        .suffix(" dpi"),
                )
                .rich_tip(crate::ui::tips::keyed("contact_sheet.raster_dpi"));
                egui::ComboBox::from_id_salt("contact_sheet_mode")
                    .selected_text(tr(st.raster_mode.key()))
                    .show_ui(ui, |ui| {
                        for m in ConvertMode::ALL {
                            ui.selectable_value(&mut st.raster_mode, m, tr(m.key()));
                        }
                    });
            }
        }));
        ui.add_space(4.0);
        ui.weak(tr("contact_sheet.hint"));
        ui.add_space(6.0);
        if ok_cancel(ui, close) {
            let st = st.clone();
            app.last_contact_sheet = st.clone();
            if st.doc_pages {
                app.contact_sheet_of_pages(&st);
            } else {
                app.pick_contact_sheet_files(st);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_fill_the_page_inside_the_margin_in_reading_order() {
        let cs = ContactSheet {
            columns: 3,
            gap: 10.0,
            captions: false,
            ..Default::default()
        };
        let page = Rect::new(0.0, 0.0, 210.0, 297.0);
        let cells = cs.cells(7, page);
        assert_eq!(cells.len(), 7);
        // Three across, three rows: (210 - 20 - 20) / 3 wide.
        let first = cells[0].pic;
        assert!((first.width() - 170.0 / 3.0).abs() < 1e-9, "{first:?}");
        assert!((first.x0 - 10.0).abs() < 1e-9 && (first.y1 - 287.0).abs() < 1e-9);
        let third = cells[2].pic;
        assert!((third.x1 - 200.0).abs() < 1e-9, "{third:?}");
        // The fourth starts the second row, under the first.
        let fourth = cells[3].pic;
        assert!((fourth.x0 - first.x0).abs() < 1e-9 && fourth.y1 < first.y0);
        let last = cells[6].pic;
        assert!((last.y0 - 10.0).abs() < 1e-9, "{last:?}");
        // Fewer files than columns: as many columns as files.
        let two = cs.cells(2, page);
        assert!((two[1].pic.x1 - 200.0).abs() < 1e-9);
        assert!(cs.cells(0, page).is_empty());
    }

    #[test]
    fn captions_take_a_band_under_each_picture() {
        let cs = ContactSheet::default();
        let page = Rect::new(0.0, 0.0, 210.0, 297.0);
        let with = cs.cells(4, page);
        let without = ContactSheet {
            captions: false,
            ..cs.clone()
        }
        .cells(4, page);
        let (pic, at) = (with[0].pic, with[0].caption);
        let bare = without[0].pic;
        assert!(pic.height() < bare.height());
        assert!((pic.y1 - bare.y1).abs() < 1e-9);
        assert!(at.y < pic.y0 && at.y > bare.y0, "{at:?} {pic:?}");
        assert!((at.x - pic.center().x).abs() < 1e-9);
    }

    /// #5321: with Keep original size, each page's design comes at its
    /// own size (not scaled), inside its cell; off, the same design is
    /// shrunk to fit a cell.
    #[test]
    fn keep_original_size_lays_each_design_unscaled() {
        use tracedraw_core::geometry::Shape as _;
        let mut app = App::headless();
        let size = app.page_size();
        app.run(Command::InsertPage {
            at: 1,
            name: None,
            size,
            layer: None,
            shapes: Vec::new(),
        });
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 90.0, 50.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
        let cs = ContactSheet {
            columns: 4,
            doc_pages: true,
            keep_size: true,
            ..Default::default()
        };
        assert_eq!(app.contact_sheet_of_pages(&cs), 2);
        let sheet = app.doc().pages.last().expect("sheet");
        let groups: Vec<_> = sheet
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .collect();
        assert_eq!(groups.len(), 1, "the empty page has no design");
        let b = groups[0].page_path().bounding_box();
        assert!((b.width() - 80.0).abs() < 0.01 && (b.height() - 40.0).abs() < 0.01, "{b:?}");
        // Fitted (off), four across an A4 page: smaller than 80 mm.
        app.engine.undo().expect("undo");
        let fitted = ContactSheet {
            keep_size: false,
            ..cs
        };
        app.contact_sheet_of_pages(&fitted);
        let sheet = app.doc().pages.last().expect("sheet");
        let g = sheet
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .find(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .expect("group");
        // The whole page, fitted to its cell: not the design's 80 mm.
        assert!((g.page_path().bounding_box().width() - 80.0).abs() > 1.0);
    }

    /// #5234: "All pages of the active document" lays each page out in
    /// its cell, fitted with its proportions kept, named, on a new page
    /// after the last one, as one undo step.
    #[test]
    fn all_pages_of_the_drawing_go_on_one_new_sheet() {
        use tracedraw_core::geometry::Shape as _;
        let mut app = App::headless();
        let size = app.page_size();
        for k in 0..2 {
            app.run(Command::InsertPage {
                at: 1 + k,
                name: None,
                size,
                layer: None,
                shapes: Vec::new(),
            });
        }
        assert_eq!(app.doc().pages.len(), 3);
        // A rectangle on the first page.
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 60.0, 40.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
        let cs = ContactSheet {
            columns: 2,
            doc_pages: true,
            frame: true,
            ..Default::default()
        };
        assert_eq!(app.contact_sheet_of_pages(&cs), 3);
        assert_eq!(app.doc().pages.len(), 4);
        let sheet = &app.doc().pages[3];
        assert_eq!(app.page, sheet.id, "the sheet is shown");
        let shapes: Vec<_> = sheet.layers.iter().flat_map(|l| l.shapes.iter()).collect();
        let groups: Vec<_> = shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .collect();
        assert_eq!(groups.len(), 3);
        let texts = shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .count();
        assert_eq!(texts, 3);
        let cells = cs.cells(3, app.page_rect());
        for (g, c) in groups.iter().zip(&cells) {
            let b = g.page_path().bounding_box();
            assert!(b.x0 >= c.pic.x0 - 0.01 && b.x1 <= c.pic.x1 + 0.01, "{b:?} in {:?}", c.pic);
            assert!(b.y0 >= c.pic.y0 - 0.01 && b.y1 <= c.pic.y1 + 0.01, "{b:?} in {:?}", c.pic);
            // The page's proportions are kept.
            let r = size.width / size.height;
            assert!((b.width() / b.height() - r).abs() < 0.02, "{b:?}");
        }
        // The first page's copy holds its rectangle besides the sheet.
        match &groups[0].kind {
            ShapeKind::Group { children } => assert_eq!(children.len(), 2),
            _ => unreachable!(),
        }
        app.undo();
        assert_eq!(app.doc().pages.len(), 3);
    }

    /// #5230: the kinds of file a folder gives, and names with their
    /// folders below the one the files share.
    #[test]
    fn file_kinds_and_names_with_their_folders() {
        assert_eq!(type_list("*.CDR; *.jpg,svg"), vec!["cdr", "jpg", "svg"]);
        assert!(type_list(" *.* ").is_empty());
        let paths = vec![
            std::path::PathBuf::from("/a/b/x.png"),
            std::path::PathBuf::from("/a/b/c/y.svg"),
        ];
        let base = shared_folder(&paths).expect("base");
        assert_eq!(base, std::path::PathBuf::from("/a/b"));
        assert_eq!(name_below(&paths[1], &base), "c/y.svg");
        assert_eq!(name_below(&paths[0], &base), "x.png");
    }

    #[test]
    fn a_contact_sheet_brings_every_file_into_its_cell_with_its_name() {
        let dir = std::env::temp_dir().join(format!("tracedraw-contact-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut paths = Vec::new();
        for (i, (w, h)) in [(40u32, 20u32), (10, 30), (25, 25)].into_iter().enumerate() {
            let p = dir.join(format!("photo-{i}.png"));
            image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]))
                .save(&p)
                .expect("png");
            paths.push(p);
        }
        let mut app = App::headless();
        app.settings.formats.import_with_cursor = false;
        let cs = ContactSheet {
            columns: 2,
            ..Default::default()
        };
        let cells = cs.cells(3, app.page_rect());
        assert_eq!(app.import_contact_sheet(&cs, paths), 3);
        for _ in 0..10 {
            app.advance_import_queue();
        }
        assert!(app.import_cells.is_empty());
        // Three names and three pictures; each picture inside its cell.
        let layer = app.active_layer().expect("layer");
        let shapes: Vec<Shape> = app
            .doc()
            .pages
            .iter()
            .flat_map(|p| p.layers.iter())
            .filter(|l| l.id == layer)
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        let names: Vec<String> = shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["photo-0.png", "photo-1.png", "photo-2.png"]);
        assert_eq!(app.selection.len(), 3, "the pictures end up selected");
        for (id, cell) in app.selection.clone().into_iter().zip(cells.iter().map(|c| c.pic)) {
            let b = app.doc().shape_on_page(id).expect("picture").bounds();
            let grown = Rect::new(cell.x0 - 1e-6, cell.y0 - 1e-6, cell.x1 + 1e-6, cell.y1 + 1e-6);
            assert!(grown.union(b) == grown, "{b:?} in {cell:?}");
        }
        assert_eq!(app.last_contact_sheet, cs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #5511: a PDF of three pages gives three cells, each page fitted in
    /// its own with its page number in the caption, instead of all three
    /// on the file's one cell.
    #[test]
    fn each_page_of_a_pdf_takes_a_cell() {
        let dir = std::env::temp_dir().join(format!("tracedraw-cs-pdf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let pdf = crate::ui::pdf_pages::tests::three_page_pdf(&dir);
        let mut app = App::headless();
        app.settings.formats.import_with_cursor = false;
        app.settings.formats.pdf_ask_text = false;
        let cs = ContactSheet {
            columns: 2,
            ..Default::default()
        };
        let cells = cs.cells(3, app.page_rect());
        assert_eq!(app.import_contact_sheet(&cs, vec![pdf]), 3);
        for _ in 0..10 {
            app.advance_import_queue();
        }
        assert!(matches!(app.dialog, crate::ui::dialogs::Dialog::None));
        assert!(app.import_cells.is_empty());
        let layer = app.active_layer().expect("layer");
        let shapes: Vec<Shape> = app
            .doc()
            .pages
            .iter()
            .flat_map(|p| p.layers.iter())
            .filter(|l| l.id == layer)
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        let names: Vec<String> = shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names.iter().all(|n| n.starts_with("three.pdf (")), "{names:?}");
        assert_ne!(names[0], names[1]);
        // The pages' objects: one, two and three rectangles, each page's in
        // its own cell.
        let pictures: Vec<&Shape> = shapes
            .iter()
            .filter(|s| !matches!(s.kind, ShapeKind::Text { .. }))
            .collect();
        assert_eq!(pictures.len(), 1 + 2 + 3, "{pictures:?}");
        for (k, s) in pictures.iter().enumerate() {
            let cell = cells[[0, 1, 1, 2, 2, 2][k]].pic;
            let b = s.bounds();
            let grown = Rect::new(cell.x0 - 1e-6, cell.y0 - 1e-6, cell.x1 + 1e-6, cell.y1 + 1e-6);
            assert!(grown.union(b) == grown, "{b:?} in {cell:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Red pictures of the given sizes in a new folder; its path.
    fn photos(tag: &str, sizes: &[(u32, u32)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tracedraw-cs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        for (i, (w, h)) in sizes.iter().enumerate() {
            image::RgbaImage::from_pixel(*w, *h, image::Rgba([200, 30, 30, 255]))
                .save(dir.join(format!("photo-{i}.png")))
                .expect("png");
        }
        dir
    }

    #[test]
    fn a_folder_of_thousands_of_icons_gives_them_all() {
        let dir = std::env::temp_dir().join(format!("td-cs-many-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        for i in 0..4176 {
            std::fs::write(dir.join(format!("icon-{i:05}.svg")), b"<svg/>").expect("svg");
        }
        let all = folder_files_of(&dir, false, "");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(all.len(), 4176);
    }

    #[test]
    fn a_folder_gives_its_pictures_and_those_of_its_subfolders_when_asked() {
        let dir = photos("folder", &[(4, 4), (5, 5)]);
        let sub = dir.join("more");
        std::fs::create_dir_all(&sub).expect("sub");
        image::RgbaImage::from_pixel(3, 3, image::Rgba([0, 0, 0, 255]))
            .save(sub.join("inner.png"))
            .expect("png");
        std::fs::write(dir.join("notes.xyz"), b"not a picture").expect("txt");
        std::fs::write(dir.join(".hidden.png"), b"x").expect("hidden");
        let top = folder_files(&dir, false);
        let names: Vec<String> = top.iter().map(|p| file_name(p)).collect();
        assert_eq!(names, ["photo-0.png", "photo-1.png"]);
        let all = folder_files(&dir, true);
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all.iter().any(|p| p.ends_with("more/inner.png")));
        assert!(folder_files(&dir.join("nowhere"), true).is_empty());
        // Of the kinds asked for only (#5230).
        assert!(folder_files_of(&dir, true, "*.svg").is_empty());
        assert_eq!(folder_files_of(&dir, true, "*.png; *.jpg").len(), 3);
        // A macro's Import reads drawings as well as pictures (#5230).
        std::fs::write(
            dir.join("shape.svg"),
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm"><rect x="1" y="1" width="5" height="5"/><circle cx="12" cy="5" r="3"/></svg>"#,
        )
        .expect("svg");
        let objs = crate::app::App::read_file_objects(&dir.join("shape.svg")).expect("svg read");
        assert_eq!(objs.len(), 2, "{objs:?}");
        let pic = crate::app::App::read_file_objects(&dir.join("photo-0.png")).expect("png read");
        assert!(matches!(pic.as_slice(), [s] if matches!(s.kind, ShapeKind::Bitmap { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_rows_and_sizes_send_what_a_page_cannot_hold_to_the_next() {
        let page = Rect::new(0.0, 0.0, 210.0, 297.0);
        let cs = ContactSheet {
            columns: 2,
            rows: 2,
            captions: false,
            margin_x: 20.0,
            margin_y: 15.0,
            ..Default::default()
        };
        let cells = cs.cells(9, page);
        let pages: Vec<usize> = cells.iter().map(|c| c.page).collect();
        assert_eq!(pages, [0, 0, 0, 0, 1, 1, 1, 1, 2]);
        // The left and right margins differ from the top and bottom ones.
        assert!((cells[0].pic.x0 - 20.0).abs() < 1e-9 && (cells[0].pic.y1 - 282.0).abs() < 1e-9);
        // Each page starts at the top again.
        assert_eq!(cells[4].pic, cells[0].pic);
        // A set size: the box is that size and the rows that fit follow.
        let sized = ContactSheet {
            columns: 3,
            thumb_w: 40.0,
            thumb_h: 30.0,
            gap: 5.0,
            captions: false,
            ..Default::default()
        };
        let cells = sized.cells(30, page);
        assert!((cells[0].pic.width() - 40.0).abs() < 1e-9);
        assert!((cells[0].pic.height() - 30.0).abs() < 1e-9);
        // (277 + 5) / 35 = 8 rows of 3 on the first page.
        assert_eq!(cells.iter().filter(|c| c.page == 0).count(), 24);
        assert_eq!(cells[29].page, 1);
        // The caption's room keeps its distance from the picture.
        let named = ContactSheet {
            caption_gap: 3.0,
            captions: true,
            ..sized.clone()
        };
        named.cells(1, page).iter().for_each(|c| {
            assert!(c.caption.y < c.pic.y0 - 3.0, "{c:?}");
            assert!((c.pic.height() - 30.0).abs() < 1e-9);
        });
    }

    #[test]
    fn frames_names_and_bitmaps_come_with_the_sheet_on_new_pages_too() {
        let dir = photos("pages", &[(40, 20), (10, 30), (25, 25)]);
        let paths = folder_files(&dir, false);
        let mut app = App::headless();
        app.settings.formats.import_with_cursor = false;
        let pages_before = app.doc().pages.len();
        let cs = ContactSheet {
            columns: 1,
            rows: 2,
            frame: true,
            frame_color: Color::rgb8(0, 0, 255),
            frame_fill: Some(Color::WHITE),
            caption_color: Color::rgb8(255, 0, 0),
            rasterize: true,
            raster_dpi: 72.0,
            raster_mode: ConvertMode::Grayscale,
            ..Default::default()
        };
        assert_eq!(app.import_contact_sheet(&cs, paths), 3);
        for _ in 0..10 {
            app.advance_import_queue();
        }
        let doc = app.doc();
        assert_eq!(doc.pages.len(), pages_before + 1, "the third file takes a new page");
        let kinds = |p: &tracedraw_core::document::Page| {
            let shapes: Vec<&Shape> = p.layers.iter().flat_map(|l| l.shapes.iter()).collect();
            let frames = shapes
                .iter()
                .filter(|s| {
                    matches!(s.kind, ShapeKind::Rect { .. })
                        && s.stroke.as_ref().is_some_and(|st| st.color == Color::rgb8(0, 0, 255))
                        && s.fill == Fill::Solid(Color::WHITE)
                })
                .count();
            let names = shapes
                .iter()
                .filter(|s| {
                    matches!(s.kind, ShapeKind::Text { .. })
                        && s.fill == Fill::Solid(Color::rgb8(255, 0, 0))
                })
                .count();
            let bitmaps = shapes
                .iter()
                .filter(|s| matches!(s.kind, ShapeKind::Bitmap { .. }))
                .count();
            (frames, names, bitmaps)
        };
        assert_eq!(kinds(&doc.pages[0]), (2, 2, 2));
        assert_eq!(kinds(&doc.pages[1]), (1, 1, 1));
        // Each picture was made a bitmap at the resolution asked for: a
        // 40 px wide picture fitted in its cell holds fewer pixels at 72 dpi
        // than it would at 300.
        assert!(doc.pages[1]
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .any(|s| matches!(s.kind, ShapeKind::Bitmap { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
