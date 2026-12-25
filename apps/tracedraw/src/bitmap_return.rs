//! Explicit import of the last working copy. No file watcher or implicit apply.
use crate::app::App;
use crate::assistant::snapshot::SelectionSnapshot;
use crate::i18n::{tr, trf};
use crate::ui::btn_icons::Ib;
use egui::{Context, TextureHandle};
use std::path::PathBuf;
use tracedraw_core::{Command, ShapeKind};

pub(crate) struct Work {
    target: SelectionSnapshot,
    path: PathBuf,
    preview: Option<Preview>,
}

struct Preview {
    pictures: [TextureHandle; 2],
    sizes: [(u32, u32); 2],
    commands: Vec<Command>,
    flattened: bool,
}

impl Work {
    pub(crate) fn new(target: SelectionSnapshot, path: PathBuf) -> Self {
        Self {
            target,
            path,
            preview: None,
        }
    }

    fn valid(&self, app: &App) -> bool {
        self.target.still_holds(app)
            && self.target.len() == 1
            && app
                .selected_bitmap()
                .is_some_and(|id| !app.locked_ids().contains(&id))
    }

    fn prepare(&self, app: &App, ctx: &Context) -> Result<Preview, String> {
        if !self.valid(app) {
            return Err(tr("assistant.notice_stale"));
        }
        let shape = app
            .selected_bitmap()
            .and_then(|id| app.doc().find_shape(id))
            .ok_or_else(|| tr("assistant.notice_stale"))?;
        let ShapeKind::Bitmap { png, rect, fx, .. } = &shape.kind else {
            return Err(tr("assistant.notice_stale"));
        };
        let old = crate::bitmap_fx::decode(png).ok_or_else(|| tr("assistant.notice_stale"))?;
        let bytes = crate::files::read(&self.path).map_err(|e| e.to_string())?;
        let next = crate::bitmap_file::read(&bytes)?;
        let sizes = [old.dimensions(), next.rgba.dimensions()];
        let pictures = [thumbnail(ctx, &old), thumbnail(ctx, &next.rgba)];
        let (png, inks) = next
            .into_png()
            .ok_or_else(|| trf("status.could_not_encode_image", &[("e", "PNG")]))?;
        // The exported pixels already include the old effects. Keeping
        // their original source stack would resurrect it on the next edit.
        let kind = ShapeKind::Bitmap {
            rect: *rect,
            width_px: sizes[1].0,
            height_px: sizes[1].1,
            png: png.into(),
            fx: None,
        };
        // Embed the approved pixels. Leaving the old link live would let the
        // automatic watcher overwrite them the next time the source changes.
        let id = shape.id;
        let mut data = shape.data.clone();
        data.retain(|(k, _)| k != crate::package::LINK_KEY);
        let commands = vec![
            Command::SetShapeKind { shape: id, kind },
            Command::SetPictureInks {
                shape: id,
                cmyk: inks.is_some(),
                inks,
            },
            Command::SetObjectData { shape: id, data },
        ];
        Ok(Preview {
            flattened: fx.is_some(),
            pictures,
            sizes,
            commands,
        })
    }
}

fn thumbnail(ctx: &Context, image: &image::RgbaImage) -> TextureHandle {
    let scale = (256.0 / image.width().max(image.height()) as f32).min(1.0);
    let pixels = image::imageops::thumbnail(
        image,
        ((image.width() as f32 * scale).round() as u32).max(1),
        ((image.height() as f32 * scale).round() as u32).max(1),
    );
    let size = [pixels.width() as usize, pixels.height() as usize];
    ctx.load_texture(
        "bitmap-copy",
        egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw()),
        egui::TextureOptions::LINEAR,
    )
}

pub(crate) fn compare(app: &mut App, ctx: &Context) {
    if let Some(mut work) = app.bitmap_work.take() {
        work.preview = match work.prepare(app, ctx) {
            Ok(preview) => Some(preview),
            Err(error) => {
                app.status = error;
                None
            }
        };
        app.bitmap_work = Some(work);
    }
}

pub(crate) fn finish(app: &mut App, apply: bool) {
    let Some(mut work) = app.bitmap_work.take() else {
        return;
    };
    let Some(preview) = work.preview.take() else {
        app.bitmap_work = Some(work);
        return;
    };
    if !apply {
        app.bitmap_work = Some(work);
        return;
    }
    if !work.valid(app) {
        app.status = tr("assistant.notice_stale");
        app.bitmap_work = Some(work);
        return;
    }
    // Never re-read the file here: it may have changed after comparison.
    match app.engine.run_batch("Replace Image", &preview.commands) {
        Ok(_) => app.status = tr("status.bitmap_replaced"),
        Err(error) => {
            app.status = error.to_string();
            app.bitmap_work = Some(work);
        }
    }
}

pub(crate) fn show(app: &mut App, ctx: &Context) {
    let Some(work) = &app.bitmap_work else { return };
    let Some(preview) = &work.preview else { return };
    let valid = work.valid(app);
    let modal = egui::Modal::new(egui::Id::new("compare-bitmap-copy")).show(ctx, |ui| {
        ui.heading(tr("menu.bitmaps.apply_copy"));
        let side = (ctx.content_rect().width() / 2.0 - 32.0).clamp(48.0, 180.0);
        ui.horizontal(|ui| {
            for ((texture, (w, h)), label) in preview
                .pictures
                .iter()
                .zip(preview.sizes)
                .zip(["assistant.preview_before", "assistant.preview_after"])
            {
                ui.vertical(|ui| {
                    ui.set_width(side);
                    ui.label(tr(label));
                    let size = texture.size_vec2();
                    ui.image((texture.id(), size * (side / size.x.max(size.y))));
                    ui.label(format!("{w} x {h} px"));
                });
            }
        });
        if preview.flattened {
            ui.label(tr("menu.effects.flatten"));
        }
        if app.selected_bitmap_is_linked() {
            ui.label(tr("menu.bitmaps.break_link"));
        }
        if !valid {
            ui.label(tr("assistant.notice_stale"));
        }
        ui.horizontal_wrapped(|ui| {
            let cancel = ui.add(Ib::new("assistant.preview_cancel")).clicked();
            let apply = ui.add_enabled(valid, Ib::new("docker.apply")).clicked();
            (cancel, apply)
        })
        .inner
    });
    let (cancel, apply) = modal.inner;
    if cancel || modal.should_close() {
        finish(app, false);
    } else if apply {
        finish(app, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn setup(tag: &str) -> (App, PathBuf, tracedraw_core::ShapeId) {
        let mut app = App::headless();
        let image = image::RgbaImage::from_pixel(5, 3, image::Rgba([200, 0, 20, 255]));
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10., 20., 120., 75.),
                width_px: 5,
                height_px: 3,
                png: crate::bitmap_fx::encode(&image).unwrap().into(),
                fx: None,
            })
            .unwrap();
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(0., 0., 4., 4.),
            radius: 0.,
            corners: None,
        })
        .unwrap();
        app.select(vec![id]);
        let file = std::env::temp_dir().join(format!("p02-{tag}-{}.png", std::process::id()));
        let edited = image::RgbaImage::from_pixel(2, 7, image::Rgba([0, 200, 90, 255]));
        std::fs::write(&file, crate::bitmap_fx::encode(&edited).unwrap()).unwrap();
        app.bitmap_work = Some(Work::new(SelectionSnapshot::take(&app), file.clone()));
        compare(&mut app, &Context::default());
        assert!(app.bitmap_work.as_ref().unwrap().preview.is_some());
        (app, file, id)
    }

    #[test]
    fn cancel_then_apply_the_previewed_bytes_and_undo() {
        let (mut app, file, id) = setup("cancel");
        let order = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| (l.id, l.shapes.iter().map(|s| s.id).collect::<Vec<_>>()))
                .collect::<Vec<_>>()
        };
        let initial_order = order(&app);
        let original = app.doc().find_shape(id).unwrap().kind.clone();
        let rev = app.engine.revision();
        finish(&mut app, false);
        assert_eq!(rev, app.engine.revision());
        compare(&mut app, &Context::default());
        std::fs::write(&file, b"newer file").unwrap();
        finish(&mut app, true);
        assert_eq!(std::fs::read(&file).unwrap(), b"newer file");
        std::fs::remove_file(file).unwrap();
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            ..
        } = &app.doc().find_shape(id).unwrap().kind
        else {
            panic!("bitmap expected")
        };
        assert_eq!((*width_px, *height_px), (2, 7));
        assert_eq!(*rect, Rect::new(10., 20., 120., 75.));
        assert_eq!(order(&app), initial_order);
        app.undo();
        assert_eq!(app.doc().find_shape(id).unwrap().kind, original);
    }

    #[test]
    fn deleted_target_or_another_drawing_cannot_receive_pixels() {
        for switch in [true, false] {
            let (mut app, file, _) = setup("stale");
            if switch {
                app.new_document();
            } else {
                app.delete_selection();
            }
            let rev = app.engine.revision();
            finish(&mut app, true);
            assert_eq!(app.engine.revision(), rev);
            assert_eq!(app.status, tr("assistant.notice_stale"));
            std::fs::remove_file(file).unwrap();
        }
    }
}
