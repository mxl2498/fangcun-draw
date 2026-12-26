//! Failure retries and idempotency keys (E40, GitHub issue #210).
//!
//! Pure logic shared by the assistant's requests, in three parts:
//!
//! - **Idempotency key.** [`idempotency_key`] derives one stable SHA-256
//!   key from what a request is: the operation, the optional model and
//!   scope, the digest of any exact payload ([`content_digest`]) and
//!   small named parameters. The same request always yields the same
//!   key; parameter order, ASCII letter case of identifiers and runs of
//!   whitespace do not change it, while any change of meaning does.
//!   Only the digest leaves the module: no parameter text, payload or
//!   credential is stored in the key, and secrets must never be passed
//!   as input in the first place.
//! - **Retry policy.** [`RetryPolicy::decide`] maps a request kind
//!   ([`RequestKind`]) and a failure kind ([`FailureKind`]) to a
//!   [`RetryDecision`]. Read-only lookups retry transient failures
//!   (timeout, network, rate limit, service error) after a wait that
//!   doubles from the base delay and stops at a cap. Ordinary edits
//!   retry a network failure, a rate limit or a service error, but not
//!   a timeout, because the service may still be working on the first
//!   attempt. Paid generation and disk writes are never replayed
//!   automatically: the first attempt may already have been billed or
//!   applied. A refusal is final, and an unclassified failure asks for
//!   a person.
//! - **One request across its retries.** [`RequestTracker`] owns the
//!   key of one logical request. Automatic retries reuse that key and
//!   stop at the policy's attempt limit; a manual retry starts a new
//!   cycle with the same key; and [`RequestTracker::record_success`]
//!   accepts the first success only.
//!
//! The module is independent of `ProviderError` and of any transport.
//! Callers map their own errors onto [`FailureKind`]. The field rules,
//! the retry matrix and the planned integration points (Q07, Q08, E07,
//! R03, R05) are written down in `docs/fangcun/e40-idempotency.md`.

use std::fmt;

use sha2::{Digest, Sha256};

/// Domain separator hashed before every field, so a key can never equal
/// a digest computed for another purpose (upscale cache, manifest,
/// plugin digest, content digest).
const KEY_DOMAIN: &[u8] = b"tracedraw/idempotency-key/v1";

/// Longest accepted operation name, in characters after cleaning.
pub const MAX_OPERATION_CHARS: usize = 64;
/// Longest accepted model id, in characters after cleaning.
pub const MAX_MODEL_CHARS: usize = 128;
/// Longest accepted scope text, in characters after cleaning.
pub const MAX_SCOPE_CHARS: usize = 256;
/// Longest accepted parameter name, in characters after cleaning.
pub const MAX_PARAM_NAME_CHARS: usize = 64;
/// Longest accepted parameter value, in characters after cleaning.
pub const MAX_PARAM_VALUE_CHARS: usize = 1024;
/// Most parameter pairs one key may carry.
pub const MAX_PARAMS: usize = 32;

/// Default total number of automatic attempts in one cycle, the first
/// attempt included.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 3;
/// Default wait before the second automatic attempt, in seconds.
pub const DEFAULT_BASE_DELAY_SECS: u64 = 1;
/// Default upper bound for any single wait, in seconds.
pub const DEFAULT_MAX_DELAY_SECS: u64 = 30;

/// The 32-byte SHA-256 idempotency key of one logical request.
///
/// The hex form is what a request sends as `Idempotency-Key` and what a
/// job record stores. The key is an opaque request identity, not a
/// secret and not an authentication token.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IdempotencyKey([u8; 32]);

impl IdempotencyKey {
    /// The raw 32-byte digest.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The digest as 64 lower-case hexadecimal digits.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            out.push(HEX[usize::from(byte >> 4)] as char);
            out.push(HEX[usize::from(byte & 0x0f)] as char);
        }
        out
    }
}

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// The stable inputs a key is derived from.
///
/// Every text field is cleaned before hashing (see [`idempotency_key`]):
/// outer whitespace is dropped, runs of inner whitespace become one
/// ASCII space, and identifiers (operation, model, scope and parameter
/// names) are ASCII lower-cased. Never pass a key, a token or another
/// credential in any field: only the digest is stored, but a credential
/// has no business in a request identity at all.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyInput<'a> {
    /// What the request does, for example `"image.generate"` or
    /// `"edit.move"`. Required.
    pub operation: &'a str,
    /// The model the request targets, when one applies.
    pub model: Option<&'a str>,
    /// What the request is scoped to, for example the service base URL
    /// or the document and session id; `None` when the operation has no
    /// such scope.
    pub scope: Option<&'a str>,
    /// SHA-256 digest of any exact payload (image bytes, document
    /// snapshot, instruction text longer than [`MAX_PARAM_VALUE_CHARS`]),
    /// from [`content_digest`]. The payload itself is never stored in
    /// the key and its bytes are not normalised.
    pub content: Option<[u8; 32]>,
    /// Small request parameters as `(name, value)` pairs. Order is not
    /// significant; duplicate names after cleaning are refused; at most
    /// [`MAX_PARAMS`] pairs.
    pub params: &'a [(&'a str, &'a str)],
}

/// Why a key could not be derived.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyError {
    /// A required field is empty after cleaning. Holds the field name:
    /// `"operation"`, `"model"`, `"scope"` or `"parameter name"`.
    Empty(&'static str),
    /// A field is longer than its limit after cleaning. Holds the field
    /// name (`"operation"`, `"model"`, `"scope"`, `"parameter name"` or
    /// `"parameter value"`) and the limit in characters.
    TooLong(&'static str, usize),
    /// A field contains a control character other than whitespace (for
    /// example NUL, ESC or DEL). Holds the field name.
    ControlChar(&'static str),
    /// More than [`MAX_PARAMS`] parameters were given.
    TooManyParams,
    /// Two parameters share a name after cleaning.
    DuplicateParam,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Empty(field) => write!(f, "{field} is empty"),
            KeyError::TooLong(field, limit) => {
                write!(f, "{field} exceeds {limit} characters")
            }
            KeyError::ControlChar(field) => {
                write!(f, "{field} contains a control character")
            }
            KeyError::TooManyParams => write!(f, "more than {} parameters", MAX_PARAMS),
            KeyError::DuplicateParam => f.write_str("duplicate parameter name"),
        }
    }
}

impl std::error::Error for KeyError {}

/// SHA-256 of an exact payload, for [`KeyInput::content`].
///
/// The bytes are hashed as given: no whitespace, case or Unicode
/// normalisation. Two payloads that differ in one byte have different
/// digests.
pub fn content_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Derive the idempotency key of one logical request.
///
/// Cleaning of every text field, in this order:
/// 1. A control character other than whitespace (NUL, ESC, DEL and the
///    like) is refused with [`KeyError::ControlChar`].
/// 2. Leading and trailing whitespace is dropped and every run of inner
///    whitespace (spaces, tabs, newlines) becomes one ASCII space.
/// 3. `operation`, `model`, `scope` and parameter names are ASCII
///    lower-cased; parameter values keep their case.
/// 4. `operation`, a present `model`, a present `scope` and parameter
///    names must not be empty after cleaning, and each field is limited
///    to its `MAX_*_CHARS` length counted in characters after cleaning.
///    An empty parameter value is allowed.
/// 5. Parameter pairs are sorted by name, so the order they are passed
///    in does not change the key. Two pairs with the same name after
///    cleaning are refused with [`KeyError::DuplicateParam`].
///
/// The hash input starts with the fixed domain text, followed by
/// length-prefixed fields (`u64` big-endian length, then the UTF-8
/// bytes) in this order: operation, model, scope, content, parameter
/// count, then each parameter name and value in sorted order. A present
/// optional field or content is marked with a `1` byte and an absent
/// one with a `0` byte. Only the final digest is returned.
pub fn idempotency_key(input: &KeyInput<'_>) -> Result<IdempotencyKey, KeyError> {
    let operation = clean_field(
        "operation",
        input.operation,
        MAX_OPERATION_CHARS,
        true,
        true,
    )?;
    let model = match input.model {
        Some(raw) => Some(clean_field("model", raw, MAX_MODEL_CHARS, true, true)?),
        None => None,
    };
    let scope = match input.scope {
        Some(raw) => Some(clean_field("scope", raw, MAX_SCOPE_CHARS, true, true)?),
        None => None,
    };
    if input.params.len() > MAX_PARAMS {
        return Err(KeyError::TooManyParams);
    }
    let mut params: Vec<(String, String)> = Vec::with_capacity(input.params.len());
    for &(name, value) in input.params {
        let name = clean_field("parameter name", name, MAX_PARAM_NAME_CHARS, true, true)?;
        let value = clean_field(
            "parameter value",
            value,
            MAX_PARAM_VALUE_CHARS,
            false,
            false,
        )?;
        params.push((name, value));
    }
    params.sort();
    let mut previous: Option<&str> = None;
    for (name, _) in &params {
        if previous == Some(name.as_str()) {
            return Err(KeyError::DuplicateParam);
        }
        previous = Some(name.as_str());
    }

    let mut hash = Sha256::new();
    hash.update(KEY_DOMAIN);
    update_field(&mut hash, operation.as_bytes());
    update_optional(&mut hash, model.as_deref());
    update_optional(&mut hash, scope.as_deref());
    match &input.content {
        Some(digest) => {
            hash.update([1u8]);
            hash.update(digest);
        }
        None => hash.update([0u8]),
    }
    hash.update((params.len() as u64).to_be_bytes());
    for (name, value) in &params {
        update_field(&mut hash, name.as_bytes());
        update_field(&mut hash, value.as_bytes());
    }
    Ok(IdempotencyKey(hash.finalize().into()))
}

/// Hash one length-prefixed field, so two adjacent fields can never run
/// together into the same byte stream as one longer field.
fn update_field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn update_optional(hash: &mut Sha256, value: Option<&str>) {
    match value {
        Some(text) => {
            hash.update([1u8]);
            update_field(hash, text.as_bytes());
        }
        None => hash.update([0u8]),
    }
}

fn clean_field(
    field: &'static str,
    raw: &str,
    max: usize,
    lower: bool,
    required: bool,
) -> Result<String, KeyError> {
    let text = clean(field, raw, lower)?;
    if text.is_empty() && required {
        return Err(KeyError::Empty(field));
    }
    if text.chars().count() > max {
        return Err(KeyError::TooLong(field, max));
    }
    Ok(text)
}

fn clean(field: &'static str, raw: &str, lower: bool) -> Result<String, KeyError> {
    // Whitespace controls (tab, newline, carriage return) are legal and
    // collapse below; every other control character is refused.
    if raw.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Err(KeyError::ControlChar(field));
    }
    // split_whitespace drops outer whitespace and splits on every run of
    // inner whitespace, so joining the words with one space collapses it.
    let mut text = String::with_capacity(raw.len());
    for word in raw.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        if lower {
            text.push_str(&word.to_ascii_lowercase());
        } else {
            text.push_str(word);
        }
    }
    Ok(text)
}

/// What kind of request is being made; decides whether a failure may be
/// retried without asking the user.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RequestKind {
    /// A read-only lookup with no side effect: listing models, probing
    /// capabilities, reading a job's status.
    ReadOnly,
    /// An ordinary edit or plan request. Not billed per call and it
    /// changes nothing until the user applies the result locally.
    Edit,
    /// A per-call billed generation: image generation, enlargement.
    PaidGeneration,
    /// A write that persists something: saving a document, exporting a
    /// file, submitting a persistent remote job.
    LocalWrite,
}

/// What went wrong with one attempt, independent of any transport's
/// error type. See `docs/fangcun/e40-idempotency.md` for the mapping
/// from `ProviderError` and HTTP statuses.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FailureKind {
    /// No answer came in time; the request may have been received and
    /// processed. The outcome is unknown.
    Timeout,
    /// The connection failed: refused, reset, unreachable, TLS or DNS.
    Network,
    /// The service refused the request as too frequent (HTTP 429); it
    /// was not processed.
    RateLimited,
    /// The service failed or is unavailable (HTTP 5xx).
    ServiceError,
    /// A definite refusal or unusable answer: HTTP 4xx other than 408
    /// and 429, a malformed reply, unusable settings. Sending the request
    /// again unchanged fails the same way.
    Rejected,
    /// Anything that could not be classified; the outcome is unknown.
    Unknown,
}

impl FailureKind {
    /// Whether this failure may be retried automatically for a request
    /// of `kind`, before the attempt limit is considered.
    fn auto_retryable(self, kind: RequestKind) -> bool {
        match self {
            FailureKind::Rejected | FailureKind::Unknown => false,
            // A read-only lookup has no side effect, so a timeout is
            // safe to retry too.
            FailureKind::Timeout => kind == RequestKind::ReadOnly,
            // An edit is not billed per call: a refused, failed or
            // unsent request is retried. Paid generation and disk
            // writes are never replayed automatically here.
            FailureKind::Network | FailureKind::RateLimited | FailureKind::ServiceError => {
                matches!(kind, RequestKind::ReadOnly | RequestKind::Edit)
            }
        }
    }
}

/// What to do after a failed attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryDecision {
    /// Send the same request again automatically after `delay_secs`
    /// seconds, reusing the same idempotency key.
    Auto { delay_secs: u64 },
    /// Do not replay automatically. A person may retry by hand with the
    /// same key: the first attempt may already have been billed or
    /// applied, or the automatic attempts are used up.
    Manual,
    /// Do not retry. The failure is final for this request as sent;
    /// change the request or its settings before trying again.
    Final,
}

/// Attempt limit and backoff shared by one logical request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryPolicy {
    /// Total automatic attempts allowed in one cycle, the first attempt
    /// included. Zero or one disables automatic retries.
    pub max_attempts: u32,
    /// Wait after the first failed attempt, in seconds; doubles after
    /// each further failed attempt.
    pub base_delay_secs: u64,
    /// Largest wait any single backoff may reach, in seconds.
    pub max_delay_secs: u64,
}

impl RetryPolicy {
    /// Three automatic attempts in all, with waits of 1 s and then 2 s,
    /// capped at 30 s.
    pub const DEFAULT: RetryPolicy = RetryPolicy {
        max_attempts: DEFAULT_MAX_ATTEMPTS,
        base_delay_secs: DEFAULT_BASE_DELAY_SECS,
        max_delay_secs: DEFAULT_MAX_DELAY_SECS,
    };

    /// The wait before the next automatic attempt after `attempts_done`
    /// attempts have failed (1 after the first failure).
    ///
    /// The wait is `base_delay_secs * 2^(attempts_done - 1)`, then capped
    /// at `max_delay_secs`. Zero attempts give 0. Arithmetic saturates,
    /// so any attempt count and any base are safe.
    pub fn backoff_secs(&self, attempts_done: u32) -> u64 {
        // The exponent stays below 64, so the shift never overflows.
        let exponent = attempts_done.saturating_sub(1).min(63);
        let factor = 1u64 << exponent;
        self.base_delay_secs
            .saturating_mul(factor)
            .min(self.max_delay_secs)
    }

    /// What to do after `attempts_done` attempts (at least 1) ended with
    /// `failure` for a request of `kind`.
    ///
    /// A [`FailureKind::Rejected`] failure is always
    /// [`RetryDecision::Final`]. Otherwise a failure that
    /// [`RequestKind`] never replays automatically, or one that arrives
    /// after `max_attempts` attempts, gives [`RetryDecision::Manual`];
    /// everything else is [`RetryDecision::Auto`] with the backoff for
    /// the attempts made so far.
    pub fn decide(
        &self,
        kind: RequestKind,
        failure: FailureKind,
        attempts_done: u32,
    ) -> RetryDecision {
        if failure == FailureKind::Rejected {
            return RetryDecision::Final;
        }
        let done = attempts_done.max(1);
        if !failure.auto_retryable(kind) || done >= self.max_attempts {
            return RetryDecision::Manual;
        }
        RetryDecision::Auto {
            delay_secs: self.backoff_secs(done),
        }
    }
}

/// Where a [`RequestTracker`] stands between attempts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Gate {
    /// An attempt may begin: the first one, or one the policy allowed
    /// automatically.
    Open,
    /// The policy asks for a person; only [`RequestTracker::manual_retry`]
    /// may begin the next attempt.
    ManualOnly,
    /// A final failure arrived; no further attempt may begin.
    Closed,
    /// A success was recorded; no further attempt may begin.
    Succeeded,
}

/// One logical request followed from its first attempt to its single
/// recorded success.
///
/// The tracker owns the idempotency key: the first attempt, every
/// automatic retry allowed by [`RetryPolicy::decide`] and every manual
/// retry reuse the same key. Automatic attempts stop at
/// `policy.max_attempts`; a manual retry starts a new cycle with the
/// same key and a fresh automatic budget. Only the first success is
/// accepted, so a late duplicate answer neither starts a new attempt
/// nor replaces the result already recorded.
#[derive(Clone, Debug)]
pub struct RequestTracker {
    key: IdempotencyKey,
    kind: RequestKind,
    policy: RetryPolicy,
    attempts: u32,
    gate: Gate,
}

impl RequestTracker {
    /// Start tracking `key` (from [`idempotency_key`]) for a request of
    /// `kind` under `policy`.
    pub fn new(key: IdempotencyKey, kind: RequestKind, policy: RetryPolicy) -> Self {
        Self {
            key,
            kind,
            policy,
            attempts: 0,
            gate: Gate::Open,
        }
    }

    /// The key every attempt of this request carries.
    pub fn key(&self) -> IdempotencyKey {
        self.key
    }

    /// The key as 64 lower-case hexadecimal digits, ready to send as
    /// the `Idempotency-Key` header or to store with a request record.
    pub fn key_hex(&self) -> String {
        self.key.to_hex()
    }

    /// What kind of request this is.
    pub fn kind(&self) -> RequestKind {
        self.kind
    }

    /// Attempts begun in the current retry cycle; a manual retry resets
    /// the count to one.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Whether a success has been recorded.
    pub fn succeeded(&self) -> bool {
        self.gate == Gate::Succeeded
    }

    /// Whether only a manual retry may begin the next attempt.
    pub fn awaiting_manual(&self) -> bool {
        self.gate == Gate::ManualOnly
    }

    /// Record that an attempt is starting and return its number in the
    /// current cycle (1 for the first attempt).
    ///
    /// Returns `None` when no attempt may begin: a success was already
    /// recorded, the failure was final, or a manual retry has to unlock
    /// the tracker first. Call this again after [`RetryDecision::Auto`]
    /// for an automatic retry; it can never exceed `policy.max_attempts`.
    pub fn begin_attempt(&mut self) -> Option<u32> {
        if self.gate != Gate::Open {
            return None;
        }
        self.attempts = self.attempts.saturating_add(1);
        Some(self.attempts)
    }

    /// Record a failed attempt and return what to do next.
    ///
    /// Without an attempt begun since the last decision the failure
    /// counts as one attempt. A failure reported while the tracker is
    /// not open changes nothing: a success, a final failure or an
    /// already pending manual retry stays as it is.
    pub fn on_failure(&mut self, failure: FailureKind) -> RetryDecision {
        if self.gate != Gate::Open {
            return match self.gate {
                Gate::ManualOnly => RetryDecision::Manual,
                _ => RetryDecision::Final,
            };
        }
        let done = self.attempts.max(1);
        self.attempts = done;
        let decision = self.policy.decide(self.kind, failure, done);
        self.gate = match decision {
            RetryDecision::Auto { .. } => Gate::Open,
            RetryDecision::Manual => Gate::ManualOnly,
            RetryDecision::Final => Gate::Closed,
        };
        decision
    }

    /// Retry by hand after a decision that was not automatic. Starts a
    /// new cycle with the same key and a fresh automatic attempt budget,
    /// and returns the new attempt number (always 1).
    ///
    /// Returns `None` unless the tracker is waiting for a person: no
    /// failure yet, already succeeded, or the failure was final. After
    /// a final failure, build a new tracker with the same key once the
    /// request or its settings have been changed.
    pub fn manual_retry(&mut self) -> Option<u32> {
        if self.gate != Gate::ManualOnly {
            return None;
        }
        self.attempts = 1;
        self.gate = Gate::Open;
        Some(1)
    }

    /// Record the success of the request. Returns `true` only for the
    /// first success; every later report for the same key returns
    /// `false` and changes nothing, so the result is applied once.
    pub fn record_success(&mut self) -> bool {
        if self.gate == Gate::Succeeded {
            return false;
        }
        self.gate = Gate::Succeeded;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_input<'a>(params: &'a [(&'a str, &'a str)]) -> KeyInput<'a> {
        KeyInput {
            operation: "image.generate",
            model: Some("img-v1"),
            scope: Some("https://api.example.test"),
            content: Some(content_digest(b"a red circle on white")),
            params,
        }
    }

    fn hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    #[test]
    fn a_documented_input_has_a_fixed_key() {
        let params = [
            ("size", "1024 x 1024"),
            ("count", "2"),
            ("transparent", "false"),
        ];
        let key = idempotency_key(&base_input(&params)).expect("valid input");
        assert_eq!(
            key.to_hex(),
            "d5c254264c1cd7ed2f14b934ffb6c750aa4dadf99b0a3a1954c1bb28bae3e82b"
        );
        assert_eq!(key.to_string(), key.to_hex());
        assert_eq!(hex(key.as_bytes()), key.to_hex());

        // The same request with noise: different order, case, padding
        // and whitespace inside a value still gives the same key.
        let noisy = [
            (" Transparent ", " false "),
            ("SIZE", "1024   x\t1024"),
            ("count", " 2 "),
        ];
        let noisy_input = KeyInput {
            operation: "  Image.Generate ",
            model: Some(" IMG-V1 "),
            scope: Some("HTTPS://API.EXAMPLE.TEST"),
            content: Some(content_digest(b"a red circle on white")),
            params: &noisy,
        };
        assert_eq!(idempotency_key(&noisy_input).expect("valid input"), key);
    }

    #[test]
    fn a_minimal_input_has_a_fixed_key() {
        let params = [("dx_mm", "3"), ("dy_mm", "0")];
        let input = KeyInput {
            operation: "edit.move",
            params: &params,
            ..KeyInput::default()
        };
        let key = idempotency_key(&input).expect("valid input");
        assert_eq!(
            key.to_hex(),
            "73828d1bebe6244e6df3f8d7b0a52982810c566692045d28485970bf28d55330"
        );
    }

    #[test]
    fn parameter_order_and_whitespace_do_not_change_the_key() {
        let one = [
            ("size", "1024 x 1024"),
            ("count", "2"),
            ("transparent", "false"),
        ];
        let two = [
            ("count", "2"),
            (" transparent ", "false"),
            ("size", "1024   x\t1024"),
        ];
        let first = idempotency_key(&base_input(&one)).expect("valid input");
        let second = idempotency_key(&base_input(&two)).expect("valid input");
        assert_eq!(first, second);

        let padded = KeyInput {
            operation: "  Image.Generate\t",
            model: Some(" IMG-V1 "),
            scope: Some(" https://api.example.test "),
            content: Some(content_digest(b"a red circle on white")),
            params: &two,
        };
        assert_eq!(idempotency_key(&padded).expect("valid input"), first);

        // An empty value and a whitespace-only value clean to the same
        // empty value.
        let padded_value = [("flag", "   ")];
        let empty_value = [("flag", "")];
        let with_padding = KeyInput {
            operation: "probe",
            params: &padded_value,
            ..KeyInput::default()
        };
        let plain = KeyInput {
            operation: "probe",
            params: &empty_value,
            ..KeyInput::default()
        };
        assert_eq!(
            idempotency_key(&with_padding).expect("valid input"),
            idempotency_key(&plain).expect("valid input")
        );
    }

    #[test]
    fn parameter_value_case_still_changes_the_key() {
        let lower = [("mode", "fast")];
        let upper = [("mode", "Fast")];
        let first = KeyInput {
            operation: "probe",
            params: &lower,
            ..KeyInput::default()
        };
        let second = KeyInput {
            operation: "probe",
            params: &upper,
            ..KeyInput::default()
        };
        assert_ne!(
            idempotency_key(&first).expect("valid input"),
            idempotency_key(&second).expect("valid input")
        );
    }

    #[test]
    fn any_change_of_meaning_changes_the_key() {
        let digest = content_digest(b"a red circle");
        let base_params = [("size", "1024 x 1024"), ("count", "2")];
        let other_params = [("size", "1024 x 1024"), ("count", "3")];
        let renamed_params = [("size", "1024 x 1024"), ("n", "2")];
        let extra_params = [
            ("size", "1024 x 1024"),
            ("count", "2"),
            ("transparent", "false"),
        ];
        let one_param = [("size", "1024 x 1024")];
        let base = idempotency_key(&KeyInput {
            operation: "image.generate",
            model: Some("img-v1"),
            scope: Some("svc-a"),
            content: Some(digest),
            params: &base_params,
        })
        .expect("valid input");

        let changed: [(&str, KeyInput<'_>); 12] = [
            (
                "operation",
                KeyInput {
                    operation: "image.edit",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "operation suffix",
                KeyInput {
                    operation: "image.generate2",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "model",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v2"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "missing model",
                KeyInput {
                    operation: "image.generate",
                    model: None,
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "scope",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-b"),
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "missing scope",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: None,
                    content: Some(digest),
                    params: &base_params,
                },
            ),
            (
                "content",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(content_digest(b"a blue circle")),
                    params: &base_params,
                },
            ),
            (
                "missing content",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: None,
                    params: &base_params,
                },
            ),
            (
                "parameter value",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &other_params,
                },
            ),
            (
                "parameter name",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &renamed_params,
                },
            ),
            (
                "extra parameter",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &extra_params,
                },
            ),
            (
                "missing parameter",
                KeyInput {
                    operation: "image.generate",
                    model: Some("img-v1"),
                    scope: Some("svc-a"),
                    content: Some(digest),
                    params: &one_param,
                },
            ),
        ];
        for (label, input) in changed {
            let key = idempotency_key(&input).expect("valid input");
            assert_ne!(key, base, "{label} must change the key");
        }
    }

    #[test]
    fn length_prefixes_keep_field_boundaries_apart() {
        let split = [("a", "bc")];
        let joined = [("ab", "c")];
        let first = KeyInput {
            operation: "probe",
            params: &split,
            ..KeyInput::default()
        };
        let second = KeyInput {
            operation: "probe",
            params: &joined,
            ..KeyInput::default()
        };
        assert_ne!(
            idempotency_key(&first).expect("valid input"),
            idempotency_key(&second).expect("valid input")
        );

        let left = KeyInput {
            operation: "ab",
            model: Some("c"),
            ..KeyInput::default()
        };
        let right = KeyInput {
            operation: "a",
            model: Some("bc"),
            ..KeyInput::default()
        };
        assert_ne!(
            idempotency_key(&left).expect("valid input"),
            idempotency_key(&right).expect("valid input")
        );

        let as_model = KeyInput {
            operation: "probe",
            model: Some("x"),
            ..KeyInput::default()
        };
        let as_scope = KeyInput {
            operation: "probe",
            scope: Some("x"),
            ..KeyInput::default()
        };
        assert_ne!(
            idempotency_key(&as_model).expect("valid input"),
            idempotency_key(&as_scope).expect("valid input")
        );
    }

    #[test]
    fn the_key_is_a_digest_and_never_the_input_text() {
        let params = [
            ("prompt", "a private sentence that must not appear"),
            ("credential", "demo-value-123"),
        ];
        let digest = content_digest(b"the whole document body");
        let input = KeyInput {
            operation: "probe",
            content: Some(digest),
            params: &params,
            ..KeyInput::default()
        };
        let key = idempotency_key(&input).expect("valid input");
        let text = key.to_hex();
        assert_eq!(text.len(), 64);
        assert!(text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert!(!text.contains("private"));
        assert!(!text.contains("demo-value-123"));
        // The key is not the bare content digest.
        assert_ne!(key.as_bytes(), &digest);
    }

    #[test]
    fn content_digest_is_sha256_of_the_exact_bytes() {
        assert_eq!(
            hex(&content_digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&content_digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&content_digest(b"a red circle on white")),
            "8f73bcb82205def127868634531678ea12e34085adc69afc094d958bd3abb5c5"
        );
        // Exact bytes: whitespace runs and case are not normalised.
        assert_ne!(content_digest(b"a b"), content_digest(b"a  b"));
        assert_ne!(content_digest(b"Hello"), content_digest(b"hello"));
    }

    #[test]
    fn empty_and_control_fields_are_refused() {
        let base = KeyInput::default();
        assert_eq!(idempotency_key(&base), Err(KeyError::Empty("operation")));
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: " \t\n ",
                ..base
            }),
            Err(KeyError::Empty("operation"))
        );
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                model: Some("  "),
                ..base
            }),
            Err(KeyError::Empty("model"))
        );
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                scope: Some(""),
                ..base
            }),
            Err(KeyError::Empty("scope"))
        );
        let empty_name = [("  ", "value")];
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &empty_name,
                ..base
            }),
            Err(KeyError::Empty("parameter name"))
        );
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit\0x",
                ..base
            }),
            Err(KeyError::ControlChar("operation"))
        );
        let escape = [("value", "a\u{1b}b")];
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &escape,
                ..base
            }),
            Err(KeyError::ControlChar("parameter value"))
        );
    }

    #[test]
    fn length_limits_are_counted_in_characters_after_cleaning() {
        let operation_at_limit = "a".repeat(MAX_OPERATION_CHARS);
        let operation_too_long = "a".repeat(MAX_OPERATION_CHARS + 1);
        assert!(idempotency_key(&KeyInput {
            operation: operation_at_limit.as_str(),
            ..KeyInput::default()
        })
        .is_ok());
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: operation_too_long.as_str(),
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("operation", MAX_OPERATION_CHARS))
        );
        // Outer whitespace does not count toward the limit.
        let padded = format!("  {}  ", "a".repeat(MAX_OPERATION_CHARS));
        assert!(idempotency_key(&KeyInput {
            operation: padded.as_str(),
            ..KeyInput::default()
        })
        .is_ok());
        // Multi-byte characters count as one character each.
        let wide = "图".repeat(MAX_OPERATION_CHARS);
        assert!(idempotency_key(&KeyInput {
            operation: wide.as_str(),
            ..KeyInput::default()
        })
        .is_ok());
        let wide_too_long = "图".repeat(MAX_OPERATION_CHARS + 1);
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: wide_too_long.as_str(),
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("operation", MAX_OPERATION_CHARS))
        );

        let long_model = "m".repeat(MAX_MODEL_CHARS + 1);
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                model: Some(long_model.as_str()),
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("model", MAX_MODEL_CHARS))
        );
        let long_scope = "s".repeat(MAX_SCOPE_CHARS + 1);
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                scope: Some(long_scope.as_str()),
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("scope", MAX_SCOPE_CHARS))
        );
        let long_name = "n".repeat(MAX_PARAM_NAME_CHARS + 1);
        let long_name_params = [(long_name.as_str(), "v")];
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &long_name_params,
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("parameter name", MAX_PARAM_NAME_CHARS))
        );

        let value_at_limit = "v".repeat(MAX_PARAM_VALUE_CHARS);
        let value_too_long = "v".repeat(MAX_PARAM_VALUE_CHARS + 1);
        let at_limit = [("text", value_at_limit.as_str())];
        assert!(idempotency_key(&KeyInput {
            operation: "edit",
            params: &at_limit,
            ..KeyInput::default()
        })
        .is_ok());
        let too_long = [("text", value_too_long.as_str())];
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &too_long,
                ..KeyInput::default()
            }),
            Err(KeyError::TooLong("parameter value", MAX_PARAM_VALUE_CHARS))
        );
    }

    #[test]
    fn parameter_count_and_duplicates_are_refused() {
        let names: Vec<String> = (0..=MAX_PARAMS).map(|i| format!("p{i}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "1")).collect();
        assert_eq!(pairs.len(), MAX_PARAMS + 1);
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &pairs,
                ..KeyInput::default()
            }),
            Err(KeyError::TooManyParams)
        );
        assert!(idempotency_key(&KeyInput {
            operation: "edit",
            params: &pairs[..MAX_PARAMS],
            ..KeyInput::default()
        })
        .is_ok());

        let duplicates = [("Size", "10"), (" size ", "20")];
        assert_eq!(
            idempotency_key(&KeyInput {
                operation: "edit",
                params: &duplicates,
                ..KeyInput::default()
            }),
            Err(KeyError::DuplicateParam)
        );
    }

    #[test]
    fn key_errors_explain_themselves() {
        assert_eq!(
            KeyError::Empty("operation").to_string(),
            "operation is empty"
        );
        assert_eq!(
            KeyError::TooLong("model", MAX_MODEL_CHARS).to_string(),
            format!("model exceeds {} characters", MAX_MODEL_CHARS)
        );
        assert_eq!(
            KeyError::ControlChar("scope").to_string(),
            "scope contains a control character"
        );
        assert_eq!(
            KeyError::TooManyParams.to_string(),
            format!("more than {} parameters", MAX_PARAMS)
        );
        assert_eq!(
            KeyError::DuplicateParam.to_string(),
            "duplicate parameter name"
        );
    }

    #[test]
    fn the_retry_matrix_matches_the_documented_table() {
        use FailureKind::{Network, RateLimited, Rejected, ServiceError, Timeout, Unknown};
        use RequestKind::{Edit, LocalWrite, PaidGeneration, ReadOnly};

        let failures = [
            Timeout,
            Network,
            RateLimited,
            ServiceError,
            Rejected,
            Unknown,
        ];
        let auto = RetryDecision::Auto { delay_secs: 1 };
        let manual = RetryDecision::Manual;
        let stop = RetryDecision::Final;
        let expected: [(RequestKind, [RetryDecision; 6]); 4] = [
            (ReadOnly, [auto, auto, auto, auto, stop, manual]),
            (Edit, [manual, auto, auto, auto, stop, manual]),
            (
                PaidGeneration,
                [manual, manual, manual, manual, stop, manual],
            ),
            (LocalWrite, [manual, manual, manual, manual, stop, manual]),
        ];
        for (kind, row) in expected {
            for (failure, want) in failures.iter().zip(row) {
                let got = RetryPolicy::DEFAULT.decide(kind, *failure, 1);
                assert_eq!(got, want, "{kind:?} after {failure:?}");
            }
        }
    }

    #[test]
    fn read_only_lookups_retry_timeouts_automatically() {
        let decision = RetryPolicy::DEFAULT.decide(RequestKind::ReadOnly, FailureKind::Timeout, 1);
        assert_eq!(decision, RetryDecision::Auto { delay_secs: 1 });
    }

    #[test]
    fn a_timed_out_edit_is_not_replayed_automatically() {
        let policy = RetryPolicy::DEFAULT;
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::Timeout, 1),
            RetryDecision::Manual
        );
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::Network, 1),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::RateLimited, 1),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::ServiceError, 1),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::Rejected, 1),
            RetryDecision::Final
        );
        assert_eq!(
            policy.decide(RequestKind::Edit, FailureKind::Unknown, 1),
            RetryDecision::Manual
        );
    }

    #[test]
    fn paid_generation_is_never_retried_automatically() {
        let policy = RetryPolicy::DEFAULT;
        for failure in [
            FailureKind::Timeout,
            FailureKind::Network,
            FailureKind::RateLimited,
            FailureKind::ServiceError,
            FailureKind::Unknown,
        ] {
            for attempts_done in 0..=5 {
                assert_eq!(
                    policy.decide(RequestKind::PaidGeneration, failure, attempts_done),
                    RetryDecision::Manual,
                    "{failure:?} after {attempts_done} attempts"
                );
            }
        }
        assert_eq!(
            policy.decide(RequestKind::PaidGeneration, FailureKind::Rejected, 1),
            RetryDecision::Final
        );
    }

    #[test]
    fn disk_writes_are_never_retried_automatically() {
        let policy = RetryPolicy::DEFAULT;
        for failure in [
            FailureKind::Timeout,
            FailureKind::Network,
            FailureKind::RateLimited,
            FailureKind::ServiceError,
            FailureKind::Unknown,
        ] {
            for attempts_done in 0..=5 {
                assert_eq!(
                    policy.decide(RequestKind::LocalWrite, failure, attempts_done),
                    RetryDecision::Manual,
                    "{failure:?} after {attempts_done} attempts"
                );
            }
        }
        assert_eq!(
            policy.decide(RequestKind::LocalWrite, FailureKind::Rejected, 1),
            RetryDecision::Final
        );
    }

    #[test]
    fn automatic_attempts_stop_at_the_limit() {
        let policy = RetryPolicy::DEFAULT;
        let kind = RequestKind::ReadOnly;
        let failure = FailureKind::ServiceError;
        assert_eq!(
            policy.decide(kind, failure, 1),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(
            policy.decide(kind, failure, 2),
            RetryDecision::Auto { delay_secs: 2 }
        );
        assert_eq!(policy.decide(kind, failure, 3), RetryDecision::Manual);
        assert_eq!(policy.decide(kind, failure, 4), RetryDecision::Manual);

        // A missing count is treated as one failed attempt.
        assert_eq!(
            policy.decide(kind, failure, 0),
            RetryDecision::Auto { delay_secs: 1 }
        );

        // Zero or one attempt in all disables automatic retries.
        for max_attempts in [0, 1] {
            let strict = RetryPolicy {
                max_attempts,
                ..RetryPolicy::DEFAULT
            };
            assert_eq!(strict.decide(kind, failure, 1), RetryDecision::Manual);
        }
    }

    #[test]
    fn backoff_doubles_from_the_base_and_stops_at_the_cap() {
        let policy = RetryPolicy::DEFAULT;
        assert_eq!(policy.backoff_secs(0), 1);
        assert_eq!(policy.backoff_secs(1), 1);
        assert_eq!(policy.backoff_secs(2), 2);
        assert_eq!(policy.backoff_secs(3), 4);
        assert_eq!(policy.backoff_secs(4), 8);
        assert_eq!(policy.backoff_secs(5), 16);
        assert_eq!(policy.backoff_secs(6), 30);
        assert_eq!(policy.backoff_secs(7), 30);
        assert_eq!(policy.backoff_secs(100), 30);
        assert_eq!(policy.backoff_secs(u32::MAX), 30);

        let wide = RetryPolicy {
            max_attempts: 10,
            base_delay_secs: 2,
            max_delay_secs: 30,
        };
        assert_eq!(wide.backoff_secs(1), 2);
        assert_eq!(wide.backoff_secs(2), 4);
        assert_eq!(wide.backoff_secs(3), 8);
        assert_eq!(wide.backoff_secs(4), 16);
        assert_eq!(wide.backoff_secs(5), 30);

        // Huge bases and attempt counts saturate without overflowing.
        let overflow = RetryPolicy {
            max_attempts: u32::MAX,
            base_delay_secs: u64::MAX,
            max_delay_secs: u64::MAX,
        };
        assert_eq!(overflow.backoff_secs(64), u64::MAX);
        assert_eq!(overflow.backoff_secs(u32::MAX), u64::MAX);
        let capped = RetryPolicy {
            max_attempts: u32::MAX,
            base_delay_secs: u64::MAX,
            max_delay_secs: 60,
        };
        assert_eq!(capped.backoff_secs(2), 60);
    }

    #[test]
    fn retries_reuse_the_same_key_and_record_success_once() {
        let params = [("dx_mm", "3"), ("dy_mm", "0")];
        let key = idempotency_key(&KeyInput {
            operation: "edit.move",
            scope: Some("doc-1/page-1"),
            params: &params,
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker = RequestTracker::new(key, RequestKind::Edit, RetryPolicy::DEFAULT);
        assert_eq!(tracker.kind(), RequestKind::Edit);
        assert_eq!(tracker.key(), key);
        assert_eq!(tracker.key_hex(), key.to_hex());

        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::Network),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(tracker.key(), key);
        assert_eq!(tracker.begin_attempt(), Some(2));
        assert_eq!(
            tracker.on_failure(FailureKind::RateLimited),
            RetryDecision::Auto { delay_secs: 2 }
        );
        assert_eq!(tracker.key_hex(), key.to_hex());
        assert_eq!(tracker.begin_attempt(), Some(3));
        assert_eq!(tracker.attempts(), 3);

        // The success is recorded once; a duplicate report is ignored.
        assert!(tracker.record_success());
        assert!(tracker.succeeded());
        assert!(!tracker.record_success());
        assert_eq!(tracker.key(), key);
        // Nothing may follow a success.
        assert_eq!(tracker.begin_attempt(), None);
        assert_eq!(tracker.manual_retry(), None);
        assert_eq!(
            tracker.on_failure(FailureKind::Network),
            RetryDecision::Final
        );
        assert!(tracker.succeeded());
    }

    #[test]
    fn automatic_attempts_cannot_exceed_the_limit() {
        let key = idempotency_key(&KeyInput {
            operation: "models.list",
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker = RequestTracker::new(key, RequestKind::ReadOnly, RetryPolicy::DEFAULT);
        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(tracker.begin_attempt(), Some(2));
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Auto { delay_secs: 2 }
        );
        assert_eq!(tracker.begin_attempt(), Some(3));
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Manual
        );
        assert!(tracker.awaiting_manual());
        assert_eq!(tracker.attempts(), 3);

        // No further automatic attempt may begin.
        assert_eq!(tracker.begin_attempt(), None);
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Manual
        );
        assert_eq!(tracker.attempts(), 3);
        assert!(!tracker.succeeded());
        // A late success is still accepted, once.
        assert!(tracker.record_success());
        assert!(!tracker.record_success());
        assert!(tracker.succeeded());
        assert!(!tracker.awaiting_manual());
    }

    #[test]
    fn a_paid_timeout_is_not_retried_automatically() {
        let key = idempotency_key(&KeyInput {
            operation: "image.generate",
            model: Some("img-v1"),
            content: Some(content_digest(b"a red circle")),
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker =
            RequestTracker::new(key, RequestKind::PaidGeneration, RetryPolicy::DEFAULT);
        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Manual
        );
        assert!(tracker.awaiting_manual());
        assert_eq!(tracker.begin_attempt(), None);
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Manual
        );

        // A late success of the first attempt is still recorded, once.
        assert!(tracker.record_success());
        assert!(!tracker.record_success());
        assert!(tracker.succeeded());
        assert!(!tracker.awaiting_manual());
        assert_eq!(tracker.key(), key);
    }

    #[test]
    fn a_manual_retry_restarts_the_cycle_with_the_same_key() {
        let key = idempotency_key(&KeyInput {
            operation: "image.generate",
            model: Some("img-v1"),
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker =
            RequestTracker::new(key, RequestKind::PaidGeneration, RetryPolicy::DEFAULT);
        // Nothing failed yet: a manual retry is not offered.
        assert_eq!(tracker.manual_retry(), None);
        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::ServiceError),
            RetryDecision::Manual
        );
        assert_eq!(tracker.begin_attempt(), None);

        assert_eq!(tracker.manual_retry(), Some(1));
        assert_eq!(tracker.attempts(), 1);
        assert_eq!(tracker.key(), key);
        assert!(!tracker.awaiting_manual());

        // The manual attempt fails again: still manual only.
        assert_eq!(
            tracker.on_failure(FailureKind::Network),
            RetryDecision::Manual
        );
        assert_eq!(tracker.manual_retry(), Some(1));
        assert_eq!(tracker.key_hex(), key.to_hex());
        assert!(tracker.record_success());
        assert!(!tracker.record_success());
        assert_eq!(tracker.manual_retry(), None);
        assert_eq!(tracker.begin_attempt(), None);
    }

    #[test]
    fn a_manual_retry_on_an_edit_gets_a_fresh_automatic_budget() {
        let key = idempotency_key(&KeyInput {
            operation: "edit.move",
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker = RequestTracker::new(key, RequestKind::Edit, RetryPolicy::DEFAULT);
        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::Timeout),
            RetryDecision::Manual
        );
        assert_eq!(tracker.manual_retry(), Some(1));
        assert_eq!(tracker.attempts(), 1);

        // The manually started attempt may fail over to automatic retries.
        assert_eq!(
            tracker.on_failure(FailureKind::Network),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(tracker.begin_attempt(), Some(2));
        assert_eq!(tracker.key(), key);
    }

    #[test]
    fn a_final_failure_closes_the_tracker() {
        let key = idempotency_key(&KeyInput {
            operation: "edit.move",
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker = RequestTracker::new(key, RequestKind::Edit, RetryPolicy::DEFAULT);
        assert_eq!(tracker.begin_attempt(), Some(1));
        assert_eq!(
            tracker.on_failure(FailureKind::Rejected),
            RetryDecision::Final
        );
        assert_eq!(tracker.begin_attempt(), None);
        assert_eq!(tracker.manual_retry(), None);
        assert_eq!(
            tracker.on_failure(FailureKind::Rejected),
            RetryDecision::Final
        );
        assert!(!tracker.awaiting_manual());
        assert!(!tracker.succeeded());

        // After changing settings, a new tracker with the same key starts
        // a new cycle.
        let mut again = RequestTracker::new(tracker.key(), RequestKind::Edit, RetryPolicy::DEFAULT);
        assert_eq!(again.key(), key);
        assert_eq!(again.begin_attempt(), Some(1));
    }

    #[test]
    fn a_failure_without_a_begun_attempt_counts_as_one() {
        let key = idempotency_key(&KeyInput {
            operation: "models.list",
            ..KeyInput::default()
        })
        .expect("valid input");
        let mut tracker = RequestTracker::new(key, RequestKind::ReadOnly, RetryPolicy::DEFAULT);
        assert_eq!(
            tracker.on_failure(FailureKind::Network),
            RetryDecision::Auto { delay_secs: 1 }
        );
        assert_eq!(tracker.attempts(), 1);
        assert_eq!(tracker.begin_attempt(), Some(2));
    }
}
