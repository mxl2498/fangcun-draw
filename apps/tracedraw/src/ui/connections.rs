//! Q03: the connection manager in the Fangcun Assistant panel.
//!
//! Two connections, text planning and image generation, each with its
//! own base URL, protocol and model name. The settings keep only a key
//! reference (`env:NAME`); a key typed here stays in egui's temporary
//! memory for this session and is never written to disk.

use crate::app::App;
use crate::assistant::capability_check::{Capability as CheckCapability, Outcome};
use crate::assistant::provider::{ConfigError, ProviderProtocol};
use crate::assistant::scale_recommendation::{recommend, Reason};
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
    crate::assistant::upscale_compare::panel::section(app, ui);
    for (index, channel) in Channel::ALL.into_iter().enumerate() {
        ui.add_space(6.0);
        let input = if index == 0 { &mut keys.0 } else { &mut keys.1 };
        group(app, ui, channel, input);
    }
    crate::assistant::upscale_budget::panel::section(app, ui, || selected_resolution(app), |key| examples().0.get(key).map(|e| (e.input, e.version, e.scale, e.max_pixels)));
    capability_checks(app, ui, &keys);
    egui::CollapsingHeader::new(tr("dialog.preview"))
        .id_salt("service_capabilities")
        .show(ui, |ui| capability_preview(app, ui));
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

fn selected_resolution(app: &App) -> Result<([f64; 2], u64), &'static str> {
    let select = "conn.scale_select";
    let invalid = "conn.scale_invalid";
    if app.selection.len() != 1 {
        return Err(select);
    }
    let id = app.selected_bitmap().ok_or(select)?;
    let shape = app.doc().find_shape(id).ok_or(select)?;
    let tracedraw_core::document::ShapeKind::Bitmap {
        rect, width_px, height_px, ..
    } = &shape.kind else {
        return Err(select);
    };
    let transform = app.doc().parent_transform(id).ok_or(invalid)? * shape.transform;
    let ppi = crate::assistant::reminder::placed_ppi(transform, *rect, *width_px, *height_px)
        .ok_or(invalid)?;
    let target = app.settings.preflight.min_dpi;
    if !ppi.iter().chain([&target]).all(|v| v.is_finite() && *v > 0.0) {
        return Err(invalid);
    }
    Ok((ppi, u64::from(*width_px) * u64::from(*height_px)))
}

fn recommendation_text(entry: &Capability<'_>, ppi: [f64; 2], target: f64, pixels: u64) -> String {
    match recommend(ppi, target, pixels, &[entry.scale], Some(entry.max_pixels)) {
        Ok(1) => tr("conn.scale_met"),
        Ok(scale) => trf("conn.scale_pick", &[("scale", &scale.to_string())]),
        Err(Reason::InvalidResolution) => tr("conn.scale_invalid"),
        Err(Reason::MissingScales) => tr("conn.scale_missing"),
        Err(Reason::MissingLimit) => tr("conn.scale_limit_missing"),
        Err(Reason::InsufficientScale) => tr("conn.scale_short"),
        Err(Reason::PixelLimit) => tr("conn.scale_over"),
    }
}

fn display_ppi(current: f64, target: f64, registry: &Registry<'_>) -> String {
    let rounded = (current * 100.0).round() / 100.0;
    if rounded <= 0.0 || !rounded.is_finite() || registry.0.values().any(|entry| {
        let decision = |ppi| recommend([ppi; 2], target, 1, &[entry.scale], Some(entry.max_pixels));
        decision(current) != decision(rounded)
    }) {
        return current.to_string();
    }
    format!("{rounded:.2}")
}

#[test]
fn displayed_ppi_preserves_target_and_service_thresholds() {
    let registry = examples();
    for current in [199.996, 99.996, 49.996, 0.004] {
        assert_eq!(display_ppi(current, 200.0, &registry), current.to_string());
    }
    assert_eq!(display_ppi(200.0, 200.0, &registry), "200.00");
    assert_eq!(display_ppi(123.456, 200.0, &registry), "123.46");
}

fn capability_preview(app: &App, ui: &mut Ui) {
    let registry = examples();
    let resolution = selected_resolution(app);
    let target = app.settings.preflight.min_dpi;
    match resolution {
        Ok(([x, y], _)) => ui.label(trf(
            "conn.scale_ppi",
            &[("current", &display_ppi(x.min(y), target, &registry)), ("target", &target.to_string())],
        )),
        Err(key) => ui.label(tr(key)),
    };
    for entry in registry.0.values() {
        ui.group(|ui| {
            ui.strong(format!("{} · v{}", entry.service, entry.version));
            ui.label(format!("{}: {}", tr("flow.step_input"), entry.input));
            ui.label(format!("{}: {}", tr("docker.output"), entry.output));
            ui.label(format!("{}: {}×", tr("toolbar.scale"), entry.scale));
            ui.label(format!("{}: {} px", tr("fx.maximum"), entry.max_pixels));
            if let Ok((ppi, pixels)) = resolution {
                ui.label(recommendation_text(entry, ppi, target, pixels));
            }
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

/// R02: one row per capability, each with its own state and its own
/// check button. A capability that fails is closed alone; the others
/// keep their state. The check runs off the interface thread, so the
/// panel stays usable while a service is slow.
fn capability_checks(app: &mut App, ui: &mut Ui, keys: &(String, String)) {
    let mut panel = std::mem::take(&mut app.assistant_capabilities);
    if panel.poll() {
        ui.ctx().request_repaint();
    }
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tr("conn.cap_title")).strong());
    ui.label(
        egui::RichText::new(tr("conn.cap_hint"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    ui.label(
        egui::RichText::new(tr("conn.cap_note"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let can_start = app.ai_features_on() && !panel.busy();
    let mut start: Option<CheckCapability> = None;
    for capability in CheckCapability::ALL {
        ui.add_space(3.0);
        let outcome = panel.outcome(capability).clone();
        let running = panel.running() == Some(capability);
        let color = match &outcome {
            Outcome::Passed { .. } => OK,
            Outcome::Failed(_) | Outcome::Unsupported(_) => ERROR,
            Outcome::Unchecked => Tokens::text_dim(),
        };
        let declared = capability_declared(app, capability);
        let button_key = if outcome.unchecked() {
            "conn.cap_run"
        } else {
            "conn.cap_again"
        };
        let mut pressed = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr(capability.key())).size(11.0));
            if running {
                ui.label(
                    egui::RichText::new(tr("conn.cap_checking"))
                        .color(Tokens::text_dim())
                        .size(11.0),
                );
            } else {
                ui.label(
                    egui::RichText::new(tr(outcome.key()))
                        .color(color)
                        .size(11.0),
                );
            }
            // A capability the connection does not declare needs no
            // request: the row stays, with the reason instead of a button.
            if declared {
                pressed = ui
                    .add_enabled(
                        can_start,
                        crate::ui::btn_icons::Ib::with_text(button_key, tr(button_key)),
                    )
                    .clicked();
            }
        });
        if !declared {
            ui.label(
                egui::RichText::new(tr("conn.cap_unsupported_not_declared"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        if let Some(key) = capability_reason(&outcome, running) {
            ui.label(
                egui::RichText::new(tr(key))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        if can_start && pressed && start.is_none() {
            start = Some(capability);
        }
    }
    if let Some(capability) = start {
        let conn = connection_for(app, capability);
        panel.start(capability, &conn, session_key_for(capability, keys));
        ui.ctx().request_repaint();
    }
    if panel.busy() {
        // Wake up now and then to take in the answer of a slow check.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    app.assistant_capabilities = panel;
}

/// The stored outcome belongs to the last completed check until the next answer arrives.
fn capability_reason(outcome: &Outcome, running: bool) -> Option<&'static str> {
    match outcome {
        _ if running => None,
        Outcome::Failed(failure) => Some(failure.key()),
        Outcome::Unsupported(reason) => Some(reason.key()),
        _ => None,
    }
}

/// Whether the connection a capability is checked on declares it.
fn capability_declared(app: &App, capability: CheckCapability) -> bool {
    let conn = connection_for(app, capability);
    crate::assistant::capability_check::Declarations::from_config(&conn.config()).get(capability)
}

/// The connection a capability is checked on: text and vision on the
/// text connection, image generation and upscaling on the image one.
fn connection_for(app: &App, capability: CheckCapability) -> Connection {
    let channel = match capability {
        CheckCapability::Text | CheckCapability::Vision => Channel::Text,
        CheckCapability::Image | CheckCapability::Upscale => Channel::Image,
    };
    app.settings.connections.channel(channel).clone()
}

/// The key typed for this session, when the user typed one for that
/// connection.
fn session_key_for<'a>(capability: CheckCapability, keys: &'a (String, String)) -> &'a str {
    match capability {
        CheckCapability::Text | CheckCapability::Vision => &keys.0,
        CheckCapability::Image | CheckCapability::Upscale => &keys.1,
    }
}

#[cfg(test)]
mod render_tests {
    use super::*;
    use crate::assistant::capability_check::{CapabilityChecks, Failure};

    #[test]
    fn preview_uses_the_capabilities_of_each_service_separately() {
        let services = examples();
        let iris = &services.0["mock/iris"];
        let reed = &services.0["mock/reed"];
        let preview = |service| recommendation_text(service, [149.0, 300.0], 300.0, 100);
        assert_eq!(preview(iris), tr("conn.scale_short"));
        assert_eq!(preview(reed), trf("conn.scale_pick", &[("scale", "4")]));
        assert_eq!(selected_resolution(&App::headless()), Err("conn.scale_select"));
    }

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

    /// R02: the four capabilities are listed with their own state, and a
    /// capability nothing declares says so instead of offering a check.
    #[test]
    fn the_capability_rows_show_each_state_and_never_show_a_key() {
        let mut app = App::headless();
        let name = "TRACEDRAW_R02_UI_SECRET";
        let secret = "sk-test-secret";
        std::env::set_var(name, secret);
        app.settings.connections.text.key_ref = format!("env:{name}");
        app.settings.connections.text.model = "planner-1".into();
        app.settings.connections.image.key_ref = format!("env:{name}");
        app.settings.connections.image.model = "painter-2".into();

        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        for capability in CheckCapability::ALL {
            assert!(all.contains(&tr(capability.key())), "{capability:?}: {drawn:?}");
        }
        assert!(all.contains(&tr("conn.cap_state_unchecked")), "{drawn:?}");
        assert!(
            all.contains(&tr("conn.cap_unsupported_not_declared")),
            "an undeclared capability says so: {drawn:?}"
        );
        assert!(!all.contains(secret), "the key value was drawn: {all}");

        std::env::remove_var(name);
    }

    #[test]
    fn rechecking_hides_the_previous_reason_only_while_running() {
        use crate::assistant::capability_check::Unsupported;
        for (outcome, key) in [
            (Outcome::Failed(Failure::Unauthorized), "conn.cap_err_unauthorized"),
            (Outcome::Unsupported(Unsupported::NotDeclared), "conn.cap_unsupported_not_declared"),
        ] {
            assert_eq!(capability_reason(&outcome, true), None);
            assert_eq!(capability_reason(&outcome, false), Some(key));
        }
    }

    /// R02: a failed capability is shown closed with its reason, and the
    /// others keep their own state.
    #[test]
    fn a_failed_capability_is_shown_closed_with_its_reason() {
        let mut app = App::headless();
        app.settings.connections.text.model = "planner-1".into();
        app.settings.connections.image.model = "painter-2".into();
        let mut checks = CapabilityChecks::new();
        checks.record(
            CheckCapability::Text,
            Outcome::Failed(Failure::Unauthorized),
        );
        checks.record(
            CheckCapability::Image,
            Outcome::Passed {
                text: true,
                tools: false,
                model: Some("painter-2".to_string()),
            },
        );
        app.assistant_capabilities = crate::assistant::capability_panel::CapabilityPanel::with_checks(checks);

        let drawn = texts(&mut app, 320.0);
        let all = drawn.join("\n");
        assert!(all.contains(&tr("conn.cap_state_failed")), "{drawn:?}");
        assert!(all.contains(&tr("conn.cap_state_passed")), "{drawn:?}");
        assert!(all.contains(&tr("conn.cap_err_unauthorized")), "{drawn:?}");
        assert!(all.contains(&tr("conn.cap_again")), "{drawn:?}");
    }

    #[test]
    fn disabled_ai_blocks_new_and_repeated_capability_checks() {
        for language in ["en", "zh-CN"] {
            crate::i18n::with_thread_language(language, check_capability_buttons);
        }
    }

    fn check_capability_buttons() {
        let mut app = App::headless();
        // No session or environment key: a click that reaches start records
        // EmptySecret immediately, without sending a real request.
        app.settings.connections.text.key_ref.clear();
        app.settings.connections.image.key_ref.clear();
        let ctx = crate::theme::ui_context();
        let frame = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 680.0),
                    )),
                    ..Default::default()
                },
                |ui| capability_checks(app, ui, &Default::default()),
            );
            output.textures_delta.clear();
            output.shapes
        };
        for cap in [CheckCapability::Text, CheckCapability::Image] {
            app.settings.connections.text.text = cap == CheckCapability::Text;
            app.settings.connections.image.images = cap == CheckCapability::Image;
            for initial in [Outcome::Unchecked, Outcome::Failed(Failure::Unauthorized)] {
                let mut checks = CapabilityChecks::new();
                checks.record(cap, initial.clone());
                app.assistant_capabilities =
                    crate::assistant::capability_panel::CapabilityPanel::with_checks(checks);
                let label = tr(if initial.unchecked() {
                    "conn.cap_run"
                } else {
                    "conn.cap_again"
                });
                for enabled in [false, true] {
                    app.settings.ai_enabled = enabled;
                    frame(&mut app, vec![]);
                    let pos = frame(&mut app, vec![])
                        .iter()
                        .find_map(|clip| match &clip.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                Some(t.pos + t.galley.size() * 0.5)
                            }
                            _ => None,
                        })
                        .expect("declared capability button");
                    for pressed in [true, false] {
                        frame(
                            &mut app,
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                        );
                    }
                    let expected = if enabled {
                        Outcome::Failed(Failure::Config(ConfigError::EmptySecret))
                    } else {
                        initial.clone()
                    };
                    assert_eq!(app.assistant_capabilities.outcome(cap), &expected);
                    assert!(!app.assistant_capabilities.busy());
                }
            }
        }
    }
}
