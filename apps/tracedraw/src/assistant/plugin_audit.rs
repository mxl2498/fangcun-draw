//! Plugin audit log (E30).
//!
//! The assistant records plugin lifecycle and execution events in a
//! local, append-only log: installation, enabling, disabling, a
//! permission change, and whether an execution succeeded, failed or was
//! denied. Each event becomes one line of text holding a versioned JSON
//! object: the event kind, the plugin identifier, a timestamp supplied
//! by the caller (this module never reads a clock), the outcome and a
//! short detail.
//!
//! The module is pure logic: no interface, no network, no clock and no
//! file system access. Persistence goes through [`AuditSink`], a small
//! trait the host implements (append one line, read every line,
//! truncate). A browser build can back it with an in-memory buffer or
//! browser storage.
//!
//! Entries carry no key and no customer text. The plugin identifier
//! must be a valid plugin name (`plugin_manifest::valid_name`) and the
//! detail is a short ASCII note; both are capped in length and refused
//! when they look like a secret (a key prefix, `bearer`, `api_key`,
//! `secret`, `authorization`, a PEM header or a long run of letters and
//! digits).
//!
//! Reading is tolerant: a malformed line is skipped and counted, and
//! the good lines are kept. Writing is tolerant too: if a sink call
//! fails, the in-memory entries stay and the failure is returned as a
//! [`Notice`] the host can show. Nothing here panics on bad input.

use std::fmt;

use serde_json::{Map, Value};

use super::plugin_manifest::{valid_name, MAX_NAME_LEN};

/// Version written into every serialised line.
pub const LOG_VERSION: u64 = 1;

/// Longest accepted plugin identifier, in bytes. Reuses the plugin
/// manifest's name limit and identifier rule.
pub const MAX_PLUGIN_LEN: usize = MAX_NAME_LEN;

/// Longest accepted detail, in characters.
pub const MAX_DETAIL_LEN: usize = 80;

/// Most entries the log keeps; recording past this drops the oldest.
pub const MAX_ENTRIES: usize = 4096;

/// Shortest run of consecutive ASCII letters and digits that is taken
/// for a key body and refused.
pub const SECRET_RUN_LEN: usize = 20;

/// Fields a version 1 line may carry; anything else is unknown.
const ALLOWED_FIELDS: [&str; 6] = [
    "version",
    "timestamp_ms",
    "kind",
    "plugin",
    "outcome",
    "detail",
];

/// Lower-case markers that make a string look like a secret.
const SECRET_MARKERS: [&str; 10] = [
    "bearer",
    "api_key",
    "api-key",
    "apikey",
    "secret",
    "authorization",
    "-----begin",
    "password",
    "private_key",
    "token",
];

/// Key prefix checked at a token boundary.
const KEY_PREFIX: &[u8] = b"sk-";

/// What happened to a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    /// The plugin was installed.
    Installed,
    /// The plugin was enabled.
    Enabled,
    /// The plugin was disabled.
    Disabled,
    /// The plugin's granted permissions changed.
    PermissionChanged,
    /// A plugin execution finished successfully.
    ExecutionSucceeded,
    /// A plugin execution failed.
    ExecutionFailed,
    /// A plugin execution was denied before it ran.
    ExecutionDenied,
}

impl EventKind {
    /// Every event kind, in log documentation order.
    pub const ALL: [EventKind; 7] = [
        EventKind::Installed,
        EventKind::Enabled,
        EventKind::Disabled,
        EventKind::PermissionChanged,
        EventKind::ExecutionSucceeded,
        EventKind::ExecutionFailed,
        EventKind::ExecutionDenied,
    ];

    /// The event's name in a serialised line.
    pub fn name(self) -> &'static str {
        match self {
            EventKind::Installed => "installed",
            EventKind::Enabled => "enabled",
            EventKind::Disabled => "disabled",
            EventKind::PermissionChanged => "permission_changed",
            EventKind::ExecutionSucceeded => "execution_succeeded",
            EventKind::ExecutionFailed => "execution_failed",
            EventKind::ExecutionDenied => "execution_denied",
        }
    }

    /// The event named `name`, if it is one of [`EventKind::ALL`].
    pub fn parse(name: &str) -> Option<EventKind> {
        EventKind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The outcome this event kind always has.
    pub fn outcome(self) -> Outcome {
        match self {
            EventKind::ExecutionFailed => Outcome::Failed,
            EventKind::ExecutionDenied => Outcome::Denied,
            EventKind::Installed
            | EventKind::Enabled
            | EventKind::Disabled
            | EventKind::PermissionChanged
            | EventKind::ExecutionSucceeded => Outcome::Succeeded,
        }
    }
}

/// How an event ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The action completed.
    Succeeded,
    /// The execution failed.
    Failed,
    /// The execution was denied and did not run.
    Denied,
}

impl Outcome {
    /// Every outcome, in log documentation order.
    pub const ALL: [Outcome; 3] = [Outcome::Succeeded, Outcome::Failed, Outcome::Denied];

    /// The outcome's name in a serialised line.
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Succeeded => "succeeded",
            Outcome::Failed => "failed",
            Outcome::Denied => "denied",
        }
    }

    /// The outcome named `name`, if it is one of [`Outcome::ALL`].
    pub fn parse(name: &str) -> Option<Outcome> {
        Outcome::ALL
            .into_iter()
            .find(|outcome| outcome.name() == name)
    }
}

/// Why an entry was refused or a line could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditError {
    /// The plugin identifier is not a valid plugin name.
    InvalidPlugin,
    /// The plugin identifier is longer than [`MAX_PLUGIN_LEN`].
    PluginTooLong,
    /// The plugin identifier looks like a secret.
    SecretLikePlugin,
    /// The detail is longer than [`MAX_DETAIL_LEN`] characters.
    DetailTooLong,
    /// The detail has characters outside the short-note set.
    InvalidDetail,
    /// The detail looks like a secret.
    SecretLikeDetail,
    /// The line is not valid JSON.
    InvalidJson,
    /// Valid JSON, but not an object.
    NotObject,
    /// A required field is absent.
    MissingField(&'static str),
    /// A field has the wrong JSON type.
    WrongType(&'static str),
    /// A field name version 1 does not define.
    UnknownField(String),
    /// The line's version is not [`LOG_VERSION`].
    UnsupportedVersion(u64),
    /// The event kind is not one of [`EventKind::ALL`].
    InvalidKind(String),
    /// The outcome is not one of [`Outcome::ALL`].
    InvalidOutcome(String),
    /// The outcome does not belong to the event kind.
    OutcomeMismatch,
}

impl AuditError {
    /// A stable short code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            AuditError::InvalidPlugin => "invalid_plugin",
            AuditError::PluginTooLong => "plugin_too_long",
            AuditError::SecretLikePlugin => "secret_like_plugin",
            AuditError::DetailTooLong => "detail_too_long",
            AuditError::InvalidDetail => "invalid_detail",
            AuditError::SecretLikeDetail => "secret_like_detail",
            AuditError::InvalidJson => "invalid_json",
            AuditError::NotObject => "not_object",
            AuditError::MissingField(_) => "missing_field",
            AuditError::WrongType(_) => "wrong_type",
            AuditError::UnknownField(_) => "unknown_field",
            AuditError::UnsupportedVersion(_) => "unsupported_version",
            AuditError::InvalidKind(_) => "invalid_kind",
            AuditError::InvalidOutcome(_) => "invalid_outcome",
            AuditError::OutcomeMismatch => "outcome_mismatch",
        }
    }
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditError::InvalidPlugin => write!(f, "invalid plugin identifier"),
            AuditError::PluginTooLong => write!(f, "plugin identifier is too long"),
            AuditError::SecretLikePlugin => write!(f, "plugin identifier looks like a secret"),
            AuditError::DetailTooLong => write!(f, "audit detail is too long"),
            AuditError::InvalidDetail => {
                write!(f, "audit detail has characters outside the note set")
            }
            AuditError::SecretLikeDetail => write!(f, "audit detail looks like a secret"),
            AuditError::InvalidJson => write!(f, "audit line is not valid JSON"),
            AuditError::NotObject => write!(f, "audit line is not a JSON object"),
            AuditError::MissingField(name) => write!(f, "missing field {name}"),
            AuditError::WrongType(name) => write!(f, "wrong type for field {name}"),
            AuditError::UnknownField(name) => write!(f, "unknown field {name}"),
            AuditError::UnsupportedVersion(version) => {
                write!(f, "unsupported audit log version {version}")
            }
            AuditError::InvalidKind(name) => write!(f, "invalid event kind {name}"),
            AuditError::InvalidOutcome(name) => write!(f, "invalid outcome {name}"),
            AuditError::OutcomeMismatch => write!(f, "outcome does not match the event kind"),
        }
    }
}

impl std::error::Error for AuditError {}

/// Whether `ch` may appear in a short audit detail: ASCII letters,
/// digits, spaces and a small set of code-like punctuation. Quotes,
/// backslashes, control characters and all non-ASCII text (including
/// Chinese customer text) are refused.
fn detail_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || matches!(
            ch,
            ' ' | '-' | '_' | '.' | ':' | '=' | '/' | '+' | ',' | '(' | ')'
        )
}

/// Whether `lower` (ASCII lower-case bytes) contains `needle`.
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// Whether `lower` has the `sk-` key prefix at a token boundary: at the
/// start or after a non-alphanumeric character. Words such as
/// `task-list` or `risk-free` keep the letters `sk-` inside a word and
/// are not treated as a key prefix.
fn has_key_prefix(lower: &[u8]) -> bool {
    if lower.len() < KEY_PREFIX.len() {
        return false;
    }
    for (index, window) in lower.windows(KEY_PREFIX.len()).enumerate() {
        if window != KEY_PREFIX {
            continue;
        }
        let boundary = match index.checked_sub(1).and_then(|before| lower.get(before)) {
            None => true,
            Some(byte) => !byte.is_ascii_alphanumeric(),
        };
        if boundary {
            return true;
        }
    }
    false
}

/// Whether `lower` has a run of at least [`SECRET_RUN_LEN`] consecutive
/// ASCII letters and digits.
fn has_long_alnum_run(lower: &[u8]) -> bool {
    let mut run = 0usize;
    for byte in lower {
        if byte.is_ascii_alphanumeric() {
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

/// Whether `text` looks like a secret or carries a key-shaped body.
fn has_secret(text: &str) -> bool {
    let lower: Vec<u8> = text.bytes().map(|byte| byte.to_ascii_lowercase()).collect();
    if SECRET_MARKERS
        .iter()
        .any(|marker| contains_bytes(&lower, marker.as_bytes()))
    {
        return true;
    }
    if has_key_prefix(&lower) {
        return true;
    }
    has_long_alnum_run(&lower)
}

/// One logged plugin event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Caller-supplied timestamp in milliseconds since the Unix epoch.
    /// The module never reads a clock itself.
    pub timestamp_ms: u64,
    /// What happened.
    pub kind: EventKind,
    /// The plugin's identifier, a valid plugin name.
    pub plugin: String,
    /// How the event ended; fixed by the kind.
    pub outcome: Outcome,
    /// A short ASCII note, never a key or free-form customer text.
    pub detail: String,
}

impl AuditEntry {
    /// Validate and build one entry. The plugin must be a valid plugin
    /// name of at most [`MAX_PLUGIN_LEN`] bytes and must not look like a
    /// secret. The detail must be at most [`MAX_DETAIL_LEN`] ASCII
    /// characters from the short-note set and must not look like a
    /// secret. Refused input is never stored or truncated.
    pub fn new(
        kind: EventKind,
        plugin: &str,
        timestamp_ms: u64,
        detail: &str,
    ) -> Result<AuditEntry, AuditError> {
        if plugin.len() > MAX_PLUGIN_LEN {
            return Err(AuditError::PluginTooLong);
        }
        if !valid_name(plugin) {
            return Err(AuditError::InvalidPlugin);
        }
        if has_secret(plugin) {
            return Err(AuditError::SecretLikePlugin);
        }
        if detail.chars().count() > MAX_DETAIL_LEN {
            return Err(AuditError::DetailTooLong);
        }
        if !detail.chars().all(detail_char) {
            return Err(AuditError::InvalidDetail);
        }
        if has_secret(detail) {
            return Err(AuditError::SecretLikeDetail);
        }
        Ok(AuditEntry {
            timestamp_ms,
            kind,
            plugin: plugin.to_string(),
            outcome: kind.outcome(),
            detail: detail.to_string(),
        })
    }

    /// The versioned JSON line for this entry. Every field is already
    /// restricted to characters that need no JSON escaping and no line
    /// break, so one entry is always exactly one line.
    pub fn to_line(&self) -> String {
        format!(
            "{{\"version\":{},\"timestamp_ms\":{},\"kind\":\"{}\",\"plugin\":\"{}\",\"outcome\":\"{}\",\"detail\":\"{}\"}}",
            LOG_VERSION,
            self.timestamp_ms,
            self.kind.name(),
            self.plugin,
            self.outcome.name(),
            self.detail
        )
    }

    /// Parse one stored line strictly: valid JSON object, version
    /// [`LOG_VERSION`], no unknown fields, every field present and of
    /// the right type, a known kind and outcome, the outcome matching
    /// the kind, and plugin and detail passing the same rules as
    /// [`AuditEntry::new`].
    pub fn parse_line(line: &str) -> Result<AuditEntry, AuditError> {
        let value: Value = serde_json::from_str(line).map_err(|_| AuditError::InvalidJson)?;
        let object = value.as_object().ok_or(AuditError::NotObject)?;
        let version = object
            .get("version")
            .ok_or(AuditError::MissingField("version"))?
            .as_u64()
            .ok_or(AuditError::WrongType("version"))?;
        if version != LOG_VERSION {
            return Err(AuditError::UnsupportedVersion(version));
        }
        for key in object.keys() {
            if !ALLOWED_FIELDS.contains(&key.as_str()) {
                return Err(AuditError::UnknownField(key.clone()));
            }
        }
        let timestamp_ms = object
            .get("timestamp_ms")
            .ok_or(AuditError::MissingField("timestamp_ms"))?
            .as_u64()
            .ok_or(AuditError::WrongType("timestamp_ms"))?;
        let kind_text = text_field(object, "kind")?;
        let kind = EventKind::parse(kind_text)
            .ok_or_else(|| AuditError::InvalidKind(kind_text.to_string()))?;
        let plugin = text_field(object, "plugin")?;
        let outcome_text = text_field(object, "outcome")?;
        let outcome = Outcome::parse(outcome_text)
            .ok_or_else(|| AuditError::InvalidOutcome(outcome_text.to_string()))?;
        let detail = text_field(object, "detail")?;
        let entry = AuditEntry::new(kind, plugin, timestamp_ms, detail)?;
        if entry.outcome != outcome {
            return Err(AuditError::OutcomeMismatch);
        }
        Ok(entry)
    }
}

/// A required string field of an audit line object.
fn text_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a str, AuditError> {
    object
        .get(field)
        .ok_or(AuditError::MissingField(field))?
        .as_str()
        .ok_or(AuditError::WrongType(field))
}

/// Which entries to read back. Both fields are optional; an empty
/// filter matches every entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Keep only entries of this plugin.
    pub plugin: Option<String>,
    /// Keep only entries of this kind.
    pub kind: Option<EventKind>,
}

impl Filter {
    /// A filter that matches every entry.
    pub fn none() -> Filter {
        Filter::default()
    }

    /// A filter that matches one plugin.
    pub fn by_plugin(plugin: &str) -> Filter {
        Filter {
            plugin: Some(plugin.to_string()),
            kind: None,
        }
    }

    /// A filter that matches one event kind.
    pub fn by_kind(kind: EventKind) -> Filter {
        Filter {
            plugin: None,
            kind: Some(kind),
        }
    }

    /// Add a plugin condition.
    pub fn with_plugin(mut self, plugin: &str) -> Filter {
        self.plugin = Some(plugin.to_string());
        self
    }

    /// Add a kind condition.
    pub fn with_kind(mut self, kind: EventKind) -> Filter {
        self.kind = Some(kind);
        self
    }

    /// Whether `entry` passes this filter.
    pub fn matches(&self, entry: &AuditEntry) -> bool {
        if let Some(plugin) = &self.plugin {
            if entry.plugin != *plugin {
                return false;
            }
        }
        if let Some(kind) = self.kind {
            if entry.kind != kind {
                return false;
            }
        }
        true
    }
}

/// A sink call failed with a short host message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkError {
    /// Why the sink call failed.
    pub message: String,
}

impl SinkError {
    /// A sink error with `message`.
    pub fn new(message: impl Into<String>) -> SinkError {
        SinkError {
            message: message.into(),
        }
    }
}

impl fmt::Display for SinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SinkError {}

/// Where the host keeps the log: one JSON line per entry, oldest first.
/// Native builds can back it with a file through `files.rs`; a browser
/// build with memory or browser storage. This module never touches the
/// file system itself.
pub trait AuditSink {
    /// Append one line to the log.
    fn append(&mut self, line: &str) -> Result<(), SinkError>;

    /// Read every stored line, oldest first, without line endings. An
    /// absent or empty log reads as an empty list.
    fn read_all(&mut self) -> Result<Vec<String>, SinkError>;

    /// Remove every stored line.
    fn truncate(&mut self) -> Result<(), SinkError>;
}

/// A condition the host can show to the user without stopping the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The stored log had this many malformed lines; they were skipped
    /// and the good lines were kept.
    SkippedLines(usize),
    /// Reading the stored log failed; the log started empty and usable.
    LoadFailed(String),
    /// An entry is kept in memory but could not be appended to the
    /// store.
    AppendFailed(String),
    /// The store could not be truncated; the entries were kept.
    ClearFailed(String),
}

impl Notice {
    /// A stable short code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            Notice::SkippedLines(_) => "skipped_lines",
            Notice::LoadFailed(_) => "load_failed",
            Notice::AppendFailed(_) => "append_failed",
            Notice::ClearFailed(_) => "clear_failed",
        }
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Notice::SkippedLines(count) => {
                write!(f, "{count} malformed audit log lines were skipped")
            }
            Notice::LoadFailed(reason) => {
                write!(f, "the plugin audit log could not be read: {reason}")
            }
            Notice::AppendFailed(reason) => {
                write!(f, "the audit entry was kept in memory, not saved: {reason}")
            }
            Notice::ClearFailed(reason) => {
                write!(f, "the plugin audit log could not be cleared: {reason}")
            }
        }
    }
}

/// What one `record` call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordOutcome {
    /// The entry kept in memory.
    pub entry: AuditEntry,
    /// `Some` when the entry could not be appended to the sink; the
    /// entry stays in memory and a later record tries the sink again.
    pub notice: Option<Notice>,
}

/// The plugin audit log: loaded entries, a bounded in-memory list and
/// the host sink behind it.
pub struct PluginAudit<S: AuditSink> {
    sink: S,
    entries: Vec<AuditEntry>,
    skipped_lines: usize,
    notice: Option<Notice>,
}

impl<S: AuditSink> PluginAudit<S> {
    /// Open the log on `sink`: read every stored line, keep the valid
    /// ones oldest first, skip and count malformed lines. A read
    /// failure or skipped lines become a [`Notice`]; neither stops the
    /// log from being used. More stored valid lines than
    /// [`MAX_ENTRIES`] keep the newest ones.
    pub fn open(mut sink: S) -> PluginAudit<S> {
        let mut entries: Vec<AuditEntry> = Vec::new();
        let mut skipped_lines = 0usize;
        let mut notice = None;
        match sink.read_all() {
            Ok(lines) => {
                for line in lines {
                    match AuditEntry::parse_line(&line) {
                        Ok(entry) => entries.push(entry),
                        Err(_) => skipped_lines += 1,
                    }
                }
                if entries.len() > MAX_ENTRIES {
                    let excess = entries.len() - MAX_ENTRIES;
                    entries.drain(..excess).for_each(drop);
                }
                if skipped_lines > 0 {
                    notice = Some(Notice::SkippedLines(skipped_lines));
                }
            }
            Err(error) => {
                notice = Some(Notice::LoadFailed(error.message));
            }
        }
        PluginAudit {
            sink,
            entries,
            skipped_lines,
            notice,
        }
    }

    /// Record one event. A refused event returns `Err` and changes
    /// nothing, in memory or in the sink. A valid event is kept in
    /// memory (dropping the oldest past [`MAX_ENTRIES`]) and appended
    /// to the sink; if the append fails, the entry stays in memory and
    /// the failure is returned in [`RecordOutcome::notice`] and kept in
    /// [`PluginAudit::notice`] for the host to show.
    pub fn record(
        &mut self,
        kind: EventKind,
        plugin: &str,
        timestamp_ms: u64,
        detail: &str,
    ) -> Result<RecordOutcome, AuditError> {
        let entry = AuditEntry::new(kind, plugin, timestamp_ms, detail)?;
        self.entries.push(entry.clone());
        if self.entries.len() > MAX_ENTRIES {
            let excess = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..excess).for_each(drop);
        }
        let notice = match self.sink.append(&entry.to_line()) {
            Ok(()) => {
                if let Some(Notice::AppendFailed(_)) = &self.notice {
                    self.notice = None;
                }
                None
            }
            Err(error) => {
                let notice = Notice::AppendFailed(error.message);
                self.notice = Some(notice.clone());
                Some(notice)
            }
        };
        Ok(RecordOutcome { entry, notice })
    }

    /// All entries, oldest first.
    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    /// Entries matching `filter`, oldest first.
    pub fn query(&self, filter: &Filter) -> Vec<AuditEntry> {
        self.entries
            .iter()
            .filter(|entry| filter.matches(entry))
            .cloned()
            .collect()
    }

    /// Empty the log: truncate the sink first, then clear the entries.
    /// If the sink cannot be truncated, the entries stay and the
    /// failure is returned and stored as a [`Notice`].
    pub fn clear(&mut self) -> Result<(), Notice> {
        match self.sink.truncate() {
            Ok(()) => {
                self.entries.clear();
                self.skipped_lines = 0;
                self.notice = None;
                Ok(())
            }
            Err(error) => {
                let notice = Notice::ClearFailed(error.message);
                self.notice = Some(notice.clone());
                Err(notice)
            }
        }
    }

    /// How many lines the last [`open`](PluginAudit::open) skipped as
    /// malformed; [`clear`](PluginAudit::clear) resets it to zero.
    pub fn skipped_lines(&self) -> usize {
        self.skipped_lines
    }

    /// The latest unconsumed notice, if any.
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// Take the latest notice, if any, clearing it for the host.
    pub fn take_notice(&mut self) -> Option<Notice> {
        self.notice.take()
    }

    /// Number of entries kept in memory.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the log keeps no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The host sink.
    pub fn sink(&self) -> &S {
        &self.sink
    }

    /// The host sink, for the host to inspect or change its own state.
    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const KEY: &str = "sk-test-key-0123456789abcdef";

    #[derive(Debug, Clone, Default)]
    struct MemorySink {
        lines: Vec<String>,
        fail_read: bool,
        fail_append: bool,
        fail_truncate: bool,
        truncates: usize,
    }

    impl MemorySink {
        fn new() -> MemorySink {
            MemorySink::default()
        }

        fn with_lines(lines: &[&str]) -> MemorySink {
            MemorySink {
                lines: lines.iter().map(|line| line.to_string()).collect(),
                ..MemorySink::default()
            }
        }
    }

    impl AuditSink for MemorySink {
        fn append(&mut self, line: &str) -> Result<(), SinkError> {
            if self.fail_append {
                return Err(SinkError::new("append failed"));
            }
            self.lines.push(line.to_string());
            Ok(())
        }

        fn read_all(&mut self) -> Result<Vec<String>, SinkError> {
            if self.fail_read {
                return Err(SinkError::new("read failed"));
            }
            Ok(self.lines.clone())
        }

        fn truncate(&mut self) -> Result<(), SinkError> {
            if self.fail_truncate {
                return Err(SinkError::new("truncate failed"));
            }
            self.truncates += 1;
            self.lines.clear();
            Ok(())
        }
    }

    fn good_line(kind: EventKind, plugin: &str, timestamp_ms: u64, detail: &str) -> String {
        AuditEntry::new(kind, plugin, timestamp_ms, detail)
            .expect("a valid entry")
            .to_line()
    }

    #[test]
    fn every_event_kind_is_recorded_and_read_back() {
        let mut audit = PluginAudit::open(MemorySink::new());
        assert!(audit.is_empty());
        assert!(audit.notice().is_none());

        for (index, kind) in EventKind::ALL.into_iter().enumerate() {
            let timestamp = 1_700_000_000_000 + index as u64;
            let detail = format!("step={index}");
            let outcome = audit
                .record(kind, "batch-export", timestamp, &detail)
                .expect("recorded");
            assert_eq!(outcome.entry.kind, kind);
            assert_eq!(outcome.entry.outcome, kind.outcome());
            assert_eq!(outcome.entry.plugin, "batch-export");
            assert_eq!(outcome.entry.timestamp_ms, timestamp);
            assert_eq!(outcome.entry.detail, detail);
            assert!(outcome.notice.is_none());
        }
        assert_eq!(audit.len(), EventKind::ALL.len());
        for (index, kind) in EventKind::ALL.into_iter().enumerate() {
            assert_eq!(audit.entries()[index].kind, kind);
            assert_eq!(audit.entries()[index].outcome, kind.outcome());
        }
        assert_eq!(audit.sink().lines.len(), EventKind::ALL.len());
        let stored: Vec<AuditEntry> = audit
            .sink()
            .lines
            .iter()
            .map(|line| AuditEntry::parse_line(line).expect("stored line parses"))
            .collect();
        assert_eq!(stored.as_slice(), audit.entries());

        let names: Vec<&str> = EventKind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(
            names,
            vec![
                "installed",
                "enabled",
                "disabled",
                "permission_changed",
                "execution_succeeded",
                "execution_failed",
                "execution_denied"
            ]
        );
        for kind in EventKind::ALL {
            assert_eq!(EventKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(EventKind::parse("unknown"), None);

        let outcome_names: Vec<&str> = Outcome::ALL.iter().map(|outcome| outcome.name()).collect();
        assert_eq!(outcome_names, vec!["succeeded", "failed", "denied"]);
        for outcome in Outcome::ALL {
            assert_eq!(Outcome::parse(outcome.name()), Some(outcome));
        }
        assert_eq!(Outcome::parse("Unknown"), None);

        // Reopening the same stored lines reads the same entries.
        let lines = audit.sink().lines.clone();
        let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
        let reopened = PluginAudit::open(MemorySink::with_lines(&borrowed));
        assert_eq!(reopened.entries(), audit.entries());
        assert_eq!(reopened.skipped_lines(), 0);
        assert!(reopened.notice().is_none());
    }

    #[test]
    fn entries_and_serialised_lines_never_hold_a_key_or_customer_text() {
        let mut audit = PluginAudit::open(MemorySink::new());
        let key_detail = format!("key={KEY}");
        assert_eq!(
            audit.record(EventKind::Enabled, "batch-export", 10, &key_detail),
            Err(AuditError::SecretLikeDetail)
        );
        assert_eq!(
            audit.record(EventKind::Installed, "sk-live-abc123", 10, "ok"),
            Err(AuditError::SecretLikePlugin)
        );
        for text in [
            "客户张三的稿子",
            "请把标志放大一点",
            "line\nbreak",
            "name=\"张三\"",
        ] {
            assert_eq!(
                audit.record(EventKind::Installed, "batch-export", 10, text),
                Err(AuditError::InvalidDetail),
                "{text:?}"
            );
        }
        let long_text = "please change the customer logo and wording ".repeat(4);
        assert_eq!(
            audit.record(EventKind::Installed, "batch-export", 10, &long_text),
            Err(AuditError::DetailTooLong)
        );
        assert!(audit.is_empty());
        assert!(audit.sink().lines.is_empty());

        audit
            .record(
                EventKind::PermissionChanged,
                "batch-export",
                20,
                "permissions=local_read,paid",
            )
            .expect("recorded");
        audit
            .record(EventKind::ExecutionSucceeded, "batch-export", 30, "tool=inspect")
            .expect("recorded");

        let forbidden = [
            KEY, "sk-", "Bearer", "bearer", "api_key", "secret", "authorization", "-----begin",
            "客户", "张三",
        ];
        for entry in audit.entries() {
            let line = entry.to_line();
            assert!(entry.detail.chars().count() <= MAX_DETAIL_LEN);
            assert!(entry.plugin.len() <= MAX_PLUGIN_LEN);
            for needle in forbidden {
                assert!(!entry.detail.contains(needle), "{needle:?} in detail");
                assert!(!entry.plugin.contains(needle), "{needle:?} in plugin");
                assert!(!line.contains(needle), "{needle:?} in line");
            }
        }
        for line in &audit.sink().lines {
            for needle in forbidden {
                assert!(!line.contains(needle), "{needle:?} in stored line");
            }
        }
        assert!(!format!("{:?}", audit.entries()).contains(KEY));
    }

    #[test]
    fn filters_by_plugin_and_by_kind() {
        let mut audit = PluginAudit::open(MemorySink::new());
        audit
            .record(EventKind::Installed, "alpha", 1, "a")
            .expect("recorded");
        audit
            .record(EventKind::Enabled, "alpha", 2, "b")
            .expect("recorded");
        audit
            .record(EventKind::ExecutionSucceeded, "beta", 3, "c")
            .expect("recorded");
        audit
            .record(EventKind::Installed, "beta", 4, "d")
            .expect("recorded");
        audit
            .record(EventKind::ExecutionFailed, "beta", 5, "e")
            .expect("recorded");
        audit
            .record(EventKind::ExecutionDenied, "alpha", 6, "f")
            .expect("recorded");

        assert_eq!(audit.query(&Filter::none()).len(), 6);
        let alpha: Vec<u64> = audit
            .query(&Filter::by_plugin("alpha"))
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        assert_eq!(alpha, vec![1u64, 2, 6]);
        assert!(audit.query(&Filter::by_plugin("gamma")).is_empty());
        let installed: Vec<u64> = audit
            .query(&Filter::by_kind(EventKind::Installed))
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        assert_eq!(installed, vec![1u64, 4]);
        assert!(audit
            .query(&Filter::by_kind(EventKind::Disabled))
            .is_empty());
        let beta_failed: Vec<u64> = audit
            .query(
                &Filter::none()
                    .with_plugin("beta")
                    .with_kind(EventKind::ExecutionFailed),
            )
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        assert_eq!(beta_failed, vec![5u64]);
        let only = audit.query(&Filter::by_plugin("alpha").with_kind(EventKind::Enabled));
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].detail, "b");
        let timestamps: Vec<u64> = audit
            .query(&Filter::none())
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        assert_eq!(timestamps, vec![1u64, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn clear_empties_the_log_and_truncates_the_sink() {
        let mut audit = PluginAudit::open(MemorySink::new());
        audit
            .record(EventKind::Installed, "alpha", 1, "a")
            .expect("recorded");
        audit
            .record(EventKind::Enabled, "alpha", 2, "b")
            .expect("recorded");
        assert_eq!(audit.sink().lines.len(), 2);
        assert!(audit.clear().is_ok());
        assert!(audit.is_empty());
        assert!(audit.entries().is_empty());
        assert!(audit.sink().lines.is_empty());
        assert_eq!(audit.sink().truncates, 1);
        assert!(audit.notice().is_none());
        assert_eq!(audit.skipped_lines(), 0);
        audit
            .record(EventKind::Disabled, "alpha", 3, "c")
            .expect("recorded");
        assert_eq!(audit.len(), 1);
        assert_eq!(audit.sink().lines.len(), 1);
    }

    #[test]
    fn the_size_bound_drops_the_oldest_entries() {
        let mut audit = PluginAudit::open(MemorySink::new());
        let total = MAX_ENTRIES + 5;
        for index in 0..total {
            audit
                .record(
                    EventKind::ExecutionSucceeded,
                    "batch-export",
                    index as u64,
                    "ok",
                )
                .expect("recorded");
        }
        assert_eq!(audit.len(), MAX_ENTRIES);
        assert_eq!(audit.entries().len(), MAX_ENTRIES);
        assert_eq!(audit.entries()[0].timestamp_ms, 5);
        assert_eq!(
            audit.entries()[MAX_ENTRIES - 1].timestamp_ms,
            (total - 1) as u64
        );
        let kept: Vec<u64> = audit
            .entries()
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        let expected: Vec<u64> = (5..total as u64).collect();
        assert_eq!(kept, expected);

        // Loading a longer stored log keeps the newest entries too.
        let lines = audit.sink().lines.clone();
        assert_eq!(lines.len(), total);
        let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
        let reopened = PluginAudit::open(MemorySink::with_lines(&borrowed));
        assert_eq!(reopened.len(), MAX_ENTRIES);
        assert_eq!(reopened.entries()[0].timestamp_ms, 5);
        assert_eq!(
            reopened.entries()[MAX_ENTRIES - 1].timestamp_ms,
            (total - 1) as u64
        );
    }

    #[test]
    fn a_corrupted_log_keeps_its_good_lines_and_reports_the_skipped_count() {
        let first = good_line(EventKind::Installed, "alpha", 1, "a");
        let second = good_line(EventKind::Enabled, "alpha", 2, "b");
        let third = good_line(EventKind::Disabled, "beta", 3, "c");
        let secret_line = r#"{"version":1,"timestamp_ms":4,"kind":"installed","plugin":"sk-live-abc","outcome":"succeeded","detail":""}"#;
        let mismatch_line = r#"{"version":1,"timestamp_ms":4,"kind":"execution_failed","plugin":"alpha","outcome":"succeeded","detail":""}"#;
        let future_line = r#"{"version":2,"timestamp_ms":4,"kind":"installed","plugin":"alpha","outcome":"succeeded","detail":""}"#;
        let extra_line = r#"{"version":1,"timestamp_ms":4,"kind":"installed","plugin":"alpha","outcome":"succeeded","detail":"","key":"x"}"#;
        let bad_kind = r#"{"version":1,"timestamp_ms":4,"kind":"exploded","plugin":"alpha","outcome":"succeeded","detail":""}"#;
        let bad_timestamp = r#"{"version":1,"timestamp_ms":"soon"}"#;
        let lines = [
            first.as_str(),
            "not json",
            second.as_str(),
            "",
            secret_line,
            mismatch_line,
            future_line,
            extra_line,
            bad_kind,
            bad_timestamp,
            third.as_str(),
            "[1,2,3]",
        ];
        let audit = PluginAudit::open(MemorySink::with_lines(&lines));
        let entries: Vec<(u64, &str)> = audit
            .entries()
            .iter()
            .map(|entry| (entry.timestamp_ms, entry.plugin.as_str()))
            .collect();
        assert_eq!(
            entries,
            vec![(1u64, "alpha"), (2, "alpha"), (3, "beta")]
        );
        assert_eq!(audit.skipped_lines(), 9);
        assert_eq!(audit.notice(), Some(&Notice::SkippedLines(9)));
        assert_eq!(audit.len(), 3);
    }

    #[test]
    fn a_failing_append_keeps_the_entries_and_returns_a_notice() {
        let mut sink = MemorySink::new();
        sink.fail_append = true;
        let mut audit = PluginAudit::open(sink);
        let first = audit
            .record(EventKind::Installed, "alpha", 1, "a")
            .expect("kept in memory");
        assert_eq!(
            first.notice,
            Some(Notice::AppendFailed("append failed".to_string()))
        );
        assert_eq!(first.entry.timestamp_ms, 1);
        let second = audit
            .record(EventKind::Enabled, "alpha", 2, "b")
            .expect("kept in memory");
        assert_eq!(
            second.notice,
            Some(Notice::AppendFailed("append failed".to_string()))
        );
        assert_eq!(audit.len(), 2);
        assert_eq!(
            audit.notice(),
            Some(&Notice::AppendFailed("append failed".to_string()))
        );
        assert!(audit.sink().lines.is_empty());

        audit.sink_mut().fail_append = false;
        let third = audit
            .record(EventKind::Disabled, "alpha", 3, "c")
            .expect("recorded");
        assert!(third.notice.is_none());
        assert!(
            audit.notice().is_none(),
            "a later success clears the append notice"
        );
        assert_eq!(audit.len(), 3);
        assert_eq!(audit.sink().lines.len(), 1);
        assert_eq!(
            AuditEntry::parse_line(&audit.sink().lines[0]).expect("stored"),
            third.entry
        );
    }

    #[test]
    fn a_failing_clear_keeps_the_entries_and_returns_a_notice() {
        let mut audit = PluginAudit::open(MemorySink::new());
        audit
            .record(EventKind::Installed, "alpha", 1, "a")
            .expect("recorded");
        audit.sink_mut().fail_truncate = true;
        let result = audit.clear();
        assert_eq!(
            result,
            Err(Notice::ClearFailed("truncate failed".to_string()))
        );
        assert_eq!(audit.len(), 1);
        assert_eq!(audit.sink().lines.len(), 1);
        assert_eq!(audit.notice().map(Notice::code), Some("clear_failed"));

        audit.sink_mut().fail_truncate = false;
        assert_eq!(audit.clear(), Ok(()));
        assert!(audit.is_empty());
        assert!(audit.sink().lines.is_empty());
        assert!(audit.notice().is_none());
    }

    #[test]
    fn a_failing_read_opens_empty_with_a_notice() {
        let mut sink = MemorySink::new();
        sink.lines
            .push(good_line(EventKind::Installed, "alpha", 1, "a"));
        sink.fail_read = true;
        let mut audit = PluginAudit::open(sink);
        assert!(audit.is_empty());
        assert_eq!(audit.skipped_lines(), 0);
        assert_eq!(
            audit.notice(),
            Some(&Notice::LoadFailed("read failed".to_string()))
        );
        assert_eq!(
            audit.take_notice(),
            Some(Notice::LoadFailed("read failed".to_string()))
        );
        assert!(audit.notice().is_none());
        // The log still works: recording appends to the sink.
        audit
            .record(EventKind::Enabled, "alpha", 2, "b")
            .expect("recorded");
        assert_eq!(audit.len(), 1);
        assert_eq!(audit.sink().lines.len(), 2);
    }

    #[test]
    fn secret_like_and_over_long_inputs_are_refused() {
        let long_plugin = "a".repeat(MAX_PLUGIN_LEN + 1);
        assert_eq!(
            AuditEntry::new(EventKind::Installed, &long_plugin, 1, "ok"),
            Err(AuditError::PluginTooLong)
        );
        for plugin in ["", "Plugin", "1plugin", "has space", "a/b", "插件", "a.b"] {
            assert_eq!(
                AuditEntry::new(EventKind::Installed, plugin, 1, "ok"),
                Err(AuditError::InvalidPlugin),
                "{plugin:?}"
            );
        }
        for plugin in [
            "sk-live-abc123",
            "my-sk-key",
            "bearer-token",
            "api_key",
            "client-secret",
            "authorization",
            "abcdefghijklmnopqrstuvwx",
        ] {
            assert_eq!(
                AuditEntry::new(EventKind::Installed, plugin, 1, "ok"),
                Err(AuditError::SecretLikePlugin),
                "{plugin:?}"
            );
        }
        assert_eq!(
            AuditEntry::new(EventKind::Installed, "-----begin", 1, "ok"),
            Err(AuditError::InvalidPlugin)
        );

        let max_detail = format!("{}ab", "ab ".repeat(26));
        assert_eq!(max_detail.chars().count(), MAX_DETAIL_LEN);
        assert!(AuditEntry::new(EventKind::Installed, "batch-export", 1, &max_detail).is_ok());
        let long_detail = format!("{}ab", "ab ".repeat(27));
        assert_eq!(
            AuditEntry::new(EventKind::Installed, "batch-export", 1, &long_detail),
            Err(AuditError::DetailTooLong)
        );
        for detail in [
            "line\nbreak",
            "tab\there",
            "quote\"here",
            "apostrophe'here",
            "semi;colon",
            "客户张三的稿子",
            "smile 🙂",
        ] {
            assert_eq!(
                AuditEntry::new(EventKind::Installed, "batch-export", 1, detail),
                Err(AuditError::InvalidDetail),
                "{detail:?}"
            );
        }
        for detail in [
            "key=sk-live-abc123",
            "use Bearer token here",
            "api_key=12345",
            "client_secret=xyz",
            "Authorization: Bearer abc",
            "-----begin private key",
            "abcdefghijklmnopqrstuvwxyz",
            "token=abc",
        ] {
            assert_eq!(
                AuditEntry::new(EventKind::Installed, "batch-export", 1, detail),
                Err(AuditError::SecretLikeDetail),
                "{detail:?}"
            );
        }

        // Ordinary names and notes that only keep the letters of a key
        // prefix inside a word are not mistaken for secrets.
        for (plugin, detail) in [
            ("task-list", "risk-free"),
            ("disk-export", "mask-layer"),
            ("batch-export", "permissions=local_read,paid"),
            ("batch-export", ""),
        ] {
            assert!(
                AuditEntry::new(EventKind::Installed, plugin, 1, detail).is_ok(),
                "{plugin:?} {detail:?}"
            );
        }
    }

    #[test]
    fn the_serialised_form_is_versioned_and_strict() {
        let entry = AuditEntry::new(
            EventKind::PermissionChanged,
            "batch-export",
            42,
            "permissions=paid",
        )
        .expect("entry");
        let line = entry.to_line();
        assert!(line.contains("\"version\":1"));
        assert!(!line.contains('\n'));
        assert_eq!(AuditEntry::parse_line(&line), Ok(entry.clone()));
        let value: Value = serde_json::from_str(&line).expect("JSON line");

        for field in ALLOWED_FIELDS {
            let mut changed = value.clone();
            let object = changed.as_object_mut().expect("object");
            assert!(object.remove(field).is_some(), "{field}");
            assert_eq!(
                AuditEntry::parse_line(&changed.to_string()),
                Err(AuditError::MissingField(field)),
                "{field}"
            );
        }
        for version in [0u64, 2, 99] {
            let mut changed = value.clone();
            changed["version"] = json!(version);
            assert_eq!(
                AuditEntry::parse_line(&changed.to_string()),
                Err(AuditError::UnsupportedVersion(version))
            );
        }
        let mut unknown = value.clone();
        unknown["future_field"] = json!("x");
        assert_eq!(
            AuditEntry::parse_line(&unknown.to_string()),
            Err(AuditError::UnknownField("future_field".to_string()))
        );
        for (field, bad) in [
            ("version", json!("1")),
            ("version", json!(1.5)),
            ("timestamp_ms", json!("42")),
            ("timestamp_ms", json!(-1)),
            ("timestamp_ms", json!(1.5)),
            ("kind", json!(3)),
            ("plugin", json!(["batch-export"])),
            ("outcome", json!(true)),
            ("detail", json!(null)),
        ] {
            let mut changed = value.clone();
            changed[field] = bad;
            assert_eq!(
                AuditEntry::parse_line(&changed.to_string()),
                Err(AuditError::WrongType(field)),
                "{field}"
            );
        }
        let mut bad_kind = value.clone();
        bad_kind["kind"] = json!("exploded");
        assert_eq!(
            AuditEntry::parse_line(&bad_kind.to_string()),
            Err(AuditError::InvalidKind("exploded".to_string()))
        );
        let mut bad_outcome = value.clone();
        bad_outcome["outcome"] = json!("maybe");
        assert_eq!(
            AuditEntry::parse_line(&bad_outcome.to_string()),
            Err(AuditError::InvalidOutcome("maybe".to_string()))
        );
        let mut mismatch = value.clone();
        mismatch["outcome"] = json!("failed");
        assert_eq!(
            AuditEntry::parse_line(&mismatch.to_string()),
            Err(AuditError::OutcomeMismatch)
        );
        let mut secret_plugin = value;
        secret_plugin["plugin"] = json!("sk-live-abc");
        assert_eq!(
            AuditEntry::parse_line(&secret_plugin.to_string()),
            Err(AuditError::SecretLikePlugin)
        );
    }

    #[test]
    fn malformed_lines_are_skipped_without_panicking() {
        let long_line = "x".repeat(20_000);
        let deep = "[".repeat(1000);
        let cases: [&str; 16] = [
            "",
            " ",
            "\t\r\n",
            "{",
            "}",
            "[]",
            "null",
            "true",
            "42",
            "\"text\"",
            "{}",
            "{\"version\":1",
            "{\"version\":1,\"timestamp_ms\":1,\"kind\":\"installed\",\"plugin\":\"alpha\",\"outcome\":\"succeeded\"}",
            "{\"version\":1,\"timestamp_ms\":1,\"kind\":\"installed\",\"plugin\":\"alpha\",\"outcome\":\"succeeded\",\"detail\":\"\",\"extra\":1}",
            long_line.as_str(),
            deep.as_str(),
        ];
        for line in cases {
            assert!(AuditEntry::parse_line(line).is_err(), "{line:?}");
        }
        for byte in [0x00u8, 0x1f, 0x7f, 0xff] {
            let raw = [byte, b'{', b'}'];
            let text = String::from_utf8_lossy(&raw);
            assert!(AuditEntry::parse_line(&text).is_err());
        }
        // Opening a log made only of malformed lines yields an empty,
        // usable log with every line counted.
        let audit = PluginAudit::open(MemorySink::with_lines(&cases));
        assert!(audit.is_empty());
        assert_eq!(audit.skipped_lines(), cases.len());
        assert_eq!(audit.notice().map(Notice::code), Some("skipped_lines"));
    }

    #[test]
    fn error_codes_and_notice_text_are_stable() {
        let errors = [
            AuditError::InvalidPlugin,
            AuditError::PluginTooLong,
            AuditError::SecretLikePlugin,
            AuditError::DetailTooLong,
            AuditError::InvalidDetail,
            AuditError::SecretLikeDetail,
            AuditError::InvalidJson,
            AuditError::NotObject,
            AuditError::MissingField("kind"),
            AuditError::WrongType("version"),
            AuditError::UnknownField("future".to_string()),
            AuditError::UnsupportedVersion(2),
            AuditError::InvalidKind("exploded".to_string()),
            AuditError::InvalidOutcome("maybe".to_string()),
            AuditError::OutcomeMismatch,
        ];
        let mut codes: Vec<&str> = errors.iter().map(AuditError::code).collect();
        assert_eq!(codes.len(), 15);
        for (index, code) in codes.iter().enumerate() {
            assert!(!code.is_empty());
            assert!(code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
            for other in &codes[index + 1..] {
                assert_ne!(code, other);
            }
        }
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 15);
        for error in &errors {
            assert!(!error.to_string().is_empty());
        }
        let notices = [
            Notice::SkippedLines(2),
            Notice::LoadFailed("read failed".to_string()),
            Notice::AppendFailed("append failed".to_string()),
            Notice::ClearFailed("truncate failed".to_string()),
        ];
        assert_eq!(
            notices.iter().map(Notice::code).collect::<Vec<&str>>(),
            vec![
                "skipped_lines",
                "load_failed",
                "append_failed",
                "clear_failed"
            ]
        );
        for notice in &notices {
            assert!(!notice.to_string().is_empty());
        }
        assert_eq!(SinkError::new("full").to_string(), "full");
    }
}
