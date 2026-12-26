//! Read-only examples from the New Plugin template and docs/behavior/plugins.md.
//! This index is display metadata, never a manifest or an executable script.

use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::btn_icons::IconUi;
use crate::ui::tips::{self, RichTip};
use std::sync::OnceLock;

const INDEX: &str = include_str!("catalog.json");

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    // The layer and canvas examples have no published version.
    version: serde_json::Value,
    permissions: Vec<String>,
    category: String,
    description: String,
}

impl Entry {
    fn valid(&self) -> bool {
        let text =
            |s: &str| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        let key =
            |s: &str, prefix: &str| text(s) && s.starts_with(prefix) && crate::i18n::has_english(s);
        text(&self.name)
            && (self.version.is_null() || self.version.as_str().is_some_and(text))
            && key(&self.category, "plugin.category_")
            && key(&self.description, "plugin.example_")
            && !self.permissions.is_empty()
            && self.permissions.iter().all(|p| key(p, "plugin.access_"))
    }

    fn matches(&self, filter: &Filter) -> bool {
        if !filter.category.is_empty() && filter.category != self.category {
            return false;
        }
        let query = filter.search.trim().to_lowercase();
        let contains = |s: &str| s.to_lowercase().contains(&query);
        query.is_empty()
            || contains(&self.name)
            || self.version.as_str().is_some_and(contains)
            || contains(&tr(&self.category))
            || contains(&tr(&self.description))
            || self.permissions.iter().any(|p| contains(&tr(p)))
    }
}

#[derive(Default)]
struct Catalog {
    entries: Vec<Entry>,
    categories: Vec<String>,
    skipped: usize,
}

fn parse(source: &str) -> Result<Catalog, serde_json::Error> {
    let mut catalog = Catalog::default();
    for item in serde_json::from_str::<Vec<serde_json::Value>>(source)? {
        let entry = serde_json::from_value::<Entry>(item).ok().filter(|e| {
            e.valid()
                && !catalog.entries.iter().any(|old| {
                    old.name.trim().eq_ignore_ascii_case(e.name.trim()) && old.version == e.version
                })
        });
        let Some(entry) = entry else {
            catalog.skipped += 1;
            continue;
        };
        if !catalog.categories.contains(&entry.category) {
            catalog.categories.push(entry.category.clone());
        }
        catalog.entries.push(entry);
    }
    Ok(catalog)
}

#[derive(Default, Clone)]
struct Filter {
    open: bool,
    search: String,
    category: String,
}

/// Returns true when browsing instead of managing installed plugins.
pub(super) fn show(ui: &mut egui::Ui) -> bool {
    static DATA: OnceLock<Result<Catalog, serde_json::Error>> = OnceLock::new();
    let id = ui.id().with("offline_plugin_catalog");
    let mut filter = ui.data(|d| d.get_temp::<Filter>(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 28.0;
        if ui
            .iselectable(!filter.open, "plugin.catalog_settings")
            .rich_tip(tips::pair("plugin.catalog_settings", "dialog.plugins_hint"))
            .clicked()
        {
            filter.open = false;
        }
        if ui
            .iselectable(filter.open, "plugin.catalog_view")
            .rich_tip(tips::pair("plugin.catalog_view", "plugin.catalog_hint"))
            .clicked()
        {
            filter.open = true;
        }
    });
    ui.separator();
    if filter.open {
        match DATA.get_or_init(|| parse(INDEX)) {
            Ok(catalog) => contents(ui, catalog, &mut filter),
            Err(_) => {
                ui.colored_label(ui.visuals().warn_fg_color, tr("plugin.catalog_invalid"));
            }
        }
    }
    let open = filter.open;
    ui.data_mut(|d| d.insert_temp(id, filter));
    open
}

fn contents(ui: &mut egui::Ui, catalog: &Catalog, filter: &mut Filter) {
    ui.label(egui::RichText::new(tr("plugin.catalog_hint")).color(Tokens::text_dim()));
    if catalog.skipped != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            trf(
                "plugin.catalog_skipped",
                &[("count", &catalog.skipped.to_string())],
            ),
        );
    }
    ui.add_sized(
        [ui.available_width(), 28.0],
        egui::TextEdit::singleline(&mut filter.search)
            .char_limit(128)
            .vertical_align(egui::Align::Center)
            .hint_text(tr("plugin.catalog_search")),
    )
    .rich_tip(tips::pair("plugin.catalog_view", "plugin.catalog_search"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 28.0;
        ui.radio_value(
            &mut filter.category,
            String::new(),
            tr("plugin.catalog_all"),
        )
        .rich_tip(tips::pair("font_list.filter", "tpl.all_categories"));
        for key in &catalog.categories {
            ui.radio_value(&mut filter.category, key.clone(), tr(key))
                .rich_tip(tips::pair("font_list.filter", key));
        }
    });

    // The dialog keeps its top edge when changing tabs. Reserve space below
    // the results for Close even when the installed page was nearly empty.
    let height = (ui.ctx().content_rect().bottom() - ui.cursor().top() - 62.0).clamp(64.0, 352.0);
    egui::ScrollArea::vertical()
        .id_salt("catalog_results")
        .min_scrolled_height(64.0)
        .max_height(height)
        .show(ui, |ui| results(ui, catalog, filter));
}

fn results(ui: &mut egui::Ui, catalog: &Catalog, filter: &Filter) {
    let mut found = false;
    for entry in catalog.entries.iter().filter(|e| e.matches(filter)) {
        found = true;
        crate::ui::chrome::panel().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong(&entry.name);
                ui.label(
                    egui::RichText::new(
                        entry
                            .version
                            .as_str()
                            .map_or_else(|| tr("plugin.catalog_unversioned"), |v| format!("v{v}")),
                    )
                    .color(Tokens::text_dim()),
                );
                ui.colored_label(crate::theme::link_color(), tr(&entry.category));
            });
            ui.label(tr(&entry.description));
            let access = entry
                .permissions
                .iter()
                .map(|p| tr(p))
                .collect::<Vec<_>>()
                .join(" / ");
            let caption = trf("plugin.catalog_permissions", &[("list", &access)]);
            ui.label(egui::RichText::new(caption).color(Tokens::text_dim()));
        });
    }
    if !found {
        ui.label(tr("plugin.catalog_empty"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_filters_names_versions_permissions_and_translated_descriptions() {
        crate::i18n::with_thread_language("en", || {
            let catalog = parse(INDEX).unwrap();
            assert_eq!(catalog.skipped, 0);
            assert_eq!(catalog.categories.len(), 3);
            let count = |search: &str, category: &str| {
                let filter = Filter {
                    search: search.into(),
                    category: category.into(),
                    open: true,
                };
                catalog
                    .entries
                    .iter()
                    .filter(|e| e.matches(&filter))
                    .count()
            };
            assert_eq!(count("   bOxEs  ", ""), 1);
            assert_eq!(count("1.0", ""), 2);
            assert_eq!(count("edit active layer", ""), 2);
            assert_eq!(count("", "plugin.category_drawing"), 2);
            assert_eq!(count("square", "plugin.category_drawing"), 1);
            assert_eq!(count("square", "plugin.category_canvas"), 0);
            assert_eq!(count("canvas", ""), 1);
        });
        crate::i18n::with_thread_language("zh-CN", || {
            let filter = Filter {
                search: "正方形".into(),
                ..Default::default()
            };
            assert!(parse(INDEX)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.name == "Boxes" && e.matches(&filter)));
        });
    }

    #[test]
    fn malformed_and_duplicate_metadata_cannot_hide_valid_neighbors() {
        use serde_json::json;
        let mut rows: Vec<serde_json::Value> = serde_json::from_str(INDEX).unwrap();
        let seed = rows.first().unwrap().clone();
        rows.insert(0, json!(null));
        for (key, bad) in [
            ("name", json!("  ")),
            ("version", json!(42)),
            ("permissions", json!([])),
            ("category", json!("plugin.category_missing")),
            ("description", json!(null)),
            ("script", json!("ignored")),
        ] {
            let mut bad_row = seed.clone();
            bad_row["name"] = json!(key);
            bad_row[key] = bad;
            rows.insert(1, bad_row);
        }
        rows.push(seed);
        let catalog = parse(&serde_json::to_string(&rows).unwrap()).unwrap();
        assert_eq!(catalog.entries.len(), 4);
        assert_eq!(catalog.skipped, 8);
        assert!(parse("{").is_err());
        assert!(parse("{}").is_err());
    }

    #[test]
    fn catalog_registers_tips_for_both_tabs_search_and_filters() {
        crate::i18n::with_thread_language("en", || {
            let ctx = crate::theme::ui_context();
            tips::start_recording();
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                let id = ui.id().with("offline_plugin_catalog");
                ui.data_mut(|d| {
                    d.insert_temp(
                        id,
                        Filter {
                            open: true,
                            ..Default::default()
                        },
                    )
                });
                assert!(show(ui));
            });
            frame.textures_delta.clear();
            let registered = tips::recorded();
            for (title, description) in [
                ("plugin.catalog_settings", "dialog.plugins_hint"),
                ("plugin.catalog_view", "plugin.catalog_hint"),
                ("plugin.catalog_view", "plugin.catalog_search"),
                ("font_list.filter", "tpl.all_categories"),
                ("font_list.filter", "plugin.category_drawing"),
                ("font_list.filter", "plugin.category_layers"),
                ("font_list.filter", "plugin.category_canvas"),
            ] {
                assert!(
                    registered.contains(&tips::pair(title, description)),
                    "{description}"
                );
            }
        });
    }

    #[test]
    fn catalog_renders_warning_results_and_empty_state_at_narrow_width() {
        crate::i18n::with_thread_language("en", || {
            let ctx = crate::theme::ui_context();
            let catalog = parse(&INDEX.replacen('[', "[false,", 1)).unwrap();
            let draw = |query: &str| {
                let mut filter = Filter {
                    search: query.into(),
                    ..Default::default()
                };
                let mut frame = ctx.run_ui(Default::default(), |ui| {
                    ui.set_width(260.0);
                    contents(ui, &catalog, &mut filter);
                    assert!(ui.min_rect().width() <= 261.0, "{:?}", ui.min_rect());
                });
                frame.textures_delta.clear();
                frame
                    .shapes
                    .into_iter()
                    .filter_map(|s| match s.shape {
                        egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let results = draw("square");
            assert!(results.contains(&trf("plugin.catalog_skipped", &[("count", "1")])));
            assert!(results.contains(&"Boxes".to_string()));
            assert!(!results.contains(&"My Plugin".to_string()));
            assert!(draw("missing").contains(&tr("plugin.catalog_empty")));
            assert!(crate::ui::btn_icons::has("plugin.catalog_settings"));
            assert!(crate::ui::btn_icons::has("plugin.catalog_view"));
        });
    }
}
