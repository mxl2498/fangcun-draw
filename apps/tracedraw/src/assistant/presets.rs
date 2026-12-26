//! Quick instruction presets (E11, #181): built-in common instructions,
//! the user's own saved presets with a category, and JSON import and
//! export.
//!
//! Presets are kept on this computer only (`settings.assistant_presets`),
//! inside the regular settings file or browser storage. Every saved
//! preset is checked against the field limits ([`MAX_NAME_CHARS`],
//! [`MAX_CATEGORY_CHARS`], [`MAX_INSTRUCTION_BYTES`]) and the list limit
//! ([`MAX_CUSTOM_PRESETS`]); an imported file is checked as a whole
//! ([`MAX_IMPORT_BYTES`], JSON shape, [`FORMAT_VERSION`], count,
//! duplicate names and every field) before anything is merged, so bad
//! data is refused without changing the saved list.
//!
//! Choosing a preset only puts its instruction in the instruction box
//! ([`use_preset`], [`use_builtin`]); it never submits, applies or
//! bypasses the preview confirmation.

use crate::assistant::panel_input::PanelState;
use crate::assistant::variables::MAX_TEMPLATE_LEN;
use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};

/// The version written into exported preset files and the only version
/// [`parse_import`] reads.
pub const FORMAT_VERSION: u32 = 1;

/// How many of the user's own presets may be saved at once.
pub const MAX_CUSTOM_PRESETS: usize = 64;

/// Largest preset name, in characters after trimming.
pub const MAX_NAME_CHARS: usize = 40;

/// Largest category name, in characters after trimming.
pub const MAX_CATEGORY_CHARS: usize = 24;

/// Largest instruction, in UTF-8 bytes after trimming: the instruction
/// box's template limit.
pub const MAX_INSTRUCTION_BYTES: usize = MAX_TEMPLATE_LEN;

/// Largest preset file [`parse_import`] accepts, in bytes.
pub const MAX_IMPORT_BYTES: usize = 64 * 1024;

/// File extension and suggested name of an exported preset file.
pub const FILE_EXTENSION: &str = "json";
pub const DEFAULT_FILE_NAME: &str = "fangcun-presets.json";

/// Language key of the category a saved preset without one belongs to.
pub const DEFAULT_CATEGORY_KEY: &str = "preset.category_custom";

/// One preset the user saved on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub instruction: String,
}

/// A common instruction that ships with the assistant. Built-in presets
/// are not stored in the settings and are not exported; their names and
/// categories are language keys. The instruction stays the Chinese text
/// the local parser understands in every interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    pub id: &'static str,
    pub name_key: &'static str,
    pub category_key: &'static str,
    pub instruction: &'static str,
}

pub const BUILTINS: [Builtin; 5] = [
    Builtin {
        id: "move_up_3_mm",
        name_key: "preset.builtin_move_up_3_mm",
        category_key: "preset.category_move",
        instruction: "上移 3 毫米",
    },
    Builtin {
        id: "move_down_3_mm",
        name_key: "preset.builtin_move_down_3_mm",
        category_key: "preset.category_move",
        instruction: "下移 3 毫米",
    },
    Builtin {
        id: "font_up_20",
        name_key: "preset.builtin_font_up_20",
        category_key: "preset.category_text",
        instruction: "字号增加 20%",
    },
    Builtin {
        id: "font_down_20",
        name_key: "preset.builtin_font_down_20",
        category_key: "preset.category_text",
        instruction: "字号减小 20%",
    },
    Builtin {
        id: "move_up_and_font_up",
        name_key: "preset.builtin_move_up_font_up",
        category_key: "preset.category_combo",
        instruction: "上移 3 毫米，字号增加 20%",
    },
];

/// Why a preset or a preset file was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetError {
    NameEmpty,
    NameTooLong,
    NameInvalid,
    CategoryTooLong,
    CategoryInvalid,
    InstructionEmpty,
    InstructionTooLong,
    InstructionInvalid,
    TooMany,
    NoPresets,
    TooLarge,
    BadJson,
    UnsupportedVersion,
    DuplicateName,
}

impl PresetError {
    /// The language key of the explanation shown to the user.
    pub fn key(self) -> &'static str {
        match self {
            PresetError::NameEmpty => "preset.err_name_empty",
            PresetError::NameTooLong => "preset.err_name_too_long",
            PresetError::NameInvalid => "preset.err_name_invalid",
            PresetError::CategoryTooLong => "preset.err_category_too_long",
            PresetError::CategoryInvalid => "preset.err_category_invalid",
            PresetError::InstructionEmpty => "preset.err_instruction_empty",
            PresetError::InstructionTooLong => "preset.err_instruction_too_long",
            PresetError::InstructionInvalid => "preset.err_instruction_invalid",
            PresetError::TooMany => "preset.err_too_many",
            PresetError::NoPresets => "preset.err_empty_file",
            PresetError::TooLarge => "preset.err_too_large",
            PresetError::BadJson => "preset.err_bad_json",
            PresetError::UnsupportedVersion => "preset.err_version",
            PresetError::DuplicateName => "preset.err_duplicate",
        }
    }
}

/// The result of a preset action, shown under the preset list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetNotice {
    Saved { replaced: bool },
    Deleted { name: String },
    Imported { added: usize, replaced: usize },
    Exported,
    Error(PresetError),
    ReadFailed,
    WriteFailed,
}

impl PresetNotice {
    /// The text shown for this notice in the interface language.
    pub fn text(&self) -> String {
        match self {
            PresetNotice::Saved { replaced: false } => tr("preset.notice_saved"),
            PresetNotice::Saved { replaced: true } => tr("preset.notice_replaced"),
            PresetNotice::Deleted { name } => trf("preset.notice_deleted", &[("name", name)]),
            PresetNotice::Imported { added, replaced } => {
                let added = added.to_string();
                let replaced = replaced.to_string();
                trf(
                    "preset.notice_imported",
                    &[("added", &added), ("replaced", &replaced)],
                )
            }
            PresetNotice::Exported => tr("preset.notice_exported"),
            PresetNotice::Error(error) => tr(error.key()),
            PresetNotice::ReadFailed => tr("preset.err_read_failed"),
            PresetNotice::WriteFailed => tr("preset.err_write_failed"),
        }
    }
}

/// The exported file: its format version and the user's presets.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    version: u32,
    presets: Vec<Preset>,
}

fn has_control(text: &str) -> bool {
    text.chars().any(|c| c.is_control())
}

impl Preset {
    /// Check every field against the limits after trimming. The first
    /// problem found is returned; nothing is repaired or truncated.
    pub fn validate(&self) -> Result<(), PresetError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(PresetError::NameEmpty);
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(PresetError::NameTooLong);
        }
        if has_control(name) {
            return Err(PresetError::NameInvalid);
        }
        let category = self.category.trim();
        if category.chars().count() > MAX_CATEGORY_CHARS {
            return Err(PresetError::CategoryTooLong);
        }
        if has_control(category) {
            return Err(PresetError::CategoryInvalid);
        }
        let instruction = self.instruction.trim();
        if instruction.is_empty() {
            return Err(PresetError::InstructionEmpty);
        }
        if instruction.len() > MAX_INSTRUCTION_BYTES {
            return Err(PresetError::InstructionTooLong);
        }
        if has_control(instruction) {
            return Err(PresetError::InstructionInvalid);
        }
        Ok(())
    }

    /// The same preset with its fields trimmed, as it is stored.
    pub fn normalized(&self) -> Preset {
        Preset {
            name: self.name.trim().to_string(),
            category: self.category.trim().to_string(),
            instruction: self.instruction.trim().to_string(),
        }
    }

    /// The category shown for this preset: its trimmed category, or the
    /// default custom category when it has none.
    pub fn category_label(&self) -> String {
        let category = self.category.trim();
        if category.is_empty() {
            tr(DEFAULT_CATEGORY_KEY)
        } else {
            category.to_string()
        }
    }
}

/// Save the instruction box as a preset named `name` in `category`. A
/// saved preset with the same trimmed name is replaced; otherwise the
/// list limit applies.
pub fn save_custom(
    presets: &mut Vec<Preset>,
    name: &str,
    category: &str,
    instruction: &str,
) -> Result<PresetNotice, PresetError> {
    let preset = Preset {
        name: name.to_string(),
        category: category.to_string(),
        instruction: instruction.to_string(),
    }
    .normalized();
    preset.validate()?;
    if let Some(saved) = presets
        .iter_mut()
        .find(|saved| saved.name.trim() == preset.name.as_str())
    {
        *saved = preset;
        return Ok(PresetNotice::Saved { replaced: true });
    }
    if presets.len() >= MAX_CUSTOM_PRESETS {
        return Err(PresetError::TooMany);
    }
    presets.push(preset);
    Ok(PresetNotice::Saved { replaced: false })
}

/// Remove the saved preset named `name`, returning the name stored.
pub fn remove_custom(presets: &mut Vec<Preset>, name: &str) -> Option<String> {
    let wanted = name.trim();
    let index = presets
        .iter()
        .position(|preset| preset.name.trim() == wanted)?;
    Some(presets.remove(index).name)
}

/// Serialize the user's presets as a versioned JSON file. Every preset
/// is validated first, so an invalid list is refused instead of written.
pub fn export_json(presets: &[Preset]) -> Result<String, PresetError> {
    if presets.is_empty() {
        return Err(PresetError::NoPresets);
    }
    if presets.len() > MAX_CUSTOM_PRESETS {
        return Err(PresetError::TooMany);
    }
    let mut clean = Vec::with_capacity(presets.len());
    let mut names: Vec<String> = Vec::with_capacity(presets.len());
    for preset in presets {
        let preset = preset.normalized();
        preset.validate()?;
        if names.contains(&preset.name) {
            return Err(PresetError::DuplicateName);
        }
        names.push(preset.name.clone());
        clean.push(preset);
    }
    let file = PresetFile {
        version: FORMAT_VERSION,
        presets: clean,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|_| PresetError::BadJson)?;
    if text.len() > MAX_IMPORT_BYTES {
        return Err(PresetError::TooLarge);
    }
    Ok(text)
}

/// Parse and check a preset file. The whole file is checked before
/// anything is returned: byte size, JSON shape, format version, count,
/// duplicate names and every field of every preset.
pub fn parse_import(bytes: &[u8]) -> Result<Vec<Preset>, PresetError> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(PresetError::TooLarge);
    }
    let file: PresetFile = serde_json::from_slice(bytes).map_err(|_| PresetError::BadJson)?;
    if file.version != FORMAT_VERSION {
        return Err(PresetError::UnsupportedVersion);
    }
    if file.presets.is_empty() {
        return Err(PresetError::NoPresets);
    }
    if file.presets.len() > MAX_CUSTOM_PRESETS {
        return Err(PresetError::TooMany);
    }
    let mut clean = Vec::with_capacity(file.presets.len());
    let mut names: Vec<String> = Vec::with_capacity(file.presets.len());
    for preset in file.presets {
        let preset = preset.normalized();
        preset.validate()?;
        if names.contains(&preset.name) {
            return Err(PresetError::DuplicateName);
        }
        names.push(preset.name.clone());
        clean.push(preset);
    }
    Ok(clean)
}

/// Merge imported presets into the saved list: a preset with the same
/// name replaces the saved one, the others are added. Either the whole
/// import fits and is applied, or the saved list is left unchanged.
pub fn merge_import(
    existing: &mut Vec<Preset>,
    incoming: &[Preset],
) -> Result<(usize, usize), PresetError> {
    let mut merged = existing.clone();
    let mut seen: Vec<String> = Vec::with_capacity(incoming.len());
    let mut added = 0usize;
    let mut replaced = 0usize;
    for preset in incoming {
        let preset = preset.normalized();
        preset.validate()?;
        if seen.contains(&preset.name) {
            return Err(PresetError::DuplicateName);
        }
        seen.push(preset.name.clone());
        if let Some(saved) = merged
            .iter_mut()
            .find(|saved| saved.name.trim() == preset.name.as_str())
        {
            *saved = preset;
            replaced += 1;
        } else {
            merged.push(preset);
            added += 1;
        }
    }
    if merged.len() > MAX_CUSTOM_PRESETS {
        return Err(PresetError::TooMany);
    }
    *existing = merged;
    Ok((added, replaced))
}

/// Fill the instruction box with a saved preset's instruction. Nothing
/// is submitted: the user still submits and confirms the preview.
pub fn use_preset(preset: &Preset, panel: &mut PanelState) {
    panel.input = preset.instruction.trim().to_string();
    panel.notice = None;
    panel.ime.reset();
}

/// Fill the instruction box with a built-in preset's instruction.
pub fn use_builtin(builtin: &Builtin, panel: &mut PanelState) {
    panel.input = builtin.instruction.to_string();
    panel.notice = None;
    panel.ime.reset();
}

/// Whether a built-in preset is shown under the category filter (`None`
/// shows every category).
pub fn builtin_matches(builtin: &Builtin, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(category) => tr(builtin.category_key) == category,
    }
}

/// Whether a saved preset is shown under the category filter (`None`
/// shows every category).
pub fn matches_filter(preset: &Preset, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(category) => preset.category_label() == category,
    }
}

/// Every category in the filter row: the built-in categories first, then
/// each saved category in list order. Invalid saved presets are left out,
/// as they are from the list itself.
pub fn categories(presets: &[Preset]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for builtin in &BUILTINS {
        let label = tr(builtin.category_key);
        if !out.contains(&label) {
            out.push(label);
        }
    }
    for preset in presets {
        if preset.validate().is_err() {
            continue;
        }
        let label = preset.category_label();
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::intent;

    fn sample(name: &str, category: &str, instruction: &str) -> Preset {
        Preset {
            name: name.to_string(),
            category: category.to_string(),
            instruction: instruction.to_string(),
        }
    }

    #[test]
    fn the_builtin_instructions_are_parsed_by_the_local_assistant() {
        for builtin in &BUILTINS {
            assert!(
                intent::parse_all(builtin.instruction).is_ok(),
                "{} does not parse: {}",
                builtin.id,
                builtin.instruction
            );
        }
        assert!(BUILTINS.iter().any(|b| b.instruction == "上移 3 毫米"));
        assert!(BUILTINS.iter().any(|b| b.instruction == "字号增加 20%"));
    }

    #[test]
    fn every_builtin_has_its_own_id_name_key_and_category() {
        let mut ids = Vec::new();
        let mut name_keys = Vec::new();
        for builtin in &BUILTINS {
            assert!(!ids.contains(&builtin.id), "duplicate id {}", builtin.id);
            assert!(
                !name_keys.contains(&builtin.name_key),
                "duplicate key {}",
                builtin.name_key
            );
            ids.push(builtin.id);
            name_keys.push(builtin.name_key);
            assert!(builtin.name_key.starts_with("preset."));
            assert!(builtin.category_key.starts_with("preset.category_"));
        }
    }

    #[test]
    fn a_valid_preset_normalizes_whitespace_and_keeps_its_fields() {
        let p = sample("  Move up  ", "  Move ", "  上移 3 毫米  ");
        assert_eq!(p.validate(), Ok(()));
        let n = p.normalized();
        assert_eq!(n.name, "Move up");
        assert_eq!(n.category, "Move");
        assert_eq!(n.instruction, "上移 3 毫米");
    }

    #[test]
    fn bad_fields_are_refused_at_their_exact_limits() {
        let long_name = "a".repeat(MAX_NAME_CHARS);
        assert_eq!(sample(&long_name, "", "上移 3 毫米").validate(), Ok(()));
        let too_long = "a".repeat(MAX_NAME_CHARS + 1);
        assert_eq!(
            sample(&too_long, "", "上移 3 毫米").validate(),
            Err(PresetError::NameTooLong)
        );
        // Characters, not bytes: multibyte names count as one each.
        let wide = "字".repeat(MAX_NAME_CHARS);
        assert_eq!(sample(&wide, "", "上移 3 毫米").validate(), Ok(()));

        assert_eq!(
            sample("  ", "", "上移 3 毫米").validate(),
            Err(PresetError::NameEmpty)
        );
        assert_eq!(
            sample("a\nb", "", "上移 3 毫米").validate(),
            Err(PresetError::NameInvalid)
        );
        assert_eq!(
            sample("a\tb", "", "上移 3 毫米").validate(),
            Err(PresetError::NameInvalid)
        );

        let long_cat = "c".repeat(MAX_CATEGORY_CHARS);
        assert_eq!(sample("n", &long_cat, "上移 3 毫米").validate(), Ok(()));
        let too_long_cat = "c".repeat(MAX_CATEGORY_CHARS + 1);
        assert_eq!(
            sample("n", &too_long_cat, "上移 3 毫米").validate(),
            Err(PresetError::CategoryTooLong)
        );
        assert_eq!(
            sample("n", "a\nb", "上移 3 毫米").validate(),
            Err(PresetError::CategoryInvalid)
        );

        assert_eq!(
            sample("n", "", "   ").validate(),
            Err(PresetError::InstructionEmpty)
        );
        let fits = "a".repeat(MAX_INSTRUCTION_BYTES);
        assert_eq!(fits.len(), MAX_INSTRUCTION_BYTES);
        assert_eq!(sample("n", "", &fits).validate(), Ok(()));
        let over = "a".repeat(MAX_INSTRUCTION_BYTES + 1);
        assert_eq!(
            sample("n", "", &over).validate(),
            Err(PresetError::InstructionTooLong)
        );
        assert_eq!(
            sample("n", "", "上移 3 毫米\n下移 2 毫米").validate(),
            Err(PresetError::InstructionInvalid)
        );
    }

    #[test]
    fn saving_adds_replaces_and_stops_at_the_list_limit() {
        let mut presets = Vec::new();
        let first = save_custom(&mut presets, "Move", "Move", "上移 3 毫米");
        assert_eq!(first, Ok(PresetNotice::Saved { replaced: false }));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "Move");

        // Same name replaces in place instead of adding a second row.
        let again = save_custom(&mut presets, " Move ", "Move", "下移 5 毫米");
        assert_eq!(again, Ok(PresetNotice::Saved { replaced: true }));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].instruction, "下移 5 毫米");

        // A bad instruction does not touch the saved preset.
        assert_eq!(
            save_custom(&mut presets, "Move", "Move", "  "),
            Err(PresetError::InstructionEmpty)
        );
        assert_eq!(presets[0].instruction, "下移 5 毫米");
    }

    #[test]
    fn the_list_limit_is_enforced_and_replacing_at_the_limit_still_works() {
        let mut presets: Vec<Preset> = (0..MAX_CUSTOM_PRESETS)
            .map(|i| sample(&format!("Preset {i}"), "", "上移 3 毫米"))
            .collect();
        assert_eq!(
            save_custom(&mut presets, "One more", "", "上移 3 毫米"),
            Err(PresetError::TooMany)
        );
        assert_eq!(presets.len(), MAX_CUSTOM_PRESETS);
        assert_eq!(
            save_custom(&mut presets, "Preset 0", "New", "下移 1 毫米"),
            Ok(PresetNotice::Saved { replaced: true })
        );
        assert_eq!(presets.len(), MAX_CUSTOM_PRESETS);
        assert_eq!(presets[0].category, "New");
    }

    #[test]
    fn removing_a_preset_returns_its_name_and_a_missing_one_is_none() {
        let mut presets = vec![
            sample("One", "", "上移 3 毫米"),
            sample("Two", "Move", "下移 3 毫米"),
        ];
        assert_eq!(remove_custom(&mut presets, " One "), Some("One".into()));
        assert_eq!(presets.len(), 1);
        assert_eq!(remove_custom(&mut presets, "One"), None);
        assert_eq!(presets[0].name, "Two");
    }

    #[test]
    fn export_and_import_round_trip_and_keep_the_version() {
        let presets = vec![
            sample("Up", "Move", "上移 3 毫米"),
            sample("Grow", "Font size", "字号增加 20%"),
        ];
        let text = export_json(&presets).expect("export");
        assert!(text.contains("\"version\": 1"), "{text}");
        assert!(text.contains("上移 3 毫米"), "{text}");
        let back = parse_import(text.as_bytes()).expect("import");
        assert_eq!(back, presets);
    }

    #[test]
    fn export_refuses_an_empty_or_invalid_list_instead_of_writing_it() {
        assert_eq!(export_json(&[]), Err(PresetError::NoPresets));
        let bad = vec![sample("Good", "", "上移 3 毫米"), sample("", "", "上移 3 毫米")];
        assert_eq!(export_json(&bad), Err(PresetError::NameEmpty));
        let duplicate = vec![
            sample("Same", "", "上移 3 毫米"),
            sample(" Same ", "", "下移 3 毫米"),
        ];
        assert_eq!(export_json(&duplicate), Err(PresetError::DuplicateName));
    }

    #[test]
    fn broken_files_are_refused_without_a_partial_import() {
        // Not JSON at all, or JSON of another shape.
        assert_eq!(parse_import(b"not json"), Err(PresetError::BadJson));
        assert_eq!(parse_import(b"[]"), Err(PresetError::BadJson));
        assert_eq!(parse_import(b"{}"), Err(PresetError::BadJson));
        assert_eq!(
            parse_import(br#"{"version":1,"presets":"no"}"#),
            Err(PresetError::BadJson)
        );
        assert_eq!(
            parse_import(br#"{"version":1,"presets":[{"name":"x"}]}"#),
            Err(PresetError::BadJson)
        );
        assert_eq!(
            parse_import(br#"{"version":1,"presets":[],"extra":1}"#),
            Err(PresetError::BadJson)
        );
        // Another version, an empty list and too many rows.
        assert_eq!(
            parse_import(
                r#"{"version":2,"presets":[{"name":"x","instruction":"上移 3 毫米"}]}"#
                    .as_bytes()
            ),
            Err(PresetError::UnsupportedVersion)
        );
        assert_eq!(
            parse_import(br#"{"version":1,"presets":[]}"#),
            Err(PresetError::NoPresets)
        );
        let rows: Vec<serde_json::Value> = (0..=MAX_CUSTOM_PRESETS)
            .map(|i| {
                serde_json::json!({
                    "name": format!("P{i}"),
                    "category": "",
                    "instruction": "上移 3 毫米"
                })
            })
            .collect();
        let text = serde_json::json!({"version": 1, "presets": rows}).to_string();
        assert_eq!(parse_import(text.as_bytes()), Err(PresetError::TooMany));
        // Duplicate names and a bad row behind a good one.
        assert_eq!(
            parse_import(
                r#"{"version":1,"presets":[
                    {"name":"x","category":"","instruction":"上移 3 毫米"},
                    {"name":" x ","category":"","instruction":"下移 3 毫米"}
                ]}"#
                .as_bytes()
            ),
            Err(PresetError::DuplicateName)
        );
        assert_eq!(
            parse_import(
                r#"{"version":1,"presets":[
                    {"name":"ok","category":"","instruction":"上移 3 毫米"},
                    {"name":"bad","category":"","instruction":""}
                ]}"#
                .as_bytes()
            ),
            Err(PresetError::InstructionEmpty)
        );
        // Too large before parsing.
        let huge = vec![b' '; MAX_IMPORT_BYTES + 1];
        assert_eq!(parse_import(&huge), Err(PresetError::TooLarge));
    }

    #[test]
    fn merging_counts_new_and_replaced_and_never_exceeds_the_limit() {
        let mut saved = vec![sample("Up", "Move", "上移 3 毫米")];
        let incoming = vec![
            sample("Up", "Move", "上移 5 毫米"),
            sample("Grow", "", "字号增加 20%"),
        ];
        assert_eq!(merge_import(&mut saved, &incoming), Ok((1, 1)));
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].instruction, "上移 5 毫米");
        assert_eq!(saved[1].name, "Grow");
        let before = saved.clone();

        // A failing merge changes nothing.
        let mut full: Vec<Preset> = (0..MAX_CUSTOM_PRESETS)
            .map(|i| sample(&format!("Preset {i}"), "", "上移 3 毫米"))
            .collect();
        let snapshot = full.clone();
        let extra = vec![sample("New", "", "上移 3 毫米")];
        assert_eq!(merge_import(&mut full, &extra), Err(PresetError::TooMany));
        assert_eq!(full, snapshot, "the saved list is untouched");
        let bad = vec![sample("New", "", " ")];
        assert_eq!(merge_import(&mut saved, &bad), Err(PresetError::InstructionEmpty));
        assert_eq!(saved, before);
    }

    #[test]
    fn categories_list_builtin_first_then_saved_and_include_the_custom_default() {
        let presets = vec![
            sample("A", "", "上移 3 毫米"),
            sample("B", "Move", "下移 3 毫米"),
            sample("C", "", "左移 3 毫米"),
            sample("", "", "坏数据"),
        ];
        let list = categories(&presets);
        let moved = tr("preset.category_move");
        let text = tr("preset.category_text");
        let combo = tr("preset.category_combo");
        let custom = tr(DEFAULT_CATEGORY_KEY);
        assert_eq!(list[0], moved);
        assert!(list.contains(&text));
        assert!(list.contains(&combo));
        assert!(list.contains(&custom));
        // Repeated categories appear once.
        assert_eq!(list.iter().filter(|c| *c == &moved).count(), 1);
        assert_eq!(list.iter().filter(|c| *c == &custom).count(), 1);
        // Invalid presets add no category.
        let only_bad = categories(&[sample("", "Odd", "上移 3 毫米")]);
        assert!(!only_bad.contains(&"Odd".to_string()));
    }

    #[test]
    fn the_filter_keeps_only_the_chosen_category_and_none_shows_all() {
        let up = sample("Up", "", "上移 3 毫米");
        let moved = tr("preset.category_move");
        let text = tr("preset.category_text");
        assert!(matches_filter(&up, None));
        assert!(matches_filter(&up, Some(&tr(DEFAULT_CATEGORY_KEY))));
        assert!(!matches_filter(&up, Some(&moved)));
        for builtin in &BUILTINS {
            let own = tr(builtin.category_key);
            assert!(builtin_matches(builtin, None));
            assert!(builtin_matches(builtin, Some(own.as_str())));
            let other = if builtin.category_key == "preset.category_move" {
                &text
            } else {
                &moved
            };
            assert!(!builtin_matches(builtin, Some(other.as_str())));
        }
    }

    #[test]
    fn using_a_preset_only_fills_the_instruction_box() {
        let mut panel = PanelState::default();
        panel.input = "旧指令".into();
        let saved = sample("Up", "Move", "上移 3 毫米");
        use_preset(&saved, &mut panel);
        assert_eq!(panel.input, "上移 3 毫米");
        use_builtin(&BUILTINS[2], &mut panel);
        assert_eq!(panel.input, "字号增加 20%");
        // Switching presets drops the old status notice and composition,
        // and leaves the preview and clarification state to the panel.
        assert!(panel.notice.is_none());
    }
}
