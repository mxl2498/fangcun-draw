//! Plugin installation management (E25).
//!
//! This module holds the checked data and rules for installing plugins from
//! a local directory descriptor or an import package descriptor. It is pure
//! logic: no interface, no file system, no clock, no network and no threads,
//! so the same code runs on desktop and wasm32. The host resolves the
//! validated relative path under its own plugin root, reads and writes
//! disk storage, and provides the millisecond timestamps.
//!
//! The flow has three steps:
//! 1. [`PluginInstallations::propose`] validates the source and the schema 1
//!    manifest, checks for duplicates and returns an [`InstallProposal`]
//!    carrying the parsed manifest, the declared permissions from
//!    [`Permission::ALL`], a bounded permission summary and the normalized
//!    relative path. Nothing is mutated, so the host can show the manifest
//!    and the permission request before committing.
//! 2. [`PluginInstallations::commit`] installs the proposed plugin as
//!    disabled by default. The host calls [`PluginInstallations::set_enabled`]
//!    only after the user accepts the permissions.
//! 3. [`PluginInstallations::uninstall`] removes a plugin by id.
//!
//! Every mutation appends one entry to a bounded change log. A no-op does
//! not append anything. State is persisted as a versioned JSON document
//! with a strict reader: unknown fields, wrong version or types, duplicate
//! ids, unsafe paths and invalid manifests are refused, and a failed import
//! leaves the existing registry untouched. The change log is in-memory and
//! is not part of the persisted document.

use std::fmt;

use serde_json::{Map, Value};

use super::plugin_manifest::{valid_name, Permission, PluginManifest, SCHEMA_VERSION};

/// Version of the persisted state document.
pub const STATE_VERSION: u64 = 1;
/// Most installed plugins the registry holds.
pub const MAX_INSTALLATIONS: usize = 32;
/// Most change-log entries kept in memory; the oldest are dropped.
pub const MAX_CHANGE_LOG: usize = 512;
/// Largest accepted import package, in bytes.
pub const MAX_PACKAGE_BYTES: usize = 256 * 1024;
/// Largest accepted manifest text, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 4096;
/// Largest accepted persisted state document, in bytes.
pub const MAX_EXPORT_BYTES: usize = 64 * 1024;
/// Largest accepted relative path, in bytes.
pub const MAX_PATH_LEN: usize = 256;
/// Most segments a relative path may have.
pub const MAX_PATH_SEGMENTS: usize = 8;
/// Longest accepted single path segment, in bytes.
pub const MAX_SEGMENT_LEN: usize = 64;
/// Longest accepted permission summary, in bytes.
pub const MAX_SUMMARY_BYTES: usize = 256;

/// Fields of the version 1 state document.
const EXPORT_FIELDS: [&str; 2] = ["version", "installations"];
/// Fields of one installation record in the state document.
const INSTALLATION_FIELDS: [&str; 6] = [
    "id",
    "manifest",
    "relative_path",
    "enabled",
    "installed_at_ms",
    "source_kind",
];

/// Where a plugin installation came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallSource {
    /// A plugin directory selected by the host, named by a safe relative
    /// path under the plugin root.
    LocalDirectory { relative_path: String },
    /// An import package carrying bounded opaque bytes and the declared
    /// plugin name. The host unpacks and verifies the bytes after this
    /// module has accepted the descriptor and the manifest.
    ImportPackage { name: String, bytes: Vec<u8> },
}

/// The kind of an [`InstallSource`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// A local plugin directory.
    LocalDirectory,
    /// An import package.
    ImportPackage,
}

impl SourceKind {
    /// Every source kind, in documentation order.
    pub const ALL: [SourceKind; 2] = [SourceKind::LocalDirectory, SourceKind::ImportPackage];

    /// The name written into persisted state.
    pub fn name(self) -> &'static str {
        match self {
            SourceKind::LocalDirectory => "local_directory",
            SourceKind::ImportPackage => "import_package",
        }
    }

    /// The source kind named `name`, if it is one of [`SourceKind::ALL`].
    pub fn parse(name: &str) -> Option<SourceKind> {
        SourceKind::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

impl InstallSource {
    /// The kind of this source.
    pub fn kind(&self) -> SourceKind {
        match self {
            InstallSource::LocalDirectory { .. } => SourceKind::LocalDirectory,
            InstallSource::ImportPackage { .. } => SourceKind::ImportPackage,
        }
    }
}

/// What changed in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// The plugin was installed, disabled by default.
    Installed,
    /// The plugin was enabled.
    Enabled,
    /// The plugin was disabled.
    Disabled,
    /// The plugin was uninstalled.
    Uninstalled,
}

impl ChangeKind {
    /// Every change kind, in chronological documentation order.
    pub const ALL: [ChangeKind; 4] = [
        ChangeKind::Installed,
        ChangeKind::Enabled,
        ChangeKind::Disabled,
        ChangeKind::Uninstalled,
    ];

    /// The stable name of this change kind.
    pub fn name(self) -> &'static str {
        match self {
            ChangeKind::Installed => "installed",
            ChangeKind::Enabled => "enabled",
            ChangeKind::Disabled => "disabled",
            ChangeKind::Uninstalled => "uninstalled",
        }
    }
}

/// One recorded registry change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Timestamp supplied by the caller, in milliseconds.
    pub timestamp_ms: u64,
    /// What happened.
    pub kind: ChangeKind,
    /// Plugin identifier, equal to the manifest name.
    pub plugin: String,
    /// Validated relative path of the plugin.
    pub relative_path: String,
}

/// Why an installation operation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// The path is longer than [`MAX_PATH_LEN`] or has too many segments.
    PathTooLong,
    /// The path is absolute, contains traversal, hidden segments, control
    /// characters or characters outside the safe segment set.
    UnsafePath,
    /// The import package is larger than [`MAX_PACKAGE_BYTES`].
    PackageTooLarge,
    /// The import package has no bytes.
    EmptyPackage,
    /// The declared package name is not a valid plugin identifier.
    InvalidPackageName,
    /// The manifest text is longer than [`MAX_MANIFEST_BYTES`].
    ManifestTooLarge,
    /// The manifest failed offline validation; the payload is a bounded
    /// static `PluginError::code` string.
    InvalidManifest(&'static str),
    /// The declared name or directory does not match the manifest.
    ManifestMismatch,
    /// The plugin id or relative path is already installed.
    DuplicateInstall,
    /// The registry already holds [`MAX_INSTALLATIONS`] plugins.
    InstallationLimit,
    /// No plugin with this id is installed.
    UnknownPlugin,
    /// A persisted state document is longer than [`MAX_EXPORT_BYTES`].
    ExportTooLarge,
    /// The persisted state document is not valid JSON.
    InvalidJson,
    /// The persisted state document is not a JSON object.
    NotObject,
    /// The persisted state version is not [`STATE_VERSION`].
    UnsupportedVersion(u64),
    /// The persisted state document has an unknown field.
    UnknownField,
    /// A required field is missing from the persisted state document.
    MissingField(&'static str),
    /// A field of the persisted state document has the wrong type.
    WrongType(&'static str),
    /// The persisted state document has an unknown source kind.
    InvalidSourceKind,
    /// The id in a persisted record is not a valid plugin identifier.
    InvalidPluginId,
}

impl InstallError {
    /// A stable short code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            InstallError::PathTooLong => "path_too_long",
            InstallError::UnsafePath => "unsafe_path",
            InstallError::PackageTooLarge => "package_too_large",
            InstallError::EmptyPackage => "empty_package",
            InstallError::InvalidPackageName => "invalid_package_name",
            InstallError::ManifestTooLarge => "manifest_too_large",
            InstallError::InvalidManifest(_) => "invalid_manifest",
            InstallError::ManifestMismatch => "manifest_mismatch",
            InstallError::DuplicateInstall => "duplicate_install",
            InstallError::InstallationLimit => "installation_limit",
            InstallError::UnknownPlugin => "unknown_plugin",
            InstallError::ExportTooLarge => "export_too_large",
            InstallError::InvalidJson => "invalid_json",
            InstallError::NotObject => "not_object",
            InstallError::UnsupportedVersion(_) => "unsupported_version",
            InstallError::UnknownField => "unknown_field",
            InstallError::MissingField(_) => "missing_field",
            InstallError::WrongType(_) => "wrong_type",
            InstallError::InvalidSourceKind => "invalid_source_kind",
            InstallError::InvalidPluginId => "invalid_plugin_id",
        }
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            InstallError::PathTooLong => "the plugin path exceeds the length or segment limit",
            InstallError::UnsafePath => "the plugin path must be a safe relative path",
            InstallError::PackageTooLarge => "the import package exceeds the size limit",
            InstallError::EmptyPackage => "the import package is empty",
            InstallError::InvalidPackageName => "the package name is not a valid plugin identifier",
            InstallError::ManifestTooLarge => "the manifest text exceeds the size limit",
            InstallError::InvalidManifest(reason) => {
                return write!(f, "invalid plugin manifest ({reason})");
            }
            InstallError::ManifestMismatch => {
                "the source name or directory does not match the manifest"
            }
            InstallError::DuplicateInstall => "the plugin id or source path is already installed",
            InstallError::InstallationLimit => "the plugin installation limit was reached",
            InstallError::UnknownPlugin => "no plugin with this id is installed",
            InstallError::ExportTooLarge => "the persisted state exceeds the size limit",
            InstallError::InvalidJson => "the persisted state is not valid JSON",
            InstallError::NotObject => "the persisted state is not a JSON object",
            InstallError::UnsupportedVersion(_) => "unsupported persisted state version",
            InstallError::UnknownField => "the persisted state has an unknown field",
            InstallError::MissingField(name) => return write!(f, "missing field {name} in state"),
            InstallError::WrongType(name) => {
                return write!(f, "wrong type for field {name} in state");
            }
            InstallError::InvalidSourceKind => "unknown source kind in persisted state",
            InstallError::InvalidPluginId => "invalid plugin id in persisted state",
        };
        f.write_str(text)
    }
}

impl std::error::Error for InstallError {}

/// Validate a relative path to a plugin directory and normalize it to safe
/// `/` separated segments. Absolute paths, `..` and `.` segments, empty
/// segments, backslashes, drive letters, `~`, hidden dot segments, control
/// characters, non-ASCII bytes and oversized paths are refused. The host
/// resolves the returned path under its own plugin root.
pub fn validate_relative_path(path: &str) -> Result<String, InstallError> {
    if path.is_empty() {
        return Err(InstallError::UnsafePath);
    }
    if path.len() > MAX_PATH_LEN {
        return Err(InstallError::PathTooLong);
    }
    if path.starts_with('/') || path.contains('\\') || path.starts_with('~') {
        return Err(InstallError::UnsafePath);
    }
    if path.chars().any(char::is_control) {
        return Err(InstallError::UnsafePath);
    }
    let mut segments: Vec<&str> = Vec::with_capacity(MAX_PATH_SEGMENTS);
    for segment in path.split('/') {
        if segment.is_empty() {
            return Err(InstallError::UnsafePath);
        }
        if segment.len() > MAX_SEGMENT_LEN || segments.len() >= MAX_PATH_SEGMENTS {
            return Err(InstallError::PathTooLong);
        }
        if segment == "."
            || segment == ".."
            || segment.starts_with('.')
            || segment.ends_with('.')
            || segment.contains("..")
        {
            return Err(InstallError::UnsafePath);
        }
        if !segment.bytes().all(path_byte) {
            return Err(InstallError::UnsafePath);
        }
        segments.push(segment);
    }
    Ok(segments.join("/"))
}

fn path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

/// A bounded human-readable summary of declared permissions. An asterisk
/// marks a permission that needs a separate user grant from the host.
pub fn summarize_permissions(permissions: &[Permission]) -> String {
    let mut summary = String::new();
    let mut needs_grant = false;
    for permission in permissions {
        if !Permission::ALL.contains(permission) {
            continue;
        }
        if !summary.is_empty() {
            summary.push_str(", ");
        }
        summary.push_str(permission.name());
        if permission.grant().is_some() {
            summary.push('*');
            needs_grant = true;
        }
    }
    if needs_grant {
        summary.push_str(" (needs user grant)");
    }
    bounded_text(summary, MAX_SUMMARY_BYTES)
}

fn bounded_text(text: String, limit: usize) -> String {
    if text.len() <= limit {
        return text;
    }
    let mut out = String::with_capacity(limit);
    for ch in text.chars() {
        if out.len() + ch.len_utf8() > limit {
            break;
        }
        out.push(ch);
    }
    out
}

/// A checked install candidate, ready for the host to display before the
/// user confirms. Its fields are private so only [`PluginInstallations::propose`]
/// can construct it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallProposal {
    source: InstallSource,
    relative_path: String,
    manifest: PluginManifest,
    permissions: Vec<Permission>,
    permission_summary: String,
}

impl InstallProposal {
    /// The validated source descriptor, with a normalized path for local
    /// directories.
    pub fn source(&self) -> &InstallSource {
        &self.source
    }

    /// The kind of the source.
    pub fn source_kind(&self) -> SourceKind {
        self.source.kind()
    }

    /// The validated relative path the host resolves under the plugin root.
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    /// The parsed and digest-checked schema 1 manifest.
    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    /// The declared permissions, taken from [`Permission::ALL`] and sorted
    /// by permission name.
    pub fn permissions(&self) -> &[Permission] {
        &self.permissions
    }

    /// The bounded human-readable permission summary for display.
    pub fn permission_summary(&self) -> &str {
        &self.permission_summary
    }
}

/// One installed plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    /// Manifest name, used as the stable plugin identifier.
    pub id: String,
    /// Parsed and digest-checked schema 1 manifest.
    pub manifest: PluginManifest,
    /// Validated relative path under the plugin root.
    pub relative_path: String,
    /// Where the installation came from.
    pub source_kind: SourceKind,
    /// Whether the plugin may run. Installations start disabled.
    pub enabled: bool,
    /// Timestamp supplied by the caller at install time, in milliseconds.
    pub installed_at_ms: u64,
}

/// The bounded registry of installed plugins and its change log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginInstallations {
    installations: Vec<Installation>,
    changes: Vec<Change>,
}

impl PluginInstallations {
    /// An empty registry.
    pub fn new() -> PluginInstallations {
        PluginInstallations::default()
    }

    /// Validate `source` and `manifest_text` and return a proposal without
    /// mutating the registry. The host shows the manifest and the permission
    /// summary before calling [`PluginInstallations::commit`].
    pub fn propose(
        &self,
        source: InstallSource,
        manifest_text: &str,
    ) -> Result<InstallProposal, InstallError> {
        if manifest_text.len() > MAX_MANIFEST_BYTES {
            return Err(InstallError::ManifestTooLarge);
        }
        let manifest = PluginManifest::parse(manifest_text)
            .map_err(|error| InstallError::InvalidManifest(error.code()))?;
        let (kind, relative_path) = validate_source(&source)?;
        if !path_matches_source(&relative_path, &manifest.name, kind) {
            return Err(InstallError::ManifestMismatch);
        }
        if self.find_id(&manifest.name).is_some() || self.find_path(&relative_path).is_some() {
            return Err(InstallError::DuplicateInstall);
        }
        let permissions: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|permission| manifest.has_permission(*permission))
            .collect();
        let permission_summary = summarize_permissions(&permissions);
        let clean_source = match source {
            InstallSource::LocalDirectory { .. } => InstallSource::LocalDirectory {
                relative_path: relative_path.clone(),
            },
            InstallSource::ImportPackage { name, bytes } => {
                InstallSource::ImportPackage { name, bytes }
            }
        };
        Ok(InstallProposal {
            source: clean_source,
            relative_path,
            manifest,
            permissions,
            permission_summary,
        })
    }

    /// Commit a proposal and install it as disabled by default. The host
    /// calls [`PluginInstallations::set_enabled`] after the user accepts the
    /// displayed permissions. A duplicate id or path and a full registry are
    /// refused.
    pub fn commit(
        &mut self,
        proposal: InstallProposal,
        timestamp_ms: u64,
    ) -> Result<(), InstallError> {
        if !path_matches_source(&proposal.relative_path, &proposal.manifest.name, proposal.source_kind()) {
            return Err(InstallError::ManifestMismatch);
        }
        let source_kind = proposal.source_kind();
        let plugin = proposal.manifest.name.clone();
        let relative_path = proposal.relative_path.clone();
        let installation = Installation {
            id: plugin.clone(),
            manifest: proposal.manifest,
            relative_path: relative_path.clone(),
            source_kind,
            enabled: false,
            installed_at_ms: timestamp_ms,
        };
        self.push_unique(installation)?;
        self.record_change(ChangeKind::Installed, &plugin, &relative_path, timestamp_ms);
        Ok(())
    }

    /// Enable or disable an installed plugin. Setting the same state again
    /// is a no-op and is not added to the change log.
    pub fn set_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        timestamp_ms: u64,
    ) -> Result<(), InstallError> {
        let (kind, relative_path) = {
            let installation = self
                .installations
                .iter_mut()
                .find(|item| item.id == id)
                .ok_or(InstallError::UnknownPlugin)?;
            if installation.enabled == enabled {
                return Ok(());
            }
            installation.enabled = enabled;
            let kind = if enabled {
                ChangeKind::Enabled
            } else {
                ChangeKind::Disabled
            };
            (kind, installation.relative_path.clone())
        };
        self.record_change(kind, id, &relative_path, timestamp_ms);
        Ok(())
    }

    /// Remove an installed plugin by id. Its relative path becomes free for
    /// a later install.
    pub fn uninstall(&mut self, id: &str, timestamp_ms: u64) -> Result<(), InstallError> {
        let index = self
            .installations
            .iter()
            .position(|item| item.id == id)
            .ok_or(InstallError::UnknownPlugin)?;
        let removed = self.installations.remove(index);
        self.record_change(
            ChangeKind::Uninstalled,
            &removed.id,
            &removed.relative_path,
            timestamp_ms,
        );
        Ok(())
    }

    /// The installation with this id, if present.
    pub fn get(&self, id: &str) -> Option<&Installation> {
        self.installations.iter().find(|item| item.id == id)
    }

    /// Every installation, in install order.
    pub fn all(&self) -> &[Installation] {
        &self.installations
    }

    /// The number of installed plugins.
    pub fn len(&self) -> usize {
        self.installations.len()
    }

    /// Whether no plugin is installed.
    pub fn is_empty(&self) -> bool {
        self.installations.is_empty()
    }

    /// Whether the plugin with this id is installed and enabled. Unknown
    /// plugins are not enabled.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.get(id).is_some_and(|item| item.enabled)
    }

    /// The declared permissions of an installed plugin, or `None` if the
    /// plugin is not installed.
    pub fn permissions_of(&self, id: &str) -> Option<&[Permission]> {
        self.get(id).map(|item| item.manifest.permissions.as_slice())
    }

    /// The bounded change log, oldest first.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Serialize the registry as a bounded version 1 JSON document. The
    /// in-memory change log is not persisted.
    pub fn export_json(&self) -> String {
        let mut items: Vec<Value> = Vec::with_capacity(self.installations.len());
        for installation in &self.installations {
            let mut record = Map::new();
            record.insert("id".to_string(), Value::String(installation.id.clone()));
            record.insert(
                "manifest".to_string(),
                manifest_value(&installation.manifest),
            );
            record.insert(
                "relative_path".to_string(),
                Value::String(installation.relative_path.clone()),
            );
            record.insert("enabled".to_string(), Value::Bool(installation.enabled));
            record.insert(
                "installed_at_ms".to_string(),
                Value::from(installation.installed_at_ms),
            );
            record.insert(
                "source_kind".to_string(),
                Value::String(installation.source_kind.name().to_string()),
            );
            items.push(Value::Object(record));
        }
        let mut root = Map::new();
        root.insert("version".to_string(), Value::from(STATE_VERSION));
        root.insert("installations".to_string(), Value::Array(items));
        Value::Object(root).to_string()
    }

    /// Strictly parse a version 1 state document into a new registry.
    pub fn from_export(text: &str) -> Result<PluginInstallations, InstallError> {
        if text.len() > MAX_EXPORT_BYTES {
            return Err(InstallError::ExportTooLarge);
        }
        let value: Value = serde_json::from_str(text).map_err(|_| InstallError::InvalidJson)?;
        let object = value.as_object().ok_or(InstallError::NotObject)?;
        let version = object
            .get("version")
            .ok_or(InstallError::MissingField("version"))?
            .as_u64()
            .ok_or(InstallError::WrongType("version"))?;
        if version != STATE_VERSION {
            return Err(InstallError::UnsupportedVersion(version));
        }
        for key in object.keys() {
            if !EXPORT_FIELDS.contains(&key.as_str()) {
                return Err(InstallError::UnknownField);
            }
        }
        let items = array_field(object, "installations")?;
        if items.len() > MAX_INSTALLATIONS {
            return Err(InstallError::InstallationLimit);
        }
        let mut registry = PluginInstallations::new();
        for item in items {
            let record = item.as_object().ok_or(InstallError::NotObject)?;
            for key in record.keys() {
                if !INSTALLATION_FIELDS.contains(&key.as_str()) {
                    return Err(InstallError::UnknownField);
                }
            }
            let id = text_field(record, "id")?;
            if !valid_name(id) {
                return Err(InstallError::InvalidPluginId);
            }
            let manifest_object = object_field(record, "manifest")?;
            let manifest_text = Value::Object(manifest_object.clone()).to_string();
            let manifest = PluginManifest::parse(&manifest_text)
                .map_err(|error| InstallError::InvalidManifest(error.code()))?;
            if manifest.name != id {
                return Err(InstallError::ManifestMismatch);
            }
            let raw_path = text_field(record, "relative_path")?;
            let relative_path = validate_relative_path(raw_path)?;
            let enabled = record
                .get("enabled")
                .ok_or(InstallError::MissingField("enabled"))?
                .as_bool()
                .ok_or(InstallError::WrongType("enabled"))?;
            let installed_at_ms = record
                .get("installed_at_ms")
                .ok_or(InstallError::MissingField("installed_at_ms"))?
                .as_u64()
                .ok_or(InstallError::WrongType("installed_at_ms"))?;
            let kind_text = text_field(record, "source_kind")?;
            let source_kind = SourceKind::parse(kind_text).ok_or(InstallError::InvalidSourceKind)?;
            if !path_matches_source(&relative_path, id, source_kind) {
                return Err(InstallError::ManifestMismatch);
            }
            let installation = Installation {
                id: id.to_string(),
                manifest,
                relative_path,
                source_kind,
                enabled,
                installed_at_ms,
            };
            registry.push_unique(installation)?;
        }
        Ok(registry)
    }

    /// Atomically replace this registry with the contents of a version 1
    /// state document. On any error, the existing registry is untouched.
    pub fn import_export(&mut self, text: &str) -> Result<(), InstallError> {
        let replacement = PluginInstallations::from_export(text)?;
        *self = replacement;
        Ok(())
    }

    fn push_unique(&mut self, installation: Installation) -> Result<(), InstallError> {
        if self.find_id(&installation.id).is_some()
            || self.find_path(&installation.relative_path).is_some()
        {
            return Err(InstallError::DuplicateInstall);
        }
        if self.installations.len() >= MAX_INSTALLATIONS {
            return Err(InstallError::InstallationLimit);
        }
        self.installations.push(installation);
        Ok(())
    }

    fn find_id(&self, id: &str) -> Option<usize> {
        self.installations.iter().position(|item| item.id == id)
    }

    fn find_path(&self, path: &str) -> Option<usize> {
        self.installations
            .iter()
            .position(|item| item.relative_path == path)
    }

    fn record_change(
        &mut self,
        kind: ChangeKind,
        plugin: &str,
        relative_path: &str,
        timestamp_ms: u64,
    ) {
        self.changes.push(Change {
            timestamp_ms,
            kind,
            plugin: plugin.to_string(),
            relative_path: relative_path.to_string(),
        });
        if self.changes.len() > MAX_CHANGE_LOG {
            self.changes.remove(0);
        }
    }
}

fn validate_source(source: &InstallSource) -> Result<(SourceKind, String), InstallError> {
    match source {
        InstallSource::LocalDirectory { relative_path } => {
            let normalized = validate_relative_path(relative_path)?;
            Ok((SourceKind::LocalDirectory, normalized))
        }
        InstallSource::ImportPackage { name, bytes } => {
            if !valid_name(name) {
                return Err(InstallError::InvalidPackageName);
            }
            if bytes.is_empty() {
                return Err(InstallError::EmptyPackage);
            }
            if bytes.len() > MAX_PACKAGE_BYTES {
                return Err(InstallError::PackageTooLarge);
            }
            Ok((SourceKind::ImportPackage, name.clone()))
        }
    }
}

fn path_matches_source(relative_path: &str, id: &str, kind: SourceKind) -> bool {
    match kind {
        SourceKind::LocalDirectory => relative_path.rsplit('/').next() == Some(id),
        SourceKind::ImportPackage => relative_path == id,
    }
}

fn manifest_value(manifest: &PluginManifest) -> Value {
    let mut object = Map::new();
    object.insert("schema".to_string(), Value::from(SCHEMA_VERSION));
    object.insert("name".to_string(), Value::String(manifest.name.clone()));
    object.insert(
        "version".to_string(),
        Value::String(manifest.version.to_string()),
    );
    object.insert("entry".to_string(), Value::String(manifest.entry.clone()));
    let permissions: Vec<Value> = manifest
        .permissions
        .iter()
        .map(|permission| Value::String(permission.name().to_string()))
        .collect();
    object.insert("permissions".to_string(), Value::Array(permissions));
    if let Some(description) = &manifest.description {
        object.insert(
            "description".to_string(),
            Value::String(description.clone()),
        );
    }
    object.insert("digest".to_string(), Value::String(manifest.digest.clone()));
    Value::Object(object)
}

fn text_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a str, InstallError> {
    object
        .get(field)
        .ok_or(InstallError::MissingField(field))?
        .as_str()
        .ok_or(InstallError::WrongType(field))
}

fn object_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a Map<String, Value>, InstallError> {
    object
        .get(field)
        .ok_or(InstallError::MissingField(field))?
        .as_object()
        .ok_or(InstallError::WrongType(field))
}

fn array_field<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a Vec<Value>, InstallError> {
    object
        .get(field)
        .ok_or(InstallError::MissingField(field))?
        .as_array()
        .ok_or(InstallError::WrongType(field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_manifest(name: &str) -> PluginManifest {
        PluginManifest::new(
            name,
            super::super::plugin_manifest::Version::new(1, 2, 0),
            "dist/main.js",
            &[
                Permission::LocalRead,
                Permission::LocalEdit,
                Permission::Paid,
                Permission::WriteDisk,
            ],
            Some("Batch export helper"),
        )
        .expect("valid manifest")
    }

    fn local_source(path: &str) -> InstallSource {
        InstallSource::LocalDirectory {
            relative_path: path.to_string(),
        }
    }

    fn package_source(name: &str) -> InstallSource {
        InstallSource::ImportPackage {
            name: name.to_string(),
            bytes: b"sealed-package-bytes".to_vec(),
        }
    }

    fn propose_local(
        registry: &PluginInstallations,
        path: &str,
        manifest: &PluginManifest,
    ) -> Result<InstallProposal, InstallError> {
        registry.propose(local_source(path), &manifest.to_json())
    }

    fn commit_local(
        registry: &mut PluginInstallations,
        path: &str,
        manifest: &PluginManifest,
        timestamp_ms: u64,
    ) -> Result<(), InstallError> {
        let proposal = propose_local(registry, path, manifest)?;
        registry.commit(proposal, timestamp_ms)
    }

    fn export_value(registry: &PluginInstallations) -> Value {
        serde_json::from_str(&registry.export_json()).expect("export JSON")
    }

    fn all_errors() -> [InstallError; 20] {
        [
            InstallError::PathTooLong,
            InstallError::UnsafePath,
            InstallError::PackageTooLarge,
            InstallError::EmptyPackage,
            InstallError::InvalidPackageName,
            InstallError::ManifestTooLarge,
            InstallError::InvalidManifest("invalid_json"),
            InstallError::ManifestMismatch,
            InstallError::DuplicateInstall,
            InstallError::InstallationLimit,
            InstallError::UnknownPlugin,
            InstallError::ExportTooLarge,
            InstallError::InvalidJson,
            InstallError::NotObject,
            InstallError::UnsupportedVersion(2),
            InstallError::UnknownField,
            InstallError::MissingField("version"),
            InstallError::WrongType("version"),
            InstallError::InvalidSourceKind,
            InstallError::InvalidPluginId,
        ]
    }

    #[test]
    fn safe_relative_paths_are_normalized_and_exposed() {
        for path in [
            "batch-export",
            "plugins/batch-export",
            "a/b/c/plugin_v1-2",
            "plugins/sub_1/dist_2.0",
        ] {
            assert_eq!(validate_relative_path(path), Ok(path.to_string()), "{path}");
        }
        let manifest = sample_manifest("batch-export");
        let proposal = propose_local(&PluginInstallations::new(), "plugins/batch-export", &manifest)
            .expect("valid proposal");
        assert_eq!(proposal.relative_path(), "plugins/batch-export");
        assert_eq!(
            proposal.source(),
            &local_source("plugins/batch-export")
        );
        assert_eq!(proposal.source_kind(), SourceKind::LocalDirectory);
    }

    #[test]
    fn unsafe_paths_are_refused() {
        for path in [
            "",
            "/",
            "/etc/plugin",
            "../escape",
            "a/../../escape",
            "a/../b",
            ".",
            "..",
            "./main.js",
            "a/./b",
            "a//b",
            "a/",
            "a\\b",
            "C:\\plugin\\main.js",
            "C:/plugin/main.js",
            "c:plugin",
            "~/.plugins/a",
            ".hidden",
            "a/.hidden",
            "a.",
            "a..b",
            "a\0b",
            "a\nb",
            "a\u{0007}b",
            "a b",
            "插件/main.js",
        ] {
            assert_eq!(
                validate_relative_path(path),
                Err(InstallError::UnsafePath),
                "{path:?}"
            );
        }
        let manifest = sample_manifest("batch-export");
        assert_eq!(
            propose_local(&PluginInstallations::new(), "../batch-export", &manifest),
            Err(InstallError::UnsafePath)
        );
    }

    #[test]
    fn oversized_paths_are_refused() {
        let long_path = "a".repeat(MAX_PATH_LEN + 1);
        assert_eq!(
            validate_relative_path(&long_path),
            Err(InstallError::PathTooLong)
        );
        let long_segment = "a".repeat(MAX_SEGMENT_LEN + 1);
        assert_eq!(
            validate_relative_path(&long_segment),
            Err(InstallError::PathTooLong)
        );
        let many_segments = vec!["a"; MAX_PATH_SEGMENTS + 1].join("/");
        assert_eq!(
            validate_relative_path(&many_segments),
            Err(InstallError::PathTooLong)
        );
        let boundary = vec!["a"; MAX_PATH_SEGMENTS].join("/");
        assert_eq!(validate_relative_path(&boundary), Ok(boundary));
    }

    #[test]
    fn package_size_and_name_bounds_are_enforced() {
        let manifest = sample_manifest("batch-export");
        let empty = InstallSource::ImportPackage {
            name: "batch-export".to_string(),
            bytes: Vec::new(),
        };
        assert_eq!(
            PluginInstallations::new().propose(empty, &manifest.to_json()),
            Err(InstallError::EmptyPackage)
        );
        let oversized = InstallSource::ImportPackage {
            name: "batch-export".to_string(),
            bytes: vec![0u8; MAX_PACKAGE_BYTES + 1],
        };
        assert_eq!(
            PluginInstallations::new().propose(oversized, &manifest.to_json()),
            Err(InstallError::PackageTooLarge)
        );
        let at_bound = InstallSource::ImportPackage {
            name: "batch-export".to_string(),
            bytes: vec![7u8; MAX_PACKAGE_BYTES],
        };
        assert!(PluginInstallations::new()
            .propose(at_bound, &manifest.to_json())
            .is_ok());
        let bad_name = InstallSource::ImportPackage {
            name: "Bad Name".to_string(),
            bytes: b"payload".to_vec(),
        };
        assert_eq!(
            PluginInstallations::new().propose(bad_name, &manifest.to_json()),
            Err(InstallError::InvalidPackageName)
        );
    }

    #[test]
    fn malformed_and_oversized_manifests_are_refused() {
        let registry = PluginInstallations::new();
        let source = package_source("batch-export");
        assert_eq!(
            registry.propose(source.clone(), "{not json"),
            Err(InstallError::InvalidManifest("invalid_json"))
        );
        let manifest = sample_manifest("batch-export");
        let mut value: Value = serde_json::from_str(&manifest.to_json()).expect("manifest JSON");
        value["name"] = json!("other-plugin");
        assert_eq!(
            registry.propose(source.clone(), &value.to_string()),
            Err(InstallError::InvalidManifest("digest_mismatch"))
        );
        let long_text = format!("{}{}", manifest.to_json(), " ".repeat(MAX_MANIFEST_BYTES));
        assert_eq!(
            registry.propose(source, &long_text),
            Err(InstallError::ManifestTooLarge)
        );
        assert!(registry.is_empty());
    }

    #[test]
    fn propose_does_not_mutate_and_exposes_display_data() {
        let registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        let proposal = propose_local(&registry, "plugins/batch-export", &manifest)
            .expect("valid proposal");
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert_eq!(proposal.manifest(), &manifest);
        assert_eq!(
            proposal.permissions(),
            &[
                Permission::LocalRead,
                Permission::LocalEdit,
                Permission::Paid,
                Permission::WriteDisk,
            ][..]
        );
        let summary = proposal.permission_summary();
        assert!(summary.contains("local_read"));
        assert!(summary.contains("paid*"));
        assert!(summary.contains("needs user grant"));
        assert!(summary.len() <= MAX_SUMMARY_BYTES);
        assert_eq!(proposal.relative_path(), "plugins/batch-export");

        let second = propose_local(&registry, "plugins/batch-export", &manifest)
            .expect("propose stays pure");
        assert_eq!(proposal, second);
        assert_eq!(registry.changes().len(), 0);
    }

    #[test]
    fn manifest_mismatch_is_refused_for_both_sources() {
        let registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        assert_eq!(
            registry.propose(package_source("other-name"), &manifest.to_json()),
            Err(InstallError::ManifestMismatch)
        );
        assert_eq!(
            propose_local(&registry, "plugins/other-name", &manifest),
            Err(InstallError::ManifestMismatch)
        );
    }

    #[test]
    fn commit_installs_disabled_by_default_and_records_the_change() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        let proposal = propose_local(&registry, "plugins/batch-export", &manifest)
            .expect("valid proposal");
        assert_eq!(registry.commit(proposal, 1_000), Ok(()));
        assert_eq!(registry.len(), 1);
        assert!(!registry.is_enabled("batch-export"));
        let installed = registry.get("batch-export").expect("installed");
        assert_eq!(installed.manifest, manifest);
        assert_eq!(installed.relative_path, "plugins/batch-export");
        assert_eq!(installed.source_kind, SourceKind::LocalDirectory);
        assert_eq!(installed.installed_at_ms, 1_000);
        assert_eq!(
            registry.changes(),
            &[Change {
                timestamp_ms: 1_000,
                kind: ChangeKind::Installed,
                plugin: "batch-export".to_string(),
                relative_path: "plugins/batch-export".to_string(),
            }][..]
        );
    }

    #[test]
    fn duplicate_id_and_source_path_are_refused() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "plugins/batch-export", &manifest, 100)
            .expect("first install");
        assert_eq!(
            propose_local(&registry, "plugins/batch-export", &manifest),
            Err(InstallError::DuplicateInstall)
        );
        assert_eq!(
            commit_local(&mut registry, "other/batch-export", &manifest, 200),
            Err(InstallError::DuplicateInstall)
        );
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.changes().len(), 1);
    }

    #[test]
    fn installation_limit_is_enforced() {
        let mut registry = PluginInstallations::new();
        for index in 0..MAX_INSTALLATIONS {
            let name = format!("plugin-{index}");
            let manifest = sample_manifest(&name);
            commit_local(&mut registry, &name, &manifest, index as u64)
                .expect("within the limit");
        }
        assert_eq!(registry.len(), MAX_INSTALLATIONS);
        let overflow = sample_manifest("overflow-plugin");
        assert_eq!(
            commit_local(&mut registry, "overflow-plugin", &overflow, 999),
            Err(InstallError::InstallationLimit)
        );
        assert_eq!(registry.len(), MAX_INSTALLATIONS);
    }

    #[test]
    fn enable_disable_and_no_op_handling() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "batch-export", &manifest, 10).expect("install");
        assert_eq!(
            registry.set_enabled("missing-plugin", true, 20),
            Err(InstallError::UnknownPlugin)
        );
        assert!(!registry.is_enabled("missing-plugin"));
        assert_eq!(registry.set_enabled("batch-export", true, 20), Ok(()));
        assert!(registry.is_enabled("batch-export"));
        assert_eq!(registry.set_enabled("batch-export", true, 30), Ok(()));
        assert_eq!(registry.changes().len(), 2, "a no-op is not recorded");
        assert_eq!(registry.changes()[1].kind, ChangeKind::Enabled);
        assert_eq!(registry.set_enabled("batch-export", false, 40), Ok(()));
        assert!(!registry.is_enabled("batch-export"));
        assert_eq!(registry.set_enabled("batch-export", false, 50), Ok(()));
        assert_eq!(registry.changes().len(), 3);
        assert_eq!(registry.changes()[2].kind, ChangeKind::Disabled);
    }

    #[test]
    fn uninstall_and_reinstall_are_allowed() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "plugins/batch-export", &manifest, 10).expect("install");
        assert!(registry.set_enabled("batch-export", true, 20).is_ok());
        assert_eq!(registry.uninstall("missing-plugin", 30), Err(InstallError::UnknownPlugin));
        assert_eq!(registry.uninstall("batch-export", 30), Ok(()));
        assert!(registry.is_empty());
        assert!(registry.get("batch-export").is_none());
        assert_eq!(registry.permissions_of("batch-export"), None);
        assert!(!registry.is_enabled("batch-export"));

        let proposal = registry
            .propose(package_source("batch-export"), &manifest.to_json())
            .expect("path is free again");
        assert_eq!(proposal.source_kind(), SourceKind::ImportPackage);
        assert_eq!(registry.commit(proposal, 40), Ok(()));
        assert_eq!(registry.len(), 1);
        assert!(!registry.is_enabled("batch-export"));
        assert_eq!(registry.get("batch-export").map(|i| i.source_kind), Some(SourceKind::ImportPackage));
    }

    #[test]
    fn change_log_is_ordered_bounded_and_skips_no_ops() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "batch-export", &manifest, 1).expect("install");
        for step in 0..(MAX_CHANGE_LOG + 10) {
            let enabled = step % 2 == 0;
            assert_eq!(registry.set_enabled("batch-export", enabled, step as u64 + 2), Ok(()));
        }
        assert_eq!(registry.changes().len(), MAX_CHANGE_LOG);
        let first = registry.changes()[0].clone();
        assert_eq!(first.kind, ChangeKind::Enabled);
        assert_eq!(first.timestamp_ms, 12, "the oldest entries were dropped");
        let last = registry.changes()[MAX_CHANGE_LOG - 1].clone();
        assert_eq!(last.kind, ChangeKind::Disabled);
        assert_eq!(last.timestamp_ms, (MAX_CHANGE_LOG + 10) as u64 + 1);
        for window in registry.changes().windows(2) {
            assert!(window[0].timestamp_ms < window[1].timestamp_ms, "oldest first");
        }
    }

    #[test]
    fn accessors_report_installed_permissions() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        assert!(registry.all().is_empty());
        commit_local(&mut registry, "batch-export", &manifest, 1).expect("install");
        assert_eq!(registry.all().len(), 1);
        assert_eq!(registry.permissions_of("batch-export"), Some(manifest.permissions.as_slice()));
        assert_eq!(registry.permissions_of("missing-plugin"), None);
    }

    #[test]
    fn export_round_trip_preserves_enabled_permissions_and_manifest() {
        let mut registry = PluginInstallations::new();
        let first = sample_manifest("batch-export");
        let second = sample_manifest("draft-helper");
        commit_local(&mut registry, "plugins/batch-export", &first, 100).expect("install");
        assert_eq!(registry.set_enabled("batch-export", true, 110), Ok(()));
        let package = registry
            .propose(package_source("draft-helper"), &second.to_json())
            .expect("package proposal");
        assert_eq!(registry.commit(package, 120), Ok(()));
        assert_eq!(registry.set_enabled("draft-helper", true, 130), Ok(()));
        assert_eq!(registry.set_enabled("draft-helper", false, 140), Ok(()));
        assert!(registry.export_json().len() <= MAX_EXPORT_BYTES);

        let loaded = PluginInstallations::from_export(&registry.export_json()).expect("round trip");
        assert_eq!(loaded.all(), registry.all());
        assert_eq!(loaded.len(), 2);
        assert!(loaded.is_enabled("batch-export"));
        assert!(!loaded.is_enabled("draft-helper"));
        assert_eq!(loaded.permissions_of("batch-export"), Some(first.permissions.as_slice()));
        assert_eq!(loaded.permissions_of("draft-helper"), Some(second.permissions.as_slice()));
        assert_eq!(loaded.get("draft-helper").map(|i| i.source_kind), Some(SourceKind::ImportPackage));
        assert_eq!(loaded.get("batch-export").map(|i| i.installed_at_ms), Some(100));
        assert!(loaded.changes().is_empty(), "the change log is in-memory only");

        let mut replaced = PluginInstallations::new();
        assert_eq!(replaced.import_export(&registry.export_json()), Ok(()));
        assert_eq!(replaced, loaded);
    }

    #[test]
    fn strict_export_parsing_refuses_unknown_fields_versions_and_types() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "batch-export", &manifest, 1).expect("install");
        let base = export_value(&registry);
        let text = base.to_string();

        assert_eq!(
            PluginInstallations::from_export("{"),
            Err(InstallError::InvalidJson)
        );
        assert_eq!(
            PluginInstallations::from_export("[]"),
            Err(InstallError::NotObject)
        );
        assert_eq!(
            PluginInstallations::from_export(&"x".repeat(MAX_EXPORT_BYTES + 1)),
            Err(InstallError::ExportTooLarge)
        );
        let mut unknown_root = base.clone();
        unknown_root["extra"] = json!(1);
        assert_eq!(
            PluginInstallations::from_export(&unknown_root.to_string()),
            Err(InstallError::UnknownField)
        );
        let mut version = base.clone();
        version["version"] = json!(2);
        assert_eq!(
            PluginInstallations::from_export(&version.to_string()),
            Err(InstallError::UnsupportedVersion(2))
        );
        let mut bad_version = base.clone();
        bad_version["version"] = json!("1");
        assert_eq!(
            PluginInstallations::from_export(&bad_version.to_string()),
            Err(InstallError::WrongType("version"))
        );
        let mut missing_version = base.clone();
        let _ = missing_version.as_object_mut().expect("object").remove("version");
        assert_eq!(
            PluginInstallations::from_export(&missing_version.to_string()),
            Err(InstallError::MissingField("version"))
        );
        let mut unknown_record = base.clone();
        unknown_record["installations"][0]["extra"] = json!(true);
        assert_eq!(
            PluginInstallations::from_export(&unknown_record.to_string()),
            Err(InstallError::UnknownField)
        );
        let mut bad_enabled = base.clone();
        bad_enabled["installations"][0]["enabled"] = json!("false");
        assert_eq!(
            PluginInstallations::from_export(&bad_enabled.to_string()),
            Err(InstallError::WrongType("enabled"))
        );
        let mut missing_timestamp = base.clone();
        let items = missing_timestamp
            .as_object_mut()
            .expect("object")
            .get_mut("installations")
            .expect("installations")
            .as_array_mut()
            .expect("array");
        let _ = items[0]
            .as_object_mut()
            .expect("record")
            .remove("installed_at_ms");
        assert_eq!(
            PluginInstallations::from_export(&missing_timestamp.to_string()),
            Err(InstallError::MissingField("installed_at_ms"))
        );
        let mut bad_items = base.clone();
        bad_items["installations"] = json!({});
        assert_eq!(
            PluginInstallations::from_export(&bad_items.to_string()),
            Err(InstallError::WrongType("installations"))
        );
        let parsed = PluginInstallations::from_export(&text).expect("round trip");
        assert_eq!(parsed.installations, registry.installations);
        assert!(parsed.changes().is_empty(), "the change log is in-memory only");
    }

    #[test]
    fn strict_export_parsing_refuses_duplicates_unsafe_paths_and_bad_manifests() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "batch-export", &manifest, 1).expect("install");
        let base = export_value(&registry);
        let first_record = base["installations"][0].clone();

        let mut duplicate = base.clone();
        duplicate["installations"].as_array_mut().expect("array").push(first_record.clone());
        assert_eq!(
            PluginInstallations::from_export(&duplicate.to_string()),
            Err(InstallError::DuplicateInstall)
        );

        let mut unsafe_path = base.clone();
        unsafe_path["installations"][0]["relative_path"] = json!("../batch-export");
        assert_eq!(
            PluginInstallations::from_export(&unsafe_path.to_string()),
            Err(InstallError::UnsafePath)
        );

        let mut bad_manifest = base.clone();
        bad_manifest["installations"][0]["manifest"]["digest"] = json!("sha256:wrong");
        assert_eq!(
            PluginInstallations::from_export(&bad_manifest.to_string()),
            Err(InstallError::InvalidManifest("invalid_digest"))
        );

        let mut mismatched_id = base.clone();
        mismatched_id["installations"][0]["id"] = json!("other-name");
        assert_eq!(
            PluginInstallations::from_export(&mismatched_id.to_string()),
            Err(InstallError::ManifestMismatch)
        );

        let mut bad_kind = base.clone();
        bad_kind["installations"][0]["source_kind"] = json!("remote_url");
        assert_eq!(
            PluginInstallations::from_export(&bad_kind.to_string()),
            Err(InstallError::InvalidSourceKind)
        );

        let mut bad_id = base.clone();
        bad_id["installations"][0]["id"] = json!("Bad Id");
        assert_eq!(
            PluginInstallations::from_export(&bad_id.to_string()),
            Err(InstallError::InvalidPluginId)
        );

        let mut path_mismatch = base.clone();
        path_mismatch["installations"][0]["relative_path"] = json!("other-name");
        assert_eq!(
            PluginInstallations::from_export(&path_mismatch.to_string()),
            Err(InstallError::ManifestMismatch)
        );

        let mut too_many = json!({"version": 1, "installations": []});
        too_many["installations"] = json!(vec![first_record; MAX_INSTALLATIONS + 1]);
        assert_eq!(
            PluginInstallations::from_export(&too_many.to_string()),
            Err(InstallError::InstallationLimit)
        );
    }

    #[test]
    fn failed_import_preserves_the_existing_registry() {
        let mut registry = PluginInstallations::new();
        let manifest = sample_manifest("batch-export");
        commit_local(&mut registry, "batch-export", &manifest, 100).expect("install");
        assert_eq!(registry.set_enabled("batch-export", true, 200), Ok(()));
        let before = registry.export_json();

        assert_eq!(
            registry.import_export("{\"version\":99,\"installations\":[]}"),
            Err(InstallError::UnsupportedVersion(99))
        );
        assert_eq!(registry.export_json(), before);
        assert!(registry.is_enabled("batch-export"));
        assert_eq!(registry.changes().len(), 2);
    }

    #[test]
    fn error_codes_are_unique_snake_case_and_display_is_english() {
        let errors = all_errors();
        let mut codes: Vec<&str> = errors.iter().map(|error| error.code()).collect();
        assert_eq!(codes.len(), 20);
        for code in &codes {
            assert!(!code.is_empty());
            assert!(code
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        }
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 20);
        for error in &errors {
            let message = error.to_string();
            assert!(!message.is_empty());
            assert!(message.is_ascii(), "{message}");
        }
        fn as_error<E: std::error::Error>(_: &E) {}
        as_error(&InstallError::UnsafePath);
    }

    #[test]
    fn source_kinds_and_change_kinds_have_stable_names() {
        assert_eq!(
            SourceKind::ALL.iter().map(|k| k.name()).collect::<Vec<_>>(),
            vec!["local_directory", "import_package"]
        );
        for kind in SourceKind::ALL {
            assert_eq!(SourceKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(SourceKind::parse("network"), None);
        assert_eq!(
            ChangeKind::ALL.iter().map(|k| k.name()).collect::<Vec<_>>(),
            vec!["installed", "enabled", "disabled", "uninstalled"]
        );
        assert_eq!(
            summarize_permissions(&[]),
            ""
        );
    }
}
