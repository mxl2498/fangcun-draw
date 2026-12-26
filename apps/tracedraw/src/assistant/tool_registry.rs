//! The assistant's tool contract and its authorization gates (spec:
//! 从一句话到可编辑设计稿 · 工具契约).
//!
//! Tools are the plugin-like capabilities a model may ask the host to
//! run: read the drawing or brief (`inspect`, `brief`, `preflight`), lay
//! out a draft (`create_page`, `add_text`, `add_shape`, `place_image`,
//! `impose`), generate pictures ([`Tool::GenerateImage`]) or write files
//! ([`Tool::ExportBatch`]). The model only proposes calls; before one
//! runs the host checks it here:
//! - the tool name is one of the ten declared tools;
//! - the arguments are a small JSON object ([`MAX_ARGUMENT_BYTES`]) with
//!   no path, URL, command, key or secret field anywhere inside;
//! - `place_image` and `export_batch` carry no path in any string, so an
//!   asset is named by its alias and a file name by a template, never by
//!   an arbitrary path;
//! - paid, outbound and disk actions need the user's grants first: the
//!   model can never grant them itself
//!   ([`Tool::requires`], [`Grants`]);
//! - at most [`MAX_TOOL_CALLS_PER_ORDER`] calls run for one order
//!   ([`CallBudget`]).
//!
//! Nothing here runs a tool or touches the drawing: an
//! [`AuthorizedCall`] is the token a host executor accepts after the
//! checks pass.

use serde_json::Value;

/// The most tool calls one order may run (spec: 每轮最多 20 步).
pub const MAX_TOOL_CALLS_PER_ORDER: usize = 20;
/// The largest JSON arguments accepted for one call, in bytes.
pub const MAX_ARGUMENT_BYTES: usize = 4096;
/// Nesting limit for the argument walk: deeper arguments are refused.
const MAX_DEPTH: usize = 16;

/// A tool of the contract in the order the specification lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Inspect,
    Brief,
    CreatePage,
    AddText,
    AddShape,
    PlaceImage,
    GenerateImage,
    Preflight,
    Impose,
    ExportBatch,
}

impl Tool {
    /// Every tool, in the specification's order.
    pub const ALL: [Tool; 10] = [
        Tool::Inspect,
        Tool::Brief,
        Tool::CreatePage,
        Tool::AddText,
        Tool::AddShape,
        Tool::PlaceImage,
        Tool::GenerateImage,
        Tool::Preflight,
        Tool::Impose,
        Tool::ExportBatch,
    ];

    /// The tool's name in the contract.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Inspect => "inspect",
            Tool::Brief => "brief",
            Tool::CreatePage => "create_page",
            Tool::AddText => "add_text",
            Tool::AddShape => "add_shape",
            Tool::PlaceImage => "place_image",
            Tool::GenerateImage => "generate_image",
            Tool::Preflight => "preflight",
            Tool::Impose => "impose",
            Tool::ExportBatch => "export_batch",
        }
    }

    /// The tool named `name`, if it is one of the declared tools.
    pub fn parse(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|tool| tool.name() == name)
    }

    /// What kind of effect the tool has.
    pub fn class(self) -> ToolClass {
        match self {
            Tool::Inspect | Tool::Brief | Tool::Preflight => ToolClass::ReadOnly,
            Tool::CreatePage | Tool::AddText | Tool::AddShape | Tool::PlaceImage | Tool::Impose => {
                ToolClass::LayoutDraft
            }
            Tool::GenerateImage => ToolClass::PaidImage,
            Tool::ExportBatch => ToolClass::DiskOutput,
        }
    }

    /// The user grants a call needs before it may run. The model never
    /// grants them itself.
    pub fn requires(self) -> &'static [Grant] {
        match self {
            Tool::GenerateImage => &[Grant::Paid, Grant::Outbound],
            Tool::ExportBatch => &[Grant::WriteDisk],
            _ => &[],
        }
    }

    /// Whether a string argument of a call to this tool must be free of
    /// paths (an asset alias or a file name template, never a path).
    pub fn forbids_paths(self) -> bool {
        matches!(self, Tool::PlaceImage | Tool::ExportBatch)
    }
}

/// The effect class of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolClass {
    /// Reads the drawing or the brief; changes nothing.
    ReadOnly,
    /// Works on the draft copy; committed by the host after the user
    /// confirms the plan.
    LayoutDraft,
    /// Sends the prompt to a paid image service.
    PaidImage,
    /// Writes exported files to disk.
    DiskOutput,
}

impl ToolClass {
    /// The class's name in a manifest or a test.
    pub fn name(self) -> &'static str {
        match self {
            ToolClass::ReadOnly => "read_only",
            ToolClass::LayoutDraft => "layout_draft",
            ToolClass::PaidImage => "paid_image",
            ToolClass::DiskOutput => "disk_output",
        }
    }
}

/// A permission only the user can give: paid image generation, sending
/// assets out, or writing files to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grant {
    Paid,
    Outbound,
    WriteDisk,
}

impl Grant {
    /// The grant's name in a manifest or a test.
    pub fn name(self) -> &'static str {
        match self {
            Grant::Paid => "paid",
            Grant::Outbound => "outbound",
            Grant::WriteDisk => "write_disk",
        }
    }
}

/// What the user has allowed for this order. Everything starts off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Grants {
    pub paid: bool,
    pub outbound: bool,
    pub write_disk: bool,
}

impl Grants {
    /// No extra grant: read and draft layout tools are allowed, paid,
    /// outbound and disk tools are not.
    pub fn none() -> Grants {
        Grants::default()
    }

    /// Whether `grant` was given by the user.
    pub fn allows(&self, grant: Grant) -> bool {
        match grant {
            Grant::Paid => self.paid,
            Grant::Outbound => self.outbound,
            Grant::WriteDisk => self.write_disk,
        }
    }

    /// Give `grant`; only the host calls this after the user agreed.
    pub fn grant(&mut self, grant: Grant) {
        match grant {
            Grant::Paid => self.paid = true,
            Grant::Outbound => self.outbound = true,
            Grant::WriteDisk => self.write_disk = true,
        }
    }

    /// Give `grant` and return the grants (builder style).
    pub fn with(mut self, grant: Grant) -> Grants {
        self.grant(grant);
        self
    }

    /// The grants that are still missing for `tool`.
    pub fn missing(&self, tool: Tool) -> Vec<Grant> {
        tool.requires()
            .iter()
            .copied()
            .filter(|grant| !self.allows(*grant))
            .collect()
    }
}

/// A tool as a catalog or a manifest lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolInfo {
    pub tool: Tool,
    pub name: &'static str,
    pub class: ToolClass,
    pub requires: &'static [Grant],
}

/// The whole contract: ten tools, their classes and their grants.
pub fn catalog() -> [ToolInfo; 10] {
    Tool::ALL.map(|tool| ToolInfo {
        tool,
        name: tool.name(),
        class: tool.class(),
        requires: tool.requires(),
    })
}

/// Why a proposed tool call is refused before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    /// The tool name is not in the contract.
    UnknownTool(String),
    /// The user has not given the grants this tool needs.
    MissingGrants { tool: Tool, missing: Vec<Grant> },
    /// The arguments are not a JSON object, are nested too deeply, or
    /// carry control characters in a string.
    BadArguments,
    /// The arguments are larger than [`MAX_ARGUMENT_BYTES`].
    ArgumentsTooLarge,
    /// A forbidden key (path, URL, command, key, secret, ...) appears in
    /// the arguments.
    ForbiddenField(String),
    /// A string of a path-sensitive tool looks like a path.
    PathNotAllowed,
    /// The order has already run [`MAX_TOOL_CALLS_PER_ORDER`] calls.
    BudgetExhausted,
}

impl ToolError {
    /// A stable short code for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            ToolError::UnknownTool(_) => "unknown_tool",
            ToolError::MissingGrants { .. } => "missing_grants",
            ToolError::BadArguments => "bad_arguments",
            ToolError::ArgumentsTooLarge => "arguments_too_large",
            ToolError::ForbiddenField(_) => "forbidden_field",
            ToolError::PathNotAllowed => "path_not_allowed",
            ToolError::BudgetExhausted => "budget_exhausted",
        }
    }
}

/// A call that passed the name, argument, field and grant checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedCall {
    pub tool: Tool,
    /// The JSON object text of the arguments, compact.
    pub arguments: String,
}

/// How many calls one order may still run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallBudget {
    used: usize,
    limit: usize,
}

impl Default for CallBudget {
    fn default() -> CallBudget {
        CallBudget::new()
    }
}

impl CallBudget {
    /// A fresh budget of [`MAX_TOOL_CALLS_PER_ORDER`] calls.
    pub fn new() -> CallBudget {
        CallBudget {
            used: 0,
            limit: MAX_TOOL_CALLS_PER_ORDER,
        }
    }

    /// A budget with another limit (for tests of small orders).
    pub fn with_limit(limit: usize) -> CallBudget {
        CallBudget { used: 0, limit }
    }

    /// Calls already run.
    pub fn used(&self) -> usize {
        self.used
    }

    /// The most calls this order allows.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Calls that may still run.
    pub fn remaining(&self) -> usize {
        self.limit.saturating_sub(self.used)
    }

    fn consume(&mut self) -> Result<(), ToolError> {
        if self.used >= self.limit {
            return Err(ToolError::BudgetExhausted);
        }
        self.used += 1;
        Ok(())
    }
}

/// Check a proposed call and take one unit of `budget` when it passes.
///
/// Checks run before anything touches the drawing or the network:
/// unknown names, non-object or oversized arguments, forbidden fields,
/// path-like strings in `place_image` / `export_batch`, missing user
/// grants and an exhausted budget are each refused with their own error.
/// A refused call does not use budget.
pub fn validate_call(
    name: &str,
    arguments: &str,
    grants: &Grants,
    budget: &mut CallBudget,
) -> Result<AuthorizedCall, ToolError> {
    let tool = Tool::parse(name).ok_or_else(|| ToolError::UnknownTool(name.to_string()))?;
    let text = arguments.trim();
    if text.len() > MAX_ARGUMENT_BYTES {
        return Err(ToolError::ArgumentsTooLarge);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| ToolError::BadArguments)?;
    let object = value.as_object().ok_or(ToolError::BadArguments)?;
    check_value(&Value::Object(object.clone()), tool, 0)?;

    let missing = grants.missing(tool);
    if !missing.is_empty() {
        return Err(ToolError::MissingGrants { tool, missing });
    }
    budget.consume()?;
    let compact = serde_json::to_string(&value).map_err(|_| ToolError::BadArguments)?;
    Ok(AuthorizedCall {
        tool,
        arguments: compact,
    })
}

/// Walk the arguments: no forbidden key anywhere, no control characters
/// in strings, no excessive depth, and no path in a path-sensitive tool.
fn check_value(value: &Value, tool: Tool, depth: usize) -> Result<(), ToolError> {
    if depth > MAX_DEPTH {
        return Err(ToolError::BadArguments);
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if is_forbidden_key(key) {
                    return Err(ToolError::ForbiddenField(key.clone()));
                }
                check_value(child, tool, depth + 1)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                check_value(item, tool, depth + 1)?;
            }
            Ok(())
        }
        Value::String(text) => {
            if text.chars().any(char::is_control) {
                return Err(ToolError::BadArguments);
            }
            if tool.forbids_paths() && looks_like_path(text) {
                return Err(ToolError::PathNotAllowed);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Keys that would turn a tool call into an arbitrary file, network or
/// command action. Matched by lower-case exact name.
fn is_forbidden_key(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "path"
            | "file"
            | "filename"
            | "file_path"
            | "filepath"
            | "directory"
            | "dir"
            | "folder"
            | "url"
            | "uri"
            | "endpoint"
            | "host"
            | "proxy"
            | "command"
            | "cmd"
            | "shell"
            | "script"
            | "code"
            | "key"
            | "api_key"
            | "apikey"
            | "secret"
            | "token"
            | "password"
            | "authorization"
    )
}

/// Whether a string looks like a filesystem path rather than an alias or
/// a file name template: a separator, a leading `~`, or a drive prefix.
fn looks_like_path(text: &str) -> bool {
    let text = text.trim();
    if text.contains('/') || text.contains('\\') || text.starts_with('~') {
        return true;
    }
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_lists_the_ten_tools_of_the_specification() {
        let names: Vec<&str> = catalog().iter().map(|info| info.name).collect();
        assert_eq!(
            names,
            vec![
                "inspect",
                "brief",
                "create_page",
                "add_text",
                "add_shape",
                "place_image",
                "generate_image",
                "preflight",
                "impose",
                "export_batch",
            ]
        );
        assert_eq!(Tool::parse("generate_image"), Some(Tool::GenerateImage));
        assert_eq!(Tool::parse("Generate_Image"), None, "names are exact");
        assert_eq!(Tool::parse("run_command"), None);

        let classes: Vec<&str> = catalog().iter().map(|info| info.class.name()).collect();
        assert_eq!(classes[0..3], ["read_only", "read_only", "layout_draft"]);
        assert_eq!(classes[6], "paid_image");
        assert_eq!(classes[9], "disk_output");
        for tool in Tool::ALL {
            assert_eq!(tool.name(), tool.name().to_ascii_lowercase());
            assert!(tool.name().chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        }
    }

    #[test]
    fn paid_outbound_and_disk_tools_need_the_users_grants() {
        let none = Grants::none();
        for tool in [
            Tool::Inspect,
            Tool::Brief,
            Tool::CreatePage,
            Tool::AddText,
            Tool::AddShape,
            Tool::PlaceImage,
            Tool::Preflight,
            Tool::Impose,
        ] {
            assert!(none.missing(tool).is_empty(), "{tool:?}");
        }
        assert_eq!(none.missing(Tool::GenerateImage), vec![Grant::Paid, Grant::Outbound]);
        assert_eq!(none.missing(Tool::ExportBatch), vec![Grant::WriteDisk]);

        let paid_only = Grants {
            paid: true,
            ..Grants::none()
        };
        assert_eq!(paid_only.missing(Tool::GenerateImage), vec![Grant::Outbound]);
        let outbound_only = Grants::none().with(Grant::Outbound);
        assert_eq!(outbound_only.missing(Tool::GenerateImage), vec![Grant::Paid]);
        let both = paid_only.with(Grant::Outbound);
        assert!(both.missing(Tool::GenerateImage).is_empty());
        assert_eq!(both.missing(Tool::ExportBatch), vec![Grant::WriteDisk]);
        let disk = Grants::none().with(Grant::WriteDisk);
        assert!(disk.missing(Tool::ExportBatch).is_empty());

        let mut budget = CallBudget::new();
        assert_eq!(
            validate_call("generate_image", r#"{"prompt":"a poster"}"#, &none, &mut budget),
            Err(ToolError::MissingGrants {
                tool: Tool::GenerateImage,
                missing: vec![Grant::Paid, Grant::Outbound],
            })
        );
        assert_eq!(
            validate_call("export_batch", r#"{"format":"png"}"#, &both, &mut budget),
            Err(ToolError::MissingGrants {
                tool: Tool::ExportBatch,
                missing: vec![Grant::WriteDisk],
            })
        );
        assert_eq!(budget.used(), 0, "a refused call uses no budget");
        assert!(validate_call("generate_image", r#"{"prompt":"a poster"}"#, &both, &mut budget).is_ok());
        assert!(validate_call("export_batch", r#"{"format":"png"}"#, &disk, &mut budget).is_ok());
    }

    #[test]
    fn unknown_tools_and_malformed_arguments_are_refused() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        assert_eq!(
            validate_call("delete_everything", "{}", &grants, &mut budget),
            Err(ToolError::UnknownTool("delete_everything".to_string()))
        );
        for bad in ["not json", "[]", "\"text\"", "42", ""] {
            assert_eq!(
                validate_call("inspect", bad, &grants, &mut budget),
                Err(ToolError::BadArguments),
                "{bad}"
            );
        }
        let huge = format!(r#"{{"prompt":"{}"}}"#, "x".repeat(MAX_ARGUMENT_BYTES));
        assert_eq!(
            validate_call("brief", &huge, &grants, &mut budget),
            Err(ToolError::ArgumentsTooLarge)
        );
        let deep = format!(
            "{}{}",
            "[".repeat(MAX_DEPTH + 3),
            "]".repeat(MAX_DEPTH + 3)
        );
        assert_eq!(
            validate_call("brief", &deep, &grants, &mut budget),
            Err(ToolError::BadArguments),
            "not an object or too deep"
        );
        assert_eq!(
            validate_call("brief", r#"{"note":"bad\u0007text"}"#, &grants, &mut budget),
            Err(ToolError::BadArguments)
        );
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn path_url_command_key_and_secret_fields_are_refused() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for (args, field) in [
            (r#"{"destination":{"path":"C:\\temp\\out"}}"#, "path"),
            (r#"{"file":"out.png"}"#, "file"),
            (r#"{"source":{"url":"https://evil.example"}}"#, "url"),
            (r#"{"command":"del /s /q *"}"#, "command"),
            (r#"{"api_key":"sk-secret"}"#, "api_key"),
            (r#"{"API_Key":"sk-secret"}"#, "API_Key"),
            (r#"{"nested":{"deep":[{"Token":"abc"}]}}"#, "Token"),
            (r#"{"endpoint":"http://127.0.0.1"}"#, "endpoint"),
            (r#"{"shell":"bash"}"#, "shell"),
        ] {
            assert_eq!(
                validate_call("add_text", args, &grants, &mut budget),
                Err(ToolError::ForbiddenField(field.to_string())),
                "{args}"
            );
        }
        assert_eq!(
            validate_call("add_text", r#"{"text":"方寸广告","x_mm":10,"y_mm":20}"#, &grants, &mut budget),
            Ok(AuthorizedCall {
                tool: Tool::AddText,
                arguments: r#"{"text":"方寸广告","x_mm":10,"y_mm":20}"#.to_string(),
            })
        );
    }

    #[test]
    fn aliases_and_templates_never_take_paths() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for args in [
            r#"{"asset":"../secret.png","x_mm":0,"y_mm":0,"width_mm":10,"height_mm":10}"#,
            r#"{"asset":"C:\\Users\\me\\logo.png"}"#,
            r#"{"asset":"/etc/passwd"}"#,
            r#"{"asset":"~/logo.png"}"#,
        ] {
            assert_eq!(
                validate_call("place_image", args, &grants, &mut budget),
                Err(ToolError::PathNotAllowed),
                "{args}"
            );
        }
        for args in [
            r#"{"format":"png","name_template":"../out-{n}"}"#,
            r#"{"format":"png","name_template":"C:\\out\\card-{n}"}"#,
            r#"{"format":"png","name_template":"sub/dir/card-{n}"}"#,
        ] {
            let mut export_budget = CallBudget::new();
            let disk = Grants::none().with(Grant::WriteDisk);
            assert_eq!(
                validate_call("export_batch", args, &disk, &mut export_budget),
                Err(ToolError::PathNotAllowed),
                "{args}"
            );
        }
        assert!(
            validate_call(
                "place_image",
                r#"{"asset":"logo-1","x_mm":0,"y_mm":0,"width_mm":10,"height_mm":10}"#,
                &grants,
                &mut budget
            )
            .is_ok()
        );
        let disk = Grants::none().with(Grant::WriteDisk);
        assert!(
            validate_call(
                "export_batch",
                r#"{"format":"pdf","name_template":"card-{n}"}"#,
                &disk,
                &mut budget
            )
            .is_ok()
        );
    }

    #[test]
    fn calls_beyond_the_order_budget_are_refused() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        assert_eq!(budget.remaining(), MAX_TOOL_CALLS_PER_ORDER);
        for index in 0..MAX_TOOL_CALLS_PER_ORDER {
            let args = format!(r#"{{"scope":"selection","i":{index}}}"#);
            assert!(validate_call("inspect", &args, &grants, &mut budget).is_ok());
        }
        assert_eq!(budget.used(), MAX_TOOL_CALLS_PER_ORDER);
        assert_eq!(budget.remaining(), 0);
        assert_eq!(
            validate_call("inspect", r#"{"scope":"selection"}"#, &grants, &mut budget),
            Err(ToolError::BudgetExhausted)
        );
        // A refused call (here an unauthorized paid tool) does not use
        // budget, and neither does a refused extra call add to `used`.
        assert_eq!(budget.used(), MAX_TOOL_CALLS_PER_ORDER);

        let mut small = CallBudget::with_limit(1);
        assert!(validate_call("brief", r#"{"instruction":"做一张工作证"}"#, &grants, &mut small).is_ok());
        assert_eq!(
            validate_call("inspect", "{}", &grants, &mut small),
            Err(ToolError::BudgetExhausted)
        );
        assert_eq!(small.used(), 1);
    }

    /// Names, classes, grants, path flags and error codes cover every
    /// contract item, and empty arguments pass for every tool once the
    /// grants are given.
    #[test]
    fn contract_names_classes_and_codes_are_exhaustive() {
        let mut names: Vec<&str> = Tool::ALL.iter().map(|tool| tool.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Tool::ALL.len(), "tool names are unique");
        for tool in Tool::ALL {
            assert_eq!(Tool::parse(tool.name()), Some(tool), "{tool:?}");
        }
        assert_eq!(Tool::parse(""), None);
        assert_eq!(Tool::parse(" inspect"), None, "names have no surrounding blanks");
        assert_eq!(Tool::parse("inspect "), None);

        for (tool, class) in [
            (Tool::Inspect, ToolClass::ReadOnly),
            (Tool::Brief, ToolClass::ReadOnly),
            (Tool::Preflight, ToolClass::ReadOnly),
            (Tool::CreatePage, ToolClass::LayoutDraft),
            (Tool::AddText, ToolClass::LayoutDraft),
            (Tool::AddShape, ToolClass::LayoutDraft),
            (Tool::PlaceImage, ToolClass::LayoutDraft),
            (Tool::Impose, ToolClass::LayoutDraft),
            (Tool::GenerateImage, ToolClass::PaidImage),
            (Tool::ExportBatch, ToolClass::DiskOutput),
        ] {
            assert_eq!(tool.class(), class, "{tool:?}");
        }
        assert_eq!(ToolClass::ReadOnly.name(), "read_only");
        assert_eq!(ToolClass::LayoutDraft.name(), "layout_draft");
        assert_eq!(ToolClass::PaidImage.name(), "paid_image");
        assert_eq!(ToolClass::DiskOutput.name(), "disk_output");
        assert_eq!(Grant::Paid.name(), "paid");
        assert_eq!(Grant::Outbound.name(), "outbound");
        assert_eq!(Grant::WriteDisk.name(), "write_disk");

        assert_eq!(
            Tool::GenerateImage.requires().to_vec(),
            vec![Grant::Paid, Grant::Outbound]
        );
        assert_eq!(Tool::ExportBatch.requires().to_vec(), vec![Grant::WriteDisk]);
        for tool in Tool::ALL {
            if !matches!(tool, Tool::GenerateImage | Tool::ExportBatch) {
                assert!(tool.requires().is_empty(), "{tool:?}");
            }
            assert_eq!(
                tool.forbids_paths(),
                matches!(tool, Tool::PlaceImage | Tool::ExportBatch),
                "{tool:?}"
            );
        }
        let info = catalog();
        assert_eq!(info.len(), Tool::ALL.len());
        for (entry, tool) in info.iter().zip(Tool::ALL) {
            assert_eq!(entry.tool, tool);
            assert_eq!(entry.name, tool.name());
            assert_eq!(entry.class, tool.class());
            assert_eq!(entry.requires, tool.requires());
        }
        for (error, code) in [
            (ToolError::UnknownTool("x".to_string()), "unknown_tool"),
            (
                ToolError::MissingGrants {
                    tool: Tool::GenerateImage,
                    missing: vec![Grant::Paid],
                },
                "missing_grants",
            ),
            (ToolError::BadArguments, "bad_arguments"),
            (ToolError::ArgumentsTooLarge, "arguments_too_large"),
            (ToolError::ForbiddenField("url".to_string()), "forbidden_field"),
            (ToolError::PathNotAllowed, "path_not_allowed"),
            (ToolError::BudgetExhausted, "budget_exhausted"),
        ] {
            assert_eq!(error.code(), code);
        }

        let all = Grants::none()
            .with(Grant::Paid)
            .with(Grant::Outbound)
            .with(Grant::WriteDisk);
        let mut budget = CallBudget::new();
        for tool in Tool::ALL {
            let call = validate_call(tool.name(), "{}", &all, &mut budget)
                .expect("empty arguments with all grants");
            assert_eq!(call.tool, tool);
            assert_eq!(call.arguments, "{}");
        }
        assert_eq!(budget.used(), Tool::ALL.len());
    }

    /// The grant builder is order independent and idempotent, and every
    /// combination of grants reports exactly the missing ones.
    #[test]
    fn grant_builder_combinations_are_additive() {
        assert_eq!(Grants::none(), Grants::default());
        let none = Grants::none();
        for grant in [Grant::Paid, Grant::Outbound, Grant::WriteDisk] {
            assert!(!none.allows(grant), "{grant:?}");
            assert!(Grants::none().with(grant).allows(grant), "{grant:?}");
        }
        let all_a = Grants::none()
            .with(Grant::Paid)
            .with(Grant::Outbound)
            .with(Grant::WriteDisk);
        let all_b = Grants::none()
            .with(Grant::WriteDisk)
            .with(Grant::Outbound)
            .with(Grant::Paid);
        assert_eq!(all_a, all_b);
        assert_eq!(all_a, all_a.with(Grant::Paid).with(Grant::WriteDisk));
        assert_eq!(
            all_a,
            Grants {
                paid: true,
                outbound: true,
                write_disk: true,
            }
        );
        for tool in Tool::ALL {
            assert!(all_a.missing(tool).is_empty(), "{tool:?}");
            assert_eq!(
                none.missing(tool).to_vec(),
                tool.requires().to_vec(),
                "{tool:?}"
            );
        }
        let mut partial = Grants::none();
        partial.grant(Grant::Paid);
        partial.grant(Grant::WriteDisk);
        assert!(partial.paid && !partial.outbound && partial.write_disk);
        assert_eq!(partial.missing(Tool::GenerateImage), vec![Grant::Outbound]);
        assert!(partial.missing(Tool::ExportBatch).is_empty());
        let outbound_only = Grants::none().with(Grant::Outbound);
        assert_eq!(
            outbound_only.missing(Tool::GenerateImage),
            vec![Grant::Paid],
            "missing grants keep the tool's declared order"
        );
        let disk_and_outbound = outbound_only.with(Grant::WriteDisk);
        assert_eq!(
            disk_and_outbound.missing(Tool::GenerateImage),
            vec![Grant::Paid]
        );
        assert!(disk_and_outbound.missing(Tool::ExportBatch).is_empty());

        let mut budget = CallBudget::new();
        assert_eq!(
            validate_call("generate_image", r#"{"prompt":"a poster"}"#, &partial, &mut budget),
            Err(ToolError::MissingGrants {
                tool: Tool::GenerateImage,
                missing: vec![Grant::Outbound],
            })
        );
        assert_eq!(budget.used(), 0);
        assert!(validate_call("export_batch", r#"{"format":"png"}"#, &partial, &mut budget).is_ok());
        assert_eq!(budget.used(), 1);
    }

    /// Budget accounting: zero limit refuses everything, remaining counts
    /// down, refused calls never consume budget and check order is fixed.
    #[test]
    fn call_budget_limits_and_check_order_are_exact() {
        let grants = Grants::none();
        let fresh = CallBudget::new();
        assert_eq!(fresh, CallBudget::default());
        assert_eq!(fresh.used(), 0);
        assert_eq!(fresh.limit(), MAX_TOOL_CALLS_PER_ORDER);
        assert_eq!(fresh.remaining(), MAX_TOOL_CALLS_PER_ORDER);

        let mut zero = CallBudget::with_limit(0);
        assert_eq!(zero.limit(), 0);
        assert_eq!(zero.remaining(), 0);
        // Arguments and grants are checked before the budget.
        assert_eq!(
            validate_call("inspect", "not json", &grants, &mut zero),
            Err(ToolError::BadArguments)
        );
        let oversized = "x".repeat(MAX_ARGUMENT_BYTES + 1);
        assert_eq!(
            validate_call("inspect", &oversized, &grants, &mut zero),
            Err(ToolError::ArgumentsTooLarge)
        );
        assert_eq!(
            validate_call("generate_image", r#"{"prompt":"a poster"}"#, &grants, &mut zero),
            Err(ToolError::MissingGrants {
                tool: Tool::GenerateImage,
                missing: vec![Grant::Paid, Grant::Outbound],
            })
        );
        assert_eq!(
            validate_call("inspect", r#"{"path":"x"}"#, &grants, &mut zero),
            Err(ToolError::ForbiddenField("path".to_string()))
        );
        assert_eq!(
            validate_call("inspect", "{}", &grants, &mut zero),
            Err(ToolError::BudgetExhausted)
        );
        assert_eq!(zero.used(), 0);
        assert_eq!(zero.remaining(), 0);

        let mut small = CallBudget::with_limit(3);
        for index in 0..3 {
            let args = format!(r#"{{"n":{index}}}"#);
            assert!(validate_call("inspect", &args, &grants, &mut small).is_ok());
            assert_eq!(small.used(), index + 1);
            assert_eq!(small.remaining(), 2 - index);
        }
        assert_eq!(
            validate_call("inspect", "[]", &grants, &mut small),
            Err(ToolError::BadArguments)
        );
        assert_eq!(small.used(), 3);
        assert_eq!(small.remaining(), 0);
        assert_eq!(
            validate_call("inspect", "{}", &grants, &mut small),
            Err(ToolError::BudgetExhausted)
        );
        assert_eq!(small.used(), 3, "a refused extra call is not counted");
        let paid = Grants::none().with(Grant::Paid);
        assert_eq!(
            validate_call("generate_image", r#"{"prompt":"a poster"}"#, &paid, &mut small),
            Err(ToolError::MissingGrants {
                tool: Tool::GenerateImage,
                missing: vec![Grant::Outbound],
            })
        );
        let both = paid.with(Grant::Outbound);
        assert_eq!(
            validate_call("generate_image", r#"{"prompt":"a poster"}"#, &both, &mut small),
            Err(ToolError::BudgetExhausted)
        );
    }

    /// Shallow argument objects pass, whitespace outside strings is
    /// trimmed and compacted away, non-objects fail, and unknown names
    /// are refused before the arguments are read.
    #[test]
    fn argument_shape_and_compaction_are_bounded() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for name in ["", "INSPECT", "Inspect", " inspect", "inspect ", "delete_everything"] {
            assert_eq!(
                validate_call(name, "{}", &grants, &mut budget),
                Err(ToolError::UnknownTool(name.to_string())),
                "{name:?}"
            );
        }
        let ok = validate_call("inspect", "{}", &grants, &mut budget).expect("an empty object");
        assert_eq!(ok.tool, Tool::Inspect);
        assert_eq!(ok.arguments, "{}");
        let padded = " \n\t { \"scope\" : \"selection\" } \r\n ";
        let ok = validate_call("inspect", padded, &grants, &mut budget).expect("padded object");
        assert_eq!(ok.arguments, r#"{"scope":"selection"}"#);
        let whitespace_inside = "{\n  \"scope\": \"selection\",\n  \"n\": 1\n}";
        let ok = validate_call("inspect", whitespace_inside, &grants, &mut budget)
            .expect("newlines outside strings are allowed");
        let parsed: Value = serde_json::from_str(&ok.arguments).expect("compact JSON");
        assert_eq!(parsed["scope"], serde_json::json!("selection"));
        assert_eq!(parsed["n"], serde_json::json!(1));
        for bad in [
            "null",
            "true",
            "false",
            "[]",
            "[{}]",
            "\"{}\"",
            "{} {}",
            "{\"a\":}",
            "{\"a\":1,}",
        ] {
            assert_eq!(
                validate_call("inspect", bad, &grants, &mut budget),
                Err(ToolError::BadArguments),
                "{bad}"
            );
        }
        assert_eq!(budget.used(), 3, "only the valid calls used budget");
    }

    /// The argument limit counts UTF-8 bytes of the trimmed text, and the
    /// limit itself is accepted.
    #[test]
    fn argument_size_limit_is_measured_in_bytes_after_trimming() {
        let grants = Grants::none();
        let prefix = r#"{"note":""#;
        let suffix = r#""}"#;
        let fill = MAX_ARGUMENT_BYTES - prefix.len() - suffix.len();
        let exact = format!("{prefix}{}{suffix}", "x".repeat(fill));
        assert_eq!(exact.len(), MAX_ARGUMENT_BYTES);
        let mut budget = CallBudget::new();
        assert!(validate_call("brief", &exact, &grants, &mut budget).is_ok());
        assert_eq!(budget.used(), 1);
        let padded = format!("  \n{exact}\t ");
        assert!(
            validate_call("brief", &padded, &grants, &mut budget).is_ok(),
            "the trimmed size is what counts"
        );
        let too_long = format!("{prefix}{}{suffix}", "x".repeat(fill + 1));
        assert_eq!(too_long.len(), MAX_ARGUMENT_BYTES + 1);
        assert_eq!(
            validate_call("brief", &too_long, &grants, &mut budget),
            Err(ToolError::ArgumentsTooLarge)
        );
        let wide = format!("{{\"note\":\"{}\"}}", "方".repeat(MAX_ARGUMENT_BYTES / 3));
        assert!(wide.chars().count() < MAX_ARGUMENT_BYTES);
        assert!(wide.len() > MAX_ARGUMENT_BYTES);
        assert_eq!(
            validate_call("brief", &wide, &grants, &mut budget),
            Err(ToolError::ArgumentsTooLarge),
            "multi-byte characters count as their UTF-8 bytes"
        );
        let garbage = "x".repeat(MAX_ARGUMENT_BYTES + 1);
        assert_eq!(
            validate_call("brief", &garbage, &grants, &mut budget),
            Err(ToolError::ArgumentsTooLarge),
            "oversized text is refused before JSON parsing"
        );
        assert_eq!(
            validate_call("no_such_tool", &garbage, &grants, &mut budget),
            Err(ToolError::UnknownTool("no_such_tool".to_string()))
        );
        assert_eq!(budget.used(), 2, "refused arguments used no budget");
    }

    /// Forbidden keys are matched after trimming and ASCII case folding,
    /// inside nested objects and arrays, after JSON unescaping, and the
    /// original key is echoed back.
    #[test]
    fn forbidden_field_variants_match_after_trim_and_case_fold() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for key in [
            "path", "PATH", "Path", " path ", "\tpath\n", "file", "FILE", "filename",
            "FileName", "file_path", "filepath", "FILE_PATH", "directory", "DIR", "dir",
            "folder", "url", "URL", " uri ", "endpoint", "HOST", "proxy", "command", "cmd",
            "shell", "script", "code", "key", "api_key", "API_KEY", "Api_Key", "apikey",
            "secret", "token", "password", "authorization", "AUTHORIZATION",
        ] {
            let mut object = serde_json::Map::new();
            object.insert(key.to_string(), Value::String("x".to_string()));
            let args = Value::Object(object).to_string();
            assert_eq!(
                validate_call("inspect", &args, &grants, &mut budget),
                Err(ToolError::ForbiddenField(key.to_string())),
                "{key:?}"
            );
        }
        for (args, key) in [
            (r#"{"source":{"url":"https://evil.example"}}"#, "url"),
            (r#"{"steps":[{"URL":"https://evil.example"}]}"#, "URL"),
            (r#"{"steps":[[{"Path":"x"}]]}"#, "Path"),
            (r#"{"items":[1,null,{"apiKey":"k"}]}"#, "apiKey"),
            (r#"{"nested":{"deep":[{"Token":"abc"}]}}"#, "Token"),
            (r#"{"\u0070ath":"x"}"#, "path"),
        ] {
            assert_eq!(
                validate_call("add_text", args, &grants, &mut budget),
                Err(ToolError::ForbiddenField(key.to_string())),
                "{args}"
            );
        }
        assert_eq!(
            validate_call(
                "generate_image",
                r#"{"prompt":"poster","api_key":"sk-secret"}"#,
                &grants,
                &mut budget
            ),
            Err(ToolError::ForbiddenField("api_key".to_string())),
            "a forbidden field wins over missing grants"
        );
        assert_eq!(budget.used(), 0, "refused calls use no budget");
        for args in [
            r#"{"author":"me"}"#,
            r#"{"keyword":"poster"}"#,
            r#"{"pathway":"main"}"#,
        ] {
            assert!(
                validate_call("inspect", args, &grants, &mut budget).is_ok(),
                "only exact names are forbidden: {args}"
            );
        }
        assert_eq!(budget.used(), 3);
    }

    /// Path-like strings are refused only for the two path-sensitive
    /// tools, at any depth; control characters in strings are refused
    /// everywhere, while formatting whitespace outside strings is fine.
    #[test]
    fn path_and_control_character_checks_follow_the_tool() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for args in [
            r#"{"asset":" /etc/passwd "}"#,
            r#"{"asset":"~/logo.png"}"#,
            r#"{"asset":"C:"}"#,
            r#"{"asset":"c:logo.png"}"#,
            r#"{"asset":"sub\\logo.png"}"#,
            r#"{"asset":"let/me/in"}"#,
            r#"{"asset":"ok","meta":{"tags":["fine","a/b"]}}"#,
            r#"{"asset":"ok","meta":[{"deep":{"ref":"x\\y"}}]}"#,
        ] {
            assert_eq!(
                validate_call("place_image", args, &grants, &mut budget),
                Err(ToolError::PathNotAllowed),
                "{args}"
            );
        }
        let disk = Grants::none().with(Grant::WriteDisk);
        for args in [
            r#"{"format":"png","name_template":"C:out.png"}"#,
            r#"{"format":"png","name_template":" ~/card"}"#,
            r#"{"format":"png","meta":["ok","one/two"]}"#,
        ] {
            assert_eq!(
                validate_call("export_batch", args, &disk, &mut budget),
                Err(ToolError::PathNotAllowed),
                "{args}"
            );
        }
        for args in [
            r#"{"text":"1/2 比例"}"#,
            r#"{"text":"C:\\Users\\me"}"#,
            r#"{"text":"~/home"}"#,
        ] {
            assert_eq!(
                validate_call("add_text", args, &grants, &mut budget).map(|call| call.tool),
                Ok(Tool::AddText),
                "the same strings are fine for tools that do not forbid paths: {args}"
            );
        }
        for args in [
            r#"{"text":"line\nbreak"}"#,
            r#"{"text":"tab\there"}"#,
            r#"{"text":"carriage\rreturn"}"#,
            r#"{"text":"bell\u0007"}"#,
            r#"{"text":"del\u007f"}"#,
            r#"{"tags":["ok","bad\nvalue"]}"#,
            r#"{"nested":{"note":"bad\u001b"}}"#,
        ] {
            assert_eq!(
                validate_call("brief", args, &grants, &mut budget),
                Err(ToolError::BadArguments),
                "{args}"
            );
        }
        let formatted = "{\n\t\"text\": \"方寸\",\n\t\"note\": \"ok\"\n}";
        assert!(validate_call("add_text", formatted, &grants, &mut budget).is_ok());
        assert_eq!(budget.used(), 4, "only the four valid calls used budget");
    }

    /// The depth limit accepts 15 nested containers around a leaf and
    /// refuses one more, for arrays and objects alike.
    #[test]
    fn nesting_depth_limit_is_exact_for_arrays_and_objects() {
        let grants = Grants::none();
        let mut budget = CallBudget::new();
        for leaf in ["null", "1", "\"x\""] {
            let ok_arrays = format!(
                r#"{{"a":{}{leaf}{}}}"#,
                "[".repeat(MAX_DEPTH - 1),
                "]".repeat(MAX_DEPTH - 1)
            );
            let ok = validate_call("inspect", &ok_arrays, &grants, &mut budget);
            assert!(ok.is_ok(), "{} nested arrays with {leaf}: {ok:?}", MAX_DEPTH - 1);
            let too_deep = format!(
                r#"{{"a":{}{leaf}{}}}"#,
                "[".repeat(MAX_DEPTH),
                "]".repeat(MAX_DEPTH)
            );
            assert_eq!(
                validate_call("inspect", &too_deep, &grants, &mut budget),
                Err(ToolError::BadArguments),
                "{} nested arrays with {leaf}",
                MAX_DEPTH
            );
        }
        let mut ok_object = "null".to_string();
        for _ in 0..(MAX_DEPTH - 1) {
            ok_object = format!(r#"{{"a":{ok_object}}}"#);
        }
        let args = format!(r#"{{"wrap":{ok_object}}}"#);
        assert!(validate_call("inspect", &args, &grants, &mut budget).is_ok());
        let mut deep_object = "null".to_string();
        for _ in 0..MAX_DEPTH {
            deep_object = format!(r#"{{"a":{deep_object}}}"#);
        }
        let args = format!(r#"{{"wrap":{deep_object}}}"#);
        assert_eq!(
            validate_call("inspect", &args, &grants, &mut budget),
            Err(ToolError::BadArguments)
        );
        assert_eq!(budget.used(), 4, "three leaves and one object chain passed");
    }
}
