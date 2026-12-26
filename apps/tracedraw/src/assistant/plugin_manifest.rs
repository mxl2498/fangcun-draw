//! Plugin manifest format and offline validation (E23, schema 1).
//!
//! A plugin ships a small JSON manifest that says who it is and what it
//! may ask the host to do. The manifest is read and checked offline,
//! with no network access: the digest is a SHA-256 of the manifest's
//! canonical body and only seals the text, it never runs or loads code.
//!
//! Fields of schema 1:
//! - `schema`: always `1`; any other value is a version mismatch.
//! - `name`: a lower-case plugin identifier (`[a-z][a-z0-9_-]{0,63}`).
//! - `version`: `MAJOR.MINOR.PATCH`, three decimal numbers without
//!   leading zeros (each fits a `u32`).
//! - `entry`: a safe relative path (segments of `[A-Za-z0-9._-]`, no
//!   empty segment, no leading dot in a segment); absolute paths, drive
//!   prefixes, `~` and `.` / `..` segments are refused.
//! - `permissions`: the permissions the plugin declares, from
//!   [`Permission::ALL`]; order is not significant and duplicates are
//!   refused.
//! - `description`: optional non-empty text, up to
//!   [`MAX_DESCRIPTION_CHARS`] characters and no control characters.
//! - `digest`: `sha256:<64 lowercase hex>` over the canonical body.
//!
//! Unknown fields, missing fields, wrong types and malformed values are
//! each refused with their own [`PluginError`]. The canonical body sorts
//! object keys by UTF-8 bytes, keeps permission names in their sorted
//! order, omits an absent `description` and excludes `digest` itself, so
//! key order, whitespace and `null` for an absent description do not
//! change the digest while any declared value does.
//!
//! Permissions map onto the assistant's tool contract
//! ([`super::tool_registry`]): `local_read` covers read-only tools,
//! `local_edit` covers layout draft tools, and `paid`, `outbound` and
//! `write_disk` are the user grants a tool may need. [`PluginManifest`]
//! exposes the declared grants as a ceiling; the E24 gate intersects
//! that ceiling with the user's grants ([`PluginManifest::effective_grants`])
//! before a tool call is authorized.

use std::fmt;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::tool_registry::{Grant, Grants, Tool, ToolClass};

/// The only manifest schema this build understands.
pub const SCHEMA_VERSION: u64 = 1;
/// Longest accepted plugin name, in bytes.
pub const MAX_NAME_LEN: usize = 64;
/// Longest accepted version text, in bytes.
pub const MAX_VERSION_LEN: usize = 32;
/// Longest accepted entry path, in bytes.
pub const MAX_ENTRY_LEN: usize = 128;
/// Longest accepted description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 200;

/// Prefix of the digest value.
pub const DIGEST_PREFIX: &str = "sha256:";
/// Number of hexadecimal digits in a digest.
pub const DIGEST_HEX_LEN: usize = 64;

/// Fields a schema 1 manifest may carry; anything else is unknown.
const ALLOWED_FIELDS: [&str; 7] = [
    "schema",
    "name",
    "version",
    "entry",
    "permissions",
    "description",
    "digest",
];

/// A plugin's declared permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Read the drawing or brief, changing nothing.
    LocalRead,
    /// Work on a layout draft, committed only after the user confirms.
    LocalEdit,
    /// Use a paid image service.
    Paid,
    /// Send assets out of the machine.
    Outbound,
    /// Write exported files to disk.
    WriteDisk,
}

impl Permission {
    /// Every permission a manifest may declare.
    pub const ALL: [Permission; 5] = [
        Permission::LocalRead,
        Permission::LocalEdit,
        Permission::Paid,
        Permission::Outbound,
        Permission::WriteDisk,
    ];

    /// The permission's name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Permission::LocalRead => "local_read",
            Permission::LocalEdit => "local_edit",
            Permission::Paid => "paid",
            Permission::Outbound => "outbound",
            Permission::WriteDisk => "write_disk",
        }
    }

    /// The permission named `name`, if it is one of the declared ones.
    pub fn parse(name: &str) -> Option<Permission> {
        Permission::ALL
            .into_iter()
            .find(|permission| permission.name() == name)
    }

    /// The user grant this permission needs, if any. Read and draft
    /// permissions need no grant; the model never grants anything.
    pub fn grant(self) -> Option<Grant> {
        match self {
            Permission::LocalRead | Permission::LocalEdit => None,
            Permission::Paid => Some(Grant::Paid),
            Permission::Outbound => Some(Grant::Outbound),
            Permission::WriteDisk => Some(Grant::WriteDisk),
        }
    }
}

/// A plugin version: `MAJOR.MINOR.PATCH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// A version from its three numbers.
    pub fn new(major: u32, minor: u32, patch: u32) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    /// Parse `MAJOR.MINOR.PATCH`. Each part is decimal, without leading
    /// zeros, and fits a `u32`; pre-release and build suffixes are not
    /// part of schema 1.
    pub fn parse(text: &str) -> Option<Version> {
        if text.is_empty() || text.len() > MAX_VERSION_LEN || !text.is_ascii() {
            return None;
        }
        let mut parts = text.split('.');
        let major = version_part(parts.next()?)?;
        let minor = version_part(parts.next()?)?;
        let patch = version_part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn version_part(part: &str) -> Option<u32> {
    if part.is_empty() || part.len() > 10 {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}

/// Whether `name` is a valid plugin identifier.
pub fn valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return false;
    }
    let first = match name.chars().next() {
        Some(ch) => ch,
        None => return false,
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    name.chars()
        .skip(1)
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

/// Whether `text` is a valid optional description: non-empty, at most
/// [`MAX_DESCRIPTION_CHARS`] characters and no control characters.
pub fn valid_description(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= MAX_DESCRIPTION_CHARS
        && !text.chars().any(char::is_control)
}

/// Validate an entry path: only safe relative paths are accepted.
/// Absolute paths, drive prefixes, `~`, backslashes and `.` / `..`
/// segments are refused with [`PluginError::PathInEntry`]; other
/// malformed paths with [`PluginError::InvalidEntry`].
pub fn validate_entry(entry: &str) -> Result<(), PluginError> {
    if entry.is_empty() || entry.len() > MAX_ENTRY_LEN || !entry.is_ascii() {
        return Err(PluginError::InvalidEntry);
    }
    if entry.starts_with('/')
        || entry.contains('\\')
        || entry.starts_with('~')
        || has_drive_prefix(entry)
    {
        return Err(PluginError::PathInEntry);
    }
    for segment in entry.split('/') {
        if segment.is_empty() {
            return Err(PluginError::InvalidEntry);
        }
        if segment == "." || segment == ".." {
            return Err(PluginError::PathInEntry);
        }
        if segment.starts_with('.') || segment.ends_with('.') {
            return Err(PluginError::InvalidEntry);
        }
        if !segment.bytes().all(entry_byte) {
            return Err(PluginError::InvalidEntry);
        }
    }
    Ok(())
}

fn entry_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

fn has_drive_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) => letter.is_ascii_alphabetic(),
        _ => false,
    }
}

/// Whether `digest` has the `sha256:` prefix and 64 lower-case hex digits.
pub fn valid_digest(digest: &str) -> bool {
    let hex = match digest.strip_prefix(DIGEST_PREFIX) {
        Some(hex) => hex,
        None => return false,
    };
    hex.len() == DIGEST_HEX_LEN
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Why a manifest was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// Not valid JSON.
    InvalidJson,
    /// Valid JSON, but not an object.
    NotObject,
    /// A required field is absent.
    MissingField(&'static str),
    /// A field has the wrong JSON type.
    WrongType(&'static str),
    /// A field name schema 1 does not define.
    UnknownField(String),
    /// The manifest schema is not [`SCHEMA_VERSION`] (a version mismatch).
    UnsupportedSchema(u64),
    /// The name is not a valid identifier.
    InvalidName,
    /// The version is not `MAJOR.MINOR.PATCH`.
    InvalidVersion,
    /// The entry is not a well-formed path.
    InvalidEntry,
    /// The entry is absolute or contains a traversal segment.
    PathInEntry,
    /// A permission name is not one of [`Permission::ALL`].
    InvalidPermission(String),
    /// A permission is listed twice.
    DuplicatePermission(String),
    /// The description is too long or carries control characters.
    InvalidDescription,
    /// The digest is not `sha256:` followed by 64 lower-case hex digits.
    InvalidDigest,
    /// The digest does not match the canonical body: the manifest was
    /// changed after it was sealed.
    DigestMismatch,
}

impl PluginError {
    /// A stable short code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            PluginError::InvalidJson => "invalid_json",
            PluginError::NotObject => "not_object",
            PluginError::MissingField(_) => "missing_field",
            PluginError::WrongType(_) => "wrong_type",
            PluginError::UnknownField(_) => "unknown_field",
            PluginError::UnsupportedSchema(_) => "unsupported_schema",
            PluginError::InvalidName => "invalid_name",
            PluginError::InvalidVersion => "invalid_version",
            PluginError::InvalidEntry => "invalid_entry",
            PluginError::PathInEntry => "path_in_entry",
            PluginError::InvalidPermission(_) => "invalid_permission",
            PluginError::DuplicatePermission(_) => "duplicate_permission",
            PluginError::InvalidDescription => "invalid_description",
            PluginError::InvalidDigest => "invalid_digest",
            PluginError::DigestMismatch => "digest_mismatch",
        }
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::InvalidJson => write!(f, "invalid manifest JSON"),
            PluginError::NotObject => write!(f, "manifest is not a JSON object"),
            PluginError::MissingField(name) => write!(f, "missing field {name}"),
            PluginError::WrongType(name) => write!(f, "wrong type for field {name}"),
            PluginError::UnknownField(name) => write!(f, "unknown field {name}"),
            PluginError::UnsupportedSchema(schema) => {
                write!(f, "unsupported manifest schema {schema}")
            }
            PluginError::InvalidName => write!(f, "invalid plugin name"),
            PluginError::InvalidVersion => write!(f, "invalid plugin version"),
            PluginError::InvalidEntry => write!(f, "invalid plugin entry"),
            PluginError::PathInEntry => write!(f, "entry must be a safe relative path"),
            PluginError::InvalidPermission(name) => write!(f, "invalid permission {name}"),
            PluginError::DuplicatePermission(name) => write!(f, "duplicate permission {name}"),
            PluginError::InvalidDescription => write!(f, "invalid plugin description"),
            PluginError::InvalidDigest => write!(f, "invalid manifest digest"),
            PluginError::DigestMismatch => write!(f, "manifest digest does not match its content"),
        }
    }
}

impl std::error::Error for PluginError {}

/// A validated plugin manifest of schema 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginManifest {
    pub name: String,
    pub version: Version,
    pub entry: String,
    /// Declared permissions, sorted by name with no duplicates.
    pub permissions: Vec<Permission>,
    pub description: Option<String>,
    /// `sha256:<hex>` over the canonical body.
    pub digest: String,
}

impl PluginManifest {
    /// Build and seal a manifest from validated parts. Permissions are
    /// normalized (sorted by name); duplicates are refused.
    pub fn new(
        name: &str,
        version: Version,
        entry: &str,
        permissions: &[Permission],
        description: Option<&str>,
    ) -> Result<PluginManifest, PluginError> {
        if !valid_name(name) {
            return Err(PluginError::InvalidName);
        }
        validate_entry(entry)?;
        let description = match description {
            Some(text) => {
                if !valid_description(text) {
                    return Err(PluginError::InvalidDescription);
                }
                Some(text.to_string())
            }
            None => None,
        };
        let mut normalized: Vec<Permission> = Vec::with_capacity(permissions.len());
        for permission in permissions {
            if normalized.contains(permission) {
                return Err(PluginError::DuplicatePermission(
                    permission.name().to_string(),
                ));
            }
            normalized.push(*permission);
        }
        normalized.sort_by(|a, b| a.name().cmp(b.name()));
        let mut manifest = PluginManifest {
            name: name.to_string(),
            version,
            entry: entry.to_string(),
            permissions: normalized,
            description,
            digest: String::new(),
        };
        let digest = manifest.canonical_digest();
        manifest.digest = digest;
        Ok(manifest)
    }

    /// Parse and check a manifest JSON text. Every check runs before
    /// the manifest is returned: JSON shape, schema version, unknown
    /// fields, field types, name, version, entry, permissions,
    /// description, digest format and finally the digest itself.
    pub fn parse(text: &str) -> Result<PluginManifest, PluginError> {
        let value: Value = serde_json::from_str(text).map_err(|_| PluginError::InvalidJson)?;
        let object = value.as_object().ok_or(PluginError::NotObject)?;
        let schema = object
            .get("schema")
            .ok_or(PluginError::MissingField("schema"))?
            .as_u64()
            .ok_or(PluginError::WrongType("schema"))?;
        if schema != SCHEMA_VERSION {
            return Err(PluginError::UnsupportedSchema(schema));
        }
        for key in object.keys() {
            if !ALLOWED_FIELDS.contains(&key.as_str()) {
                return Err(PluginError::UnknownField(key.clone()));
            }
        }

        let name = text_field(object, "name")?;
        if !valid_name(name) {
            return Err(PluginError::InvalidName);
        }
        let version =
            Version::parse(text_field(object, "version")?).ok_or(PluginError::InvalidVersion)?;
        let entry = text_field(object, "entry")?;
        validate_entry(entry)?;

        let items = object
            .get("permissions")
            .ok_or(PluginError::MissingField("permissions"))?
            .as_array()
            .ok_or(PluginError::WrongType("permissions"))?;
        let mut permissions: Vec<Permission> = Vec::with_capacity(items.len());
        for item in items {
            let text = item.as_str().ok_or(PluginError::WrongType("permissions"))?;
            let permission = Permission::parse(text)
                .ok_or_else(|| PluginError::InvalidPermission(text.to_string()))?;
            if permissions.contains(&permission) {
                return Err(PluginError::DuplicatePermission(
                    permission.name().to_string(),
                ));
            }
            permissions.push(permission);
        }
        permissions.sort_by(|a, b| a.name().cmp(b.name()));

        let description = match object.get("description") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let text = value
                    .as_str()
                    .ok_or(PluginError::WrongType("description"))?;
                if !valid_description(text) {
                    return Err(PluginError::InvalidDescription);
                }
                Some(text.to_string())
            }
        };

        let digest = text_field(object, "digest")?;
        if !valid_digest(digest) {
            return Err(PluginError::InvalidDigest);
        }
        let manifest = PluginManifest {
            name: name.to_string(),
            version,
            entry: entry.to_string(),
            permissions,
            description,
            digest: digest.to_string(),
        };
        if manifest.digest != manifest.canonical_digest() {
            return Err(PluginError::DigestMismatch);
        }
        Ok(manifest)
    }

    /// The manifest as compact JSON with the digest included.
    pub fn to_json(&self) -> String {
        self.canonical_parts(true)
    }

    /// The `sha256:<hex>` digest this manifest's content seals to.
    pub fn canonical_digest(&self) -> String {
        format!(
            "{}{}",
            DIGEST_PREFIX,
            sha256_hex(self.canonical_parts(false).as_bytes())
        )
    }

    /// Whether the manifest declares `permission`.
    pub fn has_permission(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }

    /// The user grants this manifest declares, as a ceiling. A tool only
    /// runs when both this ceiling and the user's own grants allow it.
    pub fn declared_grants(&self) -> Grants {
        let mut grants = Grants::none();
        for permission in &self.permissions {
            if let Some(grant) = permission.grant() {
                grants.grant(grant);
            }
        }
        grants
    }

    /// Whether the manifest declares `grant`.
    pub fn has_grant(&self, grant: Grant) -> bool {
        self.declared_grants().allows(grant)
    }

    /// The declared grants a tool still needs from its required list.
    pub fn missing_grants(&self, required: &[Grant]) -> Vec<Grant> {
        let declared = self.declared_grants();
        required
            .iter()
            .copied()
            .filter(|grant| !declared.allows(*grant))
            .collect()
    }

    /// The grants both the manifest ceiling and the user allow. This is
    /// the grant set the E24 gate hands to the tool contract.
    pub fn effective_grants(&self, user: &Grants) -> Grants {
        let declared = self.declared_grants();
        let mut effective = Grants::none();
        for grant in [Grant::Paid, Grant::Outbound, Grant::WriteDisk] {
            if user.allows(grant) && declared.allows(grant) {
                effective.grant(grant);
            }
        }
        effective
    }

    /// Whether this manifest covers `tool` at all: its class permission
    /// is declared and every grant the tool requires is declared.
    pub fn covers_tool(&self, tool: Tool) -> bool {
        let class_permission = match tool.class() {
            ToolClass::ReadOnly => Permission::LocalRead,
            ToolClass::LayoutDraft => Permission::LocalEdit,
            ToolClass::PaidImage => Permission::Paid,
            ToolClass::DiskOutput => Permission::WriteDisk,
        };
        self.has_permission(class_permission) && self.missing_grants(tool.requires()).is_empty()
    }

    /// Canonical JSON text of the manifest. With `include_digest` false
    /// the digest field is left out, which is the body hashed into the
    /// digest; with it true the full JSON is emitted. Keys are sorted by
    /// UTF-8 bytes: description (when present), digest (when included),
    /// entry, name, permissions, schema, version.
    fn canonical_parts(&self, include_digest: bool) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(7);
        if let Some(description) = &self.description {
            parts.push(format!("\"description\":{}", json_string(description)));
        }
        if include_digest {
            parts.push(format!("\"digest\":{}", json_string(&self.digest)));
        }
        parts.push(format!("\"entry\":{}", json_string(&self.entry)));
        parts.push(format!("\"name\":{}", json_string(&self.name)));
        let permissions: Vec<String> = self
            .permissions
            .iter()
            .map(|permission| json_string(permission.name()))
            .collect();
        parts.push(format!("\"permissions\":[{}]", permissions.join(",")));
        parts.push(format!("\"schema\":{}", SCHEMA_VERSION));
        parts.push(format!(
            "\"version\":{}",
            json_string(&self.version.to_string())
        ));
        format!("{{{}}}", parts.join(","))
    }
}

/// A required string field of a manifest object.
fn text_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a str, PluginError> {
    object
        .get(field)
        .ok_or(PluginError::MissingField(field))?
        .as_str()
        .ok_or(PluginError::WrongType(field))
}

/// Lowercase hex SHA-256 of `bytes`.
fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// JSON string literal for already validated text: quotes, backslashes
/// and control characters are escaped; other characters stay as UTF-8.
fn json_string(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            other if other.is_control() => {
                let _ = write!(out, "\\u{:04x}", other as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full_manifest() -> PluginManifest {
        PluginManifest::new(
            "batch-export",
            Version::new(1, 2, 0),
            "dist/main.js",
            &[
                Permission::LocalRead,
                Permission::LocalEdit,
                Permission::Paid,
                Permission::Outbound,
                Permission::WriteDisk,
            ],
            Some("Batch export helper"),
        )
        .expect("valid manifest")
    }

    fn raw_value(manifest: &PluginManifest) -> Value {
        serde_json::from_str(&manifest.to_json()).expect("manifest JSON")
    }

    fn parse_value(value: &Value) -> Result<PluginManifest, PluginError> {
        PluginManifest::parse(&value.to_string())
    }

    #[test]
    fn documented_example_manifest_is_valid() {
        let text = concat!(
            r#"{"schema":1,"name":"batch-export","version":"1.2.0","#,
            r#""entry":"dist/main.js","permissions":["local_read","local_edit","write_disk"],"#,
            r#""description":"批量导出助手","#,
            r#""digest":"sha256:bf36a630f55bd84ecc214c22578b347223a02fc3f3e58f718e9965b79a8052d6"}"#
        );
        let manifest = PluginManifest::parse(text).expect("documented example");
        assert_eq!(manifest.name, "batch-export");
        assert_eq!(manifest.version, Version::new(1, 2, 0));
        assert_eq!(manifest.entry, "dist/main.js");
        assert_eq!(manifest.description.as_deref(), Some("批量导出助手"));
        let names: Vec<&str> = manifest.permissions.iter().map(|p| p.name()).collect();
        assert_eq!(names, vec!["local_edit", "local_read", "write_disk"]);
        assert_eq!(
            manifest.digest,
            "sha256:bf36a630f55bd84ecc214c22578b347223a02fc3f3e58f718e9965b79a8052d6"
        );
        assert_eq!(manifest.canonical_digest(), manifest.digest);
    }

    #[test]
    fn valid_manifest_round_trips_and_digest_ignores_order_and_whitespace() {
        let manifest = full_manifest();
        assert_eq!(manifest.digest, manifest.canonical_digest());
        assert!(valid_digest(&manifest.digest));
        assert!(manifest.digest.starts_with("sha256:"));
        assert_eq!(manifest.digest.len(), DIGEST_PREFIX.len() + DIGEST_HEX_LEN);

        let json = manifest.to_json();
        assert_eq!(PluginManifest::parse(&json), Ok(manifest.clone()));

        // The same fields in another key order, with whitespace and a
        // different permission order, seal to the same digest.
        let other = json!({
            "version": "1.2.0",
            "permissions": ["write_disk", "outbound", "paid", "local_edit", "local_read"],
            "digest": manifest.digest,
            "entry": "dist/main.js",
            "description": "Batch export helper",
            "name": "batch-export",
            "schema": 1
        });
        let parsed = parse_value(&other).expect("reordered manifest");
        assert_eq!(parsed, manifest);
        assert_eq!(parsed.canonical_digest(), manifest.digest);

        // A description of `null` normalizes to no description.
        let mut without = manifest.clone();
        without.description = None;
        let digest = without.canonical_digest();
        without.digest = digest;
        let mut null_description = raw_value(&without);
        null_description["description"] = Value::Null;
        let parsed = parse_value(&null_description).expect("null description");
        assert_eq!(parsed, without);
        assert!(!without.to_json().contains("description"));
        assert_ne!(without.digest, manifest.digest, "description is sealed");
    }

    #[test]
    fn malformed_json_and_non_object_documents_are_refused() {
        for bad in ["", "not json", "{", "{\"schema\":1,}", "{} {}"] {
            assert_eq!(
                PluginManifest::parse(bad),
                Err(PluginError::InvalidJson),
                "{bad:?}"
            );
        }
        for bad in ["[]", "null", "true", "42", "\"text\""] {
            assert_eq!(
                PluginManifest::parse(bad),
                Err(PluginError::NotObject),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn missing_unknown_and_wrong_typed_fields_are_reported_by_name() {
        let base = raw_value(&full_manifest());
        for (field, expected) in [
            ("schema", PluginError::MissingField("schema")),
            ("name", PluginError::MissingField("name")),
            ("version", PluginError::MissingField("version")),
            ("entry", PluginError::MissingField("entry")),
            ("permissions", PluginError::MissingField("permissions")),
            ("digest", PluginError::MissingField("digest")),
        ] {
            let mut value = base.clone();
            let removed = value.as_object_mut().expect("object").remove(field);
            assert!(removed.is_some(), "{field}");
            assert_eq!(parse_value(&value), Err(expected), "{field}");
        }

        let mut with_unknown = base.clone();
        with_unknown["future_field"] = json!(true);
        assert_eq!(
            parse_value(&with_unknown),
            Err(PluginError::UnknownField("future_field".to_string()))
        );

        for (field, bad, expected) in [
            ("schema", json!("1"), PluginError::WrongType("schema")),
            ("schema", json!(1.5), PluginError::WrongType("schema")),
            ("name", json!(7), PluginError::WrongType("name")),
            ("version", json!(true), PluginError::WrongType("version")),
            ("entry", json!(["main.js"]), PluginError::WrongType("entry")),
            (
                "permissions",
                json!({"local_read": true}),
                PluginError::WrongType("permissions"),
            ),
            (
                "permissions",
                json!(["local_read", 3]),
                PluginError::WrongType("permissions"),
            ),
            (
                "description",
                json!(9),
                PluginError::WrongType("description"),
            ),
            ("digest", json!(7), PluginError::WrongType("digest")),
        ] {
            let mut value = base.clone();
            value[field] = bad;
            assert_eq!(parse_value(&value), Err(expected), "{field}");
        }
    }

    #[test]
    fn unsupported_schema_is_a_version_mismatch() {
        let manifest = full_manifest();
        for schema in [0u64, 2, 99] {
            let mut value = raw_value(&manifest);
            value["schema"] = json!(schema);
            assert_eq!(
                parse_value(&value),
                Err(PluginError::UnsupportedSchema(schema))
            );
        }
        // Schema is checked before schema 1's field rules: a newer
        // manifest with new fields is still a version mismatch.
        let mut future = raw_value(&manifest);
        future["schema"] = json!(2);
        future["new_field"] = json!("x");
        assert_eq!(parse_value(&future), Err(PluginError::UnsupportedSchema(2)));
    }

    #[test]
    fn bad_names_and_versions_are_refused() {
        let long_name = "a".repeat(MAX_NAME_LEN + 1);
        for name in [
            "",
            "1plugin",
            "Plugin",
            "has space",
            "a/b",
            "a.b",
            "插件",
            "_plugin",
            long_name.as_str(),
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
        let max_name = "a".repeat(MAX_NAME_LEN);
        for name in ["a", "plugin", "fangcun-draw", "plugin_1", max_name.as_str()] {
            assert!(valid_name(name), "{name:?}");
        }
        let base = raw_value(&full_manifest());
        let mut bad_name = base.clone();
        bad_name["name"] = json!("Bad Name");
        assert_eq!(parse_value(&bad_name), Err(PluginError::InvalidName));

        for version in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-beta",
            "1.2.3+build",
            "1.2.x",
            "-1.0.0",
            "1.2.3 ",
            "4294967296.0.0",
        ] {
            assert_eq!(Version::parse(version), None, "{version:?}");
        }
        assert_eq!(Version::parse("1.2.3"), Some(Version::new(1, 2, 3)));
        assert_eq!(Version::parse("0.0.0"), Some(Version::new(0, 0, 0)));
        assert_eq!(
            Version::parse("4294967295.999.0"),
            Some(Version::new(4294967295, 999, 0))
        );
        assert_eq!(Version::new(1, 2, 3).to_string(), "1.2.3");

        let mut bad_version = base.clone();
        bad_version["version"] = json!("1.2");
        assert_eq!(parse_value(&bad_version), Err(PluginError::InvalidVersion));
    }

    #[test]
    fn bad_entries_and_path_traversal_have_their_own_errors() {
        let long_entry = "a".repeat(MAX_ENTRY_LEN + 1);
        for entry in [
            "",
            "a b/main.js",
            "main!.js",
            "a//b.js",
            "dir/",
            ".hidden.js",
            "dir/.hidden.js",
            "main.js.",
            long_entry.as_str(),
            "主程序.js",
        ] {
            assert_eq!(
                validate_entry(entry),
                Err(PluginError::InvalidEntry),
                "{entry:?}"
            );
        }
        for entry in [
            "/",
            "/etc/main.js",
            "../main.js",
            "a/../../main.js",
            "a/../main.js",
            "./main.js",
            "a/./main.js",
            "..",
            "a/..",
            "C:\\plugin\\main.js",
            "C:/plugin/main.js",
            "c:main.js",
            "\\\\server\\share\\main.js",
            "a\\b.js",
            "~/main.js",
        ] {
            assert_eq!(
                validate_entry(entry),
                Err(PluginError::PathInEntry),
                "{entry:?}"
            );
        }
        for entry in [
            "main.js",
            "dist/main.js",
            "bin/plugin_v1-2.wasm",
            "a/b/c/d.js",
        ] {
            assert_eq!(validate_entry(entry), Ok(()), "{entry:?}");
        }

        let base = raw_value(&full_manifest());
        let mut bad_entry = base.clone();
        bad_entry["entry"] = json!("dist//main.js");
        assert_eq!(parse_value(&bad_entry), Err(PluginError::InvalidEntry));
        let mut traversal = base;
        traversal["entry"] = json!("../escape.js");
        assert_eq!(parse_value(&traversal), Err(PluginError::PathInEntry));
    }

    #[test]
    fn permissions_are_checked_mapped_and_normalized() {
        let names: Vec<&str> = Permission::ALL.iter().map(|p| p.name()).collect();
        assert_eq!(
            names,
            vec!["local_read", "local_edit", "paid", "outbound", "write_disk"]
        );
        for permission in Permission::ALL {
            assert_eq!(Permission::parse(permission.name()), Some(permission));
        }
        assert_eq!(Permission::parse("Paid"), None);
        assert_eq!(Permission::parse("root"), None);
        assert_eq!(Permission::LocalRead.grant(), None);
        assert_eq!(Permission::LocalEdit.grant(), None);
        assert_eq!(Permission::Paid.grant(), Some(Grant::Paid));
        assert_eq!(Permission::Outbound.grant(), Some(Grant::Outbound));
        assert_eq!(Permission::WriteDisk.grant(), Some(Grant::WriteDisk));

        let base = raw_value(&full_manifest());
        let mut unknown = base.clone();
        unknown["permissions"] = json!(["local_read", "root"]);
        assert_eq!(
            parse_value(&unknown),
            Err(PluginError::InvalidPermission("root".to_string()))
        );
        let mut duplicate = base;
        duplicate["permissions"] = json!(["paid", "local_read", "paid"]);
        assert_eq!(
            parse_value(&duplicate),
            Err(PluginError::DuplicatePermission("paid".to_string()))
        );

        let first = PluginManifest::new(
            "plugin",
            Version::new(1, 0, 0),
            "main.js",
            &[
                Permission::WriteDisk,
                Permission::LocalRead,
                Permission::Paid,
            ],
            None,
        )
        .expect("manifest");
        let second = PluginManifest::new(
            "plugin",
            Version::new(1, 0, 0),
            "main.js",
            &[
                Permission::Paid,
                Permission::WriteDisk,
                Permission::LocalRead,
            ],
            None,
        )
        .expect("manifest");
        assert_eq!(first, second);
        assert_eq!(first.digest, second.digest);
        let sorted: Vec<&str> = first.permissions.iter().map(|p| p.name()).collect();
        assert_eq!(sorted, vec!["local_read", "paid", "write_disk"]);
        assert_eq!(
            PluginManifest::new(
                "plugin",
                Version::new(1, 0, 0),
                "main.js",
                &[Permission::Paid, Permission::Paid],
                None,
            ),
            Err(PluginError::DuplicatePermission("paid".to_string()))
        );
        let empty = PluginManifest::new("plugin", Version::new(1, 0, 0), "main.js", &[], None)
            .expect("no permissions");
        assert_eq!(empty.declared_grants(), Grants::none());
    }

    #[test]
    fn descriptions_are_optional_bounded_and_sealed() {
        let manifest = full_manifest();
        assert!(manifest.description.is_some());

        assert!(valid_description("Batch export helper"));
        assert!(valid_description("批量导出助手"));
        assert!(!valid_description(""));
        assert!(!valid_description("line\nbreak"));
        assert!(!valid_description("bell\u{0007}"));
        assert!(!valid_description(&"x".repeat(MAX_DESCRIPTION_CHARS + 1)));
        assert!(valid_description(&"x".repeat(MAX_DESCRIPTION_CHARS)));

        let unicode = PluginManifest::new(
            "batch-export",
            Version::new(1, 2, 0),
            "dist/main.js",
            &[Permission::LocalRead],
            Some("批量导出助手 \"v1\"\\"),
        )
        .expect("unicode description");
        let parsed = PluginManifest::parse(&unicode.to_json()).expect("round trip");
        assert_eq!(parsed, unicode);
        assert_eq!(parsed.description.as_deref(), Some("批量导出助手 \"v1\"\\"));

        assert_eq!(
            PluginManifest::new(
                "batch-export",
                Version::new(1, 2, 0),
                "dist/main.js",
                &[],
                Some("line\nbreak"),
            ),
            Err(PluginError::InvalidDescription)
        );

        let base = raw_value(&manifest);
        let mut too_long = base.clone();
        too_long["description"] = json!("x".repeat(MAX_DESCRIPTION_CHARS + 1));
        assert_eq!(parse_value(&too_long), Err(PluginError::InvalidDescription));
        let mut control = base;
        control["description"] = json!("bad\u{0007}text");
        assert_eq!(parse_value(&control), Err(PluginError::InvalidDescription));
    }

    #[test]
    fn malformed_digests_are_refused_before_mismatch() {
        let manifest = full_manifest();
        let hex = manifest
            .digest
            .strip_prefix(DIGEST_PREFIX)
            .expect("prefix")
            .to_string();
        let short: String = hex.chars().take(DIGEST_HEX_LEN - 1).collect();
        for bad in [
            "".to_string(),
            "sha256:".to_string(),
            hex.clone(),
            format!("md5:{hex}"),
            format!("sha256:{}", hex.to_uppercase()),
            format!("sha256:{short}"),
            format!("sha256:{hex}0"),
            format!("sha256:{short}g"),
        ] {
            assert!(!valid_digest(&bad), "{bad}");
            let mut value = raw_value(&manifest);
            value["digest"] = json!(bad);
            assert_eq!(
                parse_value(&value),
                Err(PluginError::InvalidDigest),
                "{bad}"
            );
        }
        assert!(valid_digest(&manifest.digest));
    }

    #[test]
    fn a_changed_digest_or_changed_content_is_detected() {
        let manifest = full_manifest();
        let other_digest = format!("sha256:{}", "0".repeat(DIGEST_HEX_LEN));
        assert!(valid_digest(&other_digest));

        // The digest field itself was replaced with another well-formed
        // digest.
        let mut value = raw_value(&manifest);
        value["digest"] = json!(other_digest);
        assert_eq!(parse_value(&value), Err(PluginError::DigestMismatch));

        // Any declared value changed while the old digest stayed.
        let changes: [(&str, Value); 6] = [
            ("name", json!("other-plugin")),
            ("version", json!("1.2.1")),
            ("entry", json!("dist/other.js")),
            ("permissions", json!(["local_read"])),
            ("description", json!("Changed helper")),
            ("description", Value::Null),
        ];
        for (field, changed) in changes {
            let mut value = raw_value(&manifest);
            value[field] = changed;
            assert_eq!(
                parse_value(&value),
                Err(PluginError::DigestMismatch),
                "{field}"
            );
        }

        // Re-sealing after a deliberate change accepts the new content.
        let mut edited = manifest.clone();
        edited.name = "other-plugin".to_string();
        let resealed = edited.canonical_digest();
        edited.digest = resealed;
        assert_ne!(edited.digest, manifest.digest);
        let parsed = PluginManifest::parse(&edited.to_json()).expect("re-sealed");
        assert_eq!(parsed, edited);
    }

    #[test]
    fn declared_grants_ceiling_intersects_user_grants_and_tools() {
        let all = full_manifest();
        assert!(all.has_permission(Permission::LocalRead));
        assert!(all.has_permission(Permission::LocalEdit));
        assert!(all.has_grant(Grant::Paid));
        assert!(all.has_grant(Grant::Outbound));
        assert!(all.has_grant(Grant::WriteDisk));
        assert!(all
            .missing_grants(&[Grant::Paid, Grant::Outbound, Grant::WriteDisk])
            .is_empty());
        for tool in Tool::ALL {
            assert!(all.covers_tool(tool), "{tool:?}");
        }

        let read_only = PluginManifest::new(
            "reader",
            Version::new(0, 1, 0),
            "main.js",
            &[Permission::LocalRead],
            None,
        )
        .expect("manifest");
        assert_eq!(read_only.declared_grants(), Grants::none());
        assert_eq!(
            read_only.missing_grants(Tool::GenerateImage.requires()),
            vec![Grant::Paid, Grant::Outbound]
        );
        assert!(read_only.covers_tool(Tool::Inspect));
        assert!(read_only.covers_tool(Tool::Brief));
        assert!(!read_only.covers_tool(Tool::AddText));
        assert!(!read_only.covers_tool(Tool::GenerateImage));
        assert!(!read_only.covers_tool(Tool::ExportBatch));

        let draft = PluginManifest::new(
            "drafter",
            Version::new(0, 1, 0),
            "main.js",
            &[Permission::LocalRead, Permission::LocalEdit],
            None,
        )
        .expect("manifest");
        assert!(draft.covers_tool(Tool::AddText));
        assert!(draft.covers_tool(Tool::Impose));
        assert!(!draft.covers_tool(Tool::GenerateImage));
        assert!(!draft.covers_tool(Tool::ExportBatch));

        // Only `paid` declared: the paid image tool also needs outbound,
        // so the manifest ceiling still lacks it.
        let paid_only = PluginManifest::new(
            "painter",
            Version::new(0, 1, 0),
            "main.js",
            &[Permission::Paid],
            None,
        )
        .expect("manifest");
        assert!(paid_only.has_grant(Grant::Paid));
        assert!(!paid_only.has_grant(Grant::Outbound));
        assert_eq!(
            paid_only.missing_grants(Tool::GenerateImage.requires()),
            vec![Grant::Outbound]
        );
        assert!(!paid_only.covers_tool(Tool::GenerateImage));

        let paid_out = PluginManifest::new(
            "painter",
            Version::new(0, 1, 0),
            "main.js",
            &[Permission::Paid, Permission::Outbound],
            None,
        )
        .expect("manifest");
        assert!(paid_out.covers_tool(Tool::GenerateImage));
        assert_eq!(
            paid_out.missing_grants(Tool::ExportBatch.requires()),
            vec![Grant::WriteDisk]
        );
        assert!(!paid_out.covers_tool(Tool::ExportBatch));

        let exporter = PluginManifest::new(
            "exporter",
            Version::new(0, 1, 0),
            "main.js",
            &[Permission::LocalRead, Permission::WriteDisk],
            None,
        )
        .expect("manifest");
        assert!(exporter.covers_tool(Tool::ExportBatch));
        assert!(!exporter.covers_tool(Tool::AddText));

        // The E24 gate intersects the manifest ceiling with the grants
        // the user gave: neither side alone can authorize a tool.
        let user = Grants::none().with(Grant::Paid);
        assert_eq!(paid_out.effective_grants(&user), user);
        let user_both = user.with(Grant::Outbound);
        let effective = paid_out.effective_grants(&user_both);
        assert!(effective.allows(Grant::Paid));
        assert!(effective.allows(Grant::Outbound));
        assert!(!effective.allows(Grant::WriteDisk));
        assert_eq!(all.effective_grants(&Grants::none()), Grants::none());
        assert_eq!(all.effective_grants(&user_both), user_both);
        // The user cannot authorize a grant the manifest never declared.
        let user_disk = user_both.with(Grant::WriteDisk);
        assert!(!paid_out
            .effective_grants(&user_disk)
            .allows(Grant::WriteDisk));
    }

    #[test]
    fn error_codes_and_messages_are_stable() {
        let errors = [
            PluginError::InvalidJson,
            PluginError::NotObject,
            PluginError::MissingField("entry"),
            PluginError::WrongType("schema"),
            PluginError::UnknownField("future".to_string()),
            PluginError::UnsupportedSchema(2),
            PluginError::InvalidName,
            PluginError::InvalidVersion,
            PluginError::InvalidEntry,
            PluginError::PathInEntry,
            PluginError::InvalidPermission("root".to_string()),
            PluginError::DuplicatePermission("paid".to_string()),
            PluginError::InvalidDescription,
            PluginError::InvalidDigest,
            PluginError::DigestMismatch,
        ];
        let mut codes: Vec<&str> = errors.iter().map(PluginError::code).collect();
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
    }
}
