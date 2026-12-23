//! Free Font Gallery (#5454, Options > Text, off at first): a window of
//! the Font Manager that lists the families of the free font collection
//! the browser build already offers (`fonts/catalog.json` of TraceDraw's
//! site, see `font_folder`), searched by name; Download fetches a
//! family's files into the kept fonts folder (`gallery/<family>`) and
//! adds them as Add Font does, so they are there at the next start too.
//! Every family of the collection has a free licence (OFL, Apache or
//! UFL), named by the first folder of its paths.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Context, Ui};

use crate::app::App;
use crate::ui::btn_icons::IconUi;
use crate::font_folder::Catalog;
use crate::i18n::{tr, trf};

/// Where the list of families comes from: the catalog TraceDraw's site
/// publishes for the browser build.
pub const CATALOG_URL: &str = "https://tracedraw.github.io/tracedraw/fonts/catalog.json";

/// The most bytes one font file may have (the largest families of the
/// collection have files of about 20 MB).
const FILE_LIMIT: u64 = 64 * 1024 * 1024;

/// What happened to a family's download.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The faces it added.
    Added(usize),
    Failed(String),
}

/// The gallery's window, kept in the application.
#[derive(Default)]
pub struct Gallery {
    pub open: bool,
    search: String,
    catalog: Option<Catalog>,
    loading: Option<Receiver<Result<Catalog, String>>>,
    /// Why the list could not be fetched.
    error: Option<String>,
    jobs: Vec<(String, Receiver<Result<Vec<PathBuf>, String>>)>,
    done: BTreeMap<String, Outcome>,
}

/// The licence of a family's files: the first folder of its paths.
pub fn licence(paths: &[String]) -> &'static str {
    match paths.first().and_then(|p| p.split('/').next()) {
        Some("apache") => "Apache 2.0",
        Some("ufl") => "Ubuntu Font Licence",
        _ => "SIL Open Font License",
    }
}

/// The families whose names hold every word of `search` (any case), in
/// the catalog's order (by name).
pub fn shown<'a>(catalog: &'a Catalog, search: &str) -> Vec<&'a str> {
    let words: Vec<String> = search
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    catalog
        .families
        .keys()
        .filter(|f| {
            let name = f.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .map(String::as_str)
        .collect()
}

/// The folder a family's files go to: `gallery/<family>` in `root`, the
/// name kept to letters, digits, spaces, `-` and `_`.
pub fn family_dir(root: &Path, family: &str) -> PathBuf {
    let name: String = family
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim().trim_start_matches('.');
    root.join("gallery")
        .join(if name.is_empty() { "font" } else { name })
}

/// Fetch each address with `fetch` and keep its bytes in `dir` under the
/// last part of its path (the catalog's paths are plain, so that is a
/// font file name). The files written, or the first failure; a family
/// with no files fails.
pub fn download_into(
    dir: &Path,
    paths: &[String],
    base: &str,
    fetch: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err(tr("font_gallery.no_files"));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for p in paths {
        let name = p.rsplit('/').next().unwrap_or(p);
        let bytes = fetch(&crate::font_folder::catalog_url(base, p))?;
        if bytes.is_empty() {
            return Err(tr("font_gallery.no_files"));
        }
        let path = dir.join(name);
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        out.push(path);
    }
    Ok(out)
}

/// One file's bytes, at most [`FILE_LIMIT`].
#[cfg(not(target_arch = "wasm32"))]
fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    crate::updates::download(url)?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(tr("font_gallery.too_big"));
    }
    Ok(bytes)
}

impl Gallery {
    /// Open the window; the list is fetched the first time.
    pub fn show(&mut self) {
        self.open = true;
        if self.catalog.is_none() && self.loading.is_none() {
            self.fetch_list();
        }
    }

    fn fetch_list(&mut self) {
        self.error = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let got = fetch_bytes(CATALOG_URL).and_then(|b| {
                    let c = crate::font_folder::parse_catalog(&b);
                    if c.families.is_empty() {
                        Err(tr("font_gallery.no_list"))
                    } else {
                        Ok(c)
                    }
                });
                let _ = tx.send(got);
            });
            self.loading = Some(rx);
        }
    }

    /// Start downloading `family` (nothing while it already is).
    fn download(&mut self, family: &str) {
        if self.jobs.iter().any(|(f, _)| f == family) {
            return;
        }
        let Some(catalog) = &self.catalog else {
            return;
        };
        let Some(root) = crate::ui::font_manager::kept_fonts_dir() else {
            self.done
                .insert(family.to_string(), Outcome::Failed(tr("font_gallery.no_folder")));
            return;
        };
        let paths = catalog.families.get(family).cloned().unwrap_or_default();
        let base = catalog.base.clone();
        let dir = family_dir(&root, family);
        self.done.remove(family);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(download_into(&dir, &paths, &base, fetch_bytes));
            });
            self.jobs.push((family.to_string(), rx));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (paths, base, dir);
    }

    /// Take finished work: the list, and downloads, whose files are added
    /// as Add Font adds them. True while something is still coming.
    fn poll(&mut self, app: &mut App) -> bool {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(Ok(c)) => {
                    self.catalog = Some(c);
                    self.loading = None;
                }
                Ok(Err(e)) => {
                    self.error = Some(e);
                    self.loading = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.error = Some(tr("font_gallery.no_list"));
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut finished = Vec::new();
        self.jobs.retain(|(family, rx)| match rx.try_recv() {
            Ok(r) => {
                finished.push((family.clone(), r));
                false
            }
            Err(TryRecvError::Disconnected) => {
                finished.push((family.clone(), Err(tr("font_gallery.no_files"))));
                false
            }
            Err(TryRecvError::Empty) => true,
        });
        for (family, r) in finished {
            let outcome = match r {
                Ok(paths) => {
                    let before = app.font_families.len();
                    crate::ui::font_manager::add_picked_fonts(app, &paths);
                    log::info!(
                        "font gallery: {family}, {} files, {} families before",
                        paths.len(),
                        before
                    );
                    Outcome::Added(paths.len())
                }
                Err(e) => Outcome::Failed(e),
            };
            app.status = match &outcome {
                Outcome::Added(_) => trf("font_gallery.added", &[("family", &family)]),
                Outcome::Failed(e) => {
                    trf("font_gallery.failed", &[("family", &family), ("e", e)])
                }
            };
            self.done.insert(family, outcome);
        }
        self.loading.is_some() || !self.jobs.is_empty()
    }

    /// The window, while open.
    pub fn window(&mut self, app: &mut App, ctx: &Context) {
        if self.poll(app) {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
        if !self.open {
            return;
        }
        let mut open = self.open;
        egui::Window::new(tr("font_gallery.title"))
            .id(egui::Id::new("font_gallery"))
            .order(egui::Order::Foreground)
            .open(&mut open)
            .default_size([360.0, 460.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| self.contents(app, ui));
        self.open = open;
    }

    fn contents(&mut self, app: &mut App, ui: &mut Ui) {
        ui.label(tr("font_gallery.intro"));
        ui.horizontal(|ui| {
            ui.label(tr("font_gallery.search"));
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(tr("font_gallery.search_hint"))
                    .desired_width(f32::INFINITY),
            );
        });
        ui.separator();
        if self.loading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("font_gallery.loading"));
            });
            return;
        }
        if let Some(e) = self.error.clone() {
            ui.label(trf("font_gallery.list_failed", &[("e", &e)]));
            if ui.ibutton("font_gallery.retry").clicked() {
                self.fetch_list();
            }
            return;
        }
        let Some(catalog) = &self.catalog else {
            return;
        };
        let families: Vec<String> = shown(catalog, &self.search)
            .into_iter()
            .map(String::from)
            .collect();
        let licences: Vec<&'static str> = families
            .iter()
            .map(|f| licence(catalog.families.get(f).map(Vec::as_slice).unwrap_or(&[])))
            .collect();
        ui.label(trf(
            "font_gallery.count",
            &[("n", &families.len().to_string())],
        ));
        let row_h = ui.spacing().interact_size.y + 2.0;
        let mut wanted = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, families.len(), |ui, rows| {
                for i in rows {
                    let family = &families[i];
                    ui.horizontal(|ui| {
                        ui.label(family).on_hover_text(licences[i]);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.jobs.iter().any(|(f, _)| f == family) {
                                ui.spinner();
                            } else if app.font_families.iter().any(|f| f == family) {
                                ui.label(tr("font_gallery.installed"));
                            } else {
                                if let Some(Outcome::Failed(e)) = self.done.get(family) {
                                    ui.label("⚠").on_hover_text(e.as_str());
                                }
                                if ui.ibutton("font_gallery.download").clicked() {
                                    wanted = Some(family.clone());
                                }
                            }
                        });
                    });
                }
            });
        if let Some(f) = wanted {
            self.download(&f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let mut families = BTreeMap::new();
        families.insert("Abel".to_string(), vec!["ofl/abel/Abel-Regular.ttf".to_string()]);
        families.insert(
            "Open Sans".to_string(),
            vec!["ofl/opensans/OpenSans[wdth,wght].ttf".to_string()],
        );
        families.insert(
            "Roboto Mono".to_string(),
            vec!["apache/robotomono/RobotoMono[wght].ttf".to_string()],
        );
        Catalog {
            base: format!("{}{}/", crate::font_folder::CATALOG_HOST, "a".repeat(40)),
            families,
        }
    }

    #[test]
    fn the_search_keeps_families_holding_every_word_in_any_case() {
        let c = catalog();
        assert_eq!(shown(&c, ""), vec!["Abel", "Open Sans", "Roboto Mono"]);
        assert_eq!(shown(&c, "SANS"), vec!["Open Sans"]);
        assert_eq!(shown(&c, "mono rob"), vec!["Roboto Mono"]);
        assert!(shown(&c, "serif").is_empty());
    }

    #[test]
    fn the_licence_comes_from_the_first_folder_of_the_paths() {
        let c = catalog();
        assert_eq!(licence(&c.families["Abel"]), "SIL Open Font License");
        assert_eq!(licence(&c.families["Roboto Mono"]), "Apache 2.0");
        assert_eq!(licence(&["ufl/ubuntu/Ubuntu-R.ttf".to_string()]), "Ubuntu Font Licence");
    }

    #[test]
    fn a_family_goes_to_a_folder_of_its_own_with_a_plain_name() {
        let root = Path::new("/kept");
        assert_eq!(
            family_dir(root, "Open Sans"),
            Path::new("/kept/gallery/Open Sans")
        );
        assert_eq!(family_dir(root, "../x"), Path::new("/kept/gallery/___x"));
        assert_eq!(family_dir(root, "/"), Path::new("/kept/gallery/_"));
    }

    #[test]
    fn a_download_keeps_each_file_under_its_name_from_the_escaped_address() {
        let c = catalog();
        let dir = std::env::temp_dir().join(format!("td-gallery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let asked = std::cell::RefCell::new(Vec::new());
        let got = download_into(&dir, &c.families["Open Sans"], &c.base, |url| {
            asked.borrow_mut().push(url.to_string());
            Ok(b"font bytes".to_vec())
        })
        .unwrap();
        assert_eq!(got, vec![dir.join("OpenSans[wdth,wght].ttf")]);
        assert_eq!(std::fs::read(&got[0]).unwrap(), b"font bytes");
        assert!(asked.borrow()[0].ends_with("ofl/opensans/OpenSans%5Bwdth%2Cwght%5D.ttf"));
        let failed = download_into(&dir, &c.families["Abel"], &c.base, |_| Err("offline".into()));
        assert_eq!(failed, Err("offline".to_string()));
        assert!(download_into(&dir, &[], &c.base, |_| Ok(vec![1])).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
