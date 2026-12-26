//! Plugin capability gate (E24).
//!
//! Connects the permissions a plugin manifest declares
//! ([`super::plugin_manifest`]) to the assistant tool contract
//! ([`super::tool_registry`]). A plugin is registered with every
//! permission off; the manifest only names what the plugin may ask for,
//! never what it is allowed to do. Only an explicit host call,
//! [`PluginGate::grant`], turns a declared permission on, and
//! [`PluginGate::revoke`] turns it off again. Both take effect on the
//! next [`PluginGate::authorize`] call.
//!
//! Self-authorization is impossible by construction: [`PluginGate::register`]
//! accepts a [`PluginManifest`] and installs it with [`UserGrants::none`],
//! no method reads grants from manifest content, and the only mutating
//! methods that enable a permission are `grant` and `revoke`. A plugin
//! and a model never call them; the host does, after the user agreed.
//!
//! Tool classes map onto the five manifest permissions:
//! - `read_only` tools need `local_read`;
//! - `layout_draft` tools need `local_edit`;
//! - `paid_image` tools need `paid` and `outbound`;
//! - `disk_output` tools need `write_disk`.
//!
//! [`PluginGate::authorize`] refuses a call when the manifest does not
//! declare those permissions ([`GateError::ToolNotCovered`]) or when the
//! user has not granted them ([`GateError::MissingPermissions`]). Only
//! after both checks pass does it build the effective tool grants (the
//! user's grants intersected with the manifest ceiling through
//! [`PluginManifest::effective_grants`]) and hand the call to
//! [`super::tool_registry::validate_call`], so argument shape, forbidden
//! fields, path rules and budget consumption are never bypassed.
//!
//! Every actual grant or revoke is recorded in a bounded in-memory
//! change log ([`MAX_CHANGES`]); registration and no-op changes append
//! nothing. Timestamps are supplied by the caller: this module reads no
//! clock, touches no file system, opens no network connection and is
//! safe for a wasm32 build.

use std::fmt;

use super::plugin_manifest::{valid_name, Permission, PluginManifest};
use super::tool_registry::{
    validate_call, AuthorizedCall, CallBudget, Grant, Grants, Tool, ToolClass, ToolError,
};

/// Most plugins the gate holds at once.
pub const MAX_PLUGINS: usize = 64;

/// Most authorization changes the in-memory log keeps; recording past
/// this drops the oldest record.
pub const MAX_CHANGES: usize = 1024;

/// Longest unknown tool name a refusal echoes back, in bytes.
pub const MAX_ECHOED_TOOL_NAME: usize = 64;

/// Placeholder carried instead of an unknown tool name that is longer
/// than [`MAX_ECHOED_TOOL_NAME`] or carries a non-printable character.
pub const NO_TOOL_NAME_ECHO: &str = "<tool name not echoed>";

const READ_PERMISSIONS: &[Permission] = &[Permission::LocalRead];
const EDIT_PERMISSIONS: &[Permission] = &[Permission::LocalEdit];
const PAID_PERMISSIONS: &[Permission] = &[Permission::Paid, Permission::Outbound];
const DISK_PERMISSIONS: &[Permission] = &[Permission::WriteDisk];

/// The permissions a call to `tool` needs: its class permission plus
/// every user grant the tool contract lists. The result is non-empty
/// and has no duplicates, in a stable order (`paid` then `outbound` for
/// paid image tools).
pub fn required_permissions(tool: Tool) -> &'static [Permission] {
    match tool.class() {
        ToolClass::ReadOnly => READ_PERMISSIONS,
        ToolClass::LayoutDraft => EDIT_PERMISSIONS,
        ToolClass::PaidImage => PAID_PERMISSIONS,
        ToolClass::DiskOutput => DISK_PERMISSIONS,
    }
}

/// What the user has explicitly allowed one plugin to do. Every
/// permission starts off; the only way to change a set held by a
/// [`PluginGate`] is [`PluginGate::grant`] or [`PluginGate::revoke`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UserGrants {
    local_read: bool,
    local_edit: bool,
    paid: bool,
    outbound: bool,
    write_disk: bool,
}

impl UserGrants {
    /// No permission granted.
    pub fn none() -> UserGrants {
        UserGrants::default()
    }

    /// Whether the user has explicitly granted `permission`.
    pub fn allows(&self, permission: Permission) -> bool {
        match permission {
            Permission::LocalRead => self.local_read,
            Permission::LocalEdit => self.local_edit,
            Permission::Paid => self.paid,
            Permission::Outbound => self.outbound,
            Permission::WriteDisk => self.write_disk,
        }
    }

    /// The explicitly granted permissions in [`Permission::ALL`] order.
    pub fn granted(&self) -> Vec<Permission> {
        Permission::ALL
            .into_iter()
            .filter(|permission| self.allows(*permission))
            .collect()
    }

    /// The permissions of `permissions` the user has not granted, in
    /// their original order.
    pub fn missing(&self, permissions: &[Permission]) -> Vec<Permission> {
        permissions
            .iter()
            .copied()
            .filter(|permission| !self.allows(*permission))
            .collect()
    }

    /// The tool contract grants these permissions map to. Read and
    /// draft permissions need no grant. The result is not the manifest
    /// ceiling; intersect it with the manifest through
    /// [`PluginManifest::effective_grants`] before calling the tool
    /// contract.
    pub fn tool_grants(&self) -> Grants {
        let mut grants = Grants::none();
        if self.paid {
            grants.grant(Grant::Paid);
        }
        if self.outbound {
            grants.grant(Grant::Outbound);
        }
        if self.write_disk {
            grants.grant(Grant::WriteDisk);
        }
        grants
    }

    fn set(&mut self, permission: Permission, allowed: bool) {
        match permission {
            Permission::LocalRead => self.local_read = allowed,
            Permission::LocalEdit => self.local_edit = allowed,
            Permission::Paid => self.paid = allowed,
            Permission::Outbound => self.outbound = allowed,
            Permission::WriteDisk => self.write_disk = allowed,
        }
    }
}

/// What a recorded authorization change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeAction {
    /// The user granted the permission.
    Granted,
    /// The user revoked the permission.
    Revoked,
}

impl ChangeAction {
    /// Every action, in documentation order.
    pub const ALL: [ChangeAction; 2] = [ChangeAction::Granted, ChangeAction::Revoked];

    /// The action's name in logs and tests.
    pub fn name(self) -> &'static str {
        match self {
            ChangeAction::Granted => "granted",
            ChangeAction::Revoked => "revoked",
        }
    }

    /// The action named `name`, if it is one of [`ChangeAction::ALL`].
    pub fn parse(name: &str) -> Option<ChangeAction> {
        ChangeAction::ALL
            .into_iter()
            .find(|action| action.name() == name)
    }
}

/// One recorded grant or revoke. `plugin` is always a validated plugin
/// identifier and `timestamp_ms` is the caller's time, never a clock
/// read by this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRecord {
    pub timestamp_ms: u64,
    pub plugin: String,
    pub permission: Permission,
    pub action: ChangeAction,
}

/// Why the gate refused a registration, a permission change or a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateError {
    /// The plugin identifier is not a valid plugin name (empty, too
    /// long, wrong characters or a malformed manifest name).
    InvalidPlugin,
    /// No plugin with this identifier is registered.
    UnknownPlugin(String),
    /// A plugin with this identifier is already registered.
    DuplicatePlugin(String),
    /// The gate already holds [`MAX_PLUGINS`] plugins.
    TooManyPlugins,
    /// The manifest does not declare the permission, so the user cannot
    /// grant or revoke it.
    PermissionNotDeclared(Permission),
    /// The manifest does not declare every permission the tool needs;
    /// the tool is outside the plugin's declared ceiling. `missing`
    /// lists the undeclared permissions in required order.
    ToolNotCovered {
        tool: Tool,
        missing: Vec<Permission>,
    },
    /// The manifest covers the tool but the user has not granted every
    /// permission it needs. `missing` lists them in required order.
    MissingPermissions {
        tool: Tool,
        missing: Vec<Permission>,
    },
    /// [`super::tool_registry::validate_call`] refused the call: unknown tool
    /// name, malformed or oversized arguments, forbidden field, path in
    /// a path-sensitive tool, or exhausted budget. An unknown tool name
    /// is echoed only when it is at most [`MAX_ECHOED_TOOL_NAME`] bytes
    /// of printable ASCII; anything else becomes [`NO_TOOL_NAME_ECHO`],
    /// so an error never echoes unbounded or control-character input.
    Tool(ToolError),
}

impl GateError {
    /// A stable short snake_case code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            GateError::InvalidPlugin => "invalid_plugin",
            GateError::UnknownPlugin(_) => "unknown_plugin",
            GateError::DuplicatePlugin(_) => "duplicate_plugin",
            GateError::TooManyPlugins => "too_many_plugins",
            GateError::PermissionNotDeclared(_) => "permission_not_declared",
            GateError::ToolNotCovered { .. } => "tool_not_covered",
            GateError::MissingPermissions { .. } => "missing_permissions",
            GateError::Tool(_) => "tool_refused",
        }
    }
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GateError::InvalidPlugin => write!(f, "invalid plugin id"),
            GateError::UnknownPlugin(plugin) => write!(f, "plugin {plugin} is not registered"),
            GateError::DuplicatePlugin(plugin) => {
                write!(f, "plugin {plugin} is already registered")
            }
            GateError::TooManyPlugins => write!(f, "plugin gate is full"),
            GateError::PermissionNotDeclared(permission) => {
                write!(f, "manifest does not declare permission {}", permission.name())
            }
            GateError::ToolNotCovered { tool, missing } => {
                write!(f, "manifest does not cover tool {}", tool.name())?;
                write_permissions(f, missing)
            }
            GateError::MissingPermissions { tool, missing } => {
                write!(f, "tool {} is not authorized: missing permissions", tool.name())?;
                write_permissions(f, missing)
            }
            GateError::Tool(error) => write!(f, "tool call refused: {}", error.code()),
        }
    }
}

impl std::error::Error for GateError {}

fn write_permissions(f: &mut fmt::Formatter<'_>, permissions: &[Permission]) -> fmt::Result {
    if permissions.is_empty() {
        return Ok(());
    }
    write!(f, " (")?;
    for (index, permission) in permissions.iter().enumerate() {
        if index > 0 {
            write!(f, ", ")?;
        }
        write!(f, "{}", permission.name())?;
    }
    write!(f, ")")
}

/// The unknown tool name to put in an error: echoed when it is at most
/// [`MAX_ECHOED_TOOL_NAME`] bytes of printable ASCII, otherwise
/// [`NO_TOOL_NAME_ECHO`].
fn echoed_tool_name(tool_name: &str) -> String {
    if tool_name.len() <= MAX_ECHOED_TOOL_NAME
        && tool_name.bytes().all(|byte| byte.is_ascii_graphic())
    {
        tool_name.to_string()
    } else {
        NO_TOOL_NAME_ECHO.to_string()
    }
}

#[derive(Debug, Clone)]
struct PluginEntry {
    manifest: PluginManifest,
    grants: UserGrants,
}

/// The plugin capability gate: registered manifests, per-plugin user
/// grants and a bounded authorization change log.
#[derive(Debug, Clone)]
pub struct PluginGate {
    plugins: Vec<PluginEntry>,
    changes: Vec<ChangeRecord>,
}

impl Default for PluginGate {
    fn default() -> PluginGate {
        PluginGate::new()
    }
}

impl PluginGate {
    /// An empty gate with no plugins and no change records.
    pub fn new() -> PluginGate {
        PluginGate {
            plugins: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// Register a manifest with every permission off.
    ///
    /// The plugin identifier must be valid
    /// ([`super::plugin_manifest::valid_name`]), must not already be registered
    /// and the gate must hold fewer than [`MAX_PLUGINS`] plugins.
    /// Registration never enables a permission, never reads grants from
    /// the manifest and appends no change record. Re-registering an
    /// existing identifier is refused with [`GateError::DuplicatePlugin`]
    /// and leaves the existing entry and its grants untouched.
    pub fn register(&mut self, manifest: PluginManifest) -> Result<(), GateError> {
        if !valid_name(&manifest.name) {
            return Err(GateError::InvalidPlugin);
        }
        if self
            .plugins
            .iter()
            .any(|entry| entry.manifest.name == manifest.name)
        {
            return Err(GateError::DuplicatePlugin(manifest.name));
        }
        if self.plugins.len() >= MAX_PLUGINS {
            return Err(GateError::TooManyPlugins);
        }
        self.plugins.push(PluginEntry {
            manifest,
            grants: UserGrants::none(),
        });
        Ok(())
    }

    /// Grant a declared permission to a registered plugin after the user
    /// agreed. Takes effect on the next [`PluginGate::authorize`] call.
    ///
    /// Returns `Ok(true)` when the permission changed from off to on and
    /// a [`ChangeRecord`] was appended, or `Ok(false)` when it was
    /// already granted (a no-op, nothing recorded). The permission must
    /// be declared by the manifest; anything else returns
    /// [`GateError::PermissionNotDeclared`].
    pub fn grant(
        &mut self,
        plugin: &str,
        permission: Permission,
        timestamp_ms: u64,
    ) -> Result<bool, GateError> {
        self.set_permission(plugin, permission, ChangeAction::Granted, timestamp_ms)
    }

    /// Revoke a declared permission from a registered plugin after the
    /// user agreed. Takes effect on the next [`PluginGate::authorize`]
    /// call.
    ///
    /// Returns `Ok(true)` when the permission changed from on to off and
    /// a [`ChangeRecord`] was appended, or `Ok(false)` when it was
    /// already off (a no-op, nothing recorded). The permission must be
    /// declared by the manifest; anything else returns
    /// [`GateError::PermissionNotDeclared`].
    pub fn revoke(
        &mut self,
        plugin: &str,
        permission: Permission,
        timestamp_ms: u64,
    ) -> Result<bool, GateError> {
        self.set_permission(plugin, permission, ChangeAction::Revoked, timestamp_ms)
    }

    /// Authorize a tool call proposed for `plugin`.
    ///
    /// Checks run in this order: the plugin is registered, the tool name
    /// is one of the contract's tools, the manifest declares every
    /// permission the tool needs, the user has granted every one of
    /// them, and finally [`super::tool_registry::validate_call`] checks the
    /// arguments, forbidden fields, path rules and budget. A refused
    /// call consumes no budget; a call that passes returns the
    /// [`AuthorizedCall`] and consumes one budget unit. An unknown tool
    /// name is echoed in the error only within [`MAX_ECHOED_TOOL_NAME`]
    /// bytes of printable ASCII.
    pub fn authorize(
        &self,
        plugin: &str,
        tool_name: &str,
        arguments: &str,
        budget: &mut CallBudget,
    ) -> Result<AuthorizedCall, GateError> {
        let entry = self.entry(plugin)?;
        let tool = Tool::parse(tool_name).ok_or_else(|| {
            GateError::Tool(ToolError::UnknownTool(echoed_tool_name(tool_name)))
        })?;
        let required = required_permissions(tool);
        let missing_declared: Vec<Permission> = required
            .iter()
            .copied()
            .filter(|permission| !entry.manifest.has_permission(*permission))
            .collect();
        if !missing_declared.is_empty() || !entry.manifest.covers_tool(tool) {
            return Err(GateError::ToolNotCovered {
                tool,
                missing: missing_declared,
            });
        }
        let missing_user: Vec<Permission> = required
            .iter()
            .copied()
            .filter(|permission| !entry.grants.allows(*permission))
            .collect();
        if !missing_user.is_empty() {
            return Err(GateError::MissingPermissions {
                tool,
                missing: missing_user,
            });
        }
        let effective = entry.manifest.effective_grants(&entry.grants.tool_grants());
        let call =
            validate_call(tool_name, arguments, &effective, budget).map_err(GateError::Tool)?;
        Ok(call)
    }

    /// How many plugins are registered.
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// Whether no plugin is registered.
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// The registered manifest of `plugin`, or `None` when the
    /// identifier is invalid or not registered.
    pub fn manifest(&self, plugin: &str) -> Option<&PluginManifest> {
        if !valid_name(plugin) {
            return None;
        }
        self.plugins
            .iter()
            .find(|entry| entry.manifest.name == plugin)
            .map(|entry| &entry.manifest)
    }

    /// The explicit user grants of `plugin`.
    pub fn grants(&self, plugin: &str) -> Result<UserGrants, GateError> {
        Ok(self.entry(plugin)?.grants)
    }

    /// Whether `permission` is both declared by the manifest and
    /// granted by the user, which is what the manifest ceiling and the
    /// user's decision together allow.
    pub fn is_authorized(&self, plugin: &str, permission: Permission) -> Result<bool, GateError> {
        let entry = self.entry(plugin)?;
        Ok(entry.manifest.has_permission(permission) && entry.grants.allows(permission))
    }

    /// The permissions currently effective for `plugin`: declared by the
    /// manifest and granted by the user, in [`Permission::ALL`] order.
    pub fn effective_permissions(&self, plugin: &str) -> Result<Vec<Permission>, GateError> {
        let entry = self.entry(plugin)?;
        Ok(Permission::ALL
            .into_iter()
            .filter(|permission| {
                entry.manifest.has_permission(*permission) && entry.grants.allows(*permission)
            })
            .collect())
    }

    /// The permissions `tool` still needs from `plugin` before it may
    /// run: every required permission that is undeclared, ungranted or
    /// both, in required order.
    pub fn missing_permissions(
        &self,
        plugin: &str,
        tool: Tool,
    ) -> Result<Vec<Permission>, GateError> {
        let entry = self.entry(plugin)?;
        Ok(required_permissions(tool)
            .iter()
            .copied()
            .filter(|permission| {
                !entry.manifest.has_permission(*permission) || !entry.grants.allows(*permission)
            })
            .collect())
    }

    /// The authorization change log, from oldest to newest, at most
    /// [`MAX_CHANGES`] records.
    pub fn changes(&self) -> &[ChangeRecord] {
        &self.changes
    }

    /// How many authorization change records are kept.
    pub fn change_count(&self) -> usize {
        self.changes.len()
    }

    /// The kept change records for `plugin`, from oldest to newest.
    pub fn changes_for(&self, plugin: &str) -> Vec<&ChangeRecord> {
        self.changes
            .iter()
            .filter(|change| change.plugin == plugin)
            .collect()
    }

    fn entry(&self, plugin: &str) -> Result<&PluginEntry, GateError> {
        if !valid_name(plugin) {
            return Err(GateError::InvalidPlugin);
        }
        self.plugins
            .iter()
            .find(|entry| entry.manifest.name == plugin)
            .ok_or_else(|| GateError::UnknownPlugin(plugin.to_string()))
    }

    fn set_permission(
        &mut self,
        plugin: &str,
        permission: Permission,
        action: ChangeAction,
        timestamp_ms: u64,
    ) -> Result<bool, GateError> {
        if !valid_name(plugin) {
            return Err(GateError::InvalidPlugin);
        }
        let wanted = matches!(action, ChangeAction::Granted);
        let changed = {
            let entry = self
                .plugins
                .iter_mut()
                .find(|entry| entry.manifest.name == plugin)
                .ok_or_else(|| GateError::UnknownPlugin(plugin.to_string()))?;
            if !entry.manifest.has_permission(permission) {
                return Err(GateError::PermissionNotDeclared(permission));
            }
            let currently = entry.grants.allows(permission);
            if currently == wanted {
                false
            } else {
                entry.grants.set(permission, wanted);
                true
            }
        };
        if changed {
            self.push_change(plugin, permission, action, timestamp_ms);
        }
        Ok(changed)
    }

    fn push_change(
        &mut self,
        plugin: &str,
        permission: Permission,
        action: ChangeAction,
        timestamp_ms: u64,
    ) {
        self.changes.push(ChangeRecord {
            timestamp_ms,
            plugin: plugin.to_string(),
            permission,
            action,
        });
        if self.changes.len() > MAX_CHANGES {
            let overflow = self.changes.len() - MAX_CHANGES;
            self.changes.drain(..overflow);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::plugin_manifest::{Version, MAX_NAME_LEN};
    use super::super::tool_registry::{MAX_ARGUMENT_BYTES, MAX_TOOL_CALLS_PER_ORDER};
    use super::*;

    fn manifest(name: &str, permissions: &[Permission]) -> PluginManifest {
        let built = PluginManifest::new(
            name,
            Version::new(1, 0, 0),
            "dist/main.js",
            permissions,
            None,
        )
        .expect("valid manifest");
        PluginManifest::parse(&built.to_json()).expect("manifest round trip")
    }

    fn full_manifest() -> PluginManifest {
        manifest("batch-export", &Permission::ALL)
    }

    fn gate_with(manifest: PluginManifest) -> PluginGate {
        let mut gate = PluginGate::new();
        gate.register(manifest).expect("register");
        gate
    }

    fn gate_with_all() -> PluginGate {
        gate_with(full_manifest())
    }

    fn grant_all(gate: &mut PluginGate, plugin: &str, timestamp_ms: u64) {
        for permission in Permission::ALL {
            assert!(
                gate.grant(plugin, permission, timestamp_ms)
                    .expect("declared permission"),
                "{permission:?}"
            );
        }
    }

    #[test]
    fn registration_installs_every_permission_off() {
        let mut gate = PluginGate::new();
        assert!(gate.is_empty());
        assert_eq!(gate.len(), 0);
        assert!(gate.changes().is_empty());

        gate.register(full_manifest()).expect("register");
        assert!(!gate.is_empty());
        assert_eq!(gate.len(), 1);
        assert!(
            gate.changes().is_empty(),
            "registration records no authorization change"
        );
        let registered = gate.manifest("batch-export").expect("registered manifest");
        assert_eq!(registered.name, "batch-export");
        assert_eq!(registered.permissions.len(), Permission::ALL.len());

        let grants = gate.grants("batch-export").expect("grants");
        assert_eq!(grants, UserGrants::none());
        for permission in Permission::ALL {
            assert!(!grants.allows(permission), "{permission:?}");
            assert!(
                !gate
                    .is_authorized("batch-export", permission)
                    .expect("authorized query"),
                "{permission:?}"
            );
        }
        assert!(gate
            .effective_permissions("batch-export")
            .expect("effective")
            .is_empty());
    }

    #[test]
    fn default_deny_refuses_every_tool_without_consuming_budget() {
        let gate = gate_with_all();
        let mut budget = CallBudget::new();
        for tool in Tool::ALL {
            let expected = required_permissions(tool).to_vec();
            let error = gate
                .authorize("batch-export", tool.name(), "{}", &mut budget)
                .expect_err("default deny");
            assert_eq!(
                error,
                GateError::MissingPermissions {
                    tool,
                    missing: expected.clone(),
                },
                "{tool:?}"
            );
            assert_eq!(error.code(), "missing_permissions");
            let message = error.to_string();
            assert!(message.contains("missing"), "{message}");
            assert!(message.contains(tool.name()), "{message}");
            for permission in &expected {
                assert!(message.contains(permission.name()), "{message}");
            }
        }
        assert_eq!(budget.used(), 0, "refused calls use no budget");
        assert_eq!(budget.remaining(), MAX_TOOL_CALLS_PER_ORDER);
    }

    #[test]
    fn the_authorization_matrix_allows_only_exact_permissions_for_each_tool() {
        for tool in Tool::ALL {
            let required = required_permissions(tool);
            for permission in Permission::ALL {
                let mut gate = gate_with_all();
                let mut budget = CallBudget::new();
                assert!(gate
                    .grant("batch-export", permission, 1)
                    .expect("declared permission"));
                let result = gate.authorize("batch-export", tool.name(), "{}", &mut budget);
                let needs_only_this =
                    required.len() == 1 && required.first().copied() == Some(permission);
                if needs_only_this {
                    let call = result.expect("single required permission");
                    assert_eq!(call.tool, tool, "{tool:?}");
                    assert_eq!(budget.used(), 1, "{tool:?}");
                } else {
                    let missing: Vec<Permission> = required
                        .iter()
                        .copied()
                        .filter(|needed| *needed != permission)
                        .collect();
                    assert_eq!(
                        result,
                        Err(GateError::MissingPermissions { tool, missing }),
                        "{tool:?} with only {permission:?}"
                    );
                    assert_eq!(budget.used(), 0, "{tool:?} with only {permission:?}");
                }
            }

            let mut gate = gate_with_all();
            let mut budget = CallBudget::new();
            grant_all(&mut gate, "batch-export", 7);
            let call = gate
                .authorize("batch-export", tool.name(), "{}", &mut budget)
                .expect("all permissions granted");
            assert_eq!(call.tool, tool);
            assert_eq!(call.arguments, "{}");
            assert_eq!(budget.used(), 1);
        }
    }

    #[test]
    fn paid_tools_need_paid_and_outbound_while_export_needs_write_disk() {
        let mut gate = gate_with_all();
        let mut budget = CallBudget::new();
        assert!(gate
            .grant("batch-export", Permission::Paid, 1)
            .expect("declared"));
        let error = gate
            .authorize("batch-export", "generate_image", "{}", &mut budget)
            .expect_err("still needs outbound");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::GenerateImage,
                missing: vec![Permission::Outbound],
            }
        );
        let error = gate
            .authorize(
                "batch-export",
                "export_batch",
                r#"{"format":"png"}"#,
                &mut budget,
            )
            .expect_err("needs write_disk");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::ExportBatch,
                missing: vec![Permission::WriteDisk],
            }
        );
        assert!(gate
            .grant("batch-export", Permission::Outbound, 2)
            .expect("declared"));
        let call = gate
            .authorize(
                "batch-export",
                "generate_image",
                r#"{"prompt":"poster"}"#,
                &mut budget,
            )
            .expect("paid and outbound");
        assert_eq!(call.tool, Tool::GenerateImage);
        assert_eq!(budget.used(), 1);
        assert!(gate
            .grant("batch-export", Permission::WriteDisk, 3)
            .expect("declared"));
        let call = gate
            .authorize(
                "batch-export",
                "export_batch",
                r#"{"format":"png"}"#,
                &mut budget,
            )
            .expect("write_disk");
        assert_eq!(call.tool, Tool::ExportBatch);
        assert_eq!(budget.used(), 2);
    }

    #[test]
    fn read_and_edit_need_local_permissions_not_paid_or_disk() {
        let mut gate = gate_with_all();
        let mut budget = CallBudget::new();
        for permission in [
            Permission::Paid,
            Permission::Outbound,
            Permission::WriteDisk,
        ] {
            assert!(gate
                .grant("batch-export", permission, 1)
                .expect("declared"));
        }
        let error = gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .expect_err("needs local_read");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::Inspect,
                missing: vec![Permission::LocalRead],
            }
        );
        let error = gate
            .authorize("batch-export", "add_text", "{}", &mut budget)
            .expect_err("needs local_edit");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::AddText,
                missing: vec![Permission::LocalEdit],
            }
        );
        assert!(gate
            .grant("batch-export", Permission::LocalRead, 2)
            .expect("declared"));
        assert!(gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .is_ok());
        let error = gate
            .authorize("batch-export", "add_text", "{}", &mut budget)
            .expect_err("still needs local_edit");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::AddText,
                missing: vec![Permission::LocalEdit],
            }
        );
        assert!(gate
            .grant("batch-export", Permission::LocalEdit, 3)
            .expect("declared"));
        assert!(gate
            .authorize("batch-export", "add_text", "{}", &mut budget)
            .is_ok());
        assert_eq!(budget.used(), 2);
    }

    #[test]
    fn undeclared_permissions_cannot_be_granted_and_manifests_cannot_self_authorize() {
        let mut gate = gate_with(manifest("reader", &[Permission::LocalRead]));
        let mut budget = CallBudget::new();
        let error = gate
            .authorize("reader", "inspect", "{}", &mut budget)
            .expect_err("declared is not granted");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::Inspect,
                missing: vec![Permission::LocalRead],
            }
        );
        assert_eq!(budget.used(), 0);

        for permission in Permission::ALL {
            if permission == Permission::LocalRead {
                continue;
            }
            assert_eq!(
                gate.grant("reader", permission, 10),
                Err(GateError::PermissionNotDeclared(permission)),
                "{permission:?}"
            );
            assert_eq!(
                gate.revoke("reader", permission, 11),
                Err(GateError::PermissionNotDeclared(permission)),
                "{permission:?}"
            );
        }
        assert!(
            gate.changes().is_empty(),
            "refused changes are not recorded"
        );
        assert_eq!(gate.grants("reader").expect("grants"), UserGrants::none());

        for (tool, missing) in [
            (Tool::AddText, vec![Permission::LocalEdit]),
            (
                Tool::GenerateImage,
                vec![Permission::Paid, Permission::Outbound],
            ),
            (Tool::ExportBatch, vec![Permission::WriteDisk]),
        ] {
            assert_eq!(
                gate.authorize("reader", tool.name(), "{}", &mut budget),
                Err(GateError::ToolNotCovered { tool, missing }),
                "{tool:?}"
            );
        }
        assert_eq!(budget.used(), 0);

        assert!(gate
            .grant("reader", Permission::LocalRead, 12)
            .expect("declared"));
        let call = gate
            .authorize("reader", "inspect", "{}", &mut budget)
            .expect("granted");
        assert_eq!(call.tool, Tool::Inspect);
        assert_eq!(
            gate.authorize("reader", "add_text", "{}", &mut budget),
            Err(GateError::ToolNotCovered {
                tool: Tool::AddText,
                missing: vec![Permission::LocalEdit],
            })
        );
        assert_eq!(budget.used(), 1);
    }

    #[test]
    fn a_partially_declared_paid_tool_stays_uncovered() {
        let mut gate = gate_with(manifest("painter", &[Permission::Paid]));
        assert!(gate
            .grant("painter", Permission::Paid, 1)
            .expect("declared"));
        let mut budget = CallBudget::new();
        let error = gate
            .authorize("painter", "generate_image", "{}", &mut budget)
            .expect_err("outbound is not declared");
        assert_eq!(
            error,
            GateError::ToolNotCovered {
                tool: Tool::GenerateImage,
                missing: vec![Permission::Outbound],
            }
        );
        assert_eq!(
            gate.effective_permissions("painter").expect("effective"),
            vec![Permission::Paid]
        );
        assert_eq!(
            gate.grant("painter", Permission::Outbound, 2),
            Err(GateError::PermissionNotDeclared(Permission::Outbound))
        );
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn grant_and_revoke_take_effect_immediately() {
        let mut gate = gate_with_all();
        let mut budget = CallBudget::new();
        assert!(gate
            .grant("batch-export", Permission::LocalRead, 100)
            .expect("declared"));
        assert!(gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .is_ok());
        assert_eq!(budget.used(), 1);
        assert!(gate
            .revoke("batch-export", Permission::LocalRead, 200)
            .expect("declared"));
        let error = gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .expect_err("revoked");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::Inspect,
                missing: vec![Permission::LocalRead],
            }
        );
        assert_eq!(budget.used(), 1, "a revoked call uses no budget");
        assert!(gate
            .grant("batch-export", Permission::LocalRead, 300)
            .expect("declared"));
        assert!(gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .is_ok());
        assert_eq!(budget.used(), 2);

        let first = ChangeRecord {
            timestamp_ms: 100,
            plugin: "batch-export".to_string(),
            permission: Permission::LocalRead,
            action: ChangeAction::Granted,
        };
        let second = ChangeRecord {
            timestamp_ms: 200,
            plugin: "batch-export".to_string(),
            permission: Permission::LocalRead,
            action: ChangeAction::Revoked,
        };
        let third = ChangeRecord {
            timestamp_ms: 300,
            plugin: "batch-export".to_string(),
            permission: Permission::LocalRead,
            action: ChangeAction::Granted,
        };
        let changes = gate.changes();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes.first(), Some(&first));
        assert_eq!(changes.get(1), Some(&second));
        assert_eq!(changes.get(2), Some(&third));
    }

    #[test]
    fn the_change_log_records_actual_grants_and_revokes_in_order() {
        let mut gate = PluginGate::new();
        gate.register(full_manifest()).expect("register");
        assert!(
            gate.changes().is_empty(),
            "registration is not an authorization change"
        );
        assert!(gate
            .grant("batch-export", Permission::LocalRead, 10)
            .expect("declared"));
        assert!(gate
            .grant("batch-export", Permission::Paid, 20)
            .expect("declared"));
        assert!(gate
            .revoke("batch-export", Permission::LocalRead, 30)
            .expect("declared"));

        let first = ChangeRecord {
            timestamp_ms: 10,
            plugin: "batch-export".to_string(),
            permission: Permission::LocalRead,
            action: ChangeAction::Granted,
        };
        let second = ChangeRecord {
            timestamp_ms: 20,
            plugin: "batch-export".to_string(),
            permission: Permission::Paid,
            action: ChangeAction::Granted,
        };
        let third = ChangeRecord {
            timestamp_ms: 30,
            plugin: "batch-export".to_string(),
            permission: Permission::LocalRead,
            action: ChangeAction::Revoked,
        };
        let changes = gate.changes();
        assert_eq!(changes.len(), 3);
        assert_eq!(gate.change_count(), 3);
        assert_eq!(changes.first(), Some(&first));
        assert_eq!(changes.get(1), Some(&second));
        assert_eq!(changes.get(2), Some(&third));
        assert_eq!(gate.changes_for("batch-export").len(), 3);
        assert!(gate.changes_for("other-plugin").is_empty());

        for action in ChangeAction::ALL {
            assert_eq!(ChangeAction::parse(action.name()), Some(action));
            assert!(!action.name().is_empty());
        }
        assert_eq!(ChangeAction::parse("Granted"), None);
        assert_eq!(ChangeAction::parse(""), None);
        assert_eq!(ChangeAction::ALL.len(), 2);
    }

    #[test]
    fn no_op_and_refused_changes_are_not_recorded() {
        let mut gate = gate_with(manifest("reader", &[Permission::LocalRead]));
        assert_eq!(gate.revoke("reader", Permission::LocalRead, 1), Ok(false));
        assert!(gate.changes().is_empty(), "revoking an off permission is a no-op");

        assert_eq!(gate.grant("reader", Permission::LocalRead, 2), Ok(true));
        assert_eq!(
            gate.grant("reader", Permission::LocalRead, 3),
            Ok(false),
            "granting twice is a no-op"
        );
        assert_eq!(gate.changes().len(), 1);

        assert_eq!(gate.revoke("reader", Permission::LocalRead, 4), Ok(true));
        assert_eq!(
            gate.revoke("reader", Permission::LocalRead, 5),
            Ok(false),
            "revoking twice is a no-op"
        );
        assert_eq!(gate.changes().len(), 2);

        assert_eq!(
            gate.grant("reader", Permission::Paid, 6),
            Err(GateError::PermissionNotDeclared(Permission::Paid))
        );
        assert_eq!(
            gate.revoke("reader", Permission::Paid, 7),
            Err(GateError::PermissionNotDeclared(Permission::Paid))
        );
        assert_eq!(
            gate.grant("missing", Permission::LocalRead, 8),
            Err(GateError::UnknownPlugin("missing".to_string()))
        );
        assert_eq!(
            gate.grant("Bad", Permission::LocalRead, 9),
            Err(GateError::InvalidPlugin)
        );
        assert_eq!(gate.changes().len(), 2, "refused changes are not recorded");
        assert_eq!(gate.grants("reader").expect("grants"), UserGrants::none());
        assert_eq!(
            gate.changes().last().map(|change| change.timestamp_ms),
            Some(4)
        );
    }

    #[test]
    fn the_change_log_is_bounded_to_the_newest_records() {
        let mut gate = gate_with_all();
        let total = MAX_CHANGES + 5;
        for index in 0..total {
            let timestamp = index as u64 + 1;
            let changed = if index % 2 == 0 {
                gate.grant("batch-export", Permission::Paid, timestamp)
            } else {
                gate.revoke("batch-export", Permission::Paid, timestamp)
            };
            assert_eq!(changed, Ok(true), "change {index}");
        }
        let changes = gate.changes();
        assert_eq!(changes.len(), MAX_CHANGES);
        assert_eq!(gate.change_count(), MAX_CHANGES);
        let first = changes.first().expect("first retained change");
        let last = changes.last().expect("last retained change");
        assert_eq!(first.timestamp_ms, (total - MAX_CHANGES) as u64 + 1);
        assert_eq!(last.timestamp_ms, total as u64);
        assert_eq!(first.permission, Permission::Paid);
        for (index, change) in changes.iter().enumerate() {
            let original = total - MAX_CHANGES + index;
            assert_eq!(change.timestamp_ms, original as u64 + 1);
            assert_eq!(change.plugin, "batch-export");
            assert_eq!(change.permission, Permission::Paid);
            let expected_action = if original % 2 == 0 {
                ChangeAction::Granted
            } else {
                ChangeAction::Revoked
            };
            assert_eq!(change.action, expected_action, "index {index}");
        }
    }

    #[test]
    fn tool_registry_argument_checks_are_not_bypassed() {
        let mut gate = gate_with_all();
        grant_all(&mut gate, "batch-export", 1);
        let mut budget = CallBudget::new();

        assert_eq!(
            gate.authorize("batch-export", "inspect", "not json", &mut budget),
            Err(GateError::Tool(ToolError::BadArguments))
        );
        assert_eq!(
            gate.authorize("batch-export", "inspect", "[]", &mut budget),
            Err(GateError::Tool(ToolError::BadArguments))
        );
        assert_eq!(
            gate.authorize(
                "batch-export",
                "add_text",
                r#"{"path":"C:\\temp\\out.png"}"#,
                &mut budget
            ),
            Err(GateError::Tool(ToolError::ForbiddenField(
                "path".to_string()
            )))
        );
        let secret_args = r#"{"prompt":"poster","api_key":"sk-very-secret-value"}"#;
        let error = gate
            .authorize("batch-export", "generate_image", secret_args, &mut budget)
            .expect_err("forbidden key");
        assert_eq!(
            error,
            GateError::Tool(ToolError::ForbiddenField("api_key".to_string()))
        );
        assert!(
            !error.to_string().contains("sk-very-secret-value"),
            "errors do not echo argument values"
        );
        assert!(!format!("{error:?}").contains("sk-very-secret-value"));

        assert_eq!(
            gate.authorize(
                "batch-export",
                "place_image",
                r#"{"asset":"../secret.png"}"#,
                &mut budget
            ),
            Err(GateError::Tool(ToolError::PathNotAllowed))
        );
        assert_eq!(
            gate.authorize(
                "batch-export",
                "export_batch",
                r#"{"format":"png","name_template":"sub/dir/card-{n}"}"#,
                &mut budget
            ),
            Err(GateError::Tool(ToolError::PathNotAllowed))
        );
        let oversized = format!(r#"{{"note":"{}"}}"#, "x".repeat(MAX_ARGUMENT_BYTES));
        assert!(oversized.len() > MAX_ARGUMENT_BYTES);
        assert_eq!(
            gate.authorize("batch-export", "brief", &oversized, &mut budget),
            Err(GateError::Tool(ToolError::ArgumentsTooLarge))
        );

        assert_eq!(
            gate.authorize("batch-export", "delete_everything", "{}", &mut budget),
            Err(GateError::Tool(ToolError::UnknownTool(
                "delete_everything".to_string()
            )))
        );
        assert_eq!(
            gate.authorize("batch-export", "Inspect", "{}", &mut budget),
            Err(GateError::Tool(ToolError::UnknownTool(
                "Inspect".to_string()
            )))
        );
        let longest_echo = "t".repeat(MAX_ECHOED_TOOL_NAME);
        assert_eq!(
            gate.authorize("batch-export", &longest_echo, "{}", &mut budget),
            Err(GateError::Tool(ToolError::UnknownTool(
                longest_echo.clone()
            ))),
            "a short printable tool name is echoed"
        );
        let long_tool = "t".repeat(MAX_ECHOED_TOOL_NAME + 1);
        let error = gate
            .authorize("batch-export", &long_tool, "{}", &mut budget)
            .expect_err("an over-long tool name");
        assert_eq!(
            error,
            GateError::Tool(ToolError::UnknownTool(NO_TOOL_NAME_ECHO.to_string())),
            "an over-long tool name is not echoed"
        );
        assert!(!format!("{error:?}").contains(&long_tool));
        let error = gate
            .authorize("batch-export", "inspect\n", "{}", &mut budget)
            .expect_err("a control character in the tool name");
        assert_eq!(
            error,
            GateError::Tool(ToolError::UnknownTool(NO_TOOL_NAME_ECHO.to_string())),
            "a control character is not echoed"
        );
        assert!(!format!("{error:?}").contains('\n'));
        assert_eq!(budget.used(), 0, "refused calls use no budget");

        let call = gate
            .authorize("batch-export", "inspect", "{}", &mut budget)
            .expect("a valid call");
        assert_eq!(call.tool, Tool::Inspect);
        assert_eq!(budget.used(), 1);
    }

    #[test]
    fn tool_registry_budget_is_enforced_through_the_gate() {
        let mut gate = gate_with_all();
        grant_all(&mut gate, "batch-export", 1);

        let mut zero = CallBudget::with_limit(0);
        assert_eq!(
            gate.authorize("batch-export", "inspect", "{}", &mut zero),
            Err(GateError::Tool(ToolError::BudgetExhausted))
        );
        assert_eq!(zero.used(), 0);

        let mut small = CallBudget::with_limit(1);
        let call = gate
            .authorize(
                "batch-export",
                "inspect",
                r#"{"scope":"selection"}"#,
                &mut small,
            )
            .expect("first call");
        assert_eq!(call.tool, Tool::Inspect);
        assert_eq!(call.arguments, r#"{"scope":"selection"}"#);
        assert_eq!(
            gate.authorize("batch-export", "inspect", "{}", &mut small),
            Err(GateError::Tool(ToolError::BudgetExhausted))
        );
        assert_eq!(small.used(), 1);

        let denied = gate_with_all();
        let mut empty = CallBudget::with_limit(0);
        assert_eq!(
            denied.authorize("batch-export", "inspect", "{}", &mut empty),
            Err(GateError::MissingPermissions {
                tool: Tool::Inspect,
                missing: vec![Permission::LocalRead],
            })
        );
        assert_eq!(empty.used(), 0);
    }

    #[test]
    fn unknown_invalid_and_duplicate_plugins_are_refused() {
        let mut gate = gate_with_all();
        let mut budget = CallBudget::new();
        let long_name = "a".repeat(MAX_NAME_LEN + 1);
        for bad in ["", "Bad", "has space", "a/b", long_name.as_str()] {
            assert_eq!(
                gate.grant(bad, Permission::LocalRead, 1),
                Err(GateError::InvalidPlugin),
                "{bad:?}"
            );
            assert_eq!(
                gate.revoke(bad, Permission::LocalRead, 2),
                Err(GateError::InvalidPlugin),
                "{bad:?}"
            );
            assert_eq!(
                gate.authorize(bad, "inspect", "{}", &mut budget),
                Err(GateError::InvalidPlugin),
                "{bad:?}"
            );
            assert_eq!(gate.grants(bad), Err(GateError::InvalidPlugin));
            assert_eq!(
                gate.effective_permissions(bad),
                Err(GateError::InvalidPlugin)
            );
            assert_eq!(
                gate.missing_permissions(bad, Tool::Inspect),
                Err(GateError::InvalidPlugin)
            );
            assert_eq!(
                gate.is_authorized(bad, Permission::LocalRead),
                Err(GateError::InvalidPlugin)
            );
            assert!(gate.manifest(bad).is_none());
        }

        let unknown = "missing-plugin";
        assert_eq!(
            gate.grant(unknown, Permission::LocalRead, 3),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.revoke(unknown, Permission::LocalRead, 4),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.authorize(unknown, "inspect", "{}", &mut budget),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.grants(unknown),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.effective_permissions(unknown),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.missing_permissions(unknown, Tool::Inspect),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert_eq!(
            gate.is_authorized(unknown, Permission::LocalRead),
            Err(GateError::UnknownPlugin(unknown.to_string()))
        );
        assert!(gate.manifest(unknown).is_none());
        assert_eq!(budget.used(), 0);

        assert!(gate
            .grant("batch-export", Permission::LocalRead, 5)
            .expect("declared"));
        assert_eq!(
            gate.register(full_manifest()),
            Err(GateError::DuplicatePlugin("batch-export".to_string()))
        );
        assert!(
            gate.grants("batch-export")
                .expect("grants")
                .allows(Permission::LocalRead),
            "a refused duplicate does not reset grants"
        );
        assert_eq!(gate.len(), 1);
        assert_eq!(gate.changes().len(), 1);

        let mut bad_manifest = full_manifest();
        bad_manifest.name = "Bad Name".to_string();
        assert_eq!(gate.register(bad_manifest), Err(GateError::InvalidPlugin));
        assert_eq!(gate.len(), 1);
    }

    #[test]
    fn the_plugin_count_is_bounded() {
        let mut gate = PluginGate::new();
        for index in 0..MAX_PLUGINS {
            let name = format!("plugin-{index}");
            gate.register(manifest(&name, &[Permission::LocalRead]))
                .expect("within the limit");
        }
        assert_eq!(gate.len(), MAX_PLUGINS);
        assert_eq!(
            gate.register(manifest("one-too-many", &[Permission::LocalRead])),
            Err(GateError::TooManyPlugins)
        );
        assert_eq!(
            gate.register(manifest("plugin-0", &[Permission::LocalRead])),
            Err(GateError::DuplicatePlugin("plugin-0".to_string()))
        );
        assert!(gate.manifest("one-too-many").is_none());
        assert!(gate.manifest("plugin-0").is_some());

        let mut bad = manifest("plugin-1", &[]);
        bad.name = "Bad".to_string();
        assert_eq!(gate.register(bad), Err(GateError::InvalidPlugin));
        assert_eq!(gate.len(), MAX_PLUGINS);
    }

    #[test]
    fn grants_are_isolated_per_plugin() {
        let mut gate = PluginGate::new();
        gate.register(manifest("alpha", &Permission::ALL))
            .expect("alpha");
        gate.register(manifest("beta", &Permission::ALL))
            .expect("beta");
        let mut budget = CallBudget::new();
        assert!(gate
            .grant("alpha", Permission::LocalRead, 1)
            .expect("declared"));
        let call = gate
            .authorize("alpha", "inspect", "{}", &mut budget)
            .expect("alpha granted");
        assert_eq!(call.tool, Tool::Inspect);
        let error = gate
            .authorize("beta", "inspect", "{}", &mut budget)
            .expect_err("beta default deny");
        assert_eq!(
            error,
            GateError::MissingPermissions {
                tool: Tool::Inspect,
                missing: vec![Permission::LocalRead],
            }
        );
        assert_eq!(budget.used(), 1);
        let changes = gate.changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes.first().map(|change| change.plugin.as_str()),
            Some("alpha")
        );
        assert_eq!(gate.changes_for("alpha").len(), 1);
        assert!(gate.changes_for("beta").is_empty());
    }

    #[test]
    fn helpers_report_required_declared_and_missing_permissions() {
        for tool in Tool::ALL {
            let expected: &[Permission] = match tool.class() {
                ToolClass::ReadOnly => &[Permission::LocalRead],
                ToolClass::LayoutDraft => &[Permission::LocalEdit],
                ToolClass::PaidImage => &[Permission::Paid, Permission::Outbound],
                ToolClass::DiskOutput => &[Permission::WriteDisk],
            };
            assert_eq!(required_permissions(tool), expected, "{tool:?}");
        }
        let paid_outbound = [Permission::Paid, Permission::Outbound];
        assert_eq!(
            required_permissions(Tool::GenerateImage),
            paid_outbound.as_slice()
        );
        let disk = [Permission::WriteDisk];
        assert_eq!(
            required_permissions(Tool::ExportBatch),
            disk.as_slice()
        );
        let read = [Permission::LocalRead];
        assert_eq!(required_permissions(Tool::Inspect), read.as_slice());
        assert_eq!(required_permissions(Tool::Brief), read.as_slice());
        assert_eq!(required_permissions(Tool::Preflight), read.as_slice());
        let edit = [Permission::LocalEdit];
        for tool in [
            Tool::CreatePage,
            Tool::AddText,
            Tool::AddShape,
            Tool::PlaceImage,
            Tool::Impose,
        ] {
            assert_eq!(required_permissions(tool), edit.as_slice(), "{tool:?}");
        }

        let none = UserGrants::none();
        assert!(none.granted().is_empty());
        assert_eq!(none.missing(&Permission::ALL), Permission::ALL.to_vec());
        for permission in Permission::ALL {
            assert!(!none.allows(permission), "{permission:?}");
        }

        let mut gate = gate_with_all();
        for tool in Tool::ALL {
            assert_eq!(
                gate.missing_permissions("batch-export", tool)
                    .expect("missing"),
                required_permissions(tool).to_vec(),
                "{tool:?}"
            );
        }
        assert!(gate
            .grant("batch-export", Permission::Paid, 1)
            .expect("declared"));
        let grants = gate.grants("batch-export").expect("grants");
        assert!(grants.allows(Permission::Paid));
        assert!(!grants.allows(Permission::Outbound));
        assert_eq!(grants.granted(), vec![Permission::Paid]);
        assert_eq!(
            grants.missing(&paid_outbound),
            vec![Permission::Outbound]
        );
        assert!(gate
            .is_authorized("batch-export", Permission::Paid)
            .expect("authorized"));
        assert!(!gate
            .is_authorized("batch-export", Permission::Outbound)
            .expect("authorized"));
        assert_eq!(
            gate.effective_permissions("batch-export").expect("effective"),
            vec![Permission::Paid]
        );
        assert_eq!(
            gate.missing_permissions("batch-export", Tool::GenerateImage)
                .expect("missing"),
            vec![Permission::Outbound]
        );
        assert_eq!(
            gate.missing_permissions("batch-export", Tool::Inspect)
                .expect("missing"),
            vec![Permission::LocalRead]
        );
        let tool_grants = grants.tool_grants();
        assert!(tool_grants.allows(Grant::Paid));
        assert!(!tool_grants.allows(Grant::Outbound));
        assert!(!tool_grants.allows(Grant::WriteDisk));
        assert_eq!(
            UserGrants::none().tool_grants(),
            Grants::none(),
            "no user grant maps to no tool grant"
        );

        let mut reader = gate_with(manifest("reader", &[Permission::LocalRead]));
        assert!(reader.grant("reader", Permission::LocalRead, 2).expect("declared"));
        assert_eq!(
            reader.effective_permissions("reader").expect("effective"),
            vec![Permission::LocalRead]
        );
        assert!(reader
            .is_authorized("reader", Permission::LocalRead)
            .expect("authorized"));
        assert!(!reader
            .is_authorized("reader", Permission::LocalEdit)
            .expect("authorized"));
        assert_eq!(
            reader.missing_permissions("reader", Tool::AddText).expect("missing"),
            vec![Permission::LocalEdit]
        );
        assert_eq!(
            reader.manifest("reader").map(|item| item.name.as_str()),
            Some("reader")
        );
    }

    #[test]
    fn error_codes_and_messages_are_stable() {
        let errors = [
            GateError::InvalidPlugin,
            GateError::UnknownPlugin("missing".to_string()),
            GateError::DuplicatePlugin("batch-export".to_string()),
            GateError::TooManyPlugins,
            GateError::PermissionNotDeclared(Permission::Paid),
            GateError::ToolNotCovered {
                tool: Tool::GenerateImage,
                missing: vec![Permission::Outbound],
            },
            GateError::MissingPermissions {
                tool: Tool::GenerateImage,
                missing: vec![Permission::Paid, Permission::Outbound],
            },
            GateError::Tool(ToolError::BadArguments),
        ];
        let expected_codes = [
            "invalid_plugin",
            "unknown_plugin",
            "duplicate_plugin",
            "too_many_plugins",
            "permission_not_declared",
            "tool_not_covered",
            "missing_permissions",
            "tool_refused",
        ];
        assert_eq!(errors.len(), expected_codes.len());
        let mut seen: Vec<&str> = Vec::new();
        for (error, expected) in errors.iter().zip(expected_codes) {
            let code = error.code();
            assert_eq!(code, expected);
            assert!(!code.is_empty());
            assert!(code
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'));
            for other in &seen {
                assert_ne!(code, *other, "duplicate code {code}");
            }
            seen.push(code);
            assert!(!error.to_string().is_empty());
            let _: &dyn std::error::Error = error;
        }
        assert_eq!(seen.len(), expected_codes.len());

        let missing = GateError::MissingPermissions {
            tool: Tool::GenerateImage,
            missing: vec![Permission::Paid, Permission::Outbound],
        };
        let message = missing.to_string();
        assert!(message.contains("generate_image"), "{message}");
        assert!(message.contains("paid"), "{message}");
        assert!(message.contains("outbound"), "{message}");
        let not_covered = GateError::ToolNotCovered {
            tool: Tool::GenerateImage,
            missing: vec![Permission::Outbound],
        };
        let message = not_covered.to_string();
        assert!(message.contains("generate_image"), "{message}");
        assert!(message.contains("outbound"), "{message}");
        let undeclared = GateError::PermissionNotDeclared(Permission::WriteDisk);
        assert!(undeclared.to_string().contains("write_disk"));
        assert_eq!(
            GateError::Tool(ToolError::ForbiddenField("api_key".to_string())).to_string(),
            "tool call refused: forbidden_field"
        );
    }
}
