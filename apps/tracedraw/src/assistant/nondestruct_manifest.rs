//! Exchange manifest for non-destructive bitmap edits (H07 part B).
//!
//! An edit result leaves the simulated bitmap host as a JSON manifest on
//! the vector side. The manifest carries the H04 fields (schema, task,
//! dimensions, alpha, colour, capability digest and image checksum), the
//! action that ran, whether it succeeded, the original checksum and a
//! reason code when it did not. Every manifest produced here leaves the
//! original image untouched: the result is returned, never substituted.

use std::fmt;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::nondestruct_edit::{
    EditResult, Failure, Session, ACTION_CROP, ACTION_COLOR_ADJUST, ACTION_MASK,
};

/// Manifest version, matching H04.
pub const SCHEMA_VERSION: u64 = 1;
/// Longest accepted task identifier, matching H04.
pub const MAX_TASK_LEN: usize = 64;
/// Alpha form emitted for the RGBA working copy.
pub const ALPHA_STRAIGHT: &str = "straight";
/// Colour model of the RGBA working copy.
pub const COLOR_MODEL: &str = "rgb";
/// Bits per channel of the RGBA working copy.
pub const COLOR_BITS: u8 = 8;

/// Reason codes shared with H03 capability negotiation and H04 manifest
/// validation. Unknown codes are preserved as [`ReasonCode::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasonCode {
    NotImplemented,
    MissingDependency,
    LicenseRestricted,
    PlatformUnsupported,
    DisabledByConfig,
    Other,
    InvalidValue,
    CapabilityChanged,
    ChecksumMismatch,
    NoHost,
}

impl ReasonCode {
    pub fn code(self) -> &'static str {
        match self {
            ReasonCode::NotImplemented => "NotImplemented",
            ReasonCode::MissingDependency => "MissingDependency",
            ReasonCode::LicenseRestricted => "LicenseRestricted",
            ReasonCode::PlatformUnsupported => "PlatformUnsupported",
            ReasonCode::DisabledByConfig => "DisabledByConfig",
            ReasonCode::Other => "Other",
            ReasonCode::InvalidValue => "InvalidValue",
            ReasonCode::CapabilityChanged => "CapabilityChanged",
            ReasonCode::ChecksumMismatch => "ChecksumMismatch",
            ReasonCode::NoHost => "NoHost",
        }
    }

    pub fn parse(text: &str) -> ReasonCode {
        match text {
            "NotImplemented" => ReasonCode::NotImplemented,
            "MissingDependency" => ReasonCode::MissingDependency,
            "LicenseRestricted" => ReasonCode::LicenseRestricted,
            "PlatformUnsupported" => ReasonCode::PlatformUnsupported,
            "DisabledByConfig" => ReasonCode::DisabledByConfig,
            "InvalidValue" => ReasonCode::InvalidValue,
            "CapabilityChanged" => ReasonCode::CapabilityChanged,
            "ChecksumMismatch" => ReasonCode::ChecksumMismatch,
            "NoHost" => ReasonCode::NoHost,
            _ => ReasonCode::Other,
        }
    }
}

/// Why a manifest entry could not be built or checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    InvalidTask,
    InvalidDigest,
    InvalidJson,
    MissingField(&'static str),
    WrongType(&'static str),
    InvalidValue(&'static str),
    UnsupportedSchema,
    WrongTask,
    CapabilityChanged,
    ChecksumMismatch,
    OriginalReplaced,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::InvalidTask => write!(f, "invalid task identifier"),
            ManifestError::InvalidDigest => write!(f, "invalid capability digest"),
            ManifestError::InvalidJson => write!(f, "invalid manifest JSON"),
            ManifestError::MissingField(name) => write!(f, "missing field {name}"),
            ManifestError::WrongType(name) => write!(f, "wrong type for field {name}"),
            ManifestError::InvalidValue(name) => write!(f, "invalid value for field {name}"),
            ManifestError::UnsupportedSchema => write!(f, "unsupported manifest schema"),
            ManifestError::WrongTask => write!(f, "manifest belongs to another task"),
            ManifestError::CapabilityChanged => write!(f, "capability declaration changed"),
            ManifestError::ChecksumMismatch => write!(f, "image checksum does not match"),
            ManifestError::OriginalReplaced => write!(f, "manifest would replace the original"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// The H04 colour block of an edit result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorInfo {
    pub model: String,
    pub bits: u8,
    pub icc_sha256: Option<String>,
}

/// The result of one non-destructive edit, returned to the vector side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditManifest {
    pub schema: u64,
    pub task: String,
    pub width_px: u32,
    pub height_px: u32,
    pub alpha: String,
    pub color: ColorInfo,
    pub capability_digest: String,
    /// SHA-256 of the returned bitmap bytes.
    pub image_sha256: String,
    /// SHA-256 of the untouched original bitmap bytes.
    pub original_sha256: String,
    /// One of [`ACTION_CROP`], [`ACTION_MASK`] or [`ACTION_COLOR_ADJUST`].
    pub action: String,
    pub succeeded: bool,
    /// Present when the edit was refused, using an H03/H04 reason code.
    pub reason: Option<ReasonCode>,
    /// Always false: H07 returns the result and never replaces the original.
    pub replace_original: bool,
}

/// Validate a task identifier with the H04 rules.
pub fn valid_task(task: &str) -> bool {
    !task.is_empty()
        && task.len() <= MAX_TASK_LEN
        && task
            .bytes()
            .all(|b| b.is_ascii_graphic())
}

/// Lowercase hex SHA-256 of `bytes`, matching H04's checksum field.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Canonical JSON SHA-256 of a capability declaration, matching H04:
/// object keys sorted by UTF-8 bytes, no whitespace outside strings,
/// integers only.
pub fn capability_digest(declaration: &str) -> Result<String, ManifestError> {
    let value: Value = serde_json::from_str(declaration).map_err(|_| ManifestError::InvalidJson)?;
    let canonical = canonical_json(&value)?;
    Ok(sha256_hex(canonical.as_bytes()))
}

fn canonical_json(value: &Value) -> Result<String, ManifestError> {
    match value {
        Value::Null => Ok("null".to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i.to_string())
            } else {
                Err(ManifestError::InvalidValue("number"))
            }
        }
        Value::String(s) => {
            serde_json::to_string(s).map_err(|_| ManifestError::InvalidValue("string"))
        }
        Value::Array(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(canonical_json(item)?);
            }
            Ok(format!("[{}]", parts.join(",")))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            let mut parts = Vec::with_capacity(keys.len());
            for key in keys {
                let own = map.get(key).ok_or(ManifestError::MissingField("key"))?;
                let k = serde_json::to_string(key)
                    .map_err(|_| ManifestError::InvalidValue("key"))?;
                parts.push(format!("{k}:{}", canonical_json(own)?));
            }
            Ok(format!("{{{}}}", parts.join(",")))
        }
    }
}

/// Map an edit failure to a reason code shared with H03/H04.
pub fn reason_for_failure(failure: Failure) -> ReasonCode {
    match failure {
        Failure::InvalidRect | Failure::OutOfBounds | Failure::InvalidParameter => {
            ReasonCode::InvalidValue
        }
        Failure::NoOriginal => ReasonCode::MissingDependency,
    }
}

/// Build the manifest returned for one attempted edit. Refused edits
/// still produce a manifest with `succeeded = false`, the unchanged
/// checksum and a reason code, so the vector side never substitutes the
/// original on failure.
pub fn from_result(
    session: &Session,
    result: &EditResult,
    task: &str,
    digest: &str,
) -> Result<EditManifest, ManifestError> {
    if !valid_task(task) {
        return Err(ManifestError::InvalidTask);
    }
    if !valid_digest(digest) {
        return Err(ManifestError::InvalidDigest);
    }
    let original = session.original();
    let working = session.working();
    let reason = result
        .failure
        .as_ref()
        .map(|failure| reason_for_failure(failure.clone()));
    Ok(EditManifest {
        schema: SCHEMA_VERSION,
        task: task.to_string(),
        width_px: working.width(),
        height_px: working.height(),
        alpha: ALPHA_STRAIGHT.to_string(),
        color: ColorInfo {
            model: COLOR_MODEL.to_string(),
            bits: COLOR_BITS,
            icc_sha256: None,
        },
        capability_digest: digest.to_string(),
        image_sha256: sha256_hex(working.pixels()),
        original_sha256: sha256_hex(original.pixels()),
        action: result.action.to_string(),
        succeeded: result.succeeded,
        reason,
        replace_original: false,
    })
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl EditManifest {
    /// Render the H04-compatible JSON manifest. Unknown fields are not
    /// emitted; optional `color.icc_sha256` is omitted when absent.
    pub fn to_json(&self) -> Result<String, ManifestError> {
        let mut color = Map::new();
        color.insert("model".to_string(), Value::String(self.color.model.clone()));
        color.insert("bits".to_string(), Value::from(self.color.bits));
        if let Some(icc) = &self.color.icc_sha256 {
            color.insert("icc_sha256".to_string(), Value::String(icc.clone()));
        }
        let mut root = Map::new();
        root.insert("schema".to_string(), Value::from(self.schema));
        root.insert("task".to_string(), Value::String(self.task.clone()));
        root.insert("width_px".to_string(), Value::from(self.width_px));
        root.insert("height_px".to_string(), Value::from(self.height_px));
        root.insert("alpha".to_string(), Value::String(self.alpha.clone()));
        root.insert("color".to_string(), Value::Object(color));
        root.insert(
            "capability_digest".to_string(),
            Value::String(self.capability_digest.clone()),
        );
        root.insert("image_sha256".to_string(), Value::String(self.image_sha256.clone()));
        root.insert(
            "original_sha256".to_string(),
            Value::String(self.original_sha256.clone()),
        );
        root.insert("action".to_string(), Value::String(self.action.clone()));
        root.insert("succeeded".to_string(), Value::Bool(self.succeeded));
        root.insert("replace_original".to_string(), Value::Bool(self.replace_original));
        if let Some(reason) = self.reason {
            root.insert("reason".to_string(), Value::String(reason.code().to_string()));
        }
        serde_json::to_string(&Value::Object(root))
            .map_err(|_| ManifestError::InvalidJson)
    }

    /// Parse a manifest produced by [`Self::to_json`]. Unknown JSON
    /// fields are ignored, as required by H04.
    pub fn parse(text: &str) -> Result<EditManifest, ManifestError> {
        let value: Value = serde_json::from_str(text).map_err(|_| ManifestError::InvalidJson)?;
        let obj = value.as_object().ok_or(ManifestError::InvalidJson)?;
        let field = |name: &'static str| -> Result<&Value, ManifestError> {
            obj.get(name).ok_or(ManifestError::MissingField(name))
        };
        let string = |name: &'static str| -> Result<String, ManifestError> {
            field(name)?
                .as_str()
                .map(str::to_string)
                .ok_or(ManifestError::WrongType(name))
        };
        let u32_field = |name: &'static str| -> Result<u32, ManifestError> {
            field(name)?
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or(ManifestError::WrongType(name))
        };
        let schema = field("schema")?
            .as_u64()
            .ok_or(ManifestError::WrongType("schema"))?;
        if schema != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema);
        }
        let task = string("task")?;
        if !valid_task(&task) {
            return Err(ManifestError::InvalidValue("task"));
        }
        let color = field("color")?
            .as_object()
            .ok_or(ManifestError::WrongType("color"))?;
        let model = color
            .get("model")
            .and_then(Value::as_str)
            .ok_or(ManifestError::MissingField("color.model"))?
            .to_string();
        let bits = color
            .get("bits")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .ok_or(ManifestError::WrongType("color.bits"))?;
        let icc_sha256 = match color.get("icc_sha256") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or(ManifestError::WrongType("color.icc_sha256"))?
                    .to_string(),
            ),
        };
        let digest = string("capability_digest")?;
        if !valid_digest(&digest) {
            return Err(ManifestError::InvalidValue("capability_digest"));
        }
        let image_sha256 = string("image_sha256")?;
        if !valid_digest(&image_sha256) {
            return Err(ManifestError::InvalidValue("image_sha256"));
        }
        let original_sha256 = string("original_sha256")?;
        if !valid_digest(&original_sha256) {
            return Err(ManifestError::InvalidValue("original_sha256"));
        }
        let action = string("action")?;
        if !matches!(action.as_str(), ACTION_CROP | ACTION_MASK | ACTION_COLOR_ADJUST) {
            return Err(ManifestError::InvalidValue("action"));
        }
        let succeeded = field("succeeded")?
            .as_bool()
            .ok_or(ManifestError::WrongType("succeeded"))?;
        let replace_original = field("replace_original")?
            .as_bool()
            .ok_or(ManifestError::WrongType("replace_original"))?;
        let reason = match obj.get("reason") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                ReasonCode::parse(v.as_str().ok_or(ManifestError::WrongType("reason"))?),
            ),
        };
        Ok(EditManifest {
            schema,
            task,
            width_px: u32_field("width_px")?,
            height_px: u32_field("height_px")?,
            alpha: string("alpha")?,
            color: ColorInfo {
                model,
                bits,
                icc_sha256,
            },
            capability_digest: digest,
            image_sha256,
            original_sha256,
            action,
            succeeded,
            reason,
            replace_original,
        })
    }

    /// Check a manifest before the vector side accepts it: task and
    /// capability digest must still match, the original must never be
    /// replaced, and the returned checksum must match `result_pixels`.
    pub fn check(
        &self,
        task: &str,
        digest: &str,
        result_pixels: &[u8],
        original_pixels: &[u8],
    ) -> Result<(), ManifestError> {
        if self.schema != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema);
        }
        if self.replace_original {
            return Err(ManifestError::OriginalReplaced);
        }
        if self.task != task {
            return Err(ManifestError::WrongTask);
        }
        if self.capability_digest != digest {
            return Err(ManifestError::CapabilityChanged);
        }
        if self.image_sha256 != sha256_hex(result_pixels) {
            return Err(ManifestError::ChecksumMismatch);
        }
        if self.original_sha256 != sha256_hex(original_pixels) {
            return Err(ManifestError::OriginalReplaced);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::nondestruct_edit::{
        Bitmap, Edit, MaskShape, Original,
    };

    const DECLARATION: &str = concat!(
        r#"{"schema":1,"actions":{"crop":{"supported":true},"#,
        r#""mask":{"supported":true},"color_adjust":{"supported":true}}}"#
    );

    fn digest() -> String {
        capability_digest(DECLARATION).expect("digest")
    }

    fn fixture() -> (Original, Session) {
        let bitmap = Bitmap::new(3, 2, vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255,
            100, 110, 120, 255, 130, 140, 150, 255, 160, 170, 180, 255,
        ])
        .expect("bitmap");
        let original = Original::new(bitmap);
        let session = Session::begin(&original);
        (original, session)
    }

    fn crop() -> Edit {
        Edit::Crop { x: 0, y: 0, width: 2, height: 2 }
    }

    fn mask() -> Edit {
        Edit::Mask {
            shape: MaskShape::Rect { x: 0, y: 0, width: 1, height: 1 },
            invert: false,
        }
    }

    fn adjust() -> Edit {
        Edit::ColorAdjust { brightness: 10, contrast: 0, saturation: 0 }
    }

    #[test]
    fn a_crop_result_becomes_an_h04_manifest_returning_the_result_only() {
        let (original, mut session) = fixture();
        let result = session.apply(crop()).expect("crop");
        let entry = from_result(&session, &result, "t17", &digest()).expect("manifest");

        assert_eq!(entry.schema, SCHEMA_VERSION);
        assert_eq!(entry.task, "t17");
        assert_eq!(entry.action, ACTION_CROP);
        assert!(entry.succeeded);
        assert_eq!(entry.reason, None);
        assert!(!entry.replace_original);
        assert_eq!(entry.width_px, 2);
        assert_eq!(entry.height_px, 2);
        assert_eq!(entry.alpha, "straight");
        assert_eq!(entry.color.model, "rgb");
        assert_eq!(entry.color.bits, 8);
        assert_eq!(entry.capability_digest, digest());
        assert_eq!(entry.original_sha256, sha256_hex(original.bitmap().pixels()));
        assert_eq!(entry.image_sha256, sha256_hex(session.working().pixels()));
        assert_ne!(entry.original_sha256, entry.image_sha256);
        assert!(entry
            .check("t17", &digest(), session.working().pixels(), original.bitmap().pixels())
            .is_ok());
    }

    #[test]
    fn mask_and_color_adjust_results_round_trip_through_json() {
        let (original, mut session) = fixture();
        for (edit, action) in [(mask(), ACTION_MASK), (adjust(), ACTION_COLOR_ADJUST)] {
            let result = session.apply(edit).expect("edit");
            let entry = from_result(&session, &result, "t17", &digest()).expect("manifest");
            let json = entry.to_json().expect("json");
            let parsed = EditManifest::parse(&json).expect("parse");
            assert_eq!(parsed, entry);
            assert_eq!(parsed.action, action);
            assert!(parsed
                .check("t17", &digest(), session.working().pixels(), original.bitmap().pixels())
                .is_ok());
        }
    }

    #[test]
    fn refused_edits_return_a_manifest_with_a_reason_and_keep_the_original() {
        let (original, mut session) = fixture();
        let before = session.working().pixels().to_vec();
        let bad = Edit::Crop { x: 9, y: 0, width: 1, height: 1 };
        assert!(session.apply(bad.clone()).is_err());
        let report = session.preview(&bad);
        let entry = from_result(&session, &report, "t17", &digest()).expect("manifest");

        assert!(!entry.succeeded);
        assert_eq!(entry.reason, Some(ReasonCode::InvalidValue));
        assert!(!entry.replace_original);
        assert_eq!(entry.image_sha256, entry.original_sha256);
        assert_eq!(entry.original_sha256, sha256_hex(original.bitmap().pixels()));
        assert_eq!(session.working().pixels(), before.as_slice());
        assert!(entry
            .check("t17", &digest(), session.working().pixels(), original.bitmap().pixels())
            .is_ok());
    }

    #[test]
    fn capability_digest_is_stable_under_key_order_and_whitespace() {
        let other = r#"{ "schema": 1, "actions": { "color_adjust": { "supported": true },
            "crop": {"supported": true}, "mask": {"supported": true} } }"#;
        assert_eq!(capability_digest(DECLARATION), capability_digest(other));
        assert_eq!(capability_digest(DECLARATION).expect("digest").len(), 64);
        assert!(capability_digest("{not json").is_err());
        assert!(capability_digest(r#"{"x":1.5}"#).is_err());
    }

    #[test]
    fn check_refuses_wrong_task_changed_capability_and_bad_checksum() {
        let (_original, mut session) = fixture();
        let result = session.apply(crop()).expect("crop");
        let entry = from_result(&session, &result, "t17", &digest()).expect("manifest");
        let pixels = session.working().pixels();
        let original = session.original().pixels();

        assert_eq!(entry.check("t18", &digest(), pixels, original), Err(ManifestError::WrongTask));
        assert_eq!(
            entry.check("t17", &sha256_hex(b"other"), pixels, original),
            Err(ManifestError::CapabilityChanged)
        );
        assert_eq!(
            entry.check("t17", &digest(), &[], original),
            Err(ManifestError::ChecksumMismatch)
        );
        assert_eq!(
            entry.check("t17", &digest(), pixels, &[]),
            Err(ManifestError::OriginalReplaced)
        );
        let mut replaced = entry.clone();
        replaced.replace_original = true;
        assert_eq!(
            replaced.check("t17", &digest(), pixels, original),
            Err(ManifestError::OriginalReplaced)
        );
    }

    #[test]
    fn parsing_rejects_bad_schema_and_unknown_reason_degrades_to_other() {
        let (_original, mut session) = fixture();
        let result = session.apply(crop()).expect("crop");
        let mut entry = from_result(&session, &result, "t17", &digest()).expect("manifest");
        entry.reason = Some(ReasonCode::InvalidValue);

        let json = entry.to_json().expect("json");
        assert_eq!(ReasonCode::parse("UnknownReason"), ReasonCode::Other);
        assert!(EditManifest::parse(r#"{"schema":2}"#).is_err());
        assert!(EditManifest::parse("not json").is_err());

        let with_unknown = json.replace("InvalidValue", "FutureReason");
        let parsed = EditManifest::parse(&with_unknown).expect("parse");
        assert_eq!(parsed.reason, Some(ReasonCode::Other));
        assert_eq!(parsed.capability_digest, entry.capability_digest);
    }

    #[test]
    fn builders_and_reason_mapping_validate_inputs() {
        assert!(valid_task("t17"));
        assert!(!valid_task(""));
        assert!(!valid_task("has space"));
        assert!(!valid_task(&"x".repeat(MAX_TASK_LEN + 1)));
        assert!(valid_digest(&digest()));
        assert!(!valid_digest("ABCDEF"));
        assert_eq!(reason_for_failure(Failure::NoOriginal), ReasonCode::MissingDependency);
        assert_eq!(reason_for_failure(Failure::OutOfBounds), ReasonCode::InvalidValue);
        assert_eq!(ReasonCode::Other.code(), "Other");
        assert!(!ManifestError::WrongTask.to_string().is_empty());
    }
}
