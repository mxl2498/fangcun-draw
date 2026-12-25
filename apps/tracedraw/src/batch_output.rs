//! Native print dialog: freeze a proof before choosing an output folder.
mod render;
mod resume;
mod store;
use crate::{
    app::App,
    files,
    i18n::tr,
    ui::{btn_icons::Ib, dialogs::PrintState, tips::RichTip},
};
use render::Mode;
use std::path::PathBuf;
use std::sync::Arc;
use tracedraw_core::Document;

#[derive(Clone)]
struct Proof {
    source: (u64, u64),
    mode: Mode,
    records: usize,
    doc: Arc<Document>,
    image: egui::TextureHandle,
}

#[derive(Clone)]
struct ChangedRecipe {
    proof: Proof,
    dir: PathBuf,
    input: String,
}

fn start(app: &mut App, p: Proof, dir: PathBuf, new_recipe: Option<String>) {
    let done = tr("p07.done");
    let failed = tr("p07.failed");
    let conflict = tr("p07.conflict");
    app.start_print_job(move || {
        let dir = if let Some(input) = new_recipe {
            resume::separate_folder(&dir, &input, p.records, render::kind(p.mode))
                .map_err(|e| format!("{failed}: {e}"))?
        } else {
            dir
        };
        render::write(&p.doc, p.records, p.mode, &dir).map_err(|e| {
            let reason = if e.kind() == std::io::ErrorKind::AlreadyExists {
                conflict
            } else {
                failed
            };
            format!("{reason}: {e}")
        })?;
        Ok(format!("{done} · {}", dir.display()))
    });
}

fn prepare(app: &App, st: &PrintState, mode: Mode) -> Result<Document, String> {
    let src = app.doc();
    if src.pages.is_empty() {
        return Err(tr("merge.no_records"));
    }
    let ready = |doc: &Document| {
        crate::preflight::ensure_production_ready(doc, &crate::preflight::missing_for(app, doc))
    };
    let clean = tracedraw_io::for_output(src);
    ready(&clean)?;
    if mode != Mode::Sheets {
        if mode == Mode::Png
            && clean.pages.iter().any(|p| {
                let w = (p.size.width * 300. / 25.4).ceil();
                let h = (p.size.height * 300. / 25.4).ceil();
                !(1.0..=32768.).contains(&w) || !(1.0..=32768.).contains(&h) || w * h > 40_000_000.
            })
        {
            return Err(tr("p07.limit"));
        }
        return Ok(clean.into_owned());
    }
    // One record per page, never multiply records by the printer copy count.
    let mut opts = st.clone();
    opts.range = 0;
    opts.all_pages = true;
    opts.parity = 0;
    opts.copies = 1;
    opts.as_bitmap = false;
    let sheets = crate::export::print_sheets(app, &opts);
    let out = tracedraw_io::for_output(&sheets);
    ready(&out)?;
    Ok(out.into_owned())
}

fn proof(app: &App, st: &PrintState, mode: Mode, ctx: &egui::Context) -> Result<Proof, String> {
    let doc = prepare(app, st, mode)?;
    let page = doc.pages.first().ok_or_else(|| tr("merge.no_records"))?;
    let dpi = 25.4 * 360. / page.size.width.max(page.size.height);
    if !dpi.is_finite() || dpi <= 0. {
        return Err(tr("p07.limit"));
    }
    let pix = tracedraw_render::render_page_export_image_ss(&doc, page.id, dpi, true, 1)
        .ok_or_else(|| tr("p07.failed"))?;
    let image = egui::ColorImage::from_rgba_premultiplied(
        [pix.width() as usize, pix.height() as usize],
        pix.data(),
    );
    Ok(Proof {
        source: (app.engine.instance(), app.engine.revision()),
        mode,
        records: app.doc().pages.len(),
        doc: Arc::new(doc),
        image: ctx.load_texture("batch-proof", image, Default::default()),
    })
}

pub(crate) fn clear(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        let key = egui::Id::new("batch-proof");
        d.remove::<Proof>(key);
        d.remove::<String>(key);
        d.remove::<ChangedRecipe>(key);
        d.remove::<bool>(key);
    });
}

fn choices(ui: &mut egui::Ui, mode: &mut Mode) {
    ui.strong(tr("p07.title"));
    ui.label(tr("p07.all"));
    ui.label(tr("p07.hint"));
    ui.horizontal_wrapped(|ui| {
        for (value, key) in [
            (Mode::Png, "p07.png"),
            (Mode::Pdf, "p07.pdf"),
            (Mode::Sheets, "p07.sheets"),
        ] {
            ui.radio_value(mode, value, tr(key))
                .rich_tip(crate::ui::tips::pair(key, "p07.hint"));
        }
    });
}

pub(crate) fn show(app: &mut App, ui: &mut egui::Ui, st: &PrintState, close: &mut bool) {
    let files::FolderAction::PickFolder(token) = files::FolderUse::ExportAssets.action() else {
        return;
    };
    let key = egui::Id::new("batch-proof");
    if ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false)) {
        ui.data_mut(|d| d.remove::<bool>(key));
        *close = true;
        return;
    }
    let kind = key.with("mode");
    let mut mode = ui.data(|d| d.get_temp::<Mode>(kind)).unwrap_or_default();
    let old_mode = mode;
    choices(ui, &mut mode);
    if old_mode != mode {
        clear(ui.ctx());
    }
    ui.data_mut(|d| d.insert_temp(kind, mode));
    let mut sample = ui.data(|d| d.get_temp::<Proof>(key));
    if sample.as_ref().is_some_and(|s| {
        s.mode != mode || s.source != (app.engine.instance(), app.engine.revision())
    }) {
        clear(ui.ctx());
        sample = None;
    }
    if ui
        .add(Ib::new("menu.file.print_preview"))
        .rich_tip(crate::ui::tips::pair(
            "menu.file.print_preview",
            "p07.preview",
        ))
        .clicked()
    {
        clear(ui.ctx());
        sample = match proof(app, st, mode, ui.ctx()) {
            Ok(p) => {
                ui.data_mut(|d| d.insert_temp(key, p.clone()));
                Some(p)
            }
            Err(e) => {
                app.status = e.clone();
                ui.data_mut(|d| d.insert_temp(key, e));
                None
            }
        };
    }
    if let Some(reason) = ui.data(|d| d.get_temp::<String>(key)) {
        ui.colored_label(ui.visuals().error_fg_color, reason);
    }
    if let Some(p) = &sample {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&p.image).fit_to_exact_size(p.image.size_vec2() * 0.48));
            ui.vertical(|ui| {
                ui.label(tr("p07.preview"));
                ui.label(tr("print.sheets").replace("{n}", &p.doc.pages.len().to_string()));
            });
        });
    }
    if let Some(pending) = ui.data(|d| d.get_temp::<ChangedRecipe>(key)) {
        if pending.proof.source != (app.engine.instance(), app.engine.revision()) {
            ui.data_mut(|d| d.remove::<ChangedRecipe>(key));
            app.status = tr("p07.preview");
            return;
        }
        ui.label(tr("p08.changed"));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Ib::with_text("export_docker.export", tr("p08.confirm")))
                .rich_tip(crate::ui::tips::pair("p08.confirm", "p08.changed"))
                .clicked()
            {
                start(app, pending.proof, pending.dir, Some(pending.input));
                ui.data_mut(|d| d.remove::<ChangedRecipe>(key));
                *close = true;
            }
            if ui.add(Ib::new("dialog.cancel")).clicked() {
                ui.data_mut(|d| d.remove::<ChangedRecipe>(key));
            }
        });
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                sample.is_some(),
                Ib::with_text("export_docker.export", tr("p07.export")),
            )
            .rich_tip(crate::ui::tips::pair("p07.export", "p07.hint"))
            .rich_disabled_tip(tr("p07.preview"))
            .clicked()
        {
            if let Some(p) = sample {
                let ctx = ui.ctx().clone();
                files::pick_folder_with(token, None, move |app, dir| {
                    if p.source != (app.engine.instance(), app.engine.revision()) {
                        app.status = tr("p07.preview");
                        return;
                    }
                    let check = render::input_hash(&p.doc).and_then(|input| {
                        resume::changed(&dir, &input, p.records, render::kind(p.mode))
                            .map(|changed| (input, changed))
                    });
                    match check {
                        Ok((input, true)) => {
                            ctx.data_mut(|d| d.insert_temp(key, ChangedRecipe { proof: p, dir, input }));
                        }
                        Ok((_, false)) => {
                            start(app, p, dir, None);
                            ctx.data_mut(|d| d.insert_temp(key, true));
                        }
                        Err(e) => app.status = format!("{}: {e}", tr("p07.failed")),
                    }
                });
            }
        }
        if ui
            .add(Ib::new("dialog.cancel"))
            .rich_tip(crate::ui::tips::keyed("dialog.cancel"))
            .clicked()
        {
            *close = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_uses_all_records_once_and_keeps_the_original_settings() {
        let mut app = App::headless();
        app.run(tracedraw_core::Command::AddPage {
            name: None,
            size: tracedraw_core::geometry::Size::new(90., 54.),
            layer: None,
        });
        assert_eq!(app.doc().pages.len(), 2);
        let st = PrintState {
            copies: 5,
            all_pages: false,
            range: 1,
            layout_kind: 1,
            cols: 2,
            rows: 1,
            ..Default::default()
        };
        let before = st.clone();
        let rev = app.engine.revision();
        for mode in [Mode::Png, Mode::Pdf, Mode::Sheets] {
            let doc = prepare(&app, &st, mode).unwrap();
            assert_eq!(doc.pages.len(), if mode == Mode::Sheets { 1 } else { 2 });
        }
        assert_eq!(app.engine.revision(), rev);
        assert_eq!(st, before);
    }
}
