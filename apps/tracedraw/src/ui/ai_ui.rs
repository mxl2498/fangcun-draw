//! The AI parts shared by the dockers, menus and Tools > Options > AI:
//! the banner shown while AI features are off or not set up, and the two
//! pages of the AI options (General and Service: the one AI service).
//! See docs/behavior/ai-options.md.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::dialogs::{Dialog, OptionsPage};
use crate::ui::options::{grid, row_label};
use crate::ui::tips::RichTip;
use egui::{Color32, RichText, Ui};
const OK: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
const ERROR: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// Which AI service a part of the interface needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// AI Drawing (a text service).
    Drawing,
    /// AI Generate and Remove Background (the service's image model).
    Images,
}

/// The banner's message, or None when the service is ready.
pub fn banner_text(app: &App, need: Need) -> Option<String> {
    if !app.ai_features_on() {
        return Some(tr("aiui.banner_off"));
    }
    let ready = match need {
        Need::Drawing => app.ai_drawing_ready(),
        Need::Images => app.ai_image_ready(),
    };
    (!ready).then(|| match need {
        Need::Drawing => tr("aiui.banner_drawing"),
        Need::Images if !app.settings.ai.can_make_pictures() => tr("aiui.banner_drawings_only"),
        Need::Images => tr("aiui.banner_pictures"),
    })
}

/// Open Tools > Options > AI at `page`.
pub fn open_options(app: &mut App, page: OptionsPage) {
    app.dialog = Dialog::Options;
    app.options_page = page;
}

/// The banner: what AI features need and a button to set them up. Returns
/// true when it showed (the service is not ready).
pub fn banner(app: &mut App, ui: &mut Ui, need: Need) -> bool {
    let Some(text) = banner_text(app, need) else {
        return false;
    };
    let dark = crate::theme::theme().is_dark();
    let (fill, line) = if dark {
        (
            Color32::from_rgb(0x1C, 0x33, 0x4A),
            Color32::from_rgb(0x3D, 0x7A, 0xB8),
        )
    } else {
        (Color32::from_rgb(0xE8, 0xF2, 0xFC), Tokens::ACCENT)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(RichText::new("\u{2728}").size(18.0).color(line));
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr("aiui.banner_title")).strong());
                    ui.label(text);
                    ui.add_space(4.0);
                    if ui
                        .ibutton("aiui.set_up")
                        .rich_tip(crate::ui::tips::keyed("aiui.set_up"))
                        .clicked()
                    {
                        let page = if !app.ai_features_on() {
                            OptionsPage::AiGeneral
                        } else {
                            OptionsPage::AiService
                        };
                        open_options(app, page);
                    }
                });
            });
        });
    ui.add_space(6.0);
    true
}

fn dim(ui: &mut Ui, key: &str) {
    ui.label(RichText::new(tr(key)).color(Tokens::text_dim()));
}

fn state_line(ui: &mut Ui, ready: bool) {
    if ready {
        ui.label(RichText::new(tr("aiui.ready")).color(OK));
    } else {
        ui.label(RichText::new(tr("aiui.not_ready")).color(Tokens::text_dim()));
    }
}

/// Where drawings and pictures stand: Ready, Not set up, or (pictures)
/// not offered by the chosen service.
fn service_state(app: &App, ui: &mut Ui) {
    grid("ai_services").show(ui, |ui| {
        row_label(ui, &tr("aiui.drawings"));
        state_line(ui, app.ai_drawing_ready());
        ui.end_row();
        row_label(ui, &tr("aiui.pictures"));
        if app.settings.ai.can_make_pictures() {
            state_line(ui, app.ai_image_ready());
        } else {
            ui.label(RichText::new(tr("aiui.drawings_only_state")).color(Tokens::text_dim()));
        }
        ui.end_row();
    });
}

/// The options and assistant use the same preference and cancellation path.
pub(crate) fn enable_switch(app: &mut App, ui: &mut Ui) -> bool {
    let mut enabled = app.ai_features_on();
    if ui
        .checkbox(&mut enabled, tr("aiui.enable"))
        .rich_tip(crate::ui::tips::pair("aiui.enable", "aiui.enable_tip"))
        .changed()
    {
        app.set_ai_enabled(enabled);
        return true;
    }
    false
}

/// Tools > Options > AI > General: the switch for all AI features and
/// where the service stands.
pub fn general_page(app: &mut App, ui: &mut Ui) {
    enable_switch(app, ui);
    dim(ui, "aiui.enable_hint");
    crate::ui::chrome::section(ui, &tr("aiui.services"));
    service_state(app, ui);
    crate::ui::chrome::section(ui, &tr("aiui.features"));
    for (key, need) in [
        ("aiui.feature_drawing", Need::Drawing),
        ("aiui.feature_generate", Need::Images),
        ("aiui.feature_remix", Need::Images),
        ("aiui.feature_vectors", Need::Images),
        ("aiui.feature_cutout", Need::Images),
    ] {
        let on = match need {
            Need::Drawing => app.ai_drawing_ready(),
            Need::Images => app.ai_image_ready(),
        };
        ui.add_enabled(on, egui::Label::new(format!("\u{2022} {}", tr(key))));
    }
    // Its own service, set up under Service (#2713).
    ui.add_enabled(
        app.ai_vectorize_ready(),
        egui::Label::new(format!("\u{2022} {}", tr("aivec.feature"))),
    );
    ui.add_space(8.0);
    crate::ui::chrome::section(ui, &tr("aiui.privacy_title"));
    dim(ui, "aiui.privacy");
}

/// Tools > Options > AI > Service: the one AI service. Its text model
/// writes drawings; its image model, when the service can make pictures,
/// serves AI Generate and Remove Background.
pub fn service_page(app: &mut App, ui: &mut Ui) {
    if !app.ai_features_on() {
        banner(app, ui, Need::Drawing);
    }
    dim(ui, "aiui.service_hint");
    ui.add_space(6.0);
    crate::ui::ai_docker::connection(app, ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let busy = app.ai.busy() || app.ai_image.busy();
        if ui
            .add_enabled(
                app.ai_features_on() && !busy,
                crate::ui::btn_icons::Ib::new("aiui.test"),
            )
            .rich_tip(tr("aiui.test_hint"))
            .clicked()
        {
            app.ai_fetch_models();
            // The image models too, for the Image model list.
            app.ai_image.models.clear();
            app.ai_image_fetch_models();
        }
        if busy {
            ui.spinner();
        }
        match &app.ai.status {
            crate::ai::AiStatus::Listed(n) => {
                ui.label(
                    RichText::new(crate::i18n::trf("aiui.test_ok", &[("n", &n.to_string())]))
                        .color(OK),
                );
            }
            crate::ai::AiStatus::Failed(e) => {
                ui.label(RichText::new(e.as_str()).color(ERROR));
            }
            _ => {}
        }
    });
    if app.settings.ai.can_make_pictures() {
        if let crate::ai_image::ImageStatus::Failed(e) = &app.ai_image.status {
            ui.label(RichText::new(e.as_str()).color(ERROR));
        }
    }
    service_state(app, ui);
    vectorize_section(app, ui);
    magnific_section(app, ui);
}

/// Magnific (#5516): the user's key and the scale of Bitmaps > Upscale
/// with Magnific. Empty, the row does not show.
fn magnific_section(app: &mut App, ui: &mut Ui) {
    crate::ui::chrome::section(ui, &tr("magnific.section"));
    dim(ui, "magnific.section_hint");
    let prefs = &mut app.settings.magnific;
    grid("magnific").show(ui, |ui| {
        row_label(ui, &tr("ai.key"));
        ui.add(
            egui::TextEdit::singleline(&mut prefs.key)
                .password(true)
                .desired_width(320.0),
        )
        .rich_tip(crate::ui::tips::pair("ai.key", "magnific.key_tip"));
        ui.end_row();
        row_label(ui, &tr("magnific.scale"));
        ui.horizontal(|ui| {
            for s in crate::magnific::SCALES {
                ui.radio_value(&mut prefs.scale, s, format!("{s}x"));
            }
        });
        ui.end_row();
    });
}

/// The vectorization service of Vectorize with AI (#2713): its address,
/// API id and key, the free test mode and whether the curves replace the
/// bitmap.
fn vectorize_section(app: &mut App, ui: &mut Ui) {
    crate::ui::chrome::section(ui, &tr("aivec.section"));
    dim(ui, "aivec.section_hint");
    let prefs = &mut app.settings.ai_vectorize;
    grid("ai_vectorize").show(ui, |ui| {
        row_label(ui, &tr("ai.endpoint"));
        ui.add(
            egui::TextEdit::singleline(&mut prefs.endpoint)
                .hint_text(crate::ai_vectorize::DEFAULT_ENDPOINT)
                .desired_width(320.0),
        )
        .rich_tip(crate::ui::tips::pair("ai.endpoint", "aivec.endpoint_tip"));
        ui.end_row();
        row_label(ui, &tr("aivec.api_id"));
        ui.add(egui::TextEdit::singleline(&mut prefs.api_id).desired_width(320.0))
            .rich_tip(crate::ui::tips::pair("aivec.api_id", "aivec.api_id_tip"));
        ui.end_row();
        row_label(ui, &tr("ai.key"));
        let key = ui
            .add(
                egui::TextEdit::singleline(&mut app.ai_vectorize.key)
                    .password(true)
                    .desired_width(320.0),
            )
            .rich_tip(crate::ui::tips::pair("ai.key", "aivec.key_tip"));
        if key.changed() && prefs.remember_key {
            prefs.key = app.ai_vectorize.key.clone();
        }
        ui.end_row();
    });
    if ui
        .checkbox(&mut prefs.remember_key, tr("ai.remember_key"))
        .rich_tip(crate::ui::tips::pair(
            "ai.remember_key",
            "ai.remember_key_tip",
        ))
        .changed()
    {
        prefs.key = if prefs.remember_key {
            app.ai_vectorize.key.clone()
        } else {
            String::new()
        };
    }
    ui.checkbox(&mut prefs.test_mode, tr("aivec.test_mode"))
        .rich_tip(crate::ui::tips::pair(
            "aivec.test_mode",
            "aivec.test_mode_tip",
        ));
    ui.checkbox(&mut prefs.replace, tr("aivec.replace"))
        .rich_tip(crate::ui::tips::pair("aivec.replace", "aivec.replace_tip"));
    match &app.ai_vectorize.status {
        crate::ai_vectorize::VectorizeStatus::Failed(e) => {
            ui.label(RichText::new(e.as_str()).color(ERROR));
        }
        crate::ai_vectorize::VectorizeStatus::Waiting => {
            ui.spinner();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, app: &mut App, f: impl Fn(&mut App, &mut Ui)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| f(app, ui));
        out.textures_delta.clear();
    }

    /// The one service at preset `key`.
    fn use_preset(app: &mut App, key: &str) {
        let (_, provider, endpoint) = crate::ai::PRESETS
            .iter()
            .find(|(k, _, _)| *k == key)
            .copied()
            .expect("preset");
        app.settings.ai.provider = provider;
        app.settings.ai.endpoint = endpoint.to_string();
    }

    #[test]
    fn the_banner_shows_until_the_service_is_set_up() {
        let mut app = App::headless();
        app.settings.ai_enabled = false;
        assert_eq!(banner_text(&app, Need::Images), Some(tr("aiui.banner_off")));
        app.settings.ai_enabled = true;
        // The usual service makes drawings only.
        assert_eq!(
            banner_text(&app, Need::Images),
            Some(tr("aiui.banner_drawings_only"))
        );
        assert_eq!(
            banner_text(&app, Need::Drawing),
            Some(tr("aiui.banner_drawing"))
        );
        app.ai.key = "k".into();
        assert_eq!(banner_text(&app, Need::Drawing), None);
        assert!(banner_text(&app, Need::Images).is_some());
        // OpenAI makes pictures with the same key.
        use_preset(&mut app, "aipreset.openai");
        app.ai.key.clear();
        assert_eq!(
            banner_text(&app, Need::Images),
            Some(tr("aiui.banner_pictures"))
        );
        app.ai.key = "k".into();
        assert_eq!(banner_text(&app, Need::Images), None);
        // Turning AI off hides every feature again.
        app.settings.ai_enabled = false;
        assert!(!app.ai_image_ready() && !app.ai_drawing_ready());
    }

    #[test]
    fn the_pages_and_the_banner_draw_in_every_state() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        for on in [false, true] {
            app.settings.ai_enabled = on;
            for (key, _, _) in crate::ai::PRESETS {
                use_preset(&mut app, key);
                frame(&ctx, &mut app, general_page);
                frame(&ctx, &mut app, service_page);
                frame(&ctx, &mut app, |a, ui| {
                    banner(a, ui, Need::Images);
                });
            }
            app.settings.ai.endpoint = "http://my-box:9000/v1/chat/completions".into();
            frame(&ctx, &mut app, service_page);
        }
        app.ai_image.status = crate::ai_image::ImageStatus::Failed("bad key".into());
        frame(&ctx, &mut app, service_page);
    }

    #[test]
    fn u08_offline_start_panels_and_refresh_make_no_requests() {
        let mut app = App::headless();
        app.set_ai_enabled(false);
        use_preset(&mut app, "aipreset.gemini");
        app.ai.key = "mock".into();
        app.ai.fake = Some(|_| panic!("unexpected text request"));
        app.ai_image.fake = Some(|_| panic!("unexpected image request"));
        app.ai_vectorize.fake = Some(|_| panic!("unexpected vector request"));
        let ctx = crate::theme::ui_context();
        frame(&ctx, &mut app, general_page);
        frame(&ctx, &mut app, service_page);
        frame(&ctx, &mut app, crate::ui::connections::body);
        app.ai.request = "rectangle".into();
        app.ai_draw();
        app.ai_generate();
        app.ai_vectorize();
        for _ in 0..2 {
            app.ai_fetch_models();
            app.ai_image_fetch_models();
            assert!(!app.poll_ai());
            assert!(!app.poll_ai_image());
            assert!(!app.poll_ai_vectorize());
        }
        assert!(app.ai.sent.is_empty());
        assert!(app.ai_image.sent.is_empty());
        assert!(app.ai_vectorize.sent.is_none());
    }

    #[test]
    fn u08_switch_cancels_both_model_retries_without_replaying_on_enable() {
        let mut app = App::headless();
        use_preset(&mut app, "aipreset.gemini");
        app.ai.key = "mock".into();
        app.set_ai_enabled(true);
        app.ai.fake = Some(|_| {
            Ok(crate::ai::HttpResponse {
                status: 503,
                retry_after: None,
                body: String::new(),
            })
        });
        app.ai_image.fake = app.ai.fake;
        app.ai.fake_wait = std::time::Duration::from_secs(600);
        app.ai_image.fake_wait = app.ai.fake_wait;
        app.ai_fetch_models();
        app.ai_image_fetch_models();
        assert!(app.ai.busy() && app.ai_image.busy());
        app.set_ai_enabled(false);
        assert!(!app.ai.busy() && !app.ai_image.busy());
        app.set_ai_enabled(true);
        assert!(!app.poll_ai() && !app.poll_ai_image());
        assert_eq!(app.ai.sent.len(), 1);
        assert_eq!(app.ai_image.sent.len(), 1);
    }

    #[test]
    fn test_connection_asks_for_the_models_and_the_image_models() {
        let mut app = App::headless();
        app.set_ai_enabled(true);
        use_preset(&mut app, "aipreset.gemini");
        app.ai.key = "k".into();
        app.ai.fake = Some(|_| {
            Ok(crate::ai::HttpResponse {
                retry_after: None,
                status: 200,
                body: r#"{"data":[{"id":"gemini-2.5-flash"}]}"#.into(),
            })
        });
        app.ai_image.fake = Some(|_| {
            Ok(crate::ai::HttpResponse {
                retry_after: None,
                status: 200,
                body: r#"{"models":[{"name":"models/gemini-2.5-flash-image"}]}"#.into(),
            })
        });
        app.ai_fetch_models();
        app.ai_image_fetch_models();
        assert_eq!(app.ai.models, vec!["gemini-2.5-flash".to_string()]);
        assert_eq!(
            app.ai_image.models,
            vec!["gemini-2.5-flash-image".to_string()]
        );
        // Both with the one key, the images at Gemini's own API.
        let img = app.ai_image.sent.last().expect("sent");
        assert!(img
            .url
            .starts_with("https://generativelanguage.googleapis.com/v1beta/models"));
        assert!(img
            .headers
            .iter()
            .any(|(h, v)| h == "x-goog-api-key" && v == "k"));
        // A service that makes drawings only asks for no image models.
        use_preset(&mut app, "aipreset.ollama");
        let n = app.ai_image.sent.len();
        app.ai_image_fetch_models();
        assert_eq!(app.ai_image.sent.len(), n);
    }

    #[test]
    fn presets_fill_the_address_and_typed_ones_stay_custom() {
        let mut d = crate::ai::AiPrefs::default();
        assert_eq!(crate::ai::preset_of(&d), Some(0), "the usual service");
        let (_, provider, endpoint) = crate::ai::PRESETS[3];
        d.provider = provider;
        d.endpoint = endpoint.to_string();
        assert_eq!(crate::ai::preset_of(&d), Some(3));
        assert_eq!(d.endpoint(), "http://localhost:11434/v1/chat/completions");
        // A local server needs no key to be ready.
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai = d.clone();
        app.settings.ai.model = "llama3.2".into();
        assert!(app.ai_drawing_ready());
        d.endpoint = "http://my-box:9000/v1/chat/completions".into();
        assert_eq!(crate::ai::preset_of(&d), None);
        // AI features start off, for older preference files too: the
        // user turns them on with a service of their own.
        let old: crate::settings::Settings = serde_json::from_str("{}").expect("read");
        assert!(!old.ai_enabled);
    }
}
