//! The model provider adapter (B04).
//!
//! One compatible interface for the services the Fangcun Assistant can
//! talk to (spec: 第三方 API 与 AI 生图). The module is pure logic plus a
//! small transport boundary, so it is testable without a network:
//! - [`ProviderConfig`] is one connection: name, base URL, protocol,
//!   model id, key reference, timeout, concurrency, cost limit and
//!   capability flags. It stores only a *reference* to the key
//!   (`key_ref`), never the key itself.
//! - [`BaseUrl`] keeps proxy sub-paths, normalizes the trailing slash and
//!   appends each API path once (no doubled `/v1`); plain HTTP is only
//!   accepted for loopback hosts (`localhost`, `127.0.0.1`, `[::1]`),
//!   and user info in the URL is refused.
//! - [`build_request`] writes the Chat Completions (`/chat/completions`)
//!   or Responses (`/responses`) request body and attaches the
//!   `Authorization` header to the configured origin only. The shared
//!   `net` transport does not forward `Authorization` on cross-host
//!   redirects (ureq's default), and the browser fetch follows the fetch
//!   rules that strip it across origins.
//! - [`ProviderClient`] sends through a [`Transport`]:
//!   [`ReplayTransport`] replays recorded responses offline (from a JSON
//!   fixture), [`NetTransport`] uses the app's `net::send`. HTTP status
//!   is classified: 401/403 check the key, 404 check the path or the
//!   model, 429 carries the wait in seconds, a timeout is [`Timeout`]
//!   (a billed request's outcome is unknown and it must not be retried
//!   automatically).
//! - [`Secret`] never prints itself: its `Debug` and `Display` show
//!   `***`, and [`redact_request`] masks every request header except
//!   `Content-Type` / `Accept` and strips the URL query string from
//!   requests kept for display or replay, so neither logs nor the
//!   interface can show the key.
//! - [`parse_reply`] reads the answer of either protocol: text content
//!   and tool calls (`tool_calls` for Chat Completions, `function_call`
//!   items for Responses). The plan JSON a model returns is then checked
//!   by `assistant::protocol::validate` (B03).

use crate::net::{HttpRequest, HttpResponse};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;

/// The default timeout of a request, in seconds (spec: 网络超时默认 30 秒).
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
/// The longest timeout a connection may set, in seconds.
pub const MAX_TIMEOUT_SECS: u64 = 600;
/// The most concurrent requests a connection may allow.
pub const MAX_CONCURRENCY: u32 = 16;
/// The output token cap of an ordinary prompt.
pub const DEFAULT_MAX_TOKENS: u32 = 512;
/// The output token cap of the connection test.
pub const CONNECTION_MAX_TOKENS: u32 = 16;
/// How much of the connection test's reply text the report keeps.
pub const CONNECTION_REPLY_CHARS: usize = 80;
/// The most answer bytes a request reads.
pub const MAX_RESPONSE_BYTES: u64 = 1 << 20;

/// The wire protocol of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderProtocol {
    /// OpenAI-compatible Chat Completions: `POST /chat/completions`.
    ChatCompletions,
    /// OpenAI Responses: `POST /responses`.
    Responses,
}

impl ProviderProtocol {
    /// The protocol's name in the interface and the settings.
    pub fn name(self) -> &'static str {
        match self {
            ProviderProtocol::ChatCompletions => "chat_completions",
            ProviderProtocol::Responses => "responses",
        }
    }

    /// The protocol named `text`, if it is one the adapter speaks.
    pub fn parse(text: &str) -> Option<ProviderProtocol> {
        match text {
            "chat_completions" => Some(ProviderProtocol::ChatCompletions),
            "responses" => Some(ProviderProtocol::Responses),
            _ => None,
        }
    }

    /// The API path appended to the base URL.
    pub fn path(self) -> &'static str {
        match self {
            ProviderProtocol::ChatCompletions => "/chat/completions",
            ProviderProtocol::Responses => "/responses",
        }
    }
}

/// What a connection says it can do. The connection test reports what it
/// actually confirmed; `images` is never confirmed by a text test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub text: bool,
    pub tools: bool,
    pub images: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Capabilities {
            text: true,
            tools: false,
            images: false,
        }
    }
}

/// One connection's settings. The key itself is not part of the settings:
/// `key_ref` only names where the host keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConfig {
    pub name: String,
    pub base_url: String,
    pub protocol: ProviderProtocol,
    pub model: String,
    /// Where the key is kept (for example `env:OPENAI_API_KEY`), never
    /// the key.
    pub key_ref: String,
    pub timeout_secs: u64,
    pub max_concurrency: u32,
    /// The spending cap, in the user's currency unit; `None` when no cap
    /// is set.
    pub cost_limit: Option<f64>,
    pub capabilities: Capabilities,
}

/// Why a connection's settings were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    EmptyName,
    EmptyModel,
    EmptyKeyRef,
    /// The resolved key is empty.
    EmptySecret,
    /// The base URL is not `https://host[:port][/sub-path]`.
    BadBaseUrl,
    /// Plain HTTP was given for a host that is not a loopback address.
    NotHttps,
    /// The base URL carries `user:password@`.
    UserInfoNotAllowed,
    ZeroTimeout,
    TimeoutTooLong,
    ZeroConcurrency,
    TooMuchConcurrency,
    BadCostLimit,
}

/// A parsed base URL: scheme, host, optional port and an optional proxy
/// sub-path without its trailing slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseUrl {
    scheme: String,
    host: String,
    port: Option<u16>,
    path: String,
    loopback: bool,
}

impl BaseUrl {
    /// Parse `text`: `https://host[:port][/sub-path]` by default; plain
    /// `http://` only for `localhost`, `127.0.0.1` and `[::1]` (local
    /// development). Query strings, fragments and user info are refused.
    pub fn parse(text: &str) -> Result<BaseUrl, ConfigError> {
        let text = text.trim();
        if text.is_empty() || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ConfigError::BadBaseUrl);
        }
        let Some((scheme_raw, rest)) = text.split_once("://") else {
            return Err(ConfigError::BadBaseUrl);
        };
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "https" && scheme != "http" {
            return Err(ConfigError::BadBaseUrl);
        }
        if rest.contains('?') || rest.contains('#') {
            return Err(ConfigError::BadBaseUrl);
        }
        let (authority, path_raw) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        if authority.is_empty() {
            return Err(ConfigError::BadBaseUrl);
        }
        if authority.contains('@') {
            return Err(ConfigError::UserInfoNotAllowed);
        }

        let (host_raw, port_raw, bracketed) = if let Some(after) = authority.strip_prefix('[') {
            let Some(close) = after.find(']') else {
                return Err(ConfigError::BadBaseUrl);
            };
            let host = &after[..close];
            let tail = &after[close + 1..];
            let port = if tail.is_empty() {
                None
            } else if let Some(port) = tail.strip_prefix(':') {
                Some(port)
            } else {
                return Err(ConfigError::BadBaseUrl);
            };
            (host, port, true)
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port), false),
                None => (authority, None, false),
            }
        };
        if host_raw.is_empty() {
            return Err(ConfigError::BadBaseUrl);
        }
        let host = host_raw.to_ascii_lowercase();
        let host_ok = host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
        if !host_ok || (!bracketed && host.contains(':')) {
            return Err(ConfigError::BadBaseUrl);
        }
        let port = match port_raw {
            None => None,
            Some(port) => {
                let value: u16 = port.parse().map_err(|_| ConfigError::BadBaseUrl)?;
                if value == 0 {
                    return Err(ConfigError::BadBaseUrl);
                }
                Some(value)
            }
        };
        let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1");
        if scheme == "http" && !loopback {
            return Err(ConfigError::NotHttps);
        }
        if path_raw.contains("//") {
            return Err(ConfigError::BadBaseUrl);
        }
        let path = path_raw.trim_end_matches('/').to_string();
        Ok(BaseUrl {
            scheme,
            host,
            port,
            path,
            loopback,
        })
    }

    /// `scheme://host[:port]`, with an IPv6 host in brackets.
    pub fn origin(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        match self.port {
            Some(port) => format!("{}://{}:{}", self.scheme, host, port),
            None => format!("{}://{}", self.scheme, host),
        }
    }

    /// The proxy sub-path without its trailing slash (`""` or `/v1`).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the host is a loopback address (plain HTTP allowed).
    pub fn is_loopback(&self) -> bool {
        self.loopback
    }

    /// The URL of an API `path` (starting with `/`) under this base: the
    /// proxy sub-path is kept and the API path is appended once.
    pub fn endpoint(&self, path: &str) -> String {
        format!("{}{}{}", self.origin(), self.path, path)
    }
}

impl fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.origin(), self.path)
    }
}

impl ProviderConfig {
    /// Check every setting and return the parsed base URL.
    pub fn validate(&self) -> Result<BaseUrl, ConfigError> {
        if self.name.trim().is_empty() {
            return Err(ConfigError::EmptyName);
        }
        if self.model.trim().is_empty() {
            return Err(ConfigError::EmptyModel);
        }
        if self.key_ref.trim().is_empty() {
            return Err(ConfigError::EmptyKeyRef);
        }
        if self.timeout_secs == 0 {
            return Err(ConfigError::ZeroTimeout);
        }
        if self.timeout_secs > MAX_TIMEOUT_SECS {
            return Err(ConfigError::TimeoutTooLong);
        }
        if self.max_concurrency == 0 {
            return Err(ConfigError::ZeroConcurrency);
        }
        if self.max_concurrency > MAX_CONCURRENCY {
            return Err(ConfigError::TooMuchConcurrency);
        }
        if let Some(limit) = self.cost_limit {
            if !limit.is_finite() || limit < 0.0 {
                return Err(ConfigError::BadCostLimit);
            }
        }
        BaseUrl::parse(&self.base_url)
    }

    /// The full URL of this connection's endpoint.
    pub fn endpoint(&self) -> Result<String, ConfigError> {
        let base = self.validate()?;
        Ok(base.endpoint(self.protocol.path()))
    }
}

/// A secret value (an API key). It never shows itself in debug output or
/// logs: both `Debug` and `Display` print `***`. Only [`Secret::expose`]
/// returns the value, for building the `Authorization` header.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Secret {
        Secret(value.into())
    }

    /// The value itself. Never log or show what this returns.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the secret is empty or only spaces.
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// What one prompt asks the model: an optional system text, the user
/// text, and the output token cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub system: Option<String>,
    pub user: String,
    pub max_tokens: u32,
}

impl Prompt {
    /// A prompt with a default output token cap.
    pub fn simple(user: &str) -> Prompt {
        Prompt {
            system: None,
            user: user.to_string(),
            max_tokens: DEFAULT_MAX_TOKENS,
        }
    }
}

/// One tool call the model asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The JSON arguments as the model sent them (a JSON string in both
    /// protocols).
    pub arguments: String,
}

/// What the model answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderReply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub model: Option<String>,
    /// Why generation stopped, when the service says (`stop`,
    /// `tool_calls`, `completed`, ...).
    pub finish_reason: Option<String>,
}

/// Why a request failed or was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// The settings or the resolved key are not usable.
    Config(ConfigError),
    /// The request could not be sent or no answer came.
    Transport(String),
    /// The request timed out. The outcome of a billed request is unknown
    /// and it must not be retried automatically.
    Timeout,
    /// 401 or 403: the service refused the key; check the key.
    Unauthorized,
    /// 404: check the base URL path or the model id.
    NotFound,
    /// 429: too many requests; wait `retry_after_secs` when the service
    /// gave a `Retry-After` in seconds.
    RateLimited { retry_after_secs: Option<u64> },
    /// Any other non-success status.
    Http { status: u16 },
    /// The answer did not have the shape the protocol expects.
    BadResponse,
}

/// The result of a successful connection test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionReport {
    /// The service accepted the key (otherwise the test failed with
    /// [`ProviderError::Unauthorized`] or another error).
    pub authorized: bool,
    /// The answer carried text.
    pub text: bool,
    /// The answer carried a tool call (the request offers the `ping`
    /// tool when the connection's `capabilities.tools` is on).
    pub tools: bool,
    /// Never set by a text test: only a dedicated image check may prove
    /// image support (spec: 仅能列模型不代表支持生图).
    pub images: bool,
    /// Up to [`CONNECTION_REPLY_CHARS`] characters of the reply text.
    pub reply: String,
    pub model: Option<String>,
}

/// Build the HTTP request for `prompt` on `config`, with the
/// `Authorization` header taken from `secret` (attached to the configured
/// origin only).
pub fn build_request(
    config: &ProviderConfig,
    secret: &Secret,
    prompt: &Prompt,
) -> Result<HttpRequest, ProviderError> {
    request_with_body(config, secret, &build_body(config, prompt))
}

fn request_with_body(
    config: &ProviderConfig,
    secret: &Secret,
    body: &Value,
) -> Result<HttpRequest, ProviderError> {
    let base = config.validate().map_err(ProviderError::Config)?;
    if secret.is_empty() {
        return Err(ProviderError::Config(ConfigError::EmptySecret));
    }
    let url = base.endpoint(config.protocol.path());
    let body = serde_json::to_string(body).map_err(|_| ProviderError::BadResponse)?;
    Ok(HttpRequest {
        method: "POST",
        url,
        headers: vec![
            (
                "Authorization".to_string(),
                format!("Bearer {}", secret.expose()),
            ),
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "application/json".to_string()),
        ],
        body,
        bytes: Vec::new(),
    })
}

/// The JSON body of a request in the connection's protocol.
fn build_body(config: &ProviderConfig, prompt: &Prompt) -> Value {
    match config.protocol {
        ProviderProtocol::ChatCompletions => {
            let mut messages = Vec::new();
            if let Some(system) = &prompt.system {
                messages.push(json!({"role": "system", "content": system}));
            }
            messages.push(json!({"role": "user", "content": &prompt.user}));
            let mut body = json!({
                "model": &config.model,
                "messages": messages,
                "max_tokens": prompt.max_tokens,
                "stream": false,
            });
            if config.capabilities.tools {
                body["tools"] = json!([ping_tool_chat()]);
                body["tool_choice"] = json!("auto");
            }
            body
        }
        ProviderProtocol::Responses => {
            let input = match &prompt.system {
                Some(system) => format!("{}\n\n{}", system, prompt.user),
                None => prompt.user.clone(),
            };
            let mut body = json!({
                "model": &config.model,
                "input": input,
                "max_output_tokens": prompt.max_tokens,
                "stream": false,
            });
            if config.capabilities.tools {
                body["tools"] = json!([ping_tool_responses()]);
            }
            body
        }
    }
}

/// The tiny tool the connection test offers when the connection says it
/// supports tools: a model that calls it confirms the tools capability.
fn ping_tool_chat() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "ping",
            "description": "Reply to the connection test by calling this tool.",
            "parameters": {"type": "object", "properties": {}}
        }
    })
}

fn ping_tool_responses() -> Value {
    json!({
        "type": "function",
        "name": "ping",
        "description": "Reply to the connection test by calling this tool.",
        "parameters": {"type": "object", "properties": {}}
    })
}

/// Read an answer body in the connection's protocol: its text, its tool
/// calls, the model and why it stopped.
pub fn parse_reply(protocol: ProviderProtocol, body: &str) -> Result<ProviderReply, ProviderError> {
    let value: Value = serde_json::from_str(body).map_err(|_| ProviderError::BadResponse)?;
    match protocol {
        ProviderProtocol::ChatCompletions => parse_chat_reply(&value),
        ProviderProtocol::Responses => parse_responses_reply(&value),
    }
}

fn parse_chat_reply(value: &Value) -> Result<ProviderReply, ProviderError> {
    let root = value.as_object().ok_or(ProviderError::BadResponse)?;
    let choices = root
        .get("choices")
        .and_then(Value::as_array)
        .ok_or(ProviderError::BadResponse)?;
    let first = choices
        .first()
        .and_then(Value::as_object)
        .ok_or(ProviderError::BadResponse)?;
    let message = first
        .get("message")
        .and_then(Value::as_object)
        .ok_or(ProviderError::BadResponse)?;
    let text = message
        .get("content")
        .map(content_text)
        .unwrap_or_default();
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let Some(object) = call.as_object() else {
                continue;
            };
            let function = object.get("function").and_then(Value::as_object);
            let Some(name) = function
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
            else {
                continue;
            };
            let arguments = function
                .and_then(|f| f.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            tool_calls.push(ToolCall {
                id,
                name: name.to_string(),
                arguments,
            });
        }
    }
    if text.trim().is_empty() && tool_calls.is_empty() {
        return Err(ProviderError::BadResponse);
    }
    Ok(ProviderReply {
        text,
        tool_calls,
        model: root
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        finish_reason: first
            .get("finish_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn parse_responses_reply(value: &Value) -> Result<ProviderReply, ProviderError> {
    let root = value.as_object().ok_or(ProviderError::BadResponse)?;
    let output = root
        .get("output")
        .and_then(Value::as_array)
        .ok_or(ProviderError::BadResponse)?;
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    for item in output {
        let Some(object) = item.as_object() else {
            continue;
        };
        match object.get("type").and_then(Value::as_str).unwrap_or("") {
            "message" => {
                if let Some(content) = object.get("content") {
                    text.push_str(&content_text(content));
                }
            }
            "function_call" => {
                let name = object
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = object
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let id = object
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| object.get("id").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                tool_calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            _ => {}
        }
    }
    Ok(ProviderReply {
        text,
        tool_calls,
        model: root
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        finish_reason: root
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Text of a message `content`: a string, or an array of text parts.
fn content_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                let Some(object) = part.as_object() else {
                    continue;
                };
                let kind = object.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "text" || kind == "output_text" {
                    if let Some(text) = object.get("text").and_then(Value::as_str) {
                        out.push_str(text);
                    }
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Classify a non-success HTTP status of a provider answer.
pub fn classify_status(status: u16, retry_after: Option<&str>) -> ProviderError {
    match status {
        401 | 403 => ProviderError::Unauthorized,
        404 => ProviderError::NotFound,
        429 => ProviderError::RateLimited {
            retry_after_secs: parse_retry_after(retry_after),
        },
        other => ProviderError::Http { status: other },
    }
}

/// The wait a `Retry-After` header asks for, in seconds (the integer
/// form; an HTTP date is not interpreted here).
fn parse_retry_after(value: Option<&str>) -> Option<u64> {
    let text = value?.trim();
    text.parse::<u64>().ok()
}

/// Where [`ProviderClient`] sends its requests: the network, or a
/// recorded conversation replayed offline.
pub trait Transport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Why the transport got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// No answer came in time.
    TimedOut,
    /// Any other failure (address, certificate, connection, no recorded
    /// response left).
    Failed(String),
}

/// Mapped credentials can occupy a custom header or the URL query.
pub fn redact_request(request: &HttpRequest) -> HttpRequest {
    let mut copy = request.clone();
    if let Some(start) = copy.url.find('?') {
        copy.url.truncate(start);
        copy.url.push_str("?***");
    }
    for (name, value) in &mut copy.headers {
        if !name.eq_ignore_ascii_case("content-type")
            && !name.eq_ignore_ascii_case("accept")
        {
            *value = "***".to_string();
        }
    }
    copy
}

/// One answer recorded from a real service, for offline replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedResponse {
    pub status: u16,
    pub body: String,
    pub retry_after: Option<String>,
}

/// A transport that replays recorded responses in order, without any
/// network. The requests it received are kept with their `Authorization`
/// header redacted.
#[derive(Debug, Clone, Default)]
pub struct ReplayTransport {
    responses: RefCell<VecDeque<RecordedResponse>>,
    sent: RefCell<Vec<HttpRequest>>,
}

impl ReplayTransport {
    /// A replay of `responses`, in order.
    pub fn new(responses: Vec<RecordedResponse>) -> ReplayTransport {
        ReplayTransport {
            responses: RefCell::new(responses.into()),
            sent: RefCell::new(Vec::new()),
        }
    }

    /// Load a recorded conversation from a JSON fixture:
    /// `{"responses":[{"status":200,"body":{...},"retry_after":"2"}]}`.
    /// A `body` that is a string is used as it is; any other JSON value
    /// is written compactly. `retry_after` may be a string or a number.
    pub fn from_json(text: &str) -> Result<ReplayTransport, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("the replay is not JSON: {e}"))?;
        let root = value
            .as_object()
            .ok_or_else(|| "the replay must be a JSON object".to_string())?;
        let list = root
            .get("responses")
            .and_then(Value::as_array)
            .ok_or_else(|| "the replay needs a \"responses\" array".to_string())?;
        let mut responses = Vec::with_capacity(list.len());
        for (index, item) in list.iter().enumerate() {
            let object = item
                .as_object()
                .ok_or_else(|| format!("response {index} is not an object"))?;
            let status = object
                .get("status")
                .and_then(Value::as_u64)
                .filter(|s| (100..=599u64).contains(s))
                .ok_or_else(|| format!("response {index} has no valid status"))?;
            let status = status as u16;
            let body = match object.get("body") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(other) => serde_json::to_string(other)
                    .map_err(|e| format!("response {index} body: {e}"))?,
            };
            let retry_after = match object.get("retry_after") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                Some(Value::Number(number)) => Some(number.to_string()),
                Some(_) => None,
            };
            responses.push(RecordedResponse {
                status,
                body,
                retry_after,
            });
        }
        Ok(ReplayTransport::new(responses))
    }

    /// The requests sent so far, with the `Authorization` header
    /// redacted.
    pub fn sent(&self) -> Vec<HttpRequest> {
        self.sent.borrow().clone()
    }

    /// How many recorded responses are still waiting.
    pub fn remaining(&self) -> usize {
        self.responses.borrow().len()
    }
}

impl Transport for ReplayTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.sent.borrow_mut().push(redact_request(request));
        match self.responses.borrow_mut().pop_front() {
            Some(recorded) => Ok(HttpResponse {
                status: recorded.status,
                body: recorded.body,
                retry_after: recorded.retry_after,
            }),
            None => Err(TransportError::Failed(
                "the replay has no recorded response left".to_string(),
            )),
        }
    }
}

/// The real transport: the app's `net::send` (ureq on desktop and
/// Android, a `fetch` in the browser). The browser build does not block
/// on a synchronous send, so there it reports a transport failure until
/// an async path is wired.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetTransport;

impl Transport for NetTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match crate::net::send(request, MAX_RESPONSE_BYTES) {
                Ok(response) => Ok(response),
                Err(message) if message == crate::net::TIMED_OUT => Err(TransportError::TimedOut),
                Err(message) => Err(TransportError::Failed(message)),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request;
            Err(TransportError::Failed(
                "the browser build has no synchronous network transport".to_string(),
            ))
        }
    }
}

/// One connection's adapter: sends prompts through a [`Transport`] and
/// classifies what comes back.
#[derive(Debug, Clone, Default)]
pub struct ProviderClient<T> {
    transport: T,
}

impl<T: Transport> ProviderClient<T> {
    pub fn new(transport: T) -> ProviderClient<T> {
        ProviderClient { transport }
    }

    /// The transport this client sends through.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Send `prompt` and read the reply. A timeout is reported as
    /// [`ProviderError::Timeout`] and never retried here.
    pub fn complete(
        &self,
        config: &ProviderConfig,
        secret: &Secret,
        prompt: &Prompt,
    ) -> Result<ProviderReply, ProviderError> {
        let request = build_request(config, secret, prompt)?;
        parse_reply(config.protocol, &self.send_once(&request)?)
    }

    fn send_once(&self, request: &HttpRequest) -> Result<String, ProviderError> {
        let response = self.transport.send(request).map_err(|error| match error {
            TransportError::TimedOut => ProviderError::Timeout,
            TransportError::Failed(message) => ProviderError::Transport(message),
        })?;
        if (200..300).contains(&response.status) {
            return Ok(response.body);
        }
        Err(classify_status(
            response.status,
            response.retry_after.as_deref(),
        ))
    }

    /// Test the connection with a tiny prompt through the transport. A
    /// successful report means the key was accepted; `text` and `tools`
    /// say what the answer actually carried; `images` stays false because
    /// a text test never proves image support.
    pub fn test_connection(
        &self,
        config: &ProviderConfig,
        secret: &Secret,
    ) -> Result<ConnectionReport, ProviderError> {
        let prompt = Prompt {
            system: None,
            user: "ping".to_string(),
            max_tokens: CONNECTION_MAX_TOKENS,
        };
        let reply = self.complete(config, secret, &prompt)?;
        let reply_text: String = reply
            .text
            .trim()
            .chars()
            .take(CONNECTION_REPLY_CHARS)
            .collect();
        Ok(ConnectionReport {
            authorized: true,
            text: !reply.text.trim().is_empty(),
            tools: !reply.tool_calls.is_empty(),
            images: false,
            reply: reply_text,
            model: reply.model,
        })
    }
}

/// Structural validation only; binding and execution remain with the host.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanReply {
    Plan(super::protocol::PlanSpec),
    Advice(String),
}

const PLAN_TOOL: &str = "submit_plan";

// The connection probe tolerates partial calls and item IDs; plans cannot.
fn plan_turn(protocol: ProviderProtocol, body: &str) -> Result<ProviderReply, ProviderError> {
    let bad = ProviderError::BadResponse;
    let root: Value = serde_json::from_str(body).map_err(|_| ProviderError::BadResponse)?;
    let reply = match protocol {
        ProviderProtocol::ChatCompletions => {
            let choices = root.get("choices").and_then(Value::as_array).ok_or(bad.clone())?;
            let [choice] = choices.as_slice() else {
                return Err(bad);
            };
            let message = choice.get("message").ok_or(bad.clone())?;
            if message.get("function_call").is_some_and(|v| !v.is_null()) {
                return Err(bad);
            }
            let reply = parse_chat_reply(&root)?;
            if let Some(calls) = message.get("tool_calls").filter(|v| !v.is_null()) {
                let calls = calls.as_array().ok_or(bad.clone())?;
                if calls.len() != reply.tool_calls.len()
                    || calls.iter().any(|c| {
                        c.get("type").and_then(Value::as_str) != Some("function")
                            || c.get("call_id").is_some()
                    })
                {
                    return Err(bad);
                }
            }
            let expected = if reply.tool_calls.is_empty() { "stop" } else { "tool_calls" };
            if choice.get("finish_reason").is_some_and(|v| v != expected) {
                return Err(bad);
            }
            reply
        }
        ProviderProtocol::Responses => {
            if root.get("status").is_some_and(|v| v != "completed") {
                return Err(bad);
            }
            let output = root.get("output").and_then(Value::as_array).ok_or(bad.clone())?;
            for item in output {
                if item.get("status").is_some_and(|v| v != "completed") {
                    return Err(bad);
                }
                match item.get("type").and_then(Value::as_str) {
                    Some("function_call") if item.get("call_id").is_some_and(Value::is_string) => {}
                    Some("message") => {}
                    _ => return Err(bad),
                }
            }
            parse_responses_reply(&root)?
        }
    };
    if reply.tool_calls.is_empty() && reply.text.trim().is_empty() {
        return Err(bad);
    }
    Ok(reply)
}

impl<T: Transport> ProviderClient<T> {
    /// Request one plan, acknowledging only a validated call. Never retry or execute it.
    pub fn request_plan(
        &self,
        config: &ProviderConfig,
        secret: &Secret,
        prompt: &Prompt,
    ) -> Result<PlanReply, ProviderError> {
        let mut prompt = prompt.clone();
        if !config.capabilities.tools {
            prompt.system.get_or_insert_with(String::new).push_str(
                "\nReturn only a JSON plan object, without prose or Markdown.",
            );
        }
        let mut body = build_body(config, &prompt);
        if config.capabilities.tools {
            let mut function = json!({
                "name": PLAN_TOOL,
                "description": "Submit one complete schema 1 plan for validation only.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "schema": {"type": "integer"},
                        "plan": {"type": "string"},
                        "session": {"type": "string"},
                        "page": {"type": "string"},
                        "revision": {"type": "integer"},
                        "selection": {"type": "array", "items": {"type": "string"}},
                        "scope": {"type": "string"},
                        "steps": {"type": "array", "items": {"type": "object"}}
                    },
                    "required": ["schema", "plan", "session", "page", "revision", "selection", "scope", "steps"]
                },
                "strict": false
            });
            body["tools"] = match config.protocol {
                ProviderProtocol::ChatCompletions => json!([{"type":"function", "function":function}]),
                ProviderProtocol::Responses => {
                    function["type"] = json!("function");
                    json!([function])
                }
            };
            body["tool_choice"] = json!("required");
            body["parallel_tool_calls"] = json!(false);
        }
        let turn = |body: &Value| {
            let request = request_with_body(config, secret, body)?;
            plan_turn(config.protocol, &self.send_once(&request)?)
        };
        let reply = turn(&body)?;
        if reply.tool_calls.is_empty() {
            if !config.capabilities.tools {
                if let Ok(plan) = super::protocol::parse(&reply.text) {
                    return Ok(PlanReply::Plan(plan));
                }
            }
            return Ok(PlanReply::Advice(reply.text));
        }
        if !config.capabilities.tools {
            return Err(ProviderError::BadResponse);
        }
        let [call] = reply.tool_calls.as_slice() else {
            return Err(ProviderError::BadResponse);
        };
        if call.name != PLAN_TOOL || call.id.is_empty() || call.id.chars().any(char::is_whitespace) {
            return Err(ProviderError::BadResponse);
        }
        let plan = super::protocol::parse(&call.arguments).map_err(|_| ProviderError::BadResponse)?;
        let result = r#"{"validated":true}"#;
        body["tool_choice"] = json!("none");
        match config.protocol {
            ProviderProtocol::ChatCompletions => {
                let messages = body["messages"].as_array_mut().ok_or(ProviderError::BadResponse)?;
                messages.push(json!({"role":"assistant", "tool_calls":[{
                    "type":"function", "id":call.id,
                    "function":{"name":PLAN_TOOL, "arguments":call.arguments}
                }]}));
                messages.push(json!({"role":"tool", "tool_call_id":call.id, "content":result}));
            }
            ProviderProtocol::Responses => {
                body["input"] = json!([
                    {"role":"user", "content":body["input"]},
                    {"type":"function_call", "call_id":call.id,
                     "name":PLAN_TOOL, "arguments":call.arguments},
                    {"type":"function_call_output", "call_id":call.id, "output":result}
                ]);
            }
        }
        if !turn(&body)?.tool_calls.is_empty() {
            return Err(ProviderError::BadResponse);
        }
        Ok(PlanReply::Plan(plan))
    }
}

/// Only offline transports opt in until redirect handling protects custom credentials.
pub trait MappingTransport: Transport {}
impl MappingTransport for ReplayTransport {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MappedAuth {
    Header { name: String, prefix: String },
    Query { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldMapping {
    pub auth: MappedAuth,
    pub model_field: String,
    pub prompt_field: String,
    pub reply_pointer: String,
}

impl Default for FieldMapping {
    fn default() -> Self {
        Self {
            auth: MappedAuth::Header {
                name: "Authorization".into(),
                prefix: "Bearer".into(),
            },
            model_field: "model".into(),
            prompt_field: "prompt".into(),
            reply_pointer: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingError {
    Field(&'static str),
    Response {
        status: u16,
        issue: &'static str,
        bytes: usize,
        json: bool,
        summary: String,
    },
    Provider(ProviderError),
}

impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

fn encode_with(value: &str, keep: &str, space_plus: bool) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) {
            encoded.push(char::from(b));
        } else if space_plus && b == b' ' {
            encoded.push('+');
        } else {
            let _ = write!(encoded, "%{b:02X}");
        }
    }
    encoded
}

fn encode_query(value: &str) -> String {
    encode_with(value, "-._~", false)
}

fn encoded_needles(key: &str) -> [String; 3] {
    [
        encode_with(key, "-._~", false),
        encode_with(key, "-_.!~*'()", false),
        encode_with(key, "*-._", true),
    ]
}

const MAX_DECODE_ROUNDS: usize = 6;

fn json_unescape(text: &str) -> String {
    // Gateways may echo credentials through JSON string escapes such as \u002b.
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let mut hex = String::new();
                for _ in 0..4 {
                    match chars.peek().copied().filter(|c| c.is_ascii_hexdigit()) {
                        Some(c) => {
                            hex.push(c);
                            chars.next();
                        }
                        None => break,
                    }
                }
                if hex.len() == 4 {
                    if let Ok(unit) = u16::from_str_radix(&hex, 16) {
                        if (0xD800..=0xDBFF).contains(&unit) {
                            let mut lookahead = chars.clone();
                            let low = match (lookahead.next(), lookahead.next()) {
                                (Some('\\'), Some('u')) => {
                                    let mut low_hex = String::new();
                                    for _ in 0..4 {
                                        match lookahead.peek().copied().filter(|c| c.is_ascii_hexdigit()) {
                                            Some(c) => {
                                                low_hex.push(c);
                                                lookahead.next();
                                            }
                                            None => break,
                                        }
                                    }
                                    if low_hex.len() == 4 {
                                        u16::from_str_radix(&low_hex, 16)
                                            .ok()
                                            .filter(|u| (0xDC00..=0xDFFF).contains(u))
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            };
                            if let Some(low) = low {
                                chars = lookahead;
                                let code = 0x1_0000
                                    + ((u32::from(unit) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                if let Some(ch) = char::from_u32(code) {
                                    out.push(ch);
                                    continue;
                                }
                            }
                        }
                        if let Some(ch) = char::from_u32(u32::from(unit)) {
                            out.push(ch);
                            continue;
                        }
                    }
                }
                out.push_str("\\u");
                out.push_str(&hex);
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_once(text: &str) -> String {
    percent_decode(&json_unescape(text))
}

fn replace_ignore_ascii_case(text: &str, needle: &str, replacement: &str) -> String {
    let target = needle.to_ascii_lowercase();
    if target.is_empty() {
        return text.to_string();
    }
    // ASCII needles never start on a UTF-8 continuation byte, so lowercased
    // byte offsets stay valid character boundaries in the original text.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].find(&target) {
        let start = cursor + offset;
        out.push_str(&text[cursor..start]);
        out.push_str(replacement);
        cursor = start + target.len();
    }
    out.push_str(&text[cursor..]);
    out
}

fn contains_ignore_ascii_case(text: &str, needle: &str) -> bool {
    !needle.is_empty() && text.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

fn mask_secret(text: &str, key: &str) -> String {
    if key.is_empty() {
        return text.to_string();
    }
    // Mask before each decode so a credential crossing the truncation
    // boundary is removed whether it arrived raw, escaped or re-encoded.
    // Form encoding writes spaces as `+`, and decoding leaves that `+`
    // in place, so a mixed echo can decode to the key with spaces turned
    // into `+`; mask that form too.
    let needles = encoded_needles(key);
    let plus_key = key.replace(' ', "+");
    let mask = |text: &str| {
        let mut masked = text.replace(key, "***");
        if plus_key != key {
            masked = masked.replace(&plus_key, "***");
        }
        for needle in &needles {
            masked = replace_ignore_ascii_case(&masked, needle, "***");
        }
        masked
    };
    let mut current = text.to_string();
    for _ in 0..=MAX_DECODE_ROUNDS {
        let masked = mask(&current);
        let next = decode_once(&masked);
        if next == masked {
            return masked;
        }
        current = next;
    }
    mask(&current)
}

fn leaks_secret(text: &str, key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    let needles = encoded_needles(key);
    // Form encoding writes spaces as `+`, so `+` and space must be equivalent
    // when looking for a leaked credential across mixed encoders.
    let folded_key = key.replace('+', " ");
    let mut current = text.to_string();
    for _ in 0..=MAX_DECODE_ROUNDS {
        if current.contains(key)
            || current.replace('+', " ").contains(&folded_key)
            || needles.iter().any(|needle| contains_ignore_ascii_case(&current, needle))
        {
            return true;
        }
        let next = decode_once(&current);
        if next == current {
            break;
        }
        current = next;
    }
    false
}

fn valid_pointer(pointer: &str) -> bool {
    if pointer.is_empty() {
        return true;
    }
    if !pointer.starts_with('/') {
        return false;
    }
    let mut chars = pointer.chars();
    while let Some(c) = chars.next() {
        if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return false;
        }
    }
    true
}

fn mapped_summary(body: &str, key: &str) -> String {
    // Mask before truncation so a credential crossing the boundary is not exposed.
    let masked = mask_secret(body, key);
    let mut summary = String::new();
    let mut space = false;
    for c in masked.chars() {
        if c.is_control() || c.is_whitespace() {
            space = !summary.is_empty();
        } else {
            if space {
                summary.push(' ');
                space = false;
            }
            summary.push(c);
        }
    }
    let summary: String = summary.chars().take(160).collect();
    if leaks_secret(&summary, key) {
        return String::new();
    }
    summary
}

impl<T: MappingTransport> ProviderClient<T> {
    pub fn complete_mapped(
        &self,
        config: &ProviderConfig,
        secret: &Secret,
        prompt: &Prompt,
        mapping: &FieldMapping,
    ) -> Result<String, MappingError> {
        use MappingError::{Field, Provider};
        let base = config.validate().map_err(|e| Provider(ProviderError::Config(e)))?;
        if secret.is_empty() {
            return Err(Provider(ProviderError::Config(ConfigError::EmptySecret)));
        }
        let valid_field = |s: &str| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        };
        if !valid_field(&mapping.model_field) {
            return Err(Field("model_field"));
        }
        if !valid_field(&mapping.prompt_field) || mapping.model_field == mapping.prompt_field {
            return Err(Field("prompt_field"));
        }
        if !valid_pointer(&mapping.reply_pointer) {
            return Err(Field("reply_pointer"));
        }
        let mut url = base.endpoint("");
        let mut headers = vec![
            ("Content-Type".into(), "application/json".into()),
            ("Accept".into(), "application/json".into()),
        ];
        let key = secret.expose();
        match &mapping.auth {
            MappedAuth::Header { name, prefix } => {
                let reserved = [
                    "host", "content-length", "transfer-encoding", "connection", "upgrade",
                    "te", "trailer", "proxy-authorization", "proxy-connection", "accept", "content-type",
                ];
                if name.is_empty()
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                    || reserved.iter().any(|h| name.eq_ignore_ascii_case(h))
                {
                    return Err(Field("auth_header"));
                }
                if prefix.chars().any(char::is_control) {
                    return Err(Field("auth_prefix"));
                }
                if key.chars().any(char::is_control) {
                    return Err(Field("auth_header"));
                }
                let value = match prefix.trim() {
                    "" => key.to_string(),
                    scheme => format!("{scheme} {key}"),
                };
                headers.push((name.clone(), value));
            }
            MappedAuth::Query { name } => {
                if !(1..=64).contains(&name.len())
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err(Field("auth_query"));
                }
                url.push_str(&format!("?{name}={}", encode_query(key)));
            }
        }
        let text = match &prompt.system {
            Some(system) => format!("{system}\n\n{}", prompt.user),
            None => prompt.user.clone(),
        };
        let body = json!({
            (mapping.model_field.as_str()): &config.model,
            (mapping.prompt_field.as_str()): text,
        });
        let request = HttpRequest {
            method: "POST",
            url,
            headers,
            body: body.to_string(),
            bytes: Vec::new(),
        };
        let response = self.transport.send(&request).map_err(|e| match e {
            TransportError::TimedOut => Provider(ProviderError::Timeout),
            TransportError::Failed(_) => Provider(ProviderError::Transport("transport failed".into())),
        })?;
        let parsed = serde_json::from_str::<Value>(&response.body);
        let error = |issue: &'static str| MappingError::Response {
            status: response.status,
            issue,
            bytes: response.body.len(),
            json: parsed.is_ok(),
            summary: mapped_summary(&response.body, key),
        };
        if !(200..300).contains(&response.status) {
            return Err(error("http"));
        }
        let reply = parsed.as_ref().map_err(|_| error("body.invalid_json"))?
            .pointer(&mapping.reply_pointer).ok_or_else(|| error("reply_pointer.missing"))?
            .as_str().ok_or_else(|| error("reply_pointer.type"))?;
        if reply.trim().is_empty() {
            return Err(error("reply_pointer.empty"));
        }
        if leaks_secret(reply, key) {
            return Err(error("reply_pointer.secret"));
        }
        Ok(reply.to_string())
    }
}

#[cfg(test)]
#[path = "provider_q05_tests.rs"]
mod q05_tests;

#[cfg(test)]
#[path = "provider_q04_tests.rs"]
mod q04_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const CHAT_OK: &str = r#"{"id":"chatcmpl-1","model":"gpt-test","choices":[{"index":0,"message":{"role":"assistant","content":"pong"},"finish_reason":"stop"}]}"#;
    const CHAT_TOOL: &str = r#"{"id":"chatcmpl-2","model":"gpt-test","choices":[{"index":0,"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"ping","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#;
    const RESP_OK: &str = r#"{"id":"resp_1","model":"gpt-test","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"pong"}]}]}"#;
    const RESP_TOOL: &str = r#"{"id":"resp_2","model":"gpt-test","status":"completed","output":[{"type":"function_call","call_id":"call_9","name":"ping","arguments":"{\"x\":1}"}]}"#;

    fn config(protocol: ProviderProtocol) -> ProviderConfig {
        ProviderConfig {
            name: "测试连接".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            protocol,
            model: "gpt-test".to_string(),
            key_ref: "env:FANGCUN_TEST_KEY".to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            max_concurrency: 2,
            cost_limit: Some(1.0),
            capabilities: Capabilities::default(),
        }
    }

    fn recorded(status: u16, body: &str) -> RecordedResponse {
        RecordedResponse {
            status,
            body: body.to_string(),
            retry_after: None,
        }
    }

    fn body_of(request: &HttpRequest) -> Value {
        serde_json::from_str(&request.body).expect("a JSON body")
    }

    fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
        request
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Base URLs: HTTPS by default, HTTP only for loopback, proxy
    /// sub-paths kept, trailing slashes normalized, no doubled `/v1`.
    #[test]
    fn base_urls_are_normalized_and_https_is_the_default() {
        let base = BaseUrl::parse("https://api.example.com/v1").expect("valid");
        assert_eq!(base.endpoint("/chat/completions"), "https://api.example.com/v1/chat/completions");
        assert_eq!(base.path(), "/v1");
        assert!(!base.is_loopback());
        assert_eq!(base.to_string(), "https://api.example.com/v1");

        // A trailing slash is normalized: no double slash, no doubled /v1.
        let base = BaseUrl::parse("https://api.example.com/v1/").expect("valid");
        assert_eq!(base.endpoint("/chat/completions"), "https://api.example.com/v1/chat/completions");
        assert_eq!(base.endpoint("/responses"), "https://api.example.com/v1/responses");

        // A proxy sub-path is kept.
        let base = BaseUrl::parse("  https://gateway.example.com/proxy/openai/  ").expect("valid");
        assert_eq!(base.path(), "/proxy/openai");
        assert_eq!(
            base.endpoint("/chat/completions"),
            "https://gateway.example.com/proxy/openai/chat/completions"
        );

        // A host without a path.
        let base = BaseUrl::parse("https://api.example.com").expect("valid");
        assert_eq!(base.path(), "");
        assert_eq!(base.endpoint("/responses"), "https://api.example.com/responses");

        // A port is kept; the scheme is case-insensitive.
        let base = BaseUrl::parse("HTTPS://API.Example.com:8443/v1").expect("valid");
        assert_eq!(base.origin(), "https://api.example.com:8443");

        // Loopback hosts may use plain HTTP for local development.
        for (text, endpoint) in [
            ("http://127.0.0.1:8080/v1", "http://127.0.0.1:8080/v1/chat/completions"),
            ("http://localhost:11434/v1", "http://localhost:11434/v1/chat/completions"),
            ("http://[::1]:8080/v1", "http://[::1]:8080/v1/chat/completions"),
        ] {
            let base = BaseUrl::parse(text).expect(text);
            assert!(base.is_loopback(), "{text}");
            assert_eq!(base.endpoint("/chat/completions"), endpoint, "{text}");
        }
        let base = BaseUrl::parse("https://[::1]/v1").expect("valid");
        assert_eq!(base.origin(), "https://[::1]");
        assert_eq!(base.endpoint("/responses"), "https://[::1]/v1/responses");

        // Plain HTTP to any other host is refused.
        assert_eq!(
            BaseUrl::parse("http://api.example.com/v1"),
            Err(ConfigError::NotHttps)
        );
        assert_eq!(
            BaseUrl::parse("http://192.168.1.20:8080/v1"),
            Err(ConfigError::NotHttps)
        );
        // User info in the URL is refused.
        assert_eq!(
            BaseUrl::parse("https://user:pass@api.example.com/v1"),
            Err(ConfigError::UserInfoNotAllowed)
        );
        // Malformed addresses are refused.
        for bad in [
            "",
            "api.example.com/v1",
            "ftp://api.example.com/v1",
            "file:///etc/passwd",
            "https://",
            "https://api.example.com:0/v1",
            "https://api.example.com:abc/v1",
            "https://api.example.com/v1?x=1",
            "https://api.example.com/v1#frag",
            "https://api.example.com//v1",
            "https://api example.com/v1",
            "https://[::1/v1",
            "https://[::1]x/v1",
            "https://api.example.com:/v1",
        ] {
            assert_eq!(BaseUrl::parse(bad), Err(ConfigError::BadBaseUrl), "{bad}");
        }
    }

    /// Every setting is checked before any request is built.
    #[test]
    fn configurations_are_validated() {
        let good = config(ProviderProtocol::ChatCompletions);
        assert_eq!(
            good.endpoint(),
            Ok("https://api.example.com/v1/chat/completions".to_string())
        );
        let mut responses = good.clone();
        responses.protocol = ProviderProtocol::Responses;
        assert_eq!(
            responses.endpoint(),
            Ok("https://api.example.com/v1/responses".to_string())
        );

        let mut bad = good.clone();
        bad.name = "  ".to_string();
        assert_eq!(bad.validate(), Err(ConfigError::EmptyName));
        let mut bad = good.clone();
        bad.model = "".to_string();
        assert_eq!(bad.validate(), Err(ConfigError::EmptyModel));
        let mut bad = good.clone();
        bad.key_ref = " ".to_string();
        assert_eq!(bad.validate(), Err(ConfigError::EmptyKeyRef));
        let mut bad = good.clone();
        bad.timeout_secs = 0;
        assert_eq!(bad.validate(), Err(ConfigError::ZeroTimeout));
        let mut bad = good.clone();
        bad.timeout_secs = MAX_TIMEOUT_SECS + 1;
        assert_eq!(bad.validate(), Err(ConfigError::TimeoutTooLong));
        let mut bad = good.clone();
        bad.max_concurrency = 0;
        assert_eq!(bad.validate(), Err(ConfigError::ZeroConcurrency));
        let mut bad = good.clone();
        bad.max_concurrency = MAX_CONCURRENCY + 1;
        assert_eq!(bad.validate(), Err(ConfigError::TooMuchConcurrency));
        for limit in [-1.0, f64::NAN, f64::INFINITY] {
            let mut bad = good.clone();
            bad.cost_limit = Some(limit);
            assert_eq!(bad.validate(), Err(ConfigError::BadCostLimit), "{limit}");
        }
        let mut free = good.clone();
        free.cost_limit = Some(0.0);
        assert!(free.validate().is_ok());
        let mut bad = good.clone();
        bad.base_url = "http://api.example.com/v1".to_string();
        assert_eq!(bad.validate(), Err(ConfigError::NotHttps));

        // The protocol names round-trip.
        for protocol in [ProviderProtocol::ChatCompletions, ProviderProtocol::Responses] {
            assert_eq!(ProviderProtocol::parse(protocol.name()), Some(protocol));
        }
        assert_eq!(ProviderProtocol::parse("images"), None);
    }

    /// Chat Completions and Responses bodies carry the model, the
    /// prompt, the token cap and (only when enabled) the ping tool.
    #[test]
    fn requests_are_built_for_both_protocols() {
        let secret = Secret::new("sk-test-secret");
        let prompt = Prompt::simple("把标题上移 3 毫米");

        let chat = build_request(&config(ProviderProtocol::ChatCompletions), &secret, &prompt)
            .expect("a chat request");
        assert_eq!(chat.method, "POST");
        assert_eq!(chat.url, "https://api.example.com/v1/chat/completions");
        assert_eq!(header(&chat, "authorization"), Some("Bearer sk-test-secret"));
        assert_eq!(header(&chat, "content-type"), Some("application/json"));
        assert!(chat.bytes.is_empty());
        let body = body_of(&chat);
        assert_eq!(body["model"], "gpt-test");
        assert_eq!(body["max_tokens"].as_u64(), Some(DEFAULT_MAX_TOKENS as u64));
        assert_eq!(body["stream"], false);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "把标题上移 3 毫米");
        assert!(body.get("tools").is_none());

        let responses = build_request(&config(ProviderProtocol::Responses), &secret, &prompt)
            .expect("a responses request");
        assert_eq!(responses.url, "https://api.example.com/v1/responses");
        let body = body_of(&responses);
        assert_eq!(body["model"], "gpt-test");
        assert_eq!(body["input"], "把标题上移 3 毫米");
        assert_eq!(
            body["max_output_tokens"].as_u64(),
            Some(DEFAULT_MAX_TOKENS as u64)
        );
        assert_eq!(body["stream"], false);
        assert!(body.get("messages").is_none());
        assert!(body.get("tools").is_none());

        // A system text: a system message for chat, a joined input for
        // responses.
        let mut with_system = Prompt::simple("再往上 2 毫米");
        with_system.system = Some("只返回 JSON 计划".to_string());
        let chat = build_request(&config(ProviderProtocol::ChatCompletions), &secret, &with_system)
            .expect("a chat request");
        let body = body_of(&chat);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "只返回 JSON 计划");
        assert_eq!(body["messages"][1]["role"], "user");
        let responses = build_request(&config(ProviderProtocol::Responses), &secret, &with_system)
            .expect("a responses request");
        let body = body_of(&responses);
        assert_eq!(body["input"], "只返回 JSON 计划\n\n再往上 2 毫米");

        // The ping tool is offered only when the connection claims tools.
        let mut with_tools = config(ProviderProtocol::ChatCompletions);
        with_tools.capabilities.tools = true;
        let chat = build_request(&with_tools, &secret, &prompt).expect("a chat request");
        let body = body_of(&chat);
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["name"], "ping");
        assert_eq!(body["tool_choice"], "auto");
        let mut with_tools = config(ProviderProtocol::Responses);
        with_tools.capabilities.tools = true;
        let responses = build_request(&with_tools, &secret, &prompt).expect("a responses request");
        let body = body_of(&responses);
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["name"], "ping");

        // An empty key or a bad setting is refused before anything is sent.
        assert_eq!(
            build_request(&config(ProviderProtocol::ChatCompletions), &Secret::new("  "), &prompt),
            Err(ProviderError::Config(ConfigError::EmptySecret))
        );
        let mut bad = config(ProviderProtocol::ChatCompletions);
        bad.base_url = "http://api.example.com/v1".to_string();
        assert_eq!(
            build_request(&bad, &secret, &prompt),
            Err(ProviderError::Config(ConfigError::NotHttps))
        );
    }

    /// The key never shows in debug output, display text or a redacted
    /// request; the config only names where the key is kept.
    #[test]
    fn secrets_never_show_in_debug_output_or_redacted_requests() {
        let raw = "sk-super-secret-value";
        let secret = Secret::new(raw);
        assert_eq!(secret.expose(), raw);
        assert_eq!(format!("{:?}", secret), "Secret(***)");
        assert_eq!(format!("{}", secret), "***");
        assert!(!format!("{:?}", secret).contains(raw));
        assert!(!format!("{}", secret).contains(raw));

        let cfg = config(ProviderProtocol::ChatCompletions);
        assert!(!format!("{:?}", cfg).contains(raw));
        assert_eq!(cfg.key_ref, "env:FANGCUN_TEST_KEY");

        let request =
            build_request(&cfg, &secret, &Prompt::simple("ping")).expect("a chat request");
        assert_eq!(header(&request, "authorization"), Some("Bearer sk-super-secret-value"));

        let redacted = redact_request(&request);
        assert_eq!(header(&redacted, "authorization"), Some("***"));
        assert!(!format!("{:?}", redacted).contains(raw));
        // The original request is untouched for the transport.
        assert_eq!(header(&request, "authorization"), Some("Bearer sk-super-secret-value"));

        // Errors carry no key.
        for error in [
            ProviderError::Unauthorized,
            ProviderError::NotFound,
            ProviderError::Timeout,
            ProviderError::Config(ConfigError::EmptySecret),
        ] {
            assert!(!format!("{:?}", error).contains(raw));
        }
    }

    /// Chat Completions answers: text (string, null or parts) and tool
    /// calls; anything else is a bad response.
    #[test]
    fn chat_completions_replies_are_parsed() {
        let reply = parse_reply(ProviderProtocol::ChatCompletions, CHAT_OK).expect("parsed");
        assert_eq!(reply.text, "pong");
        assert!(reply.tool_calls.is_empty());
        assert_eq!(reply.model.as_deref(), Some("gpt-test"));
        assert_eq!(reply.finish_reason.as_deref(), Some("stop"));

        let reply = parse_reply(ProviderProtocol::ChatCompletions, CHAT_TOOL).expect("parsed");
        assert_eq!(reply.text, "");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].id, "call_1");
        assert_eq!(reply.tool_calls[0].name, "ping");
        assert_eq!(reply.tool_calls[0].arguments, "{}");
        assert_eq!(reply.finish_reason.as_deref(), Some("tool_calls"));

        let parts = r#"{"choices":[{"message":{"role":"assistant","content":[{"type":"text","text":"po"},{"type":"text","text":"ng"}]},"finish_reason":"stop"}]}"#;
        let reply = parse_reply(ProviderProtocol::ChatCompletions, parts).expect("parsed");
        assert_eq!(reply.text, "pong");
        assert_eq!(reply.model, None);

        for bad in [
            "not json",
            "[]",
            "{}",
            r#"{"choices":[]}"#,
            r#"{"choices":[{}]}"#,
            r#"{"choices":[{"message":{}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[]}}]}"#,
            r#"{"choices":[{"message":{"content":"   "}}]}"#,
            r#"{"choices":[{"message":{"tool_calls":[{}]}}]}"#,
            r#"{"choices":[{"message":{"tool_calls":[{"function":{"name":" "}}]}}]}"#,
        ] {
            assert_eq!(
                parse_reply(ProviderProtocol::ChatCompletions, bad),
                Err(ProviderError::BadResponse),
                "{bad}"
            );
        }
    }

    /// Responses answers: `message` items give the text, `function_call`
    /// items give the tool calls with their `call_id`.
    #[test]
    fn responses_replies_are_parsed() {
        let reply = parse_reply(ProviderProtocol::Responses, RESP_OK).expect("parsed");
        assert_eq!(reply.text, "pong");
        assert!(reply.tool_calls.is_empty());
        assert_eq!(reply.model.as_deref(), Some("gpt-test"));
        assert_eq!(reply.finish_reason.as_deref(), Some("completed"));

        let reply = parse_reply(ProviderProtocol::Responses, RESP_TOOL).expect("parsed");
        assert_eq!(reply.text, "");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].id, "call_9");
        assert_eq!(reply.tool_calls[0].name, "ping");
        assert_eq!(reply.tool_calls[0].arguments, r#"{"x":1}"#);

        let empty = r#"{"output":[]}"#;
        let reply = parse_reply(ProviderProtocol::Responses, empty).expect("parsed");
        assert_eq!(reply.text, "");
        assert!(reply.tool_calls.is_empty());

        for bad in ["not json", "[]", "{}", r#"{"output":{}}"#] {
            assert_eq!(
                parse_reply(ProviderProtocol::Responses, bad),
                Err(ProviderError::BadResponse),
                "{bad}"
            );
        }
    }

    /// A connection test over a recorded (offline) answer: the report
    /// says what was confirmed, and the request sent is kept redacted.
    #[test]
    fn connection_test_reports_text_tools_and_never_images() {
        let secret = Secret::new("sk-test-secret");
        let cfg = config(ProviderProtocol::ChatCompletions);

        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, CHAT_OK)]));
        let report = client
            .test_connection(&cfg, &secret)
            .expect("a report");
        assert!(report.authorized);
        assert!(report.text);
        assert!(!report.tools);
        assert!(!report.images);
        assert_eq!(report.reply, "pong");
        assert_eq!(report.model.as_deref(), Some("gpt-test"));

        let sent = client.transport().sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, "POST");
        assert_eq!(sent[0].url, "https://api.example.com/v1/chat/completions");
        assert_eq!(header(&sent[0], "authorization"), Some("***"));
        assert!(!format!("{:?}", sent[0]).contains("sk-test-secret"));
        let body = body_of(&sent[0]);
        assert_eq!(
            body["max_tokens"].as_u64(),
            Some(CONNECTION_MAX_TOKENS as u64)
        );
        assert_eq!(body["messages"][0]["content"], "ping");
        assert!(body.get("tools").is_none());
        assert_eq!(client.transport().remaining(), 0);

        // Tools on: the ping tool is offered and a tool call confirms it.
        let mut with_tools = cfg.clone();
        with_tools.capabilities.tools = true;
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, CHAT_TOOL)]));
        let report = client
            .test_connection(&with_tools, &secret)
            .expect("a report");
        assert!(report.authorized);
        assert!(!report.text);
        assert!(report.tools);
        assert!(!report.images);
        let body = body_of(&client.transport().sent()[0]);
        assert_eq!(body["tools"][0]["function"]["name"], "ping");

        // The Responses protocol goes through the same interface.
        let cfg = config(ProviderProtocol::Responses);
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, RESP_OK)]));
        let report = client
            .test_connection(&cfg, &secret)
            .expect("a report");
        assert!(report.authorized);
        assert!(report.text);
        assert_eq!(report.reply, "pong");
        let sent = client.transport().sent();
        assert_eq!(sent[0].url, "https://api.example.com/v1/responses");
        assert_eq!(header(&sent[0], "authorization"), Some("***"));

        // A long reply is cut to the report size.
        let long = "x".repeat(CONNECTION_REPLY_CHARS + 20);
        let body = format!(
            r#"{{"choices":[{{"message":{{"role":"assistant","content":"{long}"}},"finish_reason":"stop"}}]}}"#
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, &body)]));
        let report = client
            .test_connection(&config(ProviderProtocol::ChatCompletions), &secret)
            .expect("a report");
        assert_eq!(report.reply.chars().count(), CONNECTION_REPLY_CHARS);
    }

    /// HTTP statuses are classified: 401/403 check the key, 404 check the
    /// path or model, 429 carries the wait; a timeout is its own error
    /// and a replay with nothing left is a transport failure.
    #[test]
    fn connection_errors_are_classified() {
        let secret = Secret::new("sk-test-secret");
        let cfg = config(ProviderProtocol::ChatCompletions);

        for (status, retry_after, expected) in [
            (401u16, None, ProviderError::Unauthorized),
            (403, None, ProviderError::Unauthorized),
            (404, None, ProviderError::NotFound),
            (
                429,
                Some("7"),
                ProviderError::RateLimited {
                    retry_after_secs: Some(7),
                },
            ),
            (
                429,
                None,
                ProviderError::RateLimited {
                    retry_after_secs: None,
                },
            ),
            (
                429,
                Some("soon"),
                ProviderError::RateLimited {
                    retry_after_secs: None,
                },
            ),
            (500, None, ProviderError::Http { status: 500 }),
            (400, None, ProviderError::Http { status: 400 }),
        ] {
            let transport = ReplayTransport::new(vec![RecordedResponse {
                status,
                body: "{}".to_string(),
                retry_after: retry_after.map(str::to_string),
            }]);
            let client = ProviderClient::new(transport);
            let error = client
                .test_connection(&cfg, &secret)
                .expect_err("a classified error");
            assert_eq!(error, expected, "{status}");
            assert_eq!(client.transport().sent().len(), 1);
        }

        // A 2xx answer that is not the protocol's shape.
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, "not json")]));
        assert_eq!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::BadResponse)
        );

        // Transport failures: a timeout, any other failure, and a replay
        // with no recorded response left.
        struct Failing(TransportError);
        impl Transport for Failing {
            fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                Err(self.0.clone())
            }
        }
        let client = ProviderClient::new(Failing(TransportError::TimedOut));
        assert_eq!(client.test_connection(&cfg, &secret), Err(ProviderError::Timeout));
        let client = ProviderClient::new(Failing(TransportError::Failed(
            "the address could not be resolved".to_string(),
        )));
        assert_eq!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::Transport(
                "the address could not be resolved".to_string()
            ))
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        assert_eq!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::Transport(
                "the replay has no recorded response left".to_string()
            ))
        );

        // classify_status is also usable on its own.
        assert_eq!(classify_status(401, None), ProviderError::Unauthorized);
        assert_eq!(
            classify_status(429, Some(" 12 ")),
            ProviderError::RateLimited {
                retry_after_secs: Some(12)
            }
        );
        assert_eq!(classify_status(418, None), ProviderError::Http { status: 418 });
    }

    /// A recorded conversation loads from JSON and replays in order,
    /// for either protocol, with no network at all.
    #[test]
    fn recorded_conversations_replay_offline() {
        let fixture = r#"{
            "responses": [
                {"status": 200, "body": {"id": "resp_1", "model": "gpt-test", "status": "completed",
                    "output": [{"type": "message", "role": "assistant",
                        "content": [{"type": "output_text", "text": "pong"}]}]}},
                {"status": 429, "retry_after": "3", "body": "slow down"},
                {"status": 200, "body": "{\"output\":[{\"type\":\"function_call\",\"call_id\":\"call_2\",\"name\":\"ping\",\"arguments\":\"{}\"}]}"}
            ]
        }"#;
        let transport = ReplayTransport::from_json(fixture).expect("a replay");
        assert_eq!(transport.remaining(), 3);
        let client = ProviderClient::new(transport);
        let secret = Secret::new("sk-test-secret");
        let cfg = config(ProviderProtocol::Responses);

        let report = client.test_connection(&cfg, &secret).expect("a report");
        assert!(report.text);
        assert_eq!(report.reply, "pong");
        assert_eq!(report.model.as_deref(), Some("gpt-test"));

        assert_eq!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::RateLimited {
                retry_after_secs: Some(3)
            })
        );

        let report = client.test_connection(&cfg, &secret).expect("a report");
        assert!(!report.text);
        assert!(report.tools);

        assert_eq!(client.transport().remaining(), 0);
        assert!(matches!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::Transport(_))
        ));
        let sent = client.transport().sent();
        assert_eq!(sent.len(), 4);
        for request in &sent {
            assert_eq!(header(request, "authorization"), Some("***"));
            assert!(!format!("{:?}", request).contains("sk-test-secret"));
            assert_eq!(request.url, "https://api.example.com/v1/responses");
        }

        // Broken fixtures are refused with a message.
        for bad in [
            "not json",
            "[]",
            "{}",
            r#"{"responses":{}}"#,
            r#"{"responses":[1]}"#,
            r#"{"responses":[{"body":"x"}]}"#,
            r#"{"responses":[{"status":"200"}]}"#,
            r#"{"responses":[{"status":99}]}"#,
        ] {
            assert!(ReplayTransport::from_json(bad).is_err(), "{bad}");
        }

        // A JSON string body is used as it is; a numeric retry_after is
        // kept as text.
        let transport = ReplayTransport::from_json(
            r#"{"responses":[{"status":429,"retry_after":5,"body":"{}"}]}"#,
        )
        .expect("a replay");
        let client = ProviderClient::new(transport);
        assert_eq!(
            client.test_connection(&cfg, &secret),
            Err(ProviderError::RateLimited {
                retry_after_secs: Some(5)
            })
        );
    }
}
