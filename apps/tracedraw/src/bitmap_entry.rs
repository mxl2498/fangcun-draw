//! Offline bitmap entry. Read the active layer and its capability declaration
//! from the same immutable snapshot. No host calls or document writes.

use crate::assistant::nondestruct_edit::{ACTION_COLOR_ADJUST, ACTION_CROP, ACTION_MASK};
use crate::assistant::nondestruct_manifest::ReasonCode;
use crate::exchange_manifest::{
    capability_digest, sha256_hex, Alpha, ColorInfo, ExchangeManifest, ManifestError,
};
use serde_json::Value;

/// Revision of the H07 simulated host in assistant/nondestruct_edit.rs.
pub const MOCK_REVISION: &str = "2ca1388eb73586755147e49f744898ac0772382d";
pub const MOCK_VERSION: &str = "0.64.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct MockHost<'a> {
    pub revision: &'a str,
    pub declaration: &'a str,
    pub active_layer: Option<u64>,
    pub selection: Option<Selection>,
    pub canvas_px: [u32; 2],
    pub color: ColorInfo,
    pub alpha: Alpha,
}

/// Typed reasons for a disabled entry. Preserve unknown H03 reason codes.
#[derive(Debug, PartialEq, Eq)]
pub enum Disabled {
    NoHost,
    MissingDeclaration,
    InvalidDeclaration,
    VersionMismatch,
    Unsupported { code: ReasonCode, raw: String },
    NoActiveLayer,
    InvalidCanvas,
    InvalidSelection,
}

#[derive(Debug)]
pub struct Entry<'a> {
    host: &'a MockHost<'a>,
    layer: u64,
    action: &'a str,
}

fn check_action(host: &MockHost<'_>, action: &str) -> Result<(), Disabled> {
    if host.revision != MOCK_REVISION {
        return Err(Disabled::VersionMismatch);
    }
    if host.declaration.trim().is_empty()
        || !matches!(action, ACTION_CROP | ACTION_MASK | ACTION_COLOR_ADJUST)
    {
        return Err(Disabled::MissingDeclaration);
    }
    let declaration: Value =
        serde_json::from_str(host.declaration).map_err(|_| Disabled::InvalidDeclaration)?;
    if declaration.get("schema").and_then(Value::as_u64) != Some(1)
        || declaration.get("host").and_then(Value::as_str) != Some("fangcun-draw")
    {
        return Err(Disabled::InvalidDeclaration);
    }
    let version = declaration
        .get("version")
        .and_then(Value::as_str)
        .ok_or(Disabled::InvalidDeclaration)?;
    if version != MOCK_VERSION {
        return Err(Disabled::VersionMismatch);
    }
    let state = declaration
        .get("actions")
        .ok_or(Disabled::MissingDeclaration)?
        .as_object()
        .ok_or(Disabled::InvalidDeclaration)?
        .get(action)
        .ok_or(Disabled::MissingDeclaration)?;
    match state.get("supported").and_then(Value::as_bool) {
        Some(true) => Ok(()),
        Some(false) => {
            let raw = state
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Other");
            Err(Disabled::Unsupported {
                code: ReasonCode::parse(raw),
                raw: raw.to_owned(),
            })
        }
        None => Err(Disabled::InvalidDeclaration),
    }
}

/// Negotiate once per snapshot, before reading or hashing any image bytes.
/// Only a supported action on a matching host can produce an enabled entry.
pub fn inspect<'a>(host: Option<&'a MockHost<'a>>, action: &'a str) -> Result<Entry<'a>, Disabled> {
    let host = host.ok_or(Disabled::NoHost)?;
    check_action(host, action)?;
    let layer = host.active_layer.ok_or(Disabled::NoActiveLayer)?;
    let [width, height] = host.canvas_px;
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > tracedraw_render::MAX_PIXELS {
        return Err(Disabled::InvalidCanvas);
    }
    if let Some(s) = host.selection {
        if s.width == 0
            || s.height == 0
            || s.x.checked_add(s.width).is_none_or(|right| right > width)
            || s.y
                .checked_add(s.height)
                .is_none_or(|bottom| bottom > height)
        {
            return Err(Disabled::InvalidSelection);
        }
    }
    Ok(Entry {
        host,
        layer,
        action,
    })
}

/// Action, layer and selection stay local. The H04 manifest describes the full canvas.
#[derive(Debug)]
pub struct Task {
    pub action: String,
    pub layer: u64,
    pub selection: Option<Selection>,
    pub manifest: String,
}

impl Entry<'_> {
    /// H05 verifies the encoded PNG against the manifest at the exchange boundary.
    pub fn open(&self, task: &str, png: &[u8]) -> Result<Task, ManifestError> {
        let [width_px, height_px] = self.host.canvas_px;
        let manifest = ExchangeManifest {
            task: task.to_owned(),
            width_px,
            height_px,
            alpha: self.host.alpha,
            color: self.host.color.clone(),
            capability_digest: capability_digest(self.host.declaration)?,
            image_sha256: sha256_hex(png),
        };
        Ok(Task {
            action: self.action.to_owned(),
            layer: self.layer,
            selection: self.host.selection,
            manifest: manifest.to_json()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange_manifest::ColorModel;

    const DECLARATION: &str = r#"{
        "schema":1, "host":"fangcun-draw", "version":"0.64.0",
        "actions":{"crop":{"supported":true},
                   "mask":{"supported":false,"reason":"DisabledByConfig"},
                   "color_adjust":{"supported":false,"reason":"FutureReason"}}}"#;

    fn host() -> MockHost<'static> {
        MockHost {
            revision: MOCK_REVISION,
            declaration: DECLARATION,
            active_layer: Some(17),
            selection: Some(Selection {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            }),
            canvas_px: [3, 2],
            color: ColorInfo {
                model: ColorModel::Rgb,
                bits: 8,
                icc_sha256: None,
            },
            alpha: Alpha::Straight,
        }
    }

    fn png_fixture() -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 3, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[90; 24])
                .unwrap();
        }
        bytes
    }

    #[test]
    fn layer_and_selection_accompany_the_full_canvas_manifest() {
        let bytes = png_fixture();
        let source = host();
        let entry = inspect(Some(&source), ACTION_CROP).unwrap();
        let task = entry.open("demo", &bytes).unwrap();
        assert_eq!(task.action, ACTION_CROP);
        assert_eq!(task.layer, 17);
        assert_eq!(task.selection, source.selection);
        let manifest = ExchangeManifest::parse(&task.manifest).unwrap();
        assert_eq!([manifest.width_px, manifest.height_px], source.canvas_px);
        assert_eq!(manifest.alpha, source.alpha);
        assert_eq!(manifest.color, source.color);
        manifest
            .check("demo", &capability_digest(DECLARATION).unwrap(), &bytes)
            .unwrap();
    }

    #[test]
    fn no_selection_is_distinct_from_missing_layer() {
        let mut source = host();
        source.selection = None;
        let entry = inspect(Some(&source), ACTION_CROP).unwrap();
        assert_eq!(entry.open("demo", &png_fixture()).unwrap().selection, None);
        source.active_layer = None;
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::NoActiveLayer
        );
    }

    #[test]
    fn absent_host_wrong_build_and_wrong_version_disable_the_entry() {
        assert_eq!(inspect(None, ACTION_CROP).unwrap_err(), Disabled::NoHost);
        let mut source = host();
        source.revision = "different-build";
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::VersionMismatch
        );
        let older = DECLARATION.replace("0.64.0", "0.63.0");
        let source = MockHost {
            declaration: &older,
            ..host()
        };
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::VersionMismatch
        );
    }

    #[test]
    fn undeclared_or_malformed_actions_fail_closed() {
        let mut source = host();
        let extra = DECLARATION.replace("crop", "future_action");
        source.declaration = &extra;
        for action in [ACTION_CROP, "future_action"] {
            assert_eq!(
                inspect(Some(&source), action).unwrap_err(),
                Disabled::MissingDeclaration
            );
        }
        source.declaration = r#"{"schema":1,"host":"fangcun-draw","version":"0.64.0"}"#;
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::MissingDeclaration
        );
        source.declaration = "{";
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::InvalidDeclaration
        );
        let invalid = DECLARATION.replace("true", "1");
        let source = MockHost {
            declaration: &invalid,
            ..host()
        };
        assert_eq!(
            inspect(Some(&source), ACTION_CROP).unwrap_err(),
            Disabled::InvalidDeclaration
        );
    }

    #[test]
    fn unsupported_actions_retain_the_host_reason() {
        let source = host();
        for (action, code, raw) in [
            (
                ACTION_MASK,
                ReasonCode::DisabledByConfig,
                "DisabledByConfig",
            ),
            (ACTION_COLOR_ADJUST, ReasonCode::Other, "FutureReason"),
        ] {
            assert_eq!(
                inspect(Some(&source), action).unwrap_err(),
                Disabled::Unsupported {
                    code,
                    raw: raw.to_owned()
                }
            );
        }
    }

    #[test]
    fn invalid_canvas_and_bad_task_are_rejected() {
        for size in [[0, 1], [u32::MAX, u32::MAX]] {
            let source = MockHost {
                canvas_px: size,
                ..host()
            };
            assert_eq!(
                inspect(Some(&source), ACTION_CROP).unwrap_err(),
                Disabled::InvalidCanvas
            );
        }
        let source = host();
        let entry = inspect(Some(&source), ACTION_CROP).unwrap();
        assert_eq!(
            entry.open("bad task", &png_fixture()).unwrap_err(),
            ManifestError::InvalidValue("task")
        );
    }

    #[test]
    fn reject_empty_outside_and_overflowing_selections() {
        let mut source = host();
        for (x, y, width, height) in [(0, 0, 0, 1), (0, 1, 1, 2), (u32::MAX, 0, 1, 1)] {
            source.selection = Some(Selection {
                x,
                y,
                width,
                height,
            });
            assert_eq!(
                inspect(Some(&source), ACTION_CROP).unwrap_err(),
                Disabled::InvalidSelection
            );
        }
    }
}
