//! Q03 connection management: two model connections, one for the
//! assistant's text planning and one for image generation. Each keeps its
//! own base URL, protocol and model name.
//!
//! A raw key never enters the settings: a connection stores only a key
//! reference such as `env:OPENAI_API_KEY`, and a key typed in the panel
//! lives in egui's temporary memory for that session only.

use crate::assistant::provider::{
    BaseUrl, Capabilities, ConfigError, FieldMapping, ProviderConfig, ProviderProtocol,
};
use serde::{Deserialize, Serialize};

/// The two connections kept apart in the settings and the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Text planning: the Fangcun Assistant.
    Text,
    /// Image generation: the AI Generate panel.
    Image,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Text, Channel::Image];

    /// The channel's name in the interface.
    pub fn key(self) -> &'static str {
        match self {
            Channel::Text => "conn.text",
            Channel::Image => "conn.image",
        }
    }

    /// The one-line hint under the channel's name.
    pub fn hint_key(self) -> &'static str {
        match self {
            Channel::Text => "conn.text_hint",
            Channel::Image => "conn.image_hint",
        }
    }
}

/// One connection. It never holds a key, only `key_ref`: the name of
/// where the host keeps it (`env:NAME`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Connection {
    pub name: String,
    #[serde(serialize_with = "save_address")]
    pub base_url: String,
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping: Option<FieldMapping>,
    pub model: String,
    #[serde(serialize_with = "save_reference")]
    pub key_ref: String,
    pub timeout_secs: u64,
    pub max_concurrency: u32,
    pub cost_limit: Option<f64>,
    pub text: bool,
    pub tools: bool,
    pub images: bool,
}

impl Default for Connection {
    fn default() -> Connection {
        Connection {
            name: String::new(),
            base_url: "https://api.openai.com/v1".into(),
            protocol: ProviderProtocol::ChatCompletions.name().into(),
            mapping: None,
            model: String::new(),
            key_ref: "env:OPENAI_API_KEY".into(),
            timeout_secs: 60,
            max_concurrency: 2,
            cost_limit: None,
            text: true,
            tools: false,
            images: false,
        }
    }
}

impl Connection {
    /// The wire protocol this connection speaks; an unknown saved name
    /// falls back to Chat Completions.
    pub fn protocol(&self) -> ProviderProtocol {
        ProviderProtocol::parse(&self.protocol).unwrap_or(ProviderProtocol::ChatCompletions)
    }

    pub fn set_protocol(&mut self, protocol: ProviderProtocol) {
        self.protocol = protocol.name().to_string();
    }

    /// The settings in the adapter's own shape, so one validator checks
    /// both the saved connection and a request.
    pub fn config(&self) -> ProviderConfig {
        ProviderConfig {
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            protocol: self.protocol(),
            model: self.model.clone(),
            key_ref: self.key_ref.clone(),
            timeout_secs: self.timeout_secs,
            max_concurrency: self.max_concurrency,
            cost_limit: self.cost_limit,
            capabilities: Capabilities {
                text: self.text,
                tools: self.tools,
                images: self.images,
            },
        }
    }

    /// Check the connection with the adapter's rules (address, HTTPS,
    /// model, key reference, timeout, concurrency, cost cap).
    pub fn validate(&self) -> Result<BaseUrl, ConfigError> {
        if self.base_url.contains(['?', '#']) {
            return Err(ConfigError::BadBaseUrl);
        }
        self.config().validate()
    }

    /// The key a reference names, read when needed and never stored.
    pub fn resolve_key(&self) -> Option<String> {
        resolve_key(&self.key_ref)
    }
}

/// Read the key a `key_ref` names (`env:NAME`). The value goes to the
/// caller only and is never logged or saved.
fn env_name(reference: &str) -> Option<&str> {
    let name = reference.trim().strip_prefix("env:")?;
    let first = name.as_bytes().first()?;
    if !(first.is_ascii_alphabetic() || *first == b'_')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(name)
}

fn save_reference<S: serde::Serializer>(value: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(if key_ref_supported(value) {
        value.trim()
    } else {
        ""
    })
}

fn save_address<S: serde::Serializer>(value: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(
        if BaseUrl::parse(value).is_ok() && !value.contains(['?', '#']) {
            value.trim()
        } else {
            ""
        },
    )
}

pub fn resolve_key(key_ref: &str) -> Option<String> {
    let name = env_name(key_ref)?;
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

pub fn key_ref_supported(key_ref: &str) -> bool {
    env_name(key_ref).is_some()
}

/// Both connections, saved in `settings.json` under `connections`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Connections {
    pub text: Connection,
    pub image: Connection,
}

impl Default for Connections {
    fn default() -> Connections {
        Connections {
            text: Connection {
                name: "Fangcun Assistant".into(),
                text: true,
                tools: true,
                ..Connection::default()
            },
            image: Connection {
                name: "AI Generate".into(),
                text: false,
                tools: false,
                images: true,
                ..Connection::default()
            },
        }
    }
}

impl Connections {
    pub fn channel(&self, channel: Channel) -> &Connection {
        match channel {
            Channel::Text => &self.text,
            Channel::Image => &self.image,
        }
    }

    pub fn channel_mut(&mut self, channel: Channel) -> &mut Connection {
        match channel {
            Channel::Text => &mut self.text,
            Channel::Image => &mut self.image,
        }
    }

    /// What keeps each connection from being ready, in channel order.
    pub fn problems(&self) -> Vec<(Channel, ConfigError)> {
        Channel::ALL
            .into_iter()
            .filter_map(|c| self.channel(c).validate().err().map(|e| (c, e)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(mut conn: Connection) -> Connection {
        conn.model = "test-model".into();
        conn
    }

    #[test]
    fn two_connections_keep_their_own_address_and_model() {
        let mut conns = Connections::default();
        conns.text.base_url = "https://text.example.com/v1".into();
        conns.text.model = "planner-1".into();
        conns.image.base_url = "https://image.example.com/proxy/v1".into();
        conns.image.model = "painter-2".into();
        conns.image.set_protocol(ProviderProtocol::Responses);

        let json = serde_json::to_string(&conns).unwrap();
        let back: Connections = serde_json::from_str(&json).unwrap();

        assert_eq!(back.text.base_url, "https://text.example.com/v1");
        assert_eq!(back.text.model, "planner-1");
        assert_eq!(back.image.base_url, "https://image.example.com/proxy/v1");
        assert_eq!(back.image.model, "painter-2");
        assert_eq!(back.text.protocol(), ProviderProtocol::ChatCompletions);
        assert_eq!(back.image.protocol(), ProviderProtocol::Responses);
        assert_ne!(back.text.base_url, back.image.base_url);
        assert_ne!(back.text.model, back.image.model);
        assert!(back.problems().is_empty(), "{:?}", back.problems());
    }

    #[test]
    fn settings_json_never_holds_the_key_only_its_reference() {
        let name = "TRACEDRAW_Q03_TEST_SECRET";
        let secret = "sk-q03-never-saved-9f3a";
        std::env::set_var(name, secret);

        let mut conns = Connections::default();
        conns.text = ready(conns.text);
        conns.image = ready(conns.image);
        conns.text.key_ref = format!("env:{name}");
        conns.image.key_ref = format!("env:{name}");

        let mut settings = crate::settings::Settings::default();
        settings.connections = conns.clone();
        let saved = serde_json::to_string(&settings).unwrap();
        assert!(!saved.contains(secret), "the key leaked into settings.json");
        assert!(saved.contains(&format!("env:{name}")));
        assert!(!format!("{conns:?}").contains(secret));

        // What a restart reads: only the reference; the key is looked up
        // from where the reference points.
        let back: crate::settings::Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.connections, conns);
        assert_eq!(back.connections.text.resolve_key().as_deref(), Some(secret));
        assert_eq!(
            back.connections.image.resolve_key().as_deref(),
            Some(secret)
        );

        std::env::remove_var(name);
        assert!(back.connections.text.resolve_key().is_none());
        assert!(back.connections.image.resolve_key().is_none());
    }

    #[test]
    fn invalid_credentials_are_not_persisted() {
        for bad in [
            "raw-secret",
            "env:KEY=raw-secret",
            "env:9BAD",
            "env:INVALID NAME",
        ] {
            let mut c = Connection::default();
            c.key_ref = bad.into();
            c.base_url = "https://example.com/v1?token=raw-secret".into();
            let saved = serde_json::to_value(&c).unwrap();
            assert_eq!(saved["key_ref"], "");
            assert_eq!(saved["base_url"], "");
            assert!(!key_ref_supported(bad));
        }
    }

    #[test]
    fn a_connection_is_checked_with_the_adapter_rules() {
        let mut c = ready(Connection {
            name: "A".into(),
            ..Connection::default()
        });
        assert!(c.validate().is_ok());
        c.base_url = "http://example.com/v1".into();
        assert_eq!(c.validate(), Err(ConfigError::NotHttps));
        c.base_url = "http://127.0.0.1:8080/v1".into();
        assert!(c.validate().is_ok());
        c.base_url = "https://user:pw@example.com/v1".into();
        assert_eq!(c.validate(), Err(ConfigError::UserInfoNotAllowed));
        c.base_url = "https://example.com/v1".into();
        c.model.clear();
        assert_eq!(c.validate(), Err(ConfigError::EmptyModel));
        c.model = "m".into();
        c.key_ref.clear();
        assert_eq!(c.validate(), Err(ConfigError::EmptyKeyRef));
        c.key_ref = "env:".into();
        assert!(!key_ref_supported(&c.key_ref));
        assert!(c.resolve_key().is_none());
        c.key_ref = "credential:x".into();
        assert!(!key_ref_supported(&c.key_ref));
    }
}
