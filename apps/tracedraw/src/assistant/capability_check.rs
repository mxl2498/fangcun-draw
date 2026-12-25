//! Per-capability connection checks (R02).
//!
//! The connection manager keeps two connections (text planning and image
//! generation), but the assistant asks about four capabilities: text,
//! vision, image generation and upscaling. This module checks each of
//! them on its own, so that one failing capability never closes another:
//! - [`Capability`] names the four capabilities; [`Declarations`] says
//!   which of them a connection declares. Nothing declares vision or
//!   upscaling yet (the capability registry of R01 fills that in later),
//!   so today they are reported as unsupported and nothing is sent for
//!   them.
//! - [`check`] probes one capability through the adapter of B04
//!   ([`ProviderClient::test_connection`], which classifies the status
//!   with `classify_status`). A capability that is not declared is
//!   [`Unsupported`] and sends no request at all.
//! - [`CapabilityChecks`] keeps one outcome per capability
//!   ([`Outcome::Unchecked`], [`Outcome::Passed`], [`Outcome::Failed`]
//!   or [`Outcome::Unsupported`]). Recording one outcome touches that
//!   capability only.
//! - A probe proves the *connection*: the key was accepted and the
//!   endpoint answered. It never proves the capability itself, because a
//!   text round trip says nothing about image, vision or upscale
//!   support (spec: 仅能列模型不代表支持生图). [`CapabilityChecks::proves`]
//!   is therefore true for text only, until a dedicated probe exists.
//! - Nothing here can show a key: the key travels in a [`Secret`], whose
//!   `Debug` and `Display` print `***`, a transport message is scrubbed
//!   of the key before it is kept, and no reply text is stored.

use crate::assistant::provider::{
    ConfigError, ProviderClient, ProviderConfig, ProviderError, Secret, Transport,
};

/// The capabilities the assistant asks a connection about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Text planning: reading an instruction and planning the steps.
    Text,
    /// Vision: looking at a picture of the drawing.
    Vision,
    /// Image generation.
    Image,
    /// Upscaling: enlarging a picture.
    Upscale,
}

impl Capability {
    /// Every capability, in the order the panel lists them.
    pub const ALL: [Capability; 4] = [
        Capability::Text,
        Capability::Vision,
        Capability::Image,
        Capability::Upscale,
    ];

    /// The capability's name in the interface.
    pub fn key(self) -> &'static str {
        match self {
            Capability::Text => "conn.cap_text",
            Capability::Vision => "conn.cap_vision",
            Capability::Image => "conn.cap_image",
            Capability::Upscale => "conn.cap_upscale",
        }
    }

    /// Whether the adapter has a probe that proves this capability
    /// itself. Only a text round trip proves text; for the others the
    /// probe proves the connection, not the capability.
    pub fn has_own_probe(self) -> bool {
        matches!(self, Capability::Text)
    }
}

/// What a connection declares about each capability. The capability
/// registry of R01 replaces this with what a service really supports;
/// until then it comes from the connection's own flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Declarations {
    pub text: bool,
    pub vision: bool,
    pub image: bool,
    pub upscale: bool,
}

impl Declarations {
    /// What the connection's own flags say. Vision and upscaling have no
    /// flag yet, so nothing declares them.
    pub fn from_config(config: &ProviderConfig) -> Declarations {
        Declarations {
            text: config.capabilities.text,
            vision: false,
            image: config.capabilities.images,
            upscale: false,
        }
    }

    /// Whether `capability` is declared.
    pub fn get(&self, capability: Capability) -> bool {
        match capability {
            Capability::Text => self.text,
            Capability::Vision => self.vision,
            Capability::Image => self.image,
            Capability::Upscale => self.upscale,
        }
    }

    /// Declare `capability` (or not).
    pub fn set(&mut self, capability: Capability, declared: bool) {
        match capability {
            Capability::Text => self.text = declared,
            Capability::Vision => self.vision = declared,
            Capability::Image => self.image = declared,
            Capability::Upscale => self.upscale = declared,
        }
    }
}

/// Why a capability could not be checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsupported {
    /// Nothing declares this capability for the connection, so the
    /// service is taken not to support it and no request is sent.
    NotDeclared,
}

impl Unsupported {
    /// The reason in the interface.
    pub fn key(self) -> &'static str {
        match self {
            Unsupported::NotDeclared => "conn.cap_unsupported_not_declared",
        }
    }
}

/// Why one capability's check failed. The text of a transport failure is
/// scrubbed of the key before it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The settings or the resolved key are not usable.
    Config(ConfigError),
    /// 401 or 403: the service refused the key; check the key.
    Unauthorized,
    /// 404: check the base URL path or the model id.
    NotFound,
    /// 429: too many requests; `retry_after_secs` is the wait the
    /// service asked for, when it sent one.
    RateLimited { retry_after_secs: Option<u64> },
    /// Any other non-success status.
    Http { status: u16 },
    /// The answer did not have the shape the protocol expects.
    BadResponse,
    /// The request timed out. The outcome of a billed request is unknown
    /// and it must not be retried automatically.
    Timeout,
    /// The request could not be sent or no answer came.
    Transport(String),
}

impl Failure {
    /// The failure of `error`, with the key scrubbed out of a transport
    /// message.
    pub fn new(error: ProviderError, secret: &Secret) -> Failure {
        match error {
            ProviderError::Config(error) => Failure::Config(error),
            ProviderError::Transport(message) => Failure::Transport(scrub(&message, secret)),
            ProviderError::Timeout => Failure::Timeout,
            ProviderError::Unauthorized => Failure::Unauthorized,
            ProviderError::NotFound => Failure::NotFound,
            ProviderError::RateLimited { retry_after_secs } => {
                Failure::RateLimited { retry_after_secs }
            }
            ProviderError::Http { status } => Failure::Http { status },
            ProviderError::BadResponse => Failure::BadResponse,
        }
    }

    /// The failure in the interface. A configuration failure shows the
    /// same text as the connection manager.
    pub fn key(&self) -> &'static str {
        match self {
            Failure::Config(error) => config_key(*error),
            Failure::Unauthorized => "conn.cap_err_unauthorized",
            Failure::NotFound => "conn.cap_err_not_found",
            Failure::RateLimited { .. } => "conn.cap_err_rate_limited",
            Failure::Http { .. } => "conn.cap_err_http",
            Failure::BadResponse => "conn.cap_err_bad_response",
            Failure::Timeout => "conn.cap_err_timeout",
            Failure::Transport(_) => "conn.cap_err_transport",
        }
    }

    /// Whether a later check may be sent again without the user acting
    /// first. A timeout is not: the outcome of a billed request is
    /// unknown.
    pub fn may_retry(&self) -> bool {
        !matches!(self, Failure::Timeout)
    }
}

/// The configuration failures' texts, as the connection manager shows
/// them.
fn config_key(error: ConfigError) -> &'static str {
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

/// `text` with every occurrence of the key replaced by `***`.
fn scrub(text: &str, secret: &Secret) -> String {
    let key = secret.expose();
    if key.is_empty() {
        return text.to_string();
    }
    text.replace(key, "***")
}

/// What one capability's check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Not checked yet.
    Unchecked,
    /// The connection answered: the key was accepted and the endpoint
    /// replied. `text` and `tools` say what the answer carried.
    Passed {
        text: bool,
        tools: bool,
        model: Option<String>,
    },
    /// The check failed. Only this capability is closed.
    Failed(Failure),
    /// The service is taken not to support this capability; nothing was
    /// sent for it.
    Unsupported(Unsupported),
}

impl Outcome {
    /// The state in the interface.
    pub fn key(&self) -> &'static str {
        match self {
            Outcome::Unchecked => "conn.cap_state_unchecked",
            Outcome::Passed { .. } => "conn.cap_state_passed",
            Outcome::Failed(_) => "conn.cap_state_failed",
            Outcome::Unsupported(_) => "conn.cap_state_unsupported",
        }
    }

    /// Whether the capability may be used.
    pub fn available(&self) -> bool {
        matches!(self, Outcome::Passed { .. })
    }

    /// Whether the check closed the capability.
    pub fn closed(&self) -> bool {
        matches!(self, Outcome::Failed(_) | Outcome::Unsupported(_))
    }

    /// Whether the capability was never checked.
    pub fn unchecked(&self) -> bool {
        matches!(self, Outcome::Unchecked)
    }
}

/// Check one capability of `config` through `client`. A capability that
/// is not declared sends no request. A failure closes this capability
/// only; the caller keeps the outcome in its own slot.
pub fn check<T: Transport>(
    client: &ProviderClient<T>,
    capability: Capability,
    declared: bool,
    config: &ProviderConfig,
    secret: &Secret,
) -> Outcome {
    if !declared {
        return Outcome::Unsupported(Unsupported::NotDeclared);
    }
    match client.test_connection(config, secret) {
        Ok(report) => Outcome::Passed {
            text: report.text,
            tools: report.tools,
            model: report.model,
        },
        Err(error) => Outcome::Failed(Failure::new(error, secret)),
    }
}

/// Check every capability once, each on its own, in [`Capability::ALL`]
/// order. Only the declared ones send a request, so a recorded
/// conversation is consumed in that order.
pub fn check_all<T: Transport>(
    client: &ProviderClient<T>,
    declarations: &Declarations,
    config: &ProviderConfig,
    secret: &Secret,
) -> CapabilityChecks {
    let mut checks = CapabilityChecks::new();
    for capability in Capability::ALL {
        let outcome = check(
            client,
            capability,
            declarations.get(capability),
            config,
            secret,
        );
        checks.record(capability, outcome);
    }
    checks
}

/// One outcome per capability, kept apart: recording one never touches
/// another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityChecks {
    text: Outcome,
    vision: Outcome,
    image: Outcome,
    upscale: Outcome,
}

impl Default for CapabilityChecks {
    fn default() -> CapabilityChecks {
        CapabilityChecks::new()
    }
}

impl CapabilityChecks {
    /// Every capability unchecked.
    pub fn new() -> CapabilityChecks {
        CapabilityChecks {
            text: Outcome::Unchecked,
            vision: Outcome::Unchecked,
            image: Outcome::Unchecked,
            upscale: Outcome::Unchecked,
        }
    }

    /// The outcome of `capability`.
    pub fn outcome(&self, capability: Capability) -> &Outcome {
        match capability {
            Capability::Text => &self.text,
            Capability::Vision => &self.vision,
            Capability::Image => &self.image,
            Capability::Upscale => &self.upscale,
        }
    }

    /// Keep `outcome` for `capability` and leave the others as they are.
    pub fn record(&mut self, capability: Capability, outcome: Outcome) {
        match capability {
            Capability::Text => self.text = outcome,
            Capability::Vision => self.vision = outcome,
            Capability::Image => self.image = outcome,
            Capability::Upscale => self.upscale = outcome,
        }
    }

    /// Check `capability` again and keep what it finds; a retry of one
    /// capability never changes another.
    pub fn recheck<T: Transport>(
        &mut self,
        client: &ProviderClient<T>,
        capability: Capability,
        declared: bool,
        config: &ProviderConfig,
        secret: &Secret,
    ) -> &Outcome {
        let outcome = check(client, capability, declared, config, secret);
        self.record(capability, outcome);
        self.outcome(capability)
    }

    /// Whether `capability` may be used.
    pub fn available(&self, capability: Capability) -> bool {
        self.outcome(capability).available()
    }

    /// Whether the check closed `capability`.
    pub fn closed(&self, capability: Capability) -> bool {
        self.outcome(capability).closed()
    }

    /// Whether the probe proved `capability` itself, not just its
    /// connection. Only a capability with a probe of its own can be
    /// proven.
    pub fn proves(&self, capability: Capability) -> bool {
        capability.has_own_probe() && self.available(capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::provider::{
        Capabilities, ProviderProtocol, RecordedResponse, ReplayTransport, TransportError,
        DEFAULT_TIMEOUT_SECS,
    };
    use crate::net::{HttpRequest, HttpResponse};
    use std::cell::RefCell;
    use std::collections::VecDeque;

    const CHAT_OK: &str = r#"{"id":"chatcmpl-1","model":"gpt-test","choices":[{"index":0,"message":{"role":"assistant","content":"pong"},"finish_reason":"stop"}]}"#;
    const CHAT_TOOL: &str = r#"{"id":"chatcmpl-2","model":"gpt-test","choices":[{"index":0,"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"ping","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#;
    const SECRET: &str = "sk-test-secret";

    fn config() -> ProviderConfig {
        ProviderConfig {
            name: "测试连接".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            protocol: ProviderProtocol::ChatCompletions,
            model: "gpt-test".to_string(),
            key_ref: "env:FANGCUN_TEST_KEY".to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            max_concurrency: 2,
            cost_limit: Some(1.0),
            capabilities: Capabilities {
                text: true,
                tools: false,
                images: true,
            },
        }
    }

    fn secret() -> Secret {
        Secret::new(SECRET)
    }

    fn recorded(status: u16, body: &str) -> RecordedResponse {
        RecordedResponse {
            status,
            body: body.to_string(),
            retry_after: None,
        }
    }

    /// A recorded conversation whose n-th answer times out instead of
    /// arriving; every other answer comes from the replay.
    struct Flaky {
        replay: ReplayTransport,
        timeouts: RefCell<VecDeque<bool>>,
    }

    impl Flaky {
        fn new(responses: Vec<RecordedResponse>, timeouts: Vec<bool>) -> Flaky {
            Flaky {
                replay: ReplayTransport::new(responses),
                timeouts: RefCell::new(timeouts.into()),
            }
        }
    }

    impl Transport for Flaky {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            let timeout = self.timeouts.borrow_mut().pop_front().unwrap_or(false);
            if timeout {
                return Err(TransportError::TimedOut);
            }
            self.replay.send(request)
        }
    }

    /// Every capability is checked on its own: one refused key closes
    /// its capability and leaves the others usable.
    #[test]
    fn one_failing_capability_leaves_the_others_alone() {
        let client = ProviderClient::new(ReplayTransport::new(vec![
            recorded(200, CHAT_OK),
            recorded(401, ""),
        ]));
        let declarations = Declarations {
            text: true,
            vision: false,
            image: true,
            upscale: false,
        };

        let checks = check_all(&client, &declarations, &config(), &secret());

        assert_eq!(
            checks.outcome(Capability::Text),
            &Outcome::Passed {
                text: true,
                tools: false,
                model: Some("gpt-test".to_string()),
            }
        );
        assert_eq!(
            checks.outcome(Capability::Image),
            &Outcome::Failed(Failure::Unauthorized)
        );
        assert!(checks.available(Capability::Text));
        assert!(!checks.available(Capability::Image));
        assert!(checks.closed(Capability::Image));
        assert!(!checks.closed(Capability::Text));
        assert_eq!(client.transport().remaining(), 0, "both were probed");
    }

    /// A single timeout closes its own capability only, and is not
    /// retried automatically.
    #[test]
    fn a_timeout_closes_one_capability_and_is_not_retried() {
        let client = ProviderClient::new(Flaky::new(
            vec![recorded(200, CHAT_OK), recorded(200, CHAT_TOOL)],
            vec![true, false],
        ));
        let declarations = Declarations {
            text: true,
            vision: false,
            image: true,
            upscale: false,
        };

        let checks = check_all(&client, &declarations, &config(), &secret());

        assert_eq!(
            checks.outcome(Capability::Text),
            &Outcome::Failed(Failure::Timeout)
        );
        assert!(checks.available(Capability::Image), "image is unaffected");
        assert!(!checks.outcome(Capability::Text).available());
        assert!(
            matches!(
                checks.outcome(Capability::Text),
                Outcome::Failed(failure) if !failure.may_retry()
            ),
            "a timeout is not retried automatically"
        );
    }

    /// A capability that failed and is checked again recovers, and the
    /// retry changes nothing else.
    #[test]
    fn a_failed_capability_recovers_on_a_later_check() {
        let client = ProviderClient::new(ReplayTransport::new(vec![
            recorded(429, ""),
            recorded(200, CHAT_OK),
        ]));
        let mut checks = CapabilityChecks::new();
        let declarations = Declarations::from_config(&config());

        checks.recheck(
            &client,
            Capability::Text,
            declarations.get(Capability::Text),
            &config(),
            &secret(),
        );
        assert_eq!(
            checks.outcome(Capability::Text),
            &Outcome::Failed(Failure::RateLimited {
                retry_after_secs: None
            })
        );
        assert!(checks.outcome(Capability::Image).unchecked());

        checks.recheck(
            &client,
            Capability::Text,
            declarations.get(Capability::Text),
            &config(),
            &secret(),
        );
        assert!(checks.available(Capability::Text), "the retry recovered");
        assert!(checks.outcome(Capability::Image).unchecked(), "untouched");
        assert!(checks.outcome(Capability::Vision).unchecked(), "untouched");
    }

    /// A capability nothing declares is reported as unsupported and
    /// sends no request, so the recorded answers are left for the
    /// declared ones.
    #[test]
    fn an_undeclared_capability_is_unsupported_and_sends_nothing() {
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, CHAT_OK)]));
        let declarations = Declarations::from_config(&config());
        assert!(!declarations.get(Capability::Vision));
        assert!(!declarations.get(Capability::Upscale));

        let checks = check_all(&client, &declarations, &config(), &secret());

        assert_eq!(
            checks.outcome(Capability::Vision),
            &Outcome::Unsupported(Unsupported::NotDeclared)
        );
        assert_eq!(
            checks.outcome(Capability::Upscale),
            &Outcome::Unsupported(Unsupported::NotDeclared)
        );
        assert!(checks.closed(Capability::Vision));
        assert!(!checks.available(Capability::Vision));
        assert_eq!(client.transport().sent().len(), 2, "text and image only");
        assert_eq!(client.transport().remaining(), 0);
    }

    /// The statuses are classified as the adapter classifies them, and
    /// the wait of a 429 is kept.
    #[test]
    fn statuses_are_classified_and_the_wait_is_kept() {
        let client = ProviderClient::new(ReplayTransport::new(vec![
            RecordedResponse {
                status: 429,
                body: String::new(),
                retry_after: Some("7".to_string()),
            },
            recorded(404, ""),
            recorded(503, ""),
            recorded(200, "not json"),
        ]));
        let config = config();

        let rate = check(&client, Capability::Text, true, &config, &secret());
        assert_eq!(
            rate,
            Outcome::Failed(Failure::RateLimited {
                retry_after_secs: Some(7)
            })
        );
        let missing = check(&client, Capability::Text, true, &config, &secret());
        assert_eq!(missing, Outcome::Failed(Failure::NotFound));
        let other = check(&client, Capability::Text, true, &config, &secret());
        assert_eq!(other, Outcome::Failed(Failure::Http { status: 503 }));
        let bad = check(&client, Capability::Text, true, &config, &secret());
        assert_eq!(bad, Outcome::Failed(Failure::BadResponse));
    }

    /// A probe proves the connection, not the capability: only text has
    /// a probe of its own.
    #[test]
    fn a_probe_proves_the_connection_not_the_capability() {
        let client = ProviderClient::new(ReplayTransport::new(vec![
            recorded(200, CHAT_OK),
            recorded(200, CHAT_TOOL),
            recorded(200, CHAT_OK),
            recorded(200, CHAT_OK),
        ]));
        let declarations = Declarations {
            text: true,
            vision: true,
            image: true,
            upscale: true,
        };

        let checks = check_all(&client, &declarations, &config(), &secret());

        for capability in Capability::ALL {
            assert!(checks.available(capability), "{capability:?} passed");
        }
        assert!(checks.proves(Capability::Text));
        assert!(!checks.proves(Capability::Image), "a text probe proves no image");
        assert!(!checks.proves(Capability::Vision));
        assert!(!checks.proves(Capability::Upscale));
        assert!(!Capability::Image.has_own_probe());
        assert_eq!(
            checks.outcome(Capability::Vision),
            &Outcome::Passed {
                text: false,
                tools: true,
                model: Some("gpt-test".to_string()),
            },
            "the second answer carried the tool call"
        );
        assert_eq!(client.transport().remaining(), 0, "each was probed once");
    }

    /// The key never reaches an outcome, a recorded request or the
    /// interface keys, whatever the service answers.
    #[test]
    fn the_key_never_shows_up() {
        let client = ProviderClient::new(ReplayTransport::new(vec![recorded(200, CHAT_OK)]));
        let checks = check_all(
            &client,
            &Declarations::from_config(&config()),
            &config(),
            &secret(),
        );
        assert!(!format!("{checks:?}").contains(SECRET));
        for request in client.transport().sent() {
            assert!(!format!("{request:?}").contains(SECRET), "{request:?}");
            let authorization = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.as_str());
            assert_eq!(authorization, Some("***"), "the header is redacted");
        }

        // A transport message that carries the key is scrubbed before it
        // is kept.
        let failure = Failure::new(
            ProviderError::Transport(format!("no answer from the host for {SECRET}")),
            &secret(),
        );
        assert_eq!(
            failure,
            Failure::Transport("no answer from the host for ***".to_string())
        );
        assert!(!format!("{failure:?}").contains(SECRET));
        assert_eq!(failure.key(), "conn.cap_err_transport");
        assert!(!format!("{:?}", secret()).contains(SECRET));
        assert!(!format!("{}", secret()).contains(SECRET));
    }

    /// An empty key is refused by the adapter's own rules, as a
    /// configuration failure.
    #[test]
    fn an_empty_key_is_a_configuration_failure() {
        let client = ProviderClient::new(ReplayTransport::new(Vec::new()));
        let outcome = check(
            &client,
            Capability::Text,
            true,
            &config(),
            &Secret::new("   "),
        );
        assert_eq!(
            outcome,
            Outcome::Failed(Failure::Config(ConfigError::EmptySecret))
        );
        assert_eq!(outcome.key(), "conn.cap_state_failed");
        assert!(matches!(
            &outcome,
            Outcome::Failed(failure) if failure.key() == "conn.err_secret"
        ));
        assert_eq!(client.transport().sent().len(), 0, "nothing was sent");
    }

    /// Every capability has its own name and state in the interface, and
    /// a fresh set of checks has nothing recorded.
    #[test]
    fn every_capability_has_its_own_name_and_state() {
        let mut keys = Vec::new();
        for capability in Capability::ALL {
            keys.push(capability.key());
        }
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 4, "four different names: {keys:?}");

        let checks = CapabilityChecks::new();
        for capability in Capability::ALL {
            assert!(checks.outcome(capability).unchecked());
            assert_eq!(checks.outcome(capability).key(), "conn.cap_state_unchecked");
            assert!(!checks.available(capability));
            assert!(!checks.closed(capability));
        }
        assert_eq!(Capability::Text.key(), "conn.cap_text");
        assert_eq!(
            Unsupported::NotDeclared.key(),
            "conn.cap_unsupported_not_declared"
        );
    }

    /// Declarations can be set one capability at a time.
    #[test]
    fn declarations_are_set_per_capability() {
        let mut declarations = Declarations::default();
        assert!(!declarations.get(Capability::Vision));
        declarations.set(Capability::Vision, true);
        assert!(declarations.get(Capability::Vision));
        assert!(!declarations.get(Capability::Text), "the others stay unset");
        assert!(!declarations.get(Capability::Image));
        assert!(!declarations.get(Capability::Upscale));

        let from_config = Declarations::from_config(&config());
        assert!(from_config.get(Capability::Text));
        assert!(from_config.get(Capability::Image));
        assert!(!from_config.get(Capability::Vision));
        assert!(!from_config.get(Capability::Upscale));
    }
}
