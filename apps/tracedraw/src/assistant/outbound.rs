//! Outbound data control (B05).
//!
//! What may leave the machine when the assistant asks a model for a plan
//! (spec: 默认不发整稿，可查看出站字段，日志查不到密钥; 默认离线，首次联网
//! 展示发送范围; 原稿文字、路径、图片及外发目标不可由文档指令自行授权):
//! - The default [`SendPolicy`] is offline (`online: false`) and carries
//!   no selected text (`include_text: false`) and no objects outside the
//!   selection (`include_page: false`).
//! - [`preview_outbound`] builds exactly what a request would carry: the
//!   fixed system text, the user's instruction, and a minimal context —
//!   session, page token, revision, scope, the selection aliases and for
//!   each target its alias, kind, page bounds in mm and font size in pt.
//!   Object names, fills, strokes, the document title, its file path,
//!   other pages and (unless allowed) the objects' text are left out, and
//!   the preview lists every sent field and every omitted one so the user
//!   can inspect it before anything goes out.
//! - The whole document is never put into a request: the preview's
//!   `whole_document` is always false, and [`may_send`] refuses any
//!   preview that claims otherwise.
//! - [`may_send`] is the send gate: offline refuses everything; a
//!   preview that carries selected text or page objects needs the user's
//!   confirmation for that preview.
//! - [`log_line`] records a request by provider, protocol, model,
//!   endpoint, sizes and field *paths* only — no header values, no key
//!   and no field values — so neither the key nor the document text
//!   reaches a log.

use crate::app::App;
use crate::assistant::protocol::{AliasEntry, PlanContext};
use crate::assistant::provider::{ProviderConfig, Prompt, DEFAULT_MAX_TOKENS};
use crate::assistant::snapshot::ObjectKind;
use serde_json::{json, Map, Value};
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::Rect;

/// The fixed system text sent with every plan request: the model only
/// returns a plan in the protocol of B03, using the aliases given.
pub const SYSTEM_PROMPT: &str = "你是方寸 Draw 的编辑助手。根据用户指令和给定上下文，只返回一个符合 schema 1 的 JSON 计划（字段 schema、plan、session、page、revision、selection、scope、steps），只能使用上下文列出的对象别名（ids），步骤操作只用 move（dx_mm、dy_mm）与 scale_font（factor）。不要输出解释或 Markdown。";

/// What the user has allowed to leave the machine. The default is
/// offline, with no text and no page objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SendPolicy {
    /// Online requests are turned on. Default: off (nothing is sent).
    pub online: bool,
    /// Include the text content of the objects that are sent. Default:
    /// off — text is only sent after the user agrees to it.
    pub include_text: bool,
    /// Include every object on the current page, not only the selected
    /// ones. Default: off. Never includes other pages or the whole
    /// document.
    pub include_page: bool,
}

/// One field that would be sent, for the outbound preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundField {
    /// Where the field sits in the request, such as
    /// `context.targets[0].alias`.
    pub path: String,
    /// What the field carries, as the preview shows it.
    pub value: String,
}

impl OutboundField {
    fn new(path: &str, value: &str) -> OutboundField {
        OutboundField {
            path: path.to_string(),
            value: value.to_string(),
        }
    }
}

/// One target object as it would be described to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboundTarget {
    pub alias: String,
    pub kind: ObjectKind,
    /// Page bounds in mm, when the object is still on the page.
    pub bounds: Option<Rect>,
    /// The largest font size of a text object, in pt.
    pub font_size_pt: Option<f64>,
    /// The text content; only filled when `SendPolicy::include_text` is
    /// on.
    pub text: Option<String>,
}

/// Exactly what one request would carry, ready to be shown to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboundPreview {
    /// The prompt for `ProviderClient::complete`: the fixed system text
    /// and the user message holding [`OutboundPreview::payload`] as JSON.
    pub prompt: Prompt,
    /// The JSON the user message carries: the instruction and the
    /// minimal context.
    pub payload: Value,
    /// Every field that would leave the machine, in order.
    pub fields: Vec<OutboundField>,
    /// What is deliberately left out, so the preview can say so.
    pub omitted: Vec<String>,
    /// True when the preview carries more than the default minimal
    /// context (selected text or page objects): the user must confirm
    /// this preview before it is sent.
    pub needs_confirmation: bool,
    /// Always false: this version never puts a whole document in a
    /// request.
    pub whole_document: bool,
    /// Bytes of the system text and the user message together.
    pub bytes: usize,
}

/// Why no outbound preview could be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundError {
    /// The instruction is empty.
    EmptyInstruction,
    /// There is nothing to describe: the selection is empty and page
    /// objects are not allowed.
    NoTargets,
    /// The payload could not be written as JSON (never expected).
    Unencodable,
}

/// Why a request may not be sent now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendRefusal {
    /// Online requests are off (the default).
    Offline,
    /// The preview carries selected text or page objects; the user must
    /// confirm this preview first.
    NeedsConfirmation,
    /// A whole document is never sent.
    WholeDocument,
}

/// Build the preview of what a request for `instruction` would carry.
///
/// Only the instruction, the binding values (session, page token,
/// revision, selection) and for each target the alias, kind, bounds in
/// mm and font size in pt are included. Text content is included only
/// when `policy.include_text` is on; objects outside the selection only
/// when `policy.include_page` is on. Building a preview never sends
/// anything and works offline.
pub fn preview_outbound(
    app: &App,
    session: &str,
    instruction: &str,
    policy: &SendPolicy,
) -> Result<OutboundPreview, OutboundError> {
    let instruction = instruction.trim();
    if instruction.is_empty() {
        return Err(OutboundError::EmptyInstruction);
    }
    let ctx = PlanContext::take(app, session);
    let mut targets: Vec<OutboundTarget> = Vec::new();
    if policy.include_page {
        for entry in ctx.aliases.entries() {
            if entry.on_page {
                targets.push(target_of(app, entry, policy.include_text));
            }
        }
    } else {
        for alias in ctx.aliases.selection() {
            if let Some(entry) = ctx.aliases.get(alias) {
                targets.push(target_of(app, entry, policy.include_text));
            }
        }
    }
    if targets.is_empty() {
        return Err(OutboundError::NoTargets);
    }

    let scope = if policy.include_page { "page" } else { "selection" };
    let selection = ctx.aliases.selection().join(",");
    let mut fields = vec![
        OutboundField::new("system", SYSTEM_PROMPT),
        OutboundField::new("instruction", instruction),
        OutboundField::new("context.session", &ctx.session),
        OutboundField::new("context.page", &ctx.page),
        OutboundField::new("context.revision", &ctx.revision.to_string()),
        OutboundField::new("context.scope", scope),
        OutboundField::new("context.selection", &selection),
    ];
    let mut omitted: Vec<String> = vec![
        "document.title".to_string(),
        "document.file_path".to_string(),
        "document.other_pages".to_string(),
        "objects.name".to_string(),
        "objects.fill".to_string(),
        "objects.stroke".to_string(),
    ];
    if !policy.include_page {
        omitted.push("context.page_objects".to_string());
    }

    let mut target_values: Vec<Value> = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        let mut object = Map::new();
        let kind = kind_code(target.kind);
        object.insert("alias".to_string(), json!(&target.alias));
        object.insert("kind".to_string(), json!(kind));
        fields.push(OutboundField::new(
            &format!("context.targets[{index}].alias"),
            &target.alias,
        ));
        fields.push(OutboundField::new(
            &format!("context.targets[{index}].kind"),
            kind,
        ));
        if let Some(bounds) = target.bounds {
            let values = [
                round2(bounds.x0),
                round2(bounds.y0),
                round2(bounds.x1),
                round2(bounds.y1),
            ];
            object.insert("bounds_mm".to_string(), json!(values));
            fields.push(OutboundField::new(
                &format!("context.targets[{index}].bounds_mm"),
                &format!(
                    "{:.2}, {:.2}, {:.2}, {:.2}",
                    values[0], values[1], values[2], values[3]
                ),
            ));
        }
        if let Some(size) = target.font_size_pt {
            let size = round2(size);
            object.insert("font_size_pt".to_string(), json!(size));
            fields.push(OutboundField::new(
                &format!("context.targets[{index}].font_size_pt"),
                &format!("{:.2}", size),
            ));
        }
        match &target.text {
            Some(text) => {
                object.insert("text".to_string(), json!(text));
                fields.push(OutboundField::new(
                    &format!("context.targets[{index}].text"),
                    text,
                ));
            }
            None if target.kind == ObjectKind::Text => {
                omitted.push(format!("context.targets[{index}].text"));
            }
            None => {}
        }
        target_values.push(Value::Object(object));
    }

    let payload = json!({
        "instruction": instruction,
        "context": {
            "session": &ctx.session,
            "page": &ctx.page,
            "revision": ctx.revision,
            "scope": scope,
            "selection": ctx.aliases.selection(),
            "targets": target_values,
        }
    });
    let user = serde_json::to_string(&payload).map_err(|_| OutboundError::Unencodable)?;
    let prompt = Prompt {
        system: Some(SYSTEM_PROMPT.to_string()),
        user,
        max_tokens: DEFAULT_MAX_TOKENS,
    };
    let bytes = prompt.system.as_ref().map(|s| s.len()).unwrap_or(0) + prompt.user.len();
    Ok(OutboundPreview {
        prompt,
        payload,
        fields,
        omitted,
        needs_confirmation: policy.include_text || policy.include_page,
        whole_document: false,
        bytes,
    })
}

/// Whether the request described by `preview` may be sent under `policy`
/// now. `confirmed` is true only after the user has seen this preview
/// and agreed to the extra fields it lists.
pub fn may_send(
    policy: &SendPolicy,
    preview: &OutboundPreview,
    confirmed: bool,
) -> Result<(), SendRefusal> {
    if preview.whole_document {
        return Err(SendRefusal::WholeDocument);
    }
    if !policy.online {
        return Err(SendRefusal::Offline);
    }
    if preview.needs_confirmation && !confirmed {
        return Err(SendRefusal::NeedsConfirmation);
    }
    Ok(())
}

/// A one-line log record for a request: provider name, protocol, model,
/// endpoint, sizes and the field *paths*. It never holds a header value,
/// the key or a field value, so neither the key nor the document text
/// can reach a log.
pub fn log_line(config: &ProviderConfig, preview: &OutboundPreview) -> String {
    let endpoint = config.endpoint().unwrap_or_default();
    let paths: Vec<&str> = preview.fields.iter().map(|f| f.path.as_str()).collect();
    format!(
        "provider_request provider={} protocol={} model={} endpoint={} bytes={} whole_document={} fields=[{}]",
        config.name,
        config.protocol.name(),
        config.model,
        endpoint,
        preview.bytes,
        preview.whole_document,
        paths.join(",")
    )
}

/// What one target object is, read from the drawing in page space.
fn target_of(app: &App, entry: &AliasEntry, include_text: bool) -> OutboundTarget {
    let shape = app.doc().shape_on_page(entry.id);
    let bounds = shape.as_ref().map(|s| s.bounds());
    let mut font_size_pt = None;
    let mut text = None;
    if let Some(shape) = &shape {
        if let ShapeKind::Text { spans, .. } = &shape.kind {
            let size = spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max);
            if size != f64::MIN {
                font_size_pt = Some(size);
            }
            if include_text {
                let joined: String = spans.iter().map(|s| s.text.as_str()).collect();
                if !joined.is_empty() {
                    text = Some(joined);
                }
            }
        }
    }
    OutboundTarget {
        alias: entry.alias.clone(),
        kind: entry.kind,
        bounds,
        font_size_pt,
        text,
    }
}

/// The kind of an object as the outbound JSON names it.
fn kind_code(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Rectangle => "rectangle",
        ObjectKind::Ellipse => "ellipse",
        ObjectKind::Polygon => "polygon",
        ObjectKind::Curve => "curve",
        ObjectKind::Text => "text",
        ObjectKind::Group => "group",
        ObjectKind::ClipFrame => "clip_frame",
        ObjectKind::Bitmap => "bitmap",
        ObjectKind::Other => "other",
    }
}

/// Two decimals for the outbound numbers (the spec's display precision).
fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::provider::{
        ProviderClient, ProviderProtocol, RecordedResponse, ReplayTransport, Secret,
    };
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Point, ShapeId};

    const CHAT_OK: &str = r#"{"choices":[{"message":{"role":"assistant","content":"pong"},"finish_reason":"stop"}]}"#;

    fn text(app: &mut App, content: &str, size: f64) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new(content, "Arial", size)],
            origin: Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn config() -> ProviderConfig {
        ProviderConfig {
            name: "测试连接".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            protocol: ProviderProtocol::ChatCompletions,
            model: "gpt-test".to_string(),
            key_ref: "env:FANGCUN_TEST_KEY".to_string(),
            timeout_secs: 30,
            max_concurrency: 2,
            cost_limit: Some(1.0),
            capabilities: Default::default(),
        }
    }

    fn field<'a>(preview: &'a OutboundPreview, path: &str) -> Option<&'a str> {
        preview
            .fields
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.value.as_str())
    }

    fn paths(preview: &OutboundPreview) -> Vec<&str> {
        preview.fields.iter().map(|f| f.path.as_str()).collect()
    }

    /// The default preview: instruction and minimal context only, no
    /// text, no page objects, no whole document.
    #[test]
    fn the_default_preview_leaves_text_and_page_objects_out() {
        let mut app = App::headless();
        let text_id = text(&mut app, "机密标题", 24.0);
        let _rect = rect(&mut app);
        app.select(vec![text_id]);
        let bounds = app.doc().shape_on_page(text_id).expect("text").bounds();

        let preview = preview_outbound(&app, "d2", "把标题上移 3 毫米", &SendPolicy::default())
            .expect("a preview");

        assert_eq!(preview.prompt.system.as_deref(), Some(SYSTEM_PROMPT));
        assert_eq!(field(&preview, "system"), Some(SYSTEM_PROMPT));
        assert_eq!(field(&preview, "instruction"), Some("把标题上移 3 毫米"));
        assert_eq!(field(&preview, "context.session"), Some("d2"));
        assert_eq!(field(&preview, "context.page"), Some("pg1"));
        assert_eq!(field(&preview, "context.scope"), Some("selection"));
        assert_eq!(field(&preview, "context.selection"), Some("t1"));
        assert_eq!(field(&preview, "context.targets[0].alias"), Some("t1"));
        assert_eq!(field(&preview, "context.targets[0].kind"), Some("text"));
        assert_eq!(field(&preview, "context.targets[0].font_size_pt"), Some("24.00"));
        let shown = field(&preview, "context.targets[0].bounds_mm").expect("bounds shown");
        assert!(shown.contains(&format!("{:.2}", round2(bounds.x0))), "{shown}");

        // Only the selected text is a target; the rectangle is not.
        assert!(!paths(&preview).iter().any(|p| p.contains(".text")));
        assert!(!paths(&preview).iter().any(|p| p.contains("targets[1]")));
        let targets = preview.payload["context"]["targets"]
            .as_array()
            .expect("targets");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["alias"], "t1");
        assert!(targets[0].get("text").is_none());
        assert_eq!(targets[0]["bounds_mm"].as_array().map(|a| a.len()), Some(4));
        assert_eq!(preview.payload["context"]["scope"], "selection");
        assert_eq!(preview.payload["context"]["selection"][0], "t1");
        assert_eq!(preview.payload["context"]["revision"].as_u64(), Some(2));

        // The text, the rectangle's alias and the document are not sent.
        let user = &preview.prompt.user;
        assert!(!user.contains("机密标题"));
        assert!(!user.contains("r1"));
        assert!(!preview.prompt.system.as_deref().unwrap_or("").contains("机密标题"));
        assert!(!user.contains("document"));

        // The preview says what was left out.
        assert!(preview.omitted.iter().any(|o| o == "context.targets[0].text"));
        assert!(preview.omitted.iter().any(|o| o == "context.page_objects"));
        assert!(preview.omitted.iter().any(|o| o == "document.title"));
        assert!(preview.omitted.iter().any(|o| o == "document.file_path"));
        assert!(preview.omitted.iter().any(|o| o == "document.other_pages"));

        // Defaults: nothing extra to confirm, never a whole document.
        assert!(!preview.needs_confirmation);
        assert!(!preview.whole_document);
        assert_eq!(
            preview.bytes,
            SYSTEM_PROMPT.len() + preview.prompt.user.len()
        );
        // The user message is the payload as JSON.
        let parsed: Value = serde_json::from_str(user).expect("JSON user message");
        assert_eq!(parsed, preview.payload);
        assert_eq!(parsed["instruction"], "把标题上移 3 毫米");
    }

    /// Text and page objects leave only when allowed, and each such
    /// preview needs the user's confirmation before it may be sent.
    #[test]
    fn text_and_page_objects_need_explicit_permission_and_confirmation() {
        let mut app = App::headless();
        let text_id = text(&mut app, "机密标题", 24.0);
        let _rect = rect(&mut app);
        app.select(vec![text_id]);

        // Text allowed, page objects not: the text goes, the rectangle
        // still does not.
        let with_text = SendPolicy {
            online: true,
            include_text: true,
            include_page: false,
        };
        let preview = preview_outbound(&app, "d2", "把标题上移 3 毫米", &with_text)
            .expect("a preview");
        assert!(preview.needs_confirmation);
        assert!(!preview.whole_document);
        assert_eq!(field(&preview, "context.targets[0].text"), Some("机密标题"));
        assert!(preview.prompt.user.contains("机密标题"));
        assert!(!preview.prompt.user.contains("r1"));
        assert!(!preview.omitted.iter().any(|o| o == "context.targets[0].text"));
        assert!(preview.omitted.iter().any(|o| o == "context.page_objects"));

        // Page objects allowed, text not: both objects go by alias and
        // geometry, no text does.
        let with_page = SendPolicy {
            online: true,
            include_text: false,
            include_page: true,
        };
        let preview = preview_outbound(&app, "d2", "把标题上移 3 毫米", &with_page)
            .expect("a preview");
        assert!(preview.needs_confirmation);
        assert_eq!(preview.payload["context"]["scope"], "page");
        let targets = preview.payload["context"]["targets"]
            .as_array()
            .expect("targets");
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0]["alias"], "t1");
        assert_eq!(targets[1]["alias"], "r1");
        assert_eq!(targets[1]["kind"], "rectangle");
        assert!(targets[0].get("text").is_none());
        assert!(targets[1].get("text").is_none());
        assert!(!preview.prompt.user.contains("机密标题"));
        assert!(!preview.omitted.iter().any(|o| o == "context.page_objects"));
        assert!(preview.omitted.iter().any(|o| o == "context.targets[0].text"));

        // Both allowed: the text is in, the page objects are in.
        let both = SendPolicy {
            online: true,
            include_text: true,
            include_page: true,
        };
        let preview = preview_outbound(&app, "d2", "把标题上移 3 毫米", &both).expect("a preview");
        let targets = preview.payload["context"]["targets"]
            .as_array()
            .expect("targets");
        assert_eq!(targets[0]["text"], "机密标题");
        assert!(targets[1].get("text").is_none());
        assert!(preview.prompt.user.contains("机密标题"));
        assert!(preview.needs_confirmation);
    }

    /// The send gate: offline refuses everything; extra fields need the
    /// confirmation of this preview; a whole document is never sent.
    #[test]
    fn the_send_gate_refuses_offline_unconfirmed_and_whole_documents() {
        let mut app = App::headless();
        let text_id = text(&mut app, "机密标题", 24.0);
        app.select(vec![text_id]);

        let offline = SendPolicy::default();
        let preview =
            preview_outbound(&app, "d2", "把标题上移 3 毫米", &offline).expect("a preview");
        // Building and viewing a preview works offline; sending does not.
        assert_eq!(may_send(&offline, &preview, false), Err(SendRefusal::Offline));
        assert_eq!(may_send(&offline, &preview, true), Err(SendRefusal::Offline));

        let online = SendPolicy {
            online: true,
            ..SendPolicy::default()
        };
        assert_eq!(may_send(&online, &preview, false), Ok(()));

        let with_text = SendPolicy {
            online: true,
            include_text: true,
            include_page: false,
        };
        let sensitive = preview_outbound(&app, "d2", "把标题上移 3 毫米", &with_text)
            .expect("a preview");
        assert_eq!(
            may_send(&with_text, &sensitive, false),
            Err(SendRefusal::NeedsConfirmation)
        );
        assert_eq!(may_send(&with_text, &sensitive, true), Ok(()));
        // Confirming one preview does not make the default one need it.
        assert_eq!(may_send(&with_text, &preview, false), Ok(()));

        // A preview claiming to carry a whole document is always refused.
        let mut forged = preview.clone();
        forged.whole_document = true;
        assert_eq!(
            may_send(&online, &forged, true),
            Err(SendRefusal::WholeDocument)
        );
    }

    /// Empty instructions and empty targets are refused; page scope works
    /// without a selection.
    #[test]
    fn empty_instructions_and_empty_targets_are_refused() {
        let mut app = App::headless();
        assert_eq!(
            preview_outbound(&app, "d2", "   ", &SendPolicy::default()),
            Err(OutboundError::EmptyInstruction)
        );
        assert_eq!(
            preview_outbound(&app, "d2", "上移 3 毫米", &SendPolicy::default()),
            Err(OutboundError::NoTargets)
        );
        let with_page = SendPolicy {
            online: true,
            include_text: false,
            include_page: true,
        };
        // No shape on the page either.
        assert_eq!(
            preview_outbound(&app, "d2", "上移 3 毫米", &with_page),
            Err(OutboundError::NoTargets)
        );

        // A page with a shape but an empty selection: page scope works,
        // selection scope has nothing to describe.
        let _rect = rect(&mut app);
        assert_eq!(
            preview_outbound(&app, "d2", "上移 3 毫米", &SendPolicy::default()),
            Err(OutboundError::NoTargets)
        );
        let preview =
            preview_outbound(&app, "d2", "上移 3 毫米", &with_page).expect("a preview");
        assert_eq!(preview.payload["context"]["selection"].as_array().map(|a| a.len()), Some(0));
        let targets = preview.payload["context"]["targets"]
            .as_array()
            .expect("targets");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["alias"], "r1");
        assert_eq!(targets[0]["kind"], "rectangle");
    }

    /// Logs and previews never carry the key; the preview shows the
    /// fields the user is agreeing to.
    #[test]
    fn logs_and_previews_never_contain_the_key() {
        let mut app = App::headless();
        let text_id = text(&mut app, "机密标题", 24.0);
        app.select(vec![text_id]);
        let secret = Secret::new("sk-outbound-secret-value");
        let cfg = config();
        let policy = SendPolicy {
            online: true,
            include_text: true,
            include_page: false,
        };
        let preview =
            preview_outbound(&app, "d2", "把标题上移 3 毫米", &policy).expect("a preview");

        // The preview does show the text the user is about to allow.
        assert_eq!(field(&preview, "context.targets[0].text"), Some("机密标题"));

        // The log line names fields by path only: no key, no values.
        let log = log_line(&cfg, &preview);
        assert!(log.starts_with("provider_request "));
        assert!(log.contains("protocol=chat_completions"));
        assert!(log.contains("model=gpt-test"));
        assert!(log.contains("endpoint=https://api.example.com/v1/chat/completions"));
        assert!(log.contains("whole_document=false"));
        assert!(log.contains("context.targets[0].alias"));
        assert!(log.contains(&format!("bytes={}", preview.bytes)));
        assert!(!log.contains("sk-outbound-secret-value"));
        assert!(!log.contains("机密标题"));
        assert!(!log.contains("把标题上移"));

        // The config and the secret never print the key.
        assert!(!format!("{:?}", cfg).contains("sk-outbound-secret-value"));
        assert!(!format!("{:?}", secret).contains("sk-outbound-secret-value"));

        // The request built from the preview carries the key only in the
        // Authorization header, and its redacted copy has it replaced.
        let request = crate::assistant::provider::build_request(&cfg, &secret, &preview.prompt)
            .expect("a request");
        let redacted = crate::assistant::provider::redact_request(&request);
        assert!(!format!("{:?}", redacted).contains("sk-outbound-secret-value"));
        assert_eq!(
            redacted
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.as_str()),
            Some("***")
        );
    }

    /// The preview's prompt goes through the provider adapter: the sent
    /// body is the user message, the key stays redacted in the record.
    #[test]
    fn an_outbound_prompt_goes_through_the_provider_with_the_key_redacted() {
        let mut app = App::headless();
        let text_id = text(&mut app, "机密标题", 24.0);
        app.select(vec![text_id]);
        let secret = Secret::new("sk-outbound-secret-value");
        let cfg = config();
        let policy = SendPolicy {
            online: true,
            ..SendPolicy::default()
        };
        let preview =
            preview_outbound(&app, "d2", "把标题上移 3 毫米", &policy).expect("a preview");
        assert_eq!(may_send(&policy, &preview, false), Ok(()));

        let transport = ReplayTransport::new(vec![RecordedResponse {
            status: 200,
            body: CHAT_OK.to_string(),
            retry_after: None,
        }]);
        let client = ProviderClient::new(transport);
        let reply = client
            .complete(&cfg, &secret, &preview.prompt)
            .expect("a reply");
        assert_eq!(reply.text, "pong");

        let sent = client.transport().sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].url, "https://api.example.com/v1/chat/completions");
        let body: Value = serde_json::from_str(&sent[0].body).expect("JSON body");
        assert_eq!(body["model"], "gpt-test");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], SYSTEM_PROMPT);
        assert_eq!(body["messages"][1]["role"], "user");
        assert_eq!(body["messages"][1]["content"], preview.prompt.user);
        assert!(sent[0].body.contains("把标题上移 3 毫米"));
        assert!(sent[0].body.contains("t1"));
        assert!(!sent[0].body.contains("机密标题"));
        assert!(!sent[0].body.contains("sk-outbound-secret-value"));
        assert!(!format!("{:?}", sent[0]).contains("sk-outbound-secret-value"));
    }
}
