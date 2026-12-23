//! Small pictures of recent drawings for the Welcome Screen: the first
//! page with what lies beside it on the desktop (#2357), at most 160 pixels on its long side, kept as PNG in the
//! preferences folder (`thumbnails/<hash of the path>.png`) when a drawing
//! is opened or saved. The browser keeps no recent drawings, so none are
//! made there.

use crate::app::App;
use std::path::{Path, PathBuf};

/// The long side of a thumbnail, pixels.
const SIZE: f64 = 160.0;

/// Tells the Windows Explorer that the file at `path` changed, so the
/// thumbnail and the Preview Pane of a drawing just saved show what it
/// holds now instead of what it held before (#4455). Nothing elsewhere.
pub fn tell_explorer_changed(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn SHChangeNotify(
                event: i32,
                flags: u32,
                item1: *const std::ffi::c_void,
                item2: *const std::ffi::c_void,
            );
        }
        const SHCNE_UPDATEITEM: i32 = 0x0000_2000;
        const SHCNF_PATHW: u32 = 0x0005;
        const SHCNF_FLUSHNOWAIT: u32 = 0x3000;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a path ending in a nul, read before the call returns.
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                wide.as_ptr().cast(),
                std::ptr::null(),
            );
        }
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// The thumbnail's file name: an FNV-1a hash of the drawing's path, the
/// same from one run to the next.
fn file_name(path: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}.png")
}

fn folder() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("thumbnails"))
}

/// Where the thumbnail of the drawing at `path` is kept.
pub fn thumbnail_path(path: &Path) -> Option<PathBuf> {
    folder().map(|d| d.join(file_name(path)))
}

/// Forget the thumbnail of one drawing (it left the recent list).
pub fn forget(path: &Path) {
    if crate::files::WEB {
        return;
    }
    if let Some(p) = thumbnail_path(path) {
        if crate::files::exists(&p) {
            if let Err(e) = crate::files::remove(&p) {
                log::warn!("could not remove the thumbnail of {}: {e}", path.display());
            }
        }
    }
}

/// Forget every thumbnail (the recent list was cleared).
pub fn clear() {
    if crate::files::WEB {
        return;
    }
    if let Some(dir) = folder() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The first page of the active drawing as a PNG thumbnail, with what
/// lies beside it on the desktop (#2357).
fn first_page_png(app: &App) -> Option<Vec<u8>> {
    page_png(app.doc())
}

/// The first page of `doc` as a PNG thumbnail.
fn page_png(doc: &tracedraw_core::Document) -> Option<Vec<u8>> {
    let page = doc.pages.first()?;
    let pm = tracedraw_render::render_whole_page_image(doc, page.id, SIZE)?;
    // The background is opaque white, so premultiplied data is plain RGBA.
    let img = image::RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec())?;
    crate::bitmap_fx::encode(&img)
}

/// The long side of the picture a saved drawing carries, pixels: the
/// largest thumbnail file managers usually ask for.
const FILE_PICTURE_SIZE: f64 = 256.0;

/// The small picture a saved `.tdraw` file carries at its start for file
/// managers (#1740): the first page as [`page_png`] draws it, as a PNG
/// file when that fits the room a file has for it
/// (`MAX_PREVIEW_BYTES`), else as a JPEG file. `None` when nothing can
/// be drawn, and in the browser, which has no file manager.
pub fn file_picture(doc: &tracedraw_core::Document) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    use tracedraw_core::document::MAX_PREVIEW_BYTES;
    if crate::files::WEB {
        return None;
    }
    let page = doc.pages.first()?;
    let pm = tracedraw_render::render_whole_page_image(doc, page.id, FILE_PICTURE_SIZE)?;
    // The background is opaque white, so premultiplied data is plain RGBA.
    let img = image::RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec())?;
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Default, FilterType::Adaptive)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    if png.len() <= MAX_PREVIEW_BYTES {
        return Some(png);
    }
    // A photograph: JPEG, as good as fits.
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    [90u8, 75, 55].into_iter().find_map(|quality| {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
            .encode_image(&rgb)
            .ok()?;
        (jpeg.len() <= MAX_PREVIEW_BYTES).then_some(jpeg)
    })
}

/// Write `doc` to `w` as Save writes a `.tdraw` file of format `version`:
/// the drawing with its small picture ([`file_picture`]).
pub fn write_saved<W: std::io::Write>(
    doc: &tracedraw_core::Document,
    w: W,
    version: u32,
) -> std::io::Result<()> {
    let picture = file_picture(doc);
    doc.write_tdraw_version_with_preview(w, version, picture.as_deref())
        .map_err(std::io::Error::other)
}

impl App {
    /// Keep a thumbnail of the active drawing for the recent list entry
    /// `path`; the picture shown for it is drawn again.
    /// Take one drawing off the recent documents list, with its
    /// thumbnail; the others stay (#1152). The file itself is left alone.
    pub fn remove_recent(&mut self, path: &Path) {
        let before = self.settings.recent_files.len();
        self.settings.recent_files.retain(|p| p != path);
        if self.settings.recent_files.len() != before {
            self.settings.save();
        }
        self.recent_thumbs.remove(path);
        forget(path);
    }

    pub fn store_thumbnail(&mut self, path: &Path) {
        if crate::files::WEB {
            return;
        }
        self.recent_thumbs.remove(path);
        let Some(out) = thumbnail_path(path) else {
            return;
        };
        // Drawn on a thread of its own (#3914): a drawing with a picture
        // of some hundred million pixels took the whole picture apart
        // for 160 pixels before its first frame showed.
        let doc = self.doc().clone();
        let path = path.to_path_buf();
        let job = move || {
            let Some(png) = page_png(&doc) else {
                return;
            };
            if let Err(e) = crate::files::write_creating(&out, png) {
                log::warn!("could not keep a thumbnail for {}: {e}", path.display());
            }
        };
        if cfg!(test) {
            job();
        } else if let Err(e) = std::thread::Builder::new()
            .name("thumbnail".into())
            .spawn(job)
        {
            log::warn!("no thread for a thumbnail: {e}");
        }
    }

    /// The thumbnail of the recent drawing `path` as a texture, loaded once;
    /// `None` when there is none.
    pub fn recent_thumbnail(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = self.recent_thumbs.get(path) {
            return t.clone();
        }
        let texture = thumbnail_path(path)
            .and_then(|p| crate::files::read(p).ok())
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                ctx.load_texture(
                    format!("recent:{}", path.display()),
                    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                    egui::TextureOptions::LINEAR,
                )
            });
        self.recent_thumbs
            .insert(path.to_path_buf(), texture.clone());
        texture
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, ShapeKind};

    /// #1740: a saved drawing carries a picture of its first page, 256
    /// pixels on its long side, that the file managers' thumbnail reads
    /// from the start of the file; a photograph too large as PNG goes in
    /// as JPEG. The drawing opens as it was saved.
    #[test]
    fn a_saved_drawing_carries_its_small_picture() {
        use tracedraw_core::document::{tdraw_preview, MAX_PREVIEW_BYTES, TDRAW_FORMAT_VERSION};
        let mut app = App::headless();
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(20.0, 20.0, 150.0, 200.0),
            radius: 0.0,
            corners: None,
        });
        let mut file = Vec::new();
        write_saved(app.doc(), &mut file, TDRAW_FORMAT_VERSION).expect("written");
        let picture = tracedraw_core::file_preview::stored_picture(&file).expect("picture");
        assert_eq!(picture.0.max(picture.1), 256);
        assert!(tdraw_preview(&file).is_some_and(|p| p.starts_with(b"\x89PNG")));
        let back = tracedraw_core::Document::from_tdraw_bytes(&file).expect("reads");
        assert_eq!(
            back.to_json().expect("json"),
            app.doc().to_json().expect("json")
        );
        // A page of noise, which no PNG of this size holds in the room.
        let mut seed = 12345u32;
        let mut noise = image::RgbaImage::new(600, 600);
        for px in noise.pixels_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *px = image::Rgba([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8, 255]);
        }
        let png = crate::bitmap_fx::encode(&noise).expect("png");
        let page = app.doc().pages[0].size;
        app.new_shape(ShapeKind::Bitmap {
            rect: Rect::new(0.0, 0.0, page.width, page.height),
            width_px: 600,
            height_px: 600,
            png: png.into(),
            fx: None,
        })
        .expect("bitmap");
        let picture = file_picture(app.doc()).expect("picture");
        assert!(picture.len() <= MAX_PREVIEW_BYTES);
        assert!(tracedraw_core::jpeg_source::is_jpeg(&picture));
        let mut file = Vec::new();
        write_saved(app.doc(), &mut file, TDRAW_FORMAT_VERSION).expect("written");
        let stored = tracedraw_core::file_preview::stored_picture(&file).expect("picture");
        assert_eq!(stored.0.max(stored.1), 256);
    }

    #[test]
    fn opened_and_saved_drawings_get_a_thumbnail() {
        let mut app = App::headless();
        assert_eq!(
            file_name(Path::new("/a/b.tdraw")),
            file_name(Path::new("/a/b.tdraw"))
        );
        assert_ne!(
            file_name(Path::new("/a/b.tdraw")),
            file_name(Path::new("/a/c.tdraw"))
        );
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(20.0, 20.0, 150.0, 200.0),
            radius: 0.0,
            corners: None,
        });
        let dir = std::env::temp_dir().join(format!("tracedraw-thumbs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let drawing = dir.join("poster.tdraw");
        app.save_to(drawing.clone());
        let thumb = thumbnail_path(&drawing).expect("a place for it");
        let img = image::open(&thumb).expect("a PNG");
        assert_eq!(
            img.width().max(img.height()),
            160,
            "{}x{}",
            img.width(),
            img.height()
        );
        // A4 is upright: taller than wide.
        assert!(img.height() > img.width());
        // The Welcome Screen loads it once and draws.
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        app.show_welcome = true;
        let mut out = ctx.run_ui(input, |ui| crate::ui::welcome::welcome_screen(&mut app, ui));
        out.textures_delta.clear();
        assert!(app.recent_thumbs.get(&drawing).is_some_and(|t| t.is_some()));
        let _ = std::fs::remove_file(&thumb);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An object beside the page on the desktop is in the thumbnail too
    /// (#2357), which shows the drawing's extent rather than the page's
    /// (#3052); one far out does not shrink the rest to a dot.
    #[test]
    fn the_thumbnail_shows_what_lies_beside_the_page() {
        let mut app = App::headless();
        let page = app.page_rect();
        // A4 upright: a picture of the page alone is taller than wide.
        let only = tracedraw_render::whole_page_area(app.doc(), app.page).expect("area");
        assert_eq!(only, page);
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(page.x1 + 20.0, 20.0, page.x1 + 200.0, 100.0),
            radius: 0.0,
            corners: None,
        });
        let area = tracedraw_render::whole_page_area(app.doc(), app.page).expect("area");
        assert!((area.x1 - (page.x1 + 200.0)).abs() < 1.0, "{area:?}");
        // The drawing's extent, not the page's (#3052).
        assert!((area.x0 - (page.x1 + 20.0)).abs() < 1.0, "{area:?}");
        let png = first_page_png(&app).expect("a thumbnail");
        let img = image::load_from_memory(&png).expect("a PNG");
        assert_eq!(img.width().max(img.height()), 160);
        assert!(img.width() > img.height(), "the object, wider than tall");
        // The object, on the right, is drawn (not white).
        let rgba = img.to_rgba8();
        let x = img.width() - img.width() / 8;
        let any_ink = (0..img.height()).any(|yy| rgba.get_pixel(x, yy).0 != [255, 255, 255, 255]);
        assert!(any_ink, "the object beside the page shows (column {x})");
        // The thumbnail a .cdr file keeps shows it too; its page pictures
        // stay the page alone.
        let cdr = crate::app::cdr_previews(app.doc());
        let t = cdr.thumbnail.expect("a .cdr thumbnail");
        assert!(t.width > t.height, "{}x{}", t.width, t.height);
        assert!(cdr.pages[0].height > cdr.pages[0].width);
        // Far out on the desktop: the area stops a few page sizes away.
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(50_000.0, 0.0, 50_010.0, 10.0),
            radius: 0.0,
            corners: None,
        });
        let far = tracedraw_render::whole_page_area(app.doc(), app.page).expect("area");
        let reach = page.width() * (1.0 + tracedraw_render::WHOLE_PAGE_REACH);
        assert!(far.x1 <= reach + 1e-6, "{far:?}");
        // An object on the page: the thumbnail is the object, not the page.
        let mut app = App::headless();
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(40.0, 40.0, 140.0, 90.0),
            radius: 0.0,
            corners: None,
        });
        let area = tracedraw_render::whole_page_area(app.doc(), app.page).expect("area");
        assert!(area.width() < 110.0 && area.height() < 60.0, "{area:?}");
    }
}
