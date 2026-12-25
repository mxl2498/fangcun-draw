//! Q03: the connection manager in the Fangcun Assistant panel.
//!
//! Two connections, text planning and image generation, each with its
//! own base URL, protocol and model name. The settings keep only a key
//! reference (`env:NAME`); a key typed here stays in egui's temporary
//! memory for this session and is never written to disk.

use crate::app::App;
use crate::assistant::provider::{ConfigError, ProviderProtocol};
use crate::connections::{key_ref_supported, Channel, Connection};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use egui::{Color32, Id, Ui};

const OK: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
const ERROR: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);
const SESSION_KEYS: &str = "connections_session_keys";

/// The collapsible connection manager at the bottom of the assistant
/// panel: closed at first so the panel stays short.
pub fn section(app: &mut App, ui: &mut Ui) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    egui::CollapsingHeader::new(tr("conn.title"))
        .id_salt("connections_section")
        .default_open(false)
        .show(ui, |ui| body(app, ui));
}

/// The two connection groups; drawn on their own by the render tests.
pub(crate) fn body(app: &mut App, ui: &mut Ui) {
    if crate::ui::ai_ui::enable_switch(app, ui) {
        app.autosave_settings(Some(ui.ctx()));
    }
    if !app.ai_features_on() {
        ui.label(tr("aiui.banner_off"));
    }
    ui.label(
        egui::RichText::new(tr("conn.hint"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let previous = app.settings.connections.clone();
    let mut keys: (String, String) = ui
        .data(|d| d.get_temp::<(String, String)>(Id::new(SESSION_KEYS)))
        .unwrap_or_default();
    for (index, channel) in Channel::ALL.into_iter().enumerate() {
        ui.add_space(6.0);
        let input = if index == 0 { &mut keys.0 } else { &mut keys.1 };
        group(app, ui, channel, input);
    }
    egui::CollapsingHeader::new(tr("dialog.preview"))
        .id_salt("service_capabilities")
        .show(ui, capability_preview);
    ui.data_mut(|d| d.insert_temp(Id::new(SESSION_KEYS), keys));
    if previous != app.settings.connections {
        app.autosave_settings(Some(ui.ctx()));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
struct Capability<'a> {
    service: &'a str,
    version: u32,
    input: &'a str,
    output: &'a str,
    scale: u32,
    max_pixels: u64,
}

#[derive(Default)]
struct Registry<'a>(std::collections::BTreeMap<&'a str, Capability<'a>>);

impl<'a> Registry<'a> {
    fn register(&mut self, entry: Capability<'a>) -> bool {
        if entry.service.trim().is_empty()
            || entry.input.trim().is_empty()
            || entry.output.trim().is_empty()
            || entry.version == 0
            || entry.scale == 0
            || entry.max_pixels == 0
            || self
                .0
                .get(entry.service)
                .is_some_and(|old| old.version >= entry.version)
        {
            return false;
        }
        self.0.insert(entry.service, entry);
        true
    }
}

fn examples() -> Registry<'static> {
    let mut registry = Registry::default();
    registry.register(Capability {
        service: "mock/iris",
        version: 1,
        input: "PNG, JPEG",
        output: "PNG",
        scale: 2,
        max_pixels: 4_000_000,
    });
    registry.register(Capability {
        service: "mock/reed",
        version: 3,
        input: "WebP",
        output: "JPEG, WebP",
        scale: 4,
        max_pixels: 16_000_000,
    });
    registry
}

fn capability_preview(ui: &mut Ui) {
    for entry in examples().0.values() {
        ui.group(|ui| {
            ui.strong(format!("{} · v{}", entry.service, entry.version));
            ui.label(format!("{}: {}", tr("flow.step_input"), entry.input));
            ui.label(format!("{}: {}", tr("docker.output"), entry.output));
            ui.label(format!("{}: {}×", tr("toolbar.scale"), entry.scale));
            ui.label(format!("{}: {} px", tr("fx.maximum"), entry.max_pixels));
        });
    }
}

#[test]
fn missing_pixel_limit_is_not_an_unlimited_service() {
    let json = r#"{"service":"mock/iris","input":"PNG","output":"JPEG","version":1,"scale":2}"#;
    assert!(serde_json::from_str::<Capability<'_>>(json).is_err());
}

#[test]
fn only_newer_valid_capabilities_replace_a_service() {
    let mut registry = examples();
    let old = registry.0["mock/iris"];
    let other = registry.0["mock/reed"];
    assert!(!registry.register(old));
    let new = Capability {
        version: 2,
        scale: 3,
        ..old
    };
    assert!(!registry.register(Capability { output: "", ..new }));
    assert!(registry.register(new));
    assert!(!registry.register(old));
    assert_eq!(registry.0.len(), 2);
    assert_eq!(registry.0[old.service], new);
    assert_eq!(registry.0[other.service], other);
}

fn error_key(error: ConfigError) -> &'static str {
    use ConfigError::*;
    match error {
        EmptyName => "conn.err_name",
        EmptyModel => "conn.err_model",
        EmptyKeyRef => "conn.err_key_ref",
        EmptySecret => "conn.err_secret",
        BadBaseUrl => "conn.err_base_url",
        NotHttps => "conn.err_https",
        UserInfoNotAllowed => "conn.err_userinfo",
        ZeroTimeout | TimeoutTooLong => "conn.err_timeout",
        ZeroConcurrency | TooMuchConcurrency => "conn.err_concurrency",
        BadCostLimit => "conn.err_cost",
    }
}

fn protocol_key(protocol: ProviderProtocol) -> &'static str {
    match protocol {
        ProviderProtocol::ChatCompletions => "conn.protocol_chat",
        ProviderProtocol::Responses => "conn.protocol_responses",
    }
}

fn group(app: &mut App, ui: &mut Ui, channel: Channel, key_input: &mut String) {
    let conn = app.settings.connections.channel_mut(channel);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(tr(channel.key())).strong());
        ui.label(
            egui::RichText::new(tr(channel.hint_key()))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        ui.add_space(4.0);
        field(ui, "conn.name", |ui| {
            ui.add(egui::TextEdit::singleline(&mut conn.name).desired_width(f32::INFINITY));
        });
        field(ui, "conn.base_url", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut conn.base_url)
                    .hint_text("https://api.example.com/v1")
                    .desired_width(f32::INFINITY),
            );
        });
        field(ui, "conn.protocol", |ui| {
            let current = conn.protocol();
            crate::ui::keynav::ComboBox::from_id_salt(format!("conn_protocol_{}", channel.key()))
                .width(ui.available_width())
                .selected_text(tr(protocol_key(current)))
                .show_ui(ui, |ui| {
                    for p in [
                        ProviderProtocol::ChatCompletions,
                        ProviderProtocol::Responses,
                    ] {
                        if ui
                            .selectable_label(current == p, tr(protocol_key(p)))
                            .clicked()
                        {
                            conn.set_protocol(p);
                        }
                    }
                });
        });
        field(ui, "conn.model", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut conn.model)
                    .hint_text(tr("conn.model_hint"))
                    .desired_width(f32::INFINITY),
            );
        });
        field(ui, "conn.key_ref", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut conn.key_ref)
                    .hint_text("env:OPENAI_API_KEY")
                    .desired_width(f32::INFINITY),
            );
        });
        // The key itself: session memory only, masked, never saved.
        field(ui, "conn.key_session", |ui| {
            ui.add(
                egui::TextEdit::singleline(key_input)
                    .password(true)
                    .hint_text(tr("conn.key_session_hint"))
                    .desired_width(f32::INFINITY),
            );
        });
        key_status(ui, conn, key_input);
        if !key_ref_supported(&conn.key_ref) {
            return;
        }
        match conn.validate() {
            Ok(_) => {
                ui.label(egui::RichText::new(tr("conn.ready")).color(OK).size(11.0));
            }
            Err(e) => {
                ui.label(
                    egui::RichText::new(tr(error_key(e)))
                        .color(ERROR)
                        .size(11.0),
                );
            }
        }
    });
}

fn field(ui: &mut Ui, label_key: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(
        egui::RichText::new(tr(label_key))
            .size(11.0)
            .color(Tokens::text_dim()),
    );
    add(ui);
    ui.add_space(3.0);
}

fn key_status(ui: &mut Ui, conn: &Connection, key_input: &str) {
    let text = if !key_input.trim().is_empty() {
        tr("conn.key_session_set")
    } else if !key_ref_supported(&conn.key_ref) {
        tr("conn.key_ref_unsupported")
    } else if conn.resolve_key().is_some() {
        trf("conn.key_found", &[("ref", conn.key_ref.trim())])
    } else {
        trf("conn.key_missing", &[("ref", conn.key_ref.trim())])
    };
    ui.label(
        egui::RichText::new(text)
            .color(Tokens::text_dim())
            .size(11.0),
    );
}

#[cfg(test)]
mod render_tests {
    use super::*;

    fn texts(app: &mut App, width: f32) -> Vec<String> {
        let ctx = crate::theme::ui_context();
        let mut found = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| body(app, ui));
            out.textures_delta.clear();
            found.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
        }
        found
    }

    #[test]
    fn the_manager_shows_both_connections_and_never_shows_a_key() {
        let mut app = App::headless();
        let name = "TRACEDRAW_Q03_UI_SECRET";
        let secret = "sk-q03-ui-secret-77b1";
        std::env::set_var(name, secret);
        app.settings.connections.text.key_ref = format!("env:{name}");
        app.settings.connections.text.model = "planner-1".into();
        app.settings.connections.image.key_ref = format!("env:{name}");
        app.settings.connections.image.model = "painter-2".into();

        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        assert!(all.contains(&tr("conn.text")), "{drawn:?}");
        assert!(all.contains(&tr("conn.image")), "{drawn:?}");
        assert!(all.contains(&tr("conn.ready")), "{drawn:?}");
        assert!(!all.contains(secret), "the key value was drawn: {all}");
        assert!(
            all.contains(&trf("conn.key_found", &[("ref", &format!("env:{name}")),])),
            "{drawn:?}"
        );

        std::env::remove_var(name);
        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        assert!(
            all.contains(&trf(
                "conn.key_missing",
                &[("ref", &format!("env:{name}")),]
            )),
            "{drawn:?}"
        );
    }

    #[test]
    fn an_unfinished_connection_says_what_is_missing() {
        let mut app = App::headless();
        app.settings.connections.text.model.clear();
        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        assert!(all.contains(&tr("conn.err_model")), "{drawn:?}");

        app.settings.connections.text.model = "planner-1".into();
        app.settings.connections.text.base_url = "http://example.com/v1".into();
        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        assert!(all.contains(&tr("conn.err_https")), "{drawn:?}");
    }
}
