//! Multiple provider profiles and hot switching (E37).
//!
//! One connection is not always enough: text planning, vision, image
//! generation and upscaling may each use a different service, model or
//! key. This module keeps a bounded registry of named profiles per
//! capability slot and lets the active profile of each slot switch
//! immediately, without a restart.
//! - The four slots reuse [`Capability`] from `capability_check`:
//!   `Text` (text planning), `Vision`, `Image` (image generation) and
//!   `Upscale` (upscaling). [`slot_name`] and [`slot_from_name`] map them
//!   to the stable names used in the export JSON (`text`, `vision`,
//!   `image`, `upscale`).
//! - A profile stores only a *reference* to its key, never the key:
//!   [`KeyRef::Env`] (`env:NAME`) names an environment variable and
//!   [`KeyRef::Session`] (`session:<id>`) names an entry in the
//!   in-memory [`SessionSecrets`] store supplied at runtime. Plaintext
//!   key patterns (`sk-...`, `Bearer ...`, long token runs), paths, empty
//!   values and control characters are refused.
//! - [`ProviderProfiles`] registers validated [`ProviderProfile`] values
//!   per slot (bounded per slot and in total), keeps an independent
//!   active profile per slot, and activates a profile by id. Activation
//!   is a registry update only, so the switch is immediate.
//! - [`ProviderProfiles::to_json`] writes versioned JSON (`version: 1`)
//!   with profiles metadata (including `key_ref`) and active ids.
//!   [`ProviderProfiles::from_json`] and
//!   [`ProviderProfiles::import_json`] parse it strictly: bounded bytes,
//!   unknown fields refused (including `api_key`, `key`, `secret`),
//!   wrong version, duplicate ids, an active id that is not among the
//!   slot's profiles and plaintext-like key references are all errors.
//!   The session secret values are never part of the export.
//! - Secret resolution takes the environment lookup as a closure from
//!   the caller; this module never reads the process environment itself.
//!   Session references resolve from [`SessionSecrets`]. [`ProfileError`]
//!   carries no secret values and no unbounded input text.
//! - Secrets travel as [`Secret`], whose `Debug` and `Display` print
//!   `***`. [`ProviderProfile::redacted_summary`] and
//!   [`ProviderProfiles::redacted_active`] produce log lines with id,
//!   slot, URL, model, protocol, `key_ref` and `***` for the secret.
//! - The module does no file, network, clock, environment or process
//!   access and is safe for the browser build.

use crate::assistant::capability_check::Capability;
use crate::assistant::provider::{
    BaseUrl, Capabilities, ConfigError, ProviderConfig, ProviderProtocol, Secret,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The export format version.
pub const EXPORT_VERSION: u64 = 1;
/// The largest export or import document accepted, in bytes.
pub const MAX_EXPORT_BYTES: usize = 64 * 1024;
/// The longest profile id, in bytes.
pub const MAX_PROFILE_ID_LEN: usize = 64;
/// The longest environment variable name in an `env:` reference.
pub const MAX_ENV_NAME_LEN: usize = 64;
/// The longest session id in a `session:` reference.
pub const MAX_SESSION_ID_LEN: usize = 64;
/// The longest key reference text (`session:` plus the longest id).
pub const MAX_KEY_REF_LEN: usize = 8 + MAX_SESSION_ID_LEN;
/// The most profiles one slot may hold.
pub const MAX_PROFILES_PER_SLOT: usize = 16;
/// The most profiles the whole registry may hold.
pub const MAX_PROFILES_TOTAL: usize = 64;
/// The most session secrets the in-memory store may hold.
pub const MAX_SESSION_SECRETS: usize = 64;
/// The longest secret value accepted, in bytes.
pub const MAX_SECRET_LEN: usize = 4096;
/// A run of this many ASCII alphanumerics counts as a token, not a name.
pub const SECRET_RUN_LEN: usize = 20;

/// The stable slot names used in the export JSON and redacted lines.
pub fn slot_name(slot: Capability) -> &'static str {
    match slot {
        Capability::Text => "text",
        Capability::Vision => "vision",
        Capability::Image => "image",
        Capability::Upscale => "upscale",
    }
}

/// The slot named `name`, if it is one of the four.
pub fn slot_from_name(name: &str) -> Option<Capability> {
    match name {
        "text" => Some(Capability::Text),
        "vision" => Some(Capability::Vision),
        "image" => Some(Capability::Image),
        "upscale" => Some(Capability::Upscale),
        _ => None,
    }
}

/// Where a connection's key is kept: an environment variable name or a
/// session secret id. It never holds the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeyRef {
    /// `env:NAME`, where `NAME` is 1 to 64 uppercase letters, digits or
    /// underscores.
    Env(String),
    /// `session:<id>`, where the id is 1 to 64 lowercase letters, digits,
    /// underscores or hyphens.
    Session(String),
}

impl KeyRef {
    /// Parse a key reference. Empty values, paths, control characters,
    /// whitespace and plaintext key patterns are refused.
    pub fn parse(text: &str) -> Result<KeyRef, ProfileError> {
        if text.is_empty() || text.trim().is_empty() {
            return Err(ProfileError::EmptyKeyRef);
        }
        if text.len() > MAX_KEY_REF_LEN {
            return Err(ProfileError::KeyRefTooLong);
        }
        if looks_like_secret(text) {
            return Err(ProfileError::PlaintextKeyRef);
        }
        if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ProfileError::InvalidKeyRef);
        }
        if text.contains('/') || text.contains('\\') {
            return Err(ProfileError::InvalidKeyRef);
        }
        if let Some(name) = text.strip_prefix("env:") {
            validate_env_name(name)?;
            return Ok(KeyRef::Env(name.to_string()));
        }
        if let Some(id) = text.strip_prefix("session:") {
            validate_session_id(id)?;
            return Ok(KeyRef::Session(id.to_string()));
        }
        Err(ProfileError::InvalidKeyRef)
    }
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyRef::Env(name) => write!(f, "env:{}", name),
            KeyRef::Session(id) => write!(f, "session:{}", id),
        }
    }
}

/// Why a profile, a key reference, a secret or an import was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileError {
    /// The profile id is empty.
    EmptyProfileId,
    /// The profile id is longer than `MAX_PROFILE_ID_LEN`.
    ProfileIdTooLong,
    /// The profile id contains characters outside lowercase letters,
    /// digits, underscore and hyphen.
    InvalidProfileId,
    /// The embedded [`ProviderConfig`] failed its own validation.
    InvalidConfig(ConfigError),
    /// The key reference is empty.
    EmptyKeyRef,
    /// The key reference is longer than `MAX_KEY_REF_LEN`.
    KeyRefTooLong,
    /// The key reference is malformed (prefix, whitespace, control
    /// characters or path separators).
    InvalidKeyRef,
    /// The key reference looks like a plaintext key or token.
    PlaintextKeyRef,
    /// The `env:` name is not 1 to 64 uppercase letters, digits or
    /// underscores.
    InvalidEnvName,
    /// The `session:` id is not 1 to 64 lowercase letters, digits,
    /// underscores or hyphens.
    InvalidSessionId,
    /// A profile with this id already exists in the slot.
    DuplicateProfile,
    /// The slot already holds `MAX_PROFILES_PER_SLOT` profiles.
    TooManyProfilesInSlot,
    /// The registry already holds `MAX_PROFILES_TOTAL` profiles.
    TooManyProfiles,
    /// No profile with this id exists in the slot (or the slot has no
    /// active profile).
    ProfileNotFound,
    /// An imported slot's active id is not among its profiles.
    ActiveProfileMissing,
    /// The environment lookup returned no value for the referenced name.
    EnvValueMissing,
    /// The session store has no secret for the referenced id.
    SessionSecretMissing,
    /// The resolved or supplied secret is empty or only spaces.
    EmptySecret,
    /// The secret is longer than `MAX_SECRET_LEN`.
    SecretTooLong,
    /// The session store already holds `MAX_SESSION_SECRETS` secrets.
    TooManySessionSecrets,
    /// The export or import exceeds `MAX_EXPORT_BYTES`.
    ExportTooLarge,
    /// The import text is not valid JSON.
    InvalidJson,
    /// A JSON value that must be an object is not one.
    NotObject,
    /// The export version is not `EXPORT_VERSION`.
    UnsupportedVersion,
    /// A JSON object carries a field this version does not define.
    UnknownField,
    /// A required JSON field is missing.
    MissingField(&'static str),
    /// A JSON field has the wrong JSON type.
    WrongType(&'static str),
    /// The export contains a slot name other than the four known ones.
    InvalidSlot,
    /// The protocol name is not one the adapter speaks.
    InvalidProtocol,
}

impl ProfileError {
    /// A stable snake_case code for the error.
    pub fn code(&self) -> &'static str {
        match self {
            ProfileError::EmptyProfileId => "empty_profile_id",
            ProfileError::ProfileIdTooLong => "profile_id_too_long",
            ProfileError::InvalidProfileId => "invalid_profile_id",
            ProfileError::InvalidConfig(_) => "invalid_config",
            ProfileError::EmptyKeyRef => "empty_key_ref",
            ProfileError::KeyRefTooLong => "key_ref_too_long",
            ProfileError::InvalidKeyRef => "invalid_key_ref",
            ProfileError::PlaintextKeyRef => "plaintext_key_ref",
            ProfileError::InvalidEnvName => "invalid_env_name",
            ProfileError::InvalidSessionId => "invalid_session_id",
            ProfileError::DuplicateProfile => "duplicate_profile",
            ProfileError::TooManyProfilesInSlot => "too_many_profiles_in_slot",
            ProfileError::TooManyProfiles => "too_many_profiles",
            ProfileError::ProfileNotFound => "profile_not_found",
            ProfileError::ActiveProfileMissing => "active_profile_missing",
            ProfileError::EnvValueMissing => "env_value_missing",
            ProfileError::SessionSecretMissing => "session_secret_missing",
            ProfileError::EmptySecret => "empty_secret",
            ProfileError::SecretTooLong => "secret_too_long",
            ProfileError::TooManySessionSecrets => "too_many_session_secrets",
            ProfileError::ExportTooLarge => "export_too_large",
            ProfileError::InvalidJson => "invalid_json",
            ProfileError::NotObject => "not_object",
            ProfileError::UnsupportedVersion => "unsupported_version",
            ProfileError::UnknownField => "unknown_field",
            ProfileError::MissingField(_) => "missing_field",
            ProfileError::WrongType(_) => "wrong_type",
            ProfileError::InvalidSlot => "invalid_slot",
            ProfileError::InvalidProtocol => "invalid_protocol",
        }
    }
}

/// The stable name of a [`ConfigError`], used inside error messages so
/// the message never echoes input.
fn config_error_name(error: ConfigError) -> &'static str {
    match error {
        ConfigError::EmptyName => "empty_name",
        ConfigError::EmptyModel => "empty_model",
        ConfigError::EmptyKeyRef => "empty_key_ref",
        ConfigError::EmptySecret => "empty_secret",
        ConfigError::BadBaseUrl => "bad_base_url",
        ConfigError::NotHttps => "not_https",
        ConfigError::UserInfoNotAllowed => "user_info_not_allowed",
        ConfigError::ZeroTimeout => "zero_timeout",
        ConfigError::TimeoutTooLong => "timeout_too_long",
        ConfigError::ZeroConcurrency => "zero_concurrency",
        ConfigError::TooMuchConcurrency => "too_much_concurrency",
        ConfigError::BadCostLimit => "bad_cost_limit",
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileError::EmptyProfileId => f.write_str("profile id is empty"),
            ProfileError::ProfileIdTooLong => f.write_str("profile id is too long"),
            ProfileError::InvalidProfileId => {
                f.write_str("profile id contains characters that are not allowed")
            }
            ProfileError::InvalidConfig(error) => {
                write!(f, "provider config is invalid: {}", config_error_name(*error))
            }
            ProfileError::EmptyKeyRef => f.write_str("key reference is empty"),
            ProfileError::KeyRefTooLong => f.write_str("key reference is too long"),
            ProfileError::InvalidKeyRef => f.write_str("key reference is not valid"),
            ProfileError::PlaintextKeyRef => {
                f.write_str("key reference looks like a plaintext key")
            }
            ProfileError::InvalidEnvName => {
                f.write_str("environment key reference name is not valid")
            }
            ProfileError::InvalidSessionId => {
                f.write_str("session key reference id is not valid")
            }
            ProfileError::DuplicateProfile => {
                f.write_str("profile id already exists in this slot")
            }
            ProfileError::TooManyProfilesInSlot => {
                f.write_str("too many profiles in this slot")
            }
            ProfileError::TooManyProfiles => f.write_str("too many profiles"),
            ProfileError::ProfileNotFound => f.write_str("profile not found"),
            ProfileError::ActiveProfileMissing => {
                f.write_str("active profile is not among the slot profiles")
            }
            ProfileError::EnvValueMissing => {
                f.write_str("environment key reference is not set")
            }
            ProfileError::SessionSecretMissing => {
                f.write_str("session secret is not set")
            }
            ProfileError::EmptySecret => f.write_str("resolved secret is empty"),
            ProfileError::SecretTooLong => f.write_str("secret is too long"),
            ProfileError::TooManySessionSecrets => {
                f.write_str("too many session secrets")
            }
            ProfileError::ExportTooLarge => {
                f.write_str("profile export exceeds the byte limit")
            }
            ProfileError::InvalidJson => f.write_str("profile export is not valid JSON"),
            ProfileError::NotObject => {
                f.write_str("profile export value is not a JSON object")
            }
            ProfileError::UnsupportedVersion => {
                f.write_str("profile export version is not supported")
            }
            ProfileError::UnknownField => {
                f.write_str("profile export contains an unknown field")
            }
            ProfileError::MissingField(field) => {
                write!(f, "profile export is missing field '{}'", field)
            }
            ProfileError::WrongType(field) => {
                write!(f, "profile export field '{}' has the wrong type", field)
            }
            ProfileError::InvalidSlot => {
                f.write_str("profile export contains an unknown slot")
            }
            ProfileError::InvalidProtocol => {
                f.write_str("provider protocol is not supported")
            }
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<ConfigError> for ProfileError {
    fn from(error: ConfigError) -> ProfileError {
        ProfileError::InvalidConfig(error)
    }
}

/// Whether `text` looks like a plaintext key or token: a provider key
/// prefix, a bearer token, or a long uninterrupted run of ASCII
/// alphanumerics.
fn looks_like_secret(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("bearer") || lower.contains("sk-") {
        return true;
    }
    let mut run = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            run += 1;
            if run >= SECRET_RUN_LEN {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

/// Check an `env:` name: 1 to 64 uppercase letters, digits or
/// underscores, and not plaintext-like.
fn validate_env_name(name: &str) -> Result<(), ProfileError> {
    if name.is_empty() || name.len() > MAX_ENV_NAME_LEN {
        return Err(ProfileError::InvalidEnvName);
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(ProfileError::InvalidEnvName);
    }
    if looks_like_secret(name) {
        return Err(ProfileError::PlaintextKeyRef);
    }
    Ok(())
}

/// Check a `session:` id: 1 to 64 lowercase letters, digits, underscores
/// or hyphens, and not plaintext-like.
fn validate_session_id(id: &str) -> Result<(), ProfileError> {
    if id.is_empty() || id.len() > MAX_SESSION_ID_LEN {
        return Err(ProfileError::InvalidSessionId);
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(ProfileError::InvalidSessionId);
    }
    if looks_like_secret(id) {
        return Err(ProfileError::PlaintextKeyRef);
    }
    Ok(())
}

/// Check a profile id: 1 to 64 lowercase letters, digits, underscores or
/// hyphens.
fn validate_profile_id(id: &str) -> Result<(), ProfileError> {
    if id.is_empty() {
        return Err(ProfileError::EmptyProfileId);
    }
    if id.len() > MAX_PROFILE_ID_LEN {
        return Err(ProfileError::ProfileIdTooLong);
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(ProfileError::InvalidProfileId);
    }
    Ok(())
}

/// One named provider configuration for one slot.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderProfile {
    pub id: String,
    pub config: ProviderConfig,
}

impl ProviderProfile {
    /// Build and validate a profile: strict id, [`ProviderConfig::validate`]
    /// and a key reference that parses as [`KeyRef`].
    pub fn new(
        id: impl Into<String>,
        config: ProviderConfig,
    ) -> Result<ProviderProfile, ProfileError> {
        let profile = ProviderProfile {
            id: id.into(),
            config,
        };
        profile.validate()?;
        Ok(profile)
    }

    /// Validate the id, the embedded configuration and the key
    /// reference, returning the parsed reference.
    pub fn validate(&self) -> Result<KeyRef, ProfileError> {
        validate_profile_id(&self.id)?;
        self.config.validate()?;
        KeyRef::parse(&self.config.key_ref)
    }

    /// Parse the stored `key_ref` string.
    pub fn key_ref(&self) -> Result<KeyRef, ProfileError> {
        KeyRef::parse(&self.config.key_ref)
    }

    /// A single redacted log line for this profile: slot, id, name, URL,
    /// model, protocol and `key_ref`, with `***` in place of the secret.
    /// A URL or key reference that does not validate is shown as
    /// `invalid` rather than echoed.
    pub fn redacted_summary(&self, slot: Capability) -> String {
        let url = match BaseUrl::parse(&self.config.base_url) {
            Ok(base) => base.to_string(),
            Err(_) => "invalid".to_string(),
        };
        let key_ref = match self.key_ref() {
            Ok(reference) => reference.to_string(),
            Err(_) => "invalid".to_string(),
        };
        format!(
            "slot={} id={} name={} url={} model={} protocol={} key_ref={} secret=***",
            slot_name(slot),
            self.id,
            self.config.name,
            url,
            self.config.model,
            self.config.protocol.name(),
            key_ref
        )
    }
}

/// The profiles and active id of one slot.
#[derive(Debug, Clone, Default, PartialEq)]
struct SlotProfiles {
    profiles: Vec<ProviderProfile>,
    active: Option<String>,
}

/// A bounded registry of provider profiles for the four capability
/// slots, each with its own active profile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderProfiles {
    text: SlotProfiles,
    vision: SlotProfiles,
    image: SlotProfiles,
    upscale: SlotProfiles,
}

impl ProviderProfiles {
    /// An empty registry.
    pub fn new() -> ProviderProfiles {
        ProviderProfiles::default()
    }

    fn slot_ref(&self, slot: Capability) -> &SlotProfiles {
        match slot {
            Capability::Text => &self.text,
            Capability::Vision => &self.vision,
            Capability::Image => &self.image,
            Capability::Upscale => &self.upscale,
        }
    }

    fn slot_mut(&mut self, slot: Capability) -> &mut SlotProfiles {
        match slot {
            Capability::Text => &mut self.text,
            Capability::Vision => &mut self.vision,
            Capability::Image => &mut self.image,
            Capability::Upscale => &mut self.upscale,
        }
    }

    /// The total number of registered profiles across all slots.
    pub fn len(&self) -> usize {
        self.text.profiles.len()
            + self.vision.profiles.len()
            + self.image.profiles.len()
            + self.upscale.profiles.len()
    }

    /// Whether no profile is registered in any slot.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number of profiles in one slot.
    pub fn slot_len(&self, slot: Capability) -> usize {
        self.slot_ref(slot).profiles.len()
    }

    /// The profiles registered in one slot, in registration order.
    pub fn profiles(&self, slot: Capability) -> &[ProviderProfile] {
        &self.slot_ref(slot).profiles
    }

    /// One profile of a slot by id.
    pub fn profile(&self, slot: Capability, id: &str) -> Option<&ProviderProfile> {
        self.profiles(slot)
            .iter()
            .find(|profile| profile.id.as_str() == id)
    }

    /// The active profile id of a slot, if one is active.
    pub fn active_id(&self, slot: Capability) -> Option<&str> {
        self.slot_ref(slot).active.as_deref()
    }

    /// The active profile of a slot, if one is active.
    pub fn active(&self, slot: Capability) -> Option<&ProviderProfile> {
        let id = self.active_id(slot)?;
        self.profile(slot, id)
    }

    /// The configuration of the active profile of a slot.
    pub fn active_config(&self, slot: Capability) -> Option<&ProviderConfig> {
        self.active(slot).map(|profile| &profile.config)
    }

    /// Register a profile in `slot`. The profile is validated again, the
    /// id must be new within the slot, and the per-slot and total limits
    /// apply. Registration does not change the active profile.
    pub fn register(
        &mut self,
        slot: Capability,
        profile: ProviderProfile,
    ) -> Result<(), ProfileError> {
        profile.validate()?;
        if self.profile(slot, &profile.id).is_some() {
            return Err(ProfileError::DuplicateProfile);
        }
        if self.slot_len(slot) >= MAX_PROFILES_PER_SLOT {
            return Err(ProfileError::TooManyProfilesInSlot);
        }
        if self.len() >= MAX_PROFILES_TOTAL {
            return Err(ProfileError::TooManyProfiles);
        }
        self.slot_mut(slot).profiles.push(profile);
        Ok(())
    }

    /// Make `id` the active profile of `slot`. The switch is a registry
    /// update and takes effect immediately. Returns the previous active
    /// id of that slot.
    pub fn activate(
        &mut self,
        slot: Capability,
        id: &str,
    ) -> Result<Option<String>, ProfileError> {
        validate_profile_id(id)?;
        if self.profile(slot, id).is_none() {
            return Err(ProfileError::ProfileNotFound);
        }
        Ok(self.slot_mut(slot).active.replace(id.to_string()))
    }

    /// A redacted log line for the active profile of `slot`.
    pub fn redacted_active(&self, slot: Capability) -> Option<String> {
        self.active(slot)
            .map(|profile| profile.redacted_summary(slot))
    }

    /// Resolve the secret of one named profile of a slot. Environment
    /// references call `lookup_env`; session references read `session`.
    /// Errors never carry the secret.
    pub fn resolve_secret<F>(
        &self,
        slot: Capability,
        profile_id: &str,
        lookup_env: F,
        session: &SessionSecrets,
    ) -> Result<Secret, ProfileError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let profile = self
            .profile(slot, profile_id)
            .ok_or(ProfileError::ProfileNotFound)?;
        let key_ref = KeyRef::parse(&profile.config.key_ref)?;
        resolve_key_ref(&key_ref, lookup_env, session)
    }

    /// Resolve the secret of the active profile of a slot.
    pub fn resolve_active_secret<F>(
        &self,
        slot: Capability,
        lookup_env: F,
        session: &SessionSecrets,
    ) -> Result<Secret, ProfileError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let profile = self.active(slot).ok_or(ProfileError::ProfileNotFound)?;
        let key_ref = KeyRef::parse(&profile.config.key_ref)?;
        resolve_key_ref(&key_ref, lookup_env, session)
    }

    /// Write the registry as versioned JSON (`version: 1`): all four
    /// slots, each with its active id (or `null`) and profile metadata
    /// including `key_ref`. Session secret values are never included.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        let mut slots: Map<String, Value> = Map::new();
        for slot in Capability::ALL {
            let mut slot_object: Map<String, Value> = Map::new();
            let active = match self.active_id(slot) {
                Some(id) => Value::String(id.to_string()),
                None => Value::Null,
            };
            let profiles: Vec<Value> = self
                .profiles(slot)
                .iter()
                .map(profile_to_value)
                .collect();
            slot_object.insert("active".to_string(), active);
            slot_object.insert("profiles".to_string(), Value::Array(profiles));
            slots.insert(slot_name(slot).to_string(), Value::Object(slot_object));
        }
        let mut root: Map<String, Value> = Map::new();
        root.insert("version".to_string(), Value::from(EXPORT_VERSION));
        root.insert("slots".to_string(), Value::Object(slots));
        let text = Value::Object(root).to_string();
        if text.len() > MAX_EXPORT_BYTES {
            return Err(ProfileError::ExportTooLarge);
        }
        Ok(text)
    }

    /// Parse a versioned export strictly into a new registry. The input
    /// is bounded by `MAX_EXPORT_BYTES`; unknown fields, a wrong version,
    /// duplicate ids, an active id that is missing from its slot, a
    /// plaintext-like key reference and invalid profiles are refused.
    pub fn from_json(text: &str) -> Result<ProviderProfiles, ProfileError> {
        if text.len() > MAX_EXPORT_BYTES {
            return Err(ProfileError::ExportTooLarge);
        }
        let value: Value = serde_json::from_str(text).map_err(|_| ProfileError::InvalidJson)?;
        parse_export(value)
    }

    /// Replace this registry with the parsed export. On error the
    /// existing registry is left untouched.
    pub fn import_json(&mut self, text: &str) -> Result<(), ProfileError> {
        let next = ProviderProfiles::from_json(text)?;
        *self = next;
        Ok(())
    }
}

/// Resolve one key reference to a secret without leaking it in errors.
fn resolve_key_ref<F>(
    key_ref: &KeyRef,
    lookup_env: F,
    session: &SessionSecrets,
) -> Result<Secret, ProfileError>
where
    F: Fn(&str) -> Option<String>,
{
    match key_ref {
        KeyRef::Env(name) => {
            let value = lookup_env(name.as_str()).ok_or(ProfileError::EnvValueMissing)?;
            let secret = Secret::new(value);
            if secret.is_empty() {
                return Err(ProfileError::EmptySecret);
            }
            if secret.expose().len() > MAX_SECRET_LEN {
                return Err(ProfileError::SecretTooLong);
            }
            Ok(secret)
        }
        KeyRef::Session(id) => {
            let secret = session.resolve(id.as_str())?;
            if secret.is_empty() {
                return Err(ProfileError::EmptySecret);
            }
            Ok(secret)
        }
    }
}

/// The in-memory store of session secrets. Values live only here, are
/// bounded in count and length, and are never serialized or shown in
/// `Debug` output.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SessionSecrets {
    entries: BTreeMap<String, Secret>,
}

impl SessionSecrets {
    /// An empty store.
    pub fn new() -> SessionSecrets {
        SessionSecrets::default()
    }

    /// Store `secret` under session id `id`, replacing any existing
    /// entry. The id is validated like a `session:` key reference, the
    /// secret must be non-empty and within `MAX_SECRET_LEN`, and the
    /// number of entries is bounded by `MAX_SESSION_SECRETS`.
    pub fn set(&mut self, id: &str, secret: Secret) -> Result<(), ProfileError> {
        validate_session_id(id)?;
        if secret.is_empty() {
            return Err(ProfileError::EmptySecret);
        }
        if secret.expose().len() > MAX_SECRET_LEN {
            return Err(ProfileError::SecretTooLong);
        }
        if !self.entries.contains_key(id) && self.entries.len() >= MAX_SESSION_SECRETS {
            return Err(ProfileError::TooManySessionSecrets);
        }
        self.entries.insert(id.to_string(), secret);
        Ok(())
    }

    /// The secret stored under `id`.
    pub fn resolve(&self, id: &str) -> Result<Secret, ProfileError> {
        match self.entries.get(id) {
            Some(secret) if !secret.is_empty() => Ok(secret.clone()),
            Some(_) => Err(ProfileError::EmptySecret),
            None => Err(ProfileError::SessionSecretMissing),
        }
    }

    /// Whether a secret is stored under `id`.
    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Remove the secret under `id`, if any.
    pub fn remove(&mut self, id: &str) -> bool {
        self.entries.remove(id).is_some()
    }

    /// Drop every stored secret.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The number of stored secrets.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no secret is stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl fmt::Debug for SessionSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionSecrets")
            .field("len", &self.entries.len())
            .field("secrets", &"***")
            .finish()
    }
}

/// Serialize one profile as `{ "id": ..., "config": { ... } }`.
fn profile_to_value(profile: &ProviderProfile) -> Value {
    let config = &profile.config;
    let mut capabilities: Map<String, Value> = Map::new();
    capabilities.insert("text".to_string(), Value::Bool(config.capabilities.text));
    capabilities.insert("tools".to_string(), Value::Bool(config.capabilities.tools));
    capabilities.insert("images".to_string(), Value::Bool(config.capabilities.images));

    let mut config_object: Map<String, Value> = Map::new();
    config_object.insert("name".to_string(), Value::String(config.name.clone()));
    config_object.insert("base_url".to_string(), Value::String(config.base_url.clone()));
    config_object.insert(
        "protocol".to_string(),
        Value::String(config.protocol.name().to_string()),
    );
    config_object.insert("model".to_string(), Value::String(config.model.clone()));
    config_object.insert("key_ref".to_string(), Value::String(config.key_ref.clone()));
    config_object.insert("timeout_secs".to_string(), Value::from(config.timeout_secs));
    config_object.insert(
        "max_concurrency".to_string(),
        Value::from(config.max_concurrency),
    );
    config_object.insert(
        "cost_limit".to_string(),
        match config.cost_limit {
            Some(limit) => Value::from(limit),
            None => Value::Null,
        },
    );
    config_object.insert("capabilities".to_string(), Value::Object(capabilities));

    let mut object: Map<String, Value> = Map::new();
    object.insert("id".to_string(), Value::String(profile.id.clone()));
    object.insert("config".to_string(), Value::Object(config_object));
    Value::Object(object)
}

/// Parse the root export object into a validated registry.
fn parse_export(value: Value) -> Result<ProviderProfiles, ProfileError> {
    let object = value.as_object().ok_or(ProfileError::NotObject)?;
    for key in object.keys() {
        if key.as_str() != "version" && key.as_str() != "slots" {
            return Err(ProfileError::UnknownField);
        }
    }
    let version = object
        .get("version")
        .ok_or(ProfileError::MissingField("version"))?
        .as_u64()
        .ok_or(ProfileError::WrongType("version"))?;
    if version != EXPORT_VERSION {
        return Err(ProfileError::UnsupportedVersion);
    }
    let slots_value = object
        .get("slots")
        .ok_or(ProfileError::MissingField("slots"))?;
    let slots_object = slots_value
        .as_object()
        .ok_or(ProfileError::WrongType("slots"))?;
    for key in slots_object.keys() {
        if slot_from_name(key.as_str()).is_none() {
            return Err(ProfileError::InvalidSlot);
        }
    }

    let mut registry = ProviderProfiles::new();
    for slot in Capability::ALL {
        let name = slot_name(slot);
        let slot_value = slots_object
            .get(name)
            .ok_or(ProfileError::MissingField(name))?;
        let slot_object = slot_value
            .as_object()
            .ok_or(ProfileError::WrongType("slot"))?;
        for key in slot_object.keys() {
            if key.as_str() != "active" && key.as_str() != "profiles" {
                return Err(ProfileError::UnknownField);
            }
        }
        let active_value = slot_object
            .get("active")
            .ok_or(ProfileError::MissingField("active"))?;
        let active = if active_value.is_null() {
            None
        } else {
            let id = active_value
                .as_str()
                .ok_or(ProfileError::WrongType("active"))?;
            Some(id.to_string())
        };
        let profiles_value = slot_object
            .get("profiles")
            .ok_or(ProfileError::MissingField("profiles"))?;
        let profiles_array = profiles_value
            .as_array()
            .ok_or(ProfileError::WrongType("profiles"))?;
        if profiles_array.len() > MAX_PROFILES_PER_SLOT {
            return Err(ProfileError::TooManyProfilesInSlot);
        }
        for profile_value in profiles_array {
            let profile = parse_profile_value(profile_value)?;
            registry.register(slot, profile)?;
        }
        if let Some(id) = active {
            if registry.profile(slot, &id).is_none() {
                return Err(ProfileError::ActiveProfileMissing);
            }
            registry.activate(slot, &id)?;
        }
    }
    Ok(registry)
}

/// Parse one profile object `{ "id": ..., "config": { ... } }`.
fn parse_profile_value(value: &Value) -> Result<ProviderProfile, ProfileError> {
    let object = value.as_object().ok_or(ProfileError::NotObject)?;
    for key in object.keys() {
        if key.as_str() != "id" && key.as_str() != "config" {
            return Err(ProfileError::UnknownField);
        }
    }
    let id = string_field(object, "id")?;
    let config_value = object
        .get("config")
        .ok_or(ProfileError::MissingField("config"))?;
    let config = parse_config_value(config_value)?;
    ProviderProfile::new(id, config)
}

/// Parse one configuration object with exact known fields.
fn parse_config_value(value: &Value) -> Result<ProviderConfig, ProfileError> {
    const FIELDS: [&str; 9] = [
        "name",
        "base_url",
        "protocol",
        "model",
        "key_ref",
        "timeout_secs",
        "max_concurrency",
        "cost_limit",
        "capabilities",
    ];
    let object = value.as_object().ok_or(ProfileError::NotObject)?;
    for key in object.keys() {
        if !FIELDS.contains(&key.as_str()) {
            return Err(ProfileError::UnknownField);
        }
    }
    let name = string_field(object, "name")?.to_string();
    let base_url = string_field(object, "base_url")?.to_string();
    let protocol_text = string_field(object, "protocol")?;
    let protocol = ProviderProtocol::parse(protocol_text).ok_or(ProfileError::InvalidProtocol)?;
    let model = string_field(object, "model")?.to_string();
    let key_ref = string_field(object, "key_ref")?.to_string();
    let timeout_secs = u64_field(object, "timeout_secs")?;
    let max_concurrency_raw = u64_field(object, "max_concurrency")?;
    let max_concurrency = u32::try_from(max_concurrency_raw)
        .map_err(|_| ProfileError::InvalidConfig(ConfigError::TooMuchConcurrency))?;
    let cost_value = object
        .get("cost_limit")
        .ok_or(ProfileError::MissingField("cost_limit"))?;
    let cost_limit = if cost_value.is_null() {
        None
    } else {
        Some(
            cost_value
                .as_f64()
                .ok_or(ProfileError::WrongType("cost_limit"))?,
        )
    };
    let capabilities_value = object
        .get("capabilities")
        .ok_or(ProfileError::MissingField("capabilities"))?;
    let capabilities = parse_capabilities_value(capabilities_value)?;
    Ok(ProviderConfig {
        name,
        base_url,
        protocol,
        model,
        key_ref,
        timeout_secs,
        max_concurrency,
        cost_limit,
        capabilities,
    })
}

/// Parse the capabilities object with its three known boolean fields.
fn parse_capabilities_value(value: &Value) -> Result<Capabilities, ProfileError> {
    let object = value.as_object().ok_or(ProfileError::NotObject)?;
    for key in object.keys() {
        if key.as_str() != "text" && key.as_str() != "tools" && key.as_str() != "images" {
            return Err(ProfileError::UnknownField);
        }
    }
    Ok(Capabilities {
        text: bool_field(object, "text")?,
        tools: bool_field(object, "tools")?,
        images: bool_field(object, "images")?,
    })
}

fn string_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a str, ProfileError> {
    object
        .get(field)
        .ok_or(ProfileError::MissingField(field))?
        .as_str()
        .ok_or(ProfileError::WrongType(field))
}

fn bool_field(object: &Map<String, Value>, field: &'static str) -> Result<bool, ProfileError> {
    object
        .get(field)
        .ok_or(ProfileError::MissingField(field))?
        .as_bool()
        .ok_or(ProfileError::WrongType(field))
}

fn u64_field(object: &Map<String, Value>, field: &'static str) -> Result<u64, ProfileError> {
    object
        .get(field)
        .ok_or(ProfileError::MissingField(field))?
        .as_u64()
        .ok_or(ProfileError::WrongType(field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn valid_config(key_ref: &str) -> ProviderConfig {
        ProviderConfig {
            name: "Primary".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            protocol: ProviderProtocol::ChatCompletions,
            model: "model-a".to_string(),
            key_ref: key_ref.to_string(),
            timeout_secs: 30,
            max_concurrency: 4,
            cost_limit: Some(1.5),
            capabilities: Capabilities {
                text: true,
                tools: true,
                images: false,
            },
        }
    }

    fn profile_with(id: &str, model: &str, key_ref: &str) -> ProviderProfile {
        let mut config = valid_config(key_ref);
        config.model = model.to_string();
        ProviderProfile::new(id, config).expect("valid test profile")
    }

    fn profile(id: &str, key_ref: &str) -> ProviderProfile {
        profile_with(id, "model-a", key_ref)
    }

    fn export_value(registry: &ProviderProfiles) -> Value {
        let text = registry.to_json().expect("export");
        serde_json::from_str(&text).expect("valid export JSON")
    }

    fn first_slot_mut(value: &mut Value) -> &mut Map<String, Value> {
        value
            .get_mut("slots")
            .and_then(Value::as_object_mut)
            .and_then(|slots| slots.get_mut("text"))
            .and_then(Value::as_object_mut)
            .expect("text slot in export")
    }

    fn first_config_mut(value: &mut Value) -> &mut Map<String, Value> {
        first_slot_mut(value)
            .get_mut("profiles")
            .and_then(Value::as_array_mut)
            .and_then(|profiles| profiles.first_mut())
            .and_then(|profile| profile.get_mut("config"))
            .and_then(Value::as_object_mut)
            .expect("first config in export")
    }

    fn no_env(_name: &str) -> Option<String> {
        None
    }

    fn fake_env(name: &str) -> Option<String> {
        match name {
            "FAKE_API_KEY" => Some("fake-env-secret-DEF456".to_string()),
            "EMPTY_KEY" => Some("   ".to_string()),
            _ => None,
        }
    }

    #[test]
    fn key_ref_accepts_env_and_session_references() {
        assert_eq!(
            KeyRef::parse("env:OPENAI_API_KEY"),
            Ok(KeyRef::Env("OPENAI_API_KEY".to_string()))
        );
        assert_eq!(
            KeyRef::parse("env:A1_B2"),
            Ok(KeyRef::Env("A1_B2".to_string()))
        );
        assert_eq!(
            KeyRef::parse("session:work-laptop_01"),
            Ok(KeyRef::Session("work-laptop_01".to_string()))
        );
        assert_eq!(
            KeyRef::parse("env:OPENAI_API_KEY").map(|r| r.to_string()),
            Ok("env:OPENAI_API_KEY".to_string())
        );
        assert_eq!(
            KeyRef::parse("session:work-laptop_01").map(|r| r.to_string()),
            Ok("session:work-laptop_01".to_string())
        );
        let max_env = format!("env:{}", "A_".repeat(MAX_ENV_NAME_LEN / 2));
        assert!(matches!(KeyRef::parse(&max_env), Ok(KeyRef::Env(_))));
        let max_session = format!("session:{}", "a_".repeat(MAX_SESSION_ID_LEN / 2));
        assert!(matches!(KeyRef::parse(&max_session), Ok(KeyRef::Session(_))));
        let slots = [
            (Capability::Text, "text"),
            (Capability::Vision, "vision"),
            (Capability::Image, "image"),
            (Capability::Upscale, "upscale"),
        ];
        for (slot, name) in slots {
            assert_eq!(slot_name(slot), name);
            assert_eq!(slot_from_name(name), Some(slot));
        }
        assert_eq!(slot_from_name("Text"), None);
        assert_eq!(slot_from_name("audio"), None);
    }

    #[test]
    fn key_ref_rejects_empty_control_path_and_bad_parts() {
        assert_eq!(KeyRef::parse(""), Err(ProfileError::EmptyKeyRef));
        assert_eq!(KeyRef::parse("   "), Err(ProfileError::EmptyKeyRef));
        assert_eq!(
            KeyRef::parse("env:ABC\nDEF"),
            Err(ProfileError::InvalidKeyRef)
        );
        assert_eq!(
            KeyRef::parse("session:../secrets"),
            Err(ProfileError::InvalidKeyRef)
        );
        assert_eq!(
            KeyRef::parse("session:a\\b"),
            Err(ProfileError::InvalidKeyRef)
        );
        assert_eq!(
            KeyRef::parse("OPENAI_API_KEY"),
            Err(ProfileError::InvalidKeyRef)
        );
        assert_eq!(
            KeyRef::parse("env:"),
            Err(ProfileError::InvalidEnvName)
        );
        assert_eq!(
            KeyRef::parse("env:openai_key"),
            Err(ProfileError::InvalidEnvName)
        );
        assert_eq!(
            KeyRef::parse("env:OPENAI-KEY"),
            Err(ProfileError::InvalidEnvName)
        );
        assert_eq!(
            KeyRef::parse("session:"),
            Err(ProfileError::InvalidSessionId)
        );
        assert_eq!(
            KeyRef::parse("session:Main"),
            Err(ProfileError::InvalidSessionId)
        );
        let long_env = format!("env:{}", "A_".repeat(40));
        assert_eq!(KeyRef::parse(&long_env), Err(ProfileError::KeyRefTooLong));
        let missing_env = format!("env:{}", "A_".repeat(33));
        assert_eq!(
            KeyRef::parse(&missing_env),
            Err(ProfileError::InvalidEnvName)
        );
        let long_session = format!("session:{}", "a_".repeat(37));
        assert_eq!(
            KeyRef::parse(&long_session),
            Err(ProfileError::KeyRefTooLong)
        );
    }

    #[test]
    fn key_ref_rejects_plaintext_patterns_without_echoing_them() {
        let fake_key = "sk-fake-secret-999";
        let cases = [
            fake_key.to_string(),
            "Bearer fake-token".to_string(),
            "AKIAIOSFODNN7EXAMPLE".to_string(),
            "a".repeat(40),
            "env:sk-fake".to_string(),
            "session:abcdefghijklmnopqrstuvwx".to_string(),
        ];
        for case in &cases {
            let error = KeyRef::parse(case).expect_err("plaintext must be refused");
            assert_eq!(error, ProfileError::PlaintextKeyRef, "case: {}", case);
            assert!(!format!("{}", error).contains("fake"));
            assert!(!format!("{:?}", error).contains("fake"));
            assert!(!format!("{}", error).contains("AKIA"));
            assert!(!format!("{:?}", error).contains("AKIA"));
        }
    }

    #[test]
    fn profile_id_is_strict() {
        assert!(ProviderProfile::new("text-main_01", valid_config("env:FAKE_KEY")).is_ok());
        let max_id = "a".repeat(MAX_PROFILE_ID_LEN);
        assert!(ProviderProfile::new(max_id, valid_config("env:FAKE_KEY")).is_ok());
        assert_eq!(
            ProviderProfile::new("", valid_config("env:FAKE_KEY")).unwrap_err(),
            ProfileError::EmptyProfileId
        );
        assert_eq!(
            ProviderProfile::new("Text", valid_config("env:FAKE_KEY")).unwrap_err(),
            ProfileError::InvalidProfileId
        );
        assert_eq!(
            ProviderProfile::new("a b", valid_config("env:FAKE_KEY")).unwrap_err(),
            ProfileError::InvalidProfileId
        );
        assert_eq!(
            ProviderProfile::new("a/b", valid_config("env:FAKE_KEY")).unwrap_err(),
            ProfileError::InvalidProfileId
        );
        let too_long = "a".repeat(MAX_PROFILE_ID_LEN + 1);
        assert_eq!(
            ProviderProfile::new(too_long, valid_config("env:FAKE_KEY")).unwrap_err(),
            ProfileError::ProfileIdTooLong
        );
    }

    #[test]
    fn profile_validation_reuses_provider_config_checks() {
        let mut config = valid_config("env:FAKE_KEY");
        config.base_url = "http://example.com/v1".to_string();
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::NotHttps)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.base_url = "https://user:pass@example.com/v1".to_string();
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::UserInfoNotAllowed)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.base_url = "ftp://example.com".to_string();
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::BadBaseUrl)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.timeout_secs = 0;
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::ZeroTimeout)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.timeout_secs = 601;
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::TimeoutTooLong)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.max_concurrency = 0;
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::ZeroConcurrency)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.max_concurrency = 17;
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::TooMuchConcurrency)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.cost_limit = Some(-1.0);
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::BadCostLimit)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.name = "  ".to_string();
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::EmptyName)
        );

        let mut config = valid_config("env:FAKE_KEY");
        config.model = "".to_string();
        assert_eq!(
            ProviderProfile::new("p", config).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::EmptyModel)
        );

        assert_eq!(
            ProviderProfile::new("p", valid_config("sk-fake-plaintext")).unwrap_err(),
            ProfileError::PlaintextKeyRef
        );
        assert_eq!(
            ProviderProfile::new("p", valid_config("env:openai")).unwrap_err(),
            ProfileError::InvalidEnvName
        );
    }

    #[test]
    fn register_all_slots_and_hot_switch_independently() {
        let mut registry = ProviderProfiles::new();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert_eq!(registry.active_id(Capability::Text), None);

        registry
            .register(Capability::Text, profile_with("text-a", "text-small", "env:FAKE_TEXT_KEY"))
            .expect("register text-a");
        registry
            .register(Capability::Text, profile_with("text-b", "text-large", "env:FAKE_TEXT_KEY"))
            .expect("register text-b");
        registry
            .register(Capability::Vision, profile("vision-a", "env:FAKE_VISION_KEY"))
            .expect("register vision-a");
        registry
            .register(Capability::Image, profile("image-a", "env:FAKE_IMAGE_KEY"))
            .expect("register image-a");
        registry
            .register(Capability::Upscale, profile("upscale-a", "env:FAKE_UPSCALE_KEY"))
            .expect("register upscale-a");

        assert_eq!(registry.len(), 5);
        assert_eq!(registry.slot_len(Capability::Text), 2);
        assert_eq!(registry.profiles(Capability::Text).len(), 2);
        assert_eq!(registry.profiles(Capability::Vision).len(), 1);
        assert_eq!(registry.active_id(Capability::Text), None);
        assert_eq!(registry.active_id(Capability::Vision), None);
        assert_eq!(registry.active_config(Capability::Text), None);

        assert_eq!(
            registry.activate(Capability::Text, "text-a"),
            Ok(None)
        );
        assert_eq!(registry.active_id(Capability::Text), Some("text-a"));
        assert_eq!(
            registry
                .active_config(Capability::Text)
                .map(|config| config.model.as_str()),
            Some("text-small")
        );

        assert_eq!(
            registry.activate(Capability::Text, "text-b"),
            Ok(Some("text-a".to_string()))
        );
        assert_eq!(registry.active_id(Capability::Text), Some("text-b"));
        assert_eq!(
            registry.active(Capability::Text).map(|p| p.id.as_str()),
            Some("text-b")
        );
        assert_eq!(
            registry
                .active_config(Capability::Text)
                .map(|config| config.model.as_str()),
            Some("text-large")
        );

        assert_eq!(
            registry.activate(Capability::Vision, "vision-a"),
            Ok(None)
        );
        assert_eq!(registry.active_id(Capability::Text), Some("text-b"));
        assert_eq!(registry.active_id(Capability::Vision), Some("vision-a"));
        assert_eq!(registry.active_id(Capability::Image), None);
        assert_eq!(registry.active_id(Capability::Upscale), None);

        assert_eq!(
            registry.activate(Capability::Text, "text-b"),
            Ok(Some("text-b".to_string()))
        );
        assert_eq!(
            registry.activate(Capability::Vision, "ghost"),
            Err(ProfileError::ProfileNotFound)
        );
        assert_eq!(registry.active_id(Capability::Vision), Some("vision-a"));
        assert_eq!(
            registry.activate(Capability::Text, "Bad Id"),
            Err(ProfileError::InvalidProfileId)
        );

        assert_eq!(
            registry.register(Capability::Text, profile("text-b", "env:FAKE_TEXT_KEY")),
            Err(ProfileError::DuplicateProfile)
        );

        let direct_invalid = ProviderProfile {
            id: "bad id".to_string(),
            config: valid_config("env:FAKE_KEY"),
        };
        assert_eq!(
            registry.register(Capability::Text, direct_invalid),
            Err(ProfileError::InvalidProfileId)
        );
        let direct_plaintext = ProviderProfile {
            id: "plain".to_string(),
            config: valid_config("sk-fake-plaintext"),
        };
        assert_eq!(
            registry.register(Capability::Text, direct_plaintext),
            Err(ProfileError::PlaintextKeyRef)
        );
    }

    #[test]
    fn register_enforces_slot_and_total_limits() {
        let mut registry = ProviderProfiles::new();
        for index in 0..MAX_PROFILES_PER_SLOT {
            let id = format!("p{:02}", index);
            registry
                .register(Capability::Text, profile(&id, "env:FAKE_KEY"))
                .expect("register text profile");
        }
        assert_eq!(registry.slot_len(Capability::Text), MAX_PROFILES_PER_SLOT);
        assert_eq!(
            registry.register(Capability::Text, profile("p00", "env:FAKE_KEY")),
            Err(ProfileError::DuplicateProfile)
        );
        assert_eq!(
            registry.register(Capability::Text, profile("p99", "env:FAKE_KEY")),
            Err(ProfileError::TooManyProfilesInSlot)
        );
        for slot in [Capability::Vision, Capability::Image, Capability::Upscale] {
            for index in 0..MAX_PROFILES_PER_SLOT {
                let id = format!("p{:02}", index);
                registry
                    .register(slot, profile(&id, "env:FAKE_KEY"))
                    .expect("register profile");
            }
        }
        assert_eq!(registry.len(), MAX_PROFILES_TOTAL);
        assert_eq!(registry.len(), 64);
        assert!(!registry.is_empty());
    }

    #[test]
    fn export_round_trip_preserves_profiles_and_active_ids() {
        let mut env_config = valid_config("env:PRIMARY_KEY");
        env_config.name = "Primary".to_string();
        env_config.base_url = "https://api.example.com/v1/".to_string();
        env_config.protocol = ProviderProtocol::Responses;
        env_config.model = "gpt-fake-large".to_string();
        env_config.timeout_secs = 45;
        env_config.max_concurrency = 3;
        env_config.cost_limit = Some(12.5);
        env_config.capabilities = Capabilities {
            text: true,
            tools: true,
            images: false,
        };
        let primary = ProviderProfile::new("primary", env_config).expect("primary profile");

        let mut session_config = valid_config("session:main");
        session_config.name = "Secondary".to_string();
        session_config.base_url = "https://vision.example.com/proxy".to_string();
        session_config.protocol = ProviderProtocol::ChatCompletions;
        session_config.model = "vision-fake".to_string();
        session_config.timeout_secs = 60;
        session_config.max_concurrency = 2;
        session_config.cost_limit = None;
        session_config.capabilities = Capabilities {
            text: false,
            tools: false,
            images: true,
        };
        let secondary = ProviderProfile::new("vision-main", session_config)
            .expect("vision profile");

        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, primary)
            .expect("register primary");
        registry
            .register(Capability::Vision, secondary)
            .expect("register vision");
        registry
            .activate(Capability::Text, "primary")
            .expect("activate text");
        registry
            .activate(Capability::Vision, "vision-main")
            .expect("activate vision");

        let text = registry.to_json().expect("export");
        assert!(text.contains("\"version\":1"));
        assert!(text.contains("\"key_ref\":\"env:PRIMARY_KEY\""));
        assert!(text.contains("\"key_ref\":\"session:main\""));
        assert!(text.contains("\"model\":\"gpt-fake-large\""));
        assert!(text.contains("\"protocol\":\"responses\""));
        assert!(text.contains("\"cost_limit\":null"));
        assert!(text.contains("\"active\":\"primary\""));
        assert!(text.contains("\"active\":\"vision-main\""));
        assert!(text.len() <= MAX_EXPORT_BYTES);

        let parsed = ProviderProfiles::from_json(&text).expect("parse export");
        assert_eq!(parsed, registry);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.active_id(Capability::Text), Some("primary"));
        assert_eq!(parsed.active_id(Capability::Vision), Some("vision-main"));
        assert_eq!(parsed.active_id(Capability::Image), None);
        assert_eq!(parsed.active_id(Capability::Upscale), None);
        assert_eq!(parsed.profiles(Capability::Image).len(), 0);
        let text_profile = parsed
            .profile(Capability::Text, "primary")
            .expect("primary");
        assert_eq!(text_profile.config.base_url, "https://api.example.com/v1/");
        assert_eq!(text_profile.config.model, "gpt-fake-large");
        assert_eq!(text_profile.config.protocol, ProviderProtocol::Responses);
        assert_eq!(text_profile.config.key_ref, "env:PRIMARY_KEY");
        assert_eq!(text_profile.config.timeout_secs, 45);
        assert_eq!(text_profile.config.max_concurrency, 3);
        assert_eq!(text_profile.config.cost_limit, Some(12.5));
        assert!(text_profile.config.capabilities.tools);
        assert!(!text_profile.config.capabilities.images);
        let vision_profile = parsed
            .profile(Capability::Vision, "vision-main")
            .expect("vision");
        assert_eq!(vision_profile.config.base_url, "https://vision.example.com/proxy");
        assert_eq!(vision_profile.config.model, "vision-fake");
        assert_eq!(
            vision_profile.config.protocol,
            ProviderProtocol::ChatCompletions
        );
        assert_eq!(vision_profile.config.key_ref, "session:main");
        assert_eq!(vision_profile.config.cost_limit, None);
        assert!(vision_profile.config.capabilities.images);

        let empty = ProviderProfiles::new();
        let empty_text = empty.to_json().expect("export empty");
        let empty_parsed = ProviderProfiles::from_json(&empty_text).expect("parse empty");
        assert_eq!(empty_parsed, empty);
        assert!(empty_parsed.is_empty());
    }

    #[test]
    fn strict_parse_rejects_unknown_fields_and_plaintext_keys() {
        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, profile("text-a", "env:FAKE_KEY"))
            .expect("register");
        registry
            .activate(Capability::Text, "text-a")
            .expect("activate");

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("api_key".to_string(), Value::String("sk-fake".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("secret".to_string(), Value::String("fake".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert("api_key".to_string(), Value::String("sk-fake".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert("key".to_string(), Value::String("sk-fake".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value).insert(
            "key_ref".to_string(),
            Value::String("sk-fake-plaintext".to_string()),
        );
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::PlaintextKeyRef
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert(
                "key_ref".to_string(),
                Value::String("Bearer fake-token".to_string()),
            );
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::PlaintextKeyRef
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .get_mut("capabilities")
            .and_then(Value::as_object_mut)
            .expect("capabilities")
            .insert("audio".to_string(), Value::Bool(true));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );

        let mut value = export_value(&registry);
        value
            .get_mut("slots")
            .and_then(Value::as_object_mut)
            .expect("slots")
            .insert("audio".to_string(), Value::Object(Map::new()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::InvalidSlot
        );

        let mut value = export_value(&registry);
        value
            .get_mut("slots")
            .and_then(Value::as_object_mut)
            .expect("slots")
            .remove("vision");
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::MissingField("vision")
        );

        let mut value = export_value(&registry);
        first_slot_mut(&mut value)
            .insert("unknown".to_string(), Value::Bool(true));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );
    }

    #[test]
    fn strict_parse_rejects_version_and_field_violations() {
        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, profile("text-a", "env:FAKE_KEY"))
            .expect("register");
        registry
            .activate(Capability::Text, "text-a")
            .expect("activate");

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("version".to_string(), Value::from(2u64));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::UnsupportedVersion
        );

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("version".to_string(), Value::String("1".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::WrongType("version")
        );

        let mut value = export_value(&registry);
        value.as_object_mut().expect("root").remove("version");
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::MissingField("version")
        );

        let mut value = export_value(&registry);
        value.as_object_mut().expect("root").remove("slots");
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::MissingField("slots")
        );

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("slots".to_string(), Value::Bool(true));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::WrongType("slots")
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert("timeout_secs".to_string(), Value::String("30".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::WrongType("timeout_secs")
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value).remove("model");
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::MissingField("model")
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value).insert(
            "protocol".to_string(),
            Value::String("grpc".to_string()),
        );
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::InvalidProtocol
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value).insert(
            "cost_limit".to_string(),
            Value::String("1.5".to_string()),
        );
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::WrongType("cost_limit")
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert("cost_limit".to_string(), Value::from(-1.0f64));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::BadCostLimit)
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value).insert(
            "max_concurrency".to_string(),
            Value::from(u64::from(u32::MAX) + 1),
        );
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::InvalidConfig(ConfigError::TooMuchConcurrency)
        );

        let mut value = export_value(&registry);
        first_config_mut(&mut value)
            .insert("capabilities".to_string(), Value::Null);
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::NotObject
        );

        assert_eq!(
            ProviderProfiles::from_json("[]").unwrap_err(),
            ProfileError::NotObject
        );
        assert_eq!(
            ProviderProfiles::from_json("42").unwrap_err(),
            ProfileError::NotObject
        );
        assert_eq!(
            ProviderProfiles::from_json("{").unwrap_err(),
            ProfileError::InvalidJson
        );
    }

    #[test]
    fn strict_parse_rejects_duplicate_ids_and_bad_active_ids() {
        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, profile("text-a", "env:FAKE_KEY"))
            .expect("register");
        registry
            .activate(Capability::Text, "text-a")
            .expect("activate");

        let mut value = export_value(&registry);
        let slot = first_slot_mut(&mut value);
        let profiles = slot
            .get_mut("profiles")
            .and_then(Value::as_array_mut)
            .expect("profiles");
        let copy = profiles.first().cloned().expect("profile");
        profiles.push(copy);
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::DuplicateProfile
        );

        let mut value = export_value(&registry);
        first_slot_mut(&mut value).insert("active".to_string(), Value::String("ghost".to_string()));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::ActiveProfileMissing
        );

        let mut value = export_value(&registry);
        first_slot_mut(&mut value).insert("active".to_string(), Value::from(7u64));
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::WrongType("active")
        );

        let mut value = export_value(&registry);
        first_slot_mut(&mut value).remove("active");
        assert_eq!(
            ProviderProfiles::from_json(&value.to_string()).unwrap_err(),
            ProfileError::MissingField("active")
        );

        let mut value = export_value(&registry);
        first_slot_mut(&mut value).insert("active".to_string(), Value::Null);
        let parsed = ProviderProfiles::from_json(&value.to_string()).expect("parse");
        assert_eq!(parsed.active_id(Capability::Text), None);
        assert_eq!(parsed.profiles(Capability::Text).len(), 1);
    }

    #[test]
    fn strict_parse_rejects_oversized_and_malformed_documents() {
        let oversized = format!("{{\"pad\":\"{}\"}}", "a".repeat(MAX_EXPORT_BYTES));
        assert!(oversized.len() > MAX_EXPORT_BYTES);
        assert_eq!(
            ProviderProfiles::from_json(&oversized).unwrap_err(),
            ProfileError::ExportTooLarge
        );
        let spaces = " ".repeat(MAX_EXPORT_BYTES + 1);
        assert_eq!(
            ProviderProfiles::from_json(&spaces).unwrap_err(),
            ProfileError::ExportTooLarge
        );
        assert_eq!(
            ProviderProfiles::from_json("").unwrap_err(),
            ProfileError::InvalidJson
        );
        assert_eq!(
            ProviderProfiles::from_json("not json").unwrap_err(),
            ProfileError::InvalidJson
        );

        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(ProviderProfiles::from_json(&deep).is_err());

        let wrong_types = [
            "{\"version\":1,\"slots\":[]}",
            "{\"version\":1,\"slots\":{\"text\":[],\"vision\":{},\"image\":{},\"upscale\":{}}}",
            "{\"version\":1,\"slots\":{\"text\":{\"active\":null,\"profiles\":{}},\"vision\":{},\"image\":{},\"upscale\":{}}}",
        ];
        for text in wrong_types {
            assert!(ProviderProfiles::from_json(text).is_err(), "text: {}", text);
        }
    }

    #[test]
    fn failed_import_preserves_the_existing_registry() {
        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, profile("keep-a", "env:FAKE_KEY"))
            .expect("register");
        registry
            .activate(Capability::Text, "keep-a")
            .expect("activate");
        let before = registry.clone();

        let mut value = export_value(&registry);
        value
            .as_object_mut()
            .expect("root")
            .insert("api_key".to_string(), Value::String("sk-fake".to_string()));
        assert_eq!(
            registry.import_json(&value.to_string()).unwrap_err(),
            ProfileError::UnknownField
        );
        assert_eq!(registry, before);
        assert_eq!(registry.active_id(Capability::Text), Some("keep-a"));
        assert_eq!(registry.profiles(Capability::Text).len(), 1);

        assert_eq!(
            registry.import_json("{").unwrap_err(),
            ProfileError::InvalidJson
        );
        assert_eq!(registry, before);

        let oversized = " ".repeat(MAX_EXPORT_BYTES + 1);
        assert_eq!(
            registry.import_json(&oversized).unwrap_err(),
            ProfileError::ExportTooLarge
        );
        assert_eq!(registry, before);

        let mut next = ProviderProfiles::new();
        next.register(Capability::Image, profile("image-new", "env:FAKE_KEY"))
            .expect("register");
        next.activate(Capability::Image, "image-new")
            .expect("activate");
        let text = next.to_json().expect("export");
        registry.import_json(&text).expect("import");
        assert_eq!(registry, next);
    }

    #[test]
    fn session_secret_store_is_bounded_and_resolves() {
        let mut store = SessionSecrets::new();
        assert!(store.is_empty());
        store
            .set("laptop", Secret::new("fake-session-secret"))
            .expect("set");
        assert!(store.contains("laptop"));
        assert_eq!(store.len(), 1);
        assert_eq!(
            store.resolve("laptop").expect("resolve").expose(),
            "fake-session-secret"
        );
        assert_eq!(
            store.resolve("missing").unwrap_err(),
            ProfileError::SessionSecretMissing
        );
        assert_eq!(
            store.set("Bad", Secret::new("value")).unwrap_err(),
            ProfileError::InvalidSessionId
        );
        assert_eq!(
            store.set("sk-fake", Secret::new("value")).unwrap_err(),
            ProfileError::PlaintextKeyRef
        );
        assert_eq!(
            store.set("empty", Secret::new("   ")).unwrap_err(),
            ProfileError::EmptySecret
        );
        assert_eq!(
            store
                .set("long", Secret::new("x".repeat(MAX_SECRET_LEN + 1)))
                .unwrap_err(),
            ProfileError::SecretTooLong
        );
        assert_eq!(store.len(), 1);

        for index in 1..MAX_SESSION_SECRETS {
            let id = format!("slot-{:02}", index);
            store
                .set(&id, Secret::new("fake-value"))
                .expect("set until bound");
        }
        assert_eq!(store.len(), MAX_SESSION_SECRETS);
        assert_eq!(
            store.set("overflow", Secret::new("value")).unwrap_err(),
            ProfileError::TooManySessionSecrets
        );
        store
            .set("laptop", Secret::new("replacement"))
            .expect("replacing at the limit is allowed");
        assert_eq!(
            store.resolve("laptop").expect("resolve").expose(),
            "replacement"
        );
        assert!(store.remove("laptop"));
        assert!(!store.remove("laptop"));
        assert!(store.set("overflow", Secret::new("value")).is_ok());
        store.clear();
        assert!(store.is_empty());
    }

    #[test]
    fn secret_resolution_uses_caller_env_and_session_store() {
        let mut store = SessionSecrets::new();
        store
            .set("main", Secret::new("fake-session-secret-DEF456"))
            .expect("set");

        let mut registry = ProviderProfiles::new();
        registry
            .register(Capability::Text, profile("env-profile", "env:FAKE_API_KEY"))
            .expect("register env");
        registry
            .register(Capability::Text, profile("empty-profile", "env:EMPTY_KEY"))
            .expect("register empty");
        registry
            .register(Capability::Text, profile("missing-env-profile", "env:UNSET_KEY"))
            .expect("register missing env");
        registry
            .register(Capability::Text, profile("session-profile", "session:main"))
            .expect("register session");
        registry
            .register(Capability::Text, profile("missing-session", "session:absent"))
            .expect("register absent session");

        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "env-profile", fake_env, &store)
                .expect("resolve env")
                .expose(),
            "fake-env-secret-DEF456"
        );
        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "session-profile", fake_env, &store)
                .expect("resolve session")
                .expose(),
            "fake-session-secret-DEF456"
        );
        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "empty-profile", fake_env, &store)
                .unwrap_err(),
            ProfileError::EmptySecret
        );
        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "missing-env-profile", fake_env, &store)
                .unwrap_err(),
            ProfileError::EnvValueMissing
        );
        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "missing-session", fake_env, &store)
                .unwrap_err(),
            ProfileError::SessionSecretMissing
        );
        assert_eq!(
            registry
                .resolve_secret(Capability::Text, "ghost", fake_env, &store)
                .unwrap_err(),
            ProfileError::ProfileNotFound
        );
        assert_eq!(
            registry
                .resolve_active_secret(Capability::Text, fake_env, &store)
                .unwrap_err(),
            ProfileError::ProfileNotFound
        );

        registry
            .activate(Capability::Text, "session-profile")
            .expect("activate");
        assert_eq!(
            registry
                .resolve_active_secret(Capability::Text, fake_env, &store)
                .expect("resolve active")
                .expose(),
            "fake-session-secret-DEF456"
        );
        assert_eq!(
            registry
                .resolve_active_secret(Capability::Vision, fake_env, &store)
                .unwrap_err(),
            ProfileError::ProfileNotFound
        );

        let missing = registry
            .resolve_secret(Capability::Text, "missing-env-profile", fake_env, &store)
            .unwrap_err();
        assert!(!format!("{}", missing).contains("fake-"));
        assert!(!format!("{:?}", missing).contains("fake-"));
        let missing_session = registry
            .resolve_secret(Capability::Text, "missing-session", fake_env, &store)
            .unwrap_err();
        assert!(!format!("{}", missing_session).contains("DEF456"));
        assert!(!format!("{:?}", missing_session).contains("DEF456"));
    }

    #[test]
    fn export_and_redaction_never_contain_plaintext_secrets() {
        let fake_session = "fake-session-secret-ABC123";
        let fake_env_value = "fake-env-secret-DEF456";
        let mut store = SessionSecrets::new();
        store
            .set("main", Secret::new(fake_session))
            .expect("set session secret");
        let mut registry = ProviderProfiles::new();
        let session_profile = profile_with("text-session", "model-session", "session:main");
        let env_profile = profile_with("text-env", "model-env", "env:FAKE_API_KEY");
        registry
            .register(Capability::Text, session_profile.clone())
            .expect("register session profile");
        registry
            .register(Capability::Text, env_profile.clone())
            .expect("register env profile");
        registry
            .activate(Capability::Text, "text-session")
            .expect("activate");

        let resolved_session = registry
            .resolve_active_secret(Capability::Text, no_env, &store)
            .expect("resolve session secret");
        let resolved_env = registry
            .resolve_secret(Capability::Text, "text-env", fake_env, &store)
            .expect("resolve env secret");
        assert_eq!(resolved_session.expose(), fake_session);
        assert_eq!(resolved_env.expose(), fake_env_value);

        let exported = registry.to_json().expect("export");
        assert!(exported.contains("\"key_ref\":\"session:main\""));
        assert!(exported.contains("\"key_ref\":\"env:FAKE_API_KEY\""));

        let summary = session_profile.redacted_summary(Capability::Text);
        let active_summary = registry
            .redacted_active(Capability::Text)
            .expect("active summary");
        assert!(summary.contains("slot=text"));
        assert!(summary.contains("id=text-session"));
        assert!(summary.contains("url=https://api.example.com/v1"));
        assert!(summary.contains("model=model-session"));
        assert!(summary.contains("protocol=chat_completions"));
        assert!(summary.contains("key_ref=session:main"));
        assert!(summary.contains("***"));
        assert_eq!(active_summary, summary);

        let visible = vec![
            exported,
            format!("{:?}", registry),
            format!("{:?}", session_profile),
            format!("{:?}", session_profile.config),
            format!("{:?}", env_profile),
            format!("{:?}", store),
            format!("{:?}", resolved_session),
            format!("{:?}", resolved_env),
            format!("{}", resolved_session),
            format!("{}", resolved_env),
            summary.clone(),
            active_summary,
            format!("{:?}", ProfileError::EnvValueMissing),
            format!("{}", ProfileError::SessionSecretMissing),
            format!("{}", ProfileError::PlaintextKeyRef),
        ];
        for text in &visible {
            assert!(
                !text.contains(fake_session),
                "session secret leaked in: {}",
                text
            );
            assert!(!text.contains(fake_env_value), "env secret leaked in: {}", text);
        }
        assert_eq!(format!("{:?}", resolved_session), "Secret(***)");
        assert_eq!(format!("{}", resolved_session), "***");
        assert_eq!(format!("{:?}", resolved_env), "Secret(***)");
        assert_eq!(format!("{}", resolved_env), "***");

        let raw = ProviderProfile {
            id: "raw".to_string(),
            config: valid_config("sk-fake-plaintext-secret"),
        };
        assert_eq!(raw.validate().unwrap_err(), ProfileError::PlaintextKeyRef);
        let raw_summary = raw.redacted_summary(Capability::Image);
        assert!(!raw_summary.contains("sk-fake"));
        assert!(raw_summary.contains("key_ref=invalid"));
        assert!(raw_summary.contains("secret=***"));
    }

    #[test]
    fn error_codes_are_unique_and_messages_are_non_empty() {
        let samples = [
            ProfileError::EmptyProfileId,
            ProfileError::ProfileIdTooLong,
            ProfileError::InvalidProfileId,
            ProfileError::InvalidConfig(ConfigError::EmptyName),
            ProfileError::EmptyKeyRef,
            ProfileError::KeyRefTooLong,
            ProfileError::InvalidKeyRef,
            ProfileError::PlaintextKeyRef,
            ProfileError::InvalidEnvName,
            ProfileError::InvalidSessionId,
            ProfileError::DuplicateProfile,
            ProfileError::TooManyProfilesInSlot,
            ProfileError::TooManyProfiles,
            ProfileError::ProfileNotFound,
            ProfileError::ActiveProfileMissing,
            ProfileError::EnvValueMissing,
            ProfileError::SessionSecretMissing,
            ProfileError::EmptySecret,
            ProfileError::SecretTooLong,
            ProfileError::TooManySessionSecrets,
            ProfileError::ExportTooLarge,
            ProfileError::InvalidJson,
            ProfileError::NotObject,
            ProfileError::UnsupportedVersion,
            ProfileError::UnknownField,
            ProfileError::MissingField("model"),
            ProfileError::WrongType("model"),
            ProfileError::InvalidSlot,
            ProfileError::InvalidProtocol,
        ];
        let mut codes = BTreeSet::new();
        for error in &samples {
            let code = error.code();
            assert!(!code.is_empty());
            assert!(
                code.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_'),
                "code not snake_case: {}",
                code
            );
            assert!(codes.insert(code), "duplicate error code: {}", code);
            assert!(!error.to_string().is_empty());
        }
        assert_eq!(codes.len(), samples.len());
    }
}
