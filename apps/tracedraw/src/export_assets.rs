//! The Export docker: a list of assets (whole pages or groups of chosen
//! objects), each with its own name, file format and resolution, exported
//! together to one folder (in a browser, each one downloaded).

use crate::app::App;
use crate::ui::dialogs::{ExportState, EXPORT_FORMATS};
use std::path::{Path, PathBuf};
use tracedraw_core::{PageId, Rect, ShapeId};

/// What an asset exports.
#[derive(Debug, Clone, PartialEq)]
pub enum AssetSource {
    Page(PageId),
    /// Objects of a page, cropped to their bounds.
    Objects {
        page: PageId,
        shapes: Vec<ShapeId>,
    },
    /// A slice: an area of a page (page millimetres) with everything
    /// that shows in it.
    Area {
        page: PageId,
        rect: tracedraw_core::geometry::Rect,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportAsset {
    pub name: String,
    pub source: AssetSource,
    /// Index into `EXPORT_FORMATS`.
    pub format: usize,
    /// Resolution of raster formats (dpi).
    pub dpi: f64,
    /// JPEG and TIFF colour mode, an index into `EXPORT_COLOR_MODES`
    /// (#1763).
    pub color_mode: usize,
    /// Exported by Export; unticked assets stay in the list.
    pub checked: bool,
}

/// The docker's list and where the files go.
#[derive(Debug, Clone, Default)]
pub struct ExportAssets {
    pub assets: Vec<ExportAsset>,
    pub folder: Option<PathBuf>,
    /// Format, resolution and colour mode new assets start with.
    pub format: usize,
    pub dpi: f64,
    pub color_mode: usize,
    /// The area an asset's "Show it in the drawing" link marks on the
    /// drawing for a moment: its page, its rectangle and when it was
    /// clicked (#6860).
    pub shown: Option<(PageId, Rect, f64)>,
}

/// How long a shown area stays marked on the drawing, in seconds.
pub const SHOWN_AREA_SECS: f64 = 2.5;

impl ExportAssets {
    pub fn new() -> Self {
        ExportAssets {
            assets: Vec::new(),
            folder: None,
            format: EXPORT_FORMATS
                .iter()
                .position(|(_, e)| *e == "png")
                .unwrap_or(0),
            dpi: 150.0,
            color_mode: 0,
            shown: None,
        }
    }
}

/// A file name from an asset name: characters that are not allowed in
/// file names become `_`, and an empty name becomes "asset".
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() {
        "asset".into()
    } else {
        s
    }
}

/// The paths the checked assets are written to: `folder/name.ext`, with
/// " (2)", " (3)" and so on when two assets would share a file.
pub fn target_paths(assets: &[ExportAsset], folder: &Path) -> Vec<(usize, PathBuf)> {
    let mut taken: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (i, a) in assets.iter().enumerate().filter(|(_, a)| a.checked) {
        let ext = EXPORT_FORMATS
            .get(a.format)
            .map(|(_, e)| *e)
            .unwrap_or("png");
        let stem = file_stem(&a.name);
        let mut name = format!("{stem}.{ext}");
        let mut n = 2;
        while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
            name = format!("{stem} ({n}).{ext}");
            n += 1;
        }
        taken.push(name.clone());
        out.push((i, folder.join(name)));
    }
    out
}

/// Where the guidelines cut `area`: its left edge, the vertical
/// guidelines strictly inside it and its right edge, in order, and the
/// same from top to bottom for the horizontal ones (#6570). Hidden and
/// angled guidelines, and ones within a hundredth of a millimetre of an
/// edge or of each other, are left out.
pub fn guide_cuts(
    guides: &[tracedraw_core::document::Guide],
    area: tracedraw_core::geometry::Rect,
) -> (Vec<f64>, Vec<f64>) {
    use tracedraw_core::document::GuideLine;
    const NEAR: f64 = 0.01;
    let mut xs = vec![area.x0, area.x1];
    let mut ys = vec![area.y0, area.y1];
    for g in guides.iter().filter(|g| !g.hidden) {
        let (v, lo, hi, list) = match g.line {
            GuideLine::Vertical { x } => (x, area.x0, area.x1, &mut xs),
            GuideLine::Horizontal { y } => (y, area.y0, area.y1, &mut ys),
            GuideLine::Angled { .. } => continue,
        };
        if v.is_finite() && v > lo + NEAR && v < hi - NEAR {
            list.push(v);
        }
    }
    for list in [&mut xs, &mut ys] {
        list.sort_by(f64::total_cmp);
        list.dedup_by(|a, b| (*a - *b).abs() < NEAR);
    }
    (xs, ys)
}

impl App {
    /// Add every page as an asset (pages already listed are skipped).
    pub fn add_page_assets(&mut self) {
        self.add_page_assets_where(None);
    }

    /// Add only the page being viewed as an asset (#6541), unless it is
    /// listed already.
    pub fn add_current_page_asset(&mut self) {
        let page = self.page;
        self.add_page_assets_where(Some(page));
    }

    /// Add the pages as assets, or only `only` when given.
    fn add_page_assets_where(&mut self, only: Option<PageId>) {
        let pages: Vec<(PageId, String)> = self
            .doc()
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| only.is_none_or(|id| p.id == id))
            .map(|(i, p)| {
                let name = if p.name.trim().is_empty() {
                    crate::i18n::trf("doc.page_n", &[("n", &(i + 1).to_string())])
                } else {
                    p.name.clone()
                };
                (p.id, name)
            })
            .collect();
        let (format, dpi, color_mode) = (
            self.export_assets.format,
            self.export_assets.dpi,
            self.export_assets.color_mode,
        );
        for (id, name) in pages {
            if self
                .export_assets
                .assets
                .iter()
                .any(|a| a.source == AssetSource::Page(id))
            {
                continue;
            }
            self.export_assets.assets.push(ExportAsset {
                name,
                source: AssetSource::Page(id),
                format,
                dpi,
                color_mode,
                checked: true,
            });
        }
    }

    /// Add the selection as one asset, named after the object when there
    /// is one.
    pub fn add_selection_asset(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let shapes = self.selection.clone();
        let name = match shapes.as_slice() {
            [one] => self
                .doc()
                .find_shape(*one)
                .and_then(|s| s.name.clone())
                .unwrap_or_else(|| crate::i18n::tr("export_docker.object")),
            _ => crate::i18n::tr("export_docker.selection"),
        };
        let n = self.export_assets.assets.len() + 1;
        self.export_assets.assets.push(ExportAsset {
            name: format!("{name} {n}"),
            source: AssetSource::Objects {
                page: self.page,
                shapes,
            },
            format: self.export_assets.format,
            dpi: self.export_assets.dpi,
            color_mode: self.export_assets.color_mode,
            checked: true,
        });
    }

    /// Slices from the selection: the box of each selected object, cut
    /// into `rows` x `cols` equal areas, each an asset of its own that
    /// exports everything showing in it (not only the object), named
    /// after the object (or "Slice") with its row and column when cut.
    pub fn add_slice_assets(&mut self, rows: u32, cols: u32) {
        let (rows, cols) = (rows.clamp(1, 50), cols.clamp(1, 50));
        let boxes: Vec<(String, tracedraw_core::geometry::Rect)> = self
            .selected_shapes()
            .iter()
            .map(|s| {
                let name = s
                    .name
                    .clone()
                    .unwrap_or_else(|| crate::i18n::tr("export_docker.slice"));
                (name, self.own_visual_bounds(s))
            })
            .filter(|(_, r)| r.width() > 1e-6 && r.height() > 1e-6)
            .collect();
        for (name, b) in boxes {
            let (w, h) = (b.width() / cols as f64, b.height() / rows as f64);
            for r in 0..rows {
                for c in 0..cols {
                    let rect = tracedraw_core::geometry::Rect::new(
                        b.x0 + c as f64 * w,
                        b.y0 + r as f64 * h,
                        b.x0 + (c + 1) as f64 * w,
                        b.y0 + (r + 1) as f64 * h,
                    );
                    let n = self.export_assets.assets.len() + 1;
                    let label = if rows * cols > 1 {
                        format!("{name} {}-{}", r + 1, c + 1)
                    } else {
                        format!("{name} {n}")
                    };
                    self.export_assets.assets.push(ExportAsset {
                        name: label,
                        source: AssetSource::Area {
                            page: self.page,
                            rect,
                        },
                        format: self.export_assets.format,
                        dpi: self.export_assets.dpi,
                        color_mode: self.export_assets.color_mode,
                        checked: true,
                    });
                }
            }
        }
    }

    /// Add Slices by guidelines (#6570): the area of the selected
    /// objects (the page when nothing is selected) cut where the
    /// horizontal and vertical guidelines shown on the page cross it, each
    /// piece an asset named by its row and column, as a carousel of cards
    /// laid out side by side and exported to one folder. Angled and hidden
    /// guidelines do not cut. With no guideline across the area it is one
    /// slice.
    pub fn add_guide_slice_assets(&mut self) {
        let area = if self.selection.is_empty() {
            self.page_rect()
        } else {
            let shapes = self.selected_shapes();
            let mut b: Option<tracedraw_core::geometry::Rect> = None;
            for s in &shapes {
                let r = self.own_visual_bounds(s);
                b = Some(b.map_or(r, |b| b.union(r)));
            }
            match b {
                Some(b) => b,
                None => return,
            }
        };
        if area.width() <= 1e-6 || area.height() <= 1e-6 {
            return;
        }
        let mut guides = self.page_guides();
        guides.extend(self.other_guides_on_page());
        let (xs, ys) = guide_cuts(&guides, area);
        let name = crate::i18n::tr("export_docker.slice");
        let (rows, cols) = (ys.len() - 1, xs.len() - 1);
        for r in 0..rows {
            for c in 0..cols {
                let rect = tracedraw_core::geometry::Rect::new(xs[c], ys[r], xs[c + 1], ys[r + 1]);
                let n = self.export_assets.assets.len() + 1;
                let label = if rows * cols > 1 {
                    format!("{name} {}-{}", r + 1, c + 1)
                } else {
                    format!("{name} {n}")
                };
                self.export_assets.assets.push(ExportAsset {
                    name: label,
                    source: AssetSource::Area {
                        page: self.page,
                        rect,
                    },
                    format: self.export_assets.format,
                    dpi: self.export_assets.dpi,
                    color_mode: self.export_assets.color_mode,
                    checked: true,
                });
            }
        }
    }

    /// An asset's "Show it in the drawing" link (#6860): its page comes
    /// to the front (the selection stays when it is already there), a
    /// page asset's page whole; objects are selected; an area is brought
    /// into view and marked on the drawing for a moment (`now`, the
    /// interface's clock). An area was only its page, the selection
    /// lost, and nothing showed which part of the page it was.
    pub fn show_export_source(&mut self, source: &AssetSource, now: f64) {
        let page = match source {
            AssetSource::Page(p) => *p,
            AssetSource::Objects { page, .. } | AssetSource::Area { page, .. } => *page,
        };
        if page != self.page {
            if let Some(idx) = self.doc().pages.iter().position(|pg| pg.id == page) {
                self.goto_page(idx);
            }
        }
        match source {
            AssetSource::Page(_) => {}
            AssetSource::Objects { shapes, .. } => self.select(shapes.clone()),
            AssetSource::Area { page, rect } => {
                if self.page != *page {
                    return;
                }
                let screen = self.view.rect_to_screen(*rect);
                if !self.canvas_rect.contains_rect(screen) && self.canvas_rect.width() > 0.0 {
                    let margin = self.fit_margin();
                    let fits = screen.width() + 2.0 * margin <= self.canvas_rect.width()
                        && screen.height() + 2.0 * margin <= self.canvas_rect.height();
                    if fits {
                        // At the zoom in use, the area in the middle.
                        let d = self.canvas_rect.center() - screen.center();
                        self.view.origin += d;
                    } else {
                        self.view.fit_with_margin(*rect, self.canvas_rect, margin);
                    }
                }
                self.export_assets.shown = Some((*page, *rect, now));
            }
        }
    }

    /// Assets whose page or objects are gone are dropped; objects that
    /// went are left out of their asset.
    pub fn prune_export_assets(&mut self) {
        let doc = self.engine.document();
        let pages: Vec<PageId> = doc.pages.iter().map(|p| p.id).collect();
        let mut assets = std::mem::take(&mut self.export_assets.assets);
        assets.retain_mut(|a| match &mut a.source {
            AssetSource::Page(p) => pages.contains(p),
            AssetSource::Objects { page, shapes } => {
                shapes.retain(|id| doc.find_shape(*id).is_some());
                pages.contains(page) && !shapes.is_empty()
            }
            AssetSource::Area { page, .. } => pages.contains(page),
        });
        self.export_assets.assets = assets;
    }

    /// Export every checked asset to `folder`; the number written and the
    /// errors met (asset name and message).
    pub fn export_assets_to(&mut self, folder: &Path) -> (usize, Vec<(String, String)>) {
        self.prune_export_assets();
        let targets = target_paths(&self.export_assets.assets, folder);
        let (page, selection) = (self.page, self.selection.clone());
        let mut written = 0;
        let mut errors = Vec::new();
        for (i, path) in targets {
            let Some(asset) = self.export_assets.assets.get(i).cloned() else {
                continue;
            };
            let mut st = ExportState {
                format: asset.format,
                dpi: asset.dpi.max(crate::ui::dialogs::MIN_EXPORT_DPI),
                color_mode: asset.color_mode,
                ..ExportState::default()
            };
            match &asset.source {
                AssetSource::Page(p) => {
                    self.page = *p;
                    self.selection.clear();
                }
                AssetSource::Objects { page, shapes } => {
                    self.page = *page;
                    self.selection = shapes.clone();
                    st.selection_only = true;
                }
                AssetSource::Area { page, rect } => {
                    self.page = *page;
                    self.selection.clear();
                    st.area = Some(*rect);
                }
            }
            match crate::export::export(self, &path, &st) {
                Ok(_) => written += 1,
                Err(e) => errors.push((asset.name.clone(), e)),
            }
        }
        self.page = page;
        self.selection = selection;
        (written, errors)
    }

    /// The docker's Export button: into the chosen folder (asked for when
    /// none is set yet) on the desktop; in a browser and on Android, where
    /// no folder can be picked, as one zip file, downloaded or saved where
    /// the system's picker says (#1399).
    pub fn export_assets(&mut self) {
        let folder = match crate::files::FolderUse::ExportAssets.action() {
            crate::files::FolderAction::PickFolder(token) => {
                if let Some(folder) = self.export_assets.folder.clone() {
                    self.export_assets_to_folder(folder);
                } else {
                    crate::files::pick_folder_with(token, None, |app, folder| {
                        app.export_assets_to_folder(folder);
                    });
                }
                return;
            }
            crate::files::FolderAction::SaveZip => {
                self.export_assets_through_picker();
                return;
            }
            crate::files::FolderAction::OpenFiles | crate::files::FolderAction::Unavailable(_) => {
                None
            }
        };
        let Some(folder) = folder else { return };
        self.export_assets_to_folder(folder);
    }

    fn export_assets_to_folder(&mut self, folder: PathBuf) {
        self.export_assets.folder = Some(folder.clone());
        let (written, errors) = self.export_assets_to(&folder);
        self.status = export_status(written, &errors);
    }

    /// The name of the zip file of the assets: the drawing's.
    fn export_assets_zip_name(&self) -> String {
        let stem = self
            .file
            .as_ref()
            .and_then(|f| f.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "assets".into());
        crate::files::safe_file_name(&stem)
    }

    /// Every checked asset in one zip file, under a folder called `top`:
    /// the zip's bytes, the number written and the errors met.
    pub fn export_assets_zip(
        &mut self,
        top: &str,
    ) -> Result<(Vec<u8>, usize, Vec<(String, String)>), String> {
        let mut result = (0, Vec::new());
        let zip = crate::files::zip_written(top, |dir| result = self.export_assets_to(dir))?;
        Ok((zip, result.0, result.1))
    }

    /// The assets as one zip file: the save picker (Android) or the
    /// download (browser) names it after the drawing, and it is made and
    /// written once the place is known.
    fn export_assets_through_picker(&mut self) {
        if !self.export_assets.assets.iter().any(|a| a.checked) {
            return;
        }
        let name = self.export_assets_zip_name();
        crate::files::Dialog::new()
            .add_filter("ZIP", &["zip"])
            .set_file_name(format!("{name}.zip"))
            .save_file(self, move |app, path| {
                app.status = match app.export_assets_zip(&name).and_then(|(zip, n, errors)| {
                    crate::files::write(&path, zip)
                        .map(|()| (n, errors))
                        .map_err(|e| e.to_string())
                }) {
                    Ok((n, errors)) => export_status(n, &errors),
                    Err(e) => e,
                };
            });
    }
}

/// The status line after exporting assets: how many were written, or the
/// first error.
fn export_status(written: usize, errors: &[(String, String)]) -> String {
    match errors.first() {
        None => crate::i18n::trf("export_docker.done", &[("n", &written.to_string())]),
        Some((name, e)) => format!("{name}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe_and_never_collide() {
        assert_eq!(file_stem(" Cover: front/back? "), "Cover_ front_back_");
        assert_eq!(file_stem("..."), "asset");
        let a = |name: &str, format: usize, checked: bool| ExportAsset {
            name: name.into(),
            source: AssetSource::Page(PageId(1)),
            format,
            dpi: 72.0,
            color_mode: 0,
            checked,
        };
        let png = EXPORT_FORMATS
            .iter()
            .position(|(_, e)| *e == "png")
            .unwrap();
        let pdf = EXPORT_FORMATS
            .iter()
            .position(|(_, e)| *e == "pdf")
            .unwrap();
        let list = [
            a("Logo", png, true),
            a("logo", png, true),
            a("Logo", pdf, true),
            a("Skipped", png, false),
        ];
        let paths = target_paths(&list, Path::new("out"));
        let names: Vec<String> = paths
            .iter()
            .map(|(_, p)| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["Logo.png", "logo (2).png", "Logo.pdf"]);
        assert_eq!(paths.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1, 2]);
    }

    /// In a browser and on Android (#1399) the checked assets go out as
    /// one zip file named after the drawing, each under its folder.
    #[test]
    fn assets_export_as_one_zip_where_no_folder_can_be_picked() {
        let mut app = App::headless();
        app.add_page();
        let cover = app.doc().pages[0].id;
        app.run(tracedraw_core::Command::RenamePage {
            page: cover,
            name: "Cover".into(),
        });
        app.export_assets = ExportAssets::new();
        app.add_page_assets();
        let svg = EXPORT_FORMATS
            .iter()
            .position(|(_, e)| *e == "svg")
            .unwrap();
        for a in &mut app.export_assets.assets {
            a.format = svg;
        }
        app.export_assets.assets[1].checked = false;
        assert_eq!(app.export_assets_zip_name(), "assets");
        app.file = Some(PathBuf::from("/drawings/Flyer.tdraw"));
        assert_eq!(app.export_assets_zip_name(), "Flyer");
        let (zip, written, errors) = app.export_assets_zip("Flyer").unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(written, 1);
        let archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        let names: Vec<String> = archive
            .file_names()
            .map(|n| n.unwrap().to_string())
            .collect();
        assert_eq!(names, ["Flyer/Cover.svg"]);
        assert_eq!(
            export_status(written, &errors),
            crate::i18n::trf("export_docker.done", &[("n", "1")])
        );
    }

    /// #6541: Add Current Page lists only the page being viewed, once.
    #[test]
    fn add_current_page_lists_only_the_page_in_view() {
        let mut app = App::headless();
        app.add_page();
        let now = app.page;
        app.add_current_page_asset();
        app.add_current_page_asset();
        assert_eq!(app.export_assets.assets.len(), 1);
        assert_eq!(app.export_assets.assets[0].source, AssetSource::Page(now));
        app.add_page_assets();
        assert_eq!(app.export_assets.assets.len(), 2);
    }

    #[test]
    fn pages_and_a_selection_export_together_to_one_folder() {
        let mut app = App::headless();
        let cover = app.page;
        app.add_page();
        app.run(tracedraw_core::Command::RenamePage {
            page: cover,
            name: "Cover".into(),
        });
        app.run(tracedraw_core::Command::RenamePage {
            page: app.page,
            name: "Inside".into(),
        });
        let layer = app.active_layer().expect("a layer");
        let id = app.engine.new_shape_id();
        let mut shape = tracedraw_core::Shape::new(
            id,
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            },
        );
        shape.name = Some("Badge".into());
        app.run(tracedraw_core::Command::AddShape { layer, shape });
        app.select(vec![id]);
        app.export_assets = ExportAssets::new();
        app.add_page_assets();
        app.add_page_assets();
        assert_eq!(app.export_assets.assets.len(), 2, "pages are listed once");
        app.add_selection_asset();
        assert_eq!(app.export_assets.assets[2].name, "Badge 3");
        let svg = EXPORT_FORMATS
            .iter()
            .position(|(_, e)| *e == "svg")
            .unwrap();
        app.export_assets.assets[0].format = svg;
        app.export_assets.assets[1].checked = false;
        let dir = std::env::temp_dir().join(format!("td-assets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (page, sel) = (app.page, app.selection.clone());
        let (written, errors) = app.export_assets_to(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(written, 2);
        assert!(dir.join("Cover.svg").is_file());
        let png = image::open(dir.join("Badge 3.png")).unwrap();
        // The selection asset is cropped to the rectangle: 30 x 20 mm.
        let ratio = png.width() as f64 / png.height() as f64;
        assert!((ratio - 1.5).abs() < 0.05, "{ratio}");
        assert!(!dir.join("Inside.png").exists());
        // A CMYK JPEG asset is written in CMYK; new assets start with
        // the colour mode of the docker's row (#1763).
        app.export_assets.format = EXPORT_FORMATS
            .iter()
            .position(|(_, e)| *e == "jpg")
            .unwrap();
        app.export_assets.color_mode = 1;
        app.export_assets.assets.clear();
        app.add_selection_asset();
        assert_eq!(app.export_assets.assets[0].color_mode, 1);
        let (written, errors) = app.export_assets_to(&dir);
        assert!(errors.is_empty() && written == 1, "{errors:?}");
        let jpg = std::fs::read(dir.join("Badge 1.jpg")).unwrap();
        assert!(jpg.windows(5).any(|w| w == b"Adobe"), "CMYK JPEG");
        app.export_assets.assets[0].color_mode = 0;
        app.export_assets_to(&dir);
        let jpg = std::fs::read(dir.join("Badge 1.jpg")).unwrap();
        assert!(!jpg.windows(5).any(|w| w == b"Adobe"), "RGB JPEG");
        app.select(vec![id]);
        app.add_page_assets();
        // The current page and selection are as they were.
        assert_eq!((app.page, app.selection.clone()), (page, sel));
        // A deleted object drops its asset.
        app.run(tracedraw_core::Command::DeleteShapes { shapes: vec![id] });
        app.prune_export_assets();
        assert_eq!(app.export_assets.assets.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #6860: a slice's "Show it in the drawing" link keeps the object
    /// selected, brings the slice into view and marks it on the drawing;
    /// it went to the page alone, which cleared the selection.
    #[test]
    fn showing_a_slice_keeps_the_selection_and_marks_its_area() {
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(20.0, 20.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        app.select(vec![id]);
        app.export_assets = ExportAssets::new();
        app.add_slice_assets(2, 2);
        let source = app.export_assets.assets[3].source.clone();
        let AssetSource::Area { rect, .. } = source else {
            panic!("an area");
        };
        // The view far from the slice.
        app.view.origin = egui::pos2(-50_000.0, -50_000.0);
        app.show_export_source(&source, 7.0);
        assert_eq!(app.selection, vec![id]);
        let shown = app.view.rect_to_screen(rect);
        assert!(app.canvas_rect.contains_rect(shown), "{shown:?}");
        assert_eq!(app.export_assets.shown, Some((app.page, rect, 7.0)));
    }

    /// Add Slices: each selected object's area cut into the grid, each
    /// piece an asset exporting everything that shows in it (here a red
    /// square under the frame), at the piece's size.
    #[test]
    fn slices_export_the_areas_with_what_shows_in_them() {
        let mut app = App::headless();
        let layer = app.active_layer().expect("a layer");
        let rect = |app: &mut App, r: tracedraw_core::Rect, fill: tracedraw_core::Fill| {
            let id = app.engine.new_shape_id();
            let mut s = tracedraw_core::Shape::new(
                id,
                tracedraw_core::ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = fill;
            s.stroke = None;
            app.run(tracedraw_core::Command::AddShape { layer, shape: s });
            id
        };
        let red = tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(255, 0, 0));
        rect(
            &mut app,
            tracedraw_core::Rect::new(20.0, 20.0, 60.0, 40.0),
            red,
        );
        let frame = rect(
            &mut app,
            tracedraw_core::Rect::new(20.0, 20.0, 60.0, 40.0),
            tracedraw_core::Fill::None,
        );
        app.select(vec![frame]);
        app.export_assets = ExportAssets::new();
        app.add_slice_assets(1, 2);
        let names: Vec<_> = app
            .export_assets
            .assets
            .iter()
            .map(|a| a.name.clone())
            .collect();
        assert_eq!(names, ["Slice 1-1", "Slice 1-2"]);
        let AssetSource::Area { rect: r, .. } = app.export_assets.assets[1].source else {
            panic!("an area");
        };
        assert!(
            (r.x0 - 40.0).abs() < 1e-6 && (r.x1 - 60.0).abs() < 1e-6,
            "{r:?}"
        );
        let dir = std::env::temp_dir().join(format!("td-slices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (written, errors) = app.export_assets_to(&dir);
        assert!(errors.is_empty() && written == 2, "{errors:?}");
        let png = image::open(dir.join("Slice 1-2.png")).unwrap().to_rgba8();
        // 20 x 20 mm, and red: the square under the frame shows in it.
        let ratio = png.width() as f64 / png.height() as f64;
        assert!((ratio - 1.0).abs() < 0.05, "{ratio}");
        let mid = png.get_pixel(png.width() / 2, png.height() / 2);
        assert!(mid[0] > 200 && mid[1] < 60 && mid[3] > 200, "{mid:?}");
        // Nothing selected, nothing is added.
        app.select(Vec::new());
        app.add_slice_assets(2, 2);
        assert_eq!(app.export_assets.assets.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Add Slices by guidelines (#6570): with nothing selected the page
    /// is cut where its vertical and horizontal guidelines cross it, a
    /// hidden or angled one does not cut, and a selection's area is cut
    /// by the guidelines inside it alone.
    #[test]
    fn slices_by_guides_cut_the_page_or_the_selection_at_the_guidelines() {
        use tracedraw_core::document::{Guide, GuideLine};
        let mut app = App::headless();
        let page = app.page_rect();
        let third = page.width() / 3.0;
        app.add_guide(Guide::vertical(third));
        app.add_guide(Guide::vertical(2.0 * third));
        app.add_guide(Guide::horizontal(page.height() / 2.0));
        let mut hidden = Guide::vertical(page.width() * 0.9);
        hidden.hidden = true;
        app.add_guide(hidden);
        app.add_guide(Guide::from(GuideLine::Angled {
            x: 10.0,
            y: 10.0,
            angle: 30.0,
        }));
        app.select(Vec::new());
        app.export_assets = ExportAssets::new();
        app.add_guide_slice_assets();
        let names: Vec<_> = app
            .export_assets
            .assets
            .iter()
            .map(|a| a.name.clone())
            .collect();
        assert_eq!(
            names,
            ["Slice 1-1", "Slice 1-2", "Slice 1-3", "Slice 2-1", "Slice 2-2", "Slice 2-3"]
        );
        let AssetSource::Area { rect: r, .. } = app.export_assets.assets[1].source else {
            panic!("an area");
        };
        assert!((r.x0 - third).abs() < 1e-6 && (r.x1 - 2.0 * third).abs() < 1e-6, "{r:?}");
        assert!(r.y0.abs() < 1e-6 && (r.y1 - page.height() / 2.0).abs() < 1e-6, "{r:?}");
        // A selection lying between the guidelines is one slice.
        let layer = app.active_layer().expect("a layer");
        let id = app.engine.new_shape_id();
        let mut s = tracedraw_core::Shape::new(
            id,
            tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(1.0, 1.0, third - 1.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        s.stroke = None;
        app.run(tracedraw_core::Command::AddShape { layer, shape: s });
        app.select(vec![id]);
        app.export_assets = ExportAssets::new();
        app.add_guide_slice_assets();
        assert_eq!(app.export_assets.assets.len(), 1);
        assert_eq!(app.export_assets.assets[0].name, "Slice 1");
        // The plain Add Slices is as it was: nothing selected, nothing added.
        app.select(Vec::new());
        app.export_assets = ExportAssets::new();
        app.add_slice_assets(2, 2);
        assert!(app.export_assets.assets.is_empty());
        assert!(!App::headless().slice_by_guides, "off unless ticked");
    }
}
