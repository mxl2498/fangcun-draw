//! The Simple interface (#4569): the everyday commands and tools, the
//! rest one switch away. Window > Workspace > Simple Interface (and the
//! Welcome Screen) turns it on; the menus then leave out the rows in
//! [`HIDDEN_MENU_ROWS`] and the toolbox the tools in
//! [`HIDDEN_TOOLS`]. Nothing is removed: shortcuts, the command search,
//! toolbars and scripts run every command, and the full interface comes
//! back by turning it off. See docs/behavior/workspaces.md.

use crate::app::App;

/// The menu rows (and whole submenus) the Simple interface leaves out
/// of the menu bar: the rarely used and the specialist ones.
pub const HIDDEN_MENU_ROWS: &[&str] = &[
    // File
    "menu.file.github",
    "menu.file.acquire_image",
    "menu.file.combine_files",
    "menu.file.save_pages_as_files",
    "menu.file.save_as_template",
    "menu.file.export_with_options",
    "menu.file.export_for",
    "menu.file.send_to",
    "menu.file.print_merge",
    "menu.file.preflight",
    // Edit
    "menu.edit.copy_properties_from",
    "menu.edit.copy_visible_area",
    "menu.edit.copy_without_effects",
    "menu.edit.paste_at_pointer",
    "menu.edit.paste_above_selection",
    "menu.edit.paste_special",
    "menu.edit.clone",
    "menu.edit.select_all_guidelines",
    "menu.edit.select_all_nodes",
    "menu.edit.repeat_on_similar",
    "menu.edit.step_and_repeat",
    // View
    "menu.view.mask_outside_page",
    "menu.view.page_sorter",
    "menu.view.multipage_pages",
    "menu.view.proof_colors",
    "menu.view.separations",
    "menu.view.pixel_grid",
    "menu.view.baseline_grid",
    "menu.view.snap_pixels",
    // Page
    "menu.layout.page_spacing",
    "menu.layout.page_number_settings",
    "menu.layout.facing_start",
    // Object
    "menu.object.insert_flare",
    "menu.object.insert_calendar",
    "menu.object.insert_impact",
    "menu.file.import_contact_sheet",
    "menu.object.photo_collage",
    "menu.object.insert_serials",
    "menu.object.insert_table_shapes",
    "menu.object.insert_object",
    "menu.object.add_dimensions_each",
    "menu.object.clip_frame_copy_from",
    "menu.object.clip_frame_lock",
    "menu.object.clip_frame_opacity_mask",
    "menu.object.clip_frame_invert_mask",
    "menu.object.symmetry",
    "menu.object.symbol",
    "menu.object.rollover",
    "menu.object.rotate_by_lines",
    "menu.object.transform_each",
    "menu.object.clear_transformations",
    "menu.object.copy_envelope_from",
    "menu.object.clone_effect",
    "menu.object.clone_shadow_from",
    "menu.object.clone_transparency_from",
    "menu.object.transparency_apply",
    "menu.object.fit_objects_to_path",
    "menu.object.in_front_of",
    "menu.object.behind",
    "menu.object.reverse_order",
    "menu.object.weave",
    "menu.object.group_as_one",
    "menu.object.group_knockout",
    "menu.object.combine_live",
    "menu.object.cut_below",
    "menu.object.cut_grid",
    "menu.object.cut_sectors",
    "menu.object.remove_strays",
    "menu.object.break_apart_keep_holes",
    "menu.object.add_perspective",
    "menu.object.outline_offset",
    "menu.object.outline_thicker",
    "menu.object.outline_thinner",
    "menu.object.flatten_transparency",
    "menu.object.convert_to_ellipse",
    "menu.object.convert_to_guidelines",
    "menu.object.add_guidelines",
    "menu.object.overprint",
    "menu.object.object_hinting",
    // Effects
    "menu.effects.bend_pins",
    "menu.effects.all_pages",
    "menu.effects.picture_mosaic",
    "menu.effects.vector_mosaic",
    "menu.effects.symbol_scatter",
    "menu.effects.frame_generator",
    // Image
    "menu.bitmaps.straighten_image",
    "menu.bitmaps.captions",
    "menu.bitmaps.scale_known",
    "menu.bitmaps.mode_duotone",
    "menu.bitmaps.inflate",
    "menu.bitmaps.update_from_link",
    "menu.bitmaps.repeat_last_trace",
    "menu.bitmaps.plugins",
    "menu.bitmaps.bitmap_mask",
    // Text
    "menu.text.list_level_down",
    "menu.text.list_level_up",
    "menu.text.font_sampler",
    "menu.text.font_size_box",
    "menu.text.insert_formatting_code",
    "menu.text.show_non_printing",
    "menu.text.frame_inside_shape",
    "menu.text.align_to_baseline",
    "menu.text.custom_hyphens",
    "menu.text.text_height",
    "menu.text.sort_lines",
    "menu.text.make_web_compatible",
    "menu.text.chinese",
    "menu.text.toc",
    "menu.text.encode",
    // Tools
    "menu.tools.save_settings_as_default",
    "menu.tools.scripts",
    "menu.tools.macros",
    "menu.tools.plugins",
    "menu.tools.workflow",
    "menu.tools.sizes_areas",
    "menu.tools.border_and_grommet",
    "menu.tools.time_tracker",
    // Window
    "menu.window.new_window",
    "menu.window.refresh_window",
    "menu.window.detach_window",
    "menu.window.attach_window",
    "menu.window.workspace_export",
    "menu.window.workspace_import",
    "menu.window.palette_from_document",
    // Help
    "menu.help.benchmark",
    "menu.help.message_settings",
];

/// The tools the Simple interface leaves out of the toolbox (by
/// `Tool::id`): the specialist drawing, distortion and connector tools.
pub const HIDDEN_TOOLS: &[&str] = &[
    "freehand_pick",
    "smear",
    "twirl",
    "attract_repel",
    "smudge",
    "roughen",
    "variable_outline",
    "join",
    "segment_delete",
    "bspline",
    "curvature_pen",
    "polyline",
    "three_point_curve",
    "painterly_brush",
    "shape_recognition",
    "sketch",
    "three_point_rectangle",
    "three_point_ellipse",
    "action_lines",
    "graph_paper",
    "segment_dimension",
    "angular_dimension",
    "right_angle_connector",
    "rounded_connector",
    "anchor_editing",
    "inner_shadow",
    "block_shadow",
    "attributes_eyedropper",
    "mesh_fill",
];

/// Whether the Simple interface leaves `tool` out of the toolbox.
pub fn hides_tool(app: &App, id: &str) -> bool {
    simple_on(app) && HIDDEN_TOOLS.contains(&id)
}

/// Whether the menus and toolbox are the Simple interface's: its own
/// switch, or the Essential workspace, which always has them.
pub fn simple_on(app: &App) -> bool {
    app.settings.simple_interface
        || (app.workspace == crate::app::Workspace::Essential && !app.custom_workspace_on)
}

/// While the menu bar is drawn in the Simple interface: the rows it
/// leaves out (none in the full interface).
pub fn menu_scope(app: &App) -> Option<crate::ui::context_menu_filter::Scope> {
    simple_on(app).then(|| {
        crate::ui::context_menu_filter::Scope::hiding(
            "menubar",
            HIDDEN_MENU_ROWS.iter().map(|k| (*k).to_owned()).collect(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row and tool the Simple interface leaves out exists, each
    /// is listed once, and the everyday rows stay.
    #[test]
    fn the_simple_lists_name_real_rows_and_tools() {
        let mut seen = std::collections::BTreeSet::new();
        for key in HIDDEN_MENU_ROWS {
            assert!(seen.insert(*key), "{key} twice");
            assert_ne!(crate::i18n::tr(key), *key, "{key} has no name");
        }
        for id in HIDDEN_TOOLS {
            assert!(
                crate::tools::GROUPS
                    .iter()
                    .flat_map(|g| g.tools.iter())
                    .any(|t| t.id() == *id),
                "{id} is no tool"
            );
        }
        for everyday in [
            "menu.file.open",
            "menu.file.save",
            "menu.file.export",
            "menu.file.print",
            "menu.edit.copy",
            "menu.edit.paste",
            "menu.object.group",
            "menu.object.align_distribute",
            "menu.text.convert",
        ] {
            assert!(!HIDDEN_MENU_ROWS.contains(&everyday), "{everyday}");
        }
    }

    /// In the Simple interface the menu bar's scope leaves the listed
    /// rows out and keeps the others; the toolbox leaves out the listed
    /// tools and keeps a group whose every tool is listed showing its
    /// first one. Off, nothing is left out.
    #[test]
    fn the_simple_interface_leaves_out_rows_and_tools() {
        let mut app = App::headless();
        assert!(menu_scope(&app).is_none());
        assert!(!hides_tool(&app, "mesh_fill"));
        app.settings.simple_interface = true;
        {
            let _scope = menu_scope(&app).expect("a scope");
            assert!(!crate::ui::context_menu_filter::is_visible("menu.file.print_merge"));
            assert!(crate::ui::context_menu_filter::is_visible("menu.file.save"));
        }
        assert!(crate::ui::context_menu_filter::is_visible("menu.file.print_merge"));
        assert!(hides_tool(&app, "mesh_fill"));
        assert!(!hides_tool(&app, "rectangle"));
        for (gi, _) in crate::tools::GROUPS.iter().enumerate() {
            if crate::ui::toolbox::group_visible(&app, gi) {
                assert!(!crate::ui::toolbox::shown_tools(&app, gi).is_empty());
            }
        }
    }
}
