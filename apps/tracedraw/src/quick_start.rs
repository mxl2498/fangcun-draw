//! The Quick Start order draft keeps only a small, typed set of safe fields.

use serde::{Deserialize, Serialize};
use std::fmt;

const VERSION: u8 = 1;
const FILE_NAME: &str = "quick-start-draft.json";
#[cfg(target_arch = "wasm32")]
const WEB_KEY: &str = "tracedraw.quick-start-draft";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProductKind {
    #[default]
    Poster,
    Card,
    Label,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OrderDraft {
    version: u8,
    pub kind: ProductKind,
    pub width_mm: u32,
    pub height_mm: u32,
    pub quantity: u32,
}

impl Default for OrderDraft {
    fn default() -> Self {
        Self {
            version: VERSION,
            kind: ProductKind::default(),
            width_mm: 0,
            height_mm: 0,
            quantity: 0,
        }
    }
}

impl OrderDraft {
    fn validate(&self) -> Result<(), DraftError> {
        if self.version != VERSION {
            return Err(DraftError("unsupported draft version"));
        }
        if self.width_mm > 100_000 || self.height_mm > 100_000 || self.quantity > 1_000_000 {
            return Err(DraftError("draft values are outside the allowed range"));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct DraftError(&'static str);

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DraftError {}

fn decode(bytes: &[u8]) -> Result<OrderDraft, DraftError> {
    let draft: OrderDraft =
        serde_json::from_slice(bytes).map_err(|_| DraftError("draft data is invalid"))?;
    draft.validate()?;
    Ok(draft)
}

pub(crate) fn load() -> Result<Option<OrderDraft>, DraftError> {
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_storage()?;
        let Some(value) = storage
            .get_item(WEB_KEY)
            .map_err(|_| DraftError("could not read local draft storage"))?
        else {
            return Ok(None);
        };
        return decode(value.as_bytes()).map(Some);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = native_path()?;
        match std::fs::read(path) {
            Ok(bytes) => decode(&bytes).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(DraftError("could not read local draft")),
        }
    }
}

pub(crate) fn save(draft: &OrderDraft) -> Result<(), DraftError> {
    draft.validate()?;
    let bytes =
        serde_json::to_vec(draft).map_err(|_| DraftError("could not encode local draft"))?;
    #[cfg(target_arch = "wasm32")]
    {
        web_storage()?
            .set_item(
                WEB_KEY,
                std::str::from_utf8(&bytes)
                    .map_err(|_| DraftError("could not encode local draft"))?,
            )
            .map_err(|_| DraftError("could not save local draft"))?;
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = native_path()?;
        let dir = path
            .parent()
            .ok_or(DraftError("local draft location is unavailable"))?;
        std::fs::create_dir_all(dir).map_err(|_| DraftError("could not prepare local draft"))?;
        let temporary = dir.join("quick-start-draft.tmp");
        std::fs::write(&temporary, bytes).map_err(|_| DraftError("could not write local draft"))?;
        std::fs::rename(temporary, path).map_err(|_| DraftError("could not save local draft"))
    }
}

pub(crate) fn clear() -> Result<(), DraftError> {
    #[cfg(target_arch = "wasm32")]
    {
        web_storage()?
            .remove_item(WEB_KEY)
            .map_err(|_| DraftError("could not clear local draft"))?;
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::fs::remove_file(native_path()?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(DraftError("could not clear local draft")),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_path() -> Result<std::path::PathBuf, DraftError> {
    crate::settings::config_dir()
        .map(|dir| dir.join(FILE_NAME))
        .ok_or(DraftError("local draft location is unavailable"))
}

#[cfg(target_arch = "wasm32")]
fn web_storage() -> Result<web_sys::Storage, DraftError> {
    web_sys::window()
        .ok_or(DraftError("local draft storage is unavailable"))?
        .local_storage()
        .map_err(|_| DraftError("local draft storage is unavailable"))?
        .ok_or(DraftError("local draft storage is unavailable"))
}

pub(crate) mod brief;

#[derive(Default)]
pub(crate) struct Start {
    pub detected: Option<brief::Brief>,
    pub draft: OrderDraft,
    pub note: String,
    pub editing: bool,
    pub saved: bool,
    pub failed: bool,
}

impl Start {
    pub fn resume(&mut self) {
        self.restore(load());
    }

    fn restore(&mut self, result: Result<Option<OrderDraft>, DraftError>) {
        match result {
            Ok(Some(draft)) => {
                self.draft = draft;
                self.note.clear();
                self.detected = None;
                self.saved = true;
                self.failed = false;
            }
            Ok(None) | Err(_) => {
                self.failed = true;
                self.saved = false;
            }
        }
        self.editing = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_restores_fields_only_and_keeps_input_on_failure() {
        let mut state = Start {
            note: "temporary".into(),
            ..Default::default()
        };
        state.restore(Ok(None));
        assert!(state.failed && state.editing);
        assert_eq!(state.note, "temporary");
        let draft = OrderDraft {
            width_mm: 90,
            height_mm: 54,
            quantity: 30,
            ..Default::default()
        };
        state.restore(Ok(Some(draft.clone())));
        assert_eq!(state.draft, draft);
        assert!(state.saved && !state.failed && state.note.is_empty());
    }

    #[test]
    fn draft_serialization_contains_only_the_allowlisted_fields() {
        let draft = OrderDraft {
            kind: ProductKind::Card,
            width_mm: 90,
            height_mm: 54,
            quantity: 250,
            ..OrderDraft::default()
        };
        let value = serde_json::to_value(draft).expect("serializes");
        let fields = value.as_object().expect("draft object");
        assert_eq!(
            fields.keys().map(String::as_str).collect::<Vec<_>>(),
            ["height_mm", "kind", "quantity", "version", "width_mm"]
        );
    }

    #[test]
    fn draft_rejects_unallowlisted_or_invalid_values() {
        assert!(decode(
            br#"{"version":1,"kind":"poster","width_mm":0,"height_mm":0,"quantity":0,"description":"private"}"#
        )
        .is_err());
        assert!(decode(
            br#"{"version":1,"kind":"poster","width_mm":100001,"height_mm":0,"quantity":0}"#
        )
        .is_err());
        assert!(decode(
            br#"{"version":2,"kind":"poster","width_mm":0,"height_mm":0,"quantity":0}"#
        )
        .is_err());
    }

    #[test]
    fn draft_round_trips_the_supported_order_fields() {
        let draft = OrderDraft {
            kind: ProductKind::Label,
            width_mm: 80,
            height_mm: 50,
            quantity: 100,
            ..OrderDraft::default()
        };
        let encoded = serde_json::to_vec(&draft).expect("serializes");
        assert_eq!(decode(&encoded).expect("valid draft"), draft);
    }
}
