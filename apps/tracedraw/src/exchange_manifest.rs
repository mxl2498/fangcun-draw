use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub const SCHEMA_VERSION: u64 = 1;
pub const MAX_TASK_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alpha {
    None,
    Straight,
    Premultiplied,
}

impl Alpha {
    pub fn name(self) -> &'static str {
        match self {
            Alpha::None => "none",
            Alpha::Straight => "straight",
            Alpha::Premultiplied => "premultiplied",
        }
    }

    pub fn parse(text: &str) -> Option<Alpha> {
        match text {
            "none" => Some(Alpha::None),
            "straight" => Some(Alpha::Straight),
            "premultiplied" => Some(Alpha::Premultiplied),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorModel {
    Rgb,
    Gray,
}

impl ColorModel {
    pub fn name(self) -> &'static str {
        match self {
            ColorModel::Rgb => "rgb",
            ColorModel::Gray => "gray",
        }
    }

    pub fn parse(text: &str) -> Option<ColorModel> {
        match text {
            "rgb" => Some(ColorModel::Rgb),
            "gray" => Some(ColorModel::Gray),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorInfo {
    pub model: ColorModel,
    pub bits: u8,
    pub icc_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExchangeManifest {
    pub task: String,
    pub width_px: u32,
    pub height_px: u32,
    pub alpha: Alpha,
    pub color: ColorInfo,
    pub capability_digest: String,
    pub image_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Json,
    MissingField(&'static str),
    WrongType(&'static str),
    InvalidValue(&'static str),
    UnsupportedSchema,
    WrongTask,
    CapabilityChanged,
    ChecksumMismatch,
}

impl ManifestError {
    pub fn code(&self) -> &'static str {
        match self {
            ManifestError::Json => "InvalidJson",
            ManifestError::MissingField(_) => "MissingField",
            ManifestError::WrongType(_) => "WrongType",
            ManifestError::InvalidValue(_) => "InvalidValue",
            ManifestError::UnsupportedSchema => "UnsupportedSchema",
            ManifestError::WrongTask => "WrongTask",
            ManifestError::CapabilityChanged => "CapabilityChanged",
            ManifestError::ChecksumMismatch => "ChecksumMismatch",
        }
    }

    pub fn field(&self) -> Option<&'static str> {
        match self {
            ManifestError::MissingField(name)
            | ManifestError::WrongType(name)
            | ManifestError::InvalidValue(name) => Some(name),
            _ => None,
        }
    }
}

impl ExchangeManifest {
    pub fn parse(text: &str) -> Result<ExchangeManifest, ManifestError> {
        let value: Value = serde_json::from_str(text).map_err(|_| ManifestError::Json)?;
        let map = value
            .as_object()
            .ok_or(ManifestError::WrongType("manifest"))?;
        if number(map, "schema", "schema")? != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema);
        }
        let color = field(map, "color", "color")?
            .as_object()
            .ok_or(ManifestError::WrongType("color"))?;
        let bits = number(color, "bits", "color.bits")?;
        let icc_sha256 = match color.get("icc_sha256") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => return Err(ManifestError::WrongType("color.icc_sha256")),
        };
        let manifest = ExchangeManifest {
            task: string(map, "task", "task")?.to_owned(),
            width_px: side(map, "width_px")?,
            height_px: side(map, "height_px")?,
            alpha: Alpha::parse(string(map, "alpha", "alpha")?)
                .ok_or(ManifestError::InvalidValue("alpha"))?,
            color: ColorInfo {
                model: ColorModel::parse(string(color, "model", "color.model")?)
                    .ok_or(ManifestError::InvalidValue("color.model"))?,
                bits: u8::try_from(bits).map_err(|_| ManifestError::InvalidValue("color.bits"))?,
                icc_sha256,
            },
            capability_digest: string(map, "capability_digest", "capability_digest")?.to_owned(),
            image_sha256: string(map, "image_sha256", "image_sha256")?.to_owned(),
        };
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn to_json(&self) -> Result<String, ManifestError> {
        self.validate()?;
        let mut color = json!({
            "model": self.color.model.name(),
            "bits": self.color.bits,
        });
        if let Some(icc) = &self.color.icc_sha256 {
            color["icc_sha256"] = json!(icc);
        }
        Ok(canonical_json(&json!({
            "schema": SCHEMA_VERSION,
            "task": self.task,
            "width_px": self.width_px,
            "height_px": self.height_px,
            "alpha": self.alpha.name(),
            "color": color,
            "capability_digest": self.capability_digest,
            "image_sha256": self.image_sha256,
        })))
    }

    pub fn check(
        &self,
        task: &str,
        capability_digest: &str,
        image: &[u8],
    ) -> Result<(), ManifestError> {
        if self.task != task {
            return Err(ManifestError::WrongTask);
        }
        if self.capability_digest != capability_digest {
            return Err(ManifestError::CapabilityChanged);
        }
        if self.image_sha256 != sha256_hex(image) {
            return Err(ManifestError::ChecksumMismatch);
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), ManifestError> {
        if self.task.is_empty()
            || self.task.len() > MAX_TASK_LEN
            || !self.task.chars().all(|c| c.is_ascii_graphic())
        {
            return Err(ManifestError::InvalidValue("task"));
        }
        if self.width_px == 0 {
            return Err(ManifestError::InvalidValue("width_px"));
        }
        if self.height_px == 0 {
            return Err(ManifestError::InvalidValue("height_px"));
        }
        if u64::from(self.width_px) * u64::from(self.height_px) > tracedraw_render::MAX_PIXELS {
            return Err(ManifestError::InvalidValue("width_px"));
        }
        if !matches!(self.color.bits, 8 | 16) {
            return Err(ManifestError::InvalidValue("color.bits"));
        }
        if !self.color.icc_sha256.as_deref().is_none_or(is_sha256) {
            return Err(ManifestError::InvalidValue("color.icc_sha256"));
        }
        if !is_sha256(&self.capability_digest) {
            return Err(ManifestError::InvalidValue("capability_digest"));
        }
        if !is_sha256(&self.image_sha256) {
            return Err(ManifestError::InvalidValue("image_sha256"));
        }
        Ok(())
    }
}

pub fn capability_digest(declaration: &str) -> Result<String, ManifestError> {
    let value: Value = serde_json::from_str(declaration).map_err(|_| ManifestError::Json)?;
    Ok(sha256_hex(canonical_json(&value).as_bytes()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .filter_map(|key| {
                    let value = canonical_json(map.get(key)?);
                    Some(format!("{}:{value}", json!(key)))
                })
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn field<'a>(
    map: &'a Map<String, Value>,
    key: &str,
    name: &'static str,
) -> Result<&'a Value, ManifestError> {
    map.get(key).ok_or(ManifestError::MissingField(name))
}

fn string<'a>(
    map: &'a Map<String, Value>,
    key: &str,
    name: &'static str,
) -> Result<&'a str, ManifestError> {
    field(map, key, name)?
        .as_str()
        .ok_or(ManifestError::WrongType(name))
}

fn number(map: &Map<String, Value>, key: &str, name: &'static str) -> Result<u64, ManifestError> {
    field(map, key, name)?
        .as_u64()
        .ok_or(ManifestError::WrongType(name))
}

fn side(map: &Map<String, Value>, name: &'static str) -> Result<u32, ManifestError> {
    u32::try_from(number(map, name, name)?).map_err(|_| ManifestError::InvalidValue(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECLARATION: &str = r#"{
        "schema": 1,
        "host": "fangcun-draw",
        "version": "0.1.0",
        "actions": {
            "crop": { "supported": true },
            "mask": { "supported": true },
            "color_adjust": { "supported": false, "reason": "NotImplemented" }
        }
    }"#;
    const DECLARATION_DIGEST: &str =
        "312cb3fc621eb015d62eb5ab8f0f306f3c66593c3adecf3c6df38b795c631575";
    const IMAGE: &[u8] = b"made-up picture bytes";

    fn sample() -> ExchangeManifest {
        ExchangeManifest {
            task: "t17".to_owned(),
            width_px: 1200,
            height_px: 800,
            alpha: Alpha::Straight,
            color: ColorInfo {
                model: ColorModel::Rgb,
                bits: 8,
                icc_sha256: Some(sha256_hex(b"made-up profile")),
            },
            capability_digest: DECLARATION_DIGEST.to_owned(),
            image_sha256: sha256_hex(IMAGE),
        }
    }

    fn sample_value() -> Value {
        serde_json::from_str(&sample().to_json().expect("a manifest")).expect("json")
    }

    fn parse_with(pointer: &str, value: Value) -> Result<ExchangeManifest, ManifestError> {
        let mut manifest = sample_value();
        *manifest.pointer_mut(pointer).expect("a field") = value;
        ExchangeManifest::parse(&manifest.to_string())
    }

    #[test]
    fn a_manifest_reads_back_as_it_was_written() {
        let mut manifest = sample();
        for alpha in [Alpha::None, Alpha::Straight, Alpha::Premultiplied] {
            for model in [ColorModel::Rgb, ColorModel::Gray] {
                for bits in [8, 16] {
                    for icc_sha256 in [None, Some(sha256_hex(b"profile"))] {
                        manifest.alpha = alpha;
                        manifest.color = ColorInfo {
                            model,
                            bits,
                            icc_sha256,
                        };
                        let text = manifest.to_json().expect("a manifest");
                        assert_eq!(ExchangeManifest::parse(&text), Ok(manifest.clone()));
                    }
                }
            }
        }
    }

    #[test]
    fn the_written_form_is_fixed() {
        let mut manifest = sample();
        manifest.color.icc_sha256 = None;
        manifest.image_sha256 = "a".repeat(64);
        assert_eq!(
            manifest.to_json().expect("a manifest"),
            format!(
                concat!(
                    r#"{{"alpha":"straight","capability_digest":"{}","color":{{"bits":8,"model":"rgb"}},"#,
                    r#""height_px":800,"image_sha256":"{}","schema":1,"task":"t17","width_px":1200}}"#
                ),
                DECLARATION_DIGEST,
                "a".repeat(64)
            )
        );
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let mut value = sample_value();
        value["later"] = json!({ "any": [1, 2] });
        value["color"]["later"] = json!(true);
        assert_eq!(ExchangeManifest::parse(&value.to_string()), Ok(sample()));
    }

    #[test]
    fn every_missing_field_is_named() {
        for name in [
            "schema",
            "task",
            "width_px",
            "height_px",
            "alpha",
            "color",
            "capability_digest",
            "image_sha256",
        ] {
            let mut value = sample_value();
            value.as_object_mut().expect("an object").remove(name);
            let error = ExchangeManifest::parse(&value.to_string()).expect_err(name);
            assert_eq!(error, ManifestError::MissingField(name));
            assert_eq!(error.field(), Some(name));
        }
        for (key, name) in [("model", "color.model"), ("bits", "color.bits")] {
            let mut value = sample_value();
            value["color"]
                .as_object_mut()
                .expect("an object")
                .remove(key);
            assert_eq!(
                ExchangeManifest::parse(&value.to_string()),
                Err(ManifestError::MissingField(name))
            );
        }
    }

    #[test]
    fn wrong_types_are_refused() {
        for (pointer, value, name) in [
            ("/schema", json!("1"), "schema"),
            ("/task", json!(17), "task"),
            ("/width_px", json!(1200.5), "width_px"),
            ("/height_px", json!(-800), "height_px"),
            ("/alpha", json!(true), "alpha"),
            ("/color", json!([]), "color"),
            ("/color/model", json!(null), "color.model"),
            ("/color/bits", json!("8"), "color.bits"),
            ("/color/icc_sha256", json!(1), "color.icc_sha256"),
            ("/capability_digest", json!({}), "capability_digest"),
            ("/image_sha256", json!(null), "image_sha256"),
        ] {
            assert_eq!(
                parse_with(pointer, value),
                Err(ManifestError::WrongType(name))
            );
        }
        assert_eq!(
            ExchangeManifest::parse("[]"),
            Err(ManifestError::WrongType("manifest"))
        );
    }

    #[test]
    fn values_out_of_range_are_refused() {
        for (pointer, value, name) in [
            ("/task", json!(""), "task"),
            ("/task", json!("t 17"), "task"),
            ("/task", json!("t\n"), "task"),
            ("/task", json!("\u{4efb}"), "task"),
            ("/task", json!("t".repeat(65)), "task"),
            ("/width_px", json!(0), "width_px"),
            ("/height_px", json!(0), "height_px"),
            ("/width_px", json!(u64::from(u32::MAX) + 1), "width_px"),
            ("/width_px", json!(u32::MAX), "width_px"),
            ("/alpha", json!("half"), "alpha"),
            ("/color/model", json!("cmyk"), "color.model"),
            ("/color/bits", json!(12), "color.bits"),
            ("/color/bits", json!(264), "color.bits"),
            ("/color/icc_sha256", json!("short"), "color.icc_sha256"),
            (
                "/capability_digest",
                json!("A".repeat(64)),
                "capability_digest",
            ),
            ("/image_sha256", json!("g".repeat(64)), "image_sha256"),
        ] {
            assert_eq!(
                parse_with(pointer, value),
                Err(ManifestError::InvalidValue(name))
            );
        }
    }

    #[test]
    fn checksums_have_exactly_64_digits() {
        for len in [0, 63, 65] {
            assert_eq!(
                parse_with("/image_sha256", json!("a".repeat(len))),
                Err(ManifestError::InvalidValue("image_sha256"))
            );
        }
    }

    #[test]
    fn values_at_the_limits_are_accepted() {
        let task = "t".repeat(64);
        assert_eq!(parse_with("/task", json!(task)).map(|m| m.task), Ok(task));
        assert_eq!(
            parse_with("/task", json!("a-1_b.c")).map(|m| m.task),
            Ok("a-1_b.c".to_owned())
        );
        assert_eq!(
            parse_with("/color/icc_sha256", Value::Null).map(|m| m.color.icc_sha256),
            Ok(None)
        );

        let mut manifest = sample();
        manifest.width_px = 1;
        manifest.height_px = u32::try_from(tracedraw_render::MAX_PIXELS).expect("a side");
        assert!(manifest.to_json().is_ok());
        manifest.height_px += 1;
        assert!(manifest.to_json().is_err());
    }

    #[test]
    fn every_reason_has_its_code_and_field() {
        for (error, code, field) in [
            (ManifestError::Json, "InvalidJson", None),
            (
                ManifestError::MissingField("task"),
                "MissingField",
                Some("task"),
            ),
            (ManifestError::WrongType("task"), "WrongType", Some("task")),
            (
                ManifestError::InvalidValue("task"),
                "InvalidValue",
                Some("task"),
            ),
            (ManifestError::UnsupportedSchema, "UnsupportedSchema", None),
            (ManifestError::WrongTask, "WrongTask", None),
            (ManifestError::CapabilityChanged, "CapabilityChanged", None),
            (ManifestError::ChecksumMismatch, "ChecksumMismatch", None),
        ] {
            assert_eq!((error.code(), error.field()), (code, field));
        }
    }

    #[test]
    fn another_schema_is_refused() {
        for schema in [0, 2, u64::MAX] {
            assert_eq!(
                parse_with("/schema", json!(schema)),
                Err(ManifestError::UnsupportedSchema)
            );
        }
    }

    #[test]
    fn cut_off_text_is_refused() {
        let text = sample().to_json().expect("a manifest");
        for end in 0..text.len() {
            assert_eq!(
                ExchangeManifest::parse(&text[..end]),
                Err(ManifestError::Json)
            );
        }
    }

    #[test]
    fn a_manifest_that_would_not_read_back_is_not_written() {
        let mut manifest = sample();
        manifest.width_px = 0;
        assert_eq!(
            manifest.to_json(),
            Err(ManifestError::InvalidValue("width_px"))
        );
    }

    #[test]
    fn a_result_is_checked_against_its_task_capabilities_and_picture() {
        let manifest = sample();
        assert_eq!(manifest.check("t17", DECLARATION_DIGEST, IMAGE), Ok(()));

        let changed = capability_digest(&DECLARATION.replace("0.1.0", "0.2.0")).expect("a digest");
        for (result, code) in [
            (
                manifest.check("t18", DECLARATION_DIGEST, IMAGE),
                "WrongTask",
            ),
            (manifest.check("t18", &changed, b"other"), "WrongTask"),
            (manifest.check("t17", &changed, IMAGE), "CapabilityChanged"),
            (
                manifest.check("t17", DECLARATION_DIGEST, b"other"),
                "ChecksumMismatch",
            ),
        ] {
            assert_eq!(result.expect_err(code).code(), code);
        }
    }

    #[test]
    fn the_capability_digest_is_stable() {
        let reordered = concat!(
            r#"{"actions":{"color_adjust":{"reason":"NotImplemented","supported":false},"#,
            r#""mask":{"supported":true},"crop":{"supported":true}},"#,
            r#""version":"0.1.0","host":"fangcun-draw","schema":1}"#
        );
        assert_eq!(
            capability_digest(DECLARATION).as_deref(),
            Ok(DECLARATION_DIGEST)
        );
        assert_eq!(
            capability_digest(reordered).as_deref(),
            Ok(DECLARATION_DIGEST)
        );

        let changed = DECLARATION.replacen("true", "false", 1);
        assert_ne!(
            capability_digest(&changed).as_deref(),
            Ok(DECLARATION_DIGEST)
        );
        assert_ne!(capability_digest("[1,2]"), capability_digest("[2,1]"));
        assert_ne!(capability_digest("[1,2]"), capability_digest("[12]"));
        let escaped = r#"{"b\"":[1,2]}"#;
        assert_eq!(
            capability_digest(escaped),
            Ok(sha256_hex(escaped.as_bytes()))
        );
        assert_eq!(capability_digest("{"), Err(ManifestError::Json));
    }
}
